# Synchronization Engine Specification

The Sync Engine treats an ebook and an audiobook as two representations of the same literary work and generates reusable, bidirectional mappings stored in SQLite.

## ASR Timestamps vs. Forced Alignment

Audionia explicitly distinguishes two alignment strategies:

- **ASR-based alignment:** Runs local speech recognition (e.g., `whisper.cpp` or `sherpa-onnx`) to produce rough transcript segments with timestamps, then fuzzy-matches those transcripts against normalized canonical ebook text. Tolerates narrator intros, abridged cuts, and edition differences.
- **Forced alignment:** Given known text and audio, directly aligns phoneme/token emissions (e.g., CTC Viterbi alignment) to exact audio frames. Produces much tighter sentence and word boundaries when the audio closely matches the text, but requires graceful fallback for omitted or extra spoken passages.

Normal playback **never** requires continuous speech recognition. Alignment runs during import or background processing and results are cached in `sync_mappings` / `sync_segments`.

## 12-Step Pipeline

1. Extract ebook text and preserve original character offsets.
2. Extract ebook chapter and paragraph structure.
3. Normalize text (`normalize_for_alignment`: case folding, Cyrillic `ё -> е`, punctuation stripping, whitespace collapse). Future Stage 6 expands number-to-word and abbreviation normalization (EN + RU).
4. Probe audiobook metadata and embedded/file chapters.
5. Split audio into overlapping, manageable segments (e.g., 30–120s windows) with VAD/silence boundaries where possible.
6. Run local offline speech recognition (CPU fallback mandatory).
7. Match recognized transcripts against canonical ebook text using sliding window + edit/token similarity, handling narrator intros, missing paragraphs, and abridged omissions.
8. Generate chapter, paragraph, and sentence-level timestamps (word-level planned as a future extension).
9. Calculate calibrated confidence scores (`High >= 0.80`, `Medium 0.55..0.80`, `Low < 0.55`).
10. Persist `SyncMapping` and `SyncSegment` rows atomically in SQLite.
11. Resolve bidirectional jumps (`resolve_audio_to_text`, `resolve_text_to_audio`) with manual-override precedence.
12. Reuse existing mappings whenever ebook and audio fingerprints are unchanged.

## `SyncProvider` Architecture

Defined in `crates/audionia-sync`:

- `MetadataSyncProvider` — Chapter-level baseline using chapter counts/titles/duration ratios.
- `AsrAlignmentSyncProvider` — Offline Whisper/Sherpa transcript matching for sentence-level sync.
- `ForcedAlignmentSyncProvider` — Future CTC/token-level aligner for tight sentence & word sync.
- `ManualCorrectionProvider` — User-adjusted anchors (`is_manual_override = true`) that always take precedence over automated segments.

Every provider receives a `&AtomicBool` cancellation token for responsive background cancellation.

## Offline Speech Recognition Candidates (Stage 6 Evaluation)

| Engine | EN / RU Quality | Model Size (approx.) | CPU RAM | License | Notes |
|---|---|---|---|---|---|
| `whisper.cpp` (tiny/base/small, q5_1) | Strong multilingual (EN + RU) | 39–190 MB | 250–900 MB | MIT | Mature C++ core, Vulkan/CPU fallback, good word/segment timestamps. |
| `sherpa-onnx` (Zipformer/Whisper ONNX) | Strong EN/RU, fast streaming | 50–250 MB | 150–600 MB | Apache-2.0 | Very fast CPU inference on Android ARM64; clean ONNX runtime packaging. |

Stage 6 will benchmark real sample English and Russian audiobooks and report measured accuracy, RTF (real-time factor), and RAM usage honestly.

## Handling Real-World Mismatches

- **Punctuation & capitalization:** Folded away during matching while original offsets remain mapped to display text.
- **Numbers & abbreviations:** Stage 6 adds locale-aware expansion rules for English and Russian (`Dr.`/`д-р`, `1984`/`nineteen eighty-four`/`тысяча девятьсот восемьдесят четвёртый`).
- **Narrator intros & extra audio:** Low-similarity leading/trailing segments stay unmapped or low-confidence rather than jumping to random ebook text.
- **Omissions & abridged editions:** Non-monotonic/gapped segments degrade confidence (`* 0.70` in gap fallback) and surface honest warnings in the UI (Stage 7).
