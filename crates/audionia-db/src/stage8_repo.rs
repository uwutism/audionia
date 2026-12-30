use chrono::{Duration, Utc};
use sqlx::Row;

use audionia_domain::{
    ActivityKind, ActivitySession, ActivitySummary, BookmarkId, DailyActivityStat, EditionId,
    QueueItem, WorkId,
};

use crate::repositories::parse_dt;
use crate::{Database, DbError};

impl Database {
    pub async fn rename_bookmark(
        &self,
        id: BookmarkId,
        label: Option<&str>,
        note: Option<&str>,
    ) -> Result<bool, DbError> {
        let res = sqlx::query(
            "UPDATE bookmarks
             SET label = ?2, note = ?3
             WHERE id = ?1",
        )
        .bind(id.to_string())
        .bind(label)
        .bind(note)
        .execute(self.pool())
        .await?;
        Ok(res.rows_affected() > 0)
    }

    pub async fn record_activity_session(&self, session: &ActivitySession) -> Result<(), DbError> {
        if session.duration_seconds == 0 {
            return Ok(());
        }

        sqlx::query(
            "INSERT INTO activity_sessions (
                id, work_id, edition_id, kind, duration_seconds, started_at, ended_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                work_id = excluded.work_id,
                edition_id = excluded.edition_id,
                kind = excluded.kind,
                duration_seconds = excluded.duration_seconds,
                started_at = excluded.started_at,
                ended_at = excluded.ended_at",
        )
        .bind(&session.id)
        .bind(session.work_id.to_string())
        .bind(session.edition_id.map(|id| id.to_string()))
        .bind(session.kind.as_str())
        .bind(session.duration_seconds as i64)
        .bind(session.started_at.to_rfc3339())
        .bind(session.ended_at.to_rfc3339())
        .execute(self.pool())
        .await?;

        Ok(())
    }

    pub async fn get_activity_summary(&self, days: u32) -> Result<ActivitySummary, DbError> {
        let today = Utc::now().date_naive();
        let today_str = today.format("%Y-%m-%d").to_string();

        let totals = sqlx::query(
            "SELECT
                COALESCE(SUM(CASE WHEN kind = 'reading' THEN duration_seconds ELSE 0 END), 0) AS total_reading,
                COALESCE(SUM(CASE WHEN kind = 'listening' THEN duration_seconds ELSE 0 END), 0) AS total_listening,
                COALESCE(SUM(CASE WHEN kind = 'reading' AND substr(started_at, 1, 10) = ?1 THEN duration_seconds ELSE 0 END), 0) AS today_reading,
                COALESCE(SUM(CASE WHEN kind = 'listening' AND substr(started_at, 1, 10) = ?1 THEN duration_seconds ELSE 0 END), 0) AS today_listening,
                COUNT(*) AS session_count
             FROM activity_sessions",
        )
        .bind(&today_str)
        .fetch_one(self.pool())
        .await?;

        let total_reading_seconds = totals.try_get::<i64, _>("total_reading")?.max(0) as u64;
        let total_listening_seconds = totals.try_get::<i64, _>("total_listening")?.max(0) as u64;
        let today_reading_seconds = totals.try_get::<i64, _>("today_reading")?.max(0) as u64;
        let today_listening_seconds = totals.try_get::<i64, _>("today_listening")?.max(0) as u64;
        let session_count = totals.try_get::<i64, _>("session_count")?.max(0) as u64;

        let daily = if days == 0 {
            Vec::new()
        } else {
            let cutoff_date = today - Duration::days(i64::from(days.saturating_sub(1)));
            let cutoff_str = cutoff_date.format("%Y-%m-%d").to_string();
            let rows = sqlx::query(
                "SELECT
                    substr(started_at, 1, 10) AS day,
                    kind,
                    COALESCE(SUM(duration_seconds), 0) AS total_secs
                 FROM activity_sessions
                 WHERE substr(started_at, 1, 10) >= ?1
                 GROUP BY day, kind
                 ORDER BY day ASC",
            )
            .bind(&cutoff_str)
            .fetch_all(self.pool())
            .await?;

            let mut stats: Vec<DailyActivityStat> = Vec::new();
            for row in rows {
                let date: String = row.try_get("day")?;
                let kind = ActivityKind::from_db(&row.try_get::<String, _>("kind")?);
                let secs = row.try_get::<i64, _>("total_secs")?.max(0) as u64;

                if let Some(entry) = stats.last_mut().filter(|s| s.date == date) {
                    match kind {
                        ActivityKind::Reading => entry.reading_seconds += secs,
                        ActivityKind::Listening => entry.listening_seconds += secs,
                    }
                } else {
                    let mut entry = DailyActivityStat {
                        date,
                        reading_seconds: 0,
                        listening_seconds: 0,
                    };
                    match kind {
                        ActivityKind::Reading => entry.reading_seconds = secs,
                        ActivityKind::Listening => entry.listening_seconds = secs,
                    }
                    stats.push(entry);
                }
            }
            stats
        };

        Ok(ActivitySummary {
            total_reading_seconds,
            total_listening_seconds,
            today_reading_seconds,
            today_listening_seconds,
            session_count,
            daily,
        })
    }

    pub async fn list_playback_queue(&self) -> Result<Vec<QueueItem>, DbError> {
        let rows = sqlx::query(
            "SELECT position, work_id, edition_id, added_at
             FROM playback_queue
             ORDER BY position ASC",
        )
        .fetch_all(self.pool())
        .await?;

        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(QueueItem {
                position: row.try_get::<i64, _>("position")?.max(0) as usize,
                work_id: WorkId::parse(&row.try_get::<String, _>("work_id")?)?,
                edition_id: EditionId::parse(&row.try_get::<String, _>("edition_id")?)?,
                added_at: parse_dt(&row.try_get::<String, _>("added_at")?)?,
            });
        }
        Ok(out)
    }

    pub async fn replace_playback_queue(&self, items: &[QueueItem]) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        sqlx::query("DELETE FROM playback_queue")
            .execute(&mut *tx)
            .await?;

        for (idx, item) in items.iter().enumerate() {
            sqlx::query(
                "INSERT INTO playback_queue (position, work_id, edition_id, added_at)
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(idx as i64)
            .bind(item.work_id.to_string())
            .bind(item.edition_id.to_string())
            .bind(item.added_at.to_rfc3339())
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }

    pub async fn enqueue_playback_item(
        &self,
        work_id: WorkId,
        edition_id: EditionId,
    ) -> Result<QueueItem, DbError> {
        let mut tx = self.pool().begin().await?;
        let next_pos: i64 =
            sqlx::query_scalar("SELECT COALESCE(MAX(position) + 1, 0) FROM playback_queue")
                .fetch_one(&mut *tx)
                .await?;
        let added_at = Utc::now();

        sqlx::query(
            "INSERT INTO playback_queue (position, work_id, edition_id, added_at)
             VALUES (?1, ?2, ?3, ?4)",
        )
        .bind(next_pos)
        .bind(work_id.to_string())
        .bind(edition_id.to_string())
        .bind(added_at.to_rfc3339())
        .execute(&mut *tx)
        .await?;

        tx.commit().await?;

        Ok(QueueItem {
            position: next_pos.max(0) as usize,
            work_id,
            edition_id,
            added_at,
        })
    }

    pub async fn remove_playback_queue_item(&self, position: usize) -> Result<bool, DbError> {
        let mut tx = self.pool().begin().await?;
        let res = sqlx::query("DELETE FROM playback_queue WHERE position = ?1")
            .bind(position as i64)
            .execute(&mut *tx)
            .await?;

        if res.rows_affected() == 0 {
            tx.rollback().await?;
            return Ok(false);
        }

        let rows = sqlx::query(
            "SELECT work_id, edition_id, added_at
             FROM playback_queue
             ORDER BY position ASC",
        )
        .fetch_all(&mut *tx)
        .await?;

        sqlx::query("DELETE FROM playback_queue")
            .execute(&mut *tx)
            .await?;

        for (idx, row) in rows.into_iter().enumerate() {
            sqlx::query(
                "INSERT INTO playback_queue (position, work_id, edition_id, added_at)
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(idx as i64)
            .bind(row.try_get::<String, _>("work_id")?)
            .bind(row.try_get::<String, _>("edition_id")?)
            .bind(row.try_get::<String, _>("added_at")?)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(true)
    }

    pub async fn move_playback_queue_item(&self, from: usize, to: usize) -> Result<(), DbError> {
        let mut tx = self.pool().begin().await?;
        let mut rows = sqlx::query(
            "SELECT work_id, edition_id, added_at
             FROM playback_queue
             ORDER BY position ASC",
        )
        .fetch_all(&mut *tx)
        .await?;

        if rows.is_empty() || from >= rows.len() {
            tx.rollback().await?;
            return Ok(());
        }

        let target = to.min(rows.len() - 1);
        if from == target {
            tx.rollback().await?;
            return Ok(());
        }

        let item = rows.remove(from);
        rows.insert(target, item);

        sqlx::query("DELETE FROM playback_queue")
            .execute(&mut *tx)
            .await?;

        for (idx, row) in rows.into_iter().enumerate() {
            sqlx::query(
                "INSERT INTO playback_queue (position, work_id, edition_id, added_at)
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .bind(idx as i64)
            .bind(row.try_get::<String, _>("work_id")?)
            .bind(row.try_get::<String, _>("edition_id")?)
            .bind(row.try_get::<String, _>("added_at")?)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }
}
