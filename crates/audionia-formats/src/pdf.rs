use std::fs;
use std::path::Path;

use audionia_domain::{Chapter, EditionId, MediaFormat, TextBlock, TextBlockKind};
use encoding_rs::UTF_16BE;
use lopdf::{Document, Object};

use crate::text::ChapterBuilder;
use crate::{EbookParser, ExtractedMetadata, FormatError, ParsedEbook, ReaderDocument, TocEntry};

const MAX_PDF_BYTES: u64 = 256 * 1024 * 1024;
const SCANNED_AVG_CHARS_THRESHOLD: usize = 20;

#[derive(Debug, Default, Clone, Copy)]
pub struct PdfParser;

impl PdfParser {
    pub fn parse_reader_document(
        &self,
        path: &Path,
        edition_id: EditionId,
    ) -> Result<ReaderDocument, FormatError> {
        let meta = fs::metadata(path)?;
        if meta.len() > MAX_PDF_BYTES {
            return Err(FormatError::Parse(format!(
                "PDF file exceeds {} MB limit",
                MAX_PDF_BYTES / (1024 * 1024)
            )));
        }

        let doc = Document::load(path)
            .map_err(|e| FormatError::Parse(format!("invalid PDF file: {e}")))?;

        let mut metadata = extract_pdf_metadata(&doc);
        let pages = doc.get_pages();
        let page_count = pages.len() as u32;
        metadata.page_count = Some(page_count);

        let mut chapters: Vec<Chapter> = Vec::new();
        let mut text_blocks: Vec<TextBlock> = Vec::new();
        let mut toc: Vec<TocEntry> = Vec::new();
        let mut total_non_ws_chars: usize = 0;

        for (idx, (&page_num, _)) in pages.iter().enumerate() {
            let raw_text = doc.extract_text(&[page_num]).unwrap_or_default();
            let non_ws = raw_text.chars().filter(|c| !c.is_whitespace()).count();
            total_non_ws_chars = total_non_ws_chars.saturating_add(non_ws);

            let normalized_page = raw_text.replace("\r\n", "\n").replace('\r', "\n");
            let mut builder = ChapterBuilder::new(
                edition_id,
                idx as i32,
                format!("Page {page_num}"),
                None,
                Some(page_num),
            );

            // Split on blank lines first; if the whole page is single-newline separated lines,
            // keep paragraphs grouped neatly.
            let mut para_buf: Vec<&str> = Vec::new();
            for line in normalized_page.split('\n') {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    if !para_buf.is_empty() {
                        builder.push_block(TextBlockKind::Paragraph, &para_buf.join(" "));
                        para_buf.clear();
                    }
                } else {
                    para_buf.push(trimmed);
                }
            }
            if !para_buf.is_empty() {
                builder.push_block(TextBlockKind::Paragraph, &para_buf.join(" "));
            }

            if !builder.is_empty() {
                let ch_idx = chapters.len();
                let title = builder.title.clone();
                let (ch, blocks) = builder.finish();
                toc.push(TocEntry {
                    title,
                    chapter_index: ch_idx,
                    href: None,
                });
                chapters.push(ch);
                text_blocks.extend(blocks);
            }
        }

        let is_scanned_pdf = page_count > 0
            && (total_non_ws_chars as f64 / page_count as f64)
                < (SCANNED_AVG_CHARS_THRESHOLD as f64);

        Ok(ReaderDocument {
            format: MediaFormat::Pdf,
            metadata,
            chapters,
            text_blocks,
            images: Vec::new(),
            toc,
            is_scanned_pdf,
        })
    }
}

impl EbookParser for PdfParser {
    fn supported_format(&self) -> MediaFormat {
        MediaFormat::Pdf
    }

    fn parse_file(&self, path: &Path) -> Result<ParsedEbook, FormatError> {
        let doc = self.parse_reader_document(path, EditionId::new())?;
        Ok(doc.into())
    }
}

fn extract_pdf_metadata(doc: &Document) -> ExtractedMetadata {
    let mut metadata = ExtractedMetadata::default();
    let Ok(info_obj) = doc.trailer.get(b"Info") else {
        return metadata;
    };
    let Ok(info_dict) = doc.dereference(info_obj).and_then(|(_, obj)| obj.as_dict()) else {
        return metadata;
    };

    metadata.title = get_info_string(doc, info_dict, b"Title");
    if let Some(author_str) = get_info_string(doc, info_dict, b"Author") {
        for part in author_str.split(&[',', ';'][..]) {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                metadata.authors.push(trimmed.to_string());
            }
        }
    }
    metadata.description = get_info_string(doc, info_dict, b"Subject");
    if let Some(date_str) = get_info_string(doc, info_dict, b"CreationDate") {
        metadata.published_year = parse_pdf_year(&date_str);
    }

    metadata
}

fn get_info_string(doc: &Document, dict: &lopdf::Dictionary, key: &[u8]) -> Option<String> {
    let obj = dict.get(key).ok()?;
    let resolved = doc.dereference(obj).map(|(_, o)| o).unwrap_or(obj);
    let bytes = match resolved {
        Object::String(ref b, _) => b.as_slice(),
        _ => return None,
    };
    let decoded = if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        UTF_16BE.decode(rest).0.into_owned()
    } else if let Ok(s) = std::str::from_utf8(bytes) {
        s.to_string()
    } else {
        bytes.iter().map(|&b| b as char).collect()
    };
    let trimmed = decoded.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn parse_pdf_year(raw: &str) -> Option<i32> {
    let s = raw.trim().strip_prefix("D:").unwrap_or(raw.trim());
    if s.len() >= 4 && s.as_bytes()[..4].iter().all(|b| b.is_ascii_digit()) {
        s[..4].parse::<i32>().ok()
    } else {
        None
    }
}
