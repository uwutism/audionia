/// Sentence span returned by [`split_sentences_with_offsets`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentenceSpan {
    pub text: String,
    pub normalized: String,
    pub char_start: u32,
    pub char_end: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    En,
    Ru,
}

fn is_ignored_char(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{FEFF}' | '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{2060}'
        )
}

fn detect_lang(text: &str, lang: Option<&str>) -> Lang {
    if let Some(raw) = lang {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.starts_with("ru") || lower == "rus" || lower == "russian" {
            return Lang::Ru;
        }
        if lower.starts_with("en") || lower == "eng" || lower == "english" {
            return Lang::En;
        }
    }
    if text.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c)) {
        Lang::Ru
    } else {
        Lang::En
    }
}

fn fold_char(ch: char) -> char {
    match ch {
        'ё' | 'Ё' => 'е',
        other => other,
    }
}

/// Normalizes ebook or ASR text for cross-representation matching (Latin + Cyrillic).
/// Folds case, collapses whitespace, maps Cyrillic `ё -> е`, and strips punctuation.
pub fn normalize_for_alignment(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = true;

    for ch in input.chars() {
        if is_ignored_char(ch) {
            continue;
        }
        if ch.is_alphanumeric() {
            for lc in fold_char(ch).to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }

    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Normalizes text for alignment with language-aware abbreviation expansion
/// and cardinal/year number-to-words conversion (`0..=9999`) for English and Russian.
pub fn normalize_for_alignment_with_lang(text: &str, lang: Option<&str>) -> String {
    let effective_lang = detect_lang(text, lang);

    // First pass: strip ignored chars, fold ё -> е, lowercase, keep letters/digits/dots/spaces.
    let mut stage = String::with_capacity(text.len());
    for ch in text.chars() {
        if is_ignored_char(ch) {
            continue;
        }
        if ch.is_alphanumeric() || ch == '.' {
            for lc in fold_char(ch).to_lowercase() {
                stage.push(lc);
            }
        } else {
            stage.push(' ');
        }
    }

    let raw_tokens: Vec<&str> = stage.split_whitespace().collect();
    let mut out_tokens: Vec<String> = Vec::with_capacity(raw_tokens.len());
    let mut i = 0;

    while i < raw_tokens.len() {
        let tok = raw_tokens[i];

        // Handle spaced Russian "т. д." -> "так далее"
        if effective_lang == Lang::Ru && tok == "т." && i + 1 < raw_tokens.len() {
            let next = raw_tokens[i + 1];
            if next == "д." || next == "д" {
                out_tokens.push("так".to_string());
                out_tokens.push("далее".to_string());
                i += 2;
                continue;
            }
        }

        // Check exact dotted abbreviation tokens (possibly with trailing dots from sentence end).
        let trimmed_dots = tok.trim_start_matches('.');
        if let Some(expanded) = expand_dotted_abbreviation(trimmed_dots, effective_lang) {
            for word in expanded.split_whitespace() {
                out_tokens.push(word.to_string());
            }
            i += 1;
            continue;
        }

        // Split remaining dots (e.g., "end.next" or "hello.") into subtokens and expand numbers.
        for part in tok.split('.') {
            if part.is_empty() {
                continue;
            }
            if part.chars().all(|c| c.is_ascii_digit()) {
                if let Ok(num) = part.parse::<u32>() {
                    if num <= 9999 {
                        let words = match effective_lang {
                            Lang::En => en_number_or_year_to_words(num),
                            Lang::Ru => ru_number_to_words(num),
                        };
                        for w in words.split_whitespace() {
                            out_tokens.push(w.to_string());
                        }
                        continue;
                    }
                }
            }
            out_tokens.push(part.to_string());
        }

        i += 1;
    }

    out_tokens.join(" ")
}

fn expand_dotted_abbreviation(tok: &str, lang: Lang) -> Option<&'static str> {
    match lang {
        Lang::En => match tok {
            "mr." => Some("mister"),
            "dr." => Some("doctor"),
            "mrs." => Some("missus"),
            "st." => Some("saint"),
            _ => None,
        },
        Lang::Ru => match tok {
            "г." => Some("год"),
            "ул." => Some("улица"),
            "т.д." => Some("так далее"),
            "др." => Some("другие"),
            _ => None,
        },
    }
}

fn en_ones(n: u32) -> &'static str {
    match n {
        0 => "zero",
        1 => "one",
        2 => "two",
        3 => "three",
        4 => "four",
        5 => "five",
        6 => "six",
        7 => "seven",
        8 => "eight",
        9 => "nine",
        10 => "ten",
        11 => "eleven",
        12 => "twelve",
        13 => "thirteen",
        14 => "fourteen",
        15 => "fifteen",
        16 => "sixteen",
        17 => "seventeen",
        18 => "eighteen",
        19 => "nineteen",
        _ => "",
    }
}

fn en_tens(t: u32) -> &'static str {
    match t {
        2 => "twenty",
        3 => "thirty",
        4 => "forty",
        5 => "fifty",
        6 => "sixty",
        7 => "seventy",
        8 => "eighty",
        9 => "ninety",
        _ => "",
    }
}

fn en_below_100(n: u32, out: &mut Vec<&'static str>) {
    if n < 20 {
        out.push(en_ones(n));
    } else {
        out.push(en_tens(n / 10));
        if n % 10 != 0 {
            out.push(en_ones(n % 10));
        }
    }
}

fn en_below_1000(n: u32, out: &mut Vec<&'static str>) {
    if n >= 100 {
        out.push(en_ones(n / 100));
        out.push("hundred");
        let rem = n % 100;
        if rem != 0 {
            en_below_100(rem, out);
        }
    } else {
        en_below_100(n, out);
    }
}

fn en_number_or_year_to_words(n: u32) -> String {
    let mut parts: Vec<&'static str> = Vec::new();
    // Common English year pronunciation for 1100..=1999 (e.g., 1984 -> "nineteen eighty four").
    if (1100..=1999).contains(&n) {
        let hi = n / 100;
        let lo = n % 100;
        en_below_100(hi, &mut parts);
        if lo == 0 {
            parts.push("hundred");
        } else if lo < 10 {
            parts.push("oh");
            parts.push(en_ones(lo));
        } else {
            en_below_100(lo, &mut parts);
        }
        return parts.join(" ");
    }

    if n >= 1000 {
        out_en_thousands(n, &mut parts);
    } else {
        en_below_1000(n, &mut parts);
    }
    parts.join(" ")
}

fn out_en_thousands(n: u32, parts: &mut Vec<&'static str>) {
    parts.push(en_ones(n / 1000));
    parts.push("thousand");
    let rem = n % 1000;
    if rem != 0 {
        en_below_1000(rem, parts);
    }
}

fn ru_ones_masc(n: u32) -> &'static str {
    match n {
        0 => "ноль",
        1 => "один",
        2 => "два",
        3 => "три",
        4 => "четыре",
        5 => "пять",
        6 => "шесть",
        7 => "семь",
        8 => "восемь",
        9 => "девять",
        10 => "десять",
        11 => "одиннадцать",
        12 => "двенадцать",
        13 => "тринадцать",
        14 => "четырнадцать",
        15 => "пятнадцать",
        16 => "шестнадцать",
        17 => "семнадцать",
        18 => "восемнадцать",
        19 => "девятнадцать",
        _ => "",
    }
}

fn ru_tens(t: u32) -> &'static str {
    match t {
        2 => "двадцать",
        3 => "тридцать",
        4 => "сорок",
        5 => "пятьдесят",
        6 => "шестьдесят",
        7 => "семьдесят",
        8 => "восемьдесят",
        9 => "девяносто",
        _ => "",
    }
}

fn ru_hundreds(h: u32) -> &'static str {
    match h {
        1 => "сто",
        2 => "двести",
        3 => "триста",
        4 => "четыреста",
        5 => "пятьсот",
        6 => "шестьсот",
        7 => "семьсот",
        8 => "восемьсот",
        9 => "девятьсот",
        _ => "",
    }
}

fn ru_number_to_words(n: u32) -> String {
    if n == 0 {
        return "ноль".to_string();
    }
    let mut parts: Vec<&'static str> = Vec::new();
    let th = n / 1000;
    let rem = n % 1000;

    if th > 0 {
        match th {
            1 => parts.push("тысяча"),
            2 => {
                parts.push("две");
                parts.push("тысячи");
            }
            3 => {
                parts.push("три");
                parts.push("тысячи");
            }
            4 => {
                parts.push("четыре");
                parts.push("тысячи");
            }
            5..=9 => {
                parts.push(ru_ones_masc(th));
                parts.push("тысяч");
            }
            _ => {}
        }
    }

    let h = rem / 100;
    let r2 = rem % 100;
    if h > 0 {
        parts.push(ru_hundreds(h));
    }
    if r2 > 0 {
        if r2 < 20 {
            parts.push(ru_ones_masc(r2));
        } else {
            parts.push(ru_tens(r2 / 10));
            if r2 % 10 != 0 {
                parts.push(ru_ones_masc(r2 % 10));
            }
        }
    }

    parts.join(" ")
}

/// Splits text into sentence spans while preserving character offsets in the original text.
pub fn split_sentences_with_offsets(text: &str) -> Vec<SentenceSpan> {
    let mut spans = Vec::new();
    let mut seg_start_byte = 0usize;
    let mut seg_start_char = 0u32;
    let mut current_char = 0u32;

    let chars: Vec<(usize, char)> = text.char_indices().collect();
    for (idx, &(byte_idx, ch)) in chars.iter().enumerate() {
        let next_char = current_char + 1;
        let is_terminator = matches!(ch, '.' | '!' | '?' | '…');
        let is_end = idx + 1 == chars.len();
        let followed_by_boundary = is_end
            || chars[idx + 1].1.is_whitespace()
            || matches!(chars[idx + 1].1, '"' | '\'' | '»' | ')' | ']');

        let skip_abbrev =
            ch == '.' && !is_end && is_non_breaking_abbreviation(&text[seg_start_byte..=byte_idx]);

        if (is_terminator && followed_by_boundary && !skip_abbrev) || is_end {
            let end_byte = if is_end { text.len() } else { chars[idx + 1].0 };
            let slice = &text[seg_start_byte..end_byte];
            let trimmed = slice.trim();
            if !trimmed.is_empty() {
                let leading_ws_chars = slice.len() - slice.trim_start().len();
                let leading_offset = slice[..leading_ws_chars].chars().count() as u32;
                let trimmed_chars = trimmed.chars().count() as u32;
                let char_start = seg_start_char + leading_offset;
                let char_end = char_start + trimmed_chars;
                spans.push(SentenceSpan {
                    text: trimmed.to_string(),
                    normalized: normalize_for_alignment(trimmed),
                    char_start,
                    char_end,
                });
            }
            seg_start_byte = if is_end {
                text.len()
            } else {
                byte_idx + ch.len_utf8()
            };
            seg_start_char = next_char;
        }
        current_char = next_char;
    }

    spans
}

fn is_non_breaking_abbreviation(slice_up_to_dot: &str) -> bool {
    let last_word = slice_up_to_dot
        .split_whitespace()
        .last()
        .unwrap_or("")
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    matches!(
        last_word.as_str(),
        "mr." | "mrs." | "dr." | "st." | "ул." | "т."
    )
}
