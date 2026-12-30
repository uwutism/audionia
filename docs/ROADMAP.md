# Audionia Development Roadmap

| Stage | Name | Status | Summary |
|---|---|---|---|
| **0** | Research and Architecture | **COMPLETE** | Harmonia audit, workspace, domain model, 18-table SQLite schema, contracts, docs. |
| **1** | UI Foundation | **COMPLETE** | Design system, Light/Dark/System themes, Reduced Motion, adaptive desktop/mobile nav, 9 screens. |
| **2** | Local Library | **COMPLETE** | Native Win32 folder picker, recursive scanner, metadata/covers, authors/series, duplicates, `notify` watcher. |
| **3** | Ebook Reader | **COMPLETE** | `TXT`/`FB2`/`EPUB`/`PDF`, `ReaderService`, chapter nav, search, bookmarks, scanned-PDF notice. |
| **4** | Audiobook Engine | **COMPLETE** | `symphonia 0.6.1` + `symphonia-opus 0.1.3` (MP3, M4B, M4A, FLAC, OGG, **Opus**), WSOLA `0.5x-3.0x`, `AudiobookPlayer`, live desktop transport. |
| **5** | Work/Edition Matching | **COMPLETE** | Conservative `EditionMatcher`, manual link/unlink wired in `BookDetailView`. |
| **6** | Automatic Synchronization Engine | **COMPLETE** | EN/RU normalization, aligner, offline `WhisperCliTranscriber`, real `whisper.cpp` benchmarks verified for both `ggml-tiny.bin` and **`ggml-base.bin`** (`ru_long_ru` `ё`-WER `12.70%`, `en_long_en` WER `1.30%`). |
| **7** | Unified Reading and Listening | **COMPLETE** | Bidirectional Listen ↔ Read switching, independent histories, live highlighting, confidence notices. |
| **8** | Advanced Features | **COMPLETE** | Domain, DB migration `0002`, `BookmarkService`/`StatsService`/`QueueService`, and desktop UI wiring (stats card, bookmark rename/export/import, playback queue, global keyboard shortcuts, focus rings). |
| **9** | Android and Desktop Completion | **PARTIALLY COMPLETE** | Android real-device launch + inset/nav layout fixes + EN/RU verified (`ZTE_Blade_V10_Vita_RU`, `PID=4296`); Windows release (`36.78 MB`), portable zip (`15.12 MB`), and PS installer verified. Open: Inno Setup `.exe` (`iscc` not installed). |
| **10** | Optimization, QA and Release | **PARTIALLY COMPLETE** | Release profiling (`415.1 ms` smoke, `39.15 MB` GUI RAM), `cargo fmt` clean (`FMT_ROOT=0`, `FMT_ANDROID=0`). Open: interactive manual click-through QA. |
| **11** | Release Readiness & Platform Integration | **COMPLETE** | See [STAGE_11_REPORT.md](STAGE_11_REPORT.md). |
| **12** | Release Polish, EN/RU Localization & Beta Closure | **COMPLETE** | Bilingual EN/RU across Desktop & Android, Android inset/nav bugs fixed on real device, Stage 8 UI wired, `ggml-base.bin` RU/EN benchmarked, `cargo fmt` clean, Windows release rebuilt. See [STAGE_12_REPORT.md](STAGE_12_REPORT.md) and [RELEASE_READINESS.md](RELEASE_READINESS.md). |
