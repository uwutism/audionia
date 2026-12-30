use sqlx::Row;

use audionia_domain::{
    Bookmark, BookmarkId, BookmarkKind, ChapterId, EditionId, ImportJob, ImportJobId,
    ImportJobStatus, ImportJobType, TextBlockId, WorkId,
};

use crate::repositories::{parse_dt, parse_opt_id};
use crate::{Database, DbError};

impl Database {
    pub async fn upsert_bookmark(&self, bookmark: &Bookmark) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO bookmarks (
                id, work_id, edition_id, chapter_id, text_block_id,
                char_offset, char_end, audio_position_ms, kind,
                label, excerpt, note, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
                work_id = excluded.work_id,
                edition_id = excluded.edition_id,
                chapter_id = excluded.chapter_id,
                text_block_id = excluded.text_block_id,
                char_offset = excluded.char_offset,
                char_end = excluded.char_end,
                audio_position_ms = excluded.audio_position_ms,
                kind = excluded.kind,
                label = excluded.label,
                excerpt = excluded.excerpt,
                note = excluded.note",
        )
        .bind(bookmark.id.to_string())
        .bind(bookmark.work_id.to_string())
        .bind(bookmark.edition_id.map(|id| id.to_string()))
        .bind(bookmark.chapter_id.map(|id| id.to_string()))
        .bind(bookmark.text_block_id.map(|id| id.to_string()))
        .bind(bookmark.char_offset.map(|v| v as i64))
        .bind(bookmark.char_end.map(|v| v as i64))
        .bind(bookmark.audio_position_ms.map(|v| v as i64))
        .bind(bookmark.kind.as_str())
        .bind(&bookmark.label)
        .bind(&bookmark.excerpt)
        .bind(&bookmark.note)
        .bind(bookmark.created_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn list_bookmarks_for_work(&self, work_id: WorkId) -> Result<Vec<Bookmark>, DbError> {
        let rows = sqlx::query(
            "SELECT id, work_id, edition_id, chapter_id, text_block_id,
                    char_offset, char_end, audio_position_ms, kind,
                    label, excerpt, note, created_at
             FROM bookmarks
             WHERE work_id = ?1
             ORDER BY created_at DESC",
        )
        .bind(work_id.to_string())
        .fetch_all(self.pool())
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(Bookmark {
                id: BookmarkId::parse(&row.try_get::<String, _>("id")?)?,
                work_id: WorkId::parse(&row.try_get::<String, _>("work_id")?)?,
                edition_id: parse_opt_id(row.try_get("edition_id")?, EditionId::parse)?,
                chapter_id: parse_opt_id(row.try_get("chapter_id")?, ChapterId::parse)?,
                text_block_id: parse_opt_id(row.try_get("text_block_id")?, TextBlockId::parse)?,
                char_offset: row
                    .try_get::<Option<i64>, _>("char_offset")?
                    .map(|v| v.max(0) as u32),
                char_end: row
                    .try_get::<Option<i64>, _>("char_end")?
                    .map(|v| v.max(0) as u32),
                audio_position_ms: row
                    .try_get::<Option<i64>, _>("audio_position_ms")?
                    .map(|v| v.max(0) as u64),
                kind: BookmarkKind::from_db(&row.try_get::<String, _>("kind")?),
                label: row.try_get("label")?,
                excerpt: row.try_get("excerpt")?,
                note: row.try_get("note")?,
                created_at: parse_dt(&row.try_get::<String, _>("created_at")?)?,
            });
        }
        Ok(out)
    }

    pub async fn delete_bookmark(&self, id: BookmarkId) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM bookmarks WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn upsert_import_job(&self, job: &ImportJob) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO import_jobs (
                id, job_type, target_id, status, progress_fraction,
                message, error_detail, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                job_type = excluded.job_type,
                target_id = excluded.target_id,
                status = excluded.status,
                progress_fraction = excluded.progress_fraction,
                message = excluded.message,
                error_detail = excluded.error_detail,
                updated_at = excluded.updated_at",
        )
        .bind(job.id.to_string())
        .bind(job.job_type.as_str())
        .bind(&job.target_id)
        .bind(job.status.as_str())
        .bind(job.progress_fraction.clamp(0.0, 1.0) as f64)
        .bind(&job.message)
        .bind(&job.error_detail)
        .bind(job.created_at.to_rfc3339())
        .bind(job.updated_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn list_recent_import_jobs(&self, limit: u32) -> Result<Vec<ImportJob>, DbError> {
        if limit == 0 {
            return Ok(Vec::new());
        }

        let rows = sqlx::query(
            "SELECT id, job_type, target_id, status, progress_fraction,
                    message, error_detail, created_at, updated_at
             FROM import_jobs
             ORDER BY updated_at DESC, created_at DESC
             LIMIT ?1",
        )
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(ImportJob {
                id: ImportJobId::parse(&row.try_get::<String, _>("id")?)?,
                job_type: ImportJobType::from_db(&row.try_get::<String, _>("job_type")?),
                target_id: row.try_get("target_id")?,
                status: ImportJobStatus::from_db(&row.try_get::<String, _>("status")?),
                progress_fraction: row.try_get::<f64, _>("progress_fraction")? as f32,
                message: row.try_get("message")?,
                error_detail: row.try_get("error_detail")?,
                created_at: parse_dt(&row.try_get::<String, _>("created_at")?)?,
                updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
            });
        }
        Ok(out)
    }

    pub async fn verify_integrity(&self) -> Result<bool, DbError> {
        let result: String = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_one(self.pool())
            .await?;
        Ok(result.eq_ignore_ascii_case("ok"))
    }
}
