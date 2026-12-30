use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use audionia_domain::{EditionId, MediaFormat, TextBlockKind};
use audionia_formats::{
    extract_mp4_chpl_chapters, parse_ebook, EbookParser, EpubParser, Fb2Parser, FormatError,
    PdfParser, ReaderDocument, TxtParser,
};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use encoding_rs::WINDOWS_1251;
use lopdf::content::{Content, Operation};
use lopdf::{dictionary, Document, Object, Stream};
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_file(ext: &str) -> PathBuf {
    let n = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join("audionia_formats_tests");
    let _ = fs::create_dir_all(&dir);
    dir.join(format!("fixture_{pid}_{n}.{ext}"))
}

fn cleanup(path: &PathBuf) {
    let _ = fs::remove_file(path);
}

fn assert_exact_char_offsets(doc: &ReaderDocument) {
    for ch in &doc.chapters {
        let blocks: Vec<_> = doc
            .text_blocks
            .iter()
            .filter(|b| b.chapter_id == ch.id)
            .collect();
        let joined: String = blocks
            .iter()
            .map(|b| b.raw_text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let joined_chars: Vec<char> = joined.chars().collect();
        assert_eq!(
            ch.char_length as usize,
            joined_chars.len(),
            "chapter '{}' char_length mismatch",
            ch.title
        );
        for (i, b) in blocks.iter().enumerate() {
            assert_eq!(b.block_index as usize, i);
            let s = b.char_start as usize;
            let e = b.char_end as usize;
            assert!(s <= e && e <= joined_chars.len());
            let slice: String = joined_chars[s..e].iter().collect();
            assert_eq!(
                slice, b.raw_text,
                "offset slice mismatch in chapter '{}' block {}",
                ch.title, i
            );
        }
    }
}

#[test]
fn txt_utf8_english_chapters_and_offsets() {
    let path = temp_file("txt");
    let content = "\
Chapter 1: The Beginning

It was a bright cold day in April.
The clocks were striking thirteen.

Second paragraph in chapter one.

Chapter 2: The Return

Another day began quietly.
";
    fs::write(&path, content.as_bytes()).unwrap();

    let edition_id = EditionId::new();
    let doc = parse_ebook(&path, edition_id).expect("parse utf8 txt");
    assert_eq!(doc.format, MediaFormat::Txt);
    assert_eq!(doc.chapters.len(), 2);
    assert_eq!(doc.chapters[0].title, "Chapter 1: The Beginning");
    assert_eq!(doc.chapters[1].title, "Chapter 2: The Return");
    assert_eq!(doc.toc.len(), 2);
    assert!(!doc.is_scanned_pdf);
    assert_exact_char_offsets(&doc);

    // Also verify Stage 0 EbookParser trait path.
    let parsed = TxtParser.parse_file(&path).expect("trait parse");
    assert_eq!(parsed.chapters.len(), 2);
    cleanup(&path);
}

#[test]
fn txt_utf16le_bom_and_windows1251_cyrillic() {
    // UTF-16 LE with BOM
    let p16 = temp_file("txt");
    let text16 = "Chapter 1\n\nHello UTF-16 world.\n";
    let mut bytes16 = vec![0xFFu8, 0xFEu8];
    for unit in text16.encode_utf16() {
        bytes16.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(&p16, &bytes16).unwrap();
    let doc16 = parse_ebook(&p16, EditionId::new()).expect("parse utf16 txt");
    assert_eq!(doc16.chapters.len(), 1);
    assert!(doc16
        .text_blocks
        .iter()
        .any(|b| b.raw_text.contains("UTF-16")));
    assert_exact_char_offsets(&doc16);
    cleanup(&p16);

    // Windows-1251 Cyrillic with Russian headings
    let p1251 = temp_file("txt");
    let ru_text = "Глава 1. Начало пути\r\n\r\nБыл тихий зимний вечер в старом городе.\r\n\r\nЧасть 2\r\n\r\nСнег падал медленно и бесшумно.\r\n";
    let (encoded, _, _) = WINDOWS_1251.encode(ru_text);
    fs::write(&p1251, encoded.as_ref()).unwrap();
    let doc_ru = parse_ebook(&p1251, EditionId::new()).expect("parse win1251 txt");
    assert_eq!(doc_ru.chapters.len(), 2);
    assert_eq!(doc_ru.chapters[0].title, "Глава 1. Начало пути");
    assert_eq!(doc_ru.chapters[1].title, "Часть 2");
    assert!(doc_ru
        .text_blocks
        .iter()
        .any(|b| b.raw_text.contains("зимний вечер")));
    assert_exact_char_offsets(&doc_ru);
    cleanup(&p1251);
}

#[test]
fn fb2_cyrillic_metadata_authors_sequence_and_cover() {
    let path = temp_file("fb2");
    let fake_png: Vec<u8> = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3, 4];
    let cover_b64 = BASE64.encode(&fake_png);

    let xml = format!(
        r##"<?xml version="1.0" encoding="windows-1251"?>
<FictionBook xmlns="http://www.gribuser.ru/xml/fictionbook/2.0" xmlns:l="http://www.w3.org/1999/xlink">
  <description>
    <title-info>
      <author>
        <first-name>Аркадий</first-name>
        <last-name>Стругацкий</last-name>
      </author>
      <author>
        <first-name>Борис</first-name>
        <last-name>Стругацкий</last-name>
      </author>
      <book-title>Пикник на обочине</book-title>
      <annotation>
        <p>Фантастическая повесть о Зоне и сталкерах.</p>
      </annotation>
      <date value="1972">1972</date>
      <coverpage>
        <image l:href="#cover.png"/>
      </coverpage>
      <lang>ru</lang>
      <sequence name="Мир Зоны" number="1"/>
    </title-info>
    <publish-info>
      <publisher>Молодая гвардия</publisher>
      <isbn>978-5-00000-001-2</isbn>
    </publish-info>
  </description>
  <body>
    <section>
      <title><p>Глава 1</p></title>
      <epigraph><p>Счастье для всех, даром!</p></epigraph>
      <p>Первый абзац истории о посещении.</p>
      <poem>
        <stanza><v>Тихая строка стиха.</v></stanza>
      </poem>
    </section>
    <section>
      <title><p>Глава 2</p></title>
      <p>Второй раздел начинается здесь.</p>
    </section>
  </body>
  <binary id="cover.png" content-type="image/png">{cover_b64}</binary>
</FictionBook>"##
    );

    let (encoded, _, _) = WINDOWS_1251.encode(&xml);
    fs::write(&path, encoded.as_ref()).unwrap();

    let doc = parse_ebook(&path, EditionId::new()).expect("parse fb2");
    assert_eq!(doc.format, MediaFormat::Fb2);
    assert_eq!(doc.metadata.title.as_deref(), Some("Пикник на обочине"));
    assert_eq!(
        doc.metadata.authors,
        vec!["Аркадий Стругацкий", "Борис Стругацкий"]
    );
    assert_eq!(doc.metadata.series_name.as_deref(), Some("Мир Зоны"));
    assert_eq!(doc.metadata.series_index.as_deref(), Some("1"));
    assert_eq!(doc.metadata.language.as_deref(), Some("ru"));
    assert_eq!(doc.metadata.published_year, Some(1972));
    assert_eq!(doc.metadata.publisher.as_deref(), Some("Молодая гвардия"));
    assert_eq!(doc.metadata.isbn.as_deref(), Some("978-5-00000-001-2"));
    assert_eq!(
        doc.metadata.cover_bytes.as_deref(),
        Some(fake_png.as_slice())
    );
    assert_eq!(doc.metadata.cover_mime.as_deref(), Some("image/png"));
    assert_eq!(doc.images.len(), 1);
    assert_eq!(doc.chapters.len(), 2);
    assert_eq!(doc.chapters[0].title, "Глава 1");
    assert!(doc
        .text_blocks
        .iter()
        .any(|b| b.kind == TextBlockKind::Quote && b.raw_text.contains("Счастье")));
    assert_exact_char_offsets(&doc);

    let parsed = Fb2Parser.parse_file(&path).expect("trait parse fb2");
    assert_eq!(parsed.chapters.len(), 2);
    cleanup(&path);
}

#[test]
fn epub_valid_opf_spine_ncx_cover_and_zip_slip_rejection() {
    let valid_path = temp_file("epub");
    let cover_bytes: Vec<u8> = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];

    {
        let file = File::create(&valid_path).unwrap();
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default();

        zip.start_file("mimetype", opts).unwrap();
        zip.write_all(b"application/epub+zip").unwrap();

        zip.start_file("META-INF/container.xml", opts).unwrap();
        zip.write_all(
            br#"<?xml version="1.0" encoding="UTF-8"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles>
    <rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/>
  </rootfiles>
</container>"#,
        )
        .unwrap();

        zip.start_file("OEBPS/content.opf", opts).unwrap();
        zip.write_all(
            br#"<?xml version="1.0" encoding="UTF-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="2.0" unique-identifier="uid">
  <metadata xmlns:dc="http://purl.org/dc/elements/1.1/">
    <dc:title>Test EPUB Novel</dc:title>
    <dc:creator>Ada Lovelace</dc:creator>
    <dc:language>en</dc:language>
    <dc:publisher>Audionia Press</dc:publisher>
    <dc:identifier id="uid">urn:isbn:9781234567890</dc:identifier>
    <dc:description>A compact test book &amp; fixture.</dc:description>
    <meta name="calibre:series" content="Analytical Series"/>
    <meta name="calibre:series_index" content="2"/>
    <meta name="cover" content="cover-img"/>
  </metadata>
  <manifest>
    <item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
    <item id="ch1" href="text/ch1.xhtml" media-type="application/xhtml+xml"/>
    <item id="ch2" href="text/ch2.xhtml" media-type="application/xhtml+xml"/>
    <item id="cover-img" href="images/cover.jpg" media-type="image/jpeg"/>
  </manifest>
  <spine toc="ncx">
    <itemref idref="ch1"/>
    <itemref idref="ch2"/>
  </spine>
</package>"#,
        )
        .unwrap();

        zip.start_file("OEBPS/toc.ncx", opts).unwrap();
        zip.write_all(
            br#"<?xml version="1.0" encoding="UTF-8"?>
<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/" version="2005-1">
  <navMap>
    <navPoint id="n1"><navLabel><text>Opening</text></navLabel><content src="text/ch1.xhtml"/></navPoint>
    <navPoint id="n2"><navLabel><text>Finale</text></navLabel><content src="text/ch2.xhtml"/></navPoint>
  </navMap>
</ncx>"#,
        )
        .unwrap();

        zip.start_file("OEBPS/text/ch1.xhtml", opts).unwrap();
        zip.write_all(
            br#"<html xmlns="http://www.w3.org/1999/xhtml"><body>
<h1>Opening</h1>
<p>First paragraph with &amp; entity.</p>
<blockquote>A memorable quote.</blockquote>
</body></html>"#,
        )
        .unwrap();

        zip.start_file("OEBPS/text/ch2.xhtml", opts).unwrap();
        zip.write_all(
            br#"<html xmlns="http://www.w3.org/1999/xhtml"><body>
<h1>Finale</h1>
<p>Second chapter text.</p>
</body></html>"#,
        )
        .unwrap();

        zip.start_file("OEBPS/images/cover.jpg", opts).unwrap();
        zip.write_all(&cover_bytes).unwrap();
        zip.finish().unwrap();
    }

    let doc = parse_ebook(&valid_path, EditionId::new()).expect("parse valid epub");
    assert_eq!(doc.format, MediaFormat::Epub);
    assert_eq!(doc.metadata.title.as_deref(), Some("Test EPUB Novel"));
    assert_eq!(doc.metadata.authors, vec!["Ada Lovelace"]);
    assert_eq!(doc.metadata.language.as_deref(), Some("en"));
    assert_eq!(doc.metadata.publisher.as_deref(), Some("Audionia Press"));
    assert_eq!(doc.metadata.isbn.as_deref(), Some("9781234567890"));
    assert_eq!(
        doc.metadata.description.as_deref(),
        Some("A compact test book & fixture.")
    );
    assert_eq!(
        doc.metadata.series_name.as_deref(),
        Some("Analytical Series")
    );
    assert_eq!(doc.metadata.series_index.as_deref(), Some("2"));
    assert_eq!(
        doc.metadata.cover_bytes.as_deref(),
        Some(cover_bytes.as_slice())
    );
    assert_eq!(doc.chapters.len(), 2);
    assert_eq!(doc.toc.len(), 2);
    assert_eq!(doc.toc[0].title, "Opening");
    assert_eq!(doc.toc[1].title, "Finale");
    assert!(doc
        .text_blocks
        .iter()
        .any(|b| b.raw_text == "First paragraph with & entity."));
    assert!(doc
        .text_blocks
        .iter()
        .any(|b| b.kind == TextBlockKind::Quote));
    assert_exact_char_offsets(&doc);
    cleanup(&valid_path);

    // Malicious Zip Slip EPUB
    let evil_path = temp_file("epub");
    {
        let file = File::create(&evil_path).unwrap();
        let mut zip = ZipWriter::new(file);
        let opts = SimpleFileOptions::default();
        zip.start_file("../escape.txt", opts).unwrap();
        zip.write_all(b"boom").unwrap();
        zip.finish().unwrap();
    }
    let err = EpubParser
        .parse_file(&evil_path)
        .expect_err("must reject zip slip");
    assert!(matches!(err, FormatError::UnsafeArchivePath(_)));
    cleanup(&evil_path);
}

fn build_pdf(path: &PathBuf, text: Option<&str>, title: Option<&str>) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! {
            "F1" => font_id,
        },
    });

    let mut ops = Vec::new();
    if let Some(t) = text {
        ops.push(Operation::new("BT", vec![]));
        ops.push(Operation::new("Tf", vec!["F1".into(), 12.into()]));
        ops.push(Operation::new("Td", vec![50.into(), 700.into()]));
        ops.push(Operation::new("Tj", vec![Object::string_literal(t)]));
        ops.push(Operation::new("ET", vec![]));
    }
    let content = Content { operations: ops };
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));

    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
    });
    let pages = dictionary! {
        "Type" => "Pages",
        "Kids" => vec![page_id.into()],
        "Count" => 1,
        "Resources" => resources_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
    };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);

    if let Some(title_str) = title {
        let info_id = doc.add_object(dictionary! {
            "Title" => Object::string_literal(title_str),
            "Author" => Object::string_literal("Grace Hopper"),
            "CreationDate" => Object::string_literal("D:20240501120000Z"),
        });
        doc.trailer.set("Info", info_id);
    }

    doc.save(path).unwrap();
}

#[test]
fn pdf_text_and_scanned_detection() {
    let text_pdf = temp_file("pdf");
    build_pdf(
        &text_pdf,
        Some("This is a valid PDF page with enough extractable text characters."),
        Some("Sample PDF Book"),
    );
    let doc = parse_ebook(&text_pdf, EditionId::new()).expect("parse text pdf");
    assert_eq!(doc.format, MediaFormat::Pdf);
    assert_eq!(doc.metadata.title.as_deref(), Some("Sample PDF Book"));
    assert_eq!(doc.metadata.authors, vec!["Grace Hopper"]);
    assert_eq!(doc.metadata.published_year, Some(2024));
    assert_eq!(doc.metadata.page_count, Some(1));
    assert!(!doc.is_scanned_pdf);
    assert_eq!(doc.chapters.len(), 1);
    assert_eq!(doc.chapters[0].start_page, Some(1));
    assert_exact_char_offsets(&doc);
    cleanup(&text_pdf);

    let scanned_pdf = temp_file("pdf");
    build_pdf(&scanned_pdf, None, Some("Scanned Book"));
    let scanned_doc = PdfParser
        .parse_reader_document(&scanned_pdf, EditionId::new())
        .expect("parse empty pdf");
    assert_eq!(scanned_doc.metadata.page_count, Some(1));
    assert!(scanned_doc.is_scanned_pdf);
    cleanup(&scanned_pdf);
}

#[test]
fn mp4_chpl_atom_scanner_extracts_chapters() {
    let path = temp_file("m4b");

    // Build a Nero chpl version 1 payload with two chapters.
    let mut chpl_payload = Vec::new();
    chpl_payload.push(1u8); // version 1
    chpl_payload.extend_from_slice(&[0, 0, 0]); // flags
    chpl_payload.extend_from_slice(&[0, 0, 0, 0]); // reserved
    chpl_payload.push(2u8); // 2 chapters

    // Chapter 1 at 0 ms
    chpl_payload.extend_from_slice(&0u64.to_be_bytes());
    let t1 = b"Intro";
    chpl_payload.push(t1.len() as u8);
    chpl_payload.extend_from_slice(t1);

    // Chapter 2 at 60_000 ms (600_000_000 in 100ns units)
    chpl_payload.extend_from_slice(&(60_000u64 * 10_000).to_be_bytes());
    let t2 = b"Part One";
    chpl_payload.push(t2.len() as u8);
    chpl_payload.extend_from_slice(t2);

    fn wrap_box(tag: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let len = (8 + payload.len()) as u32;
        let mut v = Vec::with_capacity(len as usize);
        v.extend_from_slice(&len.to_be_bytes());
        v.extend_from_slice(tag);
        v.extend_from_slice(payload);
        v
    }

    let chpl = wrap_box(b"chpl", &chpl_payload);
    let mut meta_payload = vec![0u8; 4]; // fullbox version+flags
    meta_payload.extend_from_slice(&chpl);
    let meta = wrap_box(b"meta", &meta_payload);
    let udta = wrap_box(b"udta", &meta);
    let moov = wrap_box(b"moov", &udta);
    let ftyp = wrap_box(b"ftyp", b"M4B \x00\x00\x00\x00M4B mp42");

    let mut mp4 = Vec::new();
    mp4.extend_from_slice(&ftyp);
    mp4.extend_from_slice(&moov);
    fs::write(&path, &mp4).unwrap();

    let chapters = extract_mp4_chpl_chapters(&path, 120_000).expect("extract chpl");
    assert_eq!(chapters.len(), 2);
    assert_eq!(chapters[0].title, "Intro");
    assert_eq!(chapters[0].start_ms, 0);
    assert_eq!(chapters[0].end_ms, 60_000);
    assert_eq!(chapters[1].title, "Part One");
    assert_eq!(chapters[1].start_ms, 60_000);
    assert_eq!(chapters[1].end_ms, 120_000);
    cleanup(&path);
}

#[test]
fn corrupt_files_return_errors_without_panicking() {
    for (ext, payload) in [
        ("fb2", b"not xml at all <<<>>>".as_slice()),
        ("epub", b"not a zip archive".as_slice()),
        ("pdf", b"%PDF-broken garbage".as_slice()),
        ("xyz", b"unsupported".as_slice()),
    ] {
        let path = temp_file(ext);
        fs::write(&path, payload).unwrap();
        let res = parse_ebook(&path, EditionId::new());
        assert!(res.is_err(), "expected Err for corrupt .{ext}");
        cleanup(&path);
    }
}
