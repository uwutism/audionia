use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{
    AudioChapterId, ChapterId, EditionId, SyncMappingId, SyncSegmentId, TextBlockId, WorkId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncGranularity {
    Chapter,
    Paragraph,
    Sentence,
    Word,
}

impl SyncGranularity {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Chapter => "chapter",
            Self::Paragraph => "paragraph",
            Self::Sentence => "sentence",
            Self::Word => "word",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "chapter" => Self::Chapter,
            "paragraph" => Self::Paragraph,
            "word" => Self::Word,
            _ => Self::Sentence,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncSource {
    ForcedAlign,
    AsrAlign,
    Metadata,
    Manual,
}

impl SyncSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ForcedAlign => "forced_align",
            Self::AsrAlign => "asr_align",
            Self::Metadata => "metadata",
            Self::Manual => "manual",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "forced_align" => Self::ForcedAlign,
            "asr_align" => Self::AsrAlign,
            "manual" => Self::Manual,
            _ => Self::Metadata,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncStatus {
    Pending,
    Running,
    Completed,
    Partial,
    Failed,
    Cancelled,
}

impl SyncStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Partial => "partial",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "running" => Self::Running,
            "completed" => Self::Completed,
            "partial" => Self::Partial,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfidenceBand {
    High,
    Medium,
    Low,
}

impl ConfidenceBand {
    pub const HIGH_THRESHOLD: f32 = 0.80;
    pub const MEDIUM_THRESHOLD: f32 = 0.55;

    pub fn from_score(confidence: f32) -> Self {
        if confidence >= Self::HIGH_THRESHOLD {
            Self::High
        } else if confidence >= Self::MEDIUM_THRESHOLD {
            Self::Medium
        } else {
            Self::Low
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncMapping {
    pub id: SyncMappingId,
    pub work_id: WorkId,
    pub ebook_edition_id: EditionId,
    pub audio_edition_id: EditionId,
    pub provider_id: String,
    pub model_version: Option<String>,
    pub granularity: SyncGranularity,
    pub status: SyncStatus,
    pub overall_confidence: f32,
    pub ebook_fingerprint: Option<String>,
    pub audio_fingerprint: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncSegment {
    pub id: SyncSegmentId,
    pub sync_mapping_id: SyncMappingId,
    pub chapter_id: ChapterId,
    pub text_block_id: Option<TextBlockId>,
    pub audio_chapter_id: Option<AudioChapterId>,
    pub granularity: SyncGranularity,
    pub char_start: u32,
    pub char_end: u32,
    pub audio_start_ms: u64,
    pub audio_end_ms: u64,
    pub confidence: f32,
    pub source: SyncSource,
    pub is_manual_override: bool,
    pub normalized_excerpt: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedTextTarget {
    pub segment_id: SyncSegmentId,
    pub chapter_id: ChapterId,
    pub text_block_id: Option<TextBlockId>,
    pub char_offset: u32,
    pub confidence: f32,
    pub band: ConfidenceBand,
    pub is_interpolated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedAudioTarget {
    pub segment_id: SyncSegmentId,
    pub audio_chapter_id: Option<AudioChapterId>,
    pub audio_position_ms: u64,
    pub confidence: f32,
    pub band: ConfidenceBand,
    pub is_interpolated: bool,
}

fn segment_priority(seg: &SyncSegment) -> (u8, i32) {
    let manual = u8::from(seg.is_manual_override);
    let conf_milli = (seg.confidence.clamp(0.0, 1.0) * 1000.0) as i32;
    (manual, conf_milli)
}

/// Maps an audiobook timestamp (milliseconds) to the best matching ebook passage.
/// Prefers manual overrides on overlap, then higher confidence. Falls back to
/// bounded nearest-segment lookup with reduced confidence when between segments.
pub fn resolve_audio_to_text(
    segments: &[SyncSegment],
    audio_ms: u64,
) -> Option<ResolvedTextTarget> {
    if segments.is_empty() {
        return None;
    }

    let exact = segments
        .iter()
        .filter(|s| audio_ms >= s.audio_start_ms && audio_ms <= s.audio_end_ms)
        .max_by_key(|s| segment_priority(s));

    if let Some(seg) = exact {
        let audio_span = seg.audio_end_ms.saturating_sub(seg.audio_start_ms);
        let char_span = seg.char_end.saturating_sub(seg.char_start);
        let offset = if audio_span == 0 {
            seg.char_start
        } else {
            let ratio =
                ((audio_ms - seg.audio_start_ms) as f64 / audio_span as f64).clamp(0.0, 1.0);
            seg.char_start + (ratio * char_span as f64).round() as u32
        };
        let conf = seg.confidence.clamp(0.0, 1.0);
        return Some(ResolvedTextTarget {
            segment_id: seg.id,
            chapter_id: seg.chapter_id,
            text_block_id: seg.text_block_id,
            char_offset: offset.min(seg.char_end),
            confidence: conf,
            band: ConfidenceBand::from_score(conf),
            is_interpolated: false,
        });
    }

    // Outside exact spans: choose nearest segment by temporal distance and degrade confidence.
    let nearest = segments.iter().min_by_key(|s| {
        let dist = if audio_ms < s.audio_start_ms {
            s.audio_start_ms - audio_ms
        } else {
            audio_ms - s.audio_end_ms
        };
        (dist, u8::from(!s.is_manual_override))
    })?;

    let char_offset = if audio_ms < nearest.audio_start_ms {
        nearest.char_start
    } else {
        nearest.char_end
    };
    let degraded = (nearest.confidence.clamp(0.0, 1.0) * 0.70).clamp(0.0, 1.0);
    Some(ResolvedTextTarget {
        segment_id: nearest.id,
        chapter_id: nearest.chapter_id,
        text_block_id: nearest.text_block_id,
        char_offset,
        confidence: degraded,
        band: ConfidenceBand::from_score(degraded),
        is_interpolated: true,
    })
}

/// Maps an ebook chapter + character offset to the best matching audiobook timestamp.
/// Prefers manual overrides on overlap, then higher confidence. Falls back to the
/// nearest segment within the same chapter with degraded confidence.
pub fn resolve_text_to_audio(
    segments: &[SyncSegment],
    chapter_id: ChapterId,
    char_offset: u32,
) -> Option<ResolvedAudioTarget> {
    let chapter_segments: Vec<&SyncSegment> = segments
        .iter()
        .filter(|s| s.chapter_id == chapter_id)
        .collect();

    if chapter_segments.is_empty() {
        return None;
    }

    let exact = chapter_segments
        .iter()
        .copied()
        .filter(|s| char_offset >= s.char_start && char_offset <= s.char_end)
        .max_by_key(|s| segment_priority(s));

    if let Some(seg) = exact {
        let char_span = seg.char_end.saturating_sub(seg.char_start);
        let audio_span = seg.audio_end_ms.saturating_sub(seg.audio_start_ms);
        let audio_ms = if char_span == 0 {
            seg.audio_start_ms
        } else {
            let ratio = ((char_offset - seg.char_start) as f64 / char_span as f64).clamp(0.0, 1.0);
            seg.audio_start_ms + (ratio * audio_span as f64).round() as u64
        };
        let conf = seg.confidence.clamp(0.0, 1.0);
        return Some(ResolvedAudioTarget {
            segment_id: seg.id,
            audio_chapter_id: seg.audio_chapter_id,
            audio_position_ms: audio_ms.min(seg.audio_end_ms),
            confidence: conf,
            band: ConfidenceBand::from_score(conf),
            is_interpolated: false,
        });
    }

    let nearest = chapter_segments.iter().copied().min_by_key(|s| {
        let dist = if char_offset < s.char_start {
            s.char_start - char_offset
        } else {
            char_offset - s.char_end
        };
        (dist, u8::from(!s.is_manual_override))
    })?;

    let audio_ms = if char_offset < nearest.char_start {
        nearest.audio_start_ms
    } else {
        nearest.audio_end_ms
    };
    let degraded = (nearest.confidence.clamp(0.0, 1.0) * 0.70).clamp(0.0, 1.0);
    Some(ResolvedAudioTarget {
        segment_id: nearest.id,
        audio_chapter_id: nearest.audio_chapter_id,
        audio_position_ms: audio_ms,
        confidence: degraded,
        band: ConfidenceBand::from_score(degraded),
        is_interpolated: true,
    })
}
