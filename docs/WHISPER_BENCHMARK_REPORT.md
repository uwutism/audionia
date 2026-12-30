# Whisper.cpp Speech Benchmark Report (Stage 11)

**Status:** `VERIFIED`  
**Date:** `2026-12-24` (`2026-12-24T08:41:51Z`)  
**Raw results:** [whisper_results.json](file:///F:/Audionia/benchmarks/whisper_results.json)  
**Benchmark script:** [run_whisper_benchmark.ps1](file:///F:/Audionia/benchmarks/run_whisper_benchmark.ps1)  
**Scorer script:** [score_whisper.py](file:///F:/Audionia/benchmarks/score_whisper.py)  
**Fixtures:** [fixtures.json](file:///F:/Audionia/benchmarks/fixtures.json)

---

## 1. Environment & Artifacts

| Item | Exact Observed Value |
| --- | --- |
| OS | `Microsoft Windows NT 10.0.26300.0` |
| CPU | `AMD Ryzen 5 7500F 6-Core Processor` (6C / 12T) |
| Total RAM | `31.6 GB` |
| `ffmpeg` | `D:\AI\tools\ffmpeg-master-latest-win64-gpl\bin\ffmpeg.exe` |
| `python` | `C:\Users\alex-\AppData\Local\Programs\Python\Python313\python.exe` |
| `whisper.cpp` release | `b5907` (`whisper-bin-x64.zip`, `9,168,428` bytes) |
| Backend / threads | CPU (`-t 4`) |
| Model | `ggml-tiny.bin` (`f16` standard unquantized tiny, `77,691,713` bytes / `74.09 MB`, MIT) |
| Model source | `https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin` |
| EN voice (SAPI) | `Microsoft Zira Desktop` (`en-US`) |
| RU voice (SAPI) | `Microsoft Irina Desktop` (`ru-RU`) |
| Audio format | 16 kHz, mono, 16-bit signed PCM WAV (`-ar 16000 -ac 1 -c:a pcm_s16le`) |

> **Release discovery note:** `https://api.github.com/repos/ggml-org/whisper.cpp/releases/latest` returned source tag `v1.9.6` with **no attached binary assets**. Prebuilt Windows x64 CPU binaries (`whisper-bin-x64.zip`) are published on `b####` release tags; `run_whisper_benchmark.ps1` scans the 15 newest releases and selects the latest one with `whisper-bin-x64.zip` (`b5907`).

---

## 2. Reproduction Commands

```powershell
# Full run (downloads binary + model if missing, generates WAVs if missing, runs all 6 tests)
powershell -NoProfile -ExecutionPolicy Bypass -File F:\Audionia\benchmarks\run_whisper_benchmark.ps1

# Optional flags:
#   -Threads 4
#   -ForceDownload
#   -ForceRegenerateAudio
```

Caches (`benchmarks/cache/`, `benchmarks/audio_tmp/`) are gitignored in `.gitignore`. All 6 runs completed with `exit_code = 0`.

---

## 3. Benchmark Results

| Run ID | Fixture | Req. Lang | Det. Lang | Audio (s) | Wall Clock (s) | RTF (`proc/audio`) | Peak RAM (MB) | Ref Words | Hyp Words | Levenshtein Edits | WER | Word Acc. (approx) | Jaccard | Segments |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `en_short_en` | `en_short` | `en` | `en` | 14.042 | 0.9768 | 0.0696 | 193.31 | 35 | 35 | 1 | 2.86% | 97.14% | 0.9375 | 2 |
| `en_long_en` | `en_long` | `en` | `en` | 56.559 | 2.6629 | 0.0471 | 245.16 | 154 | 155 | 6 | 3.90% | 96.10% | 0.9076 | 10 |
| `ru_short_ru` | `ru_short` | `ru` | `ru` | 17.751 | 0.8698 | 0.0490 | 195.12 | 29 | 32 | 8 | 27.59% | 72.41% | 0.6667 | 3 |
| `ru_long_ru` | `ru_long` | `ru` | `ru` | 71.878 | 3.5246 | 0.0490 | 295.60 | 126 | 125 | 35 | 27.78% | 72.22% | 0.5912 | 20 |
| `en_short_auto` | `en_short` | `auto` | `en` | 14.042 | 0.9082 | 0.0647 | 193.24 | 35 | 35 | 1 | 2.86% | 97.14% | 0.9375 | 2 |
| `ru_short_auto` | `ru_short` | `auto` | `ru` | 17.751 | 1.0612 | 0.0598 | 194.17 | 29 | 32 | 8 | 27.59% | 72.41% | 0.6667 | 3 |

### Auto-Detection Log Probabilities

- `en_short_auto`: `whisper_full_with_state: auto-detected language: en (p = 0.998730)`
- `ru_short_auto`: `whisper_full_with_state: auto-detected language: ru (p = 0.991475)`

### Russian `ё` -> `е` Folded Scoring

| Run ID | Strict WER | `ё`-Folded WER | Strict Jaccard | `ё`-Folded Jaccard | Edits (Strict -> Folded) |
| --- | ---: | ---: | ---: | ---: | --- |
| `ru_short_ru` | 27.59% | 27.59% | 0.6667 | 0.6667 | 8 -> 8 |
| `ru_long_ru` | 27.78% | 24.60% | 0.5912 | 0.6391 | 35 -> 31 |

### Error Analysis (Real Observed Outputs)

- **English (`ggml-tiny.bin`)** is accurate and fast (~14-21× faster than real time on 4 CPU threads):
  - `en_short_en`: only 1 edit (`Twelve` -> `12`). Abbreviations and years (`Dr.`, `1984`) were preserved verbatim.
  - `en_long_en`: 6 edits (`One` -> `1`, `past eleven` -> `passed 11`, `shortwave` -> `short wave`, `buoy` -> `boole`).
- **Russian (`ggml-tiny.bin`)** is equally fast (~17-20× faster than real time), but has substantially higher WER (~25-28%) on synthetic SAPI speech:
  - Number formatting differences (`1984` -> `1,984`, `1968` -> `1,960-8`, `двенадцать` -> `12`, `семь` -> `7`).
  - `ё` normalization omissions (`жёлтые` -> `желты и`, `лёгкий` -> `легкий`, `тёплый` -> `теплый`, `днём` -> `днем`).
  - Compound/boundary splits and lexical errors (`осеннем` -> `осеньнем`, `листья` -> `листия`, `над лесом` -> `надлесом`, `настольной` -> `на стольной`, `рукописей` -> `рук и письей`, `проветрить зал` -> `править ридзал`).
- **Caveat:** Audio fixtures were generated with Windows SAPI TTS voices (`Microsoft Zira Desktop`, `Microsoft Irina Desktop`), not human audiobook narrators. Human speech with room reverb, music intros, or varied pacing may change both WER and segmentation boundaries.

---

## 4. ASR Segment Timestamps vs. Word-Level Forced Alignment

> **IMPORTANT:** All timestamps emitted by `whisper-cli.exe -oj` in this benchmark are **ASR segment timestamps** (`transcription[].offsets.{from, to}` in milliseconds), **NOT** word-level forced alignment.

Observed segment durations:
- `en_short_en`: 2 segments (`0..6080 ms`, `6800..13280 ms` — **6.08 s to 6.48 s** each)
- `en_long_en`: 10 segments (**4.16 s to 7.36 s** each); splits mid-sentence (e.g., `"checked her pocket"` | `"watch against the station clock."`)
- `ru_short_ru`: 3 segments (**3.24 s to 8.76 s** each)
- `ru_long_ru`: 20 segments (**1.00 s to 6.08 s** each)

Consequences for Audionia:
1. Segment timestamps are suitable for **coarse paragraph/clause navigation and chapter-level sync anchoring**.
2. They are **not** suitable for tight word-by-word karaoke highlighting without an additional alignment step (e.g., token-level timestamps / DTW via `whisper.cpp`, or a dedicated forced aligner against canonical EPUB/FB2 text).
3. Canonical book text should always be preserved for display; ASR output is only an alignment bridge and must not overwrite user-visible prose.

---

## 5. Confidence & Low-Confidence Fallback Notes

- `whisper-cli.exe -oj` does **not** emit per-segment confidence scores (`has_per_segment_confidence: false` on all 6 runs).
- `audionia-sync::asr::parse_whisper_json` currently assigns a constant `confidence: 0.85` to every parsed segment ([asr.rs](file:///F:/Audionia/crates/audionia-sync/src/asr.rs#L206-L211)).
- Real per-token probabilities require either `-ojf` (full JSON output) or decoder log-prob extraction. Until that is implemented, downstream consumers must **not** treat `0.85` as a calibrated model probability.
- Low-confidence fallback policy for Russian / noisy audio:
  - Normalize `ё` -> `е` and digit/word numerals during book-to-ASR alignment.
  - Detect high edit distance or low Jaccard similarity against the canonical book text and fall back gracefully to coarser segment/paragraph anchoring rather than jumping to spurious positions.
  - Offer larger multilingual models (`ggml-base.bin` / `ggml-small.bin`) as an optional download for Russian and non-English audiobooks.

---

## 6. Schema Compatibility with `audionia-sync`

Inspected read-only: [crates/audionia-sync/src/asr.rs](file:///F:/Audionia/crates/audionia-sync/src/asr.rs#L174-L216).

- `parse_whisper_json` deserializes:
  - `WhisperJsonRoot { transcription: Vec<WhisperJsonSegment> }`
  - `WhisperJsonSegment { offsets: WhisperJsonOffsets, text: String }`
  - `WhisperJsonOffsets { from: u64, to: u64 }`
- Observed top-level keys from `whisper-cli.exe` (`b5907`, `-oj`):
  `["model", "params", "result", "systeminfo", "transcription"]`
- Verification result across all 6 runs: **`compatible: true`, 0 schema errors**.
  - Every `transcription[i].offsets.from` and `to` is a non-negative integer in milliseconds with `to >= from`.
  - Every `transcription[i].text` is a string.
  - Minor gaps (non-breaking due to `serde` ignoring unknown fields by default):
    - `result.language` (`"en"` / `"ru"`) is emitted by `whisper-cli` but currently unused by `parse_whisper_json`.
    - Per-segment confidence is absent in `-oj`; `parse_whisper_json` hardcodes `0.85`.

---

## 7. Stage 12 Comparison: `ggml-tiny.bin` vs. `ggml-base.bin`

**Date:** `2026-12-24` (`2026-12-24T08:53:06Z`)  
**Status:** `VERIFIED`  
**Raw `ggml-base.bin` results:** [whisper_base_results.json](file:///F:/Audionia/benchmarks/whisper_base_results.json)  
**Raw `ggml-tiny.bin` results (preserved):** [whisper_results.json](file:///F:/Audionia/benchmarks/whisper_results.json)

### Model & Runtime Overhead

| Metric | `ggml-tiny.bin` | `ggml-base.bin` | Delta |
| --- | ---: | ---: | ---: |
| Model file size (bytes) | `77,691,713` | `147,951,465` | `+70,259,752` (`1.90×`) |
| Model file size (MiB) | `74.09 MB` | `141.10 MB` | `+67.01 MB` |
| License / source | MIT (`whisper.cpp` HF) | MIT (`whisper.cpp` HF) | — |
| Backend / threads | CPU (`-t 4`), `b5907` | CPU (`-t 4`), `b5907` | identical |
| Peak RAM range across 6 runs | `193.24`–`295.60 MB` | `301.67`–`404.16 MB` | `~+109 MB` |
| `audionia-sync` schema compatible | `true` (6/6, 0 errors) | `true` (6/6, 0 errors) | identical |
| Per-segment confidence in `-oj` | `false` | `false` | identical |

Model URL: `https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin`

### Exact Reproduction Command

```powershell
# Run ggml-base.bin only without overwriting existing ggml-tiny.bin results
powershell -NoProfile -ExecutionPolicy Bypass -File F:\Audionia\benchmarks\run_whisper_benchmark.ps1 -IncludeBaseModel -SkipTinyWhenBase

# Or run both ggml-tiny.bin (whisper_results.json) and ggml-base.bin (whisper_base_results.json)
powershell -NoProfile -ExecutionPolicy Bypass -File F:\Audionia\benchmarks\run_whisper_benchmark.ps1 -IncludeBaseModel
```

### Side-by-Side Results (`whisper-cli.exe` `b5907`, CPU `-t 4`)

| Run ID | Fixture | Audio (s) | Model | Wall (s) | RTF | Peak RAM (MB) | WER | `ё`-Folded WER | Jaccard | `ё`-Folded Jaccard | Segments | Schema OK |
| --- | --- | ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :---: |
| `en_short_en` | `en_short` | 14.042 | `tiny` | 0.9768 | 0.0696 | 193.31 | 2.86% | 2.86% | 0.9375 | 0.9375 | 2 | `true` |
| `en_short_en` | `en_short` | 14.042 | `base` | 1.2217 | 0.0870 | 302.29 | 2.86% | 2.86% | 0.9375 | 0.9375 | 3 | `true` |
| `en_long_en` | `en_long` | 56.559 | `tiny` | 2.6629 | 0.0471 | 245.16 | 3.90% | 3.90% | 0.9076 | 0.9076 | 10 | `true` |
| `en_long_en` | `en_long` | 56.559 | `base` | 3.9522 | 0.0699 | 377.12 | 1.30% | 1.30% | 0.9652 | 0.9652 | 8 | `true` |
| `ru_short_ru` | `ru_short` | 17.751 | `tiny` | 0.8698 | 0.0490 | 195.12 | 27.59% | 27.59% | 0.6667 | 0.6667 | 3 | `true` |
| `ru_short_ru` | `ru_short` | 17.751 | `base` | 1.2967 | 0.0730 | 303.05 | 24.14% | 20.69% | 0.5882 | 0.6364 | 2 | `true` |
| `ru_long_ru` | `ru_long` | 71.878 | `tiny` | 3.5246 | 0.0490 | 295.60 | 27.78% | 24.60% | 0.5912 | 0.6391 | 20 | `true` |
| `ru_long_ru` | `ru_long` | 71.878 | `base` | 4.9656 | 0.0691 | 404.16 | 17.46% | 12.70% | 0.7287 | 0.8130 | 20 | `true` |
| `en_short_auto` | `en_short` | 14.042 | `tiny` | 0.9082 | 0.0647 | 193.24 | 2.86% | 2.86% | 0.9375 | 0.9375 | 2 | `true` |
| `en_short_auto` | `en_short` | 14.042 | `base` | 1.7008 | 0.1211 | 301.67 | 2.86% | 2.86% | 0.9375 | 0.9375 | 3 | `true` |
| `ru_short_auto` | `ru_short` | 17.751 | `tiny` | 1.0612 | 0.0598 | 194.17 | 27.59% | 27.59% | 0.6667 | 0.6667 | 3 | `true` |
| `ru_short_auto` | `ru_short` | 17.751 | `base` | 1.7211 | 0.0970 | 302.16 | 24.14% | 20.69% | 0.5882 | 0.6364 | 2 | `true` |

### `ggml-base.bin` Auto-Detection Log Probabilities

- `en_short_auto`: `whisper_full_with_state: auto-detected language: en (p = 0.998889)` (vs. `tiny`: `0.998730`)
- `ru_short_auto`: `whisper_full_with_state: auto-detected language: ru (p = 0.997953)` (vs. `tiny`: `0.991475`)

### Key Takeaways

- **Russian accuracy improved substantially:** On `ru_long_ru`, strict WER fell from **27.78%** (35 edits) to **17.46%** (22 edits, **−10.32 pp**), and `ё`-folded WER fell from **24.60%** (31 edits) to **12.70%** (16 edits, **−11.90 pp**). `ё`-folded Jaccard rose from **0.6391** to **0.8130**. On `ru_short_ru`, strict WER dropped **27.59% -> 24.14%** and `ё`-folded WER dropped **27.59% -> 20.69%** (while Jaccard dipped due to `времени и ночном` -> `время не иначном`).
- **English long accuracy improved:** On `en_long_en`, WER dropped **3.90% -> 1.30%** (6 -> 2 edits) and Jaccard rose **0.9076 -> 0.9652**. `en_short_en` remained identical at 1 edit (`Twelve` -> `12`).
- **Speed remains well below real time:** `ggml-base.bin` ran at **RTF `0.0691`–`0.0870`** (~11.5–14.5× faster than real time with explicit `-l`) and **RTF `0.0970`–`0.1211`** with `-l auto`, for only **~1.25–1.5×** more wall time and **~+109 MB** peak RAM over `ggml-tiny.bin`.
- **Recommendation for Audionia:** Keep `ggml-tiny.bin` (`74.09 MB`) as the fast minimal default for English if download size is tight, and strongly recommend `ggml-base.bin` (`141.10 MB`) for Russian and multilingual audiobooks where the **~12 pp `ё`-folded WER reduction** easily outweighs `+67 MB` on disk and `+109 MB` peak RAM.
- **Same caveats apply:** Audio fixtures are Windows SAPI TTS (`Microsoft Zira Desktop`, `Microsoft Irina Desktop`), and `-oj` timestamps remain ASR segment-level offsets without per-segment confidence scores.
