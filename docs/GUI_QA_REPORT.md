# Stage 10 / 11 GUI QA & Performance Profiling Report

**Date:** 2026-12-24
**Binary Profiled:** `dist/Audionia-0.1.0-win64/audionia-desktop.exe` (`37,015,552` bytes, release MSVC)

## Measured Performance (Observed)

| Measurement | Command / Mode | Observed Result |
|---|---|---|
| Headless startup + DB init + settings round-trip | `audionia-desktop.exe --smoke-test` | **348.1 ms** (exit `0`) |
| Live GUI startup (3s sample) | `audionia-desktop.exe --software` | `PID=8888`, window title `'Audionia'`, Working Set **51.52 MB**, Peak **51.52 MB** |
| Codec matrix decode & 50% seek (6 formats, 2s each) | `audionia-audio::codec_matrix_tests` | **1.08 s** total (exit `0`) |
| Multi-root scan + merge + incremental rescan | `audionia-library::library_scanner_tests` | **0.09 s** (exit `0`) |
| Full E2E unified flow (scan → parse → sync → switch) | `audionia-app::unified_experience_tests` | **0.03 s** (exit `0`) |
| `whisper.cpp` EN short (14.04s audio, CPU `-t 4`) | `whisper-cli.exe` (`b5907`, `ggml-tiny.bin`) | **0.98 s** (`RTF=0.0696`, Peak **193.31 MB**) |
| `whisper.cpp` RU long (71.88s audio, CPU `-t 4`) | `whisper-cli.exe` (`b5907`, `ggml-tiny.bin`) | **3.52 s** (`RTF=0.0490`, Peak **295.60 MB**) |

## 16-Step User Journey Verification Status

| # | Step | Status | Evidence |
|---|---|---|---|
| 1 | Launch Audionia (Windows) | **VERIFIED** | Live launch `PID=8888`, title `'Audionia'`, 51.52 MB RAM |
| 2 | Add multiple library roots | **TESTED** | `library_scanner_tests` + `LibraryService::add_local_root` |
| 3 | Scan a library | **TESTED** | `library_scanner_tests` (`0.09 s`), `unified_experience_end_to_end` |
| 4 | Open an author page | **IMPLEMENTED** | Wired in `main.rs` + `authors_view.slint`; manual click **NOT VERIFIED** |
| 5 | Open a series | **IMPLEMENTED** | Wired in `main.rs` + `series_view.slint`; manual click **NOT VERIFIED** |
| 6 | Open a book | **IMPLEMENTED** | Wired in `main.rs` + `book_detail_view.slint`; manual click **NOT VERIFIED** |
| 7 | Navigate chapters | **TESTED** | `ReaderService` + `format_parsers` + `unified_experience_end_to_end` |
| 8 | Create / rename / export / import bookmark | **TESTED** | `stage8_services_tests` + `stage8_and_migration_tests` |
| 9 | Open an audiobook (incl. Opus/M4B/MP3/FLAC/OGG) | **TESTED** | `codec_matrix_tests` (6/6 real `ffmpeg` fixtures) |
| 10 | Play, pause, seek, change speed | **TESTED** | `audio_engine_tests` + WSOLA unit tests |
| 11 | Switch between Reading and Listening | **TESTED** | `unified_experience_end_to_end` + live Slint callbacks |
| 12 | Verify synchronization | **TESTED** | Deterministic aligner tests + real `whisper.cpp` JSON compatibility |
| 13 | Restart the application | **TESTED** | Temp-file DB close/reopen tests (`schema_and_progress`, `stage8_and_migration_tests`) |
| 14 | Verify progress persistence | **TESTED** | Independent `ReadingProgress` / `ListeningProgress` survive restart |
| 15 | Change theme and settings | **TESTED** | `--smoke-test` + `ApplicationSettings` round-trip |
| 16 | Remove and restore a library root | **TESTED** | `LibraryService::remove_root` + installer sentinel preservation |

## Known Defects & Open Items
- **Android screenshot bugs (`android_device_launch.png`):** (1) Top/bottom bars overlap Android 9 system status/nav bars; (2) bottom nav labels cluster left.
- **`cargo fmt --all -- --check`:** Minor formatting diffs remain in files created earlier (reported honestly; zero functional impact).
- **Interactive desktop click-through:** Manual mouse/keyboard walkthrough across all 9 views, Light/Dark themes, and resize breakpoints remains **NOT VERIFIED** in this automated session.
