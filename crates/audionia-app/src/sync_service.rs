use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use audionia_db::Database;
use audionia_domain::{
    resolve_audio_to_text, ActiveNarrativePosition, ChapterId, ConfidenceBand, EditionId,
    ListeningProgress, ReadingProgress, ResolvedTextTarget, SyncMapping, SyncMappingId,
    SyncSegment, SyncStatus, TextBlockId, WorkId,
};
use audionia_sync::{
    create_manual_override, merge_with_manual_overrides, normalize_for_alignment,
    split_sentences_with_offsets, AsrAlignmentSyncProvider, AsrTranscriber, MetadataSyncProvider,
    SentenceSpan, SyncChapterInput, SyncEngine, SyncProvider, SyncRequest,
};
use chrono::Utc;

use crate::{AppError, ProgressService};

#[derive(Debug, Clone, PartialEq)]
pub struct UnifiedTransitionResult {
    pub active: ActiveNarrativePosition,
    pub used_sync_mapping: bool,
    pub confidence: Option<f32>,
    pub confidence_band: Option<ConfidenceBand>,
    pub fallback_reason: Option<String>,
}

/// Facade over the synchronization engine for text normalization, provider execution,
/// manual overrides, live highlight lookup, and unified mode transitions.
pub struct SyncService<'a> {
    db: &'a Database,
}

impl<'a> SyncService<'a> {
    pub(crate) fn new(db: &'a Database) -> Self {
        Self { db }
    }

    pub fn create_engine(&self) -> SyncEngine {
        SyncEngine::new()
    }

    pub fn normalize_text(&self, input: &str) -> String {
        normalize_for_alignment(input)
    }

    pub fn split_sentences(&self, input: &str) -> Vec<SentenceSpan> {
        split_sentences_with_offsets(input)
    }

    pub async fn get_latest_mapping(
        &self,
        ebook_edition_id: EditionId,
        audio_edition_id: EditionId,
    ) -> Result<Option<(SyncMapping, Vec<SyncSegment>)>, AppError> {
        let Some(mapping) = self
            .db
            .get_latest_sync_mapping(ebook_edition_id, audio_edition_id)
            .await?
        else {
            return Ok(None);
        };
        let segments = self.db.list_sync_segments(mapping.id).await?;
        Ok(Some((mapping, segments)))
    }

    pub async fn has_sync_mapping_for_work(&self, work_id: WorkId) -> Result<bool, AppError> {
        let mappings = self.db.list_sync_mappings_for_work(work_id).await?;
        Ok(!mappings.is_empty())
    }

    pub async fn run_metadata_sync(
        &self,
        work_id: WorkId,
        ebook_edition_id: EditionId,
        audio_edition_id: EditionId,
        cancel: &AtomicBool,
    ) -> Result<(SyncMapping, Vec<SyncSegment>), AppError> {
        let provider = Arc::new(MetadataSyncProvider::new());
        self.run_sync_with_provider(
            work_id,
            ebook_edition_id,
            audio_edition_id,
            provider,
            cancel,
        )
        .await
    }

    pub async fn run_asr_sync(
        &self,
        work_id: WorkId,
        ebook_edition_id: EditionId,
        audio_edition_id: EditionId,
        transcriber: Arc<dyn AsrTranscriber>,
        cancel: &AtomicBool,
    ) -> Result<(SyncMapping, Vec<SyncSegment>), AppError> {
        let provider = Arc::new(AsrAlignmentSyncProvider::new(transcriber));
        self.run_sync_with_provider(
            work_id,
            ebook_edition_id,
            audio_edition_id,
            provider,
            cancel,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn apply_manual_override(
        &self,
        mapping_id: SyncMappingId,
        chapter_id: ChapterId,
        text_block_id: Option<TextBlockId>,
        char_start: u32,
        char_end: u32,
        audio_start_ms: u64,
        audio_end_ms: u64,
        excerpt: Option<String>,
    ) -> Result<SyncSegment, AppError> {
        let mut override_seg = create_manual_override(
            mapping_id,
            chapter_id,
            char_start,
            char_end,
            audio_start_ms,
            audio_end_ms,
            excerpt,
        );
        override_seg.text_block_id = text_block_id;

        let existing = self.db.list_sync_segments(mapping_id).await?;
        let merged = merge_with_manual_overrides(existing, std::slice::from_ref(&override_seg));
        self.db.replace_sync_segments(mapping_id, &merged).await?;
        Ok(override_seg)
    }

    pub async fn resolve_live_audio_highlight(
        &self,
        mapping_id: SyncMappingId,
        audio_ms: u64,
    ) -> Result<Option<ResolvedTextTarget>, AppError> {
        let segments = self.db.list_sync_segments(mapping_id).await?;
        Ok(resolve_audio_to_text(&segments, audio_ms))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn transition_listen_to_read(
        &self,
        work_id: WorkId,
        ebook_edition_id: EditionId,
        audio_edition_id: EditionId,
        current_audio_ms: u64,
        total_duration_ms: u64,
        playback_speed: f32,
    ) -> Result<UnifiedTransitionResult, AppError> {
        let fraction = if total_duration_ms > 0 {
            (current_audio_ms as f32 / total_duration_ms as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let progress = ProgressService { db: self.db };
        progress
            .record_listening(ListeningProgress {
                work_id,
                edition_id: audio_edition_id,
                audio_chapter_id: None,
                media_asset_id: None,
                position_ms: current_audio_ms,
                total_duration_ms,
                playback_speed,
                fraction,
                updated_at: Utc::now(),
            })
            .await?;

        let mapping_id = self
            .db
            .get_latest_sync_mapping(ebook_edition_id, audio_edition_id)
            .await?
            .map(|m| m.id);

        let outcome = progress
            .switch_to_reading(work_id, ebook_edition_id, mapping_id)
            .await?;

        let fallback_reason = if outcome.used_sync_mapping {
            None
        } else if mapping_id.is_none() {
            Some("no sync mapping available; restored last reading position".to_string())
        } else {
            Some(
                "no matching sync segment for audio timestamp; restored last reading position"
                    .to_string(),
            )
        };

        Ok(UnifiedTransitionResult {
            active: outcome.active,
            used_sync_mapping: outcome.used_sync_mapping,
            confidence: outcome.sync_confidence,
            confidence_band: outcome.sync_confidence.map(ConfidenceBand::from_score),
            fallback_reason,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn transition_read_to_listen(
        &self,
        work_id: WorkId,
        ebook_edition_id: EditionId,
        audio_edition_id: EditionId,
        current_chapter_id: Option<ChapterId>,
        current_text_block_id: Option<TextBlockId>,
        current_char_offset: u32,
        fraction: f32,
    ) -> Result<UnifiedTransitionResult, AppError> {
        let progress = ProgressService { db: self.db };
        progress
            .record_reading(ReadingProgress {
                work_id,
                edition_id: ebook_edition_id,
                chapter_id: current_chapter_id,
                text_block_id: current_text_block_id,
                char_offset: current_char_offset,
                page_number: None,
                fraction: fraction.clamp(0.0, 1.0),
                updated_at: Utc::now(),
            })
            .await?;

        let mapping_id = self
            .db
            .get_latest_sync_mapping(ebook_edition_id, audio_edition_id)
            .await?
            .map(|m| m.id);

        let outcome = progress
            .switch_to_listening(work_id, audio_edition_id, mapping_id)
            .await?;

        let fallback_reason = if outcome.used_sync_mapping {
            None
        } else if mapping_id.is_none() {
            Some("no sync mapping available; restored last listening position".to_string())
        } else {
            Some(
                "no matching sync segment for text position; restored last listening position"
                    .to_string(),
            )
        };

        Ok(UnifiedTransitionResult {
            active: outcome.active,
            used_sync_mapping: outcome.used_sync_mapping,
            confidence: outcome.sync_confidence,
            confidence_band: outcome.sync_confidence.map(ConfidenceBand::from_score),
            fallback_reason,
        })
    }

    async fn run_sync_with_provider(
        &self,
        work_id: WorkId,
        ebook_edition_id: EditionId,
        audio_edition_id: EditionId,
        provider: Arc<dyn SyncProvider>,
        cancel: &AtomicBool,
    ) -> Result<(SyncMapping, Vec<SyncSegment>), AppError> {
        let existing_mapping = self
            .db
            .get_latest_sync_mapping(ebook_edition_id, audio_edition_id)
            .await?;
        let existing_segments = match existing_mapping.as_ref() {
            Some(m) => self.db.list_sync_segments(m.id).await?,
            None => Vec::new(),
        };

        let mapping_id = existing_mapping
            .as_ref()
            .map(|m| m.id)
            .unwrap_or_else(SyncMappingId::new);
        let created_at = existing_mapping
            .as_ref()
            .map(|m| m.created_at)
            .unwrap_or_else(Utc::now);

        let db_chapters = self.db.list_chapters_for_edition(ebook_edition_id).await?;
        let mut chapters = Vec::with_capacity(db_chapters.len());
        for ch in db_chapters {
            let blocks = self.db.list_text_blocks_for_chapter(ch.id).await?;
            let text = blocks
                .iter()
                .map(|b| b.raw_text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n");
            chapters.push(SyncChapterInput {
                chapter_id: ch.id,
                chapter_index: ch.chapter_index,
                title: ch.title,
                text,
            });
        }

        let audio_assets = self
            .db
            .list_media_assets_for_edition(audio_edition_id)
            .await?;
        let audio_paths = audio_assets
            .into_iter()
            .map(|a| PathBuf::from(a.file_path))
            .collect();

        let language = self
            .db
            .get_work_by_id(work_id)
            .await?
            .and_then(|w| w.language);

        let provider_id = provider.id();
        let request = SyncRequest {
            mapping_id,
            work_id,
            ebook_edition_id,
            audio_edition_id,
            language,
            chapters,
            audio_paths,
        };

        let mut engine = SyncEngine::new();
        engine.register_provider(provider);
        let result = engine.run(provider_id, &request, cancel)?;

        let mut merged = merge_with_manual_overrides(result.segments, &existing_segments);
        for seg in &mut merged {
            seg.sync_mapping_id = mapping_id;
        }

        let now = Utc::now();
        let mapping = SyncMapping {
            id: mapping_id,
            work_id,
            ebook_edition_id,
            audio_edition_id,
            provider_id: result.provider_id,
            model_version: result.model_version,
            granularity: result.granularity,
            status: SyncStatus::Completed,
            overall_confidence: result.overall_confidence,
            ebook_fingerprint: existing_mapping.and_then(|m| m.ebook_fingerprint),
            audio_fingerprint: None,
            created_at,
            updated_at: now,
        };

        self.db.save_sync_mapping(&mapping).await?;
        self.db.replace_sync_segments(mapping_id, &merged).await?;

        Ok((mapping, merged))
    }
}
