use chrono::{DateTime, Utc};
use sqlx::{Row, SqlitePool};

use audionia_domain::*;

use crate::{Database, DbError};

const SETTINGS_KEY: &str = "app_settings";

pub(crate) fn parse_dt(raw: &str) -> Result<DateTime<Utc>, DbError> {
    DateTime::parse_from_rfc3339(raw)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| DbError::InvalidTimestamp(format!("{raw}: {e}")))
}

pub(crate) fn parse_opt_dt(raw: Option<String>) -> Result<Option<DateTime<Utc>>, DbError> {
    raw.map(|s| parse_dt(&s)).transpose()
}

pub(crate) fn parse_opt_id<T>(
    raw: Option<String>,
    parser: fn(&str) -> Result<T, DomainError>,
) -> Result<Option<T>, DbError> {
    raw.map(|s| parser(&s).map_err(DbError::from)).transpose()
}

pub(crate) fn escape_like_pattern(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

impl Database {
    pub async fn upsert_series(&self, series: &Series) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO series (id, name, sort_name, description, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               sort_name = excluded.sort_name,
               description = excluded.description,
               updated_at = excluded.updated_at",
        )
        .bind(series.id.to_string())
        .bind(&series.name)
        .bind(&series.sort_name)
        .bind(&series.description)
        .bind(series.created_at.to_rfc3339())
        .bind(series.updated_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn upsert_author(&self, author: &Author) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO authors (id, name, sort_name, biography, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               sort_name = excluded.sort_name,
               biography = excluded.biography,
               updated_at = excluded.updated_at",
        )
        .bind(author.id.to_string())
        .bind(&author.name)
        .bind(&author.sort_name)
        .bind(&author.biography)
        .bind(author.created_at.to_rfc3339())
        .bind(author.updated_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn upsert_work(&self, work: &Work) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO works (
                id, title, sort_title, original_title, language, description,
                published_year, series_id, series_index, cover_cache_path,
                is_favorite, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                sort_title = excluded.sort_title,
                original_title = excluded.original_title,
                language = excluded.language,
                description = excluded.description,
                published_year = excluded.published_year,
                series_id = excluded.series_id,
                series_index = excluded.series_index,
                cover_cache_path = excluded.cover_cache_path,
                is_favorite = excluded.is_favorite,
                updated_at = excluded.updated_at",
        )
        .bind(work.id.to_string())
        .bind(&work.title)
        .bind(&work.sort_title)
        .bind(&work.original_title)
        .bind(&work.language)
        .bind(&work.description)
        .bind(work.published_year)
        .bind(work.series_id.map(|id| id.to_string()))
        .bind(&work.series_index)
        .bind(&work.cover_cache_path)
        .bind(i64::from(work.is_favorite))
        .bind(work.created_at.to_rfc3339())
        .bind(work.updated_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn link_work_author(&self, link: &WorkAuthor) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO work_authors (work_id, author_id, role, position)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(work_id, author_id, role) DO UPDATE SET
                position = excluded.position",
        )
        .bind(link.work_id.to_string())
        .bind(link.author_id.to_string())
        .bind(link.role.as_str())
        .bind(link.position)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn upsert_edition(&self, edition: &Edition) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO editions (
                id, work_id, kind, format, title, language, publisher, isbn,
                narrator, is_abridged, total_duration_ms, page_count,
                content_fingerprint, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
             ON CONFLICT(id) DO UPDATE SET
                work_id = excluded.work_id,
                kind = excluded.kind,
                format = excluded.format,
                title = excluded.title,
                language = excluded.language,
                publisher = excluded.publisher,
                isbn = excluded.isbn,
                narrator = excluded.narrator,
                is_abridged = excluded.is_abridged,
                total_duration_ms = excluded.total_duration_ms,
                page_count = excluded.page_count,
                content_fingerprint = excluded.content_fingerprint,
                updated_at = excluded.updated_at",
        )
        .bind(edition.id.to_string())
        .bind(edition.work_id.to_string())
        .bind(edition.kind.as_str())
        .bind(edition.format.as_str())
        .bind(&edition.title)
        .bind(&edition.language)
        .bind(&edition.publisher)
        .bind(&edition.isbn)
        .bind(&edition.narrator)
        .bind(i64::from(edition.is_abridged))
        .bind(edition.total_duration_ms.map(|v| v as i64))
        .bind(edition.page_count.map(|v| v as i64))
        .bind(&edition.content_fingerprint)
        .bind(edition.created_at.to_rfc3339())
        .bind(edition.updated_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn upsert_media_asset(&self, asset: &MediaAsset) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO media_assets (
                id, edition_id, library_root_id, file_path, file_format,
                file_size_bytes, modified_ns, sequence_index, duration_ms,
                bitrate_kbps, sample_rate_hz, channels, content_hash,
                is_available, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
             ON CONFLICT(id) DO UPDATE SET
                edition_id = excluded.edition_id,
                library_root_id = excluded.library_root_id,
                file_path = excluded.file_path,
                file_format = excluded.file_format,
                file_size_bytes = excluded.file_size_bytes,
                modified_ns = excluded.modified_ns,
                sequence_index = excluded.sequence_index,
                duration_ms = excluded.duration_ms,
                bitrate_kbps = excluded.bitrate_kbps,
                sample_rate_hz = excluded.sample_rate_hz,
                channels = excluded.channels,
                content_hash = excluded.content_hash,
                is_available = excluded.is_available,
                updated_at = excluded.updated_at",
        )
        .bind(asset.id.to_string())
        .bind(asset.edition_id.to_string())
        .bind(asset.library_root_id.map(|id| id.to_string()))
        .bind(&asset.file_path)
        .bind(asset.file_format.as_str())
        .bind(asset.file_size_bytes as i64)
        .bind(asset.modified_ns)
        .bind(asset.sequence_index)
        .bind(asset.duration_ms.map(|v| v as i64))
        .bind(asset.bitrate_kbps.map(|v| v as i64))
        .bind(asset.sample_rate_hz.map(|v| v as i64))
        .bind(asset.channels.map(i64::from))
        .bind(&asset.content_hash)
        .bind(i64::from(asset.is_available))
        .bind(asset.created_at.to_rfc3339())
        .bind(asset.updated_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn upsert_chapter(&self, chapter: &Chapter) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO chapters (
                id, edition_id, chapter_index, title, href, start_page, char_length, word_count
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                href = excluded.href,
                start_page = excluded.start_page,
                char_length = excluded.char_length,
                word_count = excluded.word_count",
        )
        .bind(chapter.id.to_string())
        .bind(chapter.edition_id.to_string())
        .bind(chapter.chapter_index)
        .bind(&chapter.title)
        .bind(&chapter.href)
        .bind(chapter.start_page.map(|v| v as i64))
        .bind(chapter.char_length as i64)
        .bind(chapter.word_count as i64)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn list_works(&self) -> Result<Vec<Work>, DbError> {
        let rows = sqlx::query(
            "SELECT id, title, sort_title, original_title, language, description,
                    published_year, series_id, series_index, cover_cache_path,
                    is_favorite, created_at, updated_at
             FROM works
             ORDER BY sort_title ASC",
        )
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_work).collect()
    }

    pub async fn get_work_by_id(&self, id: WorkId) -> Result<Option<Work>, DbError> {
        let row = sqlx::query(
            "SELECT id, title, sort_title, original_title, language, description,
                    published_year, series_id, series_index, cover_cache_path,
                    is_favorite, created_at, updated_at
             FROM works
             WHERE id = ?1",
        )
        .bind(id.to_string())
        .fetch_optional(self.pool())
        .await?;

        row.map(row_to_work).transpose()
    }

    pub async fn list_editions_for_work(&self, work_id: WorkId) -> Result<Vec<Edition>, DbError> {
        let rows = sqlx::query(
            "SELECT id, work_id, kind, format, title, language, publisher, isbn,
                    narrator, is_abridged, total_duration_ms, page_count,
                    content_fingerprint, created_at, updated_at
             FROM editions
             WHERE work_id = ?1
             ORDER BY kind ASC, format ASC",
        )
        .bind(work_id.to_string())
        .fetch_all(self.pool())
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let fmt_raw: String = row.try_get("format")?;
            let format = MediaFormat::from_db(&fmt_raw).unwrap_or(MediaFormat::Txt);
            out.push(Edition {
                id: EditionId::parse(&row.try_get::<String, _>("id")?)?,
                work_id: WorkId::parse(&row.try_get::<String, _>("work_id")?)?,
                kind: EditionKind::from_db(&row.try_get::<String, _>("kind")?),
                format,
                title: row.try_get("title")?,
                language: row.try_get("language")?,
                publisher: row.try_get("publisher")?,
                isbn: row.try_get("isbn")?,
                narrator: row.try_get("narrator")?,
                is_abridged: row.try_get::<i64, _>("is_abridged")? != 0,
                total_duration_ms: row
                    .try_get::<Option<i64>, _>("total_duration_ms")?
                    .map(|v| v.max(0) as u64),
                page_count: row
                    .try_get::<Option<i64>, _>("page_count")?
                    .map(|v| v.max(0) as u32),
                content_fingerprint: row.try_get("content_fingerprint")?,
                created_at: parse_dt(&row.try_get::<String, _>("created_at")?)?,
                updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
            });
        }
        Ok(out)
    }

    pub async fn save_reading_progress(&self, p: &ReadingProgress) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO reading_progress (
                work_id, edition_id, chapter_id, text_block_id, char_offset,
                page_number, fraction, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(work_id) DO UPDATE SET
                edition_id = excluded.edition_id,
                chapter_id = excluded.chapter_id,
                text_block_id = excluded.text_block_id,
                char_offset = excluded.char_offset,
                page_number = excluded.page_number,
                fraction = excluded.fraction,
                updated_at = excluded.updated_at",
        )
        .bind(p.work_id.to_string())
        .bind(p.edition_id.to_string())
        .bind(p.chapter_id.map(|id| id.to_string()))
        .bind(p.text_block_id.map(|id| id.to_string()))
        .bind(p.char_offset as i64)
        .bind(p.page_number.map(|v| v as i64))
        .bind(p.fraction.clamp(0.0, 1.0) as f64)
        .bind(p.updated_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn get_reading_progress(
        &self,
        work_id: WorkId,
    ) -> Result<Option<ReadingProgress>, DbError> {
        let row = sqlx::query(
            "SELECT work_id, edition_id, chapter_id, text_block_id, char_offset,
                    page_number, fraction, updated_at
             FROM reading_progress
             WHERE work_id = ?1",
        )
        .bind(work_id.to_string())
        .fetch_optional(self.pool())
        .await?;

        let Some(row) = row else { return Ok(None) };
        Ok(Some(ReadingProgress {
            work_id: WorkId::parse(&row.try_get::<String, _>("work_id")?)?,
            edition_id: EditionId::parse(&row.try_get::<String, _>("edition_id")?)?,
            chapter_id: parse_opt_id(row.try_get("chapter_id")?, ChapterId::parse)?,
            text_block_id: parse_opt_id(row.try_get("text_block_id")?, TextBlockId::parse)?,
            char_offset: row.try_get::<i64, _>("char_offset")?.max(0) as u32,
            page_number: row
                .try_get::<Option<i64>, _>("page_number")?
                .map(|v| v.max(0) as u32),
            fraction: row.try_get::<f64, _>("fraction")? as f32,
            updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
        }))
    }

    pub async fn save_listening_progress(&self, p: &ListeningProgress) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO listening_progress (
                work_id, edition_id, audio_chapter_id, media_asset_id,
                position_ms, total_duration_ms, playback_speed, fraction, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(work_id) DO UPDATE SET
                edition_id = excluded.edition_id,
                audio_chapter_id = excluded.audio_chapter_id,
                media_asset_id = excluded.media_asset_id,
                position_ms = excluded.position_ms,
                total_duration_ms = excluded.total_duration_ms,
                playback_speed = excluded.playback_speed,
                fraction = excluded.fraction,
                updated_at = excluded.updated_at",
        )
        .bind(p.work_id.to_string())
        .bind(p.edition_id.to_string())
        .bind(p.audio_chapter_id.map(|id| id.to_string()))
        .bind(p.media_asset_id.map(|id| id.to_string()))
        .bind(p.position_ms as i64)
        .bind(p.total_duration_ms as i64)
        .bind(p.playback_speed.clamp(0.5, 3.0) as f64)
        .bind(p.fraction.clamp(0.0, 1.0) as f64)
        .bind(p.updated_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn get_listening_progress(
        &self,
        work_id: WorkId,
    ) -> Result<Option<ListeningProgress>, DbError> {
        let row = sqlx::query(
            "SELECT work_id, edition_id, audio_chapter_id, media_asset_id,
                    position_ms, total_duration_ms, playback_speed, fraction, updated_at
             FROM listening_progress
             WHERE work_id = ?1",
        )
        .bind(work_id.to_string())
        .fetch_optional(self.pool())
        .await?;

        let Some(row) = row else { return Ok(None) };
        Ok(Some(ListeningProgress {
            work_id: WorkId::parse(&row.try_get::<String, _>("work_id")?)?,
            edition_id: EditionId::parse(&row.try_get::<String, _>("edition_id")?)?,
            audio_chapter_id: parse_opt_id(
                row.try_get("audio_chapter_id")?,
                AudioChapterId::parse,
            )?,
            media_asset_id: parse_opt_id(row.try_get("media_asset_id")?, MediaAssetId::parse)?,
            position_ms: row.try_get::<i64, _>("position_ms")?.max(0) as u64,
            total_duration_ms: row.try_get::<i64, _>("total_duration_ms")?.max(0) as u64,
            playback_speed: row.try_get::<f64, _>("playback_speed")? as f32,
            fraction: row.try_get::<f64, _>("fraction")? as f32,
            updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
        }))
    }

    pub async fn save_active_narrative_position(
        &self,
        p: &ActiveNarrativePosition,
    ) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO active_narrative_positions (
                work_id, active_mode, last_ebook_edition_id, last_audio_edition_id,
                chapter_id, text_block_id, char_offset, audio_position_ms,
                sync_confidence, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(work_id) DO UPDATE SET
                active_mode = excluded.active_mode,
                last_ebook_edition_id = excluded.last_ebook_edition_id,
                last_audio_edition_id = excluded.last_audio_edition_id,
                chapter_id = excluded.chapter_id,
                text_block_id = excluded.text_block_id,
                char_offset = excluded.char_offset,
                audio_position_ms = excluded.audio_position_ms,
                sync_confidence = excluded.sync_confidence,
                updated_at = excluded.updated_at",
        )
        .bind(p.work_id.to_string())
        .bind(p.active_mode.as_str())
        .bind(p.last_ebook_edition_id.map(|id| id.to_string()))
        .bind(p.last_audio_edition_id.map(|id| id.to_string()))
        .bind(p.chapter_id.map(|id| id.to_string()))
        .bind(p.text_block_id.map(|id| id.to_string()))
        .bind(p.char_offset.map(|v| v as i64))
        .bind(p.audio_position_ms.map(|v| v as i64))
        .bind(p.sync_confidence.map(|v| v.clamp(0.0, 1.0) as f64))
        .bind(p.updated_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn get_active_narrative_position(
        &self,
        work_id: WorkId,
    ) -> Result<Option<ActiveNarrativePosition>, DbError> {
        let row = sqlx::query(
            "SELECT work_id, active_mode, last_ebook_edition_id, last_audio_edition_id,
                    chapter_id, text_block_id, char_offset, audio_position_ms,
                    sync_confidence, updated_at
             FROM active_narrative_positions
             WHERE work_id = ?1",
        )
        .bind(work_id.to_string())
        .fetch_optional(self.pool())
        .await?;

        let Some(row) = row else { return Ok(None) };
        Ok(Some(ActiveNarrativePosition {
            work_id: WorkId::parse(&row.try_get::<String, _>("work_id")?)?,
            active_mode: ExperienceMode::from_db(&row.try_get::<String, _>("active_mode")?),
            last_ebook_edition_id: parse_opt_id(
                row.try_get("last_ebook_edition_id")?,
                EditionId::parse,
            )?,
            last_audio_edition_id: parse_opt_id(
                row.try_get("last_audio_edition_id")?,
                EditionId::parse,
            )?,
            chapter_id: parse_opt_id(row.try_get("chapter_id")?, ChapterId::parse)?,
            text_block_id: parse_opt_id(row.try_get("text_block_id")?, TextBlockId::parse)?,
            char_offset: row
                .try_get::<Option<i64>, _>("char_offset")?
                .map(|v| v.max(0) as u32),
            audio_position_ms: row
                .try_get::<Option<i64>, _>("audio_position_ms")?
                .map(|v| v.max(0) as u64),
            sync_confidence: row
                .try_get::<Option<f64>, _>("sync_confidence")?
                .map(|v| v as f32),
            updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
        }))
    }

    pub async fn save_sync_mapping(&self, mapping: &SyncMapping) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO sync_mappings (
                id, work_id, ebook_edition_id, audio_edition_id, provider_id,
                model_version, granularity, status, overall_confidence,
                ebook_fingerprint, audio_fingerprint, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(id) DO UPDATE SET
                provider_id = excluded.provider_id,
                model_version = excluded.model_version,
                granularity = excluded.granularity,
                status = excluded.status,
                overall_confidence = excluded.overall_confidence,
                ebook_fingerprint = excluded.ebook_fingerprint,
                audio_fingerprint = excluded.audio_fingerprint,
                updated_at = excluded.updated_at",
        )
        .bind(mapping.id.to_string())
        .bind(mapping.work_id.to_string())
        .bind(mapping.ebook_edition_id.to_string())
        .bind(mapping.audio_edition_id.to_string())
        .bind(&mapping.provider_id)
        .bind(&mapping.model_version)
        .bind(mapping.granularity.as_str())
        .bind(mapping.status.as_str())
        .bind(mapping.overall_confidence.clamp(0.0, 1.0) as f64)
        .bind(&mapping.ebook_fingerprint)
        .bind(&mapping.audio_fingerprint)
        .bind(mapping.created_at.to_rfc3339())
        .bind(mapping.updated_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn get_latest_sync_mapping(
        &self,
        ebook_edition_id: EditionId,
        audio_edition_id: EditionId,
    ) -> Result<Option<SyncMapping>, DbError> {
        let row = sqlx::query(
            "SELECT id, work_id, ebook_edition_id, audio_edition_id, provider_id,
                    model_version, granularity, status, overall_confidence,
                    ebook_fingerprint, audio_fingerprint, created_at, updated_at
             FROM sync_mappings
             WHERE ebook_edition_id = ?1 AND audio_edition_id = ?2
             ORDER BY updated_at DESC, created_at DESC
             LIMIT 1",
        )
        .bind(ebook_edition_id.to_string())
        .bind(audio_edition_id.to_string())
        .fetch_optional(self.pool())
        .await?;

        row.map(row_to_sync_mapping).transpose()
    }

    pub async fn list_sync_mappings_for_work(
        &self,
        work_id: WorkId,
    ) -> Result<Vec<SyncMapping>, DbError> {
        let rows = sqlx::query(
            "SELECT id, work_id, ebook_edition_id, audio_edition_id, provider_id,
                    model_version, granularity, status, overall_confidence,
                    ebook_fingerprint, audio_fingerprint, created_at, updated_at
             FROM sync_mappings
             WHERE work_id = ?1
             ORDER BY updated_at DESC, created_at DESC",
        )
        .bind(work_id.to_string())
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_sync_mapping).collect()
    }

    pub async fn replace_sync_segments(
        &self,
        mapping_id: SyncMappingId,
        segments: &[SyncSegment],
    ) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM sync_segments WHERE sync_mapping_id = ?1")
            .bind(mapping_id.to_string())
            .execute(&mut *tx)
            .await?;

        for seg in segments {
            sqlx::query(
                "INSERT INTO sync_segments (
                    id, sync_mapping_id, chapter_id, text_block_id, audio_chapter_id,
                    granularity, char_start, char_end, audio_start_ms, audio_end_ms,
                    confidence, source, is_manual_override, normalized_excerpt
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )
            .bind(seg.id.to_string())
            .bind(mapping_id.to_string())
            .bind(seg.chapter_id.to_string())
            .bind(seg.text_block_id.map(|id| id.to_string()))
            .bind(seg.audio_chapter_id.map(|id| id.to_string()))
            .bind(seg.granularity.as_str())
            .bind(seg.char_start as i64)
            .bind(seg.char_end as i64)
            .bind(seg.audio_start_ms as i64)
            .bind(seg.audio_end_ms as i64)
            .bind(seg.confidence.clamp(0.0, 1.0) as f64)
            .bind(seg.source.as_str())
            .bind(i64::from(seg.is_manual_override))
            .bind(&seg.normalized_excerpt)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn list_sync_segments(
        &self,
        mapping_id: SyncMappingId,
    ) -> Result<Vec<SyncSegment>, DbError> {
        let rows = sqlx::query(
            "SELECT id, sync_mapping_id, chapter_id, text_block_id, audio_chapter_id,
                    granularity, char_start, char_end, audio_start_ms, audio_end_ms,
                    confidence, source, is_manual_override, normalized_excerpt
             FROM sync_segments
             WHERE sync_mapping_id = ?1
             ORDER BY audio_start_ms ASC, char_start ASC",
        )
        .bind(mapping_id.to_string())
        .fetch_all(self.pool())
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(SyncSegment {
                id: SyncSegmentId::parse(&row.try_get::<String, _>("id")?)?,
                sync_mapping_id: SyncMappingId::parse(
                    &row.try_get::<String, _>("sync_mapping_id")?,
                )?,
                chapter_id: ChapterId::parse(&row.try_get::<String, _>("chapter_id")?)?,
                text_block_id: parse_opt_id(row.try_get("text_block_id")?, TextBlockId::parse)?,
                audio_chapter_id: parse_opt_id(
                    row.try_get("audio_chapter_id")?,
                    AudioChapterId::parse,
                )?,
                granularity: SyncGranularity::from_db(&row.try_get::<String, _>("granularity")?),
                char_start: row.try_get::<i64, _>("char_start")?.max(0) as u32,
                char_end: row.try_get::<i64, _>("char_end")?.max(0) as u32,
                audio_start_ms: row.try_get::<i64, _>("audio_start_ms")?.max(0) as u64,
                audio_end_ms: row.try_get::<i64, _>("audio_end_ms")?.max(0) as u64,
                confidence: row.try_get::<f64, _>("confidence")? as f32,
                source: SyncSource::from_db(&row.try_get::<String, _>("source")?),
                is_manual_override: row.try_get::<i64, _>("is_manual_override")? != 0,
                normalized_excerpt: row.try_get("normalized_excerpt")?,
            });
        }
        Ok(out)
    }

    pub async fn upsert_library_root(&self, root: &LibraryRoot) -> Result<(), DbError> {
        sqlx::query(
            "INSERT INTO library_roots (
                id, path, display_name, platform, content_hint, is_enabled, last_scan_at, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(path) DO UPDATE SET
                display_name = excluded.display_name,
                content_hint = excluded.content_hint,
                is_enabled = excluded.is_enabled,
                last_scan_at = excluded.last_scan_at",
        )
        .bind(root.id.to_string())
        .bind(&root.path)
        .bind(&root.display_name)
        .bind(root.platform.as_str())
        .bind(root.content_hint.as_str())
        .bind(i64::from(root.is_enabled))
        .bind(root.last_scan_at.map(|dt| dt.to_rfc3339()))
        .bind(root.created_at.to_rfc3339())
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn list_library_roots(&self) -> Result<Vec<LibraryRoot>, DbError> {
        let rows = sqlx::query(
            "SELECT id, path, display_name, platform, content_hint, is_enabled, last_scan_at, created_at
             FROM library_roots
             ORDER BY display_name ASC",
        )
        .fetch_all(self.pool())
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(LibraryRoot {
                id: LibraryRootId::parse(&row.try_get::<String, _>("id")?)?,
                path: row.try_get("path")?,
                display_name: row.try_get("display_name")?,
                platform: LibraryPlatform::from_db(&row.try_get::<String, _>("platform")?),
                content_hint: ContentHint::from_db(&row.try_get::<String, _>("content_hint")?),
                is_enabled: row.try_get::<i64, _>("is_enabled")? != 0,
                last_scan_at: parse_opt_dt(row.try_get("last_scan_at")?)?,
                created_at: parse_dt(&row.try_get::<String, _>("created_at")?)?,
            });
        }
        Ok(out)
    }

    pub async fn remove_library_root(&self, id: LibraryRootId) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM library_roots WHERE id = ?1")
            .bind(id.to_string())
            .execute(self.pool())
            .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn save_settings(&self, settings: &ApplicationSettings) -> Result<(), DbError> {
        let json = serde_json::to_string(settings)?;
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO application_settings (key, value_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET
                value_json = excluded.value_json,
                updated_at = excluded.updated_at",
        )
        .bind(SETTINGS_KEY)
        .bind(json)
        .bind(now)
        .execute(self.pool())
        .await?;
        Ok(())
    }

    pub async fn load_settings(&self) -> Result<ApplicationSettings, DbError> {
        load_settings_from_pool(self.pool()).await
    }
}

async fn load_settings_from_pool(pool: &SqlitePool) -> Result<ApplicationSettings, DbError> {
    let row = sqlx::query("SELECT value_json FROM application_settings WHERE key = ?1")
        .bind(SETTINGS_KEY)
        .fetch_optional(pool)
        .await?;

    match row {
        Some(r) => {
            let json: String = r.try_get("value_json")?;
            Ok(serde_json::from_str(&json)?)
        }
        None => Ok(ApplicationSettings::default()),
    }
}

pub(crate) fn row_to_sync_mapping(row: sqlx::sqlite::SqliteRow) -> Result<SyncMapping, DbError> {
    Ok(SyncMapping {
        id: SyncMappingId::parse(&row.try_get::<String, _>("id")?)?,
        work_id: WorkId::parse(&row.try_get::<String, _>("work_id")?)?,
        ebook_edition_id: EditionId::parse(&row.try_get::<String, _>("ebook_edition_id")?)?,
        audio_edition_id: EditionId::parse(&row.try_get::<String, _>("audio_edition_id")?)?,
        provider_id: row.try_get("provider_id")?,
        model_version: row.try_get("model_version")?,
        granularity: SyncGranularity::from_db(&row.try_get::<String, _>("granularity")?),
        status: SyncStatus::from_db(&row.try_get::<String, _>("status")?),
        overall_confidence: row.try_get::<f64, _>("overall_confidence")? as f32,
        ebook_fingerprint: row.try_get("ebook_fingerprint")?,
        audio_fingerprint: row.try_get("audio_fingerprint")?,
        created_at: parse_dt(&row.try_get::<String, _>("created_at")?)?,
        updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
    })
}

pub(crate) fn row_to_work(row: sqlx::sqlite::SqliteRow) -> Result<Work, DbError> {
    Ok(Work {
        id: WorkId::parse(&row.try_get::<String, _>("id")?)?,
        title: row.try_get("title")?,
        sort_title: row.try_get("sort_title")?,
        original_title: row.try_get("original_title")?,
        language: row.try_get("language")?,
        description: row.try_get("description")?,
        published_year: row.try_get("published_year")?,
        series_id: parse_opt_id(row.try_get("series_id")?, SeriesId::parse)?,
        series_index: row.try_get("series_index")?,
        cover_cache_path: row.try_get("cover_cache_path")?,
        is_favorite: row.try_get::<i64, _>("is_favorite")? != 0,
        created_at: parse_dt(&row.try_get::<String, _>("created_at")?)?,
        updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
    })
}
