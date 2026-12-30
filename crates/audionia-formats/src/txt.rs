use std::fs;
use std::path::Path;

use audionia_domain::{Chapter, EditionId, MediaFormat, TextBlock, TextBlockKind};

use crate::text::{decode_text_bytes, ChapterBuilder};
use crate::{EbookParser, ExtractedMetadata, FormatError, ParsedEbook, ReaderDocument, TocEntry};

const MAX_TXT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Default, Clone, Copy)]
pub struct TxtParser;

impl TxtParser {
    pub fn parse_reader_document(
        &self,
        path: &Path,
        edition_id: EditionId,
    ) -> Result<ReaderDocument, FormatError> {
        let meta = fs::metadata(path)?;
        if meta.len() > MAX_TXT_BYTES {
            return Err(FormatError::Parse(format!(
                "TXT file exceeds {} MB limit",
                MAX_TXT_BYTES / (1024 * 1024)
            )));
        }

        let bytes = fs::read(path)?;
        let (decoded, _encoding) = decode_text_bytes(&bytes);
        let fallback_title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        Ok(parse_txt_str(&decoded, edition_id, fallback_title))
    }
}

impl EbookParser for TxtParser {
    fn supported_format(&self) -> MediaFormat {
        MediaFormat::Txt
    }

    fn parse_file(&self, path: &Path) -> Result<ParsedEbook, FormatError> {
        let doc = self.parse_reader_document(path, EditionId::new())?;
        Ok(doc.into())
    }
}

fn is_chapter_heading(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 120 {
        return false;
    }

    let lower = trimmed.to_lowercase();
    const PREFIXES: &[&str] = &[
        "chapter ",
        "chapter\t",
        "part ",
        "part\t",
        "prologue",
        "epilogue",
        "глава ",
        "глава\t",
        "часть ",
        "часть\t",
        "пролог",
        "эпилог",
    ];

    for prefix in PREFIXES {
        if lower.starts_with(prefix) {
            return true;
        }
        if lower == prefix.trim() {
            return true;
        }
    }

    // Standalone "Chapter"/"Part"/"Глава"/"Часть" followed by punctuation like ":" or ".".
    for word in ["chapter", "part", "глава", "часть"] {
        if let Some(rest) = lower.strip_prefix(word) {
            if rest.starts_with('.') || rest.starts_with(':') {
                return true;
            }
        }
    }

    false
}

pub(crate) fn parse_txt_str(
    text: &str,
    edition_id: EditionId,
    fallback_title: Option<String>,
) -> ReaderDocument {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");

    let mut chapters: Vec<Chapter> = Vec::new();
    let mut text_blocks: Vec<TextBlock> = Vec::new();
    let mut toc: Vec<TocEntry> = Vec::new();

    let mut current: Option<ChapterBuilder> = None;
    let mut para_buf: Vec<&str> = Vec::new();

    let flush_para =
        |builder: &mut Option<ChapterBuilder>, para_buf: &mut Vec<&str>, chapters_len: usize| {
            if para_buf.is_empty() {
                return;
            }
            let paragraph = para_buf.join(" ");
            para_buf.clear();
            if paragraph.trim().is_empty() {
                return;
            }
            let b = builder.get_or_insert_with(|| {
                let title = fallback_title
                    .clone()
                    .unwrap_or_else(|| "Full Text".to_string());
                ChapterBuilder::new(edition_id, chapters_len as i32, title, None, None)
            });
            b.push_block(TextBlockKind::Paragraph, &paragraph);
        };

    for line in normalized.split('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            flush_para(&mut current, &mut para_buf, chapters.len());
            continue;
        }

        if is_chapter_heading(trimmed) {
            flush_para(&mut current, &mut para_buf, chapters.len());
            if let Some(prev) = current.take() {
                if !prev.is_empty() {
                    let idx = chapters.len();
                    let title = prev.title.clone();
                    let (ch, blocks) = prev.finish();
                    toc.push(TocEntry {
                        title,
                        chapter_index: idx,
                        href: None,
                    });
                    chapters.push(ch);
                    text_blocks.extend(blocks);
                }
            }
            let mut builder = ChapterBuilder::new(
                edition_id,
                chapters.len() as i32,
                trimmed.to_string(),
                None,
                None,
            );
            builder.push_block(TextBlockKind::Heading, trimmed);
            current = Some(builder);
        } else {
            para_buf.push(trimmed);
        }
    }

    flush_para(&mut current, &mut para_buf, chapters.len());
    if let Some(last) = current.take() {
        if !last.is_empty() {
            let idx = chapters.len();
            let title = last.title.clone();
            let (ch, blocks) = last.finish();
            toc.push(TocEntry {
                title,
                chapter_index: idx,
                href: None,
            });
            chapters.push(ch);
            text_blocks.extend(blocks);
        }
    }

    let metadata = ExtractedMetadata {
        title: fallback_title,
        ..ExtractedMetadata::default()
    };

    ReaderDocument {
        format: MediaFormat::Txt,
        metadata,
        chapters,
        text_blocks,
        images: Vec::new(),
        toc,
        is_scanned_pdf: false,
    }
}
