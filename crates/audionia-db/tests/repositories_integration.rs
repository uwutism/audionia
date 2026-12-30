use audionia_db::Database;
use audionia_domain::*;
use chrono::{Duration, Utc};

fn make_work(
    title: &str,
    sort_title: &str,
    series_id: Option<SeriesId>,
    series_index: Option<&str>,
    description: Option<&str>,
    is_favorite: bool,
) -> Work {
    let now = Utc::now();
    Work {
        id: WorkId::new(),
        title: title.into(),
        sort_title: sort_title.into(),
        original_title: None,
        language: Some("en".into()),
        description: description.map(Into::into),
        published_year: Some(2024),
        series_id,
        series_index: series_index.map(Into::into),
        cover_cache_path: None,
        is_favorite,
        created_at: now,
        updated_at: now,
    }
}

fn make_author(name: &str, sort_name: &str) -> Author {
    let now = Utc::now();
    Author {
        id: AuthorId::new(),
        name: name.into(),
        sort_name: sort_name.into(),
        biography: None,
        created_at: now,
        updated_at: now,
    }
}

fn make_series(name: &str, sort_name: &str) -> Series {
    let now = Utc::now();
    Series {
        id: SeriesId::new(),
        name: name.into(),
        sort_name: sort_name.into(),
        description: Some(format!("{name} description")),
        created_at: now,
        updated_at: now,
    }
}

fn make_edition(work_id: WorkId, kind: EditionKind, format: MediaFormat, title: &str) -> Edition {
    let now = Utc::now();
    Edition {
        id: EditionId::new(),
        work_id,
        kind,
        format,
        title: title.into(),
        language: Some("en".into()),
        publisher: None,
        isbn: None,
        narrator: None,
        is_abridged: false,
        total_duration_ms: if kind == EditionKind::Audiobook {
            Some(120_000)
        } else {
            None
        },
        page_count: if kind == EditionKind::Ebook {
            Some(200)
        } else {
            None
        },
        content_fingerprint: None,
        created_at: now,
        updated_at: now,
    }
}

#[tokio::test]
async fn catalog_queries_favorites_search_and_cascade_delete() {
    let db = Database::open_in_memory().await.unwrap();

    let s1 = make_series("Northern Lights", "northern lights");
    let s2 = make_series("Desert Chronicles", "desert chronicles");
    db.upsert_series(&s1).await.unwrap();
    db.upsert_series(&s2).await.unwrap();

    let series_list = db.list_series().await.unwrap();
    assert_eq!(series_list.len(), 2);
    assert_eq!(series_list[0].name, "Desert Chronicles");
    assert_eq!(series_list[1].name, "Northern Lights");

    let a1 = make_author("Elena Sokolova", "sokolova, elena");
    let a2 = make_author("Marcus Hale", "hale, marcus");
    db.upsert_author(&a1).await.unwrap();
    db.upsert_author(&a2).await.unwrap();

    let authors = db.list_authors().await.unwrap();
    assert_eq!(authors.len(), 2);
    assert_eq!(authors[0].name, "Marcus Hale");
    assert_eq!(authors[1].name, "Elena Sokolova");

    let w1 = make_work(
        "Winter Harbor",
        "winter harbor",
        Some(s1.id),
        Some("2"),
        Some("Cold sea 100% mystery"),
        true,
    );
    let w2 = make_work(
        "Autumn Frost",
        "autumn frost",
        Some(s1.id),
        Some("1"),
        Some("Warm hearth tale"),
        false,
    );
    let w3 = make_work(
        "Sandstorm",
        "sandstorm",
        Some(s2.id),
        None,
        Some("Dry wind"),
        true,
    );
    db.upsert_work(&w1).await.unwrap();
    db.upsert_work(&w2).await.unwrap();
    db.upsert_work(&w3).await.unwrap();

    // Link a1 as both Author and Editor on w1 to verify DISTINCT deduplication
    db.link_work_author(&WorkAuthor {
        work_id: w1.id,
        author_id: a1.id,
        role: AuthorRole::Author,
        position: 0,
    })
    .await
    .unwrap();
    db.link_work_author(&WorkAuthor {
        work_id: w1.id,
        author_id: a1.id,
        role: AuthorRole::Editor,
        position: 1,
    })
    .await
    .unwrap();
    db.link_work_author(&WorkAuthor {
        work_id: w1.id,
        author_id: a2.id,
        role: AuthorRole::Narrator,
        position: 2,
    })
    .await
    .unwrap();
    db.link_work_author(&WorkAuthor {
        work_id: w2.id,
        author_id: a1.id,
        role: AuthorRole::Author,
        position: 0,
    })
    .await
    .unwrap();

    let w1_authors = db.list_authors_for_work(w1.id).await.unwrap();
    assert_eq!(w1_authors.len(), 3);
    assert_eq!(w1_authors[0].0.id, a1.id);
    assert_eq!(w1_authors[0].1, AuthorRole::Author);
    assert_eq!(w1_authors[1].1, AuthorRole::Editor);
    assert_eq!(w1_authors[2].0.id, a2.id);
    assert_eq!(w1_authors[2].1, AuthorRole::Narrator);

    let a1_works = db.list_works_by_author(a1.id).await.unwrap();
    assert_eq!(a1_works.len(), 2);
    assert_eq!(a1_works[0].id, w2.id);
    assert_eq!(a1_works[1].id, w1.id);

    let s1_works = db.list_works_in_series(s1.id).await.unwrap();
    assert_eq!(s1_works.len(), 2);
    assert_eq!(s1_works[0].id, w2.id); // series_index "1"
    assert_eq!(s1_works[1].id, w1.id); // series_index "2"

    let favs = db.list_favorite_works().await.unwrap();
    assert_eq!(favs.len(), 2);
    assert_eq!(favs[0].id, w3.id);
    assert_eq!(favs[1].id, w1.id);

    assert!(db.set_work_favorite(w2.id, true).await.unwrap());
    assert!(!db.set_work_favorite(WorkId::new(), true).await.unwrap());
    assert_eq!(db.list_favorite_works().await.unwrap().len(), 3);
    assert!(db.set_work_favorite(w2.id, false).await.unwrap());
    assert_eq!(db.list_favorite_works().await.unwrap().len(), 2);

    // Search tests: title, description (with literal %), author, series, empty
    assert_eq!(db.search_works("").await.unwrap().len(), 3);
    assert_eq!(db.search_works("   ").await.unwrap().len(), 3);
    assert_eq!(db.search_works("HARBOR").await.unwrap().len(), 1);
    assert_eq!(db.search_works("sokolova").await.unwrap().len(), 2); // deduplicated w1 & w2
    assert_eq!(db.search_works("northern").await.unwrap().len(), 2);
    assert_eq!(db.search_works("100%").await.unwrap().len(), 1);
    assert_eq!(db.search_works("100_").await.unwrap().len(), 0); // underscore must not match '%'

    // Cascade delete check
    let ed = make_edition(w1.id, EditionKind::Ebook, MediaFormat::Epub, "WH EPUB");
    db.upsert_edition(&ed).await.unwrap();
    assert!(db.delete_work(w1.id).await.unwrap());
    assert!(!db.delete_work(w1.id).await.unwrap());
    assert!(db.get_work_by_id(w1.id).await.unwrap().is_none());
    assert!(db.list_editions_for_work(w1.id).await.unwrap().is_empty());
}

#[tokio::test]
async fn media_assets_and_library_root_scan_time() {
    let db = Database::open_in_memory().await.unwrap();
    let now = Utc::now();

    let work = make_work("Echoes", "echoes", None, None, None, false);
    db.upsert_work(&work).await.unwrap();
    let ed = make_edition(
        work.id,
        EditionKind::Audiobook,
        MediaFormat::MultiAudio,
        "Echoes Audio",
    );
    db.upsert_edition(&ed).await.unwrap();

    let root = LibraryRoot {
        id: LibraryRootId::new(),
        path: "D:\\Audio".into(),
        display_name: "Audio Root".into(),
        platform: LibraryPlatform::Windows,
        content_hint: ContentHint::Audiobooks,
        is_enabled: true,
        last_scan_at: None,
        created_at: now,
    };
    db.upsert_library_root(&root).await.unwrap();

    let a1 = MediaAsset {
        id: MediaAssetId::new(),
        edition_id: ed.id,
        library_root_id: Some(root.id),
        file_path: "D:\\Audio\\part1.mp3".into(),
        file_format: MediaFormat::Mp3,
        file_size_bytes: 1024,
        modified_ns: 100,
        sequence_index: 1,
        duration_ms: Some(60_000),
        bitrate_kbps: Some(128),
        sample_rate_hz: Some(44100),
        channels: Some(2),
        content_hash: Some("sha256:dup".into()),
        is_available: true,
        created_at: now,
        updated_at: now,
    };
    let a2 = MediaAsset {
        id: MediaAssetId::new(),
        edition_id: ed.id,
        library_root_id: Some(root.id),
        file_path: "D:\\Audio\\part0.mp3".into(),
        file_format: MediaFormat::Mp3,
        file_size_bytes: 2048,
        modified_ns: 200,
        sequence_index: 0,
        duration_ms: Some(60_000),
        bitrate_kbps: Some(128),
        sample_rate_hz: Some(44100),
        channels: Some(2),
        content_hash: Some("sha256:dup".into()),
        is_available: true,
        created_at: now,
        updated_at: now,
    };
    db.upsert_media_asset(&a1).await.unwrap();
    db.upsert_media_asset(&a2).await.unwrap();

    let fetched = db
        .get_media_asset_by_path("D:\\Audio\\part1.mp3")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fetched.id, a1.id);
    assert!(db
        .get_media_asset_by_path("D:\\Audio\\missing.mp3")
        .await
        .unwrap()
        .is_none());

    let for_ed = db.list_media_assets_for_edition(ed.id).await.unwrap();
    assert_eq!(for_ed.len(), 2);
    assert_eq!(for_ed[0].id, a2.id); // sequence_index 0 first
    assert_eq!(for_ed[1].id, a1.id);

    let for_root = db.list_media_assets_for_root(root.id).await.unwrap();
    assert_eq!(for_root.len(), 2);
    assert_eq!(for_root[0].file_path, "D:\\Audio\\part0.mp3");

    let by_hash = db.find_media_assets_by_hash("sha256:dup").await.unwrap();
    assert_eq!(by_hash.len(), 2);
    assert!(db
        .find_media_assets_by_hash("sha256:none")
        .await
        .unwrap()
        .is_empty());

    db.mark_media_asset_availability(a1.id, false)
        .await
        .unwrap();
    let updated = db
        .get_media_asset_by_path("D:\\Audio\\part1.mp3")
        .await
        .unwrap()
        .unwrap();
    assert!(!updated.is_available);

    let scan_time = now + Duration::seconds(42);
    db.update_library_root_scan_time(root.id, scan_time)
        .await
        .unwrap();
    let roots = db.list_library_roots().await.unwrap();
    assert_eq!(
        roots[0].last_scan_at.unwrap().timestamp(),
        scan_time.timestamp()
    );
}

#[tokio::test]
async fn chapters_text_blocks_and_audio_chapters_atomic_transactions() {
    let db = Database::open_in_memory().await.unwrap();
    let work = make_work("The Lighthouse", "lighthouse, the", None, None, None, false);
    db.upsert_work(&work).await.unwrap();

    let ebook = make_edition(
        work.id,
        EditionKind::Ebook,
        MediaFormat::Epub,
        "Lighthouse EPUB",
    );
    let audio = make_edition(
        work.id,
        EditionKind::Audiobook,
        MediaFormat::M4b,
        "Lighthouse M4B",
    );
    db.upsert_edition(&ebook).await.unwrap();
    db.upsert_edition(&audio).await.unwrap();

    let ch1 = Chapter {
        id: ChapterId::new(),
        edition_id: ebook.id,
        chapter_index: 0,
        title: "One".into(),
        href: Some("ch1.xhtml".into()),
        start_page: Some(1),
        char_length: 100,
        word_count: 20,
    };
    let ch2 = Chapter {
        id: ChapterId::new(),
        edition_id: ebook.id,
        chapter_index: 1,
        title: "Two".into(),
        href: Some("ch2.xhtml".into()),
        start_page: Some(10),
        char_length: 150,
        word_count: 30,
    };
    let b1 = TextBlock {
        id: TextBlockId::new(),
        chapter_id: ch1.id,
        block_index: 0,
        kind: TextBlockKind::Paragraph,
        raw_text: "The beacon swept the dark harbor.".into(),
        normalized_text: "the beacon swept the dark harbor".into(),
        char_start: 0,
        char_end: 33,
    };
    let b2 = TextBlock {
        id: TextBlockId::new(),
        chapter_id: ch2.id,
        block_index: 0,
        kind: TextBlockKind::Quote,
        raw_text: "Waves crashed near the beacon tower.".into(),
        normalized_text: "waves crashed near the beacon tower".into(),
        char_start: 0,
        char_end: 36,
    };

    db.replace_chapters_and_blocks(
        ebook.id,
        &[ch1.clone(), ch2.clone()],
        &[b1.clone(), b2.clone()],
    )
    .await
    .unwrap();

    assert_eq!(
        db.list_chapters_for_edition(ebook.id).await.unwrap().len(),
        2
    );
    assert_eq!(
        db.list_text_blocks_for_chapter(ch1.id).await.unwrap(),
        vec![b1.clone()]
    );
    assert_eq!(
        db.list_text_blocks_for_chapter(ch2.id).await.unwrap(),
        vec![b2.clone()]
    );

    let hits = db
        .search_text_blocks_in_edition(ebook.id, "BEACON", 10)
        .await
        .unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].id, b1.id);
    assert_eq!(hits[1].id, b2.id);

    let limited = db
        .search_text_blocks_in_edition(ebook.id, "beacon", 1)
        .await
        .unwrap();
    assert_eq!(limited.len(), 1);
    assert!(db
        .search_text_blocks_in_edition(ebook.id, "beacon", 0)
        .await
        .unwrap()
        .is_empty());
    assert!(db
        .search_text_blocks_in_edition(ebook.id, "   ", 10)
        .await
        .unwrap()
        .is_empty());

    // Verify rollback when a text block references a nonexistent chapter_id
    let bad_chapter = Chapter {
        id: ChapterId::new(),
        edition_id: ebook.id,
        chapter_index: 0,
        title: "Should Roll Back".into(),
        href: None,
        start_page: None,
        char_length: 10,
        word_count: 2,
    };
    let bad_block = TextBlock {
        id: TextBlockId::new(),
        chapter_id: ChapterId::new(), // not in chapters
        block_index: 0,
        kind: TextBlockKind::Paragraph,
        raw_text: "bad".into(),
        normalized_text: "bad".into(),
        char_start: 0,
        char_end: 3,
    };
    let err = db
        .replace_chapters_and_blocks(ebook.id, &[bad_chapter], &[bad_block])
        .await;
    assert!(err.is_err(), "expected FK failure to roll back transaction");

    // Previous chapters & blocks must still be intact
    let chapters_after = db.list_chapters_for_edition(ebook.id).await.unwrap();
    assert_eq!(chapters_after.len(), 2);
    assert_eq!(chapters_after[0].title, "One");
    assert_eq!(
        db.list_text_blocks_for_chapter(ch1.id).await.unwrap().len(),
        1
    );

    // Audio chapters replace + list
    let ac1 = AudioChapter {
        id: AudioChapterId::new(),
        edition_id: audio.id,
        media_asset_id: None,
        chapter_index: 0,
        title: "Intro".into(),
        start_ms: 0,
        end_ms: 30_000,
        source: AudioChapterSource::Embedded,
    };
    let ac2 = AudioChapter {
        id: AudioChapterId::new(),
        edition_id: audio.id,
        media_asset_id: None,
        chapter_index: 1,
        title: "Chapter 1".into(),
        start_ms: 30_000,
        end_ms: 120_000,
        source: AudioChapterSource::Embedded,
    };
    db.replace_audio_chapters(audio.id, &[ac2.clone(), ac1.clone()])
        .await
        .unwrap();
    let audio_list = db.list_audio_chapters_for_edition(audio.id).await.unwrap();
    assert_eq!(audio_list.len(), 2);
    assert_eq!(audio_list[0].id, ac1.id);
    assert_eq!(audio_list[1].id, ac2.id);

    // Replace with a single chapter
    db.replace_audio_chapters(audio.id, &[ac1.clone()])
        .await
        .unwrap();
    assert_eq!(
        db.list_audio_chapters_for_edition(audio.id)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn bookmarks_import_jobs_and_integrity_check() {
    let db = Database::open_in_memory().await.unwrap();
    let now = Utc::now();

    let work = make_work("Notes Book", "notes book", None, None, None, false);
    db.upsert_work(&work).await.unwrap();

    let bm1 = Bookmark {
        id: BookmarkId::new(),
        work_id: work.id,
        edition_id: None,
        chapter_id: None,
        text_block_id: None,
        char_offset: Some(12),
        char_end: Some(40),
        audio_position_ms: Some(5_000),
        kind: BookmarkKind::Highlight,
        label: Some("Key line".into()),
        excerpt: Some("To be noted".into()),
        note: Some("First note".into()),
        created_at: now,
    };
    let bm2 = Bookmark {
        id: BookmarkId::new(),
        work_id: work.id,
        edition_id: None,
        chapter_id: None,
        text_block_id: None,
        char_offset: None,
        char_end: None,
        audio_position_ms: Some(15_000),
        kind: BookmarkKind::Bookmark,
        label: Some("Later".into()),
        excerpt: None,
        note: None,
        created_at: now + Duration::seconds(10),
    };
    db.upsert_bookmark(&bm1).await.unwrap();
    db.upsert_bookmark(&bm2).await.unwrap();

    let mut bm1_updated = bm1.clone();
    bm1_updated.note = Some("Updated note".into());
    db.upsert_bookmark(&bm1_updated).await.unwrap();

    let bms = db.list_bookmarks_for_work(work.id).await.unwrap();
    assert_eq!(bms.len(), 2);
    assert_eq!(bms[0].id, bm2.id); // newest first
    assert_eq!(bms[1].note.as_deref(), Some("Updated note"));

    assert!(db.delete_bookmark(bm1.id).await.unwrap());
    assert!(!db.delete_bookmark(bm1.id).await.unwrap());
    assert_eq!(db.list_bookmarks_for_work(work.id).await.unwrap().len(), 1);

    let job1 = ImportJob {
        id: ImportJobId::new(),
        job_type: ImportJobType::Scan,
        target_id: Some("root-1".into()),
        status: ImportJobStatus::Running,
        progress_fraction: 0.5,
        message: Some("Scanning...".into()),
        error_detail: None,
        created_at: now,
        updated_at: now,
    };
    let job2 = ImportJob {
        id: ImportJobId::new(),
        job_type: ImportJobType::ParseEbook,
        target_id: Some("ed-1".into()),
        status: ImportJobStatus::Completed,
        progress_fraction: 1.5, // clamped to 1.0
        message: Some("Done".into()),
        error_detail: None,
        created_at: now + Duration::seconds(5),
        updated_at: now + Duration::seconds(20),
    };
    db.upsert_import_job(&job1).await.unwrap();
    db.upsert_import_job(&job2).await.unwrap();

    let recent = db.list_recent_import_jobs(10).await.unwrap();
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].id, job2.id);
    assert!((recent[0].progress_fraction - 1.0).abs() < f32::EPSILON);

    assert_eq!(db.list_recent_import_jobs(1).await.unwrap().len(), 1);
    assert!(db.list_recent_import_jobs(0).await.unwrap().is_empty());

    assert!(db.verify_integrity().await.unwrap());
}

#[tokio::test]
async fn cleanup_orphan_editions_and_works_reattaches_stranded_progress() {
    let db = Database::open_in_memory().await.unwrap();
    let now = Utc::now();

    let empty_work = make_work("Last Wish Ghost", "last wish", None, None, None, false);
    let real_work = make_work("Last Wish Real", "last wish", None, None, None, false);
    let ghost_ed_work = make_work("Last Wish EmptyEd", "last wish", None, None, None, false);
    db.upsert_work(&empty_work).await.unwrap();
    db.upsert_work(&real_work).await.unwrap();
    db.upsert_work(&ghost_ed_work).await.unwrap();

    let real_ed = make_edition(
        real_work.id,
        EditionKind::Audiobook,
        MediaFormat::M4b,
        "Last Wish Audio",
    );
    let ghost_ed = make_edition(
        ghost_ed_work.id,
        EditionKind::Audiobook,
        MediaFormat::M4b,
        "Last Wish Empty",
    );
    db.upsert_edition(&real_ed).await.unwrap();
    db.upsert_edition(&ghost_ed).await.unwrap();

    let asset = MediaAsset {
        id: MediaAssetId::new(),
        edition_id: real_ed.id,
        library_root_id: None,
        file_path: "D:/audiobooks/last_wish.m4b".into(),
        file_format: MediaFormat::M4b,
        file_size_bytes: 1234,
        modified_ns: 1,
        sequence_index: 0,
        duration_ms: Some(3_582_710),
        bitrate_kbps: None,
        sample_rate_hz: None,
        channels: None,
        content_hash: None,
        is_available: true,
        created_at: now,
        updated_at: now,
    };
    db.upsert_media_asset(&asset).await.unwrap();

    // Stranded listening progress pointing to real_ed.id while stored on empty_work.id
    let stranded = ListeningProgress {
        work_id: empty_work.id,
        edition_id: real_ed.id,
        audio_chapter_id: None,
        media_asset_id: None,
        position_ms: 605_849,
        total_duration_ms: 3_582_710,
        playback_speed: 1.0,
        fraction: 0.17,
        updated_at: now,
    };
    db.save_listening_progress(&stranded).await.unwrap();

    let (migrated, del_ed, del_works) = db.cleanup_orphan_editions_and_works().await.unwrap();
    assert_eq!(migrated, 1);
    assert_eq!(del_ed, 1);
    assert_eq!(del_works, 2);

    let remaining_works = db.list_works().await.unwrap();
    assert_eq!(remaining_works.len(), 1);
    assert_eq!(remaining_works[0].id, real_work.id);

    let healed = db
        .get_listening_progress(real_work.id)
        .await
        .unwrap()
        .expect("listening progress must be migrated to real_work");
    assert_eq!(healed.edition_id, real_ed.id);
    assert_eq!(healed.position_ms, 605_849);
    assert!((healed.fraction - 0.17).abs() < 0.001);
    assert!(db.verify_integrity().await.unwrap());
}
