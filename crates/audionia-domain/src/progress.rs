use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{AudioChapterId, ChapterId, EditionId, MediaAssetId, TextBlockId, WorkId};
use crate::sync::{resolve_audio_to_text, resolve_text_to_audio, SyncSegment};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExperienceMode {
    Reading,
    Listening,
}

impl ExperienceMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reading => "reading",
            Self::Listening => "listening",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        if raw == "listening" {
            Self::Listening
        } else {
            Self::Reading
        }
    }
}

/// Independent historical last-reading position for a work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReadingProgress {
    pub work_id: WorkId,
    pub edition_id: EditionId,
    pub chapter_id: Option<ChapterId>,
    pub text_block_id: Option<TextBlockId>,
    pub char_offset: u32,
    pub page_number: Option<u32>,
    pub fraction: f32,
    pub updated_at: DateTime<Utc>,
}

/// Independent historical last-listening position for a work.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListeningProgress {
    pub work_id: WorkId,
    pub edition_id: EditionId,
    pub audio_chapter_id: Option<AudioChapterId>,
    pub media_asset_id: Option<MediaAssetId>,
    pub position_ms: u64,
    pub total_duration_ms: u64,
    pub playback_speed: f32,
    pub fraction: f32,
    pub updated_at: DateTime<Utc>,
}

/// Current unified active narrative position across reading and listening modes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveNarrativePosition {
    pub work_id: WorkId,
    pub active_mode: ExperienceMode,
    pub last_ebook_edition_id: Option<EditionId>,
    pub last_audio_edition_id: Option<EditionId>,
    pub chapter_id: Option<ChapterId>,
    pub text_block_id: Option<TextBlockId>,
    pub char_offset: Option<u32>,
    pub audio_position_ms: Option<u64>,
    pub sync_confidence: Option<f32>,
    pub updated_at: DateTime<Utc>,
}

/// Holds all three independent positions for a work and enforces the invariant that
/// switching modes NEVER overwrites the other mode's historical progress.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkProgressState {
    pub work_id: WorkId,
    pub reading: Option<ReadingProgress>,
    pub listening: Option<ListeningProgress>,
    pub active: Option<ActiveNarrativePosition>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModeTransitionOutcome {
    pub active: ActiveNarrativePosition,
    pub used_sync_mapping: bool,
    pub sync_confidence: Option<f32>,
}

impl WorkProgressState {
    pub fn empty(work_id: WorkId) -> Self {
        Self {
            work_id,
            reading: None,
            listening: None,
            active: None,
        }
    }

    pub fn record_reading(&mut self, progress: ReadingProgress) {
        let now = progress.updated_at;
        let last_audio = self.active.as_ref().and_then(|a| a.last_audio_edition_id);
        self.active = Some(ActiveNarrativePosition {
            work_id: self.work_id,
            active_mode: ExperienceMode::Reading,
            last_ebook_edition_id: Some(progress.edition_id),
            last_audio_edition_id: last_audio,
            chapter_id: progress.chapter_id,
            text_block_id: progress.text_block_id,
            char_offset: Some(progress.char_offset),
            audio_position_ms: self.active.as_ref().and_then(|a| a.audio_position_ms),
            sync_confidence: None,
            updated_at: now,
        });
        self.reading = Some(progress);
    }

    pub fn record_listening(&mut self, progress: ListeningProgress) {
        let now = progress.updated_at;
        let last_ebook = self.active.as_ref().and_then(|a| a.last_ebook_edition_id);
        self.active = Some(ActiveNarrativePosition {
            work_id: self.work_id,
            active_mode: ExperienceMode::Listening,
            last_ebook_edition_id: last_ebook,
            last_audio_edition_id: Some(progress.edition_id),
            chapter_id: self.active.as_ref().and_then(|a| a.chapter_id),
            text_block_id: self.active.as_ref().and_then(|a| a.text_block_id),
            char_offset: self.active.as_ref().and_then(|a| a.char_offset),
            audio_position_ms: Some(progress.position_ms),
            sync_confidence: None,
            updated_at: now,
        });
        self.listening = Some(progress);
    }

    /// Switches active mode from Listening to Reading without modifying `self.listening`.
    pub fn switch_to_reading(
        &mut self,
        ebook_edition_id: EditionId,
        segments: &[SyncSegment],
        now: DateTime<Utc>,
    ) -> ModeTransitionOutcome {
        let source_audio_ms = self
            .active
            .as_ref()
            .and_then(|a| a.audio_position_ms)
            .or_else(|| self.listening.as_ref().map(|l| l.position_ms));

        let resolved = source_audio_ms.and_then(|ms| resolve_audio_to_text(segments, ms));
        let last_audio = self
            .listening
            .as_ref()
            .map(|l| l.edition_id)
            .or_else(|| self.active.as_ref().and_then(|a| a.last_audio_edition_id));

        let (chapter_id, text_block_id, char_offset, used_sync, confidence) = match resolved {
            Some(target) => (
                Some(target.chapter_id),
                target.text_block_id,
                Some(target.char_offset),
                true,
                Some(target.confidence),
            ),
            None => (
                self.reading.as_ref().and_then(|r| r.chapter_id),
                self.reading.as_ref().and_then(|r| r.text_block_id),
                self.reading.as_ref().map(|r| r.char_offset),
                false,
                None,
            ),
        };

        let active = ActiveNarrativePosition {
            work_id: self.work_id,
            active_mode: ExperienceMode::Reading,
            last_ebook_edition_id: Some(ebook_edition_id),
            last_audio_edition_id: last_audio,
            chapter_id,
            text_block_id,
            char_offset,
            audio_position_ms: source_audio_ms,
            sync_confidence: confidence,
            updated_at: now,
        };
        self.active = Some(active.clone());
        ModeTransitionOutcome {
            active,
            used_sync_mapping: used_sync,
            sync_confidence: confidence,
        }
    }

    /// Switches active mode from Reading to Listening without modifying `self.reading`.
    pub fn switch_to_listening(
        &mut self,
        audio_edition_id: EditionId,
        segments: &[SyncSegment],
        now: DateTime<Utc>,
    ) -> ModeTransitionOutcome {
        let source_chapter = self
            .active
            .as_ref()
            .and_then(|a| a.chapter_id)
            .or_else(|| self.reading.as_ref().and_then(|r| r.chapter_id));
        let source_offset = self
            .active
            .as_ref()
            .and_then(|a| a.char_offset)
            .or_else(|| self.reading.as_ref().map(|r| r.char_offset))
            .unwrap_or(0);

        let resolved =
            source_chapter.and_then(|ch| resolve_text_to_audio(segments, ch, source_offset));
        let last_ebook = self
            .reading
            .as_ref()
            .map(|r| r.edition_id)
            .or_else(|| self.active.as_ref().and_then(|a| a.last_ebook_edition_id));

        let (audio_position_ms, used_sync, confidence) = match resolved {
            Some(target) => (
                Some(target.audio_position_ms),
                true,
                Some(target.confidence),
            ),
            None => (self.listening.as_ref().map(|l| l.position_ms), false, None),
        };

        let active = ActiveNarrativePosition {
            work_id: self.work_id,
            active_mode: ExperienceMode::Listening,
            last_ebook_edition_id: last_ebook,
            last_audio_edition_id: Some(audio_edition_id),
            chapter_id: source_chapter,
            text_block_id: self.active.as_ref().and_then(|a| a.text_block_id),
            char_offset: Some(source_offset),
            audio_position_ms,
            sync_confidence: confidence,
            updated_at: now,
        };
        self.active = Some(active.clone());
        ModeTransitionOutcome {
            active,
            used_sync_mapping: used_sync,
            sync_confidence: confidence,
        }
    }
}
