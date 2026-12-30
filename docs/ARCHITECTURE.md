# Architecture Specification

Audionia uses a clean 5-layer modular architecture designed for offline-first reliability, strict separation of concerns, and cross-platform reuse across Windows 11 and Android.

## Layer Separation

1. **Domain (`crates/audionia-domain`)**
   - Pure business types (`Work`, `Edition`, `Chapter`, `SyncSegment`, `WorkProgressState`, `ApplicationSettings`).
   - Strongly typed UUID newtypes and pure algorithms (bidirectional sync resolution, independent three-position mode switching).
   - Zero I/O, zero SQLite, zero UI dependencies.
2. **Infrastructure**
   - `crates/audionia-db` — SQLite WAL persistence, embedded migrations, transactional repositories.
   - `crates/audionia-formats` — Ebook/audio parser contracts, format detection, safe archive path validation.
   - `crates/audionia-audio` — Pluggable `AudioDecoder` contract, playback speed & seek math.
   - `crates/audionia-sync` — Pluggable `SyncProvider` contract, normalization, sentence offset splitting, cancellable coordinator.
   - `crates/audionia-library` — Library root validation, file classification, ignored directory filtering.
3. **Application (`crates/audionia-app`)**
   - Facade exposing `LibraryService`, `ProgressService`, and `SettingsService`.
   - Resolves platform-specific local data directories (`%LOCALAPPDATA%\Audionia` on Windows, `$XDG_DATA_HOME/audionia` on Linux, overridable via `AUDIONIA_DATA_DIR`).
4. **Presentation (`apps/audionia-desktop`, `apps/audionia-android`)**
   - Slint UI shells and platform entry points.
   - **Isolation Rule:** Presentation crates depend **only** on `audionia-domain` and `audionia-app`. They never import `sqlx`, audio decoders, parsers, or speech recognition internals directly.
5. **Platform Integration**
   - Windows: Win32 native folder picker, DWM theming, D3D12 Skia renderer.
   - Android: Excluded Cargo workspace (`apps/audionia-android`) paired with Kotlin `Storage Access Framework`, `MediaSession`, and foreground playback service (planned Stages 1 & 9).

## Crate Dependency Graph

```mermaid
flowchart TD
    Desktop["apps/audionia-desktop (Slint Skia)"] --> App["crates/audionia-app"]
    Android["apps/audionia-android (cdylib scaffold)"] --> App
    Desktop --> Domain["crates/audionia-domain"]
    Android --> Domain

    App --> DB["crates/audionia-db"]
    App --> Lib["crates/audionia-library"]
    App --> Audio["crates/audionia-audio"]
    App --> Sync["crates/audionia-sync"]
    App --> Domain

    DB --> Domain
    Lib --> Formats["crates/audionia-formats"]
    Lib --> Domain
    Formats --> Domain
    Audio --> Domain
    Sync --> Domain
```

## Concurrency & Threading Model

- **UI Thread (Slint event loop):** Strictly non-blocking. Handles rendering, input, and lightweight state updates.
- **Tokio Async Runtime Pool:** Database queries, library scanning, ebook parsing, cover caching, and settings persistence.
- **Dedicated Audio Thread (Stage 4):** Real-time audio decoding and buffer output isolated from UI and background sync.
- **Cancellable Background Sync Worker (Stage 6):** CPU-heavy speech recognition / forced alignment controlled via `AtomicBool` cancellation tokens.

## Security & Data Integrity

- All imported media files are treated as untrusted input.
- Original user media files are **never** modified, moved, or deleted.
- Archive extraction enforces `validate_archive_entry_path` against Zip Slip (`..`), absolute paths, Windows drive prefixes, and null bytes.
- Database writes use SQLite WAL mode, enforced foreign keys (`PRAGMA foreign_keys = ON`), `CHECK` constraints, and atomic transactions for multi-row updates (such as replacing sync segments).
