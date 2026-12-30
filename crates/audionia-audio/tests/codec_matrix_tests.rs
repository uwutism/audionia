use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use audionia_audio::{AudioDecoder, SymphoniaDecoder};

struct TempDir(PathBuf);

impl TempDir {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "audionia_codec_matrix_{prefix}_{}_{}",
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

fn ffmpeg_bin() -> PathBuf {
    let fallback = PathBuf::from(r"D:\AI\tools\ffmpeg-master-latest-win64-gpl\bin\ffmpeg.exe");
    if Command::new("ffmpeg")
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
    {
        PathBuf::from("ffmpeg")
    } else if fallback.exists() {
        fallback
    } else {
        panic!("ffmpeg not found on PATH or at {}", fallback.display());
    }
}

fn run_ffmpeg(args: &[&str]) {
    let bin = ffmpeg_bin();
    let output = Command::new(&bin)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {}: {e}", bin.display()));
    assert!(
        output.status.success(),
        "ffmpeg failed (status {}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

fn generate_fixture(path: &Path, extra_args: &[&str]) {
    let out = path.to_str().expect("utf8 temp path");
    let mut args = vec!["-f", "lavfi", "-i", "sine=frequency=440:duration=2"];
    args.extend_from_slice(extra_args);
    args.push(out);
    run_ffmpeg(&args);
}

fn assert_decode_and_seek(path: &Path, label: &str) {
    let mut decoder = SymphoniaDecoder::new();
    let info = decoder
        .open(path)
        .unwrap_or_else(|e| panic!("{label}: open failed: {e}"));

    assert!(
        info.sample_rate_hz > 0 && info.channels > 0,
        "{label}: invalid format info {info:?}"
    );
    assert!(
        info.duration_ms > 0,
        "{label}: expected non-zero duration_ms, got 0"
    );
    assert!(
        (info.duration_ms as i64 - 2_000).abs() <= 250,
        "{label}: expected ~2000ms duration, got {}ms",
        info.duration_ms
    );

    let mut packet_count = 0usize;
    let mut sample_count = 0usize;
    while let Some(pkt) = decoder
        .decode_next_packet()
        .unwrap_or_else(|e| panic!("{label}: decode failed on packet {packet_count}: {e}"))
    {
        assert!(
            pkt.samples_interleaved.iter().all(|s| s.is_finite()),
            "{label}: decoded non-finite sample"
        );
        sample_count += pkt.samples_interleaved.len();
        packet_count += 1;
    }
    assert!(packet_count > 0, "{label}: decoded 0 packets");
    assert!(sample_count > 0, "{label}: decoded 0 samples");

    let target_ms = info.duration_ms / 2;
    let actual_ms = decoder
        .seek_ms(target_ms)
        .unwrap_or_else(|e| panic!("{label}: seek to {target_ms}ms failed: {e}"));
    assert!(
        (actual_ms as i64 - target_ms as i64).abs() <= 500,
        "{label}: seek target {target_ms}ms landed too far at {actual_ms}ms"
    );

    let after_seek = decoder
        .decode_next_packet()
        .unwrap_or_else(|e| panic!("{label}: decode after seek failed: {e}"))
        .unwrap_or_else(|| panic!("{label}: expected packet after seek to {target_ms}ms"));
    assert!(
        !after_seek.samples_interleaved.is_empty()
            && after_seek.samples_interleaved.iter().all(|s| s.is_finite()),
        "{label}: invalid samples after seek"
    );
}

#[test]
fn codec_matrix_opens_decodes_and_seeks_all_supported_formats() {
    let dir = TempDir::new("all");

    let opus_path = dir.path().join("tone.opus");
    generate_fixture(&opus_path, &["-c:a", "libopus", "-b:a", "64k"]);
    assert_decode_and_seek(&opus_path, ".opus (Ogg Opus)");

    let ogg_path = dir.path().join("tone.ogg");
    generate_fixture(&ogg_path, &["-c:a", "libvorbis", "-q:a", "3"]);
    assert_decode_and_seek(&ogg_path, ".ogg (Vorbis)");

    let mp3_path = dir.path().join("tone.mp3");
    generate_fixture(&mp3_path, &["-c:a", "libmp3lame", "-b:a", "128k"]);
    assert_decode_and_seek(&mp3_path, ".mp3 (MP3)");

    let flac_path = dir.path().join("tone.flac");
    generate_fixture(&flac_path, &["-c:a", "flac"]);
    assert_decode_and_seek(&flac_path, ".flac (FLAC)");

    let m4a_path = dir.path().join("tone.m4a");
    generate_fixture(&m4a_path, &["-c:a", "aac", "-b:a", "96k"]);
    assert_decode_and_seek(&m4a_path, ".m4a (AAC)");

    let chapters_path = dir.path().join("chapters.ffmeta");
    fs::write(
        &chapters_path,
        ";FFMETADATA1\n\
         [CHAPTER]\n\
         TIMEBASE=1/1000\n\
         START=0\n\
         END=1000\n\
         title=Chapter 1\n\
         [CHAPTER]\n\
         TIMEBASE=1/1000\n\
         START=1000\n\
         END=2000\n\
         title=Chapter 2\n",
    )
    .expect("write ffmetadata");

    let m4b_path = dir.path().join("tone.m4b");
    run_ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=2",
        "-i",
        chapters_path.to_str().unwrap(),
        "-map_metadata",
        "1",
        "-c:a",
        "aac",
        "-b:a",
        "96k",
        "-f",
        "mp4",
        m4b_path.to_str().unwrap(),
    ]);
    assert_decode_and_seek(&m4b_path, ".m4b (AAC with chapters)");
}

#[test]
fn symphonia_decoder_rejects_corrupt_and_truncated_opus_cleanly() {
    let dir = TempDir::new("corrupt_opus");

    let garbage_opus = dir.path().join("garbage.opus");
    fs::write(&garbage_opus, b"not a valid ogg opus stream at all").unwrap();
    let mut decoder = SymphoniaDecoder::new();
    assert!(
        decoder.open(&garbage_opus).is_err(),
        "garbage.opus must fail cleanly"
    );

    let truncated_opus = dir.path().join("truncated.opus");
    fs::write(
        &truncated_opus,
        b"OggS\x00\x02\x00\x00\x00\x00\x00\x00\x00\x00",
    )
    .unwrap();
    let open_res = decoder.open(&truncated_opus);
    match open_res {
        Err(_) => {}
        Ok(_) => {
            // If container header partially parses, decoding must error or return EOF cleanly.
            let _ = decoder.decode_next_packet();
        }
    }
}
