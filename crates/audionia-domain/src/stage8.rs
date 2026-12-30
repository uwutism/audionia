use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{EditionId, WorkId};
use crate::library::BookmarkKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Reading,
    Listening,
}

impl ActivityKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reading => "reading",
            Self::Listening => "listening",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "listening" => Self::Listening,
            _ => Self::Reading,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivitySession {
    pub id: String,
    pub work_id: WorkId,
    pub edition_id: Option<EditionId>,
    pub kind: ActivityKind,
    pub duration_seconds: u64,
    pub started_at: DateTime<Utc>,
    pub ended_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailyActivityStat {
    pub date: String,
    pub reading_seconds: u64,
    pub listening_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ActivitySummary {
    pub total_reading_seconds: u64,
    pub total_listening_seconds: u64,
    pub today_reading_seconds: u64,
    pub today_listening_seconds: u64,
    pub session_count: u64,
    pub daily: Vec<DailyActivityStat>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    pub position: usize,
    pub work_id: WorkId,
    pub edition_id: EditionId,
    pub added_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportedBookmark {
    pub work_title: String,
    pub work_id: String,
    pub edition_id: Option<String>,
    pub edition_format: Option<String>,
    pub chapter_title: Option<String>,
    pub char_offset: Option<u32>,
    pub audio_position_ms: Option<u64>,
    pub kind: BookmarkKind,
    pub label: Option<String>,
    pub excerpt: Option<String>,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookmarkExportBundle {
    pub schema_version: u32,
    pub exported_at: DateTime<Utc>,
    pub app: String,
    pub bookmarks: Vec<ExportedBookmark>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShortcutBindings {
    pub toggle_play: String,
    pub seek_back: String,
    pub seek_forward: String,
    pub speed_down: String,
    pub speed_up: String,
    pub reader_search: String,
    pub reader_toc: String,
    pub prev_chapter: String,
    pub next_chapter: String,
}

impl Default for ShortcutBindings {
    fn default() -> Self {
        Self {
            toggle_play: "Space".to_string(),
            seek_back: "ArrowLeft".to_string(),
            seek_forward: "ArrowRight".to_string(),
            speed_down: "[".to_string(),
            speed_up: "]".to_string(),
            reader_search: "Ctrl+F".to_string(),
            reader_toc: "Ctrl+T".to_string(),
            prev_chapter: "PageUp".to_string(),
            next_chapter: "PageDown".to_string(),
        }
    }
}
