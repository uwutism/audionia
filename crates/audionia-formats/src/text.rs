use audionia_domain::{Chapter, ChapterId, EditionId, TextBlock, TextBlockId, TextBlockKind};
use encoding_rs::{Encoding, KOI8_R, UTF_16BE, UTF_16LE, UTF_8, WINDOWS_1251, WINDOWS_1252};

pub fn normalize_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut first = true;
    for word in raw.split_whitespace() {
        if !first {
            out.push(' ');
        }
        out.push_str(word);
        first = false;
    }
    out
}

pub fn count_words(text: &str) -> u32 {
    text.split_whitespace().count() as u32
}

pub fn decode_with_label(bytes: &[u8], label: Option<&str>) -> (String, String) {
    if let Some(stripped) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let (cow, _, _) = UTF_8.decode(stripped);
        return (cow.into_owned(), "utf-8".to_string());
    }
    if let Some(stripped) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (cow, _, _) = UTF_16LE.decode(stripped);
        return (cow.into_owned(), "utf-16le".to_string());
    }
    if let Some(stripped) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (cow, _, _) = UTF_16BE.decode(stripped);
        return (cow.into_owned(), "utf-16be".to_string());
    }

    if let Some(raw_label) = label {
        if let Some(enc) = Encoding::for_label(raw_label.trim().as_bytes()) {
            let (cow, _, _) = enc.decode(bytes);
            return (cow.into_owned(), enc.name().to_ascii_lowercase());
        }
    }

    decode_text_bytes(bytes)
}

/// Decodes raw text bytes using BOM detection, UTF-8 validation, and a simple
/// Cyrillic heuristic falling back to Windows-1251 / KOI8-R / Windows-1252.
pub fn decode_text_bytes(bytes: &[u8]) -> (String, String) {
    if let Some(stripped) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        let (cow, _, _) = UTF_8.decode(stripped);
        return (cow.into_owned(), "utf-8".to_string());
    }
    if let Some(stripped) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let (cow, _, _) = UTF_16LE.decode(stripped);
        return (cow.into_owned(), "utf-16le".to_string());
    }
    if let Some(stripped) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let (cow, _, _) = UTF_16BE.decode(stripped);
        return (cow.into_owned(), "utf-16be".to_string());
    }

    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_string(), "utf-8".to_string());
    }

    // Without BOM, detect probable UTF-16 by counting NUL bytes in even/odd positions.
    if bytes.len() >= 4 && bytes.len() % 2 == 0 {
        let sample = &bytes[..bytes.len().min(512)];
        let even_nul = sample.iter().step_by(2).filter(|&&b| b == 0).count();
        let odd_nul = sample
            .iter()
            .skip(1)
            .step_by(2)
            .filter(|&&b| b == 0)
            .count();
        let pairs = sample.len() / 2;
        if odd_nul > pairs / 3 && even_nul < pairs / 10 {
            let (cow, _, _) = UTF_16LE.decode(bytes);
            return (cow.into_owned(), "utf-16le".to_string());
        }
        if even_nul > pairs / 3 && odd_nul < pairs / 10 {
            let (cow, _, _) = UTF_16BE.decode(bytes);
            return (cow.into_owned(), "utf-16be".to_string());
        }
    }

    // Score high bytes: if predominantly in 0xC0..=0xFF, assume Cyrillic (Windows-1251 vs KOI8-R).
    let high_count = bytes.iter().filter(|&&b| b >= 0x80).count();
    let cyr_range = bytes.iter().filter(|&&b| b >= 0xC0).count();
    if high_count > 0 && cyr_range * 10 >= high_count * 7 {
        let (win1251, _, _) = WINDOWS_1251.decode(bytes);
        let (koi8, _, _) = KOI8_R.decode(bytes);
        if lowercase_cyrillic_count(&koi8) > lowercase_cyrillic_count(&win1251) {
            return (koi8.into_owned(), "koi8-r".to_string());
        }
        return (win1251.into_owned(), "windows-1251".to_string());
    }

    let (cow, _, _) = WINDOWS_1252.decode(bytes);
    (cow.into_owned(), "windows-1252".to_string())
}

fn lowercase_cyrillic_count(s: &str) -> usize {
    s.chars()
        .filter(|&c| ('\u{0430}'..='\u{044F}').contains(&c) || c == 'ё')
        .count()
}

/// Sniffs the `encoding="..."` attribute from an XML declaration prefix if present.
pub fn sniff_xml_encoding(bytes: &[u8]) -> Option<String> {
    let head_len = bytes.len().min(256);
    let head = String::from_utf8_lossy(&bytes[..head_len]);
    let decl_start = head.find("<?xml")?;
    let decl_end = head[decl_start..].find("?>")? + decl_start;
    let decl = &head[decl_start..decl_end];
    let enc_idx = decl.to_ascii_lowercase().find("encoding")?;
    let rest = decl[enc_idx + "encoding".len()..].trim_start();
    let rest = rest.strip_prefix('=')?.trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let val_rest = &rest[1..];
    let end = val_rest.find(quote)?;
    Some(val_rest[..end].trim().to_string())
}

/// Resolves an XML/HTML entity name (without `&` and `;`) to its Unicode text.
pub fn resolve_entity(name: &str) -> Option<String> {
    if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
        let code = u32::from_str_radix(hex, 16).ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    if let Some(dec) = name.strip_prefix('#') {
        let code = dec.parse::<u32>().ok()?;
        return char::from_u32(code).map(|c| c.to_string());
    }
    let ch = match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{00A0}",
        "mdash" => "\u{2014}",
        "ndash" => "\u{2013}",
        "laquo" => "\u{00AB}",
        "raquo" => "\u{00BB}",
        "hellip" => "\u{2026}",
        "copy" => "\u{00A9}",
        "rsquo" => "\u{2019}",
        "lsquo" => "\u{2018}",
        "rdquo" => "\u{201D}",
        "ldquo" => "\u{201C}",
        _ => return None,
    };
    Some(ch.to_string())
}

/// Accumulates `TextBlock`s for a single chapter with exact Unicode-scalar character offsets.
/// Offsets align with the blocks joined by `"\n"`.
pub struct ChapterBuilder {
    pub chapter_id: ChapterId,
    pub edition_id: EditionId,
    pub chapter_index: i32,
    pub title: String,
    pub href: Option<String>,
    pub start_page: Option<u32>,
    pub blocks: Vec<TextBlock>,
    char_cursor: u32,
    word_count: u32,
}

impl ChapterBuilder {
    pub fn new(
        edition_id: EditionId,
        chapter_index: i32,
        title: String,
        href: Option<String>,
        start_page: Option<u32>,
    ) -> Self {
        Self {
            chapter_id: ChapterId::new(),
            edition_id,
            chapter_index,
            title,
            href,
            start_page,
            blocks: Vec::new(),
            char_cursor: 0,
            word_count: 0,
        }
    }

    pub fn push_block(&mut self, kind: TextBlockKind, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let normalized = normalize_text(trimmed);
        if normalized.is_empty() {
            return;
        }

        if !self.blocks.is_empty() {
            // Separator newline between blocks so char_start..char_end matches join("\n").
            self.char_cursor = self.char_cursor.saturating_add(1);
        }

        let char_len = trimmed.chars().count() as u32;
        let char_start = self.char_cursor;
        let char_end = char_start.saturating_add(char_len);
        self.char_cursor = char_end;
        self.word_count = self.word_count.saturating_add(count_words(trimmed));

        let block_index = self.blocks.len() as i32;
        self.blocks.push(TextBlock {
            id: TextBlockId::new(),
            chapter_id: self.chapter_id,
            block_index,
            kind,
            raw_text: trimmed.to_string(),
            normalized_text: normalized,
            char_start,
            char_end,
        });
    }

    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    pub fn finish(self) -> (Chapter, Vec<TextBlock>) {
        let chapter = Chapter {
            id: self.chapter_id,
            edition_id: self.edition_id,
            chapter_index: self.chapter_index,
            title: self.title,
            href: self.href,
            start_page: self.start_page,
            char_length: self.char_cursor,
            word_count: self.word_count,
        };
        (chapter, self.blocks)
    }
}
