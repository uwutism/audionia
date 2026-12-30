pub mod audio_service;
pub mod reader_service;
pub mod stage8_service;
pub mod sync_service;

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use audionia_audio::AudioError;
use audionia_db::{Database, DbError};
use audionia_domain::*;
use audionia_formats::FormatError;
use audionia_library::{
    link_edition_to_work, suggest_edition_matches, unlink_edition_to_new_work,
    validate_library_root, LibraryError, LibraryScanner, LibraryScannerConfig, LibraryWatcher,
    MatchSuggestion, ScanProgress, ScanReport,
};
use audionia_sync::SyncError;
use thiserror::Error;

pub use audio_service::AudioService;
pub use audionia_audio::{
    AudiobookPlayer, AudiobookSource, PlaybackSnapshot, PlaybackSpeed, PlaybackState,
    SleepTimerSpec, DEFAULT_SEEK_BACK_MS, DEFAULT_SEEK_FORWARD_MS,
};
pub use audionia_db::CatalogSnapshot;
pub use chrono::Utc;
pub use reader_service::{OpenedReaderEdition, ReaderService};
pub use stage8_service::{BookmarkImportReport, BookmarkService, QueueService, StatsService};
pub use sync_service::{SyncService, UnifiedTransitionResult};

pub const APP_NAME: &str = "Audionia";
pub const APP_ID: &str = "com.audionia.app";

#[derive(Debug, Error)]
pub enum AppError {
    #[error("database error: {0}")]
    Db(#[from] DbError),
    #[error("library error: {0}")]
    Library(#[from] LibraryError),
    #[error("domain error: {0}")]
    Domain(#[from] DomainError),
    #[error("audio error: {0}")]
    Audio(#[from] AudioError),
    #[error("sync error: {0}")]
    Sync(#[from] SyncError),
    #[error("format error: {0}")]
    Format(String),
}

impl From<FormatError> for AppError {
    fn from(err: FormatError) -> Self {
        Self::Format(err.to_string())
    }
}

/// Resolves Audionia's local data directory without relying on any remote service.
pub fn resolve_data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("AUDIONIA_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            if !local.trim().is_empty() {
                return PathBuf::from(local).join("Audionia");
            }
        }
        PathBuf::from(".audionia")
    }

    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            if !xdg.trim().is_empty() {
                return PathBuf::from(xdg).join("audionia");
            }
        }
        if let Ok(home) = std::env::var("HOME") {
            if !home.trim().is_empty() {
                return PathBuf::from(home)
                    .join(".local")
                    .join("share")
                    .join("audionia");
            }
        }
        PathBuf::from(".audionia")
    }
}

/// Top-level application service container. Presentation layers depend on this
/// facade and never access SQLite, decoders, or filesystem internals directly.
#[derive(Clone)]
pub struct AudioniaApp {
    db: Database,
    data_dir: PathBuf,
}

impl AudioniaApp {
    pub async fn open_default() -> Result<Self, AppError> {
        let data_dir = resolve_data_dir();
        let db_path = data_dir.join("audionia.db");
        let db = Database::open(&db_path).await?;
        Ok(Self { db, data_dir })
    }

    pub async fn open_in_memory() -> Result<Self, AppError> {
        let db = Database::open_in_memory().await?;
        Ok(Self {
            db,
            data_dir: PathBuf::from(":memory:"),
        })
    }

    pub fn data_dir(&self) -> &PathBuf {
        &self.data_dir
    }

    pub fn covers_dir(&self) -> PathBuf {
        if self.data_dir.as_os_str() == ":memory:" {
            std::env::temp_dir().join("audionia_memory_covers")
        } else {
            self.data_dir.join("covers")
        }
    }

    pub fn library(&self) -> LibraryService<'_> {
        LibraryService {
            db: &self.db,
            covers_dir: self.covers_dir(),
        }
    }

    pub fn progress(&self) -> ProgressService<'_> {
        ProgressService { db: &self.db }
    }

    pub fn settings(&self) -> SettingsService<'_> {
        SettingsService { db: &self.db }
    }

    pub fn reader(&self) -> ReaderService<'_> {
        ReaderService::new(&self.db)
    }

    pub fn audio(&self) -> AudioService<'_> {
        AudioService::new(&self.db)
    }

    pub fn bookmarks(&self) -> BookmarkService<'_> {
        BookmarkService::new(&self.db)
    }

    pub fn stats(&self) -> StatsService<'_> {
        StatsService::new(&self.db)
    }

    pub fn queue(&self) -> QueueService<'_> {
        QueueService::new(&self.db)
    }

    pub fn sync(&self) -> SyncService<'_> {
        SyncService::new(&self.db)
    }

    pub async fn verify_database_integrity(&self) -> Result<bool, AppError> {
        Ok(self.db.verify_integrity().await?)
    }

    pub async fn shutdown(&self) {
        self.db.close().await;
    }
}

pub struct LibraryService<'a> {
    db: &'a Database,
    covers_dir: PathBuf,
}

impl<'a> LibraryService<'a> {
    pub async fn scan_root<F>(
        &self,
        root: &LibraryRoot,
        cancel: &AtomicBool,
        progress_cb: F,
    ) -> Result<ScanReport, AppError>
    where
        F: Fn(ScanProgress) + Send + Sync,
    {
        let scanner = LibraryScanner::new(LibraryScannerConfig::default());
        Ok(scanner
            .scan_root(self.db, root, &self.covers_dir, cancel, progress_cb)
            .await?)
    }

    pub async fn scan_all_roots<F>(
        &self,
        cancel: &AtomicBool,
        progress_cb: F,
    ) -> Result<Vec<ScanReport>, AppError>
    where
        F: Fn(ScanProgress) + Send + Sync,
    {
        let roots = self.db.list_library_roots().await?;
        let scanner = LibraryScanner::new(LibraryScannerConfig::default());
        let mut reports = Vec::with_capacity(roots.len());
        for root in &roots {
            if !root.is_enabled {
                continue;
            }
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let report = scanner
                .scan_root(self.db, root, &self.covers_dir, cancel, &progress_cb)
                .await?;
            reports.push(report);
        }
        Ok(reports)
    }

    pub async fn list_import_jobs(&self, limit: u32) -> Result<Vec<ImportJob>, AppError> {
        Ok(self.db.list_recent_import_jobs(limit).await?)
    }

    pub async fn update_work_metadata(&self, work: &Work) -> Result<(), AppError> {
        Ok(self.db.upsert_work(work).await?)
    }

    pub async fn link_edition_to_work(
        &self,
        edition_id: EditionId,
        target_work_id: WorkId,
    ) -> Result<(), AppError> {
        Ok(link_edition_to_work(self.db, edition_id, target_work_id).await?)
    }

    pub async fn unlink_edition_to_new_work(
        &self,
        edition_id: EditionId,
    ) -> Result<Work, AppError> {
        Ok(unlink_edition_to_new_work(self.db, edition_id).await?)
    }

    pub async fn suggest_edition_matches(&self) -> Result<Vec<MatchSuggestion>, AppError> {
        Ok(suggest_edition_matches(self.db).await?)
    }

    pub async fn cleanup_orphans(&self) -> Result<(usize, usize, usize), AppError> {
        Ok(self.db.cleanup_orphan_editions_and_works().await?)
    }

    pub fn start_library_watcher(
        &self,
        roots: &[LibraryRoot],
    ) -> Result<
        (
            LibraryWatcher,
            tokio::sync::mpsc::UnboundedReceiver<audionia_library::LibraryWatchEvent>,
        ),
        AppError,
    > {
        let pairs: Vec<(LibraryRootId, PathBuf)> = roots
            .iter()
            .filter(|r| r.is_enabled)
            .map(|r| (r.id, PathBuf::from(&r.path)))
            .collect();
        Ok(LibraryWatcher::watch(
            pairs,
            std::time::Duration::from_millis(audionia_library::DEFAULT_DEBOUNCE_MS),
        )?)
    }

    pub async fn list_works(&self) -> Result<Vec<Work>, AppError> {
        Ok(self.db.list_works().await?)
    }

    pub async fn load_catalog_snapshot(
        &self,
        include_assets: bool,
    ) -> Result<CatalogSnapshot, AppError> {
        Ok(self.db.load_catalog_snapshot(include_assets).await?)
    }

    pub async fn search_works(&self, query: &str) -> Result<Vec<Work>, AppError> {
        Ok(self.db.search_works(query).await?)
    }

    pub async fn list_authors(&self) -> Result<Vec<Author>, AppError> {
        Ok(self.db.list_authors().await?)
    }

    pub async fn list_authors_for_work(
        &self,
        work_id: WorkId,
    ) -> Result<Vec<(Author, AuthorRole)>, AppError> {
        Ok(self.db.list_authors_for_work(work_id).await?)
    }

    pub async fn list_works_by_author(&self, author_id: AuthorId) -> Result<Vec<Work>, AppError> {
        Ok(self.db.list_works_by_author(author_id).await?)
    }

    pub async fn list_series(&self) -> Result<Vec<Series>, AppError> {
        Ok(self.db.list_series().await?)
    }

    pub async fn list_works_in_series(&self, series_id: SeriesId) -> Result<Vec<Work>, AppError> {
        Ok(self.db.list_works_in_series(series_id).await?)
    }

    pub async fn list_favorite_works(&self) -> Result<Vec<Work>, AppError> {
        Ok(self.db.list_favorite_works().await?)
    }

    pub async fn set_work_favorite(
        &self,
        work_id: WorkId,
        is_favorite: bool,
    ) -> Result<bool, AppError> {
        Ok(self.db.set_work_favorite(work_id, is_favorite).await?)
    }

    pub async fn list_editions_for_work(&self, work_id: WorkId) -> Result<Vec<Edition>, AppError> {
        Ok(self.db.list_editions_for_work(work_id).await?)
    }

    pub async fn get_work_by_id(&self, work_id: WorkId) -> Result<Option<Work>, AppError> {
        Ok(self.db.get_work_by_id(work_id).await?)
    }

    pub async fn list_media_assets_for_edition(
        &self,
        edition_id: EditionId,
    ) -> Result<Vec<MediaAsset>, AppError> {
        Ok(self.db.list_media_assets_for_edition(edition_id).await?)
    }

    pub async fn list_chapters_for_edition(
        &self,
        edition_id: EditionId,
    ) -> Result<Vec<Chapter>, AppError> {
        Ok(self.db.list_chapters_for_edition(edition_id).await?)
    }

    pub async fn list_bookmarks_for_work(
        &self,
        work_id: WorkId,
    ) -> Result<Vec<Bookmark>, AppError> {
        Ok(self.db.list_bookmarks_for_work(work_id).await?)
    }

    pub async fn upsert_bookmark(&self, bookmark: &Bookmark) -> Result<(), AppError> {
        Ok(self.db.upsert_bookmark(bookmark).await?)
    }

    pub async fn delete_bookmark(&self, id: BookmarkId) -> Result<bool, AppError> {
        Ok(self.db.delete_bookmark(id).await?)
    }

    pub async fn list_roots(&self) -> Result<Vec<LibraryRoot>, AppError> {
        Ok(self.db.list_library_roots().await?)
    }

    pub async fn remove_root(&self, root_id: LibraryRootId) -> Result<bool, AppError> {
        Ok(self.db.remove_library_root(root_id).await?)
    }

    pub async fn add_local_root(
        &self,
        raw_path: &str,
        content_hint: ContentHint,
    ) -> Result<LibraryRoot, AppError> {
        let validated = validate_library_root(raw_path)?;
        let display_name = validated
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| validated.display().to_string());

        let platform = if cfg!(target_os = "windows") {
            LibraryPlatform::Windows
        } else if cfg!(target_os = "linux") {
            LibraryPlatform::Linux
        } else {
            LibraryPlatform::Other
        };

        let root = LibraryRoot {
            id: LibraryRootId::new(),
            path: validated.display().to_string(),
            display_name,
            platform,
            content_hint,
            is_enabled: true,
            last_scan_at: None,
            created_at: Utc::now(),
        };
        self.db.upsert_library_root(&root).await?;
        Ok(root)
    }

    pub async fn register_work_with_editions(
        &self,
        work: &Work,
        editions: &[Edition],
    ) -> Result<(), AppError> {
        self.db.upsert_work(work).await?;
        for edition in editions {
            self.db.upsert_edition(edition).await?;
        }
        Ok(())
    }

    pub async fn register_media_asset(&self, asset: &MediaAsset) -> Result<(), AppError> {
        Ok(self.db.upsert_media_asset(asset).await?)
    }
}

pub struct ProgressService<'a> {
    db: &'a Database,
}

impl<'a> ProgressService<'a> {
    pub async fn load_state(&self, work_id: WorkId) -> Result<WorkProgressState, AppError> {
        let reading = self.db.get_reading_progress(work_id).await?;
        let listening = self.db.get_listening_progress(work_id).await?;
        let active = self.db.get_active_narrative_position(work_id).await?;
        Ok(WorkProgressState {
            work_id,
            reading,
            listening,
            active,
        })
    }

    pub async fn record_reading(&self, progress: ReadingProgress) -> Result<(), AppError> {
        let mut state = self.load_state(progress.work_id).await?;
        state.record_reading(progress.clone());
        self.db.save_reading_progress(&progress).await?;
        if let Some(active) = &state.active {
            self.db.save_active_narrative_position(active).await?;
        }
        Ok(())
    }

    pub async fn record_listening(&self, progress: ListeningProgress) -> Result<(), AppError> {
        let mut state = self.load_state(progress.work_id).await?;
        state.record_listening(progress.clone());
        self.db.save_listening_progress(&progress).await?;
        if let Some(active) = &state.active {
            self.db.save_active_narrative_position(active).await?;
        }
        Ok(())
    }

    pub async fn switch_to_reading(
        &self,
        work_id: WorkId,
        ebook_edition_id: EditionId,
        mapping_id: Option<SyncMappingId>,
    ) -> Result<ModeTransitionOutcome, AppError> {
        let mut state = self.load_state(work_id).await?;
        let segments = match mapping_id {
            Some(id) => self.db.list_sync_segments(id).await?,
            None => Vec::new(),
        };
        let outcome = state.switch_to_reading(ebook_edition_id, &segments, Utc::now());
        self.db
            .save_active_narrative_position(&outcome.active)
            .await?;
        Ok(outcome)
    }

    pub async fn switch_to_listening(
        &self,
        work_id: WorkId,
        audio_edition_id: EditionId,
        mapping_id: Option<SyncMappingId>,
    ) -> Result<ModeTransitionOutcome, AppError> {
        let mut state = self.load_state(work_id).await?;
        let segments = match mapping_id {
            Some(id) => self.db.list_sync_segments(id).await?,
            None => Vec::new(),
        };
        let outcome = state.switch_to_listening(audio_edition_id, &segments, Utc::now());
        self.db
            .save_active_narrative_position(&outcome.active)
            .await?;
        Ok(outcome)
    }
}

pub struct SettingsService<'a> {
    db: &'a Database,
}

impl<'a> SettingsService<'a> {
    pub async fn load(&self) -> Result<ApplicationSettings, AppError> {
        Ok(self.db.load_settings().await?)
    }

    pub async fn save(&self, settings: &ApplicationSettings) -> Result<(), AppError> {
        Ok(self.db.save_settings(settings).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn app_services_manage_settings_roots_and_independent_progress() {
        let app = AudioniaApp::open_in_memory()
            .await
            .expect("open in-memory app");
        let now = Utc::now();

        let mut settings = app.settings().load().await.unwrap();
        assert_eq!(settings.theme_mode, ThemeMode::System);
        settings.theme_mode = ThemeMode::Light;
        app.settings().save(&settings).await.unwrap();
        assert_eq!(
            app.settings().load().await.unwrap().theme_mode,
            ThemeMode::Light
        );

        let work = Work {
            id: WorkId::new(),
            title: "Glass Compass".into(),
            sort_title: "glass compass".into(),
            original_title: None,
            language: Some("en".into()),
            description: None,
            published_year: Some(2025),
            series_id: None,
            series_index: None,
            cover_cache_path: None,
            is_favorite: false,
            created_at: now,
            updated_at: now,
        };
        let ebook = Edition {
            id: EditionId::new(),
            work_id: work.id,
            kind: EditionKind::Ebook,
            format: MediaFormat::Epub,
            title: "Glass Compass EPUB".into(),
            language: Some("en".into()),
            publisher: None,
            isbn: None,
            narrator: None,
            is_abridged: false,
            total_duration_ms: None,
            page_count: Some(200),
            content_fingerprint: None,
            created_at: now,
            updated_at: now,
        };
        let audio = Edition {
            id: EditionId::new(),
            work_id: work.id,
            kind: EditionKind::Audiobook,
            format: MediaFormat::Mp3,
            title: "Glass Compass MP3".into(),
            language: Some("en".into()),
            publisher: None,
            isbn: None,
            narrator: None,
            is_abridged: false,
            total_duration_ms: Some(18_000_000),
            page_count: None,
            content_fingerprint: None,
            created_at: now,
            updated_at: now,
        };

        app.library()
            .register_work_with_editions(&work, &[ebook.clone(), audio.clone()])
            .await
            .unwrap();
        assert_eq!(app.library().list_works().await.unwrap().len(), 1);
        assert_eq!(
            app.library()
                .list_editions_for_work(work.id)
                .await
                .unwrap()
                .len(),
            2
        );

        app.progress()
            .record_reading(ReadingProgress {
                work_id: work.id,
                edition_id: ebook.id,
                chapter_id: None,
                text_block_id: None,
                char_offset: 300,
                page_number: Some(12),
                fraction: 0.15,
                updated_at: now,
            })
            .await
            .unwrap();
        app.progress()
            .record_listening(ListeningProgress {
                work_id: work.id,
                edition_id: audio.id,
                audio_chapter_id: None,
                media_asset_id: None,
                position_ms: 90_000,
                total_duration_ms: 18_000_000,
                playback_speed: 1.0,
                fraction: 0.005,
                updated_at: now,
            })
            .await
            .unwrap();

        let _ = app
            .progress()
            .switch_to_reading(work.id, ebook.id, None)
            .await
            .unwrap();
        let state = app.progress().load_state(work.id).await.unwrap();
        assert_eq!(state.reading.unwrap().char_offset, 300);
        assert_eq!(state.listening.unwrap().position_ms, 90_000);
        assert_eq!(state.active.unwrap().active_mode, ExperienceMode::Reading);

        app.shutdown().await;
    }
}
