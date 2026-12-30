# Audio Engine Specification

The Audio Engine (`crates/audionia-audio`) isolates codec decoding, playback control, seeking, speed adjustment, and sleep timers from the UI and library database.

## Codec Support Matrix (Planned Implementation: Stage 4)

| Format | Container / Codec | Desktop Plan | Android Plan | Known Limitations |
|---|---|---|---|---|
| **MP3** | MPEG Layer III | `symphonia` | `symphonia` / `MediaPlayer` | VBR duration fallback needed when Xing/VBRI headers are absent. |
| **M4B** | MP4 / AAC + chapters | `symphonia` + MP4 `chpl` parser | `symphonia` / `MediaPlayer` + chapter parser | Encrypted/DRM `.m4b` files (e.g., FairPlay/AAX) are out of scope. |
| **M4A** | MP4 / AAC or ALAC | `symphonia` | `symphonia` / `MediaPlayer` | ALAC feature check during Stage 4. |
| **FLAC** | FLAC lossless | `symphonia` | `symphonia` / `MediaPlayer` | Full lossless seeking supported. |
| **OGG** | Ogg Vorbis | `symphonia` | `symphonia` / `MediaPlayer` | Native Rust decode. |
| **OPUS** | Ogg / WebM Opus | External Opus decoder evaluation (`audiopus`/libopus) | Android native `MediaCodec` / Opus support | `symphonia 0.5.5` does **not** ship a built-in Opus decoder; Stage 4 will integrate a dedicated decoder or explicitly document fallback limits. |

## `AudioDecoder` Abstraction

Defined in `crates/audionia-audio/src/lib.rs`:

- `open(&mut self, path: &Path) -> Result<AudioFormatInfo, AudioError>`
- `decode_next_packet(&mut self) -> Result<Option<AudioPacket>, AudioError>`
- `seek_ms(&mut self, position_ms: u64) -> Result<u64, AudioError>`
- `format_info(&self) -> Option<AudioFormatInfo>`

## Player Behavior Requirements

- Play / pause / stop / resume.
- Previous / next chapter navigation.
- Relative seek: default backward 15 seconds (`DEFAULT_SEEK_BACK_MS`), forward 30 seconds (`DEFAULT_SEEK_FORWARD_MS`), clamped safely to `0..=duration_ms`.
- Playback speed validated and clamped to `0.5x..=3.0x` (`PlaybackSpeed`).
- Sleep timer (`Off`, `Minutes(u32)`, `EndOfChapter`).
- Persistent playback position saved independently of reading progress.
- Android foreground `MediaSession`, lock-screen controls, `AudioFocus` management, headphone disconnect handling, and interruption recovery (Stage 9).
