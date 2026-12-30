# Harmonia Reuse Audit

`F:\Harmonia` was inspected strictly **read-only**. Zero files in Harmonia were modified, moved, renamed, or copied wholesale. Audionia is an independent codebase (`com.audionia.app`) with its own literary domain model.

## License Compatibility

Harmonia is licensed under **GPL-3.0**, using Slint (GPLv3). Audionia adopts **GPL-3.0-or-later**, making any adapted patterns or algorithms license-compatible.

## Component Evaluation Table

| Harmonia Source Path | What It Does | Verdict | Notes & Modifications for Audionia |
|---|---|---|---|
| `F:\Harmonia\shared\src\theme.rs` | Theme tone (`Dark`/`Light`), `AppearanceMode` (`Dark`/`Light`/`System`), WCAG contrast helpers, 21-slot semantic color palette. | **Adapt Pattern** (Stage 1) | Reuse design concepts for Audionia's literary Light/Dark/Sepia themes. Trim music-player-specific slots and keep a restrained neutral palette. |
| `F:\Harmonia\shared\src\motion.rs` | Centralized motion timing constants and `resolve_reduced_motion`. | **Adapt Pattern** (Stage 1) | Small, zero-dependency, directly useful for calm book/reader transitions and OS reduced-motion support. |
| `F:\Harmonia\shared\src\artwork.rs` | Pure-Rust PNG/JPEG/WebP container validation, dimension bounds, square crop, RGBA resize. | **Adapt Pattern** (Stage 2) | Useful for validating embedded book covers safely before caching; relax square-only cropping since book covers are portrait (typically 2:3). |
| `F:\Harmonia\shared\src\search_core.rs` | Unicode text normalization (Cyrillic `ё -> е`, diacritic stripping, whitespace folding). | **Adapt Pattern** (Stage 0/6) | Directly inspired `audionia-sync::normalize_for_alignment`; Audionia extends it to strip punctuation and preserve character offsets. |
| `F:\Harmonia\desktop\src\renderer.rs` | Slint 1.19.1 `BackendSelector` policy favoring Skia D3D12 on Windows with `--software` / `--low-ram` fallback. | **Adapt Pattern** (Stage 0) | Cleanly re-implemented in `apps/audionia-desktop/src/renderer.rs` with Audionia identifiers. |
| `F:\Harmonia\desktop\src\folder_picker.rs` | Pure Win32 `IFileOpenDialog` STA folder/file picker and Windows system directory guard. | **Adapt Pattern** (Stage 2/9) | Avoids pulling extra dialog crates on Windows while keeping path validation clean. |
| `F:\Harmonia\desktop\src\window_chrome.rs` | Win32 DWM custom title bar and dark-mode frame attributes. | **Adapt Pattern** (Stage 9) | Optional polish for Windows 11 desktop integration. |
| `F:\Harmonia\server\src\database\mod.rs` | `sqlx` WAL-mode SQLite connection options (`foreign_keys = ON`, `synchronous = NORMAL`, `busy_timeout = 10s`, embedded `sqlx::migrate!`). | **Adapt Pattern** (Stage 0) | Re-implemented cleanly in `crates/audionia-db/src/lib.rs`. Harmonia's Artist/Album/Track music schema is **not** reused. |
| `F:\Harmonia\server\src\storage\filesystem.rs` | `is_ignored_dir_name`, safe relative path checks, partial file fingerprinting. | **Adapt Pattern** (Stage 0/2) | Reused ignore-list concept in `audionia-library` and traversal protection concepts in `audionia-formats`. |
| `F:\Harmonia\server\src\storage\watcher.rs` | `notify` recursive watcher with sliding debounce quiet period. | **Adapt Pattern** (Stage 2/9) | Useful for incremental library rescanning without thrashing disk during large book imports. |
| `F:\Harmonia\server\src\metadata\extractor.rs` | `lofty` metadata extraction + MPEG frame header duration fallback. | **Adapt Pattern** (Stage 2/4) | Valuable for MP3/M4A/FLAC/OGG tags and VBR MP3 duration accuracy; Audionia must add M4B chapter atom parsing. |
| `F:\Harmonia\android\src\lib.rs` & `android\Cargo.toml` | Standalone excluded workspace pattern for Android `cdylib` (`slint/backend-android-activity-06`). | **Adapt Pattern** (Stage 0/9) | Prevents Cargo feature unification between desktop `backend-winit`/`renderer-skia` and Android `cdylib`. |
| `F:\Harmonia\android\app\src\main\java\dev\harmonia\android\HarmoniaAudioService.kt` | Foreground Android service with `MediaSession`, `AudioFocus`, notification controls, playback ticker. | **Adapt Pattern** (Stage 9) | Strip HTTP streaming/bearer token logic; adapt for local SAF URI and file playback with audiobook speed/sleep timer. |
| `F:\Harmonia\android\app\src\main\java\dev\harmonia\android\SafMusicScanner.kt` | `DocumentsContract` recursive SAF directory traversal and `MediaMetadataRetriever` metadata probe. | **Adapt Pattern** (Stage 9) | Extend to discover ebooks (`.epub`, `.fb2`, `.pdf`, `.txt`) alongside audiobooks and persist tree URI permissions. |
| `F:\Harmonia\server\src\api\*`, `crypto.rs`, `discovery.rs`, `uploads.rs`, `audio\transcode.rs` | Axum HTTP/WS server, LAN discovery, X25519 pairing, FFmpeg server-side transcoding. | **Do Not Reuse** | Violates Audionia's offline-first, zero-server architecture. |
| `F:\Harmonia\desktop\src\lite_library.rs` | JSON-file-backed music catalog (`catalog.json`). | **Do Not Reuse** | Audionia requires relational SQLite storage for Works, Editions, Chapters, TextBlocks, SyncSegments, and three independent progress positions. |
| `F:\Harmonia\shared\src\client.rs`, `pairing.rs`, `models.rs` | HTTP API client and music Artist/Album/Track models. | **Do Not Reuse** | Network-coupled and music-specific. |
