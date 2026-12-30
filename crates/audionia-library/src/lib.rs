pub mod covers;
pub mod matcher;
pub mod metadata_norm;
pub mod scanner;
pub mod watcher;

use std::path::{Path, PathBuf};

use audionia_domain::MediaFormat;
use audionia_formats::detect_format;
use thiserror::Error;

pub use covers::{
    cache_cover_bytes, detect_cover_mime, find_folder_cover, validate_cover_bytes, MAX_COVER_BYTES,
};
pub use matcher::{
    link_edition_to_work, suggest_edition_matches, unlink_edition_to_new_work, EditionMatcher,
    MatchCandidate, MatchEvaluation, MatchSignal, MatchSuggestion, AUTO_MERGE_THRESHOLD,
    SUGGESTION_THRESHOLD,
};
pub use metadata_norm::{
    author_sort_name, infer_metadata_from_path, normalize_series_name, normalize_sort_title,
    split_author_names, InferredPathMetadata,
};
pub use scanner::{compute_partial_sha256, LibraryScanner, ScanProgress, ScanReport};
pub use watcher::{LibraryWatchEvent, LibraryWatcher, PollingSnapshot, DEFAULT_DEBOUNCE_MS};

#[derive(Debug, Error)]
pub enum LibraryError {
    #[error("library path is empty")]
    EmptyPath,
    #[error("library path does not exist: {0}")]
    NotFound(String),
    #[error("library path is not a directory: {0}")]
    NotADirectory(String),
    #[error("library path is unreadable ({0}): {1}")]
    Unreadable(String, String),
    #[error("system or filesystem root cannot be added as a library: {0}")]
    SystemOrRoot(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("database error: {0}")]
    Db(#[from] audionia_db::DbError),
    #[error("format error: {0}")]
    Format(String),
    #[error("invalid cover image: {0}")]
    InvalidCover(String),
    #[error("entity not found: {0}")]
    EntityNotFound(String),
    #[error("watcher error: {0}")]
    Watch(String),
}

impl From<audionia_formats::FormatError> for LibraryError {
    fn from(err: audionia_formats::FormatError) -> Self {
        Self::Format(err.to_string())
    }
}

#[derive(Debug, Clone)]
pub struct DiscoveredMediaFile {
    pub path: PathBuf,
    pub format: MediaFormat,
    pub file_size_bytes: u64,
    pub modified_ns: i64,
}

#[derive(Debug, Clone)]
pub struct LibraryScannerConfig {
    pub follow_symlinks: bool,
    pub max_depth: Option<usize>,
}

impl Default for LibraryScannerConfig {
    fn default() -> Self {
        Self {
            follow_symlinks: true,
            max_depth: None,
        }
    }
}

/// Returns true if the file has a supported Audionia ebook or audiobook extension.
pub fn is_supported_media_file(path: &Path) -> bool {
    detect_format(path).is_some()
}

/// Filters hidden and OS metadata directories during recursive library scans.
pub fn is_ignored_directory(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.starts_with('.')
        || matches!(
            lower.as_str(),
            "$recycle.bin"
                | "system volume information"
                | ".git"
                | "__macosx"
                | "@eadir"
                | "lost.dir"
                | "node_modules"
        )
}

/// Validates that a local directory is safe and readable to register as a library root.
pub fn validate_library_root(raw_path: &str) -> Result<PathBuf, LibraryError> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(LibraryError::EmptyPath);
    }
    let path = Path::new(trimmed);
    let meta = std::fs::metadata(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            LibraryError::NotFound(trimmed.to_string())
        } else {
            LibraryError::Unreadable(trimmed.to_string(), e.to_string())
        }
    })?;
    if !meta.is_dir() {
        return Err(LibraryError::NotADirectory(trimmed.to_string()));
    }
    std::fs::read_dir(path)
        .map_err(|e| LibraryError::Unreadable(trimmed.to_string(), e.to_string()))?;

    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if canonical.parent().is_none() {
        return Err(LibraryError::SystemOrRoot(canonical.display().to_string()));
    }
    Ok(path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_supported_media_and_ignores_system_dirs() {
        assert!(is_supported_media_file(Path::new("dune.epub")));
        assert!(is_supported_media_file(Path::new("dune.m4b")));
        assert!(!is_supported_media_file(Path::new("cover.jpg")));

        assert!(is_ignored_directory(".git"));
        assert!(is_ignored_directory("$Recycle.Bin"));
        assert!(is_ignored_directory("__MACOSX"));
        assert!(!is_ignored_directory("Audiobooks"));
    }

    #[test]
    fn rejects_empty_and_missing_library_roots() {
        assert!(matches!(
            validate_library_root("   "),
            Err(LibraryError::EmptyPath)
        ));
        assert!(matches!(
            validate_library_root("Z:/__audionia_nonexistent_dir__"),
            Err(LibraryError::NotFound(_) | LibraryError::Unreadable(_, _))
        ));
    }
}
