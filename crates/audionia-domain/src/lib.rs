pub mod error;
pub mod ids;
pub mod library;
pub mod progress;
pub mod settings;
pub mod stage8;
pub mod sync;
pub mod work;

pub use error::DomainError;
pub use ids::*;
pub use library::*;
pub use progress::*;
pub use settings::*;
pub use stage8::*;
pub use sync::*;
pub use work::*;

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

    fn sample_segment(
        mapping_id: SyncMappingId,
        chapter_id: ChapterId,
        char_start: u32,
        char_end: u32,
        audio_start_ms: u64,
        audio_end_ms: u64,
        confidence: f32,
        manual: bool,
    ) -> SyncSegment {
        SyncSegment {
            id: SyncSegmentId::new(),
            sync_mapping_id: mapping_id,
            chapter_id,
            text_block_id: None,
            audio_chapter_id: None,
            granularity: SyncGranularity::Sentence,
            char_start,
            char_end,
            audio_start_ms,
            audio_end_ms,
            confidence,
            source: if manual {
                SyncSource::Manual
            } else {
                SyncSource::AsrAlign
            },
            is_manual_override: manual,
            normalized_excerpt: None,
        }
    }

    #[test]
    fn media_format_classification_is_consistent() {
        for ext in ["epub", "fb2", "pdf", "txt"] {
            let fmt = MediaFormat::from_extension(ext).expect("ebook format");
            assert!(fmt.is_ebook());
            assert!(!fmt.is_audiobook());
            assert_eq!(fmt.expected_kind(), EditionKind::Ebook);
        }
        for ext in ["mp3", "m4b", "m4a", "flac", "ogg", "opus"] {
            let fmt = MediaFormat::from_extension(ext).expect("audio format");
            assert!(fmt.is_audiobook());
            assert!(!fmt.is_ebook());
            assert_eq!(fmt.expected_kind(), EditionKind::Audiobook);
        }
    }

    #[test]
    fn bidirectional_sync_prefers_manual_override_and_degrades_gaps() {
        let mapping_id = SyncMappingId::new();
        let chapter_id = ChapterId::new();
        let auto_seg = sample_segment(mapping_id, chapter_id, 0, 100, 0, 10_000, 0.90, false);
        let manual_seg = sample_segment(mapping_id, chapter_id, 20, 80, 2_000, 8_000, 0.75, true);
        let late_seg = sample_segment(
            mapping_id, chapter_id, 200, 300, 20_000, 30_000, 0.88, false,
        );
        let segments = vec![auto_seg.clone(), manual_seg.clone(), late_seg];

        let target = resolve_audio_to_text(&segments, 5_000).expect("exact match");
        assert_eq!(target.segment_id, manual_seg.id);
        assert!(!target.is_interpolated);
        assert_eq!(target.char_offset, 50);

        let gap_target = resolve_audio_to_text(&segments, 12_000).expect("gap fallback");
        assert!(gap_target.is_interpolated);
        assert!(gap_target.confidence < 0.70);

        let audio_target = resolve_text_to_audio(&segments, chapter_id, 50).expect("text to audio");
        assert_eq!(audio_target.segment_id, manual_seg.id);
        assert_eq!(audio_target.audio_position_ms, 5_000);
        assert!(!audio_target.is_interpolated);
    }

    #[test]
    fn mode_switching_never_overwrites_other_modes_historical_position() {
        let work_id = WorkId::new();
        let ebook_id = EditionId::new();
        let audio_id = EditionId::new();
        let chapter_id = ChapterId::new();
        let mapping_id = SyncMappingId::new();
        let now = Utc::now();

        let segments = vec![sample_segment(
            mapping_id, chapter_id, 0, 1_000, 0, 100_000, 0.95, false,
        )];

        let mut state = WorkProgressState::empty(work_id);
        state.record_reading(ReadingProgress {
            work_id,
            edition_id: ebook_id,
            chapter_id: Some(chapter_id),
            text_block_id: None,
            char_offset: 120,
            page_number: Some(4),
            fraction: 0.12,
            updated_at: now,
        });
        state.record_listening(ListeningProgress {
            work_id,
            edition_id: audio_id,
            audio_chapter_id: None,
            media_asset_id: None,
            position_ms: 60_000,
            total_duration_ms: 100_000,
            playback_speed: 1.25,
            fraction: 0.60,
            updated_at: now,
        });

        let to_read = state.switch_to_reading(ebook_id, &segments, now);
        assert!(to_read.used_sync_mapping);
        assert_eq!(to_read.active.char_offset, Some(600));
        // Historical reading progress stays at char_offset 120; listening stays at 60_000 ms.
        assert_eq!(state.reading.as_ref().unwrap().char_offset, 120);
        assert_eq!(state.listening.as_ref().unwrap().position_ms, 60_000);

        let to_listen = state.switch_to_listening(audio_id, &segments, now);
        assert!(to_listen.used_sync_mapping);
        assert_eq!(to_listen.active.audio_position_ms, Some(60_000));
        assert_eq!(state.reading.as_ref().unwrap().char_offset, 120);
        assert_eq!(state.listening.as_ref().unwrap().position_ms, 60_000);
    }
}
