# Dependency Evaluation

Audionia prioritizes offline-first operation, cross-platform support (Windows 11 + Android), minimal dependency surface, clear licensing, and compatibility with the verified local Rust toolchain.

## 1. UI Framework

| Candidate | Windows | Android | Adaptive Layouts | Typography & Performance | License | Verdict |
|---|---|---|---|---|---|---|
| **Slint 1.19.1** | Excellent (Skia D3D12 + software fallback) | Supported (`backend-android-activity-06`), proven locally in Harmonia | Good via responsive properties and reusable components | GPU-accelerated Skia, crisp text, low RAM | GPLv3 (commercial option available) | **Selected** |
| Iced | Good (wgpu) | Experimental / limited native packaging | Moderate | Good | MIT | Rejected (immature Android story) |
| Dioxus | Good (WebView2) | Mobile requires WebView overhead | Good (CSS) | Heavy memory footprint for large ebooks/WebView | MIT / Apache-2.0 | Rejected (heavier runtime, less native audio/Skia integration) |

## 2. Database Layer

| Candidate | Async / Sync | Migrations | Android Cross-Compile | License | Verdict |
|---|---|---|---|---|---|
| **sqlx 0.9.1 (sqlite)** | Async native (`runtime-tokio`) | Embedded compile-time `sqlx::migrate!` | Supported via bundled SQLite | MIT / Apache-2.0 | **Selected** (already cached locally & proven in Harmonia) |
| rusqlite | Sync (requires worker pool) | Manual / external crate | Supported | MIT | Viable fallback if needed |

## 3. Audio Decoding & Metadata (Planned for Stage 4)

| Component | Choice | Rationale |
|---|---|---|
| Decoding | `symphonia 0.5.5` (MP3, AAC/M4A/M4B, FLAC, OGG/Vorbis, PCM/WAV) | Pure Rust, already cached locally, strong cross-platform Android/Windows support. |
| Opus | Evaluate `opus` / `audiopus` or Android native `MediaCodec` + pure-Rust fallback | Note: `symphonia 0.5.5` does not natively decode Opus without an external decoder. Documented honestly in `docs/AUDIO_ENGINE.md`. |
| Desktop Output | `rodio 0.23.0` (or `cpal` directly) | Cached locally; wrap behind `AudioDecoder` and playback service so it can be replaced if pitch-preserving time-stretching (e.g., `rubato`/WSOLA) is needed. |
| Metadata | `lofty 0.25.5` + custom MP4 `chpl` atom parser | `lofty` covers ID3/Vorbis/MP4 tags and embedded covers; M4B chapter atoms need dedicated parsing. |

## 4. Ebook Formats (Planned for Stage 3)

| Format | Planned Approach | Security / Quality Notes |
|---|---|---|
| EPUB | `zip` + `quick-xml 0.41.0` | Enforce archive path traversal check (`audionia-formats::validate_archive_entry_path`), entry size limits, and safe XML parsing. |
| FB2 | `quick-xml 0.41.0` + `encoding_rs 0.8.44` | Handle UTF-8, Windows-1251, KOI8-R; decode embedded base64 covers with strict size caps. |
| PDF | Evaluate `lopdf` (pure Rust text extraction) vs `pdfium-render` (rendering + extraction) | Must distinguish text-based PDFs from scanned image-only PDFs honestly. |
| TXT | `encoding_rs 0.8.44` + BOM/heuristic detection | UTF-8, UTF-16 LE/BE, Windows-1251 / legacy fallback. |

## 5. Offline Speech Recognition & Alignment (Planned for Stage 6)

See [SYNC_ENGINE.md](SYNC_ENGINE.md) for the full trade-off matrix between `whisper.cpp`, `sherpa-onnx`, and forced alignment.

## 6. Explicitly Excluded Dependencies

Audionia excludes `axum`, `reqwest`, `tokio-tungstenite`, cloud SDKs, analytics/telemetry crates, and authentication/account services.
