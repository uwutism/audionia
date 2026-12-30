# Audionia Agent Tasks & File Ownership Matrix

## Completed Waves
- **Wave 1 (Stage 1 + Core Engines):** `ui-architect`, `database-engineer`, `ebook-reader-engineer`, `audio-engineer` — COMPLETE
- **Wave 2 (Stage 2 + Sync Core + Win32 Picker):** `library-engineer`, `sync-engineer`, `windows-qa-engineer` — COMPLETE
- **Wave 3 (Stages 3, 4, 5, 7 + Android Host Build):** `app-services-engineer`, `ui-integration-engineer`, `android-engineer` — COMPLETE
- **Wave 4 (Stage 11 Release Readiness):** `audio-agent`, `speech-benchmark-agent`, `db-stage8-agent`, `android-stage11-agent`, `windows-installer-agent` — COMPLETE

## Stage 12 Roster (Release Polish, Bilingual EN/RU & Beta Closure)

| Agent ID | Subagent Type | Role | Owned Files (Exclusive) | Forbidden Areas | Status |
|---|---|---|---|---|---|
| Desktop S12 | `desktop-stage12-agent` | Desktop EN/RU Localization & Stage 8 UI | `apps/audionia-desktop/**` | Other crates, `apps/audionia-android/**`, `F:\Harmonia` | **COMPLETE** |
| Android S12 | `android-stage12-agent` | Android Insets, Nav Layout & EN/RU + Device QA | `apps/audionia-android/**`, `docs/ANDROID_RUNTIME_TEST_REPORT.md`, `docs/screenshots/android_*.png` | Other crates, `apps/audionia-desktop/**`, `F:\Harmonia` | **COMPLETE** |
| Whisper S12 | `whisper-ru-benchmark-agent` | `ggml-base.bin` RU/EN Benchmark | `benchmarks/**`, `docs/WHISPER_BENCHMARK_REPORT.md` | `crates/**`, `apps/**`, `F:\Harmonia` | **COMPLETE** |
| Lead | Coordinator | Integration, `cargo fmt`, Tests, Release Build & Docs | `docs/STAGE_12_REPORT.md`, `docs/ROADMAP.md`, `docs/RELEASE_READINESS.md`, `docs/INTEGRATION_STATUS.md`, `docs/TECHNICAL_DEBT.md`, `docs/AGENT_TASKS.md` | `F:\Harmonia` | **COMPLETE** |
