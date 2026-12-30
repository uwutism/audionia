use audionia_db::Database;
use audionia_domain::*;
use chrono::Utc;

#[tokio::test]
async fn foreign_keys_are_enforced() {
    let db = Database::open_in_memory().await.expect("open db");
    let now = Utc::now();
    let orphan_edition = Edition {
        id: EditionId::new(),
        work_id: WorkId::new(),
        kind: EditionKind::Ebook,
        format: MediaFormat::Epub,
        title: "Orphan".into(),
        language: Some("en".into()),
        publisher: None,
        isbn: None,
        narrator: None,
        is_abridged: false,
        total_duration_ms: None,
        page_count: Some(100),
        content_fingerprint: None,
        created_at: now,
        updated_at: now,
    };

    let err = db.upsert_edition(&orphan_edition).await;
    assert!(
        err.is_err(),
        "expected foreign key violation for missing work_id"
    );
}

#[tokio::test]
async fn work_editions_sync_and_independent_progress_survive_restart() {
    let temp_dir = std::env::temp_dir().join(format!("audionia_db_test_{}", WorkId::new()));
    let db_path = temp_dir.join("audionia.db");
    let now = Utc::now();

    let series = Series {
        id: SeriesId::new(),
        name: "Northern Archives".into(),
        sort_name: "northern archives".into(),
        description: None,
        created_at: now,
        updated_at: now,
    };
    let author = Author {
        id: AuthorId::new(),
        name: "Elena Sokolova".into(),
        sort_name: "sokolova, elena".into(),
        biography: None,
        created_at: now,
        updated_at: now,
    };
    let work = Work {
        id: WorkId::new(),
        title: "Winter Harbor".into(),
        sort_title: "winter harbor".into(),
        original_title: None,
        language: Some("en".into()),
        description: Some("A literary test record.".into()),
        published_year: Some(2024),
        series_id: Some(series.id),
        series_index: Some("1".into()),
        cover_cache_path: None,
        is_favorite: true,
        created_at: now,
        updated_at: now,
    };
    let ebook = Edition {
        id: EditionId::new(),
        work_id: work.id,
        kind: EditionKind::Ebook,
        format: MediaFormat::Epub,
        title: "Winter Harbor (EPUB)".into(),
        language: Some("en".into()),
        publisher: None,
        isbn: None,
        narrator: None,
        is_abridged: false,
        total_duration_ms: None,
        page_count: Some(320),
        content_fingerprint: Some("fp-epub-1".into()),
        created_at: now,
        updated_at: now,
    };
    let audio = Edition {
        id: EditionId::new(),
        work_id: work.id,
        kind: EditionKind::Audiobook,
        format: MediaFormat::M4b,
        title: "Winter Harbor (M4B)".into(),
        language: Some("en".into()),
        publisher: None,
        isbn: None,
        narrator: Some("Marcus Hale".into()),
        is_abridged: false,
        total_duration_ms: Some(36_000_000),
        page_count: None,
        content_fingerprint: Some("fp-m4b-1".into()),
        created_at: now,
        updated_at: now,
    };
    let chapter = Chapter {
        id: ChapterId::new(),
        edition_id: ebook.id,
        chapter_index: 0,
        title: "Chapter 1".into(),
        href: Some("ch1.xhtml".into()),
        start_page: Some(1),
        char_length: 1200,
        word_count: 210,
    };
    let mapping = SyncMapping {
        id: SyncMappingId::new(),
        work_id: work.id,
        ebook_edition_id: ebook.id,
        audio_edition_id: audio.id,
        provider_id: "asr_align".into(),
        model_version: Some("test-v1".into()),
        granularity: SyncGranularity::Sentence,
        status: SyncStatus::Completed,
        overall_confidence: 0.91,
        ebook_fingerprint: Some("fp-epub-1".into()),
        audio_fingerprint: Some("fp-m4b-1".into()),
        created_at: now,
        updated_at: now,
    };
    let seg = SyncSegment {
        id: SyncSegmentId::new(),
        sync_mapping_id: mapping.id,
        chapter_id: chapter.id,
        text_block_id: None,
        audio_chapter_id: None,
        granularity: SyncGranularity::Sentence,
        char_start: 0,
        char_end: 100,
        audio_start_ms: 0,
        audio_end_ms: 8_500,
        confidence: 0.91,
        source: SyncSource::AsrAlign,
        is_manual_override: false,
        normalized_excerpt: Some("the harbor froze before november".into()),
    };

    {
        let db = Database::open(&db_path).await.expect("open file db");
        db.upsert_series(&series).await.unwrap();
        db.upsert_author(&author).await.unwrap();
        db.upsert_work(&work).await.unwrap();
        db.link_work_author(&WorkAuthor {
            work_id: work.id,
            author_id: author.id,
            role: AuthorRole::Author,
            position: 0,
        })
        .await
        .unwrap();
        db.upsert_edition(&ebook).await.unwrap();
        db.upsert_edition(&audio).await.unwrap();
        db.upsert_chapter(&chapter).await.unwrap();
        db.save_sync_mapping(&mapping).await.unwrap();
        db.replace_sync_segments(mapping.id, &[seg.clone()])
            .await
            .unwrap();

        db.save_reading_progress(&ReadingProgress {
            work_id: work.id,
            edition_id: ebook.id,
            chapter_id: Some(chapter.id),
            text_block_id: None,
            char_offset: 240,
            page_number: Some(9),
            fraction: 0.25,
            updated_at: now,
        })
        .await
        .unwrap();
        db.save_listening_progress(&ListeningProgress {
            work_id: work.id,
            edition_id: audio.id,
            audio_chapter_id: None,
            media_asset_id: None,
            position_ms: 420_000,
            total_duration_ms: 36_000_000,
            playback_speed: 1.5,
            fraction: 0.011,
            updated_at: now,
        })
        .await
        .unwrap();

        let mut settings = ApplicationSettings::default();
        settings.theme_mode = ThemeMode::Dark;
        db.save_settings(&settings).await.unwrap();
        db.close().await;
    }

    {
        let db = Database::open(&db_path).await.expect("reopen file db");
        let works = db.list_works().await.unwrap();
        assert_eq!(works.len(), 1);
        assert_eq!(works[0].title, "Winter Harbor");

        let editions = db.list_editions_for_work(work.id).await.unwrap();
        assert_eq!(editions.len(), 2);

        let reading = db.get_reading_progress(work.id).await.unwrap().unwrap();
        let listening = db.get_listening_progress(work.id).await.unwrap().unwrap();
        assert_eq!(reading.char_offset, 240);
        assert_eq!(listening.position_ms, 420_000);
        assert!((listening.playback_speed - 1.5).abs() < f32::EPSILON);

        let loaded_mapping = db
            .get_latest_sync_mapping(ebook.id, audio.id)
            .await
            .unwrap()
            .expect("latest sync mapping");
        assert_eq!(loaded_mapping.id, mapping.id);
        assert_eq!(
            db.list_sync_mappings_for_work(work.id).await.unwrap().len(),
            1
        );

        let segments = db.list_sync_segments(mapping.id).await.unwrap();
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].audio_end_ms, 8_500);

        let loaded = db.load_settings().await.unwrap();
        assert_eq!(loaded.theme_mode, ThemeMode::Dark);
        db.close().await;
    }

    let _ = std::fs::remove_dir_all(&temp_dir);
}
