use std::collections::HashMap;

use chrono::Utc;
use sqlx::Row;

use audionia_domain::{
    AudioChapterId, Author, AuthorId, AuthorRole, ChapterId, Edition, EditionId, EditionKind,
    ListeningProgress, MediaAsset, MediaAssetId, MediaFormat, ReadingProgress, Series, SeriesId,
    TextBlockId, Work, WorkId,
};

use crate::content_repo::row_to_media_asset;
use crate::repositories::{escape_like_pattern, parse_dt, parse_opt_id, row_to_work};
use crate::{Database, DbError};

/// Bulk catalog snapshot loaded in 5-6 SQL queries instead of `5 * N` N+1 round-trips.
#[derive(Debug, Clone, Default)]
pub struct CatalogSnapshot {
    pub works: Vec<Work>,
    pub authors_by_work: HashMap<WorkId, Vec<String>>,
    pub author_work_counts: HashMap<AuthorId, usize>,
    pub series_work_counts: HashMap<SeriesId, usize>,
    pub editions_by_work: HashMap<WorkId, Vec<Edition>>,
    pub reading_by_work: HashMap<WorkId, ReadingProgress>,
    pub listening_by_work: HashMap<WorkId, ListeningProgress>,
    pub available_assets_by_edition: HashMap<EditionId, Vec<MediaAsset>>,
}

impl Database {
    pub async fn list_authors(&self) -> Result<Vec<Author>, DbError> {
        let rows = sqlx::query(
            "SELECT id, name, sort_name, biography, created_at, updated_at
             FROM authors
             ORDER BY sort_name ASC",
        )
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_author).collect()
    }

    pub async fn list_authors_for_work(
        &self,
        work_id: WorkId,
    ) -> Result<Vec<(Author, AuthorRole)>, DbError> {
        let rows = sqlx::query(
            "SELECT a.id, a.name, a.sort_name, a.biography, a.created_at, a.updated_at, wa.role
             FROM work_authors wa
             INNER JOIN authors a ON a.id = wa.author_id
             WHERE wa.work_id = ?1
             ORDER BY wa.position ASC, a.sort_name ASC",
        )
        .bind(work_id.to_string())
        .fetch_all(self.pool())
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let role_raw: String = row.try_get("role")?;
            let author = row_to_author(row)?;
            out.push((author, AuthorRole::from_db(&role_raw)));
        }
        Ok(out)
    }

    pub async fn list_works_by_author(&self, author_id: AuthorId) -> Result<Vec<Work>, DbError> {
        let rows = sqlx::query(
            "SELECT DISTINCT w.id, w.title, w.sort_title, w.original_title, w.language,
                    w.description, w.published_year, w.series_id, w.series_index,
                    w.cover_cache_path, w.is_favorite, w.created_at, w.updated_at
             FROM works w
             INNER JOIN work_authors wa ON wa.work_id = w.id
             WHERE wa.author_id = ?1
             ORDER BY w.sort_title ASC",
        )
        .bind(author_id.to_string())
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_work).collect()
    }

    pub async fn list_series(&self) -> Result<Vec<Series>, DbError> {
        let rows = sqlx::query(
            "SELECT id, name, sort_name, description, created_at, updated_at
             FROM series
             ORDER BY sort_name ASC",
        )
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_series).collect()
    }

    pub async fn list_works_in_series(&self, series_id: SeriesId) -> Result<Vec<Work>, DbError> {
        let rows = sqlx::query(
            "SELECT id, title, sort_title, original_title, language, description,
                    published_year, series_id, series_index, cover_cache_path,
                    is_favorite, created_at, updated_at
             FROM works
             WHERE series_id = ?1
             ORDER BY CASE WHEN series_index IS NULL THEN 1 ELSE 0 END ASC,
                      series_index ASC,
                      sort_title ASC",
        )
        .bind(series_id.to_string())
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_work).collect()
    }

    pub async fn list_favorite_works(&self) -> Result<Vec<Work>, DbError> {
        let rows = sqlx::query(
            "SELECT id, title, sort_title, original_title, language, description,
                    published_year, series_id, series_index, cover_cache_path,
                    is_favorite, created_at, updated_at
             FROM works
             WHERE is_favorite = 1
             ORDER BY sort_title ASC",
        )
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_work).collect()
    }

    pub async fn set_work_favorite(
        &self,
        work_id: WorkId,
        is_favorite: bool,
    ) -> Result<bool, DbError> {
        let now = Utc::now().to_rfc3339();
        let res = sqlx::query(
            "UPDATE works
             SET is_favorite = ?1, updated_at = ?2
             WHERE id = ?3",
        )
        .bind(i64::from(is_favorite))
        .bind(now)
        .bind(work_id.to_string())
        .execute(self.pool())
        .await?;

        Ok(res.rows_affected() > 0)
    }

    pub async fn search_works(&self, query: &str) -> Result<Vec<Work>, DbError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return self.list_works().await;
        }

        let pattern = format!("%{}%", escape_like_pattern(&trimmed.to_lowercase()));
        let rows = sqlx::query(
            "SELECT DISTINCT w.id, w.title, w.sort_title, w.original_title, w.language,
                    w.description, w.published_year, w.series_id, w.series_index,
                    w.cover_cache_path, w.is_favorite, w.created_at, w.updated_at
             FROM works w
             LEFT JOIN series s ON s.id = w.series_id
             LEFT JOIN work_authors wa ON wa.work_id = w.id
             LEFT JOIN authors a ON a.id = wa.author_id
             WHERE LOWER(w.title) LIKE ?1 ESCAPE '\\'
                OR LOWER(w.sort_title) LIKE ?1 ESCAPE '\\'
                OR LOWER(COALESCE(w.description, '')) LIKE ?1 ESCAPE '\\'
                OR LOWER(COALESCE(a.name, '')) LIKE ?1 ESCAPE '\\'
                OR LOWER(COALESCE(s.name, '')) LIKE ?1 ESCAPE '\\'
             ORDER BY w.sort_title ASC",
        )
        .bind(pattern)
        .fetch_all(self.pool())
        .await?;

        rows.into_iter().map(row_to_work).collect()
    }

    pub async fn delete_work(&self, work_id: WorkId) -> Result<bool, DbError> {
        let res = sqlx::query("DELETE FROM works WHERE id = ?1")
            .bind(work_id.to_string())
            .execute(self.pool())
            .await?;

        Ok(res.rows_affected() > 0)
    }

    /// Loads the entire library catalog in a fixed number of bulk SQL queries (5 without assets,
    /// 6 with available media assets), avoiding N+1 round-trips on desktop startup and Tailscale sync.
    pub async fn load_catalog_snapshot(
        &self,
        include_assets: bool,
    ) -> Result<CatalogSnapshot, DbError> {
        let works = self.list_works().await?;

        let mut series_work_counts: HashMap<SeriesId, usize> = HashMap::new();
        for w in &works {
            if let Some(sid) = w.series_id {
                *series_work_counts.entry(sid).or_insert(0) += 1;
            }
        }

        let author_rows = sqlx::query(
            "SELECT wa.work_id, wa.author_id, a.name
             FROM work_authors wa
             INNER JOIN authors a ON a.id = wa.author_id
             ORDER BY wa.work_id ASC, wa.position ASC, a.sort_name ASC",
        )
        .fetch_all(self.pool())
        .await?;

        let mut authors_by_work: HashMap<WorkId, Vec<String>> = HashMap::new();
        let mut author_work_counts: HashMap<AuthorId, usize> = HashMap::new();
        let mut seen_author_work = std::collections::HashSet::new();
        for row in author_rows {
            let wid = WorkId::parse(&row.try_get::<String, _>("work_id")?)?;
            let aid = AuthorId::parse(&row.try_get::<String, _>("author_id")?)?;
            let name: String = row.try_get("name")?;
            authors_by_work.entry(wid).or_default().push(name);
            if seen_author_work.insert((aid, wid)) {
                *author_work_counts.entry(aid).or_insert(0) += 1;
            }
        }

        let edition_rows = sqlx::query(
            "SELECT id, work_id, kind, format, title, language, publisher, isbn,
                    narrator, is_abridged, total_duration_ms, page_count,
                    content_fingerprint, created_at, updated_at
             FROM editions
             ORDER BY work_id ASC, kind ASC, format ASC",
        )
        .fetch_all(self.pool())
        .await?;

        let mut editions_by_work: HashMap<WorkId, Vec<Edition>> = HashMap::new();
        for row in edition_rows {
            let fmt_raw: String = row.try_get("format")?;
            let format = MediaFormat::from_db(&fmt_raw).unwrap_or(MediaFormat::Txt);
            let wid = WorkId::parse(&row.try_get::<String, _>("work_id")?)?;
            editions_by_work.entry(wid).or_default().push(Edition {
                id: EditionId::parse(&row.try_get::<String, _>("id")?)?,
                work_id: wid,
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

        let reading_rows = sqlx::query(
            "SELECT work_id, edition_id, chapter_id, text_block_id, char_offset,
                    page_number, fraction, updated_at
             FROM reading_progress",
        )
        .fetch_all(self.pool())
        .await?;

        let mut reading_by_work: HashMap<WorkId, ReadingProgress> =
            HashMap::with_capacity(reading_rows.len());
        for row in reading_rows {
            let wid = WorkId::parse(&row.try_get::<String, _>("work_id")?)?;
            reading_by_work.insert(
                wid,
                ReadingProgress {
                    work_id: wid,
                    edition_id: EditionId::parse(&row.try_get::<String, _>("edition_id")?)?,
                    chapter_id: parse_opt_id(row.try_get("chapter_id")?, ChapterId::parse)?,
                    text_block_id: parse_opt_id(row.try_get("text_block_id")?, TextBlockId::parse)?,
                    char_offset: row.try_get::<i64, _>("char_offset")?.max(0) as u32,
                    page_number: row
                        .try_get::<Option<i64>, _>("page_number")?
                        .map(|v| v.max(0) as u32),
                    fraction: row.try_get::<f64, _>("fraction")? as f32,
                    updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
                },
            );
        }

        let listening_rows = sqlx::query(
            "SELECT work_id, edition_id, audio_chapter_id, media_asset_id,
                    position_ms, total_duration_ms, playback_speed, fraction, updated_at
             FROM listening_progress",
        )
        .fetch_all(self.pool())
        .await?;

        let mut listening_by_work: HashMap<WorkId, ListeningProgress> =
            HashMap::with_capacity(listening_rows.len());
        for row in listening_rows {
            let wid = WorkId::parse(&row.try_get::<String, _>("work_id")?)?;
            listening_by_work.insert(
                wid,
                ListeningProgress {
                    work_id: wid,
                    edition_id: EditionId::parse(&row.try_get::<String, _>("edition_id")?)?,
                    audio_chapter_id: parse_opt_id(
                        row.try_get("audio_chapter_id")?,
                        AudioChapterId::parse,
                    )?,
                    media_asset_id: parse_opt_id(
                        row.try_get("media_asset_id")?,
                        MediaAssetId::parse,
                    )?,
                    position_ms: row.try_get::<i64, _>("position_ms")?.max(0) as u64,
                    total_duration_ms: row.try_get::<i64, _>("total_duration_ms")?.max(0) as u64,
                    playback_speed: row.try_get::<f64, _>("playback_speed")? as f32,
                    fraction: row.try_get::<f64, _>("fraction")? as f32,
                    updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
                },
            );
        }

        let mut available_assets_by_edition: HashMap<EditionId, Vec<MediaAsset>> = HashMap::new();
        if include_assets {
            let asset_rows = sqlx::query(
                "SELECT id, edition_id, library_root_id, file_path, file_format,
                        file_size_bytes, modified_ns, sequence_index, duration_ms,
                        bitrate_kbps, sample_rate_hz, channels, content_hash,
                        is_available, created_at, updated_at
                 FROM media_assets
                 WHERE is_available != 0
                 ORDER BY edition_id ASC, sequence_index ASC, file_path ASC",
            )
            .fetch_all(self.pool())
            .await?;

            for row in asset_rows {
                let asset = row_to_media_asset(row)?;
                available_assets_by_edition
                    .entry(asset.edition_id)
                    .or_default()
                    .push(asset);
            }
        }

        Ok(CatalogSnapshot {
            works,
            authors_by_work,
            author_work_counts,
            series_work_counts,
            editions_by_work,
            reading_by_work,
            listening_by_work,
            available_assets_by_edition,
        })
    }
}

fn row_to_author(row: sqlx::sqlite::SqliteRow) -> Result<Author, DbError> {
    Ok(Author {
        id: AuthorId::parse(&row.try_get::<String, _>("id")?)?,
        name: row.try_get("name")?,
        sort_name: row.try_get("sort_name")?,
        biography: row.try_get("biography")?,
        created_at: parse_dt(&row.try_get::<String, _>("created_at")?)?,
        updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
    })
}

fn row_to_series(row: sqlx::sqlite::SqliteRow) -> Result<Series, DbError> {
    Ok(Series {
        id: SeriesId::parse(&row.try_get::<String, _>("id")?)?,
        name: row.try_get("name")?,
        sort_name: row.try_get("sort_name")?,
        description: row.try_get("description")?,
        created_at: parse_dt(&row.try_get::<String, _>("created_at")?)?,
        updated_at: parse_dt(&row.try_get::<String, _>("updated_at")?)?,
    })
}
