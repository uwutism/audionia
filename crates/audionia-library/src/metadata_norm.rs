use std::collections::HashSet;
use std::path::{Component, Path};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InferredPathMetadata {
    pub title: Option<String>,
    pub authors: Vec<String>,
    pub series_name: Option<String>,
    pub series_index: Option<String>,
}

/// Normalizes a title for alphabetical sorting and fuzzy comparison:
/// collapses whitespace, lowercases, and strips leading "the ", "a ", or "an ".
pub fn normalize_sort_title(title: &str) -> String {
    let collapsed = collapse_whitespace(title).to_lowercase();
    for prefix in ["the ", "a ", "an "] {
        if let Some(rest) = collapsed.strip_prefix(prefix) {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    collapsed
}

/// Splits a raw author metadata string on `;`, `&`, ` and `, and ` и `,
/// trimming whitespace, removing empty entries, and deduplicating case-insensitively.
pub fn split_author_names(raw: &str) -> Vec<String> {
    let mut parts = vec![raw.to_string()];

    // Split on single-character separators first.
    for sep in [';', '&'] {
        parts = parts
            .into_iter()
            .flat_map(|s| s.split(sep).map(ToString::to_string).collect::<Vec<_>>())
            .collect();
    }

    // Split on word conjunctions case-insensitively.
    for sep in [" and ", " и "] {
        parts = parts
            .into_iter()
            .flat_map(|s| split_case_insensitive(&s, sep))
            .collect();
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in parts {
        let cleaned = collapse_whitespace(&part);
        if cleaned.is_empty() {
            continue;
        }
        let key = cleaned.to_lowercase();
        if seen.insert(key) {
            out.push(cleaned);
        }
    }
    out
}

/// Produces a lowercase sort name for an author ("last, first" for multi-word names).
pub fn author_sort_name(name: &str) -> String {
    let cleaned = collapse_whitespace(name);
    if cleaned.is_empty() {
        return String::new();
    }
    if let Some((last, rest)) = cleaned.split_once(',') {
        let last = collapse_whitespace(last).to_lowercase();
        let rest = collapse_whitespace(rest).to_lowercase();
        if rest.is_empty() {
            return last;
        }
        return format!("{last}, {rest}");
    }

    let words: Vec<&str> = cleaned.split_whitespace().collect();
    if words.len() <= 1 {
        return cleaned.to_lowercase();
    }
    let last = words[words.len() - 1].to_lowercase();
    let first = words[..words.len() - 1].join(" ").to_lowercase();
    format!("{last}, {first}")
}

/// Normalizes a series name for grouping and sorting.
pub fn normalize_series_name(name: &str) -> String {
    let cleaned = collapse_whitespace(name)
        .trim_end_matches(|c: char| matches!(c, '#' | '-' | ':' | ','))
        .trim()
        .to_lowercase();
    for prefix in ["the ", "a ", "an "] {
        if let Some(rest) = cleaned.strip_prefix(prefix) {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
    }
    cleaned
}

/// Infers fallback Author, Title, and Series metadata from the relative file path
/// under a library root (e.g. `Author/Book.epub`, `Author/Series/Book.epub`,
/// or `Author/Book/Chapter 01.mp3`).
pub fn infer_metadata_from_path(root: &Path, file_path: &Path) -> InferredPathMetadata {
    let rel = file_path.strip_prefix(root).unwrap_or(file_path);
    let mut dirs = Vec::new();
    for comp in rel.parent().into_iter().flat_map(Path::components) {
        if let Component::Normal(part) = comp {
            let s = clean_path_segment(&part.to_string_lossy());
            if !s.is_empty() {
                dirs.push(s);
            }
        }
    }

    let stem = file_path
        .file_stem()
        .map(|s| clean_path_segment(&s.to_string_lossy()))
        .unwrap_or_default();

    let mut meta = InferredPathMetadata::default();
    let file_looks_like_track = is_track_filename(&stem);

    match (dirs.len(), file_looks_like_track) {
        (0, _) => {
            if !stem.is_empty() {
                meta.title = Some(stem);
            }
        }
        (1, true) => {
            meta.title = Some(dirs[0].clone());
        }
        (1, false) => {
            meta.authors = split_author_names(&dirs[0]);
            if !stem.is_empty() {
                meta.title = Some(stem);
            }
        }
        (2, true) => {
            meta.authors = split_author_names(&dirs[0]);
            meta.title = Some(dirs[1].clone());
        }
        (2, false) => {
            meta.authors = split_author_names(&dirs[0]);
            if !stem.is_empty() && normalize_sort_title(&dirs[1]) != normalize_sort_title(&stem) {
                meta.series_name = Some(dirs[1].clone());
            }
            if !stem.is_empty() {
                meta.title = Some(stem);
            }
        }
        (n @ 3.., true) => {
            meta.authors = split_author_names(&dirs[0]);
            meta.series_name = Some(dirs[n - 2].clone());
            meta.title = Some(dirs[n - 1].clone());
        }
        (n, false) => {
            meta.authors = split_author_names(&dirs[0]);
            meta.series_name = Some(dirs[n - 1].clone());
            if !stem.is_empty() {
                meta.title = Some(stem);
            }
        }
    }

    meta
}

pub(crate) fn collapse_whitespace(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clean_path_segment(raw: &str) -> String {
    collapse_whitespace(&raw.replace('_', " "))
}

fn is_track_filename(stem: &str) -> bool {
    let lower = stem.trim().to_lowercase();
    if lower.is_empty() {
        return false;
    }
    if lower
        .chars()
        .all(|c| c.is_ascii_digit() || c == '-' || c == ' ')
    {
        return true;
    }
    for prefix in [
        "chapter ",
        "chapter",
        "ch ",
        "ch.",
        "part ",
        "track ",
        "disc ",
        "disk ",
        "cd ",
        "глава ",
        "часть ",
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if rest
                .trim()
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
            {
                return true;
            }
        }
    }
    false
}

fn split_case_insensitive(input: &str, needle: &str) -> Vec<String> {
    let input_lower = input.to_lowercase();
    let needle_lower = needle.to_lowercase();
    if input_lower.len() != input.len() {
        // Safe char-based fallback for Unicode where lowercase changes byte length.
        let mut out = Vec::new();
        let needle_chars: Vec<char> = needle_lower.chars().collect();
        let orig_chars: Vec<char> = input.chars().collect();
        let lower_chars: Vec<char> = orig_chars.iter().flat_map(|c| c.to_lowercase()).collect();
        if lower_chars.len() != orig_chars.len() {
            return vec![input.to_string()];
        }
        let mut start = 0;
        let mut i = 0;
        while i + needle_chars.len() <= orig_chars.len() {
            if lower_chars[i..i + needle_chars.len()] == needle_chars[..] {
                out.push(orig_chars[start..i].iter().collect());
                i += needle_chars.len();
                start = i;
            } else {
                i += 1;
            }
        }
        out.push(orig_chars[start..].iter().collect());
        return out;
    }

    let mut out = Vec::new();
    let mut start = 0;
    while let Some(pos) = input_lower[start..].find(&needle_lower) {
        let abs = start + pos;
        out.push(input[start..abs].to_string());
        start = abs + needle_lower.len();
    }
    out.push(input[start..].to_string());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_titles_and_series() {
        assert_eq!(
            normalize_sort_title("The  Lord   of the Rings"),
            "lord of the rings"
        );
        assert_eq!(normalize_sort_title("A Game of Thrones"), "game of thrones");
        assert_eq!(
            normalize_sort_title("An Unexpected Journey"),
            "unexpected journey"
        );
        assert_eq!(normalize_sort_title("The"), "the");
        assert_eq!(
            normalize_series_name("The  Stormlight Archive #"),
            "stormlight archive"
        );
    }

    #[test]
    fn splits_and_sorts_authors() {
        assert_eq!(
            split_author_names(
                "Frank Herbert; Brian Herbert & Kevin J. Anderson and frank herbert"
            ),
            vec!["Frank Herbert", "Brian Herbert", "Kevin J. Anderson"]
        );
        assert_eq!(
            split_author_names("Аркадий Стругацкий и Борис Стругацкий"),
            vec!["Аркадий Стругацкий", "Борис Стругацкий"]
        );
        assert_eq!(author_sort_name("Frank Herbert"), "herbert, frank");
        assert_eq!(author_sort_name("Ursula K. Le Guin"), "guin, ursula k. le");
        assert_eq!(author_sort_name("Herbert, Frank"), "herbert, frank");
        assert_eq!(author_sort_name("Voltaire"), "voltaire");
    }

    #[test]
    fn infers_metadata_from_common_folder_layouts() {
        let root = Path::new("D:/Books");

        let m1 = infer_metadata_from_path(root, Path::new("D:/Books/Frank Herbert/Dune.epub"));
        assert_eq!(m1.authors, vec!["Frank Herbert"]);
        assert_eq!(m1.title.as_deref(), Some("Dune"));
        assert_eq!(m1.series_name, None);

        let m2 = infer_metadata_from_path(
            root,
            Path::new("D:/Books/Frank Herbert/Dune/Chapter 01.mp3"),
        );
        assert_eq!(m2.authors, vec!["Frank Herbert"]);
        assert_eq!(m2.title.as_deref(), Some("Dune"));

        let m3 = infer_metadata_from_path(
            root,
            Path::new("D:/Books/Frank Herbert/Dune Chronicles/Dune Messiah.fb2"),
        );
        assert_eq!(m3.authors, vec!["Frank Herbert"]);
        assert_eq!(m3.series_name.as_deref(), Some("Dune Chronicles"));
        assert_eq!(m3.title.as_deref(), Some("Dune Messiah"));

        let m4 = infer_metadata_from_path(root, Path::new("D:/Books/Frank Herbert/Dune/Dune.epub"));
        assert_eq!(m4.authors, vec!["Frank Herbert"]);
        assert_eq!(m4.series_name, None);
        assert_eq!(m4.title.as_deref(), Some("Dune"));
    }
}
