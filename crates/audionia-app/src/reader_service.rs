use std::path::Path;

use audionia_db::Database;
use audionia_domain::{
    Bookmark, BookmarkId, BookmarkKind, Chapter, ChapterId, EditionId, ReadingProgress, TextBlock,
    TextBlockId, WorkId,
};
use audionia_formats::parse_ebook;
use chrono::Utc;

use crate::{AppError, ProgressService};

#[derive(Debug, Clone)]
pub struct OpenedReaderEdition {
    pub work_id: WorkId,
    pub edition_id: EditionId,
    pub chapters: Vec<Chapter>,
    pub current_chapter_id: Option<ChapterId>,
    pub text_blocks: Vec<TextBlock>,
    pub is_scanned_pdf: bool,
    pub saved_progress: Option<ReadingProgress>,
}

/// Facade for ebook opening, lazy chapter parsing, in-book search, bookmarks, and reading progress.
pub struct ReaderService<'a> {
    db: &'a Database,
}

impl<'a> ReaderService<'a> {
    pub(crate) fn new(db: &'a Database) -> Self {
        Self { db }
    }

    /// Loads chapters for an ebook edition from SQLite; if none are cached yet, lazily parses
    /// the primary `MediaAsset` via `audionia_formats::parse_ebook` and persists the result.
    pub async fn open_ebook_edition(
        &self,
        work_id: WorkId,
        edition_id: EditionId,
    ) -> Result<OpenedReaderEdition, AppError> {
        let mut chapters = self.db.list_chapters_for_edition(edition_id).await?;
        let mut is_scanned_pdf = false;

        if chapters.is_empty() {
            let assets = self.db.list_media_assets_for_edition(edition_id).await?;
            if let Some(primary) = assets.first() {
                let doc = parse_ebook(Path::new(&primary.file_path), edition_id)?;
                is_scanned_pdf = doc.is_scanned_pdf;
                self.db
                    .replace_chapters_and_blocks(edition_id, &doc.chapters, &doc.text_blocks)
                    .await?;
                chapters = doc.chapters;
            }
        }

        let saved_progress = self.db.get_reading_progress(work_id).await?;
        let current_chapter_id = saved_progress
            .as_ref()
            .filter(|p| p.edition_id == edition_id)
            .and_then(|p| p.chapter_id)
            .filter(|ch_id| chapters.iter().any(|c| c.id == *ch_id))
            .or_else(|| chapters.first().map(|c| c.id));

        let text_blocks = match current_chapter_id {
            Some(ch_id) => self.load_chapter_blocks(ch_id).await?,
            None => Vec::new(),
        };

        Ok(OpenedReaderEdition {
            work_id,
            edition_id,
            chapters,
            current_chapter_id,
            text_blocks,
            is_scanned_pdf,
            saved_progress,
        })
    }

    pub async fn load_chapter_blocks(
        &self,
        chapter_id: ChapterId,
    ) -> Result<Vec<TextBlock>, AppError> {
        Ok(self.db.list_text_blocks_for_chapter(chapter_id).await?)
    }

    pub async fn search_in_edition(
        &self,
        edition_id: EditionId,
        query: &str,
        limit: u32,
    ) -> Result<Vec<TextBlock>, AppError> {
        Ok(self
            .db
            .search_text_blocks_in_edition(edition_id, query, limit)
            .await?)
    }

    /// Saves reading progress through `ProgressService`, never overwriting `ListeningProgress`.
    pub async fn save_reading_position(&self, progress: ReadingProgress) -> Result<(), AppError> {
        ProgressService { db: self.db }
            .record_reading(progress)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn add_bookmark(
        &self,
        work_id: WorkId,
        edition_id: EditionId,
        chapter_id: Option<ChapterId>,
        text_block_id: Option<TextBlockId>,
        char_offset: Option<u32>,
        excerpt: Option<String>,
        label: Option<String>,
    ) -> Result<Bookmark, AppError> {
        let bookmark = Bookmark {
            id: BookmarkId::new(),
            work_id,
            edition_id: Some(edition_id),
            chapter_id,
            text_block_id,
            char_offset,
            char_end: None,
            audio_position_ms: None,
            kind: BookmarkKind::Bookmark,
            label,
            excerpt,
            note: None,
            created_at: Utc::now(),
        };
        self.db.upsert_bookmark(&bookmark).await?;
        Ok(bookmark)
    }
}
