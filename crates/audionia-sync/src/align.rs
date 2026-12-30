use std::collections::HashMap;

use audionia_domain::{
    ChapterId, SyncGranularity, SyncMappingId, SyncSegment, SyncSegmentId, SyncSource,
};
use serde::{Deserialize, Serialize};

use crate::normalize::{normalize_for_alignment_with_lang, split_sentences_with_offsets};
use crate::SyncChapterInput;

/// A timestamped ASR transcript segment produced by an offline transcriber or fixture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub confidence: f32,
}

/// Summary quality metrics for a transcript-to-ebook alignment run.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AlignmentMetrics {
    pub total_sentences: usize,
    pub matched_sentences: usize,
    pub coverage_ratio: f32,
    pub mean_confidence: f32,
}

/// Result of aligning transcript segments against canonical chapter text.
#[derive(Debug, Clone)]
pub struct AlignmentOutput {
    pub segments: Vec<SyncSegment>,
    pub metrics: AlignmentMetrics,
}

struct BookSentence {
    chapter_id: ChapterId,
    char_start: u32,
    char_end: u32,
    normalized: String,
    token_start: usize,
    token_end: usize,
}

struct AsrToken {
    token: String,
    start_ms: u64,
    end_ms: u64,
    confidence: f32,
}

/// Aligns timestamped ASR transcript segments against canonical ebook sentences
/// across one or more chapters using monotonic n-gram anchoring followed by
/// bounded fuzzy token matching.
pub fn align_transcript_to_chapters(
    mapping_id: SyncMappingId,
    chapters: &[SyncChapterInput],
    transcript: &[TranscriptSegment],
    language: Option<&str>,
) -> AlignmentOutput {
    let mut sentences: Vec<BookSentence> = Vec::new();
    let mut book_tokens: Vec<String> = Vec::new();

    for chapter in chapters {
        let spans = split_sentences_with_offsets(&chapter.text);
        for span in spans {
            let norm = normalize_for_alignment_with_lang(&span.text, language);
            let toks: Vec<String> = norm.split_whitespace().map(str::to_string).collect();
            if toks.is_empty() {
                continue;
            }
            let token_start = book_tokens.len();
            book_tokens.extend(toks);
            let token_end = book_tokens.len();
            sentences.push(BookSentence {
                chapter_id: chapter.chapter_id,
                char_start: span.char_start,
                char_end: span.char_end,
                normalized: norm,
                token_start,
                token_end,
            });
        }
    }

    let total_sentences = sentences.len();
    if total_sentences == 0 || transcript.is_empty() {
        return AlignmentOutput {
            segments: Vec::new(),
            metrics: AlignmentMetrics {
                total_sentences,
                matched_sentences: 0,
                coverage_ratio: 0.0,
                mean_confidence: 0.0,
            },
        };
    }

    let mut asr_tokens: Vec<AsrToken> = Vec::new();
    for seg in transcript {
        let norm = normalize_for_alignment_with_lang(&seg.text, language);
        let toks: Vec<&str> = norm.split_whitespace().collect();
        if toks.is_empty() {
            continue;
        }
        let start = seg.start_ms;
        let end = seg.end_ms.max(seg.start_ms);
        let dur = end.saturating_sub(start) as f64;
        let count = toks.len() as f64;
        let conf = seg.confidence.clamp(0.0, 1.0);

        for (i, tok) in toks.into_iter().enumerate() {
            let t_start = start + ((i as f64 / count) * dur).round() as u64;
            let t_end = (start + (((i + 1) as f64 / count) * dur).round() as u64).max(t_start);
            asr_tokens.push(AsrToken {
                token: tok.to_string(),
                start_ms: t_start,
                end_ms: t_end,
                confidence: conf,
            });
        }
    }

    if asr_tokens.is_empty() {
        return AlignmentOutput {
            segments: Vec::new(),
            metrics: AlignmentMetrics {
                total_sentences,
                matched_sentences: 0,
                coverage_ratio: 0.0,
                mean_confidence: 0.0,
            },
        };
    }

    // 1. Find monotonic anchor pairs using 3-grams (or 2-grams when sequences are short).
    let asr_strs: Vec<&str> = asr_tokens.iter().map(|t| t.token.as_str()).collect();
    let book_strs: Vec<&str> = book_tokens.iter().map(String::as_str).collect();
    let anchors = find_monotonic_anchors(&book_strs, &asr_strs);

    // 2. Align tokens inside each region separated by monotonic anchors.
    let mut matched_asr_for_book: Vec<Option<(usize, f32)>> = vec![None; book_tokens.len()];

    let mut book_cursor = 0usize;
    let mut asr_cursor = 0usize;

    for &(anchor_b, anchor_a, anchor_len) in &anchors {
        if anchor_b < book_cursor || anchor_a < asr_cursor {
            continue;
        }
        align_region(
            &book_strs[book_cursor..anchor_b],
            &asr_strs[asr_cursor..anchor_a],
            book_cursor,
            asr_cursor,
            &mut matched_asr_for_book,
        );
        for k in 0..anchor_len {
            if anchor_b + k < matched_asr_for_book.len() && anchor_a + k < asr_strs.len() {
                matched_asr_for_book[anchor_b + k] = Some((anchor_a + k, 1.0));
            }
        }
        book_cursor = anchor_b + anchor_len;
        asr_cursor = anchor_a + anchor_len;
    }

    // Tail region after the last anchor.
    align_region(
        &book_strs[book_cursor..],
        &asr_strs[asr_cursor..],
        book_cursor,
        asr_cursor,
        &mut matched_asr_for_book,
    );

    // 3. Aggregate token matches into sentence-level SyncSegments.
    let mut segments = Vec::new();
    let mut conf_sum = 0.0f32;

    for sent in &sentences {
        let total_toks = sent.token_end.saturating_sub(sent.token_start);
        if total_toks == 0 {
            continue;
        }

        let mut matched_count = 0usize;
        let mut sim_sum = 0.0f32;
        let mut asr_conf_sum = 0.0f32;
        let mut min_start = u64::MAX;
        let mut max_end = 0u64;

        for slot in &matched_asr_for_book[sent.token_start..sent.token_end] {
            if let Some((asr_idx, sim)) = *slot {
                let tok = &asr_tokens[asr_idx];
                matched_count += 1;
                sim_sum += sim;
                asr_conf_sum += tok.confidence;
                min_start = min_start.min(tok.start_ms);
                max_end = max_end.max(tok.end_ms);
            }
        }

        if matched_count == 0 {
            continue;
        }

        let match_ratio = matched_count as f32 / total_toks as f32;
        let required_ratio = if total_toks == 1 {
            1.0
        } else if total_toks <= 3 {
            0.5
        } else {
            0.5
        };

        if match_ratio < required_ratio {
            continue;
        }

        let mean_sim = sim_sum / matched_count as f32;
        let mean_asr_conf = asr_conf_sum / matched_count as f32;
        let calibrated = (match_ratio * mean_sim * 0.75 + mean_asr_conf * 0.25).clamp(0.0, 1.0);

        segments.push(SyncSegment {
            id: SyncSegmentId::new(),
            sync_mapping_id: mapping_id,
            chapter_id: sent.chapter_id,
            text_block_id: None,
            audio_chapter_id: None,
            granularity: SyncGranularity::Sentence,
            char_start: sent.char_start,
            char_end: sent.char_end,
            audio_start_ms: min_start,
            audio_end_ms: max_end.max(min_start),
            confidence: calibrated,
            source: SyncSource::AsrAlign,
            is_manual_override: false,
            normalized_excerpt: Some(sent.normalized.clone()),
        });
        conf_sum += calibrated;
    }

    let matched_sentences = segments.len();
    let coverage_ratio = matched_sentences as f32 / total_sentences as f32;
    let mean_confidence = if matched_sentences == 0 {
        0.0
    } else {
        conf_sum / matched_sentences as f32
    };

    AlignmentOutput {
        segments,
        metrics: AlignmentMetrics {
            total_sentences,
            matched_sentences,
            coverage_ratio,
            mean_confidence,
        },
    }
}

/// Finds non-overlapping monotonic `(book_idx, asr_idx, len)` anchors via exact
/// n-gram matching and longest increasing subsequence selection.
fn find_monotonic_anchors(book: &[&str], asr: &[&str]) -> Vec<(usize, usize, usize)> {
    let ngram_len = if book.len() >= 3 && asr.len() >= 3 {
        3
    } else if book.len() >= 2 && asr.len() >= 2 {
        2
    } else {
        return Vec::new();
    };

    let mut asr_index: HashMap<Vec<&str>, Vec<usize>> = HashMap::new();
    for i in 0..=asr.len() - ngram_len {
        let key = asr[i..i + ngram_len].to_vec();
        asr_index.entry(key).or_default().push(i);
    }

    let mut candidates: Vec<(usize, usize)> = Vec::new();
    for b in 0..=book.len() - ngram_len {
        let key = &book[b..b + ngram_len];
        if let Some(positions) = asr_index.get(key) {
            // Skip overly repetitive phrases so they don't pollute the anchor chain.
            if positions.len() <= 5 {
                for &a in positions {
                    candidates.push((b, a));
                }
            }
        }
    }

    // Fallback to 2-grams if no 3-gram anchors were found (e.g., noisy ASR).
    if candidates.is_empty() && ngram_len == 3 && book.len() >= 2 && asr.len() >= 2 {
        return find_monotonic_anchors_with_len(book, asr, 2);
    }

    select_lis_anchors(&candidates, ngram_len)
}

fn find_monotonic_anchors_with_len(
    book: &[&str],
    asr: &[&str],
    ngram_len: usize,
) -> Vec<(usize, usize, usize)> {
    let mut asr_index: HashMap<Vec<&str>, Vec<usize>> = HashMap::new();
    for i in 0..=asr.len() - ngram_len {
        let key = asr[i..i + ngram_len].to_vec();
        asr_index.entry(key).or_default().push(i);
    }

    let mut candidates: Vec<(usize, usize)> = Vec::new();
    for b in 0..=book.len() - ngram_len {
        let key = &book[b..b + ngram_len];
        if let Some(positions) = asr_index.get(key) {
            if positions.len() <= 3 {
                for &a in positions {
                    candidates.push((b, a));
                }
            }
        }
    }

    select_lis_anchors(&candidates, ngram_len)
}

fn select_lis_anchors(
    candidates: &[(usize, usize)],
    ngram_len: usize,
) -> Vec<(usize, usize, usize)> {
    if candidates.is_empty() {
        return Vec::new();
    }

    // Patience-style LIS by asr index (since candidates are already sorted by book index).
    let mut tails: Vec<usize> = Vec::new();
    let mut tail_cand_idx: Vec<usize> = Vec::new();
    let mut prev: Vec<Option<usize>> = vec![None; candidates.len()];

    for (idx, &(_b, a)) in candidates.iter().enumerate() {
        let pos = tails.partition_point(|&val| val < a);
        if pos > 0 {
            prev[idx] = Some(tail_cand_idx[pos - 1]);
        }
        if pos == tails.len() {
            tails.push(a);
            tail_cand_idx.push(idx);
        } else {
            tails[pos] = a;
            tail_cand_idx[pos] = idx;
        }
    }

    let mut chain = Vec::new();
    let mut cur = tail_cand_idx.last().copied();
    while let Some(idx) = cur {
        chain.push(candidates[idx]);
        cur = prev[idx];
    }
    chain.reverse();

    // Merge adjacent overlapping anchors into longer non-overlapping runs.
    let mut merged: Vec<(usize, usize, usize)> = Vec::new();
    for (b, a) in chain {
        if let Some(last) = merged.last_mut() {
            let last_b_end = last.0 + last.2;
            let last_a_end = last.1 + last.2;
            if b >= last.0
                && a >= last.1
                && b < last_b_end
                && a < last_a_end
                && b - last.0 == a - last.1
            {
                let new_end = (b + ngram_len).max(last_b_end);
                last.2 = new_end - last.0;
                continue;
            }
            if b < last_b_end || a < last_a_end {
                continue;
            }
        }
        merged.push((b, a, ngram_len));
    }

    merged
}

/// Performs monotonic fuzzy token alignment between two anchor points.
/// Uses exact or Levenshtein similarity matching; leaves unmatched book/ASR
/// tokens unmapped (handles intros, credits, and abridged omissions cleanly).
fn align_region(
    book: &[&str],
    asr: &[&str],
    book_offset: usize,
    asr_offset: usize,
    out: &mut [Option<(usize, f32)>],
) {
    if book.is_empty() || asr.is_empty() {
        return;
    }

    // For reasonably sized regions, run exact monotonic sequence alignment (LCS-like DP).
    // For very large unanchored gaps (e.g. long omitted section), cap with greedy local matching.
    const MAX_DP_CELLS: usize = 200_000;
    if book.len().saturating_mul(asr.len()) <= MAX_DP_CELLS {
        let rows = book.len() + 1;
        let cols = asr.len() + 1;
        let mut dp = vec![0.0f32; rows * cols];

        for i in 1..rows {
            for j in 1..cols {
                let skip_book = dp[(i - 1) * cols + j];
                let skip_asr = dp[i * cols + (j - 1)];
                let sim = token_similarity(book[i - 1], asr[j - 1]);
                let take = if sim >= 0.78 {
                    dp[(i - 1) * cols + (j - 1)] + sim
                } else {
                    f32::NEG_INFINITY
                };
                dp[i * cols + j] = skip_book.max(skip_asr).max(take);
            }
        }

        let mut i = book.len();
        let mut j = asr.len();
        while i > 0 && j > 0 {
            let cur = dp[i * cols + j];
            let sim = token_similarity(book[i - 1], asr[j - 1]);
            if sim >= 0.78 && (cur - (dp[(i - 1) * cols + (j - 1)] + sim)).abs() < 1e-5 {
                out[book_offset + i - 1] = Some((asr_offset + j - 1, sim));
                i -= 1;
                j -= 1;
            } else if dp[(i - 1) * cols + j] >= dp[i * cols + (j - 1)] {
                i -= 1;
            } else {
                j -= 1;
            }
        }
    } else {
        // Greedy monotonic fallback for huge unanchored spans.
        let mut a_pos = 0usize;
        for (b_idx, &b_tok) in book.iter().enumerate() {
            let search_end = (a_pos + 32).min(asr.len());
            let mut best: Option<(usize, f32)> = None;
            for (a_idx, &a_tok) in asr[a_pos..search_end].iter().enumerate() {
                let sim = token_similarity(b_tok, a_tok);
                if sim >= 0.85 && best.map_or(true, |(_, bs)| sim > bs) {
                    best = Some((a_pos + a_idx, sim));
                }
            }
            if let Some((matched_a, sim)) = best {
                out[book_offset + b_idx] = Some((asr_offset + matched_a, sim));
                a_pos = matched_a + 1;
            }
        }
    }
}

fn token_similarity(a: &str, b: &str) -> f32 {
    if a == b {
        return 1.0;
    }
    let len_a = a.chars().count();
    let len_b = b.chars().count();
    let max_len = len_a.max(len_b);
    if max_len < 4 || len_a.abs_diff(len_b) > 2 {
        return 0.0;
    }
    let dist = levenshtein(a, b);
    1.0 - (dist as f32 / max_len as f32)
}

fn levenshtein(a: &str, b: &str) -> usize {
    let b_chars: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b_chars.len()).collect();
    let mut cur: Vec<usize> = vec![0; b_chars.len() + 1];

    for (i, ac) in a.chars().enumerate() {
        cur[0] = i + 1;
        for (j, &bc) in b_chars.iter().enumerate() {
            let cost = usize::from(ac != bc);
            cur[j + 1] = (cur[j] + 1).min(prev[j + 1] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }

    prev[b_chars.len()]
}
