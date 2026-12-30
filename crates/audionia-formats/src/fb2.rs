use std::fs;
use std::path::Path;

use audionia_domain::{Chapter, EditionId, MediaFormat, TextBlock, TextBlockKind};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use quick_xml::events::Event;
use quick_xml::Reader;

use crate::text::{decode_with_label, resolve_entity, sniff_xml_encoding, ChapterBuilder};
use crate::{
    EbookParser, EmbeddedImage, ExtractedMetadata, FormatError, ParsedEbook, ReaderDocument,
    TocEntry,
};

const MAX_FB2_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BINARY_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Default, Clone, Copy)]
pub struct Fb2Parser;

impl Fb2Parser {
    pub fn parse_reader_document(
        &self,
        path: &Path,
        edition_id: EditionId,
    ) -> Result<ReaderDocument, FormatError> {
        let meta = fs::metadata(path)?;
        if meta.len() > MAX_FB2_BYTES {
            return Err(FormatError::Parse(format!(
                "FB2 file exceeds {} MB limit",
                MAX_FB2_BYTES / (1024 * 1024)
            )));
        }

        let bytes = fs::read(path)?;
        let declared_enc = sniff_xml_encoding(&bytes);
        let (xml, _encoding) = decode_with_label(&bytes, declared_enc.as_deref());
        parse_fb2_str(&xml, edition_id)
    }
}

impl EbookParser for Fb2Parser {
    fn supported_format(&self) -> MediaFormat {
        MediaFormat::Fb2
    }

    fn parse_file(&self, path: &Path) -> Result<ParsedEbook, FormatError> {
        let doc = self.parse_reader_document(path, EditionId::new())?;
        Ok(doc.into())
    }
}

#[derive(Default)]
struct AuthorBuf {
    first: String,
    middle: String,
    last: String,
    nickname: String,
}

impl AuthorBuf {
    fn into_name(self) -> Option<String> {
        let parts: Vec<&str> = [self.first.trim(), self.middle.trim(), self.last.trim()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        if !parts.is_empty() {
            Some(parts.join(" "))
        } else if !self.nickname.trim().is_empty() {
            Some(self.nickname.trim().to_string())
        } else {
            None
        }
    }
}

struct PendingBinary {
    id: String,
    content_type: String,
    data: String,
}

fn local_name_str(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).to_ascii_lowercase()
}

fn attr_val(e: &quick_xml::events::BytesStart<'_>, target_local: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        let key = local_name_str(attr.key.local_name().as_ref());
        if key == target_local {
            return Some(String::from_utf8_lossy(&attr.value).trim().to_string());
        }
    }
    None
}

fn parse_year(s: &str) -> Option<i32> {
    let trimmed = s.trim();
    if trimmed.len() >= 4 && trimmed.as_bytes()[..4].iter().all(|b| b.is_ascii_digit()) {
        trimmed[..4].parse::<i32>().ok()
    } else {
        None
    }
}

pub(crate) fn parse_fb2_str(
    xml: &str,
    edition_id: EditionId,
) -> Result<ReaderDocument, FormatError> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut metadata = ExtractedMetadata::default();
    let mut cover_href: Option<String> = None;
    let mut images: Vec<EmbeddedImage> = Vec::new();
    let mut chapters: Vec<Chapter> = Vec::new();
    let mut text_blocks: Vec<TextBlock> = Vec::new();
    let mut toc: Vec<TocEntry> = Vec::new();

    let mut seen_root = false;
    let mut in_title_info = false;
    let mut in_publish_info = false;
    let mut in_body = false;
    let mut body_is_notes = false;
    let mut in_section_depth: usize = 0;

    let mut in_title = false;
    let mut in_epigraph = false;
    let mut in_poem = false;
    let mut in_cite = false;
    let mut in_annotation = false;
    let mut in_author: Option<AuthorBuf> = None;
    let mut in_binary: Option<PendingBinary> = None;

    let mut tag_stack: Vec<String> = Vec::new();
    let mut text_buf = String::new();
    let mut title_lines: Vec<String> = Vec::new();
    let mut annotation_paras: Vec<String> = Vec::new();

    let mut current_chapter: Option<ChapterBuilder> = None;
    let mut chapter_counter: usize = 0;

    let flush_chapter = |current: &mut Option<ChapterBuilder>,
                         chapters: &mut Vec<Chapter>,
                         text_blocks: &mut Vec<TextBlock>,
                         toc: &mut Vec<TocEntry>| {
        if let Some(builder) = current.take() {
            if !builder.is_empty() {
                let idx = chapters.len();
                let title = builder.title.clone();
                let (ch, blocks) = builder.finish();
                toc.push(TocEntry {
                    title,
                    chapter_index: idx,
                    href: None,
                });
                chapters.push(ch);
                text_blocks.extend(blocks);
            }
        }
    };

    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                tag_stack.push(name.clone());

                match name.as_str() {
                    "fictionbook" => seen_root = true,
                    "title-info" => in_title_info = true,
                    "publish-info" => in_publish_info = true,
                    "author" if in_title_info => in_author = Some(AuthorBuf::default()),
                    "sequence" if in_title_info => {
                        if metadata.series_name.is_none() {
                            metadata.series_name = attr_val(e, "name").filter(|s| !s.is_empty());
                            metadata.series_index = attr_val(e, "number").filter(|s| !s.is_empty());
                        }
                    }
                    "date" if in_title_info => {
                        if metadata.published_year.is_none() {
                            if let Some(v) = attr_val(e, "value") {
                                metadata.published_year = parse_year(&v);
                            }
                        }
                        text_buf.clear();
                    }
                    "annotation" if in_title_info => {
                        in_annotation = true;
                        annotation_paras.clear();
                    }
                    "body" => {
                        in_body = true;
                        body_is_notes = attr_val(e, "name")
                            .map(|n| n.eq_ignore_ascii_case("notes"))
                            .unwrap_or(false);
                    }
                    "section" if in_body && !body_is_notes => {
                        if in_section_depth == 0
                            || current_chapter.as_ref().is_some_and(|b| !b.is_empty())
                        {
                            flush_chapter(
                                &mut current_chapter,
                                &mut chapters,
                                &mut text_blocks,
                                &mut toc,
                            );
                            chapter_counter += 1;
                            current_chapter = Some(ChapterBuilder::new(
                                edition_id,
                                chapters.len() as i32,
                                format!("Chapter {chapter_counter}"),
                                None,
                                None,
                            ));
                        }
                        in_section_depth += 1;
                    }
                    "title" if in_body && !body_is_notes => {
                        in_title = true;
                        title_lines.clear();
                    }
                    "epigraph" if in_body && !body_is_notes => in_epigraph = true,
                    "poem" if in_body && !body_is_notes => in_poem = true,
                    "cite" if in_body && !body_is_notes => in_cite = true,
                    "p" | "subtitle" | "v" | "text-author" | "book-title" | "lang"
                    | "publisher" | "isbn" | "first-name" | "middle-name" | "last-name"
                    | "nickname" => {
                        text_buf.clear();
                    }
                    "binary" => {
                        let id = attr_val(e, "id").unwrap_or_default();
                        let content_type = attr_val(e, "content-type")
                            .unwrap_or_else(|| "application/octet-stream".to_string());
                        in_binary = Some(PendingBinary {
                            id,
                            content_type,
                            data: String::new(),
                        });
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                match name.as_str() {
                    "sequence" if in_title_info => {
                        if metadata.series_name.is_none() {
                            metadata.series_name = attr_val(e, "name").filter(|s| !s.is_empty());
                            metadata.series_index = attr_val(e, "number").filter(|s| !s.is_empty());
                        }
                    }
                    "image" if in_title_info => {
                        if cover_href.is_none() && tag_stack.iter().any(|t| t == "coverpage") {
                            if let Some(href) = attr_val(e, "href") {
                                cover_href = Some(href.trim_start_matches('#').to_string());
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(ref e)) => {
                let chunk = String::from_utf8_lossy(e.as_ref());
                if let Some(bin) = in_binary.as_mut() {
                    // Guard raw base64 accumulation (~4/3 overhead + generous whitespace slack).
                    if bin.data.len() < (MAX_BINARY_BYTES * 2) {
                        bin.data.push_str(&chunk);
                    }
                } else {
                    text_buf.push_str(&chunk);
                }
            }
            Ok(Event::CData(ref e)) => {
                let chunk = String::from_utf8_lossy(e.as_ref());
                if let Some(bin) = in_binary.as_mut() {
                    if bin.data.len() < (MAX_BINARY_BYTES * 2) {
                        bin.data.push_str(&chunk);
                    }
                } else {
                    text_buf.push_str(&chunk);
                }
            }
            Ok(Event::GeneralRef(ref e)) => {
                let name = String::from_utf8_lossy(e.as_ref());
                if let Some(resolved) = resolve_entity(&name) {
                    text_buf.push_str(&resolved);
                }
            }
            Ok(Event::End(ref e)) => {
                let name = local_name_str(e.name().local_name().as_ref());
                tag_stack.pop();

                match name.as_str() {
                    "first-name" => {
                        if let Some(a) = in_author.as_mut() {
                            a.first = text_buf.trim().to_string();
                        }
                    }
                    "middle-name" => {
                        if let Some(a) = in_author.as_mut() {
                            a.middle = text_buf.trim().to_string();
                        }
                    }
                    "last-name" => {
                        if let Some(a) = in_author.as_mut() {
                            a.last = text_buf.trim().to_string();
                        }
                    }
                    "nickname" => {
                        if let Some(a) = in_author.as_mut() {
                            a.nickname = text_buf.trim().to_string();
                        }
                    }
                    "author" if in_title_info => {
                        if let Some(author) = in_author.take().and_then(|a| a.into_name()) {
                            metadata.authors.push(author);
                        }
                    }
                    "book-title" if in_title_info => {
                        let t = text_buf.trim();
                        if !t.is_empty() && metadata.title.is_none() {
                            metadata.title = Some(t.to_string());
                        }
                    }
                    "lang" if in_title_info => {
                        let l = text_buf.trim();
                        if !l.is_empty() && metadata.language.is_none() {
                            metadata.language = Some(l.to_string());
                        }
                    }
                    "date" if in_title_info => {
                        if metadata.published_year.is_none() {
                            metadata.published_year = parse_year(&text_buf);
                        }
                    }
                    "publisher" if in_publish_info => {
                        let p = text_buf.trim();
                        if !p.is_empty() && metadata.publisher.is_none() {
                            metadata.publisher = Some(p.to_string());
                        }
                    }
                    "isbn" if in_publish_info => {
                        let i = text_buf.trim();
                        if !i.is_empty() && metadata.isbn.is_none() {
                            metadata.isbn = Some(i.to_string());
                        }
                    }
                    "p" if in_annotation => {
                        let p = text_buf.trim();
                        if !p.is_empty() {
                            annotation_paras.push(p.to_string());
                        }
                        text_buf.clear();
                    }
                    "annotation" if in_title_info => {
                        in_annotation = false;
                        if metadata.description.is_none() && !annotation_paras.is_empty() {
                            metadata.description = Some(annotation_paras.join("\n"));
                        }
                    }
                    "title-info" => in_title_info = false,
                    "publish-info" => in_publish_info = false,
                    "p" | "subtitle" | "v" | "text-author" if in_body && !body_is_notes => {
                        let line = text_buf.trim();
                        if !line.is_empty() {
                            if in_title {
                                title_lines.push(line.to_string());
                            } else {
                                let builder = current_chapter.get_or_insert_with(|| {
                                    chapter_counter += 1;
                                    ChapterBuilder::new(
                                        edition_id,
                                        chapters.len() as i32,
                                        format!("Chapter {chapter_counter}"),
                                        None,
                                        None,
                                    )
                                });
                                let kind = if name == "subtitle" {
                                    TextBlockKind::Heading
                                } else if in_epigraph || in_poem || in_cite || name == "text-author"
                                {
                                    TextBlockKind::Quote
                                } else {
                                    TextBlockKind::Paragraph
                                };
                                builder.push_block(kind, line);
                            }
                        }
                        text_buf.clear();
                    }
                    "title" if in_body && !body_is_notes => {
                        in_title = false;
                        if !title_lines.is_empty() {
                            let heading = title_lines.join(" ");
                            if in_section_depth > 0 {
                                let builder = current_chapter.get_or_insert_with(|| {
                                    chapter_counter += 1;
                                    ChapterBuilder::new(
                                        edition_id,
                                        chapters.len() as i32,
                                        heading.clone(),
                                        None,
                                        None,
                                    )
                                });
                                if builder.is_empty() {
                                    builder.title = heading.clone();
                                }
                                builder.push_block(TextBlockKind::Heading, &heading);
                            }
                            title_lines.clear();
                        }
                    }
                    "epigraph" if in_body && !body_is_notes => in_epigraph = false,
                    "poem" if in_body && !body_is_notes => in_poem = false,
                    "cite" if in_body && !body_is_notes => in_cite = false,
                    "section" if in_body && !body_is_notes => {
                        in_section_depth = in_section_depth.saturating_sub(1);
                        if in_section_depth == 0 {
                            flush_chapter(
                                &mut current_chapter,
                                &mut chapters,
                                &mut text_blocks,
                                &mut toc,
                            );
                        }
                    }
                    "body" => {
                        flush_chapter(
                            &mut current_chapter,
                            &mut chapters,
                            &mut text_blocks,
                            &mut toc,
                        );
                        in_body = false;
                        body_is_notes = false;
                        in_section_depth = 0;
                    }
                    "binary" => {
                        if let Some(bin) = in_binary.take() {
                            let compact: Vec<u8> = bin
                                .data
                                .bytes()
                                .filter(|b| !b.is_ascii_whitespace())
                                .collect();
                            if !bin.id.is_empty() && !compact.is_empty() {
                                if let Ok(decoded) = BASE64.decode(&compact) {
                                    if decoded.len() <= MAX_BINARY_BYTES {
                                        images.push(EmbeddedImage {
                                            id: bin.id,
                                            mime_type: bin.content_type,
                                            data: decoded,
                                        });
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(FormatError::Parse(format!("FB2 XML error: {e}")));
            }
            _ => {}
        }
        buf.clear();
    }

    if !seen_root {
        return Err(FormatError::Parse(
            "not a valid FB2 file: missing <FictionBook> root element".to_string(),
        ));
    }

    flush_chapter(
        &mut current_chapter,
        &mut chapters,
        &mut text_blocks,
        &mut toc,
    );

    if let Some(ref cid) = cover_href {
        if let Some(img) = images.iter().find(|i| &i.id == cid) {
            metadata.cover_bytes = Some(img.data.clone());
            metadata.cover_mime = Some(img.mime_type.clone());
        }
    }

    Ok(ReaderDocument {
        format: MediaFormat::Fb2,
        metadata,
        chapters,
        text_blocks,
        images,
        toc,
        is_scanned_pdf: false,
    })
}
