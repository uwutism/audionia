use std::fs::File;
use std::path::{Path, PathBuf};

use symphonia::core::codecs::audio::{
    AudioCodecParameters, AudioDecoder as SymphoniaAudioDecoder, AudioDecoderOptions,
};
use symphonia::core::codecs::registry::CodecRegistry;
use symphonia::core::common::Tier;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, Track, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase};
use symphonia_opus::OpusDecoder;

use crate::{AudioDecoder, AudioError, AudioFormatInfo, AudioPacket};

struct OpenStream {
    path: PathBuf,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn SymphoniaAudioDecoder>,
    track_id: u32,
    time_base: Option<TimeBase>,
    format_info: AudioFormatInfo,
    last_timestamp_ms: u64,
    at_eof: bool,
}

/// Symphonia-backed decoder supporting MP3, M4B/M4A (AAC), FLAC, OGG/Vorbis, Opus, and WAV/PCM.
pub struct SymphoniaDecoder {
    stream: Option<OpenStream>,
}

impl SymphoniaDecoder {
    pub fn new() -> Self {
        Self { stream: None }
    }

    pub fn close(&mut self) {
        self.stream = None;
    }
}

impl Default for SymphoniaDecoder {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioDecoder for SymphoniaDecoder {
    fn open(&mut self, path: &Path) -> Result<AudioFormatInfo, AudioError> {
        self.stream = None;

        let file = File::open(path)?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());

        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            // Standalone .opus files (RFC 7845) use the Ogg container.
            if ext.eq_ignore_ascii_case("opus") {
                hint.with_extension("ogg");
            } else {
                hint.with_extension(ext);
            }
        }

        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|err| map_symphonia_open_error(path, err))?;

        let track = format.default_track(TrackType::Audio).ok_or_else(|| {
            AudioError::Unsupported(format!(
                "no decodable audio track found in '{}'",
                path.display()
            ))
        })?;

        let track_id = track.id;
        let time_base = track.time_base;
        let codec_params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| {
                AudioError::Unsupported(format!(
                    "audio track in '{}' is missing audio codec parameters",
                    path.display()
                ))
            })?
            .clone();

        let format_info = build_format_info(track, &codec_params);

        let mut codecs = CodecRegistry::new();
        symphonia::default::register_enabled_codecs(&mut codecs);
        codecs.register_audio_decoder_at_tier::<OpusDecoder>(Tier::Fallback);

        let decoder = codecs
            .make_audio_decoder(&codec_params, &AudioDecoderOptions::default())
            .map_err(|err| match err {
                SymphoniaError::Unsupported(msg) => {
                    AudioError::Unsupported(format!("{msg} in '{}'", path.display()))
                }
                other => AudioError::Decode(format!(
                    "failed to initialize decoder for '{}': {other}",
                    path.display()
                )),
            })?;

        tracing::debug!(
            path = %path.display(),
            sample_rate_hz = format_info.sample_rate_hz,
            channels = format_info.channels,
            duration_ms = format_info.duration_ms,
            "opened audio stream with Symphonia"
        );

        self.stream = Some(OpenStream {
            path: path.to_path_buf(),
            format,
            decoder,
            track_id,
            time_base,
            format_info,
            last_timestamp_ms: 0,
            at_eof: false,
        });

        Ok(format_info)
    }

    fn decode_next_packet(&mut self) -> Result<Option<AudioPacket>, AudioError> {
        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| AudioError::Decode("decoder is not open".to_string()))?;

        loop {
            let packet = match stream.format.next_packet() {
                Ok(Some(pkt)) => pkt,
                Ok(None) => {
                    stream.at_eof = true;
                    return Ok(None);
                }
                Err(SymphoniaError::IoError(err))
                    if err.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    stream.at_eof = true;
                    return Ok(None);
                }
                Err(SymphoniaError::ResetRequired) => {
                    stream.decoder.reset();
                    return Err(AudioError::Decode(
                        "stream reset required while reading packet".to_string(),
                    ));
                }
                Err(err) => {
                    return Err(AudioError::Decode(format!(
                        "failed reading next audio packet: {err}"
                    )));
                }
            };

            if packet.track_id != stream.track_id {
                continue;
            }

            let timestamp_ms = stream
                .time_base
                .and_then(|tb| tb.calc_time(packet.pts))
                .map(time_to_ms)
                .unwrap_or(stream.last_timestamp_ms);

            let decoded = match stream.decoder.decode(&packet) {
                Ok(buf) => buf,
                Err(SymphoniaError::IoError(err))
                    if err.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(None);
                }
                Err(SymphoniaError::DecodeError(msg)) => {
                    return Err(AudioError::Decode(format!("corrupt audio packet: {msg}")));
                }
                Err(SymphoniaError::Unsupported(msg)) => {
                    return Err(AudioError::Unsupported(msg.to_string()));
                }
                Err(err) => {
                    return Err(AudioError::Decode(format!("decode failure: {err}")));
                }
            };

            let spec = decoded.spec();
            let frames = decoded.frames();
            if frames == 0 {
                stream.last_timestamp_ms = timestamp_ms;
                continue;
            }

            let channels = spec.channels().count().max(1) as u16;
            let sample_rate_hz = spec.rate().max(1);

            let mut samples_interleaved: Vec<f32> = Vec::with_capacity(frames * channels as usize);
            decoded.copy_to_vec_interleaved(&mut samples_interleaved);
            for sample in &mut samples_interleaved {
                if !sample.is_finite() {
                    *sample = 0.0;
                }
            }

            // Advance fallback timestamp based on decoded frame count.
            let packet_dur_ms = (frames as u64).saturating_mul(1_000) / sample_rate_hz as u64;
            stream.last_timestamp_ms = timestamp_ms.saturating_add(packet_dur_ms);

            return Ok(Some(AudioPacket {
                samples_interleaved,
                sample_rate_hz,
                channels,
                timestamp_ms,
            }));
        }
    }

    fn seek_ms(&mut self, position_ms: u64) -> Result<u64, AudioError> {
        let (reopen_path, at_eof, duration_ms) = {
            let stream = self
                .stream
                .as_ref()
                .ok_or_else(|| AudioError::Seek("decoder is not open".to_string()))?;
            (
                stream.path.clone(),
                stream.at_eof,
                stream.format_info.duration_ms,
            )
        };

        // Reopen before seeking after EOF: symphonia-format-isomp4 0.6.1 leaves its
        // atom iterator exhausted after EOF and errors with "no atom pending read".
        if at_eof {
            self.open(&reopen_path)?;
        }

        let stream = self
            .stream
            .as_mut()
            .ok_or_else(|| AudioError::Seek("decoder is not open".to_string()))?;

        let target_ms = if duration_ms > 0 {
            position_ms.min(duration_ms)
        } else {
            position_ms
        };

        let target_time = Time::try_from_nanos_u128((target_ms as u128).saturating_mul(1_000_000))
            .ok_or_else(|| AudioError::Seek(format!("seek target {target_ms}ms out of range")))?;

        let seeked = stream
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Time {
                    time: target_time,
                    track_id: Some(stream.track_id),
                },
            )
            .map_err(|err| AudioError::Seek(format!("seek to {target_ms}ms failed: {err}")))?;

        stream.decoder.reset();

        let actual_ms = stream
            .time_base
            .and_then(|tb| tb.calc_time(seeked.actual_ts))
            .map(time_to_ms)
            .unwrap_or(target_ms);
        stream.at_eof = false;
        stream.last_timestamp_ms = actual_ms;

        Ok(actual_ms)
    }

    fn format_info(&self) -> Option<AudioFormatInfo> {
        self.stream.as_ref().map(|s| s.format_info)
    }
}

fn build_format_info(track: &Track, params: &AudioCodecParameters) -> AudioFormatInfo {
    let sample_rate_hz = params.sample_rate.unwrap_or(44_100).max(1);
    let channels = params
        .channels
        .as_ref()
        .map(|c| c.count())
        .unwrap_or(2)
        .max(1)
        .min(u16::MAX as usize) as u16;

    let duration_ms = match (track.duration, track.time_base) {
        (Some(dur), Some(tb)) => tb.calc_duration(dur).map(time_to_ms).unwrap_or(0),
        _ => match track.num_frames {
            Some(n_frames) => n_frames.saturating_mul(1_000) / sample_rate_hz as u64,
            None => 0,
        },
    };

    AudioFormatInfo {
        sample_rate_hz,
        channels,
        duration_ms,
    }
}

fn time_to_ms(time: Time) -> u64 {
    time.as_millis().max(0).min(u64::MAX as i128) as u64
}

fn map_symphonia_open_error(path: &Path, err: SymphoniaError) -> AudioError {
    match err {
        SymphoniaError::Unsupported(msg) => {
            AudioError::Unsupported(format!("{msg} in '{}'", path.display()))
        }
        SymphoniaError::IoError(io_err) => AudioError::Io(io_err),
        other => AudioError::Decode(format!(
            "failed to probe audio file '{}': {other}",
            path.display()
        )),
    }
}
