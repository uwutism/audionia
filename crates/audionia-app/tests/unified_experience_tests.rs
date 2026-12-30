use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use audionia_app::AudioniaApp;
use audionia_domain::{
    ConfidenceBand, ContentHint, Edition, EditionId, EditionKind, ExperienceMode,
    ListeningProgress, MediaAsset, MediaAssetId, MediaFormat, ReadingProgress, SyncSource,
};
use audionia_sync::{AsrTranscriber, SyncError, TranscriptSegment};
use chrono::Utc;

/// Deterministic test double implementing `AsrTranscriber` so the end-to-end
/// unified experience test runs offline with reproducible timestamps.
struct DeterministicTestTranscriber {
    segments: Vec<TranscriptSegment>,
}

impl AsrTranscriber for DeterministicTestTranscriber {
    fn id(&self) -> &'static str {
        "deterministic_test_asr"
    }

    fn model_version(&self) -> Option<&str> {
        Some("test-v1")
    }

    fn transcribe_file(
        &self,
        _audio_path: &Path,
        _language: Option<&str>,
        _cancel: &AtomicBool,
    ) -> Result<Vec<TranscriptSegment>, SyncError> {
        Ok(self.segments.clone())
    }
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("{prefix}_{}_{}", std::process::id(), nanos));
        fs::create_dir_all(&path).expect("create temp test dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Writes a valid 16-bit mono PCM WAV file containing a quiet 440 Hz tone.
fn write_test_wav(path: &Path, sample_rate: u32, duration_ms: u32) {
    let num_samples = (sample_rate as u64 * duration_ms as u64 / 1000) as u32;
    let data_bytes = num_samples * 2;
    let riff_size = 36 + data_bytes;

    let mut buf = Vec::with_capacity((44 + data_bytes) as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes()); // PCM chunk size
    buf.extend_from_slice(&1u16.to_le_bytes()); // audio format = PCM
    buf.extend_from_slice(&1u16.to_le_bytes()); // channels = 1
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&(sample_rate * 2).to_le_bytes()); // byte rate
    buf.extend_from_slice(&2u16.to_le_bytes()); // block align
    buf.extend_from_slice(&16u16.to_le_bytes()); // bits per sample
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());

    for i in 0..num_samples {
        let t = i as f32 / sample_rate as f32;
        let sample = (t * 440.0 * std::f32::consts::TAU).sin() * 0.1;
        let pcm = (sample * i16::MAX as f32) as i16;
        buf.extend_from_slice(&pcm.to_le_bytes());
    }

    fs::write(path, buf).expect("write test wav");
}

#[tokio::test]
async fn unified_experience_end_to_end() {
    let temp = TempDirGuard::new("audionia_unified_e2e");
    let ebook_path = temp.path().join("Glass Compass.txt");
    let audio_path = temp.path().join("Glass Compass.wav");

    let ebook_text = "\
Chapter 1 Departure

The harbor bells rang at dawn across the frozen water. Maya checked her brass compass before stepping aboard the ship.

Chapter 2 Open Sea

Cold wind filled the canvas sails as the lighthouse faded behind the fog. She opened the leather journal and marked the first course.
";
    fs::write(&ebook_path, ebook_text).expect("write test txt");
    write_test_wav(&audio_path, 16_000, 2_000);

    let app = AudioniaApp::open_in_memory()
        .await
        .expect("open in-memory app");
    let cancel = AtomicBool::new(false);

    // 1. Register library root and scan real files from disk.
    let root = app
        .library()
        .add_local_root(&temp.path().to_string_lossy(), ContentHint::Mixed)
        .await
        .expect("add local root");

    let report = app
        .library()
        .scan_root(&root, &cancel, |_| {})
        .await
        .expect("scan root");
    assert_eq!(
        report.indexed, 1,
        "expected txt ebook to be indexed by scanner"
    );

    let works = app.library().list_works().await.expect("list works");
    assert!(!works.is_empty());

    let mut ebook_edition = None;
    for work in &works {
        for ed in app
            .library()
            .list_editions_for_work(work.id)
            .await
            .expect("list editions")
        {
            if ed.kind == EditionKind::Ebook {
                ebook_edition = Some(ed);
            }
        }
    }

    let ebook = ebook_edition.expect("scanned ebook edition");
    let work_id = ebook.work_id;

    // Register the generated WAV fixture as an Audiobook edition linked to the scanned work
    // (`.wav` is decoded by SymphoniaDecoder for deterministic tests but is not a library scan extension).
    let now = chrono::Utc::now();
    let audio = Edition {
        id: EditionId::new(),
        work_id,
        kind: EditionKind::Audiobook,
        format: MediaFormat::Mp3,
        title: "Glass Compass (Test Audio)".to_string(),
        language: Some("en".to_string()),
        publisher: None,
        isbn: None,
        narrator: Some("Test Narrator".to_string()),
        is_abridged: false,
        total_duration_ms: Some(2_000),
        page_count: None,
        content_fingerprint: None,
        created_at: now,
        updated_at: now,
    };
    let wav_size = fs::metadata(&audio_path).expect("wav metadata").len();
    let audio_asset = MediaAsset {
        id: MediaAssetId::new(),
        edition_id: audio.id,
        library_root_id: Some(root.id),
        file_path: audio_path.to_string_lossy().to_string(),
        file_format: MediaFormat::Mp3,
        file_size_bytes: wav_size,
        modified_ns: 0,
        sequence_index: 0,
        duration_ms: Some(2_000),
        bitrate_kbps: None,
        sample_rate_hz: Some(16_000),
        channels: Some(1),
        content_hash: None,
        is_available: true,
        created_at: now,
        updated_at: now,
    };
    let work_record = app
        .library()
        .list_works()
        .await
        .unwrap()
        .into_iter()
        .find(|w| w.id == work_id)
        .unwrap();
    app.library()
        .register_work_with_editions(&work_record, &[audio.clone()])
        .await
        .expect("register audio edition");
    app.library()
        .register_media_asset(&audio_asset)
        .await
        .expect("register audio media asset");

    // 2. Open ebook via ReaderService (triggers lazy parsing + DB persistence).
    let opened = app
        .reader()
        .open_ebook_edition(work_id, ebook.id)
        .await
        .expect("open ebook edition");
    assert_eq!(opened.chapters.len(), 2);
    assert!(!opened.is_scanned_pdf);
    assert_eq!(opened.current_chapter_id, Some(opened.chapters[0].id));
    assert!(!opened.text_blocks.is_empty());

    let search_hits = app
        .reader()
        .search_in_edition(ebook.id, "compass", 10)
        .await
        .expect("search in edition");
    assert_eq!(search_hits.len(), 1);

    let ch1 = &opened.chapters[0];
    let ch2 = &opened.chapters[1];
    let ch1_block = opened.text_blocks[0].id;

    // 3. Add a bookmark via ReaderService and verify it persists.
    let bookmark = app
        .reader()
        .add_bookmark(
            work_id,
            ebook.id,
            Some(ch1.id),
            Some(ch1_block),
            Some(12),
            Some("harbor bells".to_string()),
            Some("Opening scene".to_string()),
        )
        .await
        .expect("add bookmark");
    let bookmarks = app
        .library()
        .list_bookmarks_for_work(work_id)
        .await
        .expect("list bookmarks");
    assert_eq!(bookmarks.len(), 1);
    assert_eq!(bookmarks[0].id, bookmark.id);

    // 4. Build AudiobookSource via AudioService and load into headless player.
    let (source, _audio_chapters) = app
        .audio()
        .build_audiobook_source(audio.id)
        .await
        .expect("build audiobook source");
    let mut player = app.audio().create_headless_player();
    app.audio()
        .load_source(&player, source)
        .expect("load audio source");
    let snap = player.snapshot();
    assert!(snap.duration_ms > 0, "expected decoded WAV duration > 0");
    player.shutdown();

    // 5. Run Metadata fallback sync.
    assert!(!app
        .sync()
        .has_sync_mapping_for_work(work_id)
        .await
        .expect("has_sync_mapping_for_work before sync"));
    let (meta_mapping, meta_segments) = app
        .sync()
        .run_metadata_sync(work_id, ebook.id, audio.id, &cancel)
        .await
        .expect("run metadata sync");
    assert_eq!(meta_mapping.provider_id, "metadata");
    assert!(meta_mapping.overall_confidence <= 0.45);
    assert_eq!(meta_segments.len(), 2);
    assert!(app
        .sync()
        .has_sync_mapping_for_work(work_id)
        .await
        .expect("has_sync_mapping_for_work after sync"));

    // 6. Apply a manual override before running ASR sync to verify merge precedence.
    let override_seg = app
        .sync()
        .apply_manual_override(
            meta_mapping.id,
            ch2.id,
            None,
            0,
            40,
            1_400,
            1_900,
            Some("Cold wind filled the canvas sails".to_string()),
        )
        .await
        .expect("apply manual override");
    assert!(override_seg.is_manual_override);
    assert_eq!(override_seg.source, SyncSource::Manual);

    // 7. Run ASR sync with deterministic test transcriber.
    let transcriber = Arc::new(DeterministicTestTranscriber {
        segments: vec![
            TranscriptSegment {
                start_ms: 0,
                end_ms: 450,
                text: "The harbor bells rang at dawn across the frozen water.".to_string(),
                confidence: 0.92,
            },
            TranscriptSegment {
                start_ms: 450,
                end_ms: 950,
                text: "Maya checked her brass compass before stepping aboard the ship.".to_string(),
                confidence: 0.91,
            },
            TranscriptSegment {
                start_ms: 950,
                end_ms: 1_500,
                text: "Cold wind filled the canvas sails as the lighthouse faded behind the fog."
                    .to_string(),
                confidence: 0.89,
            },
            TranscriptSegment {
                start_ms: 1_500,
                end_ms: 2_000,
                text: "She opened the leather journal and marked the first course.".to_string(),
                confidence: 0.90,
            },
        ],
    });

    let (asr_mapping, asr_segments) = app
        .sync()
        .run_asr_sync(work_id, ebook.id, audio.id, transcriber, &cancel)
        .await
        .expect("run asr sync");
    assert_eq!(asr_mapping.provider_id, "asr_align");
    assert!(
        asr_segments
            .iter()
            .any(|s| s.id == override_seg.id && s.is_manual_override),
        "manual override must survive ASR sync merge"
    );

    // Verify manual override precedence on live highlight lookup.
    let manual_highlight = app
        .sync()
        .resolve_live_audio_highlight(asr_mapping.id, 1_650)
        .await
        .expect("resolve manual highlight")
        .expect("expected highlight target");
    assert_eq!(manual_highlight.segment_id, override_seg.id);
    assert_eq!(manual_highlight.chapter_id, ch2.id);
    assert_eq!(manual_highlight.confidence, 1.0);
    assert_eq!(manual_highlight.band, ConfidenceBand::High);

    // Verify automatic ASR segment highlight lookup on non-overridden audio range.
    let auto_highlight = app
        .sync()
        .resolve_live_audio_highlight(asr_mapping.id, 200)
        .await
        .expect("resolve auto highlight")
        .expect("expected auto highlight target");
    assert_eq!(auto_highlight.chapter_id, ch1.id);

    // 8. Save distinct independent ReadingProgress and ListeningProgress first.
    let now = Utc::now();
    app.reader()
        .save_reading_position(ReadingProgress {
            work_id,
            edition_id: ebook.id,
            chapter_id: Some(ch1.id),
            text_block_id: Some(ch1_block),
            char_offset: 77,
            page_number: Some(1),
            fraction: 0.22,
            updated_at: now,
        })
        .await
        .expect("save reading position");

    app.audio()
        .save_listening_position(ListeningProgress {
            work_id,
            edition_id: audio.id,
            audio_chapter_id: None,
            media_asset_id: None,
            position_ms: 1_600,
            total_duration_ms: 2_000,
            playback_speed: 1.25,
            fraction: 0.80,
            updated_at: now,
        })
        .await
        .expect("save listening position");

    // 9. Perform Listen -> Read transition and assert ReadingProgress is NOT overwritten.
    let listen_to_read = app
        .sync()
        .transition_listen_to_read(work_id, ebook.id, audio.id, 1_650, 2_000, 1.25)
        .await
        .expect("transition listen to read");
    assert!(listen_to_read.used_sync_mapping);
    assert_eq!(listen_to_read.active.active_mode, ExperienceMode::Reading);
    assert_eq!(listen_to_read.active.chapter_id, Some(ch2.id));
    assert_eq!(listen_to_read.confidence_band, Some(ConfidenceBand::High));
    assert!(listen_to_read.fallback_reason.is_none());

    let state_after_l2r = app
        .progress()
        .load_state(work_id)
        .await
        .expect("load state");
    assert_eq!(
        state_after_l2r.reading.as_ref().unwrap().char_offset,
        77,
        "Listen->Read transition must not overwrite saved ReadingProgress"
    );
    assert_eq!(
        state_after_l2r.listening.as_ref().unwrap().position_ms,
        1_650
    );

    // 10. Perform Read -> Listen transition and assert ListeningProgress is NOT overwritten.
    let read_to_listen = app
        .sync()
        .transition_read_to_listen(
            work_id,
            ebook.id,
            audio.id,
            Some(ch1.id),
            Some(ch1_block),
            10,
            0.10,
        )
        .await
        .expect("transition read to listen");
    assert!(read_to_listen.used_sync_mapping);
    assert_eq!(read_to_listen.active.active_mode, ExperienceMode::Listening);
    assert!(read_to_listen.active.audio_position_ms.is_some());
    assert!(read_to_listen.fallback_reason.is_none());

    let state_after_r2l = app
        .progress()
        .load_state(work_id)
        .await
        .expect("load state");
    assert_eq!(
        state_after_r2l.listening.as_ref().unwrap().position_ms,
        1_650,
        "Read->Listen transition must not overwrite saved ListeningProgress"
    );
    assert_eq!(state_after_r2l.reading.as_ref().unwrap().char_offset, 10);

    // 11. Verify SQLite integrity.
    assert!(app
        .verify_database_integrity()
        .await
        .expect("verify integrity"));

    app.shutdown().await;
}
