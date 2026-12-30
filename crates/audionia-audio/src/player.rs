#[cfg(not(target_os = "android"))]
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(not(target_os = "android"))]
use rodio::buffer::SamplesBuffer;
#[cfg(not(target_os = "android"))]
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player as RodioPlayer};

use crate::symphonia_decoder::SymphoniaDecoder;
use crate::time_stretch::WsolaTimeStretcher;
use crate::{
    compute_seek_target_ms, AudioDecoder, AudioError, PlaybackSpeed, PlaybackState, SleepTimerSpec,
};

const WORKER_IDLE_POLL: Duration = Duration::from_millis(15);
const WORKER_PLAYING_POLL: Duration = Duration::from_millis(5);
const MAX_RODIO_QUEUED_BUFFERS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioChapterMarker {
    pub index: usize,
    pub title: String,
    pub start_ms: u64,
    pub end_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudiobookSource {
    SingleFile {
        path: PathBuf,
        chapters: Vec<AudioChapterMarker>,
    },
    MultiFile {
        files: Vec<PathBuf>,
        chapter_titles: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackSnapshot {
    pub state: PlaybackState,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub chapter_index: usize,
    pub chapter_count: usize,
    pub chapter_title: Option<String>,
    pub speed: f32,
    pub volume: f32,
    pub sleep_timer: SleepTimerSpec,
    pub sleep_timer_remaining_ms: Option<u64>,
    pub sample_rate_hz: u32,
    pub channels: u16,
}

impl Default for PlaybackSnapshot {
    fn default() -> Self {
        Self {
            state: PlaybackState::Stopped,
            position_ms: 0,
            duration_ms: 0,
            chapter_index: 0,
            chapter_count: 0,
            chapter_title: None,
            speed: 1.0,
            volume: 1.0,
            sleep_timer: SleepTimerSpec::Off,
            sleep_timer_remaining_ms: None,
            sample_rate_hz: 0,
            channels: 0,
        }
    }
}

/// Output sink abstraction so playback can target real audio hardware or headless tests.
pub trait AudioOutputSink: Send {
    fn push_samples(
        &mut self,
        samples_interleaved: &[f32],
        sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), AudioError>;
    fn set_volume(&mut self, volume: f32);
    fn pause(&mut self);
    fn resume(&mut self);
    fn clear(&mut self);
    fn queued_frames(&self) -> usize;
}

/// Hardware audio output sink backed by `rodio 0.23.0` (non-Android targets).
#[cfg(not(target_os = "android"))]
pub struct RodioOutputSink {
    _device_sink: MixerDeviceSink,
    player: RodioPlayer,
}

#[cfg(not(target_os = "android"))]
impl RodioOutputSink {
    pub fn try_new() -> Result<Self, AudioError> {
        let device_sink = DeviceSinkBuilder::open_default_sink().map_err(|err| {
            AudioError::Decode(format!("failed to open default audio output device: {err}"))
        })?;
        let player = RodioPlayer::connect_new(device_sink.mixer());
        Ok(Self {
            _device_sink: device_sink,
            player,
        })
    }
}

#[cfg(not(target_os = "android"))]
impl AudioOutputSink for RodioOutputSink {
    fn push_samples(
        &mut self,
        samples_interleaved: &[f32],
        sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), AudioError> {
        if samples_interleaved.is_empty() {
            return Ok(());
        }
        let ch = NonZero::new(channels)
            .ok_or_else(|| AudioError::Decode("audio packet reported 0 channels".to_string()))?;
        let sr = NonZero::new(sample_rate_hz)
            .ok_or_else(|| AudioError::Decode("audio packet reported 0 sample rate".to_string()))?;
        let buffer = SamplesBuffer::new(ch, sr, samples_interleaved.to_vec());
        self.player.append(buffer);
        Ok(())
    }

    fn set_volume(&mut self, volume: f32) {
        self.player.set_volume(sanitize_volume(volume));
    }

    fn pause(&mut self) {
        self.player.pause();
    }

    fn resume(&mut self) {
        self.player.play();
    }

    fn clear(&mut self) {
        self.player.clear();
    }

    fn queued_frames(&self) -> usize {
        self.player.len()
    }
}

/// Deterministic headless output sink for unit/integration tests without audio hardware.
#[derive(Debug, Default)]
pub struct NullOutputSink {
    pub volume: f32,
    pub paused: bool,
    pub total_samples_pushed: u64,
    pub total_frames_pushed: u64,
    pub clear_count: u64,
}

impl NullOutputSink {
    pub fn new() -> Self {
        Self {
            volume: 1.0,
            paused: false,
            total_samples_pushed: 0,
            total_frames_pushed: 0,
            clear_count: 0,
        }
    }
}

impl AudioOutputSink for NullOutputSink {
    fn push_samples(
        &mut self,
        samples_interleaved: &[f32],
        _sample_rate_hz: u32,
        channels: u16,
    ) -> Result<(), AudioError> {
        self.total_samples_pushed = self
            .total_samples_pushed
            .saturating_add(samples_interleaved.len() as u64);
        if channels > 0 {
            self.total_frames_pushed = self
                .total_frames_pushed
                .saturating_add((samples_interleaved.len() / channels as usize) as u64);
        }
        Ok(())
    }

    fn set_volume(&mut self, volume: f32) {
        self.volume = sanitize_volume(volume);
    }

    fn pause(&mut self) {
        self.paused = true;
    }

    fn resume(&mut self) {
        self.paused = false;
    }

    fn clear(&mut self) {
        self.clear_count = self.clear_count.saturating_add(1);
    }

    fn queued_frames(&self) -> usize {
        0
    }
}

enum PlayerCommand {
    Load(AudiobookSource, Sender<Result<(), AudioError>>),
    Play,
    Pause,
    Resume,
    Stop,
    SeekMs(u64, Sender<Result<(), AudioError>>),
    SeekRelativeMs(i64, Sender<Result<(), AudioError>>),
    NextChapter(Sender<Result<(), AudioError>>),
    PreviousChapter(Sender<Result<(), AudioError>>),
    SetSpeed(f32),
    SetVolume(f32),
    SetSleepTimer(SleepTimerSpec),
    Shutdown,
}

/// Non-blocking audiobook playback engine driven by a dedicated background thread.
///
/// Never accesses SQLite or UI types directly. All state queries read a cached snapshot.
pub struct AudiobookPlayer {
    tx: Option<Sender<PlayerCommand>>,
    snapshot: Arc<Mutex<PlaybackSnapshot>>,
    worker: Option<JoinHandle<()>>,
}

impl AudiobookPlayer {
    pub fn new(sink: Box<dyn AudioOutputSink>) -> Self {
        let (tx, rx) = mpsc::channel();
        let snapshot = Arc::new(Mutex::new(PlaybackSnapshot::default()));
        let snapshot_for_worker = Arc::clone(&snapshot);

        let worker = thread::Builder::new()
            .name("audionia-audio-player".to_string())
            .spawn(move || {
                let mut runner = PlayerWorker::new(sink, snapshot_for_worker);
                runner.run(rx);
            })
            .expect("failed to spawn audionia-audio-player thread");

        Self {
            tx: Some(tx),
            snapshot,
            worker: Some(worker),
        }
    }

    #[cfg(not(target_os = "android"))]
    pub fn with_default_output() -> Result<Self, AudioError> {
        let sink = RodioOutputSink::try_new()?;
        Ok(Self::new(Box::new(sink)))
    }

    #[cfg(target_os = "android")]
    pub fn with_default_output() -> Result<Self, AudioError> {
        Err(AudioError::Unsupported(
            "On Android, use AudioniaAudioService for foreground playback".to_string(),
        ))
    }

    pub fn load(&self, source: AudiobookSource) -> Result<(), AudioError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.send(PlayerCommand::Load(source, reply_tx))?;
        reply_rx
            .recv()
            .map_err(|_| AudioError::Decode("audio worker thread terminated".to_string()))?
    }

    pub fn play(&self) -> Result<(), AudioError> {
        self.send(PlayerCommand::Play)
    }

    pub fn pause(&self) -> Result<(), AudioError> {
        self.send(PlayerCommand::Pause)
    }

    pub fn resume(&self) -> Result<(), AudioError> {
        self.send(PlayerCommand::Resume)
    }

    pub fn stop(&self) -> Result<(), AudioError> {
        self.send(PlayerCommand::Stop)
    }

    pub fn seek_ms(&self, position_ms: u64) -> Result<(), AudioError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.send(PlayerCommand::SeekMs(position_ms, reply_tx))?;
        reply_rx
            .recv()
            .map_err(|_| AudioError::Seek("audio worker thread terminated".to_string()))?
    }

    pub fn seek_relative_ms(&self, delta_ms: i64) -> Result<(), AudioError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.send(PlayerCommand::SeekRelativeMs(delta_ms, reply_tx))?;
        reply_rx
            .recv()
            .map_err(|_| AudioError::Seek("audio worker thread terminated".to_string()))?
    }

    pub fn next_chapter(&self) -> Result<(), AudioError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.send(PlayerCommand::NextChapter(reply_tx))?;
        reply_rx
            .recv()
            .map_err(|_| AudioError::Seek("audio worker thread terminated".to_string()))?
    }

    pub fn previous_chapter(&self) -> Result<(), AudioError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.send(PlayerCommand::PreviousChapter(reply_tx))?;
        reply_rx
            .recv()
            .map_err(|_| AudioError::Seek("audio worker thread terminated".to_string()))?
    }

    pub fn set_speed(&self, speed: f32) -> Result<(), AudioError> {
        let speed = PlaybackSpeed::clamped(speed).value();
        self.send(PlayerCommand::SetSpeed(speed))
    }

    pub fn set_volume(&self, volume: f32) -> Result<(), AudioError> {
        self.send(PlayerCommand::SetVolume(sanitize_volume(volume)))
    }

    pub fn set_sleep_timer(&self, spec: SleepTimerSpec) -> Result<(), AudioError> {
        self.send(PlayerCommand::SetSleepTimer(spec))
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        self.snapshot
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    pub fn shutdown(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(PlayerCommand::Shutdown);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }

    fn send(&self, cmd: PlayerCommand) -> Result<(), AudioError> {
        let tx = self
            .tx
            .as_ref()
            .ok_or_else(|| AudioError::Decode("player has been shut down".to_string()))?;
        tx.send(cmd)
            .map_err(|_| AudioError::Decode("audio worker thread terminated".to_string()))
    }
}

impl Drop for AudiobookPlayer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct LoadedTrack {
    path: PathBuf,
    title: String,
    offset_ms: u64,
}

enum LoadedLayout {
    SingleFile { chapters: Vec<AudioChapterMarker> },
    MultiFile { tracks: Vec<LoadedTrack> },
}

struct PlayerWorker {
    sink: Box<dyn AudioOutputSink>,
    decoder: SymphoniaDecoder,
    stretcher: Option<WsolaTimeStretcher>,
    snapshot_out: Arc<Mutex<PlaybackSnapshot>>,
    layout: Option<LoadedLayout>,
    active_track_idx: usize,
    state: PlaybackState,
    position_ms: u64,
    duration_ms: u64,
    chapter_index: usize,
    speed: f32,
    volume: f32,
    sleep_timer: SleepTimerSpec,
    sleep_deadline: Option<Instant>,
    sample_rate_hz: u32,
    channels: u16,
}

impl PlayerWorker {
    fn new(sink: Box<dyn AudioOutputSink>, snapshot_out: Arc<Mutex<PlaybackSnapshot>>) -> Self {
        Self {
            sink,
            decoder: SymphoniaDecoder::new(),
            stretcher: None,
            snapshot_out,
            layout: None,
            active_track_idx: 0,
            state: PlaybackState::Stopped,
            position_ms: 0,
            duration_ms: 0,
            chapter_index: 0,
            speed: 1.0,
            volume: 1.0,
            sleep_timer: SleepTimerSpec::Off,
            sleep_deadline: None,
            sample_rate_hz: 0,
            channels: 0,
        }
    }

    fn run(&mut self, rx: Receiver<PlayerCommand>) {
        loop {
            let timeout = if self.state == PlaybackState::Playing {
                WORKER_PLAYING_POLL
            } else {
                WORKER_IDLE_POLL
            };

            match rx.recv_timeout(timeout) {
                Ok(cmd) => {
                    if self.handle_command(cmd) {
                        break;
                    }
                    // Drain any queued commands before decoding more audio.
                    let mut should_exit = false;
                    while let Ok(next_cmd) = rx.try_recv() {
                        if self.handle_command(next_cmd) {
                            should_exit = true;
                            break;
                        }
                    }
                    if should_exit {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }

            if self.state == PlaybackState::Playing {
                self.tick_sleep_timer();
                if self.state == PlaybackState::Playing {
                    self.pump_audio();
                }
            }
            self.publish_snapshot();
        }

        self.sink.clear();
        self.state = PlaybackState::Stopped;
        self.publish_snapshot();
    }

    fn handle_command(&mut self, cmd: PlayerCommand) -> bool {
        match cmd {
            PlayerCommand::Load(source, reply) => {
                let res = self.load_source(source);
                self.publish_snapshot();
                let _ = reply.send(res);
            }
            PlayerCommand::Play => {
                if self.layout.is_some() {
                    self.sink.resume();
                    self.state = PlaybackState::Playing;
                }
            }
            PlayerCommand::Pause => {
                if self.state == PlaybackState::Playing {
                    self.sink.pause();
                    self.state = PlaybackState::Paused;
                }
            }
            PlayerCommand::Resume => {
                if self.layout.is_some() && self.state == PlaybackState::Paused {
                    self.sink.resume();
                    self.state = PlaybackState::Playing;
                }
            }
            PlayerCommand::Stop => {
                self.sink.clear();
                self.sink.pause();
                self.position_ms = 0;
                self.chapter_index = 0;
                if let Some(stretcher) = self.stretcher.as_mut() {
                    stretcher.reset();
                }
                let _ = self.seek_internal(0);
                self.state = PlaybackState::Stopped;
            }
            PlayerCommand::SeekMs(pos, reply) => {
                let res = self.seek_internal(pos).map(|_| ());
                self.publish_snapshot();
                let _ = reply.send(res);
            }
            PlayerCommand::SeekRelativeMs(delta, reply) => {
                let target = compute_seek_target_ms(self.position_ms, delta, self.duration_ms);
                let res = self.seek_internal(target).map(|_| ());
                self.publish_snapshot();
                let _ = reply.send(res);
            }
            PlayerCommand::NextChapter(reply) => {
                let res = self.jump_chapter_delta(1);
                self.publish_snapshot();
                let _ = reply.send(res);
            }
            PlayerCommand::PreviousChapter(reply) => {
                let res = self.jump_chapter_delta(-1);
                self.publish_snapshot();
                let _ = reply.send(res);
            }
            PlayerCommand::SetSpeed(speed) => {
                self.speed = PlaybackSpeed::clamped(speed).value();
                if let Some(stretcher) = self.stretcher.as_mut() {
                    stretcher.set_speed(self.speed);
                }
            }
            PlayerCommand::SetVolume(volume) => {
                self.volume = sanitize_volume(volume);
                self.sink.set_volume(self.volume);
            }
            PlayerCommand::SetSleepTimer(spec) => {
                self.sleep_timer = spec;
                self.sleep_deadline = match spec {
                    SleepTimerSpec::Minutes(mins) => {
                        Some(Instant::now() + Duration::from_secs((mins as u64).saturating_mul(60)))
                    }
                    _ => None,
                };
            }
            PlayerCommand::Shutdown => {
                self.sink.clear();
                self.state = PlaybackState::Stopped;
                self.publish_snapshot();
                return true;
            }
        }
        self.publish_snapshot();
        false
    }

    fn load_source(&mut self, source: AudiobookSource) -> Result<(), AudioError> {
        self.state = PlaybackState::Loading;
        self.publish_snapshot();

        self.sink.clear();
        self.stretcher = None;
        self.active_track_idx = 0;
        self.position_ms = 0;
        self.chapter_index = 0;

        match source {
            AudiobookSource::SingleFile { path, mut chapters } => {
                let info = match self.decoder.open(&path) {
                    Ok(info) => info,
                    Err(err) => {
                        self.state = PlaybackState::Error(err.to_string());
                        self.layout = None;
                        self.duration_ms = 0;
                        return Err(err);
                    }
                };

                if chapters.is_empty() {
                    let title = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Chapter 1")
                        .to_string();
                    chapters.push(AudioChapterMarker {
                        index: 0,
                        title,
                        start_ms: 0,
                        end_ms: (info.duration_ms > 0).then_some(info.duration_ms),
                    });
                }

                self.sample_rate_hz = info.sample_rate_hz;
                self.channels = info.channels;
                self.duration_ms = info.duration_ms;
                self.stretcher = Some(WsolaTimeStretcher::new(
                    info.sample_rate_hz,
                    info.channels,
                    self.speed,
                ));
                self.layout = Some(LoadedLayout::SingleFile { chapters });
                self.state = PlaybackState::Paused;
                Ok(())
            }
            AudiobookSource::MultiFile {
                files,
                chapter_titles,
            } => {
                if files.is_empty() {
                    let err = AudioError::Unsupported("no audio files provided".to_string());
                    self.state = PlaybackState::Error(err.to_string());
                    return Err(err);
                }

                let mut tracks = Vec::with_capacity(files.len());
                let mut offset_ms = 0u64;
                let mut probe_decoder = SymphoniaDecoder::new();

                for (idx, path) in files.into_iter().enumerate() {
                    let info = match probe_decoder.open(&path) {
                        Ok(info) => info,
                        Err(err) => {
                            self.state = PlaybackState::Error(err.to_string());
                            self.layout = None;
                            self.duration_ms = 0;
                            return Err(err);
                        }
                    };
                    let title = chapter_titles
                        .get(idx)
                        .cloned()
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(|| default_chapter_title(&path, idx));
                    tracks.push(LoadedTrack {
                        path,
                        title,
                        offset_ms,
                    });
                    offset_ms = offset_ms.saturating_add(info.duration_ms);
                }

                let first_info = self.decoder.open(&tracks[0].path)?;
                self.sample_rate_hz = first_info.sample_rate_hz;
                self.channels = first_info.channels;
                self.duration_ms = offset_ms;
                self.stretcher = Some(WsolaTimeStretcher::new(
                    first_info.sample_rate_hz,
                    first_info.channels,
                    self.speed,
                ));
                self.layout = Some(LoadedLayout::MultiFile { tracks });
                self.state = PlaybackState::Paused;
                Ok(())
            }
        }
    }

    fn seek_internal(&mut self, requested_ms: u64) -> Result<u64, AudioError> {
        let Some(layout) = self.layout.as_ref() else {
            return Ok(0);
        };

        let clamped_ms = if self.duration_ms > 0 {
            requested_ms.min(self.duration_ms)
        } else {
            requested_ms
        };

        self.sink.clear();

        match layout {
            LoadedLayout::SingleFile { chapters, .. } => {
                let actual = self.decoder.seek_ms(clamped_ms)?;
                self.position_ms = actual;
                self.chapter_index = chapter_index_for_position(chapters, actual);
                if let Some(stretcher) = self.stretcher.as_mut() {
                    stretcher.reset();
                }
                Ok(actual)
            }
            LoadedLayout::MultiFile { tracks, .. } => {
                let target_idx = track_index_for_position(tracks, clamped_ms);
                let track = &tracks[target_idx];
                let local_ms = clamped_ms.saturating_sub(track.offset_ms);

                if target_idx != self.active_track_idx {
                    let info = self.decoder.open(&track.path)?;
                    self.sample_rate_hz = info.sample_rate_hz;
                    self.channels = info.channels;
                    self.active_track_idx = target_idx;
                    self.stretcher = Some(WsolaTimeStretcher::new(
                        info.sample_rate_hz,
                        info.channels,
                        self.speed,
                    ));
                }

                let actual_local = self.decoder.seek_ms(local_ms)?;
                let actual_global = track.offset_ms.saturating_add(actual_local);
                self.position_ms = actual_global;
                self.chapter_index = target_idx;
                if let Some(stretcher) = self.stretcher.as_mut() {
                    stretcher.reset();
                }
                Ok(actual_global)
            }
        }
    }

    fn jump_chapter_delta(&mut self, delta: isize) -> Result<(), AudioError> {
        let target_start_ms = match self.layout.as_ref() {
            Some(LoadedLayout::SingleFile { chapters, .. }) => {
                if chapters.is_empty() {
                    return Ok(());
                }
                let next_idx = if delta >= 0 {
                    (self.chapter_index + delta as usize).min(chapters.len() - 1)
                } else {
                    self.chapter_index.saturating_sub(delta.unsigned_abs())
                };
                chapters[next_idx].start_ms
            }
            Some(LoadedLayout::MultiFile { tracks, .. }) => {
                if tracks.is_empty() {
                    return Ok(());
                }
                let next_idx = if delta >= 0 {
                    (self.chapter_index + delta as usize).min(tracks.len() - 1)
                } else {
                    self.chapter_index.saturating_sub(delta.unsigned_abs())
                };
                tracks[next_idx].offset_ms
            }
            None => return Ok(()),
        };

        self.seek_internal(target_start_ms)?;
        Ok(())
    }

    fn tick_sleep_timer(&mut self) {
        if let Some(deadline) = self.sleep_deadline {
            if Instant::now() >= deadline {
                self.sink.pause();
                self.state = PlaybackState::Paused;
                self.sleep_timer = SleepTimerSpec::Off;
                self.sleep_deadline = None;
            }
        }
    }

    fn pump_audio(&mut self) {
        if self.sink.queued_frames() >= MAX_RODIO_QUEUED_BUFFERS {
            return;
        }

        let prev_chapter = self.chapter_index;

        match self.decoder.decode_next_packet() {
            Ok(Some(packet)) => {
                self.sample_rate_hz = packet.sample_rate_hz;
                self.channels = packet.channels;

                let recreate_stretcher = self
                    .stretcher
                    .as_ref()
                    .map(|s| {
                        s.sample_rate_hz() != packet.sample_rate_hz
                            || s.channels() != packet.channels
                    })
                    .unwrap_or(true);
                if recreate_stretcher {
                    self.stretcher = Some(WsolaTimeStretcher::new(
                        packet.sample_rate_hz,
                        packet.channels,
                        self.speed,
                    ));
                }

                let processed = match self.stretcher.as_mut() {
                    Some(stretcher) => stretcher.process(&packet.samples_interleaved),
                    None => packet.samples_interleaved,
                };

                if !processed.is_empty() {
                    if let Err(err) =
                        self.sink
                            .push_samples(&processed, packet.sample_rate_hz, packet.channels)
                    {
                        self.state = PlaybackState::Error(err.to_string());
                        return;
                    }
                }

                self.update_position_from_packet(packet.timestamp_ms);

                // Trigger end-of-chapter sleep timer if a SingleFile chapter boundary was crossed.
                if self.sleep_timer == SleepTimerSpec::EndOfChapter
                    && self.chapter_index > prev_chapter
                {
                    self.sink.pause();
                    self.state = PlaybackState::Paused;
                    self.sleep_timer = SleepTimerSpec::Off;
                    self.sleep_deadline = None;
                }
            }
            Ok(None) => {
                // Flush remaining stretched samples for the current file.
                if let Some(stretcher) = self.stretcher.as_mut() {
                    let tail = stretcher.flush();
                    if !tail.is_empty() && self.sample_rate_hz > 0 && self.channels > 0 {
                        let _ = self
                            .sink
                            .push_samples(&tail, self.sample_rate_hz, self.channels);
                    }
                }
                self.handle_eof();
            }
            Err(err) => {
                tracing::warn!(error = %err, "audio decode error during playback");
                self.sink.pause();
                self.state = PlaybackState::Error(err.to_string());
            }
        }
    }

    fn update_position_from_packet(&mut self, packet_timestamp_ms: u64) {
        match self.layout.as_ref() {
            Some(LoadedLayout::SingleFile { chapters, .. }) => {
                self.position_ms = packet_timestamp_ms;
                self.chapter_index = chapter_index_for_position(chapters, packet_timestamp_ms);
            }
            Some(LoadedLayout::MultiFile { tracks, .. }) => {
                if let Some(track) = tracks.get(self.active_track_idx) {
                    self.position_ms = track.offset_ms.saturating_add(packet_timestamp_ms);
                    self.chapter_index = self.active_track_idx;
                }
            }
            None => {}
        }
    }

    fn handle_eof(&mut self) {
        let next_multi_track = match self.layout.as_ref() {
            Some(LoadedLayout::MultiFile { tracks, .. })
                if self.active_track_idx + 1 < tracks.len() =>
            {
                Some(self.active_track_idx + 1)
            }
            _ => None,
        };

        if let Some(next_idx) = next_multi_track {
            let next_path = match self.layout.as_ref() {
                Some(LoadedLayout::MultiFile { tracks, .. }) => tracks[next_idx].path.clone(),
                _ => return,
            };
            let next_offset = match self.layout.as_ref() {
                Some(LoadedLayout::MultiFile { tracks, .. }) => tracks[next_idx].offset_ms,
                _ => 0,
            };

            match self.decoder.open(&next_path) {
                Ok(info) => {
                    self.active_track_idx = next_idx;
                    self.chapter_index = next_idx;
                    self.position_ms = next_offset;
                    self.sample_rate_hz = info.sample_rate_hz;
                    self.channels = info.channels;
                    self.stretcher = Some(WsolaTimeStretcher::new(
                        info.sample_rate_hz,
                        info.channels,
                        self.speed,
                    ));

                    if self.sleep_timer == SleepTimerSpec::EndOfChapter {
                        self.sink.pause();
                        self.state = PlaybackState::Paused;
                        self.sleep_timer = SleepTimerSpec::Off;
                        self.sleep_deadline = None;
                    }
                }
                Err(err) => {
                    self.state = PlaybackState::Error(err.to_string());
                }
            }
        } else {
            self.position_ms = self.duration_ms;
            self.state = PlaybackState::Stopped;
            if self.sleep_timer == SleepTimerSpec::EndOfChapter {
                self.sleep_timer = SleepTimerSpec::Off;
                self.sleep_deadline = None;
            }
        }
    }

    fn publish_snapshot(&self) {
        let (chapter_count, chapter_title) = match self.layout.as_ref() {
            Some(LoadedLayout::SingleFile { chapters, .. }) => (
                chapters.len(),
                chapters.get(self.chapter_index).map(|c| c.title.clone()),
            ),
            Some(LoadedLayout::MultiFile { tracks, .. }) => (
                tracks.len(),
                tracks.get(self.chapter_index).map(|t| t.title.clone()),
            ),
            None => (0, None),
        };

        let sleep_timer_remaining_ms = self.sleep_deadline.map(|deadline| {
            deadline
                .saturating_duration_since(Instant::now())
                .as_millis() as u64
        });

        let snapshot = PlaybackSnapshot {
            state: self.state.clone(),
            position_ms: self.position_ms,
            duration_ms: self.duration_ms,
            chapter_index: self.chapter_index,
            chapter_count,
            chapter_title,
            speed: self.speed,
            volume: self.volume,
            sleep_timer: self.sleep_timer,
            sleep_timer_remaining_ms,
            sample_rate_hz: self.sample_rate_hz,
            channels: self.channels,
        };

        if let Ok(mut guard) = self.snapshot_out.lock() {
            *guard = snapshot;
        }
    }
}

fn sanitize_volume(volume: f32) -> f32 {
    if !volume.is_finite() {
        1.0
    } else {
        volume.clamp(0.0, 2.0)
    }
}

fn default_chapter_title(path: &Path, idx: usize) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| format!("Chapter {}", idx + 1))
}

fn chapter_index_for_position(chapters: &[AudioChapterMarker], pos_ms: u64) -> usize {
    if chapters.is_empty() {
        return 0;
    }
    let mut current = 0;
    for (idx, chapter) in chapters.iter().enumerate() {
        if pos_ms >= chapter.start_ms {
            current = idx;
        } else {
            break;
        }
    }
    current
}

fn track_index_for_position(tracks: &[LoadedTrack], global_pos_ms: u64) -> usize {
    if tracks.is_empty() {
        return 0;
    }
    let mut current = 0;
    for (idx, track) in tracks.iter().enumerate() {
        if global_pos_ms >= track.offset_ms {
            current = idx;
        } else {
            break;
        }
    }
    current
}
