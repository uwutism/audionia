use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;

use crate::align::TranscriptSegment;
use crate::SyncError;

/// Abstraction over local/offline speech-to-text backends.
pub trait AsrTranscriber: Send + Sync {
    fn id(&self) -> &'static str;

    fn model_version(&self) -> Option<&str> {
        None
    }

    fn transcribe_file(
        &self,
        audio_path: &Path,
        language: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<Vec<TranscriptSegment>, SyncError>;
}

/// Offline `whisper.cpp` CLI adapter.
///
/// Invokes a local `whisper.cpp` executable and parses its JSON (`-oj`) or SRT
/// output. Returns an honest [`SyncError::Provider`] if the binary, model, or
/// audio file does not exist or fails; never fabricates transcripts.
#[derive(Debug, Clone)]
pub struct WhisperCliTranscriber {
    pub binary_path: PathBuf,
    pub model_path: PathBuf,
    pub threads: u32,
}

impl WhisperCliTranscriber {
    pub fn new(binary_path: PathBuf, model_path: PathBuf, threads: u32) -> Self {
        Self {
            binary_path,
            model_path,
            threads: threads.max(1),
        }
    }
}

impl AsrTranscriber for WhisperCliTranscriber {
    fn id(&self) -> &'static str {
        "whisper_cpp_cli"
    }

    fn model_version(&self) -> Option<&str> {
        self.model_path.file_name().and_then(|n| n.to_str())
    }

    fn transcribe_file(
        &self,
        audio_path: &Path,
        language: Option<&str>,
        cancel: &AtomicBool,
    ) -> Result<Vec<TranscriptSegment>, SyncError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(SyncError::Cancelled);
        }
        if !self.binary_path.exists() {
            return Err(SyncError::Provider(format!(
                "whisper.cpp binary not found: {}",
                self.binary_path.display()
            )));
        }
        if !self.model_path.exists() {
            return Err(SyncError::Provider(format!(
                "whisper.cpp model not found: {}",
                self.model_path.display()
            )));
        }
        if !audio_path.exists() {
            return Err(SyncError::Provider(format!(
                "audio file not found: {}",
                audio_path.display()
            )));
        }

        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let prefix =
            std::env::temp_dir().join(format!("audionia-whisper-{}-{}", std::process::id(), stamp));
        let json_path = prefix.with_extension("json");
        let srt_path = prefix.with_extension("srt");

        let mut cmd = Command::new(&self.binary_path);
        cmd.arg("-m")
            .arg(&self.model_path)
            .arg("-f")
            .arg(audio_path)
            .arg("-t")
            .arg(self.threads.max(1).to_string())
            .arg("-oj")
            .arg("-of")
            .arg(&prefix)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());

        if let Some(lang) = language.map(str::trim).filter(|s| !s.is_empty()) {
            cmd.arg("-l").arg(lang);
        }

        let mut child = cmd.spawn().map_err(|e| {
            SyncError::Provider(format!(
                "failed to launch whisper.cpp binary '{}': {e}",
                self.binary_path.display()
            ))
        })?;

        // Poll child process so cooperative cancellation terminates it promptly.
        let status = loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&json_path);
                let _ = std::fs::remove_file(&srt_path);
                return Err(SyncError::Cancelled);
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => std::thread::sleep(Duration::from_millis(25)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = std::fs::remove_file(&json_path);
                    let _ = std::fs::remove_file(&srt_path);
                    return Err(SyncError::Provider(format!(
                        "failed waiting for whisper.cpp process: {e}"
                    )));
                }
            }
        };

        let result = if !status.success() {
            let mut stderr = String::new();
            if let Some(mut pipe) = child.stderr.take() {
                use std::io::Read;
                let _ = pipe.read_to_string(&mut stderr);
            }
            Err(SyncError::Provider(format!(
                "whisper.cpp exited with status {status}: {}",
                stderr.trim()
            )))
        } else if json_path.exists() {
            let raw = std::fs::read_to_string(&json_path).map_err(|e| {
                SyncError::Provider(format!("failed reading whisper.cpp JSON output: {e}"))
            })?;
            parse_whisper_json(&raw)
        } else if srt_path.exists() {
            let raw = std::fs::read_to_string(&srt_path).map_err(|e| {
                SyncError::Provider(format!("failed reading whisper.cpp SRT output: {e}"))
            })?;
            parse_srt(&raw)
        } else {
            Err(SyncError::Provider(
                "whisper.cpp succeeded but produced neither JSON nor SRT output".to_string(),
            ))
        };

        let _ = std::fs::remove_file(&json_path);
        let _ = std::fs::remove_file(&srt_path);
        result
    }
}

#[derive(Deserialize)]
struct WhisperJsonRoot {
    transcription: Vec<WhisperJsonSegment>,
}

#[derive(Deserialize)]
struct WhisperJsonSegment {
    offsets: WhisperJsonOffsets,
    text: String,
}

#[derive(Deserialize)]
struct WhisperJsonOffsets {
    from: u64,
    to: u64,
}

/// Parses `whisper.cpp` JSON output (`-oj`) into timestamped [`TranscriptSegment`]s.
pub fn parse_whisper_json(json_str: &str) -> Result<Vec<TranscriptSegment>, SyncError> {
    let parsed: WhisperJsonRoot = serde_json::from_str(json_str)
        .map_err(|e| SyncError::Provider(format!("invalid whisper.cpp JSON output: {e}")))?;

    let segments = parsed
        .transcription
        .into_iter()
        .filter_map(|seg| {
            let text = seg.text.trim().to_string();
            if text.is_empty() {
                return None;
            }
            let start_ms = seg.offsets.from;
            let end_ms = seg.offsets.to.max(start_ms);
            Some(TranscriptSegment {
                start_ms,
                end_ms,
                text,
                confidence: 0.85,
            })
        })
        .collect();

    Ok(segments)
}

/// Parses standard SubRip (`.srt`) timestamps and text into [`TranscriptSegment`]s.
pub fn parse_srt(srt_str: &str) -> Result<Vec<TranscriptSegment>, SyncError> {
    let mut segments = Vec::new();
    let normalized = srt_str.replace("\r\n", "\n");

    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if lines.is_empty() {
            continue;
        }
        let ts_idx = lines.iter().position(|l| l.contains("-->"));
        let Some(ts_idx) = ts_idx else {
            continue;
        };
        let (start_ms, end_ms) = parse_srt_range(lines[ts_idx])?;
        let text = lines[ts_idx + 1..].join(" ");
        let text = text.trim().to_string();
        if text.is_empty() {
            continue;
        }
        segments.push(TranscriptSegment {
            start_ms,
            end_ms: end_ms.max(start_ms),
            text,
            confidence: 0.85,
        });
    }

    Ok(segments)
}

fn parse_srt_range(line: &str) -> Result<(u64, u64), SyncError> {
    let (left, right) = line
        .split_once("-->")
        .ok_or_else(|| SyncError::Provider(format!("invalid SRT timestamp range: {line}")))?;
    let start_ms = parse_srt_timestamp(left.trim())?;
    let end_part = right.trim().split_whitespace().next().unwrap_or("");
    let end_ms = parse_srt_timestamp(end_part)?;
    Ok((start_ms, end_ms))
}

fn parse_srt_timestamp(raw: &str) -> Result<u64, SyncError> {
    // Expected format: HH:MM:SS,mmm (or HH:MM:SS.mmm)
    let (hms, ms_str) = raw
        .split_once(',')
        .or_else(|| raw.split_once('.'))
        .ok_or_else(|| SyncError::Provider(format!("invalid SRT timestamp: {raw}")))?;
    let mut parts = hms.split(':');
    let hours: u64 = parts
        .next()
        .ok_or_else(|| SyncError::Provider(format!("missing hours in SRT timestamp: {raw}")))?
        .parse()
        .map_err(|e| SyncError::Provider(format!("invalid hours in SRT timestamp '{raw}': {e}")))?;
    let minutes: u64 = parts
        .next()
        .ok_or_else(|| SyncError::Provider(format!("missing minutes in SRT timestamp: {raw}")))?
        .parse()
        .map_err(|e| {
            SyncError::Provider(format!("invalid minutes in SRT timestamp '{raw}': {e}"))
        })?;
    let seconds: u64 = parts
        .next()
        .ok_or_else(|| SyncError::Provider(format!("missing seconds in SRT timestamp: {raw}")))?
        .parse()
        .map_err(|e| {
            SyncError::Provider(format!("invalid seconds in SRT timestamp '{raw}': {e}"))
        })?;
    let millis: u64 = ms_str.parse().map_err(|e| {
        SyncError::Provider(format!("invalid millis in SRT timestamp '{raw}': {e}"))
    })?;

    Ok(((hours * 3600 + minutes * 60 + seconds) * 1000) + millis)
}
