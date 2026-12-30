# Audionia Stage 12 Report — Bilingual EN/RU Localization, Android Safe-Area Fix, Desktop Stage 8 UI & Russian ASR Base Model Benchmark

Date: 2026-12-24
Overall Stage 12 Status: **COMPLETE** *(remaining external/manual release items tracked honestly in [RELEASE_READINESS.md](RELEASE_READINESS.md))*

## 1. Objectives & Completed Work

### A. Desktop Bilingual EN/RU Localization & Stage 8 UI (`apps/audionia-desktop`)
- **Status:** **IMPLEMENTED & TESTED**
- Added `apps/audionia-desktop/ui/strings.slint` (`export global Strings`) and `apps/audionia-desktop/src/i18n.rs` (`normalize_locale`, `detect_system_locale`, `apply_locale`, `tr`, plus unit tests verifying non-empty strings and zero em dashes).
- Wired **English / Русский** selector in `settings_view.slint` (top of Appearance), persisted via `ApplicationSettings.locale` in SQLite with live runtime switching.
- Localized all desktop `.slint` views and components (`app.slint`, `navigation.slint`, `mini_player.slint`, `common.slint`, `book_card.slint`, `author_series_cards.slint`, `home_view.slint`, `library_view.slint`, `authors_view.slint`, `series_view.slint`, `favorites_view.slint`, `book_detail_view.slint`, `reader_view.slint`, `settings_view.slint`). Removed stale `"Stage 1 UI shell."` copy.
- Wired Stage 8 backend services into the desktop UI:
  - **Reading/Listening Statistics (`StatsService`):** Compact 7-day summary card on `HomeView`; tracks active reading session time in Reader and active playing time only (never double-counting paused time).
  - **Bookmark Rename & Backup (`BookmarkService`):** Inline bookmark rename in `BookDetailView`; JSON Export/Import (`<data_dir>/audionia-bookmarks.json`) in `SettingsView`.
  - **Playback Queue (`QueueService`):** `Add to queue` in `BookDetailView`; queue panel inside `ExpandedPlayerOverlay` with `Play`, `Up`, `Down`, `Remove`, and `Next in queue` skipping unavailable assets.
  - **Keyboard Shortcuts & Accessibility:** Top-level `FocusScope` (without `capture-key-pressed`, so `TextInput` fields are never hijacked) for `Space`, `Left`/`Right`, `[`/`]`, `Ctrl+F`, `Ctrl+T`, and `Escape`; visible `2px` `Theme.accent` focus rings on `AudioniaButton`, `FilterChip`, and `RailItem`.

### B. Android Safe-Area Fix, Nav Bar Layout Fix & EN/RU Localization (`apps/audionia-android`)
- **Status:** **VERIFIED ON REAL DEVICE** (`320495103225`, `ZTE_Blade_V10_Vita_RU`, Android 9 / API 28)
- Fixed **Bug #1 (system-bar overlap):** Added `WindowInsets` listener + immediate `status_bar_height` / `navigation_bar_height` fallback in `AudioniaActivity.kt`, passed to Rust via JNI `nativeSetWindowInsets(topDp, bottomDp)`, and rendered top/bottom inset spacers in `mobile_app.slint`.
- Fixed **Bug #2 (bottom nav clustering left):** Updated all 4 bottom nav tabs in `mobile_app.slint` to `horizontal-stretch: 1; min-width: 0px; height: 56px;` with centered active indicator and elided centered labels.
- Added **EN/RU Localization** with device-locale auto-detection (`Locale.getDefault().language`), persisted override in `SharedPreferences` (`audionia_ui_prefs` / `locale`), Language / Язык toggle in Settings, and zero em dashes.
- Caught and fixed one Russian copy defect via visual screenshot inspection (`"Тьма"` → `"Тёмная"`, `"Свет"` → `"Светлая"`, button width `56px` → `72px`), rebuilt, reinstalled, and re-captured.
- Evidence:
  - `libaudionia_android.so`: `18,773,904` bytes
  - `app-debug.apk`: `16,843,138` bytes
  - Real device launch: `Status: ok`, `TotalTime: 815 ms`, `pidof com.audionia.app` = `4296`, zero `AndroidRuntime`/`NativeActivity`/`AudioniaActivity` errors in `logcat`.
  - Screenshot: [android_device_stage12.png](screenshots/android_device_stage12.png) (`66,694` bytes) — visually verified clean top/bottom bar separation, evenly spaced tabs (`Библиотека`, `Слушать`, `Читать`, `Настройки`), and crisp Cyrillic rendering.
  - Full details: [ANDROID_RUNTIME_TEST_REPORT.md](ANDROID_RUNTIME_TEST_REPORT.md).

### C. Russian & English ASR Benchmark — `ggml-base.bin` (`benchmarks/`)
- **Status:** **VERIFIED**
- Extended `benchmarks/run_whisper_benchmark.ps1` with `-IncludeBaseModel` and `-SkipTinyWhenBase` (backwards-compatible).
- Cached `ggml-base.bin` (`147,951,465` bytes / `141.10 MB`, MIT) and ran all 6 real `whisper-cli.exe` (`b5907`, CPU `-t 4`) runs (`exit_code = 0`, `audionia-sync` schema `compatible: true`).
- Key improvement (`ggml-tiny.bin` → `ggml-base.bin`):
  - `ru_long_ru`: strict WER **27.78% → 17.46%** (`-10.32 pp`), `ё`-folded WER **24.60% → 12.70%** (`-11.90 pp`, `ё`-Jaccard `0.6391 → 0.8130`), RTF `0.0691`, Peak RAM `404.16 MB`.
  - `en_long_en`: WER **3.90% → 1.30%**, RTF `0.0699`, Peak RAM `377.12 MB`.
  - `en_short_auto` (`p = 0.998889`) & `ru_short_auto` (`p = 0.997953`).
- Full comparison table: [WHISPER_BENCHMARK_REPORT.md](WHISPER_BENCHMARK_REPORT.md).

## 2. Verification Gate Results

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | Exit `0` |
| `cargo fmt --manifest-path apps/audionia-android/Cargo.toml -- --check` | Exit `0` |
| `cargo +stable-x86_64-pc-windows-msvc test --workspace` | Exit `0` — **63 passed; 0 failed** |
| `cargo +stable-x86_64-pc-windows-msvc test --manifest-path apps/audionia-android/Cargo.toml --lib` | Exit `0` — **5 passed; 0 failed** |
| `packaging/windows/build-windows-release.ps1` | Exit `0` (`3m 57s`) |
| `dist/Audionia-0.1.0-win64/audionia-desktop.exe` | `38,567,936` bytes (`36.78 MB`) |
| `dist/Audionia-0.1.0-win64-portable.zip` | `15,859,066` bytes (`15.12 MB`) |
| Release `--smoke-test` (isolated temp DB) | Exit `0`, **`415.1 ms`** |
| Live release GUI `--software` (3s check) | `GUI_ALIVE=true`, `PID=24600`, Working Set & Peak **`39.15 MB`** |
| Em-dash (`—`) scan in `apps/audionia-desktop` | Zero found |

### Release SHA-256 Checksums
- `Audionia-0.1.0-win64/audionia-desktop.exe`: `a5d75430793feed991e5c1c09dd070fd832a043971280e8f49c9c66aa6781df3`
- `Audionia-0.1.0-win64/audionia.ico`: `a05e734e7de9e61eebc5a8d29bc9657a35e6df1ecf68c9320f66fce0d6f47c91`
- `Audionia-0.1.0-win64-portable.zip`: `26be95ce2f78b30366b23caed778f67185cbe0d30c81e8c258ef95d30885a13b`

## 3. Remaining Open Items (Honest Accounting)
- **Inno Setup `.exe` installer:** `NOT VERIFIED` (`iscc` is not installed on this build machine; `packaging/windows/audionia.iss` and PowerShell installer/uninstaller are ready).
- **Interactive manual GUI click-through QA:** `NOT VERIFIED` (automated smoke-test, live GUI launch, and real Android launch screenshots verified; full human click-through across all views/breakpoints remains open).
- **PDF raster rendering:** `lopdf` handles text extraction and scanned-PDF detection; raster rendering (e.g., PDFium) remains future work.
