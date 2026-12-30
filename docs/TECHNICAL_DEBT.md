# Technical Debt & Deferred Items

| Item | Area | Severity | Current Status / Notes | Target Stage |
|---|---|---|---|---|
| Native Opus decoding | `audionia-audio` | — | **RESOLVED (Stage 11):** Upgraded to `symphonia 0.6.1` + `symphonia-opus 0.1.3` (`codec_matrix_tests` passing). | Closed |
| Live `whisper.cpp` binary & EN/RU benchmarks | `audionia-sync` | — | **RESOLVED (Stages 11–12):** `whisper-cli.exe b5907` verified with both `ggml-tiny.bin` and `ggml-base.bin` (`ru_long_ru` `ё`-WER `12.70%`, `en_long_en` WER `1.30%`). | Closed |
| Android APK, Kotlin host & UI insets/nav | `apps/audionia-android` | — | **RESOLVED (Stages 11–12):** Real-device launch, system-bar insets, evenly spaced bottom nav, and EN/RU verified on `ZTE_Blade_V10_Vita_RU` (`PID=4296`). | Closed |
| `cargo fmt` diffs | Workspace + Android | — | **RESOLVED (Stage 12):** `FMT_ROOT=0`, `FMT_ANDROID=0`. | Closed |
| High-fidelity PDF raster rendering | `audionia-formats` / Reader | Medium | Pure-Rust `lopdf` handles text extraction and honest scanned-PDF detection (`is_scanned_pdf`). Raster rendering (e.g., PDFium) needs separate native binary packaging. | Future |
| QuickTime `chap` MP4 chapter tracks | `audionia-formats` | Low | Nero `chpl` atom scanner is implemented; QuickTime `chap` text-track references are not yet parsed. | Future |
| Real binary audiobook scan fixture | `audionia-library` | Low | `library_scanner_tests.rs` tests real `.epub`/`.fb2`/`.txt` + cover + corrupt files; add real encoded MP3/M4B fixture tests for single/multi-file audio scanning. | Future |
| Series backfill on auto-merge | `audionia-library` | Low | `resolve_or_create_work` backfills `cover_cache_path`, `description`, and `isbn`, not `series_id`/`series_index` when merging into a work lacking series info. | Future |
| `WsolaTimeStretcher` debug test speed | `audionia-audio` | Low | Takes ~16s in unoptimized debug mode (fast in release). Step-1 cross-correlation search can be coarsened if needed. | Future |
| SQLite Unicode case-folding / FTS5 | `audionia-db` | Low | `LOWER()`/`LIKE` handles ASCII case-insensitive matching; full Unicode/Cyrillic case-folding or FTS5 can be added for large libraries. | Future |
| Inno Setup `.exe` installer | `packaging/windows` | Low | `audionia.iss` is ready; `iscc` is not installed on this build machine. PowerShell installer/uninstaller and portable zip are built and verified. | Release |
| Interactive manual GUI click-through QA | Desktop + Android | Medium | Automated tests, smoke-tests, live GUI launch, and real-device launch screenshots verified; full human click-through across all views/breakpoints remains open. | Release |
