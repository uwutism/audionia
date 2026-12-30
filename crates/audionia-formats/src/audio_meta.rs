use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use audionia_domain::{AudioChapter, AudioChapterId, AudioChapterSource, EditionId, MediaFormat};
use lofty::config::ParseOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::PictureType;
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey};

use crate::{detect_format, AudioMetadataExtractor, ExtractedMetadata, FormatError, ProbedAudio};

const MAX_COVER_BYTES: usize = 16 * 1024 * 1024;
const MAX_CHPL_BYTES: u64 = 1024 * 1024;
const MAX_MP4_DEPTH: usize = 8;

#[derive(Debug, Default, Clone, Copy)]
pub struct LoftyAudioMetadataExtractor;

impl AudioMetadataExtractor for LoftyAudioMetadataExtractor {
    fn probe_file(&self, path: &Path) -> Result<ProbedAudio, FormatError> {
        let format = detect_format(path)
            .ok_or_else(|| FormatError::UnsupportedFormat(path.display().to_string()))?;
        if !format.is_audiobook() {
            return Err(FormatError::UnsupportedFormat(format!(
                "expected audio format, got {}",
                format.as_str()
            )));
        }

        let tagged = Probe::open(path)
            .map_err(|e| FormatError::Parse(format!("cannot open audio file: {e}")))?
            .options(ParseOptions::new())
            .read()
            .map_err(|e| FormatError::Parse(format!("cannot parse audio file: {e}")))?;

        let props = tagged.properties();
        let duration_ms = props.duration().as_millis() as u64;
        let bitrate_kbps = props.audio_bitrate();
        let sample_rate_hz = props.sample_rate();
        let channels = props.channels().map(|c| c as u16);

        let mut metadata = ExtractedMetadata {
            duration_ms: Some(duration_ms),
            ..ExtractedMetadata::default()
        };

        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            metadata.title = tag
                .title()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if let Some(artist) = tag.artist() {
                let a = artist.trim();
                if !a.is_empty() {
                    metadata.authors.push(a.to_string());
                }
            }
            if let Some(album) = tag.album() {
                let al = album.trim();
                if !al.is_empty() {
                    metadata.series_name = Some(al.to_string());
                }
            }
            metadata.narrator = tag
                .get_string(ItemKey::Composer)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            metadata.description = tag
                .comment()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            metadata.language = tag
                .get_string(ItemKey::Language)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            metadata.published_year = tag.date().map(|d| d.year as i32);

            let pics = tag.pictures();
            let chosen = pics
                .iter()
                .find(|p| p.pic_type() == PictureType::CoverFront)
                .or_else(|| pics.first());
            if let Some(pic) = chosen {
                let data = pic.data();
                if !data.is_empty() && data.len() <= MAX_COVER_BYTES {
                    metadata.cover_bytes = Some(data.to_vec());
                    metadata.cover_mime = pic.mime_type().map(|m| m.as_str().to_string());
                }
            }
        }

        if metadata.cover_bytes.is_none() {
            let chosen = tagged
                .tags()
                .iter()
                .flat_map(|t| t.pictures())
                .find(|p| p.pic_type() == PictureType::CoverFront)
                .or_else(|| tagged.tags().iter().flat_map(|t| t.pictures()).next());
            if let Some(pic) = chosen {
                let data = pic.data();
                if !data.is_empty() && data.len() <= MAX_COVER_BYTES {
                    metadata.cover_bytes = Some(data.to_vec());
                    metadata.cover_mime = pic.mime_type().map(|m| m.as_str().to_string());
                }
            }
        }

        let chapters = if matches!(format, MediaFormat::M4b | MediaFormat::M4a) {
            extract_mp4_chpl_chapters(path, duration_ms).unwrap_or_default()
        } else {
            Vec::new()
        };

        Ok(ProbedAudio {
            format,
            metadata,
            duration_ms,
            bitrate_kbps,
            sample_rate_hz,
            channels,
            chapters,
        })
    }
}

/// Scans an MP4/M4B/M4A file for a Nero `chpl` chapter atom using bounded seeking.
pub fn extract_mp4_chpl_chapters(
    path: &Path,
    total_duration_ms: u64,
) -> Result<Vec<AudioChapter>, FormatError> {
    let mut file = File::open(path)?;
    let file_len = file.metadata()?.len();
    let edition_id = EditionId::new();
    let raw = scan_mp4_for_chpl(&mut file, 0, file_len, 0)?;
    Ok(build_audio_chapters(raw, total_duration_ms, edition_id))
}

fn scan_mp4_for_chpl(
    file: &mut File,
    start: u64,
    end: u64,
    depth: usize,
) -> Result<Vec<(u64, String)>, FormatError> {
    if depth > MAX_MP4_DEPTH || start >= end {
        return Ok(Vec::new());
    }

    let mut pos = start;
    while pos + 8 <= end {
        file.seek(SeekFrom::Start(pos))?;
        let mut header = [0u8; 8];
        if file.read_exact(&mut header).is_err() {
            break;
        }
        let size32 = u32::from_be_bytes([header[0], header[1], header[2], header[3]]);
        let atom_type = &header[4..8];

        let (atom_size, header_len): (u64, u64) = if size32 == 1 {
            if pos + 16 > end {
                break;
            }
            let mut ext = [0u8; 8];
            if file.read_exact(&mut ext).is_err() {
                break;
            }
            (u64::from_be_bytes(ext), 16)
        } else if size32 == 0 {
            (end - pos, 8)
        } else {
            (size32 as u64, 8)
        };

        if atom_size < header_len || pos.saturating_add(atom_size) > end {
            break;
        }

        let payload_start = pos + header_len;
        let payload_end = pos + atom_size;

        if atom_type == b"chpl" {
            let payload_len = payload_end - payload_start;
            if payload_len <= MAX_CHPL_BYTES && payload_len >= 5 {
                let mut buf = vec![0u8; payload_len as usize];
                file.seek(SeekFrom::Start(payload_start))?;
                file.read_exact(&mut buf)?;
                let parsed = parse_chpl_payload(&buf);
                if !parsed.is_empty() {
                    return Ok(parsed);
                }
            }
        } else if matches!(atom_type, b"moov" | b"udta" | b"ilst") {
            let found = scan_mp4_for_chpl(file, payload_start, payload_end, depth + 1)?;
            if !found.is_empty() {
                return Ok(found);
            }
        } else if atom_type == b"meta" && payload_start + 4 <= payload_end {
            // `meta` is a FullBox with a 4-byte version+flags header before child atoms.
            let found = scan_mp4_for_chpl(file, payload_start + 4, payload_end, depth + 1)?;
            if !found.is_empty() {
                return Ok(found);
            }
        }

        pos = payload_end;
    }

    Ok(Vec::new())
}

/// Parses the body of a Nero `chpl` FullBox (starting at the version byte).
pub(crate) fn parse_chpl_payload(payload: &[u8]) -> Vec<(u64, String)> {
    if payload.len() < 5 {
        return Vec::new();
    }
    let version = payload[0];
    let (count, mut cursor) = if version == 1 {
        if payload.len() < 9 {
            return Vec::new();
        }
        // version (1) + flags (3) + reserved (4) + count (1)
        (payload[8] as usize, 9)
    } else {
        // version (1) + flags (3) + count (1)
        (payload[4] as usize, 5)
    };

    let mut chapters = Vec::with_capacity(count.min(256));
    for _ in 0..count {
        if cursor + 9 > payload.len() {
            break;
        }
        let ts_bytes: [u8; 8] = payload[cursor..cursor + 8].try_into().unwrap();
        let timestamp_100ns = u64::from_be_bytes(ts_bytes);
        let start_ms = timestamp_100ns / 10_000;
        let title_len = payload[cursor + 8] as usize;
        cursor += 9;
        if cursor + title_len > payload.len() {
            break;
        }
        let title = String::from_utf8_lossy(&payload[cursor..cursor + title_len])
            .trim()
            .to_string();
        cursor += title_len;
        chapters.push((start_ms, title));
    }

    chapters
}

fn build_audio_chapters(
    raw: Vec<(u64, String)>,
    total_duration_ms: u64,
    edition_id: EditionId,
) -> Vec<AudioChapter> {
    let mut out = Vec::with_capacity(raw.len());
    for i in 0..raw.len() {
        let (start_ms, ref title) = raw[i];
        let end_ms = raw
            .get(i + 1)
            .map(|(next_start, _)| (*next_start).max(start_ms))
            .unwrap_or_else(|| total_duration_ms.max(start_ms));
        out.push(AudioChapter {
            id: AudioChapterId::new(),
            edition_id,
            media_asset_id: None,
            chapter_index: i as i32,
            title: if title.is_empty() {
                format!("Chapter {}", i + 1)
            } else {
                title.clone()
            },
            start_ms,
            end_ms,
            source: AudioChapterSource::Embedded,
        });
    }
    out
}
