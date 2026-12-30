use chrono::{DateTime, Utc};
use sqlx::Row;

use audionia_domain::{
    AudioChapter, AudioChapterId, AudioChapterSource, Chapter, ChapterId, EditionId, LibraryRootId,
    MediaAsset, MediaAssetId, MediaFormat, TextBlock, TextBlockId, TextBlockKind, WorkId,
};

use crate::repositories::{escape_like_pattern, parse_dt, parse_opt_id};
use crate::{Database, DbError};

impl Database {
    pub async fn get_media_asset_by_path(
        &self,
        file_path: &str,
    ) -> Result<Option<MediaAsset>, DbError> {
        let row = sqlx::query(
            "SELECT id, edition_id, library_root_id, file_path, file_format,
                    file_size_bytes, modified_ns, sequence_index, duration_ms,
                    bitrate_kbps, sample_rate_hz, channels, content_hash,
                    is_available, created_at, updated_at
             FROM media_assets
             WHERE file_path = ?1",
        )
        .bind(file_path)
        .fetch_optional(self.pool())
        .await?;

        row.map(row_to_media_asset).transpose()
    }

    pub async fn list_media_assets_for_edition(
        &self,
        edition_id: EditionId,
    ) -> Result<Vec<MediaAsset>, DbError> {
        let rows = sqlx::query(
            "SELECT id, edition_id, library_root_id, file_path, file_format,
                    file_size_bytes, modified_ns, sequence_index, duration_ms,
                    bitrate_kbps, sample_rate_hz, channels, content_hash,
                    is_available, created_at, updated_at
             FROM media_assets
             WHERE edition_id = ?1
             ORDER BY sequence_index ASC, file_path ASC",
        )
        .bind(edition_id.to_string())
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_media_asset).collect()
    }

    pub async fn list_media_assets_for_root(
        &self,
        root_id: LibraryRootId,
    ) -> Result<Vec<MediaAsset>, DbError> {
        let rows = sqlx::query(
            "SELECT id, edition_id, library_root_id, file_path, file_format,
                    file_size_bytes, modified_ns, sequence_index, duration_ms,
                    bitrate_kbps, sample_rate_hz, channels, content_hash,
                    is_available, created_at, updated_at
             FROM media_assets
             WHERE library_root_id = ?1
             ORDER BY file_path ASC",
        )
        .bind(root_id.to_string())
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_media_asset).collect()
    }

    pub async fn list_all_media_assets(&self) -> Result<Vec<MediaAsset>, DbError> {
        let rows = sqlx::query(
            "SELECT id, edition_id, library_root_id, file_path, file_format,
                    file_size_bytes, modified_ns, sequence_index, duration_ms,
                    bitrate_kbps, sample_rate_hz, channels, content_hash,
                    is_available, created_at, updated_at
             FROM media_assets
             ORDER BY file_path ASC",
        )
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_media_asset).collect()
    }

    /// Moves any reading progress, listening progress, and bookmarks associated with `edition_id`
    /// onto `target_work_id`, keeping the newer progress row if `target_work_id` already has one.
    pub async fn migrate_edition_progress_and_bookmarks(
        &self,
        edition_id: EditionId,
        target_work_id: WorkId,
    ) -> Result<(), DbError> {
        let eid = edition_id.to_string();
        let twid = target_work_id.to_string();
        let mut tx = self.pool().begin().await?;

        sqlx::query(
            "INSERT INTO listening_progress (
                work_id, edition_id, audio_chapter_id, media_asset_id,
                position_ms, total_duration_ms, playback_speed, fraction, updated_at
             )
             SELECT ?2, edition_id, audio_chapter_id, media_asset_id,
                    position_ms, total_duration_ms, playback_speed, fraction, updated_at
             FROM listening_progress
             WHERE edition_id = ?1 AND work_id != ?2
             ORDER BY updated_at DESC
             LIMIT 1
             ON CONFLICT(work_id) DO UPDATE SET
                edition_id = excluded.edition_id,
                audio_chapter_id = excluded.audio_chapter_id,
                media_asset_id = excluded.media_asset_id,
                position_ms = excluded.position_ms,
                total_duration_ms = excluded.total_duration_ms,
                playback_speed = excluded.playback_speed,
                fraction = excluded.fraction,
                updated_at = excluded.updated_at
             WHERE excluded.updated_at >= listening_progress.updated_at",
        )
        .bind(&eid)
        .bind(&twid)
        .execute(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM listening_progress WHERE edition_id = ?1 AND work_id != ?2")
            .bind(&eid)
            .bind(&twid)
            .execute(&mut *tx)
            .await?;

        sqlx::query(
            "INSERT INTO reading_progress (
                work_id, edition_id, chapter_id, text_block_id, char_offset,
                page_number, fraction, updated_at
             )
             SELECT ?2, edition_id, chapter_id, text_block_id, char_offset,
                    page_number, fraction, updated_at
             FROM reading_progress
             WHERE edition_id = ?1 AND work_id != ?2
             ORDER BY updated_at DESC
             LIMIT 1
             ON CONFLICT(work_id) DO UPDATE SET
                edition_id = excluded.edition_id,
                chapter_id = excluded.chapter_id,
                text_block_id = excluded.text_block_id,
                char_offset = excluded.char_offset,
                page_number = excluded.page_number,
                fraction = excluded.fraction,
                updated_at = excluded.updated_at
             WHERE excluded.updated_at >= reading_progress.updated_at",
        )
        .bind(&eid)
        .bind(&twid)
        .execute(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM reading_progress WHERE edition_id = ?1 AND work_id != ?2")
            .bind(&eid)
            .bind(&twid)
            .execute(&mut *tx)
            .await?;

        sqlx::query("UPDATE bookmarks SET work_id = ?2 WHERE edition_id = ?1 AND work_id != ?2")
            .bind(&eid)
            .bind(&twid)
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;
        Ok(())
    }

    /// Re-attaches stranded progress/bookmarks to their edition's real `work_id`, removes
    /// empty editions with 0 media assets, and removes orphan works with 0 editions.
    /// Returns `(migrated_progress_rows, deleted_empty_editions, deleted_empty_works)`.
    pub async fn cleanup_orphan_editions_and_works(
        &self,
    ) -> Result<(usize, usize, usize), DbError> {
        let mut tx = self.pool().begin().await?;

        let stranded_listen: Vec<(String, String)> = sqlx::query_as(
            "SELECT lp.edition_id, e.work_id
             FROM listening_progress lp
             JOIN editions e ON e.id = lp.edition_id
             WHERE lp.work_id != e.work_id",
        )
        .fetch_all(&mut *tx)
        .await?;

        let stranded_read: Vec<(String, String)> = sqlx::query_as(
            "SELECT rp.edition_id, e.work_id
             FROM reading_progress rp
             JOIN editions e ON e.id = rp.edition_id
             WHERE rp.work_id != e.work_id",
        )
        .fetch_all(&mut *tx)
        .await?;

        let mut migrated = 0usize;

        for (eid, twid) in stranded_listen {
            sqlx::query(
                "INSERT INTO listening_progress (
                    work_id, edition_id, audio_chapter_id, media_asset_id,
                    position_ms, total_duration_ms, playback_speed, fraction, updated_at
                 )
                 SELECT ?2, edition_id, audio_chapter_id, media_asset_id,
                        position_ms, total_duration_ms, playback_speed, fraction, updated_at
                 FROM listening_progress
                 WHERE edition_id = ?1 AND work_id != ?2
                 ORDER BY updated_at DESC
                 LIMIT 1
                 ON CONFLICT(work_id) DO UPDATE SET
                    edition_id = excluded.edition_id,
                    audio_chapter_id = excluded.audio_chapter_id,
                    media_asset_id = excluded.media_asset_id,
                    position_ms = excluded.position_ms,
                    total_duration_ms = excluded.total_duration_ms,
                    playback_speed = excluded.playback_speed,
                    fraction = excluded.fraction,
                    updated_at = excluded.updated_at
                 WHERE excluded.updated_at >= listening_progress.updated_at",
            )
            .bind(&eid)
            .bind(&twid)
            .execute(&mut *tx)
            .await?;
            let del = sqlx::query(
                "DELETE FROM listening_progress WHERE edition_id = ?1 AND work_id != ?2",
            )
            .bind(&eid)
            .bind(&twid)
            .execute(&mut *tx)
            .await?;
            migrated += del.rows_affected() as usize;
        }

        for (eid, twid) in stranded_read {
            sqlx::query(
                "INSERT INTO reading_progress (
                    work_id, edition_id, chapter_id, text_block_id, char_offset,
                    page_number, fraction, updated_at
                 )
                 SELECT ?2, edition_id, chapter_id, text_block_id, char_offset,
                        page_number, fraction, updated_at
                 FROM reading_progress
                 WHERE edition_id = ?1 AND work_id != ?2
                 ORDER BY updated_at DESC
                 LIMIT 1
                 ON CONFLICT(work_id) DO UPDATE SET
                    edition_id = excluded.edition_id,
                    chapter_id = excluded.chapter_id,
                    text_block_id = excluded.text_block_id,
                    char_offset = excluded.char_offset,
                    page_number = excluded.page_number,
                    fraction = excluded.fraction,
                    updated_at = excluded.updated_at
                 WHERE excluded.updated_at >= reading_progress.updated_at",
            )
            .bind(&eid)
            .bind(&twid)
            .execute(&mut *tx)
            .await?;
            let del =
                sqlx::query("DELETE FROM reading_progress WHERE edition_id = ?1 AND work_id != ?2")
                    .bind(&eid)
                    .bind(&twid)
                    .execute(&mut *tx)
                    .await?;
            migrated += del.rows_affected() as usize;
        }

        sqlx::query(
            "UPDATE bookmarks
             SET work_id = (SELECT e.work_id FROM editions e WHERE e.id = bookmarks.edition_id)
             WHERE edition_id IS NOT NULL
               AND EXISTS (SELECT 1 FROM editions e WHERE e.id = bookmarks.edition_id AND e.work_id != bookmarks.work_id)",
        )
        .execute(&mut *tx)
        .await?;

        let del_editions = sqlx::query(
            "DELETE FROM editions
             WHERE NOT EXISTS (SELECT 1 FROM media_assets m WHERE m.edition_id = editions.id)",
        )
        .execute(&mut *tx)
        .await?
        .rows_affected() as usize;

        let del_works = sqlx::query(
            "DELETE FROM works
             WHERE NOT EXISTS (SELECT 1 FROM editions e WHERE e.work_id = works.id)",
        )
        .execute(&mut *tx)
        .await?
        .rows_affected() as usize;

        tx.commit().await?;
        Ok((migrated, del_editions, del_works))
    }

    pub async fn find_media_assets_by_hash(
        &self,
        content_hash: &str,
    ) -> Result<Vec<MediaAsset>, DbError> {
        let rows = sqlx::query(
            "SELECT id, edition_id, library_root_id, file_path, file_format,
                    file_size_bytes, modified_ns, sequence_index, duration_ms,
                    bitrate_kbps, sample_rate_hz, channels, content_hash,
                    is_available, created_at, updated_at
             FROM media_assets
             WHERE content_hash = ?1
             ORDER BY file_path ASC",
        )
        .bind(content_hash)
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_media_asset).collect()
    }

    pub async fn mark_media_asset_availability(
        &self,
        id: MediaAssetId,
        available: bool,
    ) -> Result<(), DbError> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "UPDATE media_assets
             SET is_available = ?1, updated_at = ?2
             WHERE id = ?3",
        )
        .bind(i64::from(available))
        .bind(now)
        .bind(id.to_string())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn update_library_root_scan_time(
        &self,
        id: LibraryRootId,
        scanned_at: DateTime<Utc>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE library_roots
             SET last_scan_at = ?1
             WHERE id = ?2",
        )
        .bind(scanned_at.to_rfc3339())
        .bind(id.to_string())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn replace_chapters_and_blocks(
        &self,
        edition_id: EditionId,
        chapters: &[Chapter],
        blocks: &[TextBlock],
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;

        sqlx::query("DELETE FROM chapters WHERE edition_id = ?1")
            .bind(edition_id.to_string())
            .execute(&mut *tx)
            .await?;

        let edition_id_str = edition_id.to_string();
        for ch in chapters {
            sqlx::query(
                "INSERT INTO chapters (
                    id, edition_id, chapter_index, title, href, start_page, char_length, word_count
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .bind(ch.id.to_string())
            .bind(&edition_id_str)
            .bind(ch.chapter_index)
            .bind(&ch.title)
            .bind(&ch.href)
            .bind(ch.start_page.map(|v| v as i64))
            .bind(ch.char_length as i64)
            .bind(ch.word_count as i64)
            .execute(&mut *tx)
            .await?;
        }

        for blk in blocks {
            sqlx::query(
                "INSERT INTO text_blocks (
                    id, chapter_id, block_index, kind, raw_text, normalized_text,
                    char_start, char_end
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .bind(blk.id.to_string())
            .bind(blk.chapter_id.to_string())
            .bind(blk.block_index)
            .bind(blk.kind.as_str())
            .bind(&blk.raw_text)
            .bind(&blk.normalized_text)
            .bind(blk.char_start as i64)
            .bind(blk.char_end as i64)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    pub async fn list_chapters_for_edition(
        &self,
        edition_id: EditionId,
    ) -> Result<Vec<Chapter>, DbError> {
        let rows = sqlx::query(
            "SELECT id, edition_id, chapter_index, title, href, start_page, char_length, word_count
             FROM chapters
             WHERE edition_id = ?1
             ORDER BY chapter_index ASC",
        )
        .bind(edition_id.to_string())
        .fetch_all(self.pool())
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(Chapter {
                id: ChapterId::parse(&row.try_get::<String, _>("id")?)?,
                edition_id: EditionId::parse(&row.try_get::<String, _>("edition_id")?)?,
                chapter_index: row.try_get("chapter_index")?,
                title: row.try_get("title")?,
                href: row.try_get("href")?,
                start_page: row
                    .try_get::<Option<i64>, _>("start_page")?
                    .map(|v| v.max(0) as u32),
                char_length: row.try_get::<i64, _>("char_length")?.max(0) as u32,
                word_count: row.try_get::<i64, _>("word_count")?.max(0) as u32,
            });
        }
        Ok(out)
    }

    pub async fn list_text_blocks_for_chapter(
        &self,
        chapter_id: ChapterId,
    ) -> Result<Vec<TextBlock>, DbError> {
        let rows = sqlx::query(
            "SELECT id, chapter_id, block_index, kind, raw_text, normalized_text,
                    char_start, char_end
             FROM text_blocks
             WHERE chapter_id = ?1
             ORDER BY block_index ASC",
        )
        .bind(chapter_id.to_string())
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_text_block).collect()
    }

    pub async fn search_text_blocks_in_edition(
        &self,
        edition_id: EditionId,
        query: &str,
        limit: u32,
    ) -> Result<Vec<TextBlock>, DbError> {
        let trimmed = query.trim();
        if trimmed.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }

        let pattern = format!("%{}%", escape_like_pattern(&trimmed.to_lowercase()));
        let rows = sqlx::query(
            "SELECT tb.id, tb.chapter_id, tb.block_index, tb.kind, tb.raw_text,
                    tb.normalized_text, tb.char_start, tb.char_end
             FROM text_blocks tb
             INNER JOIN chapters c ON c.id = tb.chapter_id
             WHERE c.edition_id = ?1
               AND (LOWER(tb.normalized_text) LIKE ?2 ESCAPE '\\'
                    OR LOWER(tb.raw_text) LIKE ?2 ESCAPE '\\')
             ORDER BY c.chapter_index ASC, tb.block_index ASC
             LIMIT ?3",
        )
        .bind(edition_id.to_string())
        .bind(pattern)
        .bind(i64::from(limit))
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_text_block).collect()
    }

    pub async fn replace_audio_chapters(
        &self,
        edition_id: EditionId,
        chapters: &[AudioChapter],
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        let edition_id_str = edition_id.to_string();

        sqlx::query("DELETE FROM audio_chapters WHERE edition_id = ?1")
            .bind(&edition_id_str)
            .execute(&mut *tx)
            .await?;

        for ch in chapters {
            sqlx::query(
                "INSERT INTO audio_chapters (
                    id, edition_id, media_asset_id, chapter_index, title,
                    start_ms, end_ms, source
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .bind(ch.id.to_string())
            .bind(&edition_id_str)
            .bind(ch.media_asset_id.map(|id| id.to_string()))
            .bind(ch.chapter_index)
            .bind(&ch.title)
            .bind(ch.start_ms as i64)
            .bind(ch.end_ms as i64)
            .bind(ch.source.as_str())
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    pub async fn list_audio_chapters_for_edition(
        &self,
        edition_id: EditionId,
    ) -> Result<Vec<AudioChapter>, DbError> {
        let rows = sqlx::query(
            "SELECT id, edition_id, media_asset_id, chapter_index, title,
                    start_ms, end_ms, source
             FROM audio_chapters
             WHERE edition_id = ?1
             ORDER BY chapter_index ASC",
        )
        .bind(edition_id.to_string())
        .fetch_all(self.pool())
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(AudioChapter {
                id: AudioChapterId::parse(&row.try_get::<String, _>("id")?)?,
                edition_id: EditionId::parse(&row.try_get::<String, _>("edition_id")?)?,
                media_asset_id: parse_opt_id(row.try_get("media_asset_id")?, MediaAssetId::parse)?,
                chapter_index: row.try_get("chapter_index")?,
                title: row.try_get("title")?,
                start_ms: row.try_get::<i64, _>("start_ms")?.max(0) as u64,
                end_ms: row.try_get::<i64, _>("end_ms")?.max(0) as u64,
                source: AudioChapterSource::from_db(&row.try_get::<String, _>("source")?),
            });
        }
        Ok(out)
    }
}

pub(crate) fn row_to_media_asset(row: sqlx::sqlite::SqliteRow) -> Result<MediaAsset, DbError> {
    let fmt_raw: String = row.try_get("file_format")?;
    let file_format = MediaFormat::from_db(&fmt_raw).unwrap_or(MediaFormat::Txt);
    Ok(MediaAsset {
        id: MediaAssetId::parse(&row.try_get::<String, _>("id")?)?,
        edition_id: EditionId::parse(&row.try_get::<String, _>("edition_id")?)?,
        library_root_id: parse_opt_id(row.try_get("library_root_id")?, LibraryRootId::parse)?,
        file_path: row.try_get("file_path")?,
        file_format,
        file_size_bytes: row.try_get::<i64, _>("file_size_bytes")?.max(0) as u64,
        modified_ns: row.try_get("modified_ns")?,
        sequence_index: row.try_get("sequence_index")?,
        duration_ms: row
            .try_get::<Option<i64>, _>("duration_ms")?
            .map(|v| v.max(0) as u64),
        bitrate_kbps: row
            .try_get::<Option<i64>, _>("bitrate_kbps")?
            .map(|v| v.max(0) as u32),
        sample_rate_hz: row
            .try_get::<Option<i64>, _>("sample_rate_hz")?
            .map(|v| v.max(0) as u32),
        channels: row
            .try_get::<Option<i64>, _>("channels")?
            .map(|v| v.clamp(0, i64::from(u16::MAX)) as u16),
        content_hash: row.try_get("content_hash")?,
        is_available: row.try_get::<i64, _>("is_available")? != 0,
        created_at: parse_dt(&row.try_get::<String, _>("created_at")?)?,
        updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
    })
}

fn row_to_text_block(row: sqlx::sqlite::SqliteRow) -> Result<TextBlock, DbError> {
    Ok(TextBlock {
        id: TextBlockId::parse(&row.try_get::<String, _>("id")?)?,
        chapter_id: ChapterId::parse(&row.try_get::<String, _>("chapter_id")?)?,
        block_index: row.try_get("block_index")?,
        kind: TextBlockKind::from_db(&row.try_get::<String, _>("kind")?),
        raw_text: row.try_get("raw_text")?,
        normalized_text: row.try_get("normalized_text")?,
        char_start: row.try_get::<i64, _>("char_start")?.max(0) as u32,
        char_end: row.try_get::<i64, _>("char_end")?.max(0) as u32,
    })
}
