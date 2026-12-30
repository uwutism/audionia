use audionia_db::Database;
use audionia_domain::{
    ActivityKind, ActivitySession, ActivitySummary, Bookmark, BookmarkExportBundle, BookmarkId,
    EditionId, ExportedBookmark, QueueItem, WorkId,
};
use chrono::Utc;
use uuid::Uuid;

use crate::{AppError, APP_NAME};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BookmarkImportReport {
    pub imported: usize,
    pub skipped_missing_work: usize,
    pub cleared_missing_edition: usize,
}

pub struct BookmarkService<'a> {
    db: &'a Database,
}

impl<'a> BookmarkService<'a> {
    pub(crate) fn new(db: &'a Database) -> Self {
        Self { db }
    }

    pub async fn rename(
        &self,
        id: BookmarkId,
        label: Option<&str>,
        note: Option<&str>,
    ) -> Result<bool, AppError> {
        Ok(self.db.rename_bookmark(id, label, note).await?)
    }

    pub async fn export_json(&self) -> Result<String, AppError> {
        let works = self.db.list_works().await?;
        let mut exported = Vec::new();

        for work in works {
            let editions = self.db.list_editions_for_work(work.id).await?;
            let bookmarks = self.db.list_bookmarks_for_work(work.id).await?;
            for bm in bookmarks {
                let edition_format = bm.edition_id.and_then(|eid| {
                    editions
                        .iter()
                        .find(|e| e.id == eid)
                        .map(|e| e.format.as_str().to_string())
                });
                let chapter_title = if let (Some(eid), Some(cid)) = (bm.edition_id, bm.chapter_id) {
                    self.db
                        .list_chapters_for_edition(eid)
                        .await
                        .ok()
                        .and_then(|chs| chs.into_iter().find(|c| c.id == cid).map(|c| c.title))
                } else {
                    None
                };
                exported.push(ExportedBookmark {
                    work_title: work.title.clone(),
                    work_id: work.id.to_string(),
                    edition_id: bm.edition_id.map(|id| id.to_string()),
                    edition_format,
                    chapter_title,
                    char_offset: bm.char_offset,
                    audio_position_ms: bm.audio_position_ms,
                    kind: bm.kind,
                    label: bm.label,
                    excerpt: bm.excerpt,
                    note: bm.note,
                    created_at: bm.created_at,
                });
            }
        }

        let bundle = BookmarkExportBundle {
            schema_version: 1,
            exported_at: Utc::now(),
            app: APP_NAME.to_string(),
            bookmarks: exported,
        };
        serde_json::to_string_pretty(&bundle)
            .map_err(|e| AppError::Format(format!("bookmark export serialization error: {e}")))
    }

    pub async fn import_json(&self, raw_json: &str) -> Result<BookmarkImportReport, AppError> {
        let bundle: BookmarkExportBundle = serde_json::from_str(raw_json)
            .map_err(|e| AppError::Format(format!("invalid bookmark export JSON: {e}")))?;

        let works = self.db.list_works().await?;
        let mut report = BookmarkImportReport::default();

        for item in bundle.bookmarks {
            let parsed_work = WorkId::parse(&item.work_id)
                .ok()
                .filter(|wid| works.iter().any(|w| w.id == *wid));
            let resolved_work = parsed_work.or_else(|| {
                let target = item.work_title.trim().to_ascii_lowercase();
                works
                    .iter()
                    .find(|w| w.title.trim().to_ascii_lowercase() == target)
                    .map(|w| w.id)
            });

            let Some(work_id) = resolved_work else {
                report.skipped_missing_work += 1;
                continue;
            };

            let editions = self.db.list_editions_for_work(work_id).await?;
            let resolved_edition = item.edition_id.as_deref().and_then(|raw| {
                let eid = EditionId::parse(raw).ok()?;
                editions.iter().any(|e| e.id == eid).then_some(eid)
            });
            if item.edition_id.is_some() && resolved_edition.is_none() {
                report.cleared_missing_edition += 1;
            }

            let bm = Bookmark {
                id: BookmarkId::new(),
                work_id,
                edition_id: resolved_edition,
                chapter_id: None,
                text_block_id: None,
                char_offset: item.char_offset,
                char_end: None,
                audio_position_ms: item.audio_position_ms,
                kind: item.kind,
                label: item.label,
                excerpt: item.excerpt,
                note: item.note,
                created_at: item.created_at,
            };
            self.db.upsert_bookmark(&bm).await?;
            report.imported += 1;
        }

        Ok(report)
    }
}

pub struct StatsService<'a> {
    db: &'a Database,
}

impl<'a> StatsService<'a> {
    pub(crate) fn new(db: &'a Database) -> Self {
        Self { db }
    }

    pub async fn record_session(
        &self,
        work_id: WorkId,
        edition_id: Option<EditionId>,
        kind: ActivityKind,
        duration_seconds: u64,
    ) -> Result<(), AppError> {
        if duration_seconds == 0 {
            return Ok(());
        }
        let now = Utc::now();
        let started_at = now - chrono::Duration::seconds(duration_seconds as i64);
        let session = ActivitySession {
            id: Uuid::new_v4().to_string(),
            work_id,
            edition_id,
            kind,
            duration_seconds,
            started_at,
            ended_at: now,
        };
        Ok(self.db.record_activity_session(&session).await?)
    }

    pub async fn summary(&self, days: u32) -> Result<ActivitySummary, AppError> {
        Ok(self.db.get_activity_summary(days).await?)
    }
}

pub struct QueueService<'a> {
    db: &'a Database,
}

impl<'a> QueueService<'a> {
    pub(crate) fn new(db: &'a Database) -> Self {
        Self { db }
    }

    pub async fn list(&self) -> Result<Vec<QueueItem>, AppError> {
        Ok(self.db.list_playback_queue().await?)
    }

    pub async fn enqueue(
        &self,
        work_id: WorkId,
        edition_id: EditionId,
    ) -> Result<QueueItem, AppError> {
        Ok(self.db.enqueue_playback_item(work_id, edition_id).await?)
    }

    pub async fn remove(&self, position: usize) -> Result<bool, AppError> {
        Ok(self.db.remove_playback_queue_item(position).await?)
    }

    pub async fn move_item(&self, from: usize, to: usize) -> Result<(), AppError> {
        Ok(self.db.move_playback_queue_item(from, to).await?)
    }

    /// Finds the next queued item whose edition has at least one available media asset.
    pub async fn next_available_after(
        &self,
        current_pos: usize,
    ) -> Result<Option<QueueItem>, AppError> {
        let items = self.db.list_playback_queue().await?;
        for item in items.into_iter().filter(|i| i.position > current_pos) {
            let assets = self
                .db
                .list_media_assets_for_edition(item.edition_id)
                .await?;
            if assets.iter().any(|a| a.is_available) {
                return Ok(Some(item));
            }
        }
        Ok(None)
    }
}
