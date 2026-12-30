use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{
    BookmarkId, ChapterId, EditionId, ImportJobId, LibraryRootId, TextBlockId, WorkId,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookmarkKind {
    Bookmark,
    Highlight,
    Note,
}

impl BookmarkKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Bookmark => "bookmark",
            Self::Highlight => "highlight",
            Self::Note => "note",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "highlight" => Self::Highlight,
            "note" => Self::Note,
            _ => Self::Bookmark,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: BookmarkId,
    pub work_id: WorkId,
    pub edition_id: Option<EditionId>,
    pub chapter_id: Option<ChapterId>,
    pub text_block_id: Option<TextBlockId>,
    pub char_offset: Option<u32>,
    pub char_end: Option<u32>,
    pub audio_position_ms: Option<u64>,
    pub kind: BookmarkKind,
    pub label: Option<String>,
    pub excerpt: Option<String>,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LibraryPlatform {
    Windows,
    AndroidSaf,
    Linux,
    Other,
}

impl LibraryPlatform {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Windows => "windows",
            Self::AndroidSaf => "android_saf",
            Self::Linux => "linux",
            Self::Other => "other",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "windows" => Self::Windows,
            "android_saf" => Self::AndroidSaf,
            "linux" => Self::Linux,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContentHint {
    Mixed,
    Ebooks,
    Audiobooks,
}

impl ContentHint {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mixed => "mixed",
            Self::Ebooks => "ebooks",
            Self::Audiobooks => "audiobooks",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "ebooks" => Self::Ebooks,
            "audiobooks" => Self::Audiobooks,
            _ => Self::Mixed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryRoot {
    pub id: LibraryRootId,
    pub path: String,
    pub display_name: String,
    pub platform: LibraryPlatform,
    pub content_hint: ContentHint,
    pub is_enabled: bool,
    pub last_scan_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportJobType {
    Scan,
    ParseEbook,
    ProbeAudio,
    MatchEditions,
    SyncAlign,
}

impl ImportJobType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Scan => "scan",
            Self::ParseEbook => "parse_ebook",
            Self::ProbeAudio => "probe_audio",
            Self::MatchEditions => "match_editions",
            Self::SyncAlign => "sync_align",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "parse_ebook" => Self::ParseEbook,
            "probe_audio" => Self::ProbeAudio,
            "match_editions" => Self::MatchEditions,
            "sync_align" => Self::SyncAlign,
            _ => Self::Scan,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportJobStatus {
    Queued,
    Running,
    Completed,
    Failed,
    Cancelled,
}

impl ImportJobStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "running" => Self::Running,
            "completed" => Self::Completed,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            _ => Self::Queued,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportJob {
    pub id: ImportJobId,
    pub job_type: ImportJobType,
    pub target_id: Option<String>,
    pub status: ImportJobStatus,
    pub progress_fraction: f32,
    pub message: Option<String>,
    pub error_detail: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
