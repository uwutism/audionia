use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::LibraryError;

/// Maximum permitted cover image size (16 MB).
pub const MAX_COVER_BYTES: usize = 16 * 1024 * 1024;

const FOLDER_COVER_NAMES: &[&str] = &[
    "cover.jpg",
    "folder.jpg",
    "front.jpg",
    "cover.jpeg",
    "folder.jpeg",
    "front.jpeg",
    "cover.png",
    "folder.png",
    "front.png",
];

/// Validates PNG, JPEG, or WebP magic bytes and returns the canonical MIME type.
pub fn detect_cover_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes[..8] == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A] {
        Some("image/png")
    } else if bytes.len() >= 3 && bytes[..3] == [0xFF, 0xD8, 0xFF] {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Validates cover bytes against the 16 MB size cap and supported image magic bytes.
pub fn validate_cover_bytes(bytes: &[u8]) -> Result<&'static str, LibraryError> {
    if bytes.len() > MAX_COVER_BYTES {
        return Err(LibraryError::InvalidCover(format!(
            "cover image exceeds 16 MB limit ({} bytes)",
            bytes.len()
        )));
    }
    detect_cover_mime(bytes).ok_or_else(|| {
        LibraryError::InvalidCover("unsupported or invalid image magic bytes".into())
    })
}

/// Looks for a conventional folder cover image (`cover.jpg`, `folder.jpg`, `front.jpg`,
/// `cover.png`, `folder.png`, `front.png`, and `.jpeg` variants) without modifying the folder.
pub fn find_folder_cover(dir: &Path) -> Option<(Vec<u8>, &'static str)> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if let Some(rank) = FOLDER_COVER_NAMES.iter().position(|n| *n == name) {
            candidates.push((rank, path));
        }
    }
    candidates.sort_by_key(|(rank, _)| *rank);

    for (_, path) in candidates {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.len() == 0 || meta.len() > MAX_COVER_BYTES as u64 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if let Ok(mime) = validate_cover_bytes(&bytes) {
            return Some((bytes, mime));
        }
    }
    None
}

/// Caches validated cover bytes deterministically inside `covers_dir` keyed by SHA-256 prefix.
/// Never touches original user media folders.
pub fn cache_cover_bytes(
    covers_dir: &Path,
    bytes: &[u8],
    mime: &str,
) -> Result<PathBuf, LibraryError> {
    let detected_mime = validate_cover_bytes(bytes)?;
    let ext = mime_to_ext(detected_mime)
        .or_else(|| mime_to_ext(mime))
        .unwrap_or("bin");

    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let hash_hex = hex::encode(hasher.finalize());
    let file_name = format!("{}.{ext}", &hash_hex[..24]);

    std::fs::create_dir_all(covers_dir)?;
    let target = covers_dir.join(file_name);
    if target.exists() {
        return Ok(target);
    }

    let tmp_name = format!("{}.{}.tmp", &hash_hex[..24], uuid::Uuid::new_v4());
    let tmp_path = covers_dir.join(tmp_name);
    std::fs::write(&tmp_path, bytes)?;
    if let Err(err) = std::fs::rename(&tmp_path, &target) {
        let _ = std::fs::remove_file(&tmp_path);
        if target.exists() {
            return Ok(target);
        }
        return Err(LibraryError::Io(err));
    }

    Ok(target)
}

fn mime_to_ext(mime: &str) -> Option<&'static str> {
    match mime.trim().to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/png" => Some("png"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN_PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0];
    const MIN_JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10];
    const MIN_WEBP: &[u8] = b"RIFF\x24\x00\x00\x00WEBP";

    #[test]
    fn validates_magic_bytes_and_rejects_invalid_or_oversized() {
        assert_eq!(validate_cover_bytes(MIN_PNG).unwrap(), "image/png");
        assert_eq!(validate_cover_bytes(MIN_JPEG).unwrap(), "image/jpeg");
        assert_eq!(validate_cover_bytes(MIN_WEBP).unwrap(), "image/webp");
        assert!(validate_cover_bytes(b"not an image").is_err());

        let mut oversized = vec![0u8; MAX_COVER_BYTES + 1];
        oversized[..8].copy_from_slice(&MIN_PNG[..8]);
        assert!(validate_cover_bytes(&oversized).is_err());
    }

    #[test]
    fn finds_and_caches_folder_cover_deterministically() {
        let base =
            std::env::temp_dir().join(format!("audionia_cover_test_{}", uuid::Uuid::new_v4()));
        let book_dir = base.join("book");
        let cache_dir = base.join("cache");
        std::fs::create_dir_all(&book_dir).unwrap();
        std::fs::write(book_dir.join("front.png"), MIN_PNG).unwrap();

        let (bytes, mime) = find_folder_cover(&book_dir).expect("should find front.png");
        assert_eq!(mime, "image/png");
        let p1 = cache_cover_bytes(&cache_dir, &bytes, mime).unwrap();
        let p2 = cache_cover_bytes(&cache_dir, &bytes, mime).unwrap();
        assert_eq!(p1, p2);
        assert!(p1.exists());
        assert_eq!(p1.extension().and_then(|s| s.to_str()), Some("png"));

        let _ = std::fs::remove_dir_all(&base);
    }
}
