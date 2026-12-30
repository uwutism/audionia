use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::ids::{
    AudioChapterId, AuthorId, ChapterId, EditionId, LibraryRootId, MediaAssetId, SeriesId,
    TextBlockId, WorkId,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Series {
    pub id: SeriesId,
    pub name: String,
    pub sort_name: String,
    pub description: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    pub id: AuthorId,
    pub name: String,
    pub sort_name: String,
    pub biography: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthorRole {
    Author,
    Narrator,
    Translator,
    Editor,
}

impl AuthorRole {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Author => "author",
            Self::Narrator => "narrator",
            Self::Translator => "translator",
            Self::Editor => "editor",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "narrator" => Self::Narrator,
            "translator" => Self::Translator,
            "editor" => Self::Editor,
            _ => Self::Author,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkAuthor {
    pub work_id: WorkId,
    pub author_id: AuthorId,
    pub role: AuthorRole,
    pub position: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work {
    pub id: WorkId,
    pub title: String,
    pub sort_title: String,
    pub original_title: Option<String>,
    pub language: Option<String>,
    pub description: Option<String>,
    pub published_year: Option<i32>,
    pub series_id: Option<SeriesId>,
    pub series_index: Option<String>,
    pub cover_cache_path: Option<String>,
    pub is_favorite: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditionKind {
    Ebook,
    Audiobook,
}

impl EditionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ebook => "ebook",
            Self::Audiobook => "audiobook",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        if raw == "audiobook" {
            Self::Audiobook
        } else {
            Self::Ebook
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaFormat {
    Epub,
    Fb2,
    Pdf,
    Txt,
    Mp3,
    M4b,
    M4a,
    Flac,
    Ogg,
    Opus,
    MultiAudio,
}

impl MediaFormat {
    pub const fn is_ebook(self) -> bool {
        matches!(self, Self::Epub | Self::Fb2 | Self::Pdf | Self::Txt)
    }

    pub const fn is_audiobook(self) -> bool {
        !self.is_ebook()
    }

    pub const fn expected_kind(self) -> EditionKind {
        if self.is_ebook() {
            EditionKind::Ebook
        } else {
            EditionKind::Audiobook
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Epub => "epub",
            Self::Fb2 => "fb2",
            Self::Pdf => "pdf",
            Self::Txt => "txt",
            Self::Mp3 => "mp3",
            Self::M4b => "m4b",
            Self::M4a => "m4a",
            Self::Flac => "flac",
            Self::Ogg => "ogg",
            Self::Opus => "opus",
            Self::MultiAudio => "multi_audio",
        }
    }

    pub fn from_db(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "epub" => Some(Self::Epub),
            "fb2" => Some(Self::Fb2),
            "pdf" => Some(Self::Pdf),
            "txt" => Some(Self::Txt),
            "mp3" => Some(Self::Mp3),
            "m4b" => Some(Self::M4b),
            "m4a" => Some(Self::M4a),
            "flac" => Some(Self::Flac),
            "ogg" => Some(Self::Ogg),
            "opus" => Some(Self::Opus),
            "multi_audio" => Some(Self::MultiAudio),
            _ => None,
        }
    }

    pub fn from_extension(ext: &str) -> Option<Self> {
        Self::from_db(ext.trim_start_matches('.'))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edition {
    pub id: EditionId,
    pub work_id: WorkId,
    pub kind: EditionKind,
    pub format: MediaFormat,
    pub title: String,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub isbn: Option<String>,
    pub narrator: Option<String>,
    pub is_abridged: bool,
    pub total_duration_ms: Option<u64>,
    pub page_count: Option<u32>,
    pub content_fingerprint: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaAsset {
    pub id: MediaAssetId,
    pub edition_id: EditionId,
    pub library_root_id: Option<LibraryRootId>,
    pub file_path: String,
    pub file_format: MediaFormat,
    pub file_size_bytes: u64,
    pub modified_ns: i64,
    pub sequence_index: i32,
    pub duration_ms: Option<u64>,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    pub channels: Option<u16>,
    pub content_hash: Option<String>,
    pub is_available: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chapter {
    pub id: ChapterId,
    pub edition_id: EditionId,
    pub chapter_index: i32,
    pub title: String,
    pub href: Option<String>,
    pub start_page: Option<u32>,
    pub char_length: u32,
    pub word_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextBlockKind {
    Heading,
    Paragraph,
    Quote,
    ListItem,
    Code,
    ImageCaption,
}

impl TextBlockKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Heading => "heading",
            Self::Paragraph => "paragraph",
            Self::Quote => "quote",
            Self::ListItem => "list_item",
            Self::Code => "code",
            Self::ImageCaption => "image_caption",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "heading" => Self::Heading,
            "quote" => Self::Quote,
            "list_item" => Self::ListItem,
            "code" => Self::Code,
            "image_caption" => Self::ImageCaption,
            _ => Self::Paragraph,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextBlock {
    pub id: TextBlockId,
    pub chapter_id: ChapterId,
    pub block_index: i32,
    pub kind: TextBlockKind,
    pub raw_text: String,
    pub normalized_text: String,
    pub char_start: u32,
    pub char_end: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioChapterSource {
    Embedded,
    File,
    Heuristic,
    Manual,
}

impl AudioChapterSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Embedded => "embedded",
            Self::File => "file",
            Self::Heuristic => "heuristic",
            Self::Manual => "manual",
        }
    }

    pub fn from_db(raw: &str) -> Self {
        match raw {
            "embedded" => Self::Embedded,
            "file" => Self::File,
            "manual" => Self::Manual,
            _ => Self::Heuristic,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioChapter {
    pub id: AudioChapterId,
    pub edition_id: EditionId,
    pub media_asset_id: Option<MediaAssetId>,
    pub chapter_index: i32,
    pub title: String,
    pub start_ms: u64,
    pub end_ms: u64,
    pub source: AudioChapterSource,
}
