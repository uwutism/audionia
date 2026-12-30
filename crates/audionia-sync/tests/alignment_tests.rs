//! Integration tests for `audionia-sync`.
//!
//! NOTE: All tests in this file are **deterministic transcript-alignment and
//! unit-contract tests** using synthetic transcript fixtures or missing-binary
//! checks. They do NOT run live `whisper.cpp` ASR inference against real audio
//! files and must not be cited as live ASR accuracy benchmarks.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use audionia_domain::{ChapterId, EditionId, SyncGranularity, SyncMappingId, SyncSource, WorkId};
use audionia_sync::{
    align_transcript_to_chapters, create_manual_override, merge_with_manual_overrides,
    normalize_for_alignment_with_lang, parse_srt, parse_whisper_json, AsrAlignmentSyncProvider,
    AsrTranscriber, MetadataSyncProvider, SyncChapterInput, SyncEngine, SyncError, SyncProvider,
    SyncRequest, TranscriptSegment, WhisperCliTranscriber,
};

fn sample_request(chapters: Vec<SyncChapterInput>, audio_paths: Vec<PathBuf>) -> SyncRequest {
    SyncRequest {
        mapping_id: SyncMappingId::new(),
        work_id: WorkId::new(),
        ebook_edition_id: EditionId::new(),
        audio_edition_id: EditionId::new(),
        language: Some("en".to_string()),
        chapters,
        audio_paths,
    }
}

struct MockFixtureTranscriber {
    segments: Vec<TranscriptSegment>,
}

impl AsrTranscriber for MockFixtureTranscriber {
    fn id(&self) -> &'static str {
        "mock_fixture"
    }

    fn model_version(&self) -> Option<&str> {
        Some("fixture-v1")
    }

    fn transcribe_file(
        &self,
        _audio_path: &Path,
        _language: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<Vec<TranscriptSegment>, SyncError> {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(SyncError::Cancelled);
        }
        Ok(self.segments.clone())
    }
}

#[test]
fn normalize_en_abbreviations_numbers_and_years() {
    assert_eq!(
        normalize_for_alignment_with_lang(
            "Mr. Smith met Dr. Jones and Mrs. Brown at St. Paul.",
            Some("en")
        ),
        "mister smith met doctor jones and missus brown at saint paul"
    );
    assert_eq!(
        normalize_for_alignment_with_lang("Answer: 42!", Some("en")),
        "answer forty two"
    );
    assert_eq!(
        normalize_for_alignment_with_lang("In 1984, Winston waited.", Some("en")),
        "in nineteen eighty four winston waited"
    );
    assert_eq!(
        normalize_for_alignment_with_lang("Chapter 0 to 1905.", Some("en")),
        "chapter zero to nineteen oh five"
    );
}

#[test]
fn normalize_ru_abbreviations_numbers_and_yo() {
    assert_eq!(
        normalize_for_alignment_with_lang("Ёлка стояла на ул. Ленина, т.д. и др.", Some("ru")),
        "елка стояла на улица ленина так далее и другие"
    );
    assert_eq!(
        normalize_for_alignment_with_lang("Ответ 42, а 1984 г. прошёл.", Some("ru")),
        "ответ сорок два а тысяча девятьсот восемьдесят четыре год прошел"
    );
    assert_eq!(
        normalize_for_alignment_with_lang("В 2025 г. т. д.", None),
        "в две тысячи двадцать пять год так далее"
    );
}

#[test]
fn align_deterministic_intro_omission_and_multichapter() {
    let ch1 = ChapterId::new();
    let ch2 = ChapterId::new();
    let mapping_id = SyncMappingId::new();

    let chapters = vec![
        SyncChapterInput {
            chapter_id: ch1,
            chapter_index: 0,
            title: "Chapter 1".to_string(),
            text: "Mr. Smith walked into the quiet library. This sentence was abridged out of the recording completely. In 1984 he found 42 dusty notebooks.".to_string(),
        },
        SyncChapterInput {
            chapter_id: ch2,
            chapter_index: 1,
            title: "Chapter 2".to_string(),
            text: "Dawn broke over St. Paul cathedral. Everyone cheered at the sudden victory.".to_string(),
        },
    ];

    // Includes leading narrator intro, number/abbrev spelled out as spoken,
    // omitted middle sentence from ch1, and trailing credits.
    let transcript = vec![
        TranscriptSegment {
            start_ms: 0,
            end_ms: 3_000,
            text: "This is an Audionia test fixture recording narrated by a voice actor."
                .to_string(),
            confidence: 0.95,
        },
        TranscriptSegment {
            start_ms: 3_500,
            end_ms: 7_000,
            text: "Mister Smith walked into the quiet library".to_string(),
            confidence: 0.92,
        },
        TranscriptSegment {
            start_ms: 7_500,
            end_ms: 12_000,
            text: "In nineteen eighty four he found forty two dusty notebooks".to_string(),
            confidence: 0.90,
        },
        TranscriptSegment {
            start_ms: 13_000,
            end_ms: 16_500,
            text: "Dawn broke over Saint Paul cathedral".to_string(),
            confidence: 0.91,
        },
        TranscriptSegment {
            start_ms: 17_000,
            end_ms: 20_000,
            text: "Everyone cheered at the sudden victory".to_string(),
            confidence: 0.93,
        },
        TranscriptSegment {
            start_ms: 21_000,
            end_ms: 24_000,
            text: "End of recording thank you for listening".to_string(),
            confidence: 0.96,
        },
    ];

    let output = align_transcript_to_chapters(mapping_id, &chapters, &transcript, Some("en"));

    assert_eq!(output.metrics.total_sentences, 5);
    assert_eq!(output.metrics.matched_sentences, 4);
    assert!((output.metrics.coverage_ratio - 0.8).abs() < 1e-4);
    assert!(output.metrics.mean_confidence > 0.85);
    assert!(output.metrics.mean_confidence <= 1.0);

    // Leading narrator intro (0..3000ms) must stay unmapped.
    assert!(output.segments[0].audio_start_ms >= 3_500);
    // Trailing credits (21000..24000ms) must stay unmapped.
    assert!(output.segments.last().unwrap().audio_end_ms <= 20_000);

    // Verify chapter boundary preservation and monotonic timestamps.
    assert_eq!(output.segments[0].chapter_id, ch1);
    assert_eq!(output.segments[1].chapter_id, ch1);
    assert_eq!(output.segments[2].chapter_id, ch2);
    assert_eq!(output.segments[3].chapter_id, ch2);

    for pair in output.segments.windows(2) {
        assert!(pair[1].audio_start_ms >= pair[0].audio_start_ms);
    }

    for seg in &output.segments {
        assert_eq!(seg.granularity, SyncGranularity::Sentence);
        assert_eq!(seg.source, SyncSource::AsrAlign);
        assert!(!seg.is_manual_override);
        assert!((0.0..=1.0).contains(&seg.confidence));
    }
}

#[test]
fn metadata_provider_caps_confidence_and_honors_cancellation() {
    let provider = MetadataSyncProvider::new();
    let req = sample_request(
        vec![
            SyncChapterInput {
                chapter_id: ChapterId::new(),
                chapter_index: 0,
                title: "One".to_string(),
                text: "Short chapter text.".to_string(),
            },
            SyncChapterInput {
                chapter_id: ChapterId::new(),
                chapter_index: 1,
                title: "Two".to_string(),
                text: "Another short chapter text.".to_string(),
            },
        ],
        vec![PathBuf::from("ch1.mp3"), PathBuf::from("ch2.mp3")],
    );

    let cancel = AtomicBool::new(false);
    let result = provider
        .align(&req, &cancel)
        .expect("metadata fallback succeeds");
    assert_eq!(result.granularity, SyncGranularity::Chapter);
    assert!(result.overall_confidence <= 0.45);
    assert_eq!(result.segments.len(), 2);
    assert!(result.segments.iter().all(|s| s.confidence <= 0.45));
    assert!(result.segments[1].audio_start_ms >= result.segments[0].audio_end_ms);

    let cancelled = AtomicBool::new(true);
    let err = provider.align(&req, &cancelled).expect_err("should cancel");
    assert!(matches!(err, SyncError::Cancelled));
}

#[test]
fn whisper_cli_returns_honest_error_when_binary_missing() {
    let transcriber = WhisperCliTranscriber::new(
        PathBuf::from("Z:/definitely/missing/whisper-cli.exe"),
        PathBuf::from("Z:/definitely/missing/ggml-base.bin"),
        4,
    );
    let cancel = AtomicBool::new(false);
    let err = transcriber
        .transcribe_file(
            Path::new("Z:/definitely/missing/audio.wav"),
            Some("en"),
            &cancel,
        )
        .expect_err("missing binary must return honest SyncError::Provider");
    assert!(matches!(err, SyncError::Provider(msg) if msg.contains("binary not found")));
}

#[test]
fn asr_provider_runs_via_sync_engine_and_honors_cancellation() {
    let ch1 = ChapterId::new();
    let req = sample_request(
        vec![SyncChapterInput {
            chapter_id: ch1,
            chapter_index: 0,
            title: "One".to_string(),
            text: "Hello world from Audionia. This is deterministic fixture alignment.".to_string(),
        }],
        vec![PathBuf::from("fixture.wav")],
    );

    let transcriber = Arc::new(MockFixtureTranscriber {
        segments: vec![
            TranscriptSegment {
                start_ms: 500,
                end_ms: 2_500,
                text: "Hello world from Audionia".to_string(),
                confidence: 0.94,
            },
            TranscriptSegment {
                start_ms: 2_600,
                end_ms: 5_000,
                text: "This is deterministic fixture alignment".to_string(),
                confidence: 0.90,
            },
        ],
    });

    let mut engine = SyncEngine::new();
    engine.register_provider(Arc::new(AsrAlignmentSyncProvider::new(transcriber)));

    let cancel = AtomicBool::new(false);
    let res = engine
        .run("asr_align", &req, &cancel)
        .expect("fixture alignment succeeds");
    assert_eq!(res.provider_id, "asr_align");
    assert_eq!(res.model_version.as_deref(), Some("fixture-v1"));
    assert_eq!(res.granularity, SyncGranularity::Sentence);
    assert_eq!(res.segments.len(), 2);

    let cancelled = AtomicBool::new(true);
    let err = engine
        .run("asr_align", &req, &cancelled)
        .expect_err("cancelled run must return Cancelled");
    assert!(matches!(err, SyncError::Cancelled));
}

#[test]
fn manual_overrides_are_preserved_over_overlapping_auto_segments() {
    let mapping_id = SyncMappingId::new();
    let ch1 = ChapterId::new();

    let manual = create_manual_override(
        mapping_id,
        ch1,
        17,
        52,
        2_000,
        4_500,
        Some("manual anchor".to_string()),
    );
    assert!(manual.is_manual_override);
    assert_eq!(manual.source, SyncSource::Manual);
    assert_eq!(manual.confidence, 1.0);

    let auto_output = align_transcript_to_chapters(
        mapping_id,
        &[SyncChapterInput {
            chapter_id: ch1,
            chapter_index: 0,
            title: "One".to_string(),
            text: "First line here. Second line overlaps manual anchor. Third line later."
                .to_string(),
        }],
        &[
            TranscriptSegment {
                start_ms: 0,
                end_ms: 1_500,
                text: "First line here".to_string(),
                confidence: 0.9,
            },
            TranscriptSegment {
                start_ms: 2_200,
                end_ms: 4_800,
                text: "Second line overlaps manual anchor".to_string(),
                confidence: 0.85,
            },
            TranscriptSegment {
                start_ms: 5_000,
                end_ms: 7_000,
                text: "Third line later".to_string(),
                confidence: 0.92,
            },
        ],
        Some("en"),
    );

    let merged = merge_with_manual_overrides(auto_output.segments, &[manual.clone()]);
    assert!(merged
        .iter()
        .any(|s| s.id == manual.id && s.is_manual_override && s.confidence == 1.0));
    assert_eq!(merged.iter().filter(|s| s.is_manual_override).count(), 1);
    assert_eq!(merged.len(), 3);
    assert!(merged[0].audio_start_ms < merged[1].audio_start_ms);
    assert!(merged[1].audio_start_ms < merged[2].audio_start_ms);
}

#[test]
fn parses_whisper_json_and_srt_fixtures() {
    let json = r#"{
        "transcription": [
            { "offsets": { "from": 0, "to": 1250 }, "text": " Hello world. " },
            { "offsets": { "from": 1300, "to": 3100 }, "text": "Second line." }
        ]
    }"#;
    let json_segs = parse_whisper_json(json).expect("valid whisper json");
    assert_eq!(json_segs.len(), 2);
    assert_eq!(json_segs[0].start_ms, 0);
    assert_eq!(json_segs[0].end_ms, 1250);
    assert_eq!(json_segs[1].text, "Second line.");

    let srt = "1\n00:00:01,200 --> 00:00:03,450\nПривет, мир!\n\n2\n00:01:02,000 --> 00:01:05,500\nВторая строка.\n";
    let srt_segs = parse_srt(srt).expect("valid srt");
    assert_eq!(srt_segs.len(), 2);
    assert_eq!(srt_segs[0].start_ms, 1_200);
    assert_eq!(srt_segs[0].end_ms, 3_450);
    assert_eq!(srt_segs[1].start_ms, 62_000);
    assert_eq!(srt_segs[1].end_ms, 65_500);
}
