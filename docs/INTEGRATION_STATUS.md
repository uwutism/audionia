# Integration Status

Last updated: 2026-12-24 (Stage 12 complete)

| Crate / App | Status | Tests |
|---|---|---|
| `crates/audionia-domain` | Stage 8 models + `ShortcutBindings` (`#[serde(default)]`) | 3 passed |
| `crates/audionia-db` | Migration `0002_stage8_stats_queue.sql` + upgrade test | 9 passed |
| `crates/audionia-formats` | `TXT`/`FB2`/`EPUB`/`PDF` + `Lofty`/MP4 `chpl` | 9 passed |
| `crates/audionia-audio` | `symphonia 0.6.1` + `symphonia-opus 0.1.3` + EOF seek fix | 11 passed |
| `crates/audionia-library` | Stage 2 complete | 11 passed |
| `crates/audionia-sync` | Real `whisper.cpp b5907` (`tiny` + `base`) JSON compatibility verified | 10 passed |
| `crates/audionia-app` | `BookmarkService`, `StatsService`, `QueueService` integrated | 3 passed |
| `apps/audionia-desktop` | EN/RU `Strings`, Stage 8 UI wired, release `36.78 MB`, portable zip `15.12 MB`, GUI RAM `39.15 MB` | 7 passed + smoke (`415.1 ms`) |
| `apps/audionia-android` | `app-debug.apk` (`16.84 MB`), insets + nav + EN/RU verified on real `ZTE_Blade_V10_Vita_RU` (`PID=4296`) | 5 host tests |

Total workspace tests: **63 passed; 0 failed**. Android host unit tests: **5 passed; 0 failed**. Formatting: `FMT_ROOT=0`, `FMT_ANDROID=0`.
