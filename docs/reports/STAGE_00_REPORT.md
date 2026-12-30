# Stage 00 Report — Research and Architecture

**Status:** COMPLETE
**Date:** 2026-12-24
**Application:** Audionia (`com.audionia.app`)

## Implemented Functionality

1. **Workspace & Repository Foundation** (`F:\Audionia`)
   - Root `Cargo.toml` workspace with 8 member crates and `apps/audionia-android` explicitly excluded to avoid Cargo feature unification between desktop Skia/Winit and Android `cdylib`.
   - `.gitignore` and GPL-3.0-or-later `LICENSE` notice.
   - Zero network/server/cloud/telemetry dependencies.
2. **Domain Model (`crates/audionia-domain`)**
   - Strongly typed UUID newtypes (`WorkId`, `AuthorId`, `SeriesId`, `EditionId`, `MediaAssetId`, `ChapterId`, `TextBlockId`, `AudioChapterId`, `SyncMappingId`, `SyncSegmentId`, `BookmarkId`, `LibraryRootId`, `ImportJobId`).
   - Core literary entities: `Work`, `Author`, `AuthorRole`, `WorkAuthor`, `Series`, `Edition`, `EditionKind`, `MediaFormat`, `MediaAsset`, `Chapter`, `TextBlock`, `AudioChapter`.
   - Sync model: `SyncGranularity`, `SyncSource`, `SyncStatus`, `SyncMapping`, `SyncSegment`, `ConfidenceBand`, and bidirectional resolvers (`resolve_audio_to_text`, `resolve_text_to_audio`) with manual-override precedence and gap degradation.
   - Three-position progress model (`ReadingProgress`, `ListeningProgress`, `ActiveNarrativePosition`, `WorkProgressState`) enforcing that switching modes never overwrites the other mode's historical progress.
   - Library & settings models (`Bookmark`, `LibraryRoot`, `ImportJob`, `ApplicationSettings`).
3. **Database Layer (`crates/audionia-db`)**
   - `sqlx 0.9.1` SQLite WAL-mode database with `foreign_keys = ON`, `synchronous = NORMAL`, `busy_timeout = 10s`.
   - Embedded migration `migrations/0001_initial_schema.sql` defining all 18 tables, foreign keys, `CHECK` constraints, and indexes.
   - Transactional repository layer (`upsert_*`, `list_*`, `save_reading_progress`, `save_listening_progress`, `save_active_narrative_position`, atomic `replace_sync_segments`, `save_settings`/`load_settings`).
4. **Core Infrastructure Crate Contracts**
   - `crates/audionia-formats`: `EbookParser`, `AudioMetadataExtractor`, `detect_format`, and Zip Slip/traversal validator `validate_archive_entry_path`.
   - `crates/audionia-audio`: `AudioDecoder` trait, `PlaybackState`, `PlaybackSpeed` (0.5x–3.0x validated/clamped), `SleepTimerSpec`, and clamped relative seek helper.
   - `crates/audionia-sync`: `SyncProvider` trait, `SyncEngine` coordinator with cancellation token, Latin+Cyrillic `normalize_for_alignment` (`ё -> е`), and `split_sentences_with_offsets`.
   - `crates/audionia-library`: `is_supported_media_file`, `is_ignored_directory`, and `validate_library_root`.
5. **Application Service Layer (`crates/audionia-app`)**
   - `AudioniaApp` facade exposing `LibraryService`, `ProgressService`, and `SettingsService`.
   - Offline local data directory resolution (`%LOCALAPPDATA%\Audionia` on Windows, `$XDG_DATA_HOME/audionia` on Linux, override via `AUDIONIA_DATA_DIR`).
6. **Application Shells**
   - `apps/audionia-desktop`: Slint 1.19.1 Skia D3D12 (with `--software` / `--low-ram` fallback) desktop shell titled `Audionia`, with working Light/Dark theme toggle persisted via `SettingsService`, and `--smoke-test` headless verification mode.
   - `apps/audionia-android`: Standalone Rust `cdylib`/`rlib` scaffold linking `audionia-domain` and `audionia-app`.
7. **Documentation**
   - Created `README.md`, `docs/HARMONIA_REUSE_AUDIT.md`, `docs/DEPENDENCY_EVALUATION.md`, `docs/ARCHITECTURE.md`, `docs/DATABASE.md`, `docs/SYNC_ENGINE.md`, `docs/AUDIO_ENGINE.md`, `docs/READER_ENGINE.md`, `docs/UI_DESIGN.md`, `docs/PLATFORM_SUPPORT.md`, and `docs/ROADMAP.md`.

## Verification Results (Exact Observed Outputs)

1. `cargo +stable-x86_64-pc-windows-msvc test --workspace` — **Exit 0** (`1m 42s`, **14 passed; 0 failed**):
   - `audionia-app`: 1 passed; 0 failed
   - `audionia-audio`: 2 passed; 0 failed
   - `audionia-db` (`tests/schema_and_progress.rs`): 2 passed; 0 failed (foreign key enforcement + temp-file restart persistence)
   - `audionia-domain`: 3 passed; 0 failed
   - `audionia-formats`: 2 passed; 0 failed
   - `audionia-library`: 2 passed; 0 failed
   - `audionia-sync`: 2 passed; 0 failed
   - `audionia-desktop`: 0 tests (compiled cleanly)
2. `cargo +stable-x86_64-pc-windows-msvc build -p audionia-desktop` — **Exit 0** (`6.02s`).
3. `cargo +stable-x86_64-pc-windows-msvc run -p audionia-desktop -- --smoke-test` — **Exit 0**:
   - Output: `Audionia smoke-test passed (works=0, roots=0, theme=dark)`
4. `cargo +stable-x86_64-pc-windows-msvc test --manifest-path apps/audionia-android/Cargo.toml --lib` — **Exit 0** (`40.55s`, **2 passed; 0 failed**):
   - `tests::exposes_official_audionia_identity ... ok`
   - `tests::links_against_audionia_app_core ... ok`
5. `F:\Harmonia` remained strictly read-only throughout Stage 0.

## Known Minor Warnings & Limitations

- Minor Cargo unused-dependency warnings from the Stage 0 workspace scaffold (`slint` in root `Cargo.toml`, `serde_json` in `audionia-domain`, `audionia-audio` and `audionia-sync` in `audionia-app` which will be wired in Stages 4 and 6).
- Android APK packaging (Gradle/Kotlin host, `Storage Access Framework`, `MediaSession`) is not built yet — only the Rust `cdylib` scaffold and host unit tests are verified in Stage 0.
- Ebook parsing, audio playback, library scanning, and offline ASR/forced alignment are specified and abstracted in Stage 0; real implementations begin in Stages 2–6.

## Next Stage

**Stage 1 — UI Foundation**: Implement the full Audionia design system, adaptive desktop/mobile navigation, Light/Dark themes, reusable components, and core navigable screens in Slint.
