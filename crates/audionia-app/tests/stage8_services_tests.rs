use audionia_app::AudioniaApp;
use audionia_domain::*;
use chrono::Utc;

#[tokio::test]
async fn stage8_bookmarks_stats_and_queue_with_unavailable_skip() {
    let app = AudioniaApp::open_in_memory().await.expect("open app");
    let now = Utc::now();

    let work1 = Work {
        id: WorkId::new(),
        title: "First Book".into(),
        sort_title: "first book".into(),
        original_title: None,
        language: Some("en".into()),
        description: None,
        published_year: Some(2024),
        series_id: None,
        series_index: None,
        cover_cache_path: None,
        is_favorite: false,
        created_at: now,
        updated_at: now,
    };
    let ed1 = Edition {
        id: EditionId::new(),
        work_id: work1.id,
        kind: EditionKind::Audiobook,
        format: MediaFormat::Opus,
        title: "First Book Opus".into(),
        language: Some("en".into()),
        publisher: None,
        isbn: None,
        narrator: None,
        is_abridged: false,
        total_duration_ms: Some(60_000),
        page_count: None,
        content_fingerprint: None,
        created_at: now,
        updated_at: now,
    };
    let work2 = Work {
        id: WorkId::new(),
        title: "Missing Audio Book".into(),
        sort_title: "missing audio book".into(),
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
    let ed2 = Edition {
        id: EditionId::new(),
        work_id: work2.id,
        kind: EditionKind::Audiobook,
        format: MediaFormat::Mp3,
        title: "Missing Audio MP3".into(),
        language: Some("en".into()),
        publisher: None,
        isbn: None,
        narrator: None,
        is_abridged: false,
        total_duration_ms: Some(30_000),
        page_count: None,
        content_fingerprint: None,
        created_at: now,
        updated_at: now,
    };
    let work3 = Work {
        id: WorkId::new(),
        title: "Third Book".into(),
        sort_title: "third book".into(),
        original_title: None,
        language: Some("en".into()),
        description: None,
        published_year: Some(2026),
        series_id: None,
        series_index: None,
        cover_cache_path: None,
        is_favorite: false,
        created_at: now,
        updated_at: now,
    };
    let ed3 = Edition {
        id: EditionId::new(),
        work_id: work3.id,
        kind: EditionKind::Audiobook,
        format: MediaFormat::M4b,
        title: "Third Book M4B".into(),
        language: Some("en".into()),
        publisher: None,
        isbn: None,
        narrator: None,
        is_abridged: false,
        total_duration_ms: Some(90_000),
        page_count: None,
        content_fingerprint: None,
        created_at: now,
        updated_at: now,
    };

    app.library()
        .register_work_with_editions(&work1, &[ed1.clone()])
        .await
        .unwrap();
    app.library()
        .register_work_with_editions(&work2, &[ed2.clone()])
        .await
        .unwrap();
    app.library()
        .register_work_with_editions(&work3, &[ed3.clone()])
        .await
        .unwrap();

    // Mark ed3 asset available, ed2 asset unavailable
    app.library()
        .register_media_asset(&MediaAsset {
            id: MediaAssetId::new(),
            edition_id: ed2.id,
            library_root_id: None,
            file_path: "Z:/missing.mp3".into(),
            file_format: MediaFormat::Mp3,
            file_size_bytes: 100,
            modified_ns: 0,
            sequence_index: 0,
            duration_ms: Some(30_000),
            bitrate_kbps: None,
            sample_rate_hz: None,
            channels: None,
            content_hash: None,
            is_available: false,
            created_at: now,
            updated_at: now,
        })
        .await
        .unwrap();
    app.library()
        .register_media_asset(&MediaAsset {
            id: MediaAssetId::new(),
            edition_id: ed3.id,
            library_root_id: None,
            file_path: "Z:/present.m4b".into(),
            file_format: MediaFormat::M4b,
            file_size_bytes: 200,
            modified_ns: 0,
            sequence_index: 0,
            duration_ms: Some(90_000),
            bitrate_kbps: None,
            sample_rate_hz: None,
            channels: None,
            content_hash: None,
            is_available: true,
            created_at: now,
            updated_at: now,
        })
        .await
        .unwrap();

    // 1. Bookmarks rename + JSON export/import round-trip (plus missing work/edition handling)
    let bm = app
        .reader()
        .add_bookmark(
            work1.id,
            ed1.id,
            None,
            None,
            Some(42),
            Some("Test excerpt".into()),
            Some("Initial".into()),
        )
        .await
        .unwrap();
    assert!(app
        .bookmarks()
        .rename(bm.id, Some("Renamed"), Some("Updated note"))
        .await
        .unwrap());
    let exported = app.bookmarks().export_json().await.unwrap();
    assert!(exported.contains("Renamed"));
    let report = app.bookmarks().import_json(&exported).await.unwrap();
    assert_eq!(report.imported, 1);
    assert_eq!(report.skipped_missing_work, 0);

    // Import bundle with missing edition & missing work
    let bad_bundle = BookmarkExportBundle {
        schema_version: 1,
        exported_at: now,
        app: "Audionia".into(),
        bookmarks: vec![
            ExportedBookmark {
                work_title: "First Book".into(),
                work_id: work1.id.to_string(),
                edition_id: Some(EditionId::new().to_string()),
                edition_format: Some("epub".into()),
                chapter_title: None,
                char_offset: Some(10),
                audio_position_ms: None,
                kind: BookmarkKind::Bookmark,
                label: Some("Stale edition".into()),
                excerpt: None,
                note: None,
                created_at: now,
            },
            ExportedBookmark {
                work_title: "Ghost Book".into(),
                work_id: WorkId::new().to_string(),
                edition_id: None,
                edition_format: None,
                chapter_title: None,
                char_offset: None,
                audio_position_ms: None,
                kind: BookmarkKind::Bookmark,
                label: None,
                excerpt: None,
                note: None,
                created_at: now,
            },
        ],
    };
    let rep2 = app
        .bookmarks()
        .import_json(&serde_json::to_string(&bad_bundle).unwrap())
        .await
        .unwrap();
    assert_eq!(rep2.imported, 1);
    assert_eq!(rep2.cleared_missing_edition, 1);
    assert_eq!(rep2.skipped_missing_work, 1);

    // 2. Activity stats (zero-duration ignored)
    app.stats()
        .record_session(work1.id, Some(ed1.id), ActivityKind::Reading, 0)
        .await
        .unwrap();
    app.stats()
        .record_session(work1.id, Some(ed1.id), ActivityKind::Reading, 180)
        .await
        .unwrap();
    app.stats()
        .record_session(work1.id, Some(ed1.id), ActivityKind::Listening, 300)
        .await
        .unwrap();
    let summary = app.stats().summary(7).await.unwrap();
    assert_eq!(summary.total_reading_seconds, 180);
    assert_eq!(summary.total_listening_seconds, 300);
    assert_eq!(summary.session_count, 2);

    // 3. Playback queue reorder + unavailable asset skip
    app.queue().enqueue(work1.id, ed1.id).await.unwrap();
    app.queue().enqueue(work2.id, ed2.id).await.unwrap();
    app.queue().enqueue(work3.id, ed3.id).await.unwrap();
    let next = app
        .queue()
        .next_available_after(0)
        .await
        .unwrap()
        .expect("skip unavailable ed2");
    assert_eq!(next.edition_id, ed3.id);

    app.queue().move_item(2, 0).await.unwrap();
    let listed = app.queue().list().await.unwrap();
    assert_eq!(listed[0].edition_id, ed3.id);

    assert!(app.verify_database_integrity().await.unwrap());
    app.shutdown().await;
}
