# Audionia Release Readiness Checklist

**Overall Verdict:** **BETA / RELEASE CANDIDATE** *(do not ship publicly until manual QA & signed installer items marked `NOT VERIFIED` are closed)*

| Criterion | Status | Evidence |
|---|---|---|
| Offline-first (zero server, accounts, cloud, telemetry) | **PASS** | Verified in `Cargo.toml` across all crates |
| `F:\Harmonia` untouched (READ-ONLY) | **PASS** | Never modified |
| Domain, DB (`0001 → 0002`), Formats, Library, Audio, Sync, App, Desktop & Android host tests | **PASS** | **63** workspace tests + **5** Android host tests (`0 failed`) |
| Native pure-Rust Opus decoding | **PASS** | `symphonia 0.6.1` + `symphonia-opus 0.1.3` (`codec_matrix_tests`) |
| Real `whisper.cpp` EN & RU benchmark (`ggml-tiny.bin` & `ggml-base.bin`) | **PASS** | [WHISPER_BENCHMARK_REPORT.md](WHISPER_BENCHMARK_REPORT.md) (12/12 runs exit 0; `ru_long_ru` `ё`-WER `12.70%` on `base`) |
| Bilingual EN/RU UI localization (Desktop + Android) | **PASS** | Desktop `Strings` global + SQLite persistence; Android `is-russian` + `SharedPreferences` + real-device screenshot |
| Windows release build + portable zip + install/upgrade/uninstall | **PASS** | `audionia-desktop.exe` (`36.78 MB`), portable zip (`15.12 MB`), smoke `415.1 ms`, GUI RAM `39.15 MB` |
| Inno Setup `.exe` installer | **NOT VERIFIED** | `iscc` not installed on build machine (`packaging/windows/audionia.iss` ready) |
| Android `arm64-v8a` APK real-device launch | **PASS** | `ZTE_Blade_V10_Vita_RU` (`PID=4296`, `815 ms`, 0 crashes) |
| Android UI inset & bottom nav layout | **PASS** | Fixed & verified visually in [android_device_stage12.png](screenshots/android_device_stage12.png) |
| Desktop Stage 8 UI controls (stats, queue, bookmark rename/export/import, shortcuts) | **PASS** | Wired in `apps/audionia-desktop`, verified by tests & `--smoke-test` |
| `cargo fmt --all -- --check` & Android `cargo fmt -- --check` | **PASS** | `FMT_ROOT=0`, `FMT_ANDROID=0` |
| Interactive manual GUI click-through QA (Win + Android) | **NOT VERIFIED** | Automated checks, live GUI launch, and real-device launch screenshots completed |
