use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use audionia_domain::{Chapter, EditionId, MediaFormat, TextBlock, TextBlockKind};
use quick_xml::events::Event;
use quick_xml::Reader;
use zip::ZipArchive;

use crate::text::{decode_with_label, resolve_entity, sniff_xml_encoding, ChapterBuilder};
use crate::{
    validate_archive_entry_path, EbookParser, EmbeddedImage, ExtractedMetadata, FormatError,
    ParsedEbook, ReaderDocument, TocEntry,
};

const MAX_ENTRY_BYTES: usize = 32 * 1024 * 1024;
const MAX_IMAGE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Default, Clone, Copy)]
pub struct EpubParser;

impl EpubParser {
    pub fn parse_reader_document(
        &self,
        path: &Path,
        edition_id: EditionId,
    ) -> Result<ReaderDocument, FormatError> {
        let file = File::open(path)?;
        let mut archive = ZipArchive::new(file)
            .map_err(|e| FormatError::Parse(format!("invalid EPUB archive: {e}")))?;

        // Validate EVERY entry path in the archive upfront against Zip Slip.
        let mut entry_names: HashMap<String, usize> = HashMap::with_capacity(archive.len());
        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| FormatError::Parse(format!("corrupt EPUB entry {i}: {e}")))?;
            let raw_name = entry.name().to_string();
            let clean = validate_archive_entry_path(&raw_name)?;
            let key = clean.to_string_lossy().replace('\\', "/");
            entry_names.insert(key, i);
        }

        let container_bytes = read_entry_capped(
            &mut archive,
            &entry_names,
            "META-INF/container.xml",
            MAX_ENTRY_BYTES,
        )?;
        let container_xml = decode_xml_bytes(&container_bytes);
        let opf_raw_path = parse_container_opf_path(&container_xml)?;
        let opf_path = validate_archive_entry_path(&opf_raw_path)?
            .to_string_lossy()
            .replace('\\', "/");
        let opf_dir = parent_dir(&opf_path);

        let opf_bytes = read_entry_capped(&mut archive, &entry_names, &opf_path, MAX_ENTRY_BYTES)?;
        let opf_xml = decode_xml_bytes(&opf_bytes);
        let package = parse_opf(&opf_xml, &opf_dir)?;

        let mut metadata = package.metadata;
        let mut images: Vec<EmbeddedImage> = Vec::new();

        // Extract cover image and manifest images.
        let cover_id = package.cover_id.clone();
        for item in package.manifest.values() {
            if !item.media_type.starts_with("image/") {
                continue;
            }
            let is_cover = cover_id.as_deref() == Some(item.id.as_str())
                || item
                    .properties
                    .split_whitespace()
                    .any(|p| p == "cover-image");
            if let Ok(data) = read_entry_capped(
                &mut archive,
                &entry_names,
                &item.resolved_href,
                MAX_IMAGE_BYTES,
            ) {
                if is_cover && metadata.cover_bytes.is_none() {
                    metadata.cover_bytes = Some(data.clone());
                    metadata.cover_mime = Some(item.media_type.clone());
                }
                images.push(EmbeddedImage {
                    id: item.id.clone(),
                    mime_type: item.media_type.clone(),
                    data,
                });
            }
        }

        // Parse spine chapters.
        let mut chapters: Vec<Chapter> = Vec::new();
        let mut text_blocks: Vec<TextBlock> = Vec::new();
        let mut href_to_chapter: HashMap<String, usize> = HashMap::new();

        for (spine_idx, idref) in package.spine.iter().enumerate() {
            let Some(item) = package.manifest.get(idref) else {
                continue;
            };
            let Ok(xhtml_bytes) = read_entry_capped(
                &mut archive,
                &entry_names,
                &item.resolved_href,
                MAX_ENTRY_BYTES,
            ) else {
                continue;
            };
            let xhtml = decode_xml_bytes(&xhtml_bytes);
            let fallback_title = format!("Chapter {}", spine_idx + 1);
            let ch_idx = chapters.len();
            let (title, builder) = extract_xhtml_chapter(
                &xhtml,
                edition_id,
                ch_idx as i32,
                &fallback_title,
                Some(item.resolved_href.clone()),
            );
            if builder.is_empty() {
                continue;
            }
            let mut b = builder;
            if let Some(t) = title {
                b.title = t;
            }
            let (chapter, blocks) = b.finish();
            href_to_chapter.insert(item.resolved_href.clone(), ch_idx);
            chapters.push(chapter);
            text_blocks.extend(blocks);
        }

        // Parse TOC (prefer EPUB3 nav, fall back to EPUB2 NCX, then chapter titles).
        let mut toc: Vec<TocEntry> = Vec::new();
        if let Some(nav_item) = package
            .manifest
            .values()
            .find(|it| it.properties.split_whitespace().any(|p| p == "nav"))
        {
            if let Ok(nav_bytes) = read_entry_capped(
                &mut archive,
                &entry_names,
                &nav_item.resolved_href,
                MAX_ENTRY_BYTES,
            ) {
                let nav_xml = decode_xml_bytes(&nav_bytes);
                let nav_dir = parent_dir(&nav_item.resolved_href);
                toc = parse_nav_toc(&nav_xml, &nav_dir, &href_to_chapter);
            }
        }
        if toc.is_empty() {
            if let Some(ncx_item) = package
                .ncx_id
                .as_ref()
                .and_then(|id| package.manifest.get(id))
                .or_else(|| {
                    package
                        .manifest
                        .values()
                        .find(|it| it.media_type == "application/x-dtbncx+xml")
                })
            {
                if let Ok(ncx_bytes) = read_entry_capped(
                    &mut archive,
                    &entry_names,
                    &ncx_item.resolved_href,
                    MAX_ENTRY_BYTES,
                ) {
                    let ncx_xml = decode_xml_bytes(&ncx_bytes);
                    let ncx_dir = parent_dir(&ncx_item.resolved_href);
                    toc = parse_ncx_toc(&ncx_xml, &ncx_dir, &href_to_chapter);
                }
            }
        }
        if toc.is_empty() {
            for (idx, ch) in chapters.iter().enumerate() {
                toc.push(TocEntry {
                    title: ch.title.clone(),
                    chapter_index: idx,
                    href: ch.href.clone(),
                });
            }
        } else {
            // Backfill generic "Chapter N" titles with better TOC labels.
            for entry in &toc {
                if let Some(ch) = chapters.get_mut(entry.chapter_index) {
                    if ch.title.starts_with("Chapter ") && !entry.title.trim().is_empty() {
                        ch.title = entry.title.clone();
                    }
                }
            }
        }

        Ok(ReaderDocument {
            format: MediaFormat::Epub,
            metadata,
            chapters,
            text_blocks,
            images,
            toc,
            is_scanned_pdf: false,
        })
    }
}

impl EbookParser for EpubParser {
    fn supported_format(&self) -> MediaFormat {
        MediaFormat::Epub
    }

    fn parse_file(&self, path: &Path) -> Result<ParsedEbook, FormatError> {
        let doc = self.parse_reader_document(path, EditionId::new())?;
        Ok(doc.into())
    }
}

fn read_entry_capped(
    archive: &mut ZipArchive<File>,
    entry_names: &HashMap<String, usize>,
    logical_path: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, FormatError> {
    let clean = validate_archive_entry_path(logical_path)?
        .to_string_lossy()
        .replace('\\', "/");
    let &idx = entry_names
        .get(&clean)
        .ok_or_else(|| FormatError::Parse(format!("missing EPUB entry: {clean}")))?;

    let entry = archive
        .by_index(idx)
        .map_err(|e| FormatError::Parse(format!("cannot read EPUB entry {clean}: {e}")))?;

    if entry.size() > max_bytes as u64 {
        return Err(FormatError::Parse(format!(
            "EPUB entry {clean} exceeds {max_bytes} byte limit"
        )));
    }

    let mut out = Vec::new();
    let cap = max_bytes as u64 + 1;
    let mut limited = entry.take(cap);
    limited.read_to_end(&mut out)?;
    if out.len() > max_bytes {
        return Err(FormatError::Parse(format!(
            "EPUB entry {clean} expanded beyond {max_bytes} byte limit"
        )));
    }
    Ok(out)
}

fn decode_xml_bytes(bytes: &[u8]) -> String {
    let enc = sniff_xml_encoding(bytes);
    decode_with_label(bytes, enc.as_deref()).0
}

fn local_name_str(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).to_ascii_lowercase()
}

fn attr_val(e: &quick_xml::events::BytesStart<'_>, target_local: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        if local_name_str(attr.key.local_name().as_ref()) == target_local {
            return Some(String::from_utf8_lossy(&attr.value).trim().to_string());
        }
    }
    None
}

fn parent_dir(path: &str) -> String {
    match path.rfind('/') {
        Some(idx) => path[..idx].to_string(),
        None => String::new(),
    }
}

fn join_epub_href(base_dir: &str, href: &str) -> String {
    let without_frag = href.split('#').next().unwrap_or(href).trim();
    let decoded = percent_decode(without_frag);
    let combined = if base_dir.is_empty() {
        decoded
    } else if decoded.starts_with('/') {
        decoded.trim_start_matches('/').to_string()
    } else {
        format!("{base_dir}/{decoded}")
    };

    // Normalize simple `a/../b` segments within the EPUB root.
    let mut parts: Vec<&str> = Vec::new();
    for seg in combined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_container_opf_path(xml: &str) -> Result<String, FormatError> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                if local_name_str(e.name().local_name().as_ref()) == "rootfile" {
                    if let Some(full_path) = attr_val(e, "full-path") {
                        if !full_path.is_empty() {
                            return Ok(full_path);
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(FormatError::Parse(format!("container.xml error: {e}"))),
            _ => {}
        }
        buf.clear();
    }
    Err(FormatError::Parse(
        "META-INF/container.xml missing rootfile full-path".to_string(),
    ))
}

struct ManifestItem {
    id: String,
    resolved_href: String,
    media_type: String,
    properties: String,
}

struct ParsedOpf {
    metadata: ExtractedMetadata,
    manifest: HashMap<String, ManifestItem>,
    spine: Vec<String>,
    cover_id: Option<String>,
    ncx_id: Option<String>,
}

fn parse_opf(xml: &str, opf_dir: &str) -> Result<ParsedOpf, FormatError> {
    let mut reader = Reader::from_str(xml);
    let mut metadata = ExtractedMetadata::default();
    let mut manifest = HashMap::new();
    let mut spine = Vec::new();
    let mut cover_id = None;
    let mut ncx_id = None;

    let mut in_metadata = false;
    let mut current_meta_tag: Option<String> = None;
    let mut text_buf = String::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                match name.as_str() {
                    "metadata" => in_metadata = true,
                    "title" | "creator" | "language" | "description" | "publisher"
                    | "identifier" | "date"
                        if in_metadata =>
                    {
                        current_meta_tag = Some(name);
                        text_buf.clear();
                    }
                    "meta" if in_metadata => {
                        handle_opf_meta_attrs(e, &mut metadata, &mut cover_id);
                    }
                    "spine" => {
                        if let Some(toc) = attr_val(e, "toc") {
                            ncx_id = Some(toc);
                        }
                    }
                    "item" => {
                        insert_manifest_item(e, opf_dir, &mut manifest);
                    }
                    "itemref" => {
                        if let Some(idref) = attr_val(e, "idref") {
                            if !idref.is_empty() {
                                spine.push(idref);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                match name.as_str() {
                    "meta" if in_metadata => {
                        handle_opf_meta_attrs(e, &mut metadata, &mut cover_id);
                    }
                    "item" => {
                        insert_manifest_item(e, opf_dir, &mut manifest);
                    }
                    "itemref" => {
                        if let Some(idref) = attr_val(e, "idref") {
                            if !idref.is_empty() {
                                spine.push(idref);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(ref e)) => {
                if current_meta_tag.is_some() {
                    text_buf.push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(Event::GeneralRef(ref e)) => {
                if current_meta_tag.is_some() {
                    if let Some(resolved) = resolve_entity(&String::from_utf8_lossy(e.as_ref())) {
                        text_buf.push_str(&resolved);
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                if name == "metadata" {
                    in_metadata = false;
                } else if current_meta_tag.as_deref() == Some(name.as_str()) {
                    let val = text_buf.trim().to_string();
                    if !val.is_empty() {
                        match name.as_str() {
                            "title" if metadata.title.is_none() => metadata.title = Some(val),
                            "creator" => metadata.authors.push(val),
                            "language" if metadata.language.is_none() => {
                                metadata.language = Some(val)
                            }
                            "description" if metadata.description.is_none() => {
                                metadata.description = Some(val)
                            }
                            "publisher" if metadata.publisher.is_none() => {
                                metadata.publisher = Some(val)
                            }
                            "identifier" if metadata.isbn.is_none() => {
                                let lower = val.to_ascii_lowercase();
                                if let Some(isbn) = lower.strip_prefix("urn:isbn:") {
                                    metadata.isbn = Some(isbn.trim().to_string());
                                } else if is_isbn_like(&val) {
                                    metadata.isbn = Some(val);
                                }
                            }
                            "date" if metadata.published_year.is_none() => {
                                if val.len() >= 4
                                    && val.as_bytes()[..4].iter().all(|b| b.is_ascii_digit())
                                {
                                    metadata.published_year = val[..4].parse::<i32>().ok();
                                }
                            }
                            _ => {}
                        }
                    }
                    current_meta_tag = None;
                    text_buf.clear();
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(FormatError::Parse(format!("OPF XML error: {e}"))),
            _ => {}
        }
        buf.clear();
    }

    Ok(ParsedOpf {
        metadata,
        manifest,
        spine,
        cover_id,
        ncx_id,
    })
}

fn handle_opf_meta_attrs(
    e: &quick_xml::events::BytesStart<'_>,
    metadata: &mut ExtractedMetadata,
    cover_id: &mut Option<String>,
) {
    let Some(name) = attr_val(e, "name") else {
        return;
    };
    let Some(content) = attr_val(e, "content") else {
        return;
    };
    if content.is_empty() {
        return;
    }
    match name.to_ascii_lowercase().as_str() {
        "cover" if cover_id.is_none() => *cover_id = Some(content),
        "calibre:series" if metadata.series_name.is_none() => {
            metadata.series_name = Some(content);
        }
        "calibre:series_index" if metadata.series_index.is_none() => {
            metadata.series_index = Some(content);
        }
        _ => {}
    }
}

fn insert_manifest_item(
    e: &quick_xml::events::BytesStart<'_>,
    opf_dir: &str,
    manifest: &mut HashMap<String, ManifestItem>,
) {
    let (Some(id), Some(href)) = (attr_val(e, "id"), attr_val(e, "href")) else {
        return;
    };
    let media_type = attr_val(e, "media-type").unwrap_or_default();
    let properties = attr_val(e, "properties").unwrap_or_default();
    let resolved_href = join_epub_href(opf_dir, &href);
    manifest.insert(
        id.clone(),
        ManifestItem {
            id,
            resolved_href,
            media_type,
            properties,
        },
    );
}

fn is_isbn_like(raw: &str) -> bool {
    let compact: String = raw.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    (compact.len() == 10 || compact.len() == 13)
        && compact
            .bytes()
            .take(compact.len() - 1)
            .all(|b| b.is_ascii_digit())
}

fn extract_xhtml_chapter(
    xhtml: &str,
    edition_id: EditionId,
    chapter_index: i32,
    fallback_title: &str,
    href: Option<String>,
) -> (Option<String>, ChapterBuilder) {
    let mut reader = Reader::from_str(xhtml);
    reader.config_mut().trim_text(false);

    let mut builder = ChapterBuilder::new(
        edition_id,
        chapter_index,
        fallback_title.to_string(),
        href,
        None,
    );
    let mut extracted_title: Option<String> = None;

    let mut in_body = false;
    let mut skip_depth: usize = 0;
    let mut block_stack: Vec<TextBlockKind> = Vec::new();
    let mut text_buf = String::new();
    let mut buf = Vec::new();

    let flush_block = |builder: &mut ChapterBuilder,
                       text_buf: &mut String,
                       kind: TextBlockKind,
                       extracted_title: &mut Option<String>| {
        let trimmed = text_buf.trim();
        if !trimmed.is_empty() {
            if kind == TextBlockKind::Heading && extracted_title.is_none() {
                *extracted_title = Some(trimmed.to_string());
            }
            builder.push_block(kind, trimmed);
        }
        text_buf.clear();
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                if name == "body" {
                    in_body = true;
                } else if name == "script" || name == "style" {
                    skip_depth += 1;
                } else if in_body && skip_depth == 0 {
                    if let Some(kind) = xhtml_block_kind(&name) {
                        if !block_stack.is_empty() {
                            if let Some(&prev_kind) = block_stack.last() {
                                flush_block(
                                    &mut builder,
                                    &mut text_buf,
                                    prev_kind,
                                    &mut extracted_title,
                                );
                            }
                        } else {
                            text_buf.clear();
                        }
                        block_stack.push(kind);
                    } else if name == "br" && !block_stack.is_empty() {
                        text_buf.push(' ');
                    }
                }
            }
            Ok(Event::Empty(ref e)) => {
                if in_body && skip_depth == 0 {
                    let name = local_name_str(e.name().local_name().as_ref());
                    if name == "br" && !block_stack.is_empty() {
                        text_buf.push(' ');
                    }
                }
            }
            Ok(Event::Text(ref e)) => {
                if in_body && skip_depth == 0 && !block_stack.is_empty() {
                    text_buf.push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(Event::CData(ref e)) => {
                if in_body && skip_depth == 0 && !block_stack.is_empty() {
                    text_buf.push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(Event::GeneralRef(ref e)) => {
                if in_body && skip_depth == 0 && !block_stack.is_empty() {
                    if let Some(resolved) = resolve_entity(&String::from_utf8_lossy(e.as_ref())) {
                        text_buf.push_str(&resolved);
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                if name == "body" {
                    if let Some(&kind) = block_stack.last() {
                        flush_block(&mut builder, &mut text_buf, kind, &mut extracted_title);
                    }
                    block_stack.clear();
                    in_body = false;
                } else if name == "script" || name == "style" {
                    skip_depth = skip_depth.saturating_sub(1);
                } else if in_body && skip_depth == 0 {
                    if let Some(kind) = xhtml_block_kind(&name) {
                        if let Some(popped) = block_stack.pop() {
                            flush_block(&mut builder, &mut text_buf, popped, &mut extracted_title);
                        } else {
                            flush_block(&mut builder, &mut text_buf, kind, &mut extracted_title);
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => {
                // Stop gracefully on malformed XHTML tail while keeping already-parsed blocks.
                break;
            }
            _ => {}
        }
        buf.clear();
    }

    (extracted_title, builder)
}

fn xhtml_block_kind(tag: &str) -> Option<TextBlockKind> {
    match tag {
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Some(TextBlockKind::Heading),
        "p" => Some(TextBlockKind::Paragraph),
        "blockquote" => Some(TextBlockKind::Quote),
        "li" => Some(TextBlockKind::ListItem),
        "pre" => Some(TextBlockKind::Code),
        "figcaption" => Some(TextBlockKind::ImageCaption),
        _ => None,
    }
}

fn parse_nav_toc(
    xml: &str,
    nav_dir: &str,
    href_to_chapter: &HashMap<String, usize>,
) -> Vec<TocEntry> {
    let mut reader = Reader::from_str(xml);
    let mut toc = Vec::new();
    let mut in_toc_nav = false;
    let mut current_href: Option<String> = None;
    let mut label = String::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                if name == "nav" {
                    let typ = attr_val(e, "type").unwrap_or_default();
                    if typ.eq_ignore_ascii_case("toc") || typ.is_empty() {
                        in_toc_nav = true;
                    }
                } else if in_toc_nav && name == "a" {
                    current_href = attr_val(e, "href");
                    label.clear();
                }
            }
            Ok(Event::Text(ref e)) => {
                if current_href.is_some() {
                    label.push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(Event::GeneralRef(ref e)) => {
                if current_href.is_some() {
                    if let Some(resolved) = resolve_entity(&String::from_utf8_lossy(e.as_ref())) {
                        label.push_str(&resolved);
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                if name == "nav" {
                    in_toc_nav = false;
                } else if in_toc_nav && name == "a" {
                    if let Some(raw_href) = current_href.take() {
                        let resolved = join_epub_href(nav_dir, &raw_href);
                        if let Some(&chapter_index) = href_to_chapter.get(&resolved) {
                            let title = label.trim().to_string();
                            if !title.is_empty() {
                                toc.push(TocEntry {
                                    title,
                                    chapter_index,
                                    href: Some(resolved),
                                });
                            }
                        }
                    }
                    label.clear();
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    toc
}

fn parse_ncx_toc(
    xml: &str,
    ncx_dir: &str,
    href_to_chapter: &HashMap<String, usize>,
) -> Vec<TocEntry> {
    let mut reader = Reader::from_str(xml);
    let mut toc = Vec::new();
    let mut in_text = false;
    let mut current_label = String::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                if name == "text" {
                    in_text = true;
                    current_label.clear();
                } else if name == "content" {
                    push_ncx_content(e, ncx_dir, &current_label, href_to_chapter, &mut toc);
                }
            }
            Ok(Event::Empty(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                if name == "content" {
                    push_ncx_content(e, ncx_dir, &current_label, href_to_chapter, &mut toc);
                }
            }
            Ok(Event::Text(ref e)) => {
                if in_text {
                    current_label.push_str(&String::from_utf8_lossy(e.as_ref()));
                }
            }
            Ok(Event::GeneralRef(ref e)) => {
                if in_text {
                    if let Some(resolved) = resolve_entity(&String::from_utf8_lossy(e.as_ref())) {
                        current_label.push_str(&resolved);
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                if name == "text" {
                    in_text = false;
                } else if name == "navpoint" {
                    current_label.clear();
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    toc
}

fn push_ncx_content(
    e: &quick_xml::events::BytesStart<'_>,
    ncx_dir: &str,
    label: &str,
    href_to_chapter: &HashMap<String, usize>,
    toc: &mut Vec<TocEntry>,
) {
    let Some(src) = attr_val(e, "src") else {
        return;
    };
    let resolved = join_epub_href(ncx_dir, &src);
    if let Some(&chapter_index) = href_to_chapter.get(&resolved) {
        let title = label.trim().to_string();
        if !title.is_empty() {
            toc.push(TocEntry {
                title,
                chapter_index,
                href: Some(resolved),
            });
        }
    }
}
