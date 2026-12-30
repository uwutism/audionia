use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use audionia_domain::{
    ChapterId, SyncGranularity, SyncMappingId, SyncSegment, SyncSegmentId, SyncSource,
};

use crate::align::{align_transcript_to_chapters, TranscriptSegment};
use crate::asr::AsrTranscriber;
use crate::{SyncError, SyncProvider, SyncRequest, SyncResult};

/// Chapter-level proportional fallback provider when no ASR backend is available.
///
/// Confidence is strictly capped at `0.45` so callers never mistake heuristic
/// chapter estimates for verified speech alignment.
#[derive(Debug, Default)]
pub struct MetadataSyncProvider;

impl MetadataSyncProvider {
    pub const MAX_CONFIDENCE: f32 = 0.45;

    pub fn new() -> Self {
        Self
    }
}

impl SyncProvider for MetadataSyncProvider {
    fn id(&self) -> &'static str {
        "metadata"
    }

    fn display_name(&self) -> &'static str {
        "Metadata Chapter Fallback"
    }

    fn supported_granularity(&self) -> SyncGranularity {
        SyncGranularity::Chapter
    }

    fn align(&self, request: &SyncRequest, cancel: &AtomicBool) -> Result<SyncResult, SyncError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(SyncError::Cancelled);
        }
        if request.chapters.is_empty() {
            return Ok(SyncResult {
                provider_id: self.id().to_string(),
                model_version: None,
                granularity: SyncGranularity::Chapter,
                overall_confidence: 0.0,
                segments: Vec::new(),
            });
        }

        // Slightly higher confidence (still <= 0.45) when chapter count matches audio file count.
        let confidence = if !request.audio_paths.is_empty()
            && request.audio_paths.len() == request.chapters.len()
        {
            Self::MAX_CONFIDENCE
        } else {
            0.30
        };

        let mut cursor_ms = 0u64;
        let mut segments = Vec::with_capacity(request.chapters.len());

        for chapter in &request.chapters {
            if cancel.load(Ordering::Relaxed) {
                return Err(SyncError::Cancelled);
            }
            let char_count = chapter.text.chars().count() as u32;
            // Heuristic reading pace (~15 chars/sec ≈ 67 ms/char) with a 1s floor per chapter.
            let est_duration_ms = ((char_count as u64).saturating_mul(67)).max(1_000);
            let start_ms = cursor_ms;
            let end_ms = cursor_ms.saturating_add(est_duration_ms);
            cursor_ms = end_ms;

            segments.push(SyncSegment {
                id: SyncSegmentId::new(),
                sync_mapping_id: request.mapping_id,
                chapter_id: chapter.chapter_id,
                text_block_id: None,
                audio_chapter_id: None,
                granularity: SyncGranularity::Chapter,
                char_start: 0,
                char_end: char_count,
                audio_start_ms: start_ms,
                audio_end_ms: end_ms,
                confidence,
                source: SyncSource::Metadata,
                is_manual_override: false,
                normalized_excerpt: Some(chapter.title.clone()),
            });
        }

        Ok(SyncResult {
            provider_id: self.id().to_string(),
            model_version: None,
            granularity: SyncGranularity::Chapter,
            overall_confidence: confidence.min(Self::MAX_CONFIDENCE),
            segments,
        })
    }
}

/// Sentence-level synchronization provider backed by an [`AsrTranscriber`] and
/// the pure-Rust transcript aligner.
pub struct AsrAlignmentSyncProvider {
    transcriber: Arc<dyn AsrTranscriber>,
}

impl AsrAlignmentSyncProvider {
    pub fn new(transcriber: Arc<dyn AsrTranscriber>) -> Self {
        Self { transcriber }
    }
}

impl SyncProvider for AsrAlignmentSyncProvider {
    fn id(&self) -> &'static str {
        "asr_align"
    }

    fn display_name(&self) -> &'static str {
        "ASR Transcript Alignment"
    }

    fn supported_granularity(&self) -> SyncGranularity {
        SyncGranularity::Sentence
    }

    fn align(&self, request: &SyncRequest, cancel: &AtomicBool) -> Result<SyncResult, SyncError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(SyncError::Cancelled);
        }
        if request.audio_paths.is_empty() {
            return Err(SyncError::Provider(
                "no audio paths provided for ASR alignment".to_string(),
            ));
        }
        if request.chapters.is_empty() {
            return Err(SyncError::Provider(
                "no chapters provided for ASR alignment".to_string(),
            ));
        }

        let mut all_transcript: Vec<TranscriptSegment> = Vec::new();
        let mut cumulative_offset_ms = 0u64;

        for audio_path in &request.audio_paths {
            if cancel.load(Ordering::Relaxed) {
                return Err(SyncError::Cancelled);
            }
            let file_segments = self.transcriber.transcribe_file(
                audio_path,
                request.language.as_deref(),
                cancel,
            )?;

            let mut file_max_end = 0u64;
            for seg in file_segments {
                file_max_end = file_max_end.max(seg.end_ms).max(seg.start_ms);
                all_transcript.push(TranscriptSegment {
                    start_ms: seg.start_ms.saturating_add(cumulative_offset_ms),
                    end_ms: seg
                        .end_ms
                        .max(seg.start_ms)
                        .saturating_add(cumulative_offset_ms),
                    text: seg.text,
                    confidence: seg.confidence,
                });
            }
            cumulative_offset_ms = cumulative_offset_ms.saturating_add(file_max_end);
        }

        if cancel.load(Ordering::Relaxed) {
            return Err(SyncError::Cancelled);
        }

        let output = align_transcript_to_chapters(
            request.mapping_id,
            &request.chapters,
            &all_transcript,
            request.language.as_deref(),
        );

        tracing::info!(
            total_sentences = output.metrics.total_sentences,
            matched_sentences = output.metrics.matched_sentences,
            coverage_ratio = output.metrics.coverage_ratio,
            mean_confidence = output.metrics.mean_confidence,
            "ASR transcript alignment complete"
        );

        Ok(SyncResult {
            provider_id: self.id().to_string(),
            model_version: self.transcriber.model_version().map(str::to_string),
            granularity: SyncGranularity::Sentence,
            overall_confidence: output.metrics.mean_confidence,
            segments: output.segments,
        })
    }
}

/// Constructs a user-verified manual override sync anchor with confidence `1.0`.
#[allow(clippy::too_many_arguments)]
pub fn create_manual_override(
    mapping_id: SyncMappingId,
    chapter_id: ChapterId,
    char_start: u32,
    char_end: u32,
    audio_start_ms: u64,
    audio_end_ms: u64,
    excerpt: Option<String>,
) -> SyncSegment {
    let (cs, ce) = if char_end >= char_start {
        (char_start, char_end)
    } else {
        (char_end, char_start)
    };
    let (as_ms, ae_ms) = if audio_end_ms >= audio_start_ms {
        (audio_start_ms, audio_end_ms)
    } else {
        (audio_end_ms, audio_start_ms)
    };

    SyncSegment {
        id: SyncSegmentId::new(),
        sync_mapping_id: mapping_id,
        chapter_id,
        text_block_id: None,
        audio_chapter_id: None,
        granularity: SyncGranularity::Sentence,
        char_start: cs,
        char_end: ce,
        audio_start_ms: as_ms,
        audio_end_ms: ae_ms,
        confidence: 1.0,
        source: SyncSource::Manual,
        is_manual_override: true,
        normalized_excerpt: excerpt,
    }
}

/// Merges newly generated automatic segments with existing manual override anchors.
///
/// All `existing_segments` with `is_manual_override == true` are preserved verbatim
/// (with `source = SyncSource::Manual`, `confidence = 1.0`). Automatic segments that
/// overlap a manual override in either chapter character range or audio timestamp
/// range are dropped so manual anchors always take precedence.
pub fn merge_with_manual_overrides(
    auto_segments: Vec<SyncSegment>,
    existing_segments: &[SyncSegment],
) -> Vec<SyncSegment> {
    let manuals: Vec<SyncSegment> = existing_segments
        .iter()
        .filter(|s| s.is_manual_override)
        .cloned()
        .map(|mut s| {
            s.source = SyncSource::Manual;
            s.confidence = 1.0;
            s.is_manual_override = true;
            s
        })
        .collect();

    if manuals.is_empty() {
        let mut out = auto_segments;
        out.sort_by_key(|s| (s.audio_start_ms, s.char_start));
        return out;
    }

    let mut merged: Vec<SyncSegment> = auto_segments
        .into_iter()
        .filter(|auto_seg| {
            !manuals.iter().any(|manual| {
                let same_chapter_text_overlap = auto_seg.chapter_id == manual.chapter_id
                    && ranges_overlap_u32(
                        auto_seg.char_start,
                        auto_seg.char_end,
                        manual.char_start,
                        manual.char_end,
                    );
                let audio_overlap = ranges_overlap_u64(
                    auto_seg.audio_start_ms,
                    auto_seg.audio_end_ms,
                    manual.audio_start_ms,
                    manual.audio_end_ms,
                );
                same_chapter_text_overlap || audio_overlap
            })
        })
        .collect();

    merged.extend(manuals);
    merged.sort_by_key(|s| (s.audio_start_ms, s.char_start));
    merged
}

fn ranges_overlap_u32(a_start: u32, a_end: u32, b_start: u32, b_end: u32) -> bool {
    a_start < b_end && b_start < a_end
}

fn ranges_overlap_u64(a_start: u64, a_end: u64, b_start: u64, b_end: u64) -> bool {
    a_start < b_end && b_start < a_end
}
