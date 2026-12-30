# Audionia

**One library. Two ways to experience every book.**

Audionia is an offline-first, cross-platform ebook reader and audiobook player written in **Rust** for **Windows 11** and **Android**. Its defining capability is automatic bidirectional synchronization between an ebook edition and an audiobook edition of the same literary work.

- **Official Name:** Audionia
- **Application ID:** `com.audionia.app`
- **License:** GPL-3.0-or-later (compatible with Slint GPLv3)
- **Privacy / Offline-First:** No server, no accounts, no cloud database, no telemetry, no mandatory network access.

## Repository Structure

```text
F:\Audionia\
├── Cargo.toml                  # Root workspace (excludes apps/audionia-android)
├── crates/
│   ├── audionia-domain/        # Pure domain model, IDs, progress state, sync math
│   ├── audionia-db/            # SQLite (sqlx) WAL database, 18-table schema & migrations
│   ├── audionia-formats/       # Ebook/audio parser traits & archive path safety
│   ├── audionia-audio/         # Decoder abstraction, playback speed, seek math
│   ├── audionia-sync/          # SyncProvider trait, text normalizer, sentence splitter
│   ├── audionia-library/       # Library root validation & media file discovery rules
│   └── audionia-app/           # Application service facade consumed by UI shells
├── apps/
│   ├── audionia-desktop/       # Windows Slint 1.19.1 (Skia D3D12) desktop application
│   └── audionia-android/       # Independent Android Rust cdylib scaffold
└── docs/                       # Architecture, database, sync, reuse audit & stage reports
```

## Build & Test Commands (Windows)

On this machine, the default Rust toolchain is `stable-x86_64-pc-windows-gnu`, while Slint Skia (Direct3D 12) requires MSVC. Always pass `+stable-x86_64-pc-windows-msvc`:

```powershell
# Run workspace unit and integration tests
cargo +stable-x86_64-pc-windows-msvc test --workspace

# Build the desktop shell
cargo +stable-x86_64-pc-windows-msvc build -p audionia-desktop

# Run the headless smoke test (DB + migrations + settings)
cargo +stable-x86_64-pc-windows-msvc run -p audionia-desktop -- --smoke-test

# Run Android crate host unit tests
cargo +stable-x86_64-pc-windows-msvc test --manifest-path apps/audionia-android/Cargo.toml --lib
```

Optional desktop runtime flag: `--software` (or `--low-ram`) to use the CPU Skia rasterizer.

## Documentation Index

- [ARCHITECTURE.md](docs/ARCHITECTURE.md)
- [DATABASE.md](docs/DATABASE.md)
- [SYNC_ENGINE.md](docs/SYNC_ENGINE.md)
- [AUDIO_ENGINE.md](docs/AUDIO_ENGINE.md)
- [READER_ENGINE.md](docs/READER_ENGINE.md)
- [UI_DESIGN.md](docs/UI_DESIGN.md)
- [PLATFORM_SUPPORT.md](docs/PLATFORM_SUPPORT.md)
- [DEPENDENCY_EVALUATION.md](docs/DEPENDENCY_EVALUATION.md)
- [HARMONIA_REUSE_AUDIT.md](docs/HARMONIA_REUSE_AUDIT.md)
- [ROADMAP.md](docs/ROADMAP.md)
- [Stage 00 Report](docs/reports/STAGE_00_REPORT.md)

## Current Status

Stage 0 (Research and Architecture) is implemented. See [docs/ROADMAP.md](docs/ROADMAP.md) for stage-by-stage progress.
