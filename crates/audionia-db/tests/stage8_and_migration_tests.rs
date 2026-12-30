use audionia_db::Database;
use audionia_domain::*;
use chrono::{Duration, Utc};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};

fn make_work(title: &str, now: chrono::DateTime<Utc>) -> Work {
    Work {
        id: WorkId::new(),
        title: title.into(),
        sort_title: title.to_lowercase(),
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
    }
}

fn make_edition(
    work_id: WorkId,
    kind: EditionKind,
    format: MediaFormat,
    now: chrono::DateTime<Utc>,
) -> Edition {
    Edition {
        id: EditionId::new(),
        work_id,
        kind,
        format,
        title: format!("{:?} Edition", kind),
        language: Some("en".into()),
        publisher: None,
        isbn: None,
        narrator: if kind == EditionKind::Audiobook {
            Some("Narrator".into())
        } else {
            None
        },
        is_abridged: false,
        total_duration_ms: if kind == EditionKind::Audiobook {
            Some(3_600_000)
        } else {
            None
        },
        page_count: if kind == EditionKind::Ebook {
            Some(250)
        } else {
            None
        },
        content_fingerprint: None,
        created_at: now,
        updated_at: now,
    }
}

#[tokio::test]
async fn upgrade_from_0001_to_0002_preserves_all_data_and_loads_legacy_settings() {
    let temp_dir = std::env::temp_dir().join(format!("audionia_stage8_upgrade_{}", WorkId::new()));
    std::fs::create_dir_all(&temp_dir).expect("create temp dir");
    let db_path = temp_dir.join("audionia.db");
    let now = Utc::now();
    let now_rfc3339 = now.to_rfc3339();

    let work_id = WorkId::new();
    let ebook_id = EditionId::new();
    let audio_id = EditionId::new();
    let bookmark_id = BookmarkId::new();

    // 1. Create a pure Stage 1 database using ONLY 0001_initial_schema.sql.
    {
        let opts = SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(true)
            .pragma("foreign_keys", "ON");
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .expect("open stage 1 pool");

        let schema_0001 = include_str!("../migrations/0001_initial_schema.sql");
        sqlx::raw_sql(schema_0001)
            .execute(&pool)
            .await
            .expect("apply 0001 schema");

        sqlx::query(
            "INSERT INTO works (id, title, sort_title, is_favorite, created_at, updated_at)
             VALUES (?1, 'Legacy Novel', 'legacy novel', 1, ?2, ?2)",
        )
        .bind(work_id.to_string())
        .bind(&now_rfc3339)
        .execute(&pool)
        .await
        .expect("insert work");

        sqlx::query(
            "INSERT INTO editions (id, work_id, kind, format, title, is_abridged, page_count, created_at, updated_at)
             VALUES (?1, ?2, 'ebook', 'epub', 'Legacy Ebook', 0, 320, ?3, ?3)",
        )
        .bind(ebook_id.to_string())
        .bind(work_id.to_string())
        .bind(&now_rfc3339)
        .execute(&pool)
        .await
        .expect("insert ebook edition");

        sqlx::query(
            "INSERT INTO editions (id, work_id, kind, format, title, is_abridged, total_duration_ms, created_at, updated_at)
             VALUES (?1, ?2, 'audiobook', 'm4b', 'Legacy Audio', 0, 7200000, ?3, ?3)",
        )
        .bind(audio_id.to_string())
        .bind(work_id.to_string())
        .bind(&now_rfc3339)
        .execute(&pool)
        .await
        .expect("insert audio edition");

        sqlx::query(
            "INSERT INTO reading_progress (work_id, edition_id, char_offset, page_number, fraction, updated_at)
             VALUES (?1, ?2, 420, 12, 0.25, ?3)",
        )
        .bind(work_id.to_string())
        .bind(ebook_id.to_string())
        .bind(&now_rfc3339)
        .execute(&pool)
        .await
        .expect("insert reading progress");

        sqlx::query(
            "INSERT INTO listening_progress (work_id, edition_id, position_ms, total_duration_ms, playback_speed, fraction, updated_at)
             VALUES (?1, ?2, 180000, 7200000, 1.25, 0.025, ?3)",
        )
        .bind(work_id.to_string())
        .bind(audio_id.to_string())
        .bind(&now_rfc3339)
        .execute(&pool)
        .await
        .expect("insert listening progress");

        sqlx::query(
            "INSERT INTO bookmarks (id, work_id, edition_id, char_offset, kind, label, excerpt, note, created_at)
             VALUES (?1, ?2, ?3, 128, 'highlight', 'Old Label', 'Some quote', 'Keep me', ?4)",
        )
        .bind(bookmark_id.to_string())
        .bind(work_id.to_string())
        .bind(ebook_id.to_string())
        .bind(&now_rfc3339)
        .execute(&pool)
        .await
        .expect("insert bookmark");

        // Old ApplicationSettings JSON WITHOUT `shortcuts`.
        let legacy_settings_json = r#"{
            "theme_mode": "dark",
            "motion_preference": "reduced",
            "locale": "en",
            "reader": {
                "theme": "sepia",
                "font_family": "Georgia",
                "font_size_px": 20.0,
                "line_height": 1.8,
                "horizontal_margin_px": 40.0,
                "max_text_width_px": 700.0
            },
            "audio": {
                "default_speed": 1.5,
                "seek_back_seconds": 10,
                "seek_forward_seconds": 25,
                "pause_on_disconnect": true,
                "auto_rewind_after_pause_sec": 3
            },
            "sync": {
                "auto_sync_on_import": true,
                "auto_scroll_while_listening": false,
                "minimum_confidence_for_auto_jump": 0.65,
                "preferred_language": "en"
            }
        }"#;
        sqlx::query(
            "INSERT INTO application_settings (key, value_json, updated_at)
             VALUES ('app_settings', ?1, ?2)",
        )
        .bind(legacy_settings_json)
        .bind(&now_rfc3339)
        .execute(&pool)
        .await
        .expect("insert legacy settings");

        pool.close().await;
    }

    // 2. Open via Database::open, which applies migration 0002_stage8_stats_queue.sql.
    let db = Database::open(&db_path).await.expect("open upgraded db");

    assert!(db.verify_integrity().await.expect("integrity check"));

    let work = db
        .get_work_by_id(work_id)
        .await
        .expect("get work")
        .expect("work exists");
    assert_eq!(work.title, "Legacy Novel");
    assert!(work.is_favorite);

    let rp = db
        .get_reading_progress(work_id)
        .await
        .expect("get reading progress")
        .expect("reading progress exists");
    assert_eq!(rp.edition_id, ebook_id);
    assert_eq!(rp.char_offset, 420);
    assert_eq!(rp.page_number, Some(12));

    let lp = db
        .get_listening_progress(work_id)
        .await
        .expect("get listening progress")
        .expect("listening progress exists");
    assert_eq!(lp.edition_id, audio_id);
    assert_eq!(lp.position_ms, 180_000);
    assert!((lp.playback_speed - 1.25).abs() < f32::EPSILON);

    let bookmarks = db
        .list_bookmarks_for_work(work_id)
        .await
        .expect("list bookmarks");
    assert_eq!(bookmarks.len(), 1);
    assert_eq!(bookmarks[0].id, bookmark_id);
    assert_eq!(bookmarks[0].label.as_deref(), Some("Old Label"));
    assert_eq!(bookmarks[0].note.as_deref(), Some("Keep me"));

    let settings = db.load_settings().await.expect("load legacy settings");
    assert_eq!(settings.theme_mode, ThemeMode::Dark);
    assert_eq!(settings.motion_preference, MotionPreference::Reduced);
    assert_eq!(settings.reader.theme, ReaderTheme::Sepia);
    assert!((settings.audio.default_speed - 1.5).abs() < f32::EPSILON);
    assert!(settings.sync.auto_sync_on_import);
    assert_eq!(settings.shortcuts, ShortcutBindings::default());

    db.close().await;
    let _ = std::fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn rename_bookmark_and_activity_sessions_work_and_skip_zero_duration() {
    let db = Database::open_in_memory().await.expect("open db");
    let now = Utc::now();
    let work = make_work("Activity Book", now);
    let ebook = make_edition(work.id, EditionKind::Ebook, MediaFormat::Epub, now);
    let audio = make_edition(work.id, EditionKind::Audiobook, MediaFormat::M4b, now);
    db.upsert_work(&work).await.expect("upsert work");
    db.upsert_edition(&ebook).await.expect("upsert ebook");
    db.upsert_edition(&audio).await.expect("upsert audio");

    let bm = Bookmark {
        id: BookmarkId::new(),
        work_id: work.id,
        edition_id: Some(ebook.id),
        chapter_id: None,
        text_block_id: None,
        char_offset: Some(10),
        char_end: None,
        audio_position_ms: None,
        kind: BookmarkKind::Bookmark,
        label: Some("Initial".into()),
        excerpt: None,
        note: Some("Draft".into()),
        created_at: now,
    };
    db.upsert_bookmark(&bm).await.expect("upsert bookmark");

    assert!(db
        .rename_bookmark(bm.id, Some("Renamed"), Some("Updated note"))
        .await
        .expect("rename existing bookmark"));
    assert!(!db
        .rename_bookmark(BookmarkId::new(), Some("Nope"), None)
        .await
        .expect("rename missing bookmark"));
    let listed = db
        .list_bookmarks_for_work(work.id)
        .await
        .expect("list bookmarks");
    assert_eq!(listed[0].label.as_deref(), Some("Renamed"));
    assert_eq!(listed[0].note.as_deref(), Some("Updated note"));

    // Zero-duration session must be ignored (no-op).
    let empty_session = ActivitySession {
        id: "empty-0".into(),
        work_id: work.id,
        edition_id: Some(ebook.id),
        kind: ActivityKind::Reading,
        duration_seconds: 0,
        started_at: now,
        ended_at: now,
    };
    db.record_activity_session(&empty_session)
        .await
        .expect("ignore zero duration session");

    let read_today = ActivitySession {
        id: "read-1".into(),
        work_id: work.id,
        edition_id: Some(ebook.id),
        kind: ActivityKind::Reading,
        duration_seconds: 600,
        started_at: now,
        ended_at: now + Duration::seconds(600),
    };
    let listen_today = ActivitySession {
        id: "listen-1".into(),
        work_id: work.id,
        edition_id: Some(audio.id),
        kind: ActivityKind::Listening,
        duration_seconds: 1200,
        started_at: now,
        ended_at: now + Duration::seconds(1200),
    };
    let read_yesterday = ActivitySession {
        id: "read-2".into(),
        work_id: work.id,
        edition_id: Some(ebook.id),
        kind: ActivityKind::Reading,
        duration_seconds: 300,
        started_at: now - Duration::days(1),
        ended_at: now - Duration::days(1) + Duration::seconds(300),
    };
    db.record_activity_session(&read_today)
        .await
        .expect("record read today");
    db.record_activity_session(&listen_today)
        .await
        .expect("record listen today");
    db.record_activity_session(&read_yesterday)
        .await
        .expect("record read yesterday");

    let summary = db.get_activity_summary(7).await.expect("summary");
    assert_eq!(summary.total_reading_seconds, 900);
    assert_eq!(summary.total_listening_seconds, 1200);
    assert_eq!(summary.today_reading_seconds, 600);
    assert_eq!(summary.today_listening_seconds, 1200);
    assert_eq!(summary.session_count, 3);
    assert_eq!(summary.daily.len(), 2);
    assert_eq!(summary.daily[0].reading_seconds, 300);
    assert_eq!(summary.daily[0].listening_seconds, 0);
    assert_eq!(summary.daily[1].reading_seconds, 600);
    assert_eq!(summary.daily[1].listening_seconds, 1200);

    assert!(db.verify_integrity().await.expect("integrity check"));
}

#[tokio::test]
async fn playback_queue_enqueue_move_remove_and_persist_across_reopen() {
    let temp_dir = std::env::temp_dir().join(format!("audionia_stage8_queue_{}", WorkId::new()));
    let db_path = temp_dir.join("audionia.db");
    let now = Utc::now();

    let w1 = make_work("Book One", now);
    let e1 = make_edition(w1.id, EditionKind::Audiobook, MediaFormat::Mp3, now);
    let w2 = make_work("Book Two", now);
    let e2 = make_edition(w2.id, EditionKind::Audiobook, MediaFormat::M4b, now);
    let w3 = make_work("Book Three", now);
    let e3 = make_edition(w3.id, EditionKind::Audiobook, MediaFormat::Flac, now);

    {
        let db = Database::open(&db_path).await.expect("open db");
        for (w, e) in [(&w1, &e1), (&w2, &e2), (&w3, &e3)] {
            db.upsert_work(w).await.expect("upsert work");
            db.upsert_edition(e).await.expect("upsert edition");
        }

        let q1 = db
            .enqueue_playback_item(w1.id, e1.id)
            .await
            .expect("enqueue 1");
        let q2 = db
            .enqueue_playback_item(w2.id, e2.id)
            .await
            .expect("enqueue 2");
        let q3 = db
            .enqueue_playback_item(w3.id, e3.id)
            .await
            .expect("enqueue 3");
        assert_eq!((q1.position, q2.position, q3.position), (0, 1, 2));

        // Move item 2 (w3) to front (0): [w3, w1, w2]
        db.move_playback_queue_item(2, 0)
            .await
            .expect("move 2 -> 0");
        let list = db.list_playback_queue().await.expect("list after move");
        assert_eq!(
            list.iter().map(|i| i.position).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(
            list.iter().map(|i| i.work_id).collect::<Vec<_>>(),
            vec![w3.id, w1.id, w2.id]
        );

        // Remove middle item (1 = w1): [w3, w2] with compacted positions [0, 1]
        assert!(db
            .remove_playback_queue_item(1)
            .await
            .expect("remove pos 1"));
        assert!(!db
            .remove_playback_queue_item(99)
            .await
            .expect("remove missing"));
        db.close().await;
    }

    // Reopen and verify persistence & integrity.
    let db = Database::open(&db_path).await.expect("reopen db");
    let persisted = db.list_playback_queue().await.expect("list persisted");
    assert_eq!(
        persisted.iter().map(|i| i.position).collect::<Vec<_>>(),
        vec![0, 1]
    );
    assert_eq!(
        persisted.iter().map(|i| i.work_id).collect::<Vec<_>>(),
        vec![w3.id, w2.id]
    );

    assert!(db.verify_integrity().await.expect("integrity check"));

    db.close().await;
    let _ = std::fs::remove_dir_all(&temp_dir);
}
