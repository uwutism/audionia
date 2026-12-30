# Stage 02 Report — Local Library, Edition Matching & Core Sync Engine

**Status:** COMPLETE
**Date:** 2026-12-24
**Application:** Audionia (`com.audionia.app`)

## Multi-Agent Execution Summary (Wave 2)

Three specialized subagents executed concurrently on strictly disjoint file trees, followed by Lead Agent integration into `crates/audionia-app` and `apps/audionia-desktop`:

1. **Agents 2 & 5 (`library-engineer`) — `crates/audionia-library`**
   - `metadata_norm.rs`: sort-title normalization (strip `the`/`a`/`an`), author splitting (`;`, `&`, ` and `, ` и `) and sort names, series normalization, and folder-hierarchy inference (`Author/Book.epub`, `Author/Series/Book.epub`, `Author/Book/Chapter 01.mp3`).
   - `covers.rs`: PNG/JPEG/WebP magic-byte validation (16 MB cap), folder cover lookup, and deterministic SHA-256 caching in `covers_dir` without modifying source folders.
   - `matcher.rs`: conservative weighted `EditionMatcher` (`AUTO_MERGE_THRESHOLD = 0.82`, `SUGGESTION_THRESHOLD = 0.50`) preventing false auto-merges when authors conflict or are absent without ISBN/same-directory corroboration; `suggest_edition_matches`, `link_edition_to_work`, `unlink_edition_to_new_work`.
   - `scanner.rs`: recursive `LibraryScanner` supporting ebooks (via `audionia_formats::parse_ebook`), single-file audiobooks (via `LoftyAudioMetadataExtractor`), and multi-file audiobook leaf folders (`MediaFormat::MultiAudio`), partial SHA-256 duplicate detection, incremental skipping, missing-file marking (`is_available = false`), `ImportJob` tracking, per-file error recovery, and cancellation.
   - `watcher.rs`: `LibraryWatcher` wrapping `notify 9.0.1` with 750ms debounce quiet period and `PollingSnapshot` fallback.
2. **Agent 6 (`sync-engineer`) — `crates/audionia-sync`**
   - `normalize.rs`: expanded EN + RU normalization (abbreviations `Mr.`/`Dr.`/`Mrs.`/`St.`/`г.`/`ул.`/`т.д.`/`др.`, cardinal/year numbers `0..=9999`, Cyrillic `ё -> е`).
   - `align.rs`: pure-Rust monotonic n-gram anchor + fuzzy token sequence aligner (`align_transcript_to_chapters`) handling narrator intros, abridged omissions, and multi-chapter boundaries with calibrated confidence and `AlignmentMetrics`.
   - `asr.rs`: `AsrTranscriber` trait and `WhisperCliTranscriber` offline CLI adapter with JSON/SRT parsing, cooperative cancellation, and honest errors when binary/model is missing.
   - `providers.rs`: `MetadataSyncProvider` (proportional chapter fallback, confidence capped at `0.45`), `AsrAlignmentSyncProvider`, `create_manual_override`, and `merge_with_manual_overrides`.
3. **Agent 9 (`windows-qa-engineer`) — `apps/audionia-desktop/src/folder_picker.rs`**
   - Pure Win32 COM `IFileOpenDialog` STA-thread folder picker (`pick_library_folder_native`) with RAII cleanup.
   - Verbatim path normalizer (`normalize_display_path`).
   - Safe `explorer.exe /select,` launcher (`reveal_in_file_manager`) without `cmd /c`.
4. **Lead Agent Integration (`audionia-app` & `audionia-desktop`)**
   - Exposed `scan_root`, `scan_all_roots`, `list_import_jobs`, `update_work_metadata`, `link_edition_to_work`, `unlink_edition_to_new_work`, `suggest_edition_matches`, `start_library_watcher`, and `covers_dir()` on `AudioniaApp` / `LibraryService`.
   - Wired `mod folder_picker;`, **Browse** native folder picker, **Open** folder in Explorer, **Rescan library** + **Cancel scan** with live progress bar, persistent **Favorites** toggling, real **Authors** and **Series** lists + selection (constructing `!Send` Slint `Image` strictly on the UI event loop), and cached cover image loading (`slint::Image::load_from_path`) in `apps/audionia-desktop`.

## Verification Results (Exact Observed Outputs)

1. `cargo +stable-x86_64-pc-windows-msvc test --workspace` — **Exit 0** (**53 passed; 0 failed; 0 warnings**):
   - `audionia-app`: 1 passed; 0 failed
   - `audionia-audio` unit: 5 passed; 0 failed
   - `audionia-audio` integration: 4 passed; 0 failed
   - `audionia-db` (`repositories_integration.rs`): 4 passed; 0 failed
   - `audionia-db` (`schema_and_progress.rs`): 2 passed; 0 failed
   - `audionia-desktop` (`folder_picker::tests`): 4 passed; 0 failed
   - `audionia-domain`: 3 passed; 0 failed
   - `audionia-formats` unit: 2 passed; 0 failed
   - `audionia-formats` integration: 7 passed; 0 failed
   - `audionia-library` unit: 9 passed; 0 failed
   - `audionia-library` integration (`library_scanner_tests.rs`): 2 passed; 0 failed
   - `audionia-sync` unit: 2 passed; 0 failed
   - `audionia-sync` integration (`alignment_tests.rs`): 8 passed; 0 failed *(deterministic transcript alignment tests; no live `whisper.cpp` audio inference executed)*
2. `cargo +stable-x86_64-pc-windows-msvc test --manifest-path apps/audionia-android/Cargo.toml --lib` — **Exit 0** (**2 passed; 0 failed**).
3. `cargo +stable-x86_64-pc-windows-msvc build -p audionia-desktop` — **Exit 0** (`28.48s`, **0 warnings**).
4. `cargo +stable-x86_64-pc-windows-msvc run -p audionia-desktop -- --smoke-test` — **Exit 0**:
   - Output: `Audionia smoke-test passed (works=0, roots=0, theme=dark, motion=reduced, system_dark=true, system_reduced=false)`

## Known Limitations

Tracked in [TECHNICAL_DEBT.md](../TECHNICAL_DEBT.md):
- No live `whisper.cpp` binary/model is installed yet, so `audionia-sync` tests validate deterministic transcript alignment and missing-binary errors honestly.
- Real binary MP3/M4B fixture tests for `LibraryScanner` audio probing are not yet added.
- Reader chapter/text loading (Stage 3 UI wiring), live `AudiobookPlayer` transport wiring (Stage 4 UI wiring), and Android Kotlin/Gradle APK build (Stage 9) are next.

## Next Stage

**Stage 3 & Stage 4 UI Integration + Stage 5/7 Unified Read/Listen Flow** — wire real parsed ebook chapters/text blocks and `AudiobookPlayer` playback transport into `audionia-desktop`, plus edition linking and bidirectional Read ↔ Listen switching.
