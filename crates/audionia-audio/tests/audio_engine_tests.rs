use std::f32::consts::PI;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use audionia_audio::{
    AudioChapterMarker, AudioDecoder, AudiobookPlayer, AudiobookSource, NullOutputSink,
    PlaybackState, SleepTimerSpec, SymphoniaDecoder, DEFAULT_SEEK_BACK_MS, DEFAULT_SEEK_FORWARD_MS,
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "audionia_audio_test_{prefix}_{}_{}",
            std::process::id(),
            nanos
        ));
        fs::create_dir_all(&dir).expect("create temp test dir");
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_sine_wav(path: &Path, sample_rate_hz: u32, channels: u16, freq_hz: f32, duration_ms: u64) {
    let total_frames = (sample_rate_hz as u64 * duration_ms / 1_000) as u32;
    let bits_per_sample: u16 = 16;
    let block_align = channels * (bits_per_sample / 8);
    let byte_rate = sample_rate_hz * block_align as u32;
    let data_bytes = total_frames * block_align as u32;
    let riff_size = 36 + data_bytes;

    let mut file = File::create(path).expect("create wav file");
    file.write_all(b"RIFF").unwrap();
    file.write_all(&riff_size.to_le_bytes()).unwrap();
    file.write_all(b"WAVE").unwrap();

    file.write_all(b"fmt ").unwrap();
    file.write_all(&16u32.to_le_bytes()).unwrap(); // PCM chunk size
    file.write_all(&1u16.to_le_bytes()).unwrap(); // PCM format
    file.write_all(&channels.to_le_bytes()).unwrap();
    file.write_all(&sample_rate_hz.to_le_bytes()).unwrap();
    file.write_all(&byte_rate.to_le_bytes()).unwrap();
    file.write_all(&block_align.to_le_bytes()).unwrap();
    file.write_all(&bits_per_sample.to_le_bytes()).unwrap();

    file.write_all(b"data").unwrap();
    file.write_all(&data_bytes.to_le_bytes()).unwrap();

    for frame in 0..total_frames {
        let t = frame as f32 / sample_rate_hz as f32;
        let sample = ((2.0 * PI * freq_hz * t).sin() * 0.5 * i16::MAX as f32) as i16;
        for _ in 0..channels {
            file.write_all(&sample.to_le_bytes()).unwrap();
        }
    }
    file.flush().unwrap();
}

fn wait_until<F>(timeout: Duration, mut pred: F) -> bool
where
    F: FnMut() -> bool,
{
    let start = Instant::now();
    while start.elapsed() < timeout {
        if pred() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn symphonia_decoder_opens_decodes_and_seeks_real_wav() {
    let dir = TempDir::new("decoder");
    let wav_path = dir.path().join("tone.wav");
    write_sine_wav(&wav_path, 44_100, 2, 440.0, 2_000);

    let mut decoder = SymphoniaDecoder::new();
    let info = decoder.open(&wav_path).expect("open valid wav");
    assert_eq!(info.sample_rate_hz, 44_100);
    assert_eq!(info.channels, 2);
    assert!((info.duration_ms as i64 - 2_000).abs() <= 20);
    assert_eq!(decoder.format_info(), Some(info));

    let mut total_frames = 0usize;
    let mut packets = 0usize;
    while let Some(pkt) = decoder.decode_next_packet().expect("decode packet") {
        assert_eq!(pkt.sample_rate_hz, 44_100);
        assert_eq!(pkt.channels, 2);
        assert!(pkt.samples_interleaved.iter().all(|s| s.is_finite()));
        total_frames += pkt.samples_interleaved.len() / 2;
        packets += 1;
    }
    assert!(packets > 0);
    assert!((total_frames as i64 - 88_200).abs() <= 2_048);

    // Seek to 1 second and confirm we decode packets starting near 1000ms.
    let actual_ms = decoder.seek_ms(1_000).expect("seek to 1000ms");
    assert!((actual_ms as i64 - 1_000).abs() <= 100);

    let pkt = decoder
        .decode_next_packet()
        .expect("decode after seek")
        .expect("packet exists after seek");
    assert!((pkt.timestamp_ms as i64 - 1_000).abs() <= 150);
}

#[test]
fn symphonia_decoder_rejects_corrupt_and_truncated_files_without_panicking() {
    let dir = TempDir::new("corrupt");

    let garbage_path = dir.path().join("garbage.mp3");
    fs::write(&garbage_path, b"this is definitely not an mp3 file at all!").unwrap();

    let mut decoder = SymphoniaDecoder::new();
    assert!(decoder.open(&garbage_path).is_err());

    let truncated_wav = dir.path().join("truncated.wav");
    fs::write(
        &truncated_wav,
        b"RIFF\x24\x00\x00\x00WAVEfmt \x10\x00\x00\x00",
    )
    .unwrap();
    let res = decoder.open(&truncated_wav);
    if res.is_ok() {
        // If header opens, decoding must return Ok(None) or Err cleanly.
        let _ = decoder.decode_next_packet();
    }
}

#[test]
fn audiobook_player_multifile_controls_and_chapters_work_headlessly() {
    let dir = TempDir::new("multifile");
    let ch1 = dir.path().join("01_opening.wav");
    let ch2 = dir.path().join("02_journey.wav");
    let ch3 = dir.path().join("03_finale.wav");

    write_sine_wav(&ch1, 22_050, 1, 330.0, 1_500);
    write_sine_wav(&ch2, 22_050, 1, 440.0, 1_500);
    write_sine_wav(&ch3, 22_050, 1, 550.0, 1_500);

    let mut player = AudiobookPlayer::new(Box::new(NullOutputSink::new()));

    let source = AudiobookSource::MultiFile {
        files: vec![ch1, ch2, ch3],
        chapter_titles: vec![
            "Opening".to_string(),
            "The Journey".to_string(),
            "Finale".to_string(),
        ],
    };
    player.load(source).expect("load multi-file audiobook");

    let snap = player.snapshot();
    assert_eq!(snap.chapter_count, 3);
    assert_eq!(snap.chapter_index, 0);
    assert_eq!(snap.chapter_title.as_deref(), Some("Opening"));
    assert!((snap.duration_ms as i64 - 4_500).abs() <= 60);

    player.set_speed(1.5).unwrap();
    player.set_volume(0.75).unwrap();
    player.set_sleep_timer(SleepTimerSpec::Minutes(15)).unwrap();

    player.play().unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        let s = player.snapshot();
        s.state == PlaybackState::Playing && s.position_ms > 0
    }));

    player.pause().unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        player.snapshot().state == PlaybackState::Paused
    }));

    let paused_snap = player.snapshot();
    assert!((paused_snap.speed - 1.5).abs() < 1e-4);
    assert!((paused_snap.volume - 0.75).abs() < 1e-4);
    assert_eq!(paused_snap.sleep_timer, SleepTimerSpec::Minutes(15));
    assert!(paused_snap.sleep_timer_remaining_ms.is_some());

    // Jump forward/backward between chapters.
    player.next_chapter().unwrap();
    let s = player.snapshot();
    assert_eq!(s.chapter_index, 1);
    assert_eq!(s.chapter_title.as_deref(), Some("The Journey"));

    player.next_chapter().unwrap();
    assert_eq!(player.snapshot().chapter_index, 2);

    player.previous_chapter().unwrap();
    assert_eq!(player.snapshot().chapter_index, 1);

    // Relative seek clamping (-15s clamps to 0, +30s clamps to duration).
    player
        .seek_relative_ms(-(DEFAULT_SEEK_BACK_MS as i64))
        .unwrap();
    assert_eq!(player.snapshot().position_ms, 0);

    player
        .seek_relative_ms(DEFAULT_SEEK_FORWARD_MS as i64)
        .unwrap();
    let end_pos = player.snapshot().position_ms;
    assert!((end_pos as i64 - player.snapshot().duration_ms as i64).abs() <= 150);

    // Seek explicitly into chapter 2, resume, and verify playback runs then stop/shutdown.
    player.seek_ms(1_800).unwrap();
    let after_seek = player.snapshot();
    assert_eq!(after_seek.chapter_index, 1);
    assert!((after_seek.position_ms as i64 - 1_800).abs() <= 150);

    player.resume().unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        player.snapshot().state == PlaybackState::Playing
    }));

    player.stop().unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        player.snapshot().state == PlaybackState::Stopped
    }));

    player.shutdown();
    assert_eq!(player.snapshot().state, PlaybackState::Stopped);
}

#[test]
fn audiobook_player_single_file_end_of_chapter_sleep_timer_pauses() {
    let dir = TempDir::new("singlefile");
    let wav = dir.path().join("book.wav");
    write_sine_wav(&wav, 22_050, 1, 440.0, 2_000);

    let mut player = AudiobookPlayer::new(Box::new(NullOutputSink::new()));
    let source = AudiobookSource::SingleFile {
        path: wav,
        chapters: vec![
            AudioChapterMarker {
                index: 0,
                title: "Part 1".to_string(),
                start_ms: 0,
                end_ms: Some(800),
            },
            AudioChapterMarker {
                index: 1,
                title: "Part 2".to_string(),
                start_ms: 800,
                end_ms: Some(2_000),
            },
        ],
    };

    player.load(source).expect("load single-file audiobook");
    player
        .set_sleep_timer(SleepTimerSpec::EndOfChapter)
        .unwrap();
    player.play().unwrap();

    // Wait for playback to cross 800ms boundary and auto-pause.
    assert!(wait_until(Duration::from_secs(4), || {
        let s = player.snapshot();
        s.chapter_index == 1
            && s.state == PlaybackState::Paused
            && s.sleep_timer == SleepTimerSpec::Off
    }));
    let snap = player.snapshot();
    assert_eq!(snap.chapter_index, 1);
    player.shutdown();
}
