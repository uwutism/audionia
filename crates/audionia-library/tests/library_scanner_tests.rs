use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use chrono::Utc;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

use audionia_db::Database;
use audionia_domain::{
    ContentHint, ImportJobStatus, LibraryPlatform, LibraryRoot, LibraryRootId, MediaFormat,
};
use audionia_library::{
    compute_partial_sha256, link_edition_to_work, suggest_edition_matches,
    unlink_edition_to_new_work, LibraryScanner, PollingSnapshot,
};

const MIN_PNG: &[u8] = &[
    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H', b'D', b'R',
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x00, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
];

fn make_temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "audionia_lib_test_{label}_{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_root(path: &Path, name: &str) -> LibraryRoot {
    LibraryRoot {
        id: LibraryRootId::new(),
        path: path.to_string_lossy().replace('\\', "/"),
        display_name: name.to_string(),
        platform: LibraryPlatform::Windows,
        content_hint: ContentHint::Mixed,
        is_enabled: true,
        last_scan_at: None,
        created_at: Utc::now(),
    }
}

fn write_minimal_fb2(
    path: &Path,
    title: &str,
    first: &str,
    last: &str,
    series: Option<(&str, &str)>,
    lang: &str,
    body: &str,
) {
    let seq_xml = match series {
        Some((name, num)) => format!(r#"<sequence name="{name}" number="{num}"/>"#),
        None => String::new(),
    };
    let xml = format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0">
  <description>
    <title-info>
      <author><first-name>{first}</first-name><last-name>{last}</last-name></author>
      <book-title>{title}</book-title>
      <lang>{lang}</lang>
      {seq_xml}
    </title-info>
  </description>
  <body>
    <section>
      <title><p>Chapter 1</p></title>
      <p>{body}</p>
    </section>
  </body>
</FictionBook>"#
    );
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, xml).unwrap();
}

fn write_minimal_epub(path: &Path, title: &str, author: &str, lang: &str, body: &str) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    let file = std::fs::File::create(path).unwrap();
    let mut zip = ZipWriter::new(file);
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let deflated =
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    zip.start_file("mimetype", stored).unwrap();
    zip.write_all(b"application/epub+zip").unwrap();

    zip.start_file("META-INF/container.xml", deflated).unwrap();
    zip.write_all(
        br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#,
    )
    .unwrap();

    let opf = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:identifier id="uid">urn:uuid:{}</dc:identifier>
    <dc:title>{title}</dc:title>
    <dc:creator>{author}</dc:creator>
    <dc:language>{lang}</dc:language>
  </metadata>
  <manifest>
    <item id="ch1" href="ch1.xhtml" media-type="application/xhtml+xml"/>
  </manifest>
  <spine>
    <itemref idref="ch1"/>
  </spine>
</package>"#,
        uuid::Uuid::new_v4()
    );
    zip.start_file("OEBPS/content.opf", deflated).unwrap();
    zip.write_all(opf.as_bytes()).unwrap();

    let ch1 = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml">
  <head><title>Chapter One</title></head>
  <body>
    <h1>Chapter One</h1>
    <p>{body}</p>
  </body>
</html>"#
    );
    zip.start_file("OEBPS/ch1.xhtml", deflated).unwrap();
    zip.write_all(ch1.as_bytes()).unwrap();
    zip.finish().unwrap();
}

#[tokio::test]
async fn scans_multiple_roots_merges_matching_editions_and_preserves_originals() {
    let base = make_temp_dir("multi_root");
    let root1_dir = base.join("root1");
    let root2_dir = base.join("root2");
    let covers_dir = base.join("covers");
    let db_path = base.join("audionia.db");

    std::fs::create_dir_all(&root1_dir).unwrap();
    std::fs::create_dir_all(&root2_dir).unwrap();

    // Root 1: EPUB of Dune by Frank Herbert + folder cover + ignored .git dir + corrupt epub
    let dune_dir = root1_dir.join("Frank Herbert").join("Dune");
    let dune_epub = dune_dir.join("Dune.epub");
    write_minimal_epub(
        &dune_epub,
        "Dune",
        "Frank Herbert",
        "en",
        "A beginning is the time for taking the most delicate care.",
    );
    std::fs::write(dune_dir.join("cover.png"), MIN_PNG).unwrap();

    // Same title "Dune" by a DIFFERENT author -> must stay a separate Work!
    let other_dune = root1_dir.join("Other Author").join("Dune.txt");
    std::fs::create_dir_all(other_dune.parent().unwrap()).unwrap();
    std::fs::write(
        &other_dune,
        "Chapter 1\n\nA completely unrelated book about sand dunes.",
    )
    .unwrap();

    // Ignored directory with a supported extension inside
    let git_dir = root1_dir.join(".git");
    std::fs::create_dir_all(&git_dir).unwrap();
    std::fs::write(git_dir.join("ignored.txt"), "should not be indexed").unwrap();

    // Corrupt EPUB -> recorded in errors, must NOT abort scan
    let corrupt_epub = root1_dir.join("broken.epub");
    std::fs::write(&corrupt_epub, b"not a real zip archive").unwrap();

    // Root 2: FB2 of Dune by Frank Herbert (same author + title -> auto-merge with EPUB!)
    // + second book in series "Dune Chronicles"
    let dune_fb2 = root2_dir.join("Herbert").join("Dune.fb2");
    write_minimal_fb2(
        &dune_fb2,
        "Dune",
        "Frank",
        "Herbert",
        Some(("Dune Chronicles", "1")),
        "en",
        "Arrakis teaches the attitude of the knife.",
    );
    let messiah_fb2 = root2_dir.join("Herbert").join("Dune Messiah.fb2");
    write_minimal_fb2(
        &messiah_fb2,
        "Dune Messiah",
        "Frank",
        "Herbert",
        Some(("Dune Chronicles", "2")),
        "en",
        "Twelve years had passed since the jihad.",
    );

    // Snapshot original bytes to verify zero mutation.
    let orig_epub_bytes = std::fs::read(&dune_epub).unwrap();
    let orig_fb2_bytes = std::fs::read(&dune_fb2).unwrap();

    let db = Database::open(&db_path).await.unwrap();
    let root1 = make_root(&root1_dir, "Primary Library");
    let root2 = make_root(&root2_dir, "Secondary Library");
    db.upsert_library_root(&root1).await.unwrap();
    db.upsert_library_root(&root2).await.unwrap();

    let scanner = LibraryScanner::default();
    let cancel = AtomicBool::new(false);
    let progress_calls = Arc::new(AtomicUsize::new(0));
    let pc = Arc::clone(&progress_calls);

    let r1 = scanner
        .scan_root(&db, &root1, &covers_dir, &cancel, move |_| {
            pc.fetch_add(1, Ordering::Relaxed);
        })
        .await
        .unwrap();
    assert_eq!(
        r1.discovered, 3,
        "should find Dune.epub, Dune.txt, broken.epub (not .git/ignored.txt)"
    );
    assert_eq!(r1.indexed, 2);
    assert_eq!(r1.errors.len(), 1);
    assert!(!r1.cancelled);
    assert!(progress_calls.load(Ordering::Relaxed) >= 3);

    let r2 = scanner
        .scan_root(&db, &root2, &covers_dir, &cancel, |_| {})
        .await
        .unwrap();
    assert_eq!(r2.discovered, 2);
    assert_eq!(r2.indexed, 2);
    assert_eq!(
        r2.merged_into_existing_work, 1,
        "Dune.fb2 should merge into Dune.epub Work"
    );
    assert!(r2.errors.is_empty());

    // Verify Works & Editions
    let works = db.list_works().await.unwrap();
    assert_eq!(
        works.len(),
        3,
        "expected 3 Works: Herbert's Dune, Other Author's Dune, Dune Messiah"
    );

    let mut herbert_dune_editions = Vec::new();
    let mut herbert_dune_id = None;
    for w in &works {
        let editions = db.list_editions_for_work(w.id).await.unwrap();
        if editions.len() == 2 {
            herbert_dune_id = Some(w.id);
            herbert_dune_editions = editions;
            assert!(
                w.cover_cache_path.is_some(),
                "cover cache path should be populated from cover.png"
            );
        }
    }
    let herbert_dune_id =
        herbert_dune_id.expect("Herbert's Dune should have 2 editions (EPUB + FB2)");
    let formats: Vec<MediaFormat> = herbert_dune_editions.iter().map(|e| e.format).collect();
    assert!(formats.contains(&MediaFormat::Epub));
    assert!(formats.contains(&MediaFormat::Fb2));

    // Verify series grouping
    let series = db.list_series().await.unwrap();
    assert_eq!(series.len(), 1);
    assert_eq!(series[0].name, "Dune Chronicles");

    // Verify unlink & re-link helpers
    let fb2_ed = herbert_dune_editions
        .iter()
        .find(|e| e.format == MediaFormat::Fb2)
        .unwrap();
    let detached_work = unlink_edition_to_new_work(&db, fb2_ed.id).await.unwrap();
    assert_ne!(detached_work.id, herbert_dune_id);
    assert_eq!(
        db.list_editions_for_work(herbert_dune_id)
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        db.list_editions_for_work(detached_work.id)
            .await
            .unwrap()
            .len(),
        1
    );

    // Suggestion engine should now propose merging them back
    let suggestions = suggest_edition_matches(&db).await.unwrap();
    assert!(suggestions.iter().any(|s| s.auto_merge_eligible));

    link_edition_to_work(&db, fb2_ed.id, herbert_dune_id)
        .await
        .unwrap();
    assert_eq!(
        db.list_editions_for_work(herbert_dune_id)
            .await
            .unwrap()
            .len(),
        2
    );

    // Verify library_root.last_scan_at updated and ImportJob recorded
    let roots = db.list_library_roots().await.unwrap();
    assert!(roots.iter().all(|r| r.last_scan_at.is_some()));
    let jobs = db.list_recent_import_jobs(5).await.unwrap();
    assert_eq!(jobs.len(), 2);
    assert!(jobs.iter().all(|j| j.status == ImportJobStatus::Completed));

    // Verify original files are byte-for-byte untouched
    assert_eq!(std::fs::read(&dune_epub).unwrap(), orig_epub_bytes);
    assert_eq!(std::fs::read(&dune_fb2).unwrap(), orig_fb2_bytes);

    db.close().await;
    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test]
async fn incremental_rescan_duplicate_detection_missing_and_cancel() {
    let base = make_temp_dir("incremental");
    let root_dir = base.join("books");
    let covers_dir = base.join("covers");
    let db_path = base.join("audionia.db");
    std::fs::create_dir_all(&root_dir).unwrap();

    let book_a = root_dir.join("Author One").join("Book Alpha.txt");
    let book_b = root_dir.join("Author Two").join("Book Beta.txt");
    std::fs::create_dir_all(book_a.parent().unwrap()).unwrap();
    std::fs::create_dir_all(book_b.parent().unwrap()).unwrap();
    std::fs::write(&book_a, "Chapter 1\n\nAlpha content stays identical.").unwrap();
    std::fs::write(&book_b, "Chapter 1\n\nBeta content initial version.").unwrap();

    let db = Database::open(&db_path).await.unwrap();
    let root = make_root(&root_dir, "Incremental Test");
    db.upsert_library_root(&root).await.unwrap();
    let scanner = LibraryScanner::default();
    let cancel = AtomicBool::new(false);

    let snap1 = PollingSnapshot::capture(&root_dir);
    let r1 = scanner
        .scan_root(&db, &root, &covers_dir, &cancel, |_| {})
        .await
        .unwrap();
    assert_eq!(r1.discovered, 2);
    assert_eq!(r1.indexed, 2);
    assert_eq!(r1.skipped, 0);

    // Rescan with no changes -> both skipped
    let r2 = scanner
        .scan_root(&db, &root, &covers_dir, &cancel, |_| {})
        .await
        .unwrap();
    assert_eq!(r2.indexed, 0);
    assert_eq!(r2.skipped, 2);

    // Modify book_b, remove book_a, add exact duplicate of book_b
    std::thread::sleep(std::time::Duration::from_millis(20));
    let new_beta = "Chapter 1\n\nBeta content UPDATED with extra words to change file size.";
    std::fs::write(&book_b, new_beta).unwrap();
    std::fs::remove_file(&book_a).unwrap();
    let book_b_dup = root_dir.join("Author Two").join("Book Beta Copy.txt");
    std::fs::write(&book_b_dup, new_beta).unwrap();

    let snap2 = PollingSnapshot::capture(&root_dir);
    let diff = snap2.diff(&snap1);
    assert_eq!(
        diff.len(),
        3,
        "polling diff should report removed A, modified B, added B Copy"
    );

    let r3 = scanner
        .scan_root(&db, &root, &covers_dir, &cancel, |_| {})
        .await
        .unwrap();
    assert_eq!(r3.discovered, 2);
    assert_eq!(r3.indexed, 2);
    assert_eq!(r3.unavailable_marked, 1);
    assert_eq!(r3.duplicate_paths.len(), 1);
    assert_eq!(
        compute_partial_sha256(&book_b).unwrap(),
        compute_partial_sha256(&book_b_dup).unwrap()
    );

    let asset_a = db
        .get_media_asset_by_path(&book_a.to_string_lossy().replace('\\', "/"))
        .await
        .unwrap()
        .expect("asset A should remain in DB");
    assert!(
        !asset_a.is_available,
        "removed file must be marked unavailable"
    );

    // Pre-cancelled scan must stop immediately and record Cancelled job status
    cancel.store(true, Ordering::Relaxed);
    let r4 = scanner
        .scan_root(&db, &root, &covers_dir, &cancel, |_| {})
        .await
        .unwrap();
    assert!(r4.cancelled);
    let latest_job = db.list_recent_import_jobs(1).await.unwrap().pop().unwrap();
    assert_eq!(latest_job.status, ImportJobStatus::Cancelled);

    db.close().await;
    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test]
async fn scans_deeply_nested_subfolders_temp_and_cyrillic_dirs() {
    let base = make_temp_dir("deep_nested");
    let root_dir = base.join("library");
    let covers_dir = base.join("covers");
    let db_path = base.join("audionia.db");
    std::fs::create_dir_all(&root_dir).unwrap();

    // 4+ levels deep including user folders named "Temp", "Cache", and Cyrillic names
    let deep_txt = root_dir
        .join("Temp")
        .join("Cache")
        .join("Книги")
        .join("Фантастика")
        .join("Глубокая книга.txt");
    std::fs::create_dir_all(deep_txt.parent().unwrap()).unwrap();
    std::fs::write(&deep_txt, "Глава 1\n\nТекст глубоко вложенной книги.").unwrap();

    let deep_fb2 = root_dir
        .join("Archive")
        .join("2026")
        .join("Автор")
        .join("Цикл")
        .join("Подпапка")
        .join("Том.fb2");
    write_minimal_fb2(
        &deep_fb2,
        "Том первый",
        "Иван",
        "Петров",
        Some(("Цикл", "1")),
        "ru",
        "Проверка глубокого сканирования через много папок.",
    );

    // Ignored system metadata folder must still be skipped
    let sys_dir = root_dir.join("$RECYCLE.BIN");
    std::fs::create_dir_all(&sys_dir).unwrap();
    std::fs::write(sys_dir.join("deleted.txt"), "should be ignored").unwrap();

    let db = Database::open(&db_path).await.unwrap();
    let root = make_root(&root_dir, "Deep Nested Library");
    db.upsert_library_root(&root).await.unwrap();

    let scanner = LibraryScanner::default();
    let cancel = AtomicBool::new(false);
    let report = scanner
        .scan_root(&db, &root, &covers_dir, &cancel, |_| {})
        .await
        .unwrap();

    assert_eq!(report.discovered, 2);
    assert_eq!(report.indexed, 2);
    assert!(report.errors.is_empty());

    let works = db.list_works().await.unwrap();
    assert_eq!(works.len(), 2);

    db.close().await;
    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test]
async fn reroot_reclaims_orphaned_assets_and_blocks_sole_edition_unlink() {
    let base = make_temp_dir("reroot_unlink");
    let parent_dir = base.join("library");
    let child_dir = parent_dir.join("Author");
    let covers_dir = base.join("covers");
    let db_path = base.join("audionia.db");
    std::fs::create_dir_all(&child_dir).unwrap();

    let book_path = child_dir.join("Solo Book.txt");
    std::fs::write(&book_path, "Chapter 1\n\nOnly edition of this work.").unwrap();

    let db = Database::open(&db_path).await.unwrap();
    let child_root = make_root(&child_dir, "Child");
    db.upsert_library_root(&child_root).await.unwrap();

    let scanner = LibraryScanner::default();
    let cancel = AtomicBool::new(false);
    let r1 = scanner
        .scan_root(&db, &child_root, &covers_dir, &cancel, |_| {})
        .await
        .unwrap();
    assert_eq!(r1.discovered, 1);
    assert_eq!(r1.indexed, 1);
    assert!(r1.errors.is_empty());

    let works_before = db.list_works().await.unwrap();
    assert_eq!(works_before.len(), 1);
    let ed = db.list_editions_for_work(works_before[0].id).await.unwrap()[0].clone();

    // Unlinking the sole edition of a work must be refused so no empty Work is created
    assert!(unlink_edition_to_new_work(&db, ed.id).await.is_err());

    // Remove child root (sets media_assets.library_root_id = NULL) and add parent root
    assert!(db.remove_library_root(child_root.id).await.unwrap());
    let parent_root = make_root(&parent_dir, "Parent");
    db.upsert_library_root(&parent_root).await.unwrap();

    let r2 = scanner
        .scan_root(&db, &parent_root, &covers_dir, &cancel, |_| {})
        .await
        .unwrap();
    assert_eq!(r2.discovered, 1);
    assert!(
        r2.errors.is_empty(),
        "re-root scan must not hit UNIQUE constraint error"
    );

    let works_after = db.list_works().await.unwrap();
    assert_eq!(works_after.len(), 1, "must not duplicate Work on re-root");
    let assets = db.list_media_assets_for_edition(ed.id).await.unwrap();
    assert_eq!(assets.len(), 1);
    assert_eq!(assets[0].library_root_id, Some(parent_root.id));

    db.close().await;
    let _ = std::fs::remove_dir_all(&base);
}
