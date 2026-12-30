use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use chrono::Utc;

use audionia_db::Database;
use audionia_domain::{AuthorId, Edition, EditionId, SeriesId, Work, WorkAuthor, WorkId};

use crate::metadata_norm::{author_sort_name, normalize_series_name, normalize_sort_title};
use crate::LibraryError;

/// Minimum weighted confidence required for conservative automatic edition merging.
pub const AUTO_MERGE_THRESHOLD: f32 = 0.82;

/// Minimum weighted confidence to surface a manual match suggestion to the user.
pub const SUGGESTION_THRESHOLD: f32 = 0.50;

#[derive(Debug, Clone, PartialEq)]
pub enum MatchSignal {
    ExactIsbn {
        isbn: String,
        weight: f32,
    },
    TitleSimilarity {
        score: f32,
        weight: f32,
    },
    AuthorOverlap {
        score: f32,
        matched: Vec<String>,
        weight: f32,
    },
    SeriesMatch {
        series_name: String,
        series_index: Option<String>,
        weight: f32,
    },
    LanguageMatch {
        language: String,
        weight: f32,
    },
    SameDirectory {
        directory: String,
        weight: f32,
    },
}

#[derive(Debug, Clone, Default)]
pub struct MatchCandidate {
    pub title: String,
    pub authors: Vec<String>,
    pub series_name: Option<String>,
    pub series_index: Option<String>,
    pub language: Option<String>,
    pub isbn: Option<String>,
    pub directory: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct MatchEvaluation {
    pub score: f32,
    pub should_auto_merge: bool,
    pub signals: Vec<MatchSignal>,
    pub authors_conflict: bool,
}

#[derive(Debug, Clone)]
pub struct MatchSuggestion {
    pub edition_id: EditionId,
    pub current_work_id: WorkId,
    pub candidate_work_id: WorkId,
    pub score: f32,
    pub signals: Vec<MatchSignal>,
    pub auto_merge_eligible: bool,
}

#[derive(Debug, Clone, Default)]
pub struct EditionMatcher;

impl EditionMatcher {
    pub fn new() -> Self {
        Self
    }

    /// Evaluates whether two metadata candidates represent the same intellectual `Work`.
    /// Conservative rule: NEVER auto-merge unrelated works based only on similar titles
    /// when authors conflict or are absent without strong ISBN corroboration.
    pub fn evaluate(&self, a: &MatchCandidate, b: &MatchCandidate) -> MatchEvaluation {
        let mut score = 0.0f32;
        let mut signals = Vec::new();

        // 1. Exact ISBN match (strongest identifier signal).
        let isbn_a = a.isbn.as_deref().and_then(normalize_isbn);
        let isbn_b = b.isbn.as_deref().and_then(normalize_isbn);
        let has_exact_isbn = match (&isbn_a, &isbn_b) {
            (Some(ia), Some(ib)) if ia == ib => {
                let w = 0.70;
                score += w;
                signals.push(MatchSignal::ExactIsbn {
                    isbn: ia.clone(),
                    weight: w,
                });
                true
            }
            _ => false,
        };

        // 2. Normalized title similarity (token Jaccard + normalized Levenshtein).
        let title_a = normalize_sort_title(&a.title);
        let title_b = normalize_sort_title(&b.title);
        let title_sim = if !title_a.is_empty() && !title_b.is_empty() {
            let jaccard = token_jaccard(&title_a, &title_b);
            let lev = normalized_levenshtein(&title_a, &title_b);
            0.5 * jaccard + 0.5 * lev
        } else {
            0.0
        };
        if title_sim > 0.0 {
            let w = 0.45 * title_sim;
            score += w;
            signals.push(MatchSignal::TitleSimilarity {
                score: title_sim,
                weight: w,
            });
        }

        // 3. Author overlap.
        let authors_a = normalized_author_set(&a.authors);
        let authors_b = normalized_author_set(&b.authors);
        let both_have_authors = !authors_a.is_empty() && !authors_b.is_empty();
        let (author_overlap, matched_authors) = if both_have_authors {
            let matched: Vec<String> = authors_a.intersection(&authors_b).cloned().collect();
            let union_len = authors_a.union(&authors_b).count();
            let overlap = if union_len == 0 {
                0.0
            } else {
                matched.len() as f32 / union_len as f32
            };
            (overlap, matched)
        } else {
            (0.0, Vec::new())
        };
        if author_overlap > 0.0 {
            let w = 0.40 * author_overlap;
            score += w;
            signals.push(MatchSignal::AuthorOverlap {
                score: author_overlap,
                matched: matched_authors,
                weight: w,
            });
        }
        let authors_conflict = both_have_authors && author_overlap == 0.0;

        // 4. Series + index match.
        if let (Some(sa), Some(sb)) = (&a.series_name, &b.series_name) {
            let nsa = normalize_series_name(sa);
            let nsb = normalize_series_name(sb);
            if !nsa.is_empty() && nsa == nsb {
                let index_match = match (&a.series_index, &b.series_index) {
                    (Some(ia), Some(ib)) => ia.trim() == ib.trim() && !ia.trim().is_empty(),
                    _ => false,
                };
                let w = if index_match { 0.15 } else { 0.05 };
                score += w;
                signals.push(MatchSignal::SeriesMatch {
                    series_name: sa.clone(),
                    series_index: if index_match {
                        a.series_index.clone()
                    } else {
                        None
                    },
                    weight: w,
                });
            }
        }

        // 5. Language match.
        if let (Some(la), Some(lb)) = (&a.language, &b.language) {
            let pa = primary_lang(la);
            let pb = primary_lang(lb);
            if !pa.is_empty() && pa == pb {
                let w = 0.05;
                score += w;
                signals.push(MatchSignal::LanguageMatch {
                    language: pa.to_string(),
                    weight: w,
                });
            }
        }

        // 6. Same-directory proximity.
        let has_same_directory = match (&a.directory, &b.directory) {
            (Some(da), Some(db)) if da == db => {
                let w = 0.15;
                score += w;
                signals.push(MatchSignal::SameDirectory {
                    directory: da.display().to_string(),
                    weight: w,
                });
                true
            }
            _ => false,
        };

        let clamped_score = score.clamp(0.0, 1.0);

        let should_auto_merge = if clamped_score < AUTO_MERGE_THRESHOLD {
            false
        } else if has_exact_isbn {
            true
        } else if authors_conflict {
            false
        } else if !both_have_authors {
            has_same_directory && title_sim >= 0.90
        } else {
            author_overlap > 0.0 && title_sim >= 0.75
        };

        MatchEvaluation {
            score: clamped_score,
            should_auto_merge,
            signals,
            authors_conflict,
        }
    }
}

/// Scans all indexed works and editions in the database and returns ranked cross-work
/// match suggestions for user review.
pub async fn suggest_edition_matches(db: &Database) -> Result<Vec<MatchSuggestion>, LibraryError> {
    let matcher = EditionMatcher::new();
    let works = db.list_works().await?;
    let series_map: HashMap<SeriesId, String> = db
        .list_series()
        .await?
        .into_iter()
        .map(|s| (s.id, s.name))
        .collect();

    struct WorkProfile {
        work: Work,
        candidate: MatchCandidate,
        editions: Vec<Edition>,
    }

    let mut profiles = Vec::with_capacity(works.len());
    for work in works {
        let authors = db
            .list_authors_for_work(work.id)
            .await?
            .into_iter()
            .map(|(a, _)| a.name)
            .collect::<Vec<_>>();
        let editions = db.list_editions_for_work(work.id).await?;
        let mut isbn = None;
        let mut directory = None;
        for ed in &editions {
            if isbn.is_none() && ed.isbn.is_some() {
                isbn = ed.isbn.clone();
            }
            if directory.is_none() {
                let assets = db.list_media_assets_for_edition(ed.id).await?;
                if let Some(first) = assets.first() {
                    directory = Path::new(&first.file_path).parent().map(Path::to_path_buf);
                }
            }
        }
        let series_name = work.series_id.and_then(|sid| series_map.get(&sid).cloned());
        let candidate = MatchCandidate {
            title: work.title.clone(),
            authors,
            series_name,
            series_index: work.series_index.clone(),
            language: work.language.clone(),
            isbn,
            directory,
        };
        profiles.push(WorkProfile {
            work,
            candidate,
            editions,
        });
    }

    let mut suggestions = Vec::new();
    for i in 0..profiles.len() {
        for j in (i + 1)..profiles.len() {
            let eval = matcher.evaluate(&profiles[i].candidate, &profiles[j].candidate);
            if eval.score >= SUGGESTION_THRESHOLD {
                for ed in &profiles[j].editions {
                    suggestions.push(MatchSuggestion {
                        edition_id: ed.id,
                        current_work_id: profiles[j].work.id,
                        candidate_work_id: profiles[i].work.id,
                        score: eval.score,
                        signals: eval.signals.clone(),
                        auto_merge_eligible: eval.should_auto_merge,
                    });
                }
            }
        }
    }

    suggestions.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(suggestions)
}

/// Manually links an existing `Edition` to another `Work`.
pub async fn link_edition_to_work(
    db: &Database,
    edition_id: EditionId,
    target_work_id: WorkId,
) -> Result<(), LibraryError> {
    if db.get_work_by_id(target_work_id).await?.is_none() {
        return Err(LibraryError::EntityNotFound(format!(
            "work {target_work_id}"
        )));
    }
    let mut edition = find_edition_by_id(db, edition_id)
        .await?
        .ok_or_else(|| LibraryError::EntityNotFound(format!("edition {edition_id}")))?;
    edition.work_id = target_work_id;
    edition.updated_at = Utc::now();
    db.upsert_edition(&edition).await?;
    db.migrate_edition_progress_and_bookmarks(edition.id, target_work_id)
        .await?;
    Ok(())
}

/// Detaches an `Edition` from its current `Work` and places it under a newly created `Work`,
/// preserving title, language, author links, and cover path.
/// Refuses to unlink the sole remaining edition of a work to prevent empty ghost works.
pub async fn unlink_edition_to_new_work(
    db: &Database,
    edition_id: EditionId,
) -> Result<Work, LibraryError> {
    let mut edition = find_edition_by_id(db, edition_id)
        .await?
        .ok_or_else(|| LibraryError::EntityNotFound(format!("edition {edition_id}")))?;
    let old_work = db
        .get_work_by_id(edition.work_id)
        .await?
        .ok_or_else(|| LibraryError::EntityNotFound(format!("work {}", edition.work_id)))?;
    let old_editions = db.list_editions_for_work(old_work.id).await?;
    if old_editions.len() <= 1 {
        return Err(LibraryError::Format(
            "cannot unlink the only edition of a work".into(),
        ));
    }
    let old_authors: Vec<(AuthorId, audionia_domain::AuthorRole)> = db
        .list_authors_for_work(old_work.id)
        .await?
        .into_iter()
        .map(|(a, role)| (a.id, role))
        .collect();

    let now = Utc::now();
    let new_work = Work {
        id: WorkId::new(),
        title: edition.title.clone(),
        sort_title: normalize_sort_title(&edition.title),
        original_title: None,
        language: edition.language.clone().or(old_work.language),
        description: None,
        published_year: old_work.published_year,
        series_id: None,
        series_index: None,
        cover_cache_path: old_work.cover_cache_path,
        is_favorite: false,
        created_at: now,
        updated_at: now,
    };

    db.upsert_work(&new_work).await?;
    for (idx, (author_id, role)) in old_authors.into_iter().enumerate() {
        db.link_work_author(&WorkAuthor {
            work_id: new_work.id,
            author_id,
            role,
            position: idx as i32,
        })
        .await?;
    }

    edition.work_id = new_work.id;
    edition.updated_at = now;
    db.upsert_edition(&edition).await?;
    db.migrate_edition_progress_and_bookmarks(edition.id, new_work.id)
        .await?;
    Ok(new_work)
}

async fn find_edition_by_id(
    db: &Database,
    edition_id: EditionId,
) -> Result<Option<Edition>, LibraryError> {
    let works = db.list_works().await?;
    for work in works {
        let editions = db.list_editions_for_work(work.id).await?;
        if let Some(found) = editions.into_iter().find(|e| e.id == edition_id) {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn normalize_isbn(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'X' || *c == 'x')
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if cleaned.len() == 10 || cleaned.len() == 13 {
        Some(cleaned)
    } else {
        None
    }
}

fn primary_lang(raw: &str) -> String {
    raw.trim()
        .to_lowercase()
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_string()
}

fn normalized_author_set(authors: &[String]) -> HashSet<String> {
    authors
        .iter()
        .map(|a| author_sort_name(a))
        .filter(|s| !s.is_empty())
        .collect()
}

fn token_jaccard(a: &str, b: &str) -> f32 {
    let ta: HashSet<String> = tokenize(a);
    let tb: HashSet<String> = tokenize(b);
    if ta.is_empty() && tb.is_empty() {
        return 1.0;
    }
    if ta.is_empty() || tb.is_empty() {
        return 0.0;
    }
    let inter = ta.intersection(&tb).count() as f32;
    let union = ta.union(&tb).count() as f32;
    inter / union
}

fn tokenize(input: &str) -> HashSet<String> {
    input
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_lowercase())
        .collect()
}

fn normalized_levenshtein(a: &str, b: &str) -> f32 {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let max_len = ac.len().max(bc.len());
    if max_len == 0 {
        return 1.0;
    }
    let dist = levenshtein_distance(&ac, &bc);
    1.0 - (dist as f32 / max_len as f32)
}

fn levenshtein_distance(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];

    for (i, ca) in a.iter().enumerate() {
        curr[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_same_author_and_title_but_blocks_conflicting_or_missing_authors() {
        let matcher = EditionMatcher::new();

        let a = MatchCandidate {
            title: "The Dune".into(),
            authors: vec!["Frank Herbert".into()],
            ..Default::default()
        };
        let b = MatchCandidate {
            title: "Dune".into(),
            authors: vec!["Herbert, Frank".into()],
            ..Default::default()
        };
        let same_eval = matcher.evaluate(&a, &b);
        assert!(same_eval.score >= AUTO_MERGE_THRESHOLD);
        assert!(same_eval.should_auto_merge);
        assert!(!same_eval.authors_conflict);

        let diff_author = MatchCandidate {
            title: "Dune".into(),
            authors: vec!["Completely Different Author".into()],
            ..Default::default()
        };
        let conflict_eval = matcher.evaluate(&a, &diff_author);
        assert!(conflict_eval.authors_conflict);
        assert!(!conflict_eval.should_auto_merge);

        let no_author_1 = MatchCandidate {
            title: "Unknown Tale".into(),
            ..Default::default()
        };
        let no_author_2 = MatchCandidate {
            title: "Unknown Tale".into(),
            ..Default::default()
        };
        let no_author_eval = matcher.evaluate(&no_author_1, &no_author_2);
        assert!(!no_author_eval.should_auto_merge);
    }

    #[test]
    fn merges_on_exact_isbn_match() {
        let matcher = EditionMatcher::new();
        let a = MatchCandidate {
            title: "Dune (Annotated)".into(),
            isbn: Some("978-0-441-17271-9".into()),
            ..Default::default()
        };
        let b = MatchCandidate {
            title: "Dune".into(),
            isbn: Some("9780441172719".into()),
            ..Default::default()
        };
        let eval = matcher.evaluate(&a, &b);
        assert!(eval.score >= AUTO_MERGE_THRESHOLD);
        assert!(eval.should_auto_merge);
    }
}
