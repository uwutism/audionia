pub mod audio_meta;
pub mod epub;
pub mod fb2;
pub mod pdf;
mod text;
pub mod txt;

use std::path::{Component, Path, PathBuf};

use audionia_domain::{AudioChapter, Chapter, EditionId, MediaFormat, TextBlock};
use thiserror::Error;

pub use audio_meta::{extract_mp4_chpl_chapters, LoftyAudioMetadataExtractor};
pub use epub::EpubParser;
pub use fb2::Fb2Parser;
pub use pdf::PdfParser;
pub use txt::TxtParser;

#[derive(Debug, Error)]
pub enum FormatError {
    #[error("unsupported media format: {0}")]
    UnsupportedFormat(String),
    #[error("unsafe archive entry path rejected: {0}")]
    UnsafeArchivePath(String),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Default)]
pub struct ExtractedMetadata {
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub narrator: Option<String>,
    pub series_name: Option<String>,
    pub series_index: Option<String>,
    pub language: Option<String>,
    pub description: Option<String>,
    pub published_year: Option<i32>,
    pub isbn: Option<String>,
    pub publisher: Option<String>,
    pub cover_bytes: Option<Vec<u8>>,
    pub cover_mime: Option<String>,
    pub page_count: Option<u32>,
    pub duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddedImage {
    pub id: String,
    pub mime_type: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocEntry {
    pub title: String,
    pub chapter_index: usize,
    pub href: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ReaderDocument {
    pub format: MediaFormat,
    pub metadata: ExtractedMetadata,
    pub chapters: Vec<Chapter>,
    pub text_blocks: Vec<TextBlock>,
    pub images: Vec<EmbeddedImage>,
    pub toc: Vec<TocEntry>,
    pub is_scanned_pdf: bool,
}

#[derive(Debug, Clone)]
pub struct ParsedEbook {
    pub format: MediaFormat,
    pub metadata: ExtractedMetadata,
    pub chapters: Vec<Chapter>,
    pub text_blocks: Vec<TextBlock>,
    pub is_scanned_pdf: bool,
}

impl From<ReaderDocument> for ParsedEbook {
    fn from(doc: ReaderDocument) -> Self {
        Self {
            format: doc.format,
            metadata: doc.metadata,
            chapters: doc.chapters,
            text_blocks: doc.text_blocks,
            is_scanned_pdf: doc.is_scanned_pdf,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ProbedAudio {
    pub format: MediaFormat,
    pub metadata: ExtractedMetadata,
    pub duration_ms: u64,
    pub bitrate_kbps: Option<u32>,
    pub sample_rate_hz: Option<u32>,
    pub channels: Option<u16>,
    pub chapters: Vec<AudioChapter>,
}

pub trait EbookParser: Send + Sync {
    fn supported_format(&self) -> MediaFormat;
    fn parse_file(&self, path: &Path) -> Result<ParsedEbook, FormatError>;
}

pub trait AudioMetadataExtractor: Send + Sync {
    fn probe_file(&self, path: &Path) -> Result<ProbedAudio, FormatError>;
}

/// Detects a supported Audionia ebook or audiobook format from a file extension.
pub fn detect_format(path: &Path) -> Option<MediaFormat> {
    let ext = path.extension()?.to_str()?;
    MediaFormat::from_extension(ext)
}

/// Dispatches ebook parsing by detected file format into a full `ReaderDocument`.
pub fn parse_ebook(path: &Path, edition_id: EditionId) -> Result<ReaderDocument, FormatError> {
    let format = detect_format(path)
        .ok_or_else(|| FormatError::UnsupportedFormat(path.display().to_string()))?;

    match format {
        MediaFormat::Txt => TxtParser.parse_reader_document(path, edition_id),
        MediaFormat::Fb2 => Fb2Parser.parse_reader_document(path, edition_id),
        MediaFormat::Epub => EpubParser.parse_reader_document(path, edition_id),
        MediaFormat::Pdf => PdfParser.parse_reader_document(path, edition_id),
        other => Err(FormatError::UnsupportedFormat(format!(
            "{} is not an ebook format",
            other.as_str()
        ))),
    }
}

/// Validates an archive member path (e.g., inside EPUB ZIP containers) to prevent
/// path traversal (Zip Slip), absolute paths, Windows drive prefixes, and null bytes.
pub fn validate_archive_entry_path(entry: &str) -> Result<PathBuf, FormatError> {
    if entry.is_empty() || entry.contains('\0') {
        return Err(FormatError::UnsafeArchivePath(entry.to_string()));
    }
    let normalized = entry.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(FormatError::UnsafeArchivePath(entry.to_string()));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return Err(FormatError::UnsafeArchivePath(entry.to_string()));
    }

    let mut clean = PathBuf::new();
    for component in Path::new(&normalized).components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(FormatError::UnsafeArchivePath(entry.to_string()));
            }
        }
    }

    if clean.as_os_str().is_empty() {
        return Err(FormatError::UnsafeArchivePath(entry.to_string()));
    }
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_supported_ebook_and_audio_extensions() {
        assert_eq!(
            detect_format(Path::new("book.EPUB")),
            Some(MediaFormat::Epub)
        );
        assert_eq!(
            detect_format(Path::new("novel.fb2")),
            Some(MediaFormat::Fb2)
        );
        assert_eq!(
            detect_format(Path::new("paper.pdf")),
            Some(MediaFormat::Pdf)
        );
        assert_eq!(
            detect_format(Path::new("notes.txt")),
            Some(MediaFormat::Txt)
        );
        assert_eq!(
            detect_format(Path::new("track.m4b")),
            Some(MediaFormat::M4b)
        );
        assert_eq!(
            detect_format(Path::new("ch01.opus")),
            Some(MediaFormat::Opus)
        );
        assert_eq!(detect_format(Path::new("archive.zip")), None);
    }

    #[test]
    fn archive_path_validator_blocks_traversal_and_absolute_paths() {
        assert_eq!(
            validate_archive_entry_path("OEBPS/text/ch01.xhtml").unwrap(),
            PathBuf::from("OEBPS/text/ch01.xhtml")
        );
        assert!(validate_archive_entry_path("../secret.txt").is_err());
        assert!(validate_archive_entry_path("OEBPS/../../etc/passwd").is_err());
        assert!(validate_archive_entry_path("/etc/passwd").is_err());
        assert!(validate_archive_entry_path(r"C:\Windows\System32\cmd.exe").is_err());
        assert!(validate_archive_entry_path("bad\0name.xhtml").is_err());
        assert!(validate_archive_entry_path("").is_err());
    }
}
