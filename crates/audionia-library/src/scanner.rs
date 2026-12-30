use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use chrono::Utc;
use sha2::{Digest, Sha256};
use tracing::{debug, warn};
use walkdir::WalkDir;

use audionia_db::Database;
use audionia_domain::{
    AudioChapter, AudioChapterId, AudioChapterSource, Author, AuthorId, AuthorRole, Edition,
    EditionId, EditionKind, ImportJob, ImportJobId, ImportJobStatus, ImportJobType, LibraryRoot,
    LibraryRootId, MediaAsset, MediaAssetId, MediaFormat, Series, SeriesId, Work, WorkAuthor,
    WorkId,
};
use audionia_formats::{
    detect_format, parse_ebook, AudioMetadataExtractor, LoftyAudioMetadataExtractor,
};

use crate::covers::{cache_cover_bytes, find_folder_cover};
use crate::matcher::{EditionMatcher, MatchCandidate};
use crate::metadata_norm::{
    author_sort_name, infer_metadata_from_path, normalize_series_name, normalize_sort_title,
    split_author_names,
};
use crate::{
    is_ignored_directory, is_supported_media_file, DiscoveredMediaFile, LibraryError,
    LibraryScannerConfig,
};

const PARTIAL_HASH_CHUNK: u64 = 64 * 1024;

#[derive(Debug, Clone)]
pub struct ScanProgress {
    pub job_id: ImportJobId,
    pub root_id: LibraryRootId,
    pub discovered: usize,
    pub processed: usize,
    pub indexed: usize,
    pub skipped: usize,
    pub failed: usize,
    pub current_path: Option<PathBuf>,
    pub fraction: f32,
}

#[derive(Debug, Clone, Default)]
pub struct ScanReport {
    pub job_id: ImportJobId,
    pub root_id: LibraryRootId,
    pub discovered: usize,
    pub indexed: usize,
    pub skipped: usize,
    pub unavailable_marked: usize,
    pub merged_into_existing_work: usize,
    /// `(duplicate_path, original_path)` pairs sharing the same partial SHA-256 hash.
    pub duplicate_paths: Vec<(PathBuf, PathBuf)>,
    pub errors: Vec<(PathBuf, String)>,
    pub cancelled: bool,
}

/// Computes a fast partial SHA-256 content hash over the first 64 KB, last 64 KB,
/// and total file size without modifying the file.
pub fn compute_partial_sha256(path: &Path) -> Result<String, LibraryError> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; PARTIAL_HASH_CHUNK as usize];

    if size <= PARTIAL_HASH_CHUNK * 2 {
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
    } else {
        let mut remaining = PARTIAL_HASH_CHUNK as usize;
        while remaining > 0 {
            let to_read = remaining.min(buf.len());
            let n = file.read(&mut buf[..to_read])?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            remaining -= n;
        }
        file.seek(SeekFrom::End(-(PARTIAL_HASH_CHUNK as i64)))?;
        let mut tail_remaining = PARTIAL_HASH_CHUNK as usize;
        while tail_remaining > 0 {
            let to_read = tail_remaining.min(buf.len());
            let n = file.read(&mut buf[..to_read])?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            tail_remaining -= n;
        }
    }

    hasher.update(size.to_le_bytes());
    Ok(hex::encode(hasher.finalize()))
}

#[derive(Debug, Clone)]
struct ExistingWorkCache {
    work: Work,
    authors: Vec<String>,
    series_name: Option<String>,
    isbn: Option<String>,
    directory: Option<PathBuf>,
}

impl ExistingWorkCache {
    fn as_candidate(&self) -> MatchCandidate {
        MatchCandidate {
            title: self.work.title.clone(),
            authors: self.authors.clone(),
            series_name: self.series_name.clone(),
            series_index: self.work.series_index.clone(),
            language: self.work.language.clone(),
            isbn: self.isbn.clone(),
            directory: self.directory.clone(),
        }
    }
}

struct ScanCaches {
    authors_by_sort: HashMap<String, Author>,
    series_by_sort: HashMap<String, Series>,
    works: Vec<ExistingWorkCache>,
    seen_hashes: HashMap<String, PathBuf>,
    folder_covers: HashMap<PathBuf, Option<PathBuf>>,
}

impl ScanCaches {
    async fn load(db: &Database, existing_assets: &[MediaAsset]) -> Result<Self, LibraryError> {
        let mut authors_by_sort = HashMap::new();
        for author in db.list_authors().await? {
            authors_by_sort.insert(author.sort_name.clone(), author);
        }

        let mut series_by_sort = HashMap::new();
        let mut series_names_by_id = HashMap::new();
        for s in db.list_series().await? {
            series_names_by_id.insert(s.id, s.name.clone());
            series_by_sort.insert(s.sort_name.clone(), s);
        }

        let mut seen_hashes = HashMap::new();
        for asset in existing_assets {
            if let Some(hash) = &asset.content_hash {
                seen_hashes
                    .entry(hash.clone())
                    .or_insert_with(|| PathBuf::from(&asset.file_path));
            }
        }

        let mut works = Vec::new();
        for work in db.list_works().await? {
            let editions = db.list_editions_for_work(work.id).await?;
            if editions.is_empty() {
                continue;
            }
            let authors = db
                .list_authors_for_work(work.id)
                .await?
                .into_iter()
                .map(|(a, _)| a.name)
                .collect();
            let mut isbn = None;
            let mut directory = None;
            for ed in &editions {
                if isbn.is_none() && ed.isbn.is_some() {
                    isbn = ed.isbn.clone();
                }
                if directory.is_none() {
                    let assets = db.list_media_assets_for_edition(ed.id).await?;
                    for a in &assets {
                        if let Some(hash) = &a.content_hash {
                            seen_hashes
                                .entry(hash.clone())
                                .or_insert_with(|| PathBuf::from(&a.file_path));
                        }
                    }
                    if let Some(first) = assets.first() {
                        directory = Path::new(&first.file_path).parent().map(Path::to_path_buf);
                    }
                }
            }
            let series_name = work
                .series_id
                .and_then(|sid| series_names_by_id.get(&sid).cloned());
            works.push(ExistingWorkCache {
                work,
                authors,
                series_name,
                isbn,
                directory,
            });
        }

        Ok(Self {
            authors_by_sort,
            series_by_sort,
            works,
            seen_hashes,
            folder_covers: HashMap::new(),
        })
    }

    async fn get_or_create_author(
        &mut self,
        db: &Database,
        raw_name: &str,
    ) -> Result<Author, LibraryError> {
        let trimmed = raw_name.trim();
        let sort_name = author_sort_name(trimmed);
        if let Some(existing) = self.authors_by_sort.get(&sort_name) {
            return Ok(existing.clone());
        }
        let now = Utc::now();
        let author = Author {
            id: AuthorId::new(),
            name: trimmed.to_string(),
            sort_name: sort_name.clone(),
            biography: None,
            created_at: now,
            updated_at: now,
        };
        db.upsert_author(&author).await?;
        self.authors_by_sort.insert(sort_name, author.clone());
        Ok(author)
    }

    async fn get_or_create_series(
        &mut self,
        db: &Database,
        raw_name: &str,
    ) -> Result<Series, LibraryError> {
        let trimmed = raw_name.trim();
        let sort_name = normalize_series_name(trimmed);
        if let Some(existing) = self.series_by_sort.get(&sort_name) {
            return Ok(existing.clone());
        }
        let now = Utc::now();
        let series = Series {
            id: SeriesId::new(),
            name: trimmed.to_string(),
            sort_name: sort_name.clone(),
            description: None,
            created_at: now,
            updated_at: now,
        };
        db.upsert_series(&series).await?;
        self.series_by_sort.insert(sort_name, series.clone());
        Ok(series)
    }

    fn resolve_folder_cover(&mut self, dir: &Path, covers_dir: &Path) -> Option<String> {
        let entry = self
            .folder_covers
            .entry(dir.to_path_buf())
            .or_insert_with(|| {
                let (bytes, mime) = find_folder_cover(dir)?;
                cache_cover_bytes(covers_dir, &bytes, mime).ok()
            });
        entry.as_ref().map(|p| p.display().to_string())
    }

    fn record_hash(&mut self, hash: &str, path: &Path) -> Option<PathBuf> {
        if let Some(existing) = self.seen_hashes.get(hash) {
            if existing != path {
                return Some(existing.clone());
            }
            return None;
        }
        self.seen_hashes
            .insert(hash.to_string(), path.to_path_buf());
        None
    }

    fn find_matching_work(
        &self,
        matcher: &EditionMatcher,
        candidate: &MatchCandidate,
    ) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (idx, existing) in self.works.iter().enumerate() {
            let eval = matcher.evaluate(&existing.as_candidate(), candidate);
            if eval.should_auto_merge {
                match best {
                    None => best = Some((idx, eval.score)),
                    Some((_, best_score)) if eval.score > best_score => {
                        best = Some((idx, eval.score));
                    }
                    _ => {}
                }
            }
        }
        best.map(|(idx, _)| idx)
    }
}

pub struct LibraryScanner {
    config: LibraryScannerConfig,
    matcher: EditionMatcher,
}

impl Default for LibraryScanner {
    fn default() -> Self {
        Self::new(LibraryScannerConfig::default())
    }
}

impl LibraryScanner {
    pub fn new(config: LibraryScannerConfig) -> Self {
        Self {
            config,
            matcher: EditionMatcher::new(),
        }
    }

    pub fn discover_files(&self, root_path: &Path) -> Vec<DiscoveredMediaFile> {
        let mut walker = WalkDir::new(root_path).follow_links(self.config.follow_symlinks);
        if let Some(depth) = self.config.max_depth {
            walker = walker.max_depth(depth);
        }

        let mut files = Vec::new();
        for entry in walker
            .into_iter()
            .filter_entry(|e| {
                if e.depth() > 0 && e.file_type().is_dir() {
                    let name = e.file_name().to_string_lossy();
                    return !is_ignored_directory(&name);
                }
                true
            })
            .flatten()
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if !is_supported_media_file(path) {
                continue;
            }
            let Some(format) = detect_format(path) else {
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let modified_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
                .unwrap_or(0);

            files.push(DiscoveredMediaFile {
                path: path.to_path_buf(),
                format,
                file_size_bytes: meta.len(),
                modified_ns,
            });
        }

        files.sort_by(|a, b| a.path.cmp(&b.path));
        files
    }

    /// Incrementally scans a `LibraryRoot`, parsing ebooks and probing audiobooks into `db`
    /// without ever modifying, moving, or deleting original media files.
    pub async fn scan_root<F>(
        &self,
        db: &Database,
        root: &LibraryRoot,
        covers_dir: &Path,
        cancel: &AtomicBool,
        progress_cb: F,
    ) -> Result<ScanReport, LibraryError>
    where
        F: Fn(ScanProgress) + Send + Sync,
    {
        let root_path = Path::new(&root.path);
        if !root_path.exists() {
            return Err(LibraryError::NotFound(root.path.clone()));
        }
        if !root_path.is_dir() {
            return Err(LibraryError::NotADirectory(root.path.clone()));
        }

        let job_id = ImportJobId::new();
        let started_at = Utc::now();
        let mut job = ImportJob {
            id: job_id,
            job_type: ImportJobType::Scan,
            target_id: Some(root.id.to_string()),
            status: ImportJobStatus::Running,
            progress_fraction: 0.0,
            message: Some(format!("Scanning {}", root.display_name)),
            error_detail: None,
            created_at: started_at,
            updated_at: started_at,
        };
        db.upsert_import_job(&job).await?;

        let mut report = ScanReport {
            job_id,
            root_id: root.id,
            ..Default::default()
        };

        let discovered = self.discover_files(root_path);
        report.discovered = discovered.len();

        let root_assets = db.list_media_assets_for_root(root.id).await?;
        let all_assets = db.list_all_media_assets().await?;
        let mut existing_by_path: HashMap<String, MediaAsset> = all_assets
            .iter()
            .cloned()
            .map(|a| (a.file_path.clone(), a))
            .collect();

        let mut caches = ScanCaches::load(db, &all_assets).await?;
        let mut seen_paths = HashSet::new();

        // Partition ebooks and group audio files by parent directory.
        let mut ebooks = Vec::new();
        let mut audio_by_dir: BTreeMap<PathBuf, Vec<DiscoveredMediaFile>> = BTreeMap::new();
        for file in discovered {
            seen_paths.insert(normalize_path_str(&file.path));
            if file.format.is_ebook() {
                ebooks.push(file);
            } else {
                let parent = file
                    .path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| root_path.to_path_buf());
                audio_by_dir.entry(parent).or_default().push(file);
            }
        }

        let total = report.discovered;
        let mut processed = 0usize;

        // 1. Process ebooks individually.
        for file in ebooks {
            if cancel.load(Ordering::Relaxed) {
                report.cancelled = true;
                break;
            }
            let path_str = normalize_path_str(&file.path);
            if let Some(existing) = existing_by_path.get(&path_str) {
                if existing.file_size_bytes == file.file_size_bytes
                    && existing.modified_ns == file.modified_ns
                    && existing.is_available
                {
                    if existing.library_root_id != Some(root.id) {
                        let mut reclaimed = existing.clone();
                        reclaimed.library_root_id = Some(root.id);
                        reclaimed.updated_at = Utc::now();
                        db.upsert_media_asset(&reclaimed).await?;
                        existing_by_path.insert(path_str.clone(), reclaimed);
                    }
                    report.skipped += 1;
                    processed += 1;
                    emit_progress(&progress_cb, &report, processed, total, Some(&file.path));
                    continue;
                }
            }

            let res = self
                .index_ebook(
                    db,
                    root,
                    root_path,
                    covers_dir,
                    &file,
                    existing_by_path.get(&path_str),
                    &mut caches,
                    &mut report,
                )
                .await;
            if let Err(err) = res {
                warn!(path = %file.path.display(), error = %err, "failed to index ebook");
                report.errors.push((file.path.clone(), err.to_string()));
            } else {
                report.indexed += 1;
            }

            processed += 1;
            emit_progress(&progress_cb, &report, processed, total, Some(&file.path));
        }

        // 2. Process audio files (single vs multi-file folders).
        if !report.cancelled {
            for (dir, mut files) in audio_by_dir {
                if cancel.load(Ordering::Relaxed) {
                    report.cancelled = true;
                    break;
                }
                files.sort_by(|a, b| a.path.cmp(&b.path));

                if files.len() == 1 {
                    let file = &files[0];
                    let path_str = normalize_path_str(&file.path);
                    if let Some(existing) = existing_by_path.get(&path_str) {
                        if existing.file_size_bytes == file.file_size_bytes
                            && existing.modified_ns == file.modified_ns
                            && existing.is_available
                        {
                            if existing.library_root_id != Some(root.id) {
                                let mut reclaimed = existing.clone();
                                reclaimed.library_root_id = Some(root.id);
                                reclaimed.updated_at = Utc::now();
                                db.upsert_media_asset(&reclaimed).await?;
                                existing_by_path.insert(path_str.clone(), reclaimed);
                            }
                            report.skipped += 1;
                            processed += 1;
                            emit_progress(
                                &progress_cb,
                                &report,
                                processed,
                                total,
                                Some(&file.path),
                            );
                            continue;
                        }
                    }
                    let res = self
                        .index_single_audio(
                            db,
                            root,
                            root_path,
                            covers_dir,
                            file,
                            existing_by_path.get(&path_str),
                            &mut caches,
                            &mut report,
                        )
                        .await;
                    if let Err(err) = res {
                        warn!(path = %file.path.display(), error = %err, "failed to index audio");
                        report.errors.push((file.path.clone(), err.to_string()));
                    } else {
                        report.indexed += 1;
                    }
                    processed += 1;
                    emit_progress(&progress_cb, &report, processed, total, Some(&file.path));
                } else {
                    let all_unchanged = files.iter().all(|f| {
                        let key = normalize_path_str(&f.path);
                        existing_by_path.get(&key).is_some_and(|e| {
                            e.file_size_bytes == f.file_size_bytes
                                && e.modified_ns == f.modified_ns
                                && e.is_available
                        })
                    });
                    if all_unchanged {
                        for f in &files {
                            let key = normalize_path_str(&f.path);
                            if let Some(existing) = existing_by_path.get(&key) {
                                if existing.library_root_id != Some(root.id) {
                                    let mut reclaimed = existing.clone();
                                    reclaimed.library_root_id = Some(root.id);
                                    reclaimed.updated_at = Utc::now();
                                    db.upsert_media_asset(&reclaimed).await?;
                                    existing_by_path.insert(key, reclaimed);
                                }
                            }
                        }
                        report.skipped += files.len();
                        processed += files.len();
                        emit_progress(&progress_cb, &report, processed, total, Some(&dir));
                        continue;
                    }
                    let res = self
                        .index_multi_audio_folder(
                            db,
                            root,
                            root_path,
                            covers_dir,
                            &dir,
                            &files,
                            &existing_by_path,
                            &mut caches,
                            &mut report,
                        )
                        .await;
                    match res {
                        Ok(count) => report.indexed += count,
                        Err(err) => {
                            warn!(dir = %dir.display(), error = %err, "failed to index multi-audio folder");
                            report.errors.push((dir.clone(), err.to_string()));
                        }
                    }
                    processed += files.len();
                    emit_progress(&progress_cb, &report, processed, total, Some(&dir));
                }
            }
        }

        // 3. Mark missing files as unavailable (only on non-cancelled scan).
        if !report.cancelled {
            for asset in &root_assets {
                if asset.is_available && !seen_paths.contains(&asset.file_path) {
                    db.mark_media_asset_availability(asset.id, false).await?;
                    report.unavailable_marked += 1;
                }
            }
            let _ = db.cleanup_orphan_editions_and_works().await;
            db.update_library_root_scan_time(root.id, Utc::now())
                .await?;
        }

        job.status = if report.cancelled {
            ImportJobStatus::Cancelled
        } else {
            ImportJobStatus::Completed
        };
        job.progress_fraction = if report.cancelled && total > 0 {
            (processed as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        job.message = Some(format!(
            "indexed={}, skipped={}, errors={}, unavailable={}",
            report.indexed,
            report.skipped,
            report.errors.len(),
            report.unavailable_marked
        ));
        if !report.errors.is_empty() {
            job.error_detail = Some(format!(
                "{} file(s) failed during scan",
                report.errors.len()
            ));
        }
        job.updated_at = Utc::now();
        db.upsert_import_job(&job).await?;

        debug!(
            root = %root.path,
            discovered = report.discovered,
            indexed = report.indexed,
            skipped = report.skipped,
            errors = report.errors.len(),
            cancelled = report.cancelled,
            "library scan finished"
        );
        Ok(report)
    }

    #[allow(clippy::too_many_arguments)]
    async fn index_ebook(
        &self,
        db: &Database,
        root: &LibraryRoot,
        root_path: &Path,
        covers_dir: &Path,
        file: &DiscoveredMediaFile,
        existing_asset: Option<&MediaAsset>,
        caches: &mut ScanCaches,
        report: &mut ScanReport,
    ) -> Result<(), LibraryError> {
        let content_hash = compute_partial_sha256(&file.path)?;
        if let Some(orig) = caches.record_hash(&content_hash, &file.path) {
            report.duplicate_paths.push((file.path.clone(), orig));
        }

        let edition_id = existing_asset
            .map(|a| a.edition_id)
            .unwrap_or_else(EditionId::new);
        let asset_id = existing_asset
            .map(|a| a.id)
            .unwrap_or_else(MediaAssetId::new);

        let doc = parse_ebook(&file.path, edition_id)?;
        let path_meta = infer_metadata_from_path(root_path, &file.path);

        let title = non_empty(doc.metadata.title.clone())
            .or(path_meta.title)
            .or_else(|| {
                file.path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| "Untitled".into());

        let raw_authors = if doc.metadata.authors.is_empty() {
            path_meta.authors
        } else {
            doc.metadata
                .authors
                .iter()
                .flat_map(|a| split_author_names(a))
                .collect()
        };
        let series_name = non_empty(doc.metadata.series_name.clone()).or(path_meta.series_name);
        let series_index = non_empty(doc.metadata.series_index.clone()).or(path_meta.series_index);

        let cover_path = match (&doc.metadata.cover_bytes, &doc.metadata.cover_mime) {
            (Some(bytes), mime) => cache_cover_bytes(
                covers_dir,
                bytes,
                mime.as_deref().unwrap_or("application/octet-stream"),
            )
            .ok()
            .map(|p| p.display().to_string()),
            _ => None,
        }
        .or_else(|| {
            file.path
                .parent()
                .and_then(|dir| caches.resolve_folder_cover(dir, covers_dir))
        });

        let work_id = self
            .resolve_or_create_work(
                db,
                caches,
                report,
                existing_asset,
                &title,
                &raw_authors,
                series_name.as_deref(),
                series_index.as_deref(),
                doc.metadata.language.as_deref(),
                doc.metadata.description.as_deref(),
                doc.metadata.published_year,
                doc.metadata.isbn.as_deref(),
                file.path.parent(),
                cover_path.as_deref(),
            )
            .await?;

        let now = Utc::now();
        let edition = Edition {
            id: edition_id,
            work_id,
            kind: EditionKind::Ebook,
            format: file.format,
            title: title.clone(),
            language: non_empty(doc.metadata.language),
            publisher: non_empty(doc.metadata.publisher),
            isbn: non_empty(doc.metadata.isbn),
            narrator: None,
            is_abridged: false,
            total_duration_ms: None,
            page_count: doc.metadata.page_count,
            content_fingerprint: Some(content_hash.clone()),
            created_at: now,
            updated_at: now,
        };
        db.upsert_edition(&edition).await?;

        let asset = MediaAsset {
            id: asset_id,
            edition_id,
            library_root_id: Some(root.id),
            file_path: normalize_path_str(&file.path),
            file_format: file.format,
            file_size_bytes: file.file_size_bytes,
            modified_ns: file.modified_ns,
            sequence_index: 0,
            duration_ms: None,
            bitrate_kbps: None,
            sample_rate_hz: None,
            channels: None,
            content_hash: Some(content_hash),
            is_available: true,
            created_at: now,
            updated_at: now,
        };
        db.upsert_media_asset(&asset).await?;
        db.replace_chapters_and_blocks(edition_id, &doc.chapters, &doc.text_blocks)
            .await?;

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn index_single_audio(
        &self,
        db: &Database,
        root: &LibraryRoot,
        root_path: &Path,
        covers_dir: &Path,
        file: &DiscoveredMediaFile,
        existing_asset: Option<&MediaAsset>,
        caches: &mut ScanCaches,
        report: &mut ScanReport,
    ) -> Result<(), LibraryError> {
        let content_hash = compute_partial_sha256(&file.path)?;
        if let Some(orig) = caches.record_hash(&content_hash, &file.path) {
            report.duplicate_paths.push((file.path.clone(), orig));
        }

        let edition_id = existing_asset
            .map(|a| a.edition_id)
            .unwrap_or_else(EditionId::new);
        let asset_id = existing_asset
            .map(|a| a.id)
            .unwrap_or_else(MediaAssetId::new);

        let probed = LoftyAudioMetadataExtractor.probe_file(&file.path)?;
        let path_meta = infer_metadata_from_path(root_path, &file.path);

        let title = non_empty(probed.metadata.title.clone())
            .or(path_meta.title)
            .or_else(|| {
                file.path
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
            })
            .unwrap_or_else(|| "Untitled".into());

        let raw_authors = if probed.metadata.authors.is_empty() {
            path_meta.authors
        } else {
            probed
                .metadata
                .authors
                .iter()
                .flat_map(|a| split_author_names(a))
                .collect()
        };
        let series_name = non_empty(probed.metadata.series_name.clone()).or(path_meta.series_name);
        let series_index =
            non_empty(probed.metadata.series_index.clone()).or(path_meta.series_index);

        let cover_path = match (&probed.metadata.cover_bytes, &probed.metadata.cover_mime) {
            (Some(bytes), mime) => cache_cover_bytes(
                covers_dir,
                bytes,
                mime.as_deref().unwrap_or("application/octet-stream"),
            )
            .ok()
            .map(|p| p.display().to_string()),
            _ => None,
        }
        .or_else(|| {
            file.path
                .parent()
                .and_then(|dir| caches.resolve_folder_cover(dir, covers_dir))
        });

        let work_id = self
            .resolve_or_create_work(
                db,
                caches,
                report,
                existing_asset,
                &title,
                &raw_authors,
                series_name.as_deref(),
                series_index.as_deref(),
                probed.metadata.language.as_deref(),
                probed.metadata.description.as_deref(),
                probed.metadata.published_year,
                probed.metadata.isbn.as_deref(),
                file.path.parent(),
                cover_path.as_deref(),
            )
            .await?;

        let now = Utc::now();
        let edition = Edition {
            id: edition_id,
            work_id,
            kind: EditionKind::Audiobook,
            format: file.format,
            title: title.clone(),
            language: non_empty(probed.metadata.language),
            publisher: non_empty(probed.metadata.publisher),
            isbn: non_empty(probed.metadata.isbn),
            narrator: non_empty(probed.metadata.narrator),
            is_abridged: false,
            total_duration_ms: Some(probed.duration_ms),
            page_count: None,
            content_fingerprint: Some(content_hash.clone()),
            created_at: now,
            updated_at: now,
        };
        db.upsert_edition(&edition).await?;

        let asset = MediaAsset {
            id: asset_id,
            edition_id,
            library_root_id: Some(root.id),
            file_path: normalize_path_str(&file.path),
            file_format: file.format,
            file_size_bytes: file.file_size_bytes,
            modified_ns: file.modified_ns,
            sequence_index: 0,
            duration_ms: Some(probed.duration_ms),
            bitrate_kbps: probed.bitrate_kbps,
            sample_rate_hz: probed.sample_rate_hz,
            channels: probed.channels,
            content_hash: Some(content_hash),
            is_available: true,
            created_at: now,
            updated_at: now,
        };
        db.upsert_media_asset(&asset).await?;

        let audio_chapters: Vec<AudioChapter> = if probed.chapters.is_empty() {
            vec![AudioChapter {
                id: AudioChapterId::new(),
                edition_id,
                media_asset_id: Some(asset_id),
                chapter_index: 0,
                title,
                start_ms: 0,
                end_ms: probed.duration_ms,
                source: AudioChapterSource::File,
            }]
        } else {
            probed
                .chapters
                .into_iter()
                .enumerate()
                .map(|(idx, mut ch)| {
                    ch.id = AudioChapterId::new();
                    ch.edition_id = edition_id;
                    ch.media_asset_id = Some(asset_id);
                    ch.chapter_index = idx as i32;
                    ch
                })
                .collect()
        };
        db.replace_audio_chapters(edition_id, &audio_chapters)
            .await?;

        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn index_multi_audio_folder(
        &self,
        db: &Database,
        root: &LibraryRoot,
        root_path: &Path,
        covers_dir: &Path,
        dir: &Path,
        files: &[DiscoveredMediaFile],
        existing_by_path: &HashMap<String, MediaAsset>,
        caches: &mut ScanCaches,
        report: &mut ScanReport,
    ) -> Result<usize, LibraryError> {
        let existing_edition_id = files.iter().find_map(|f| {
            existing_by_path
                .get(&normalize_path_str(&f.path))
                .map(|a| a.edition_id)
        });
        let edition_id = existing_edition_id.unwrap_or_else(EditionId::new);

        let mut probed_tracks = Vec::new();
        for file in files {
            match LoftyAudioMetadataExtractor.probe_file(&file.path) {
                Ok(probed) => probed_tracks.push((file, probed)),
                Err(err) => {
                    warn!(path = %file.path.display(), error = %err, "failed to probe audio track");
                    report.errors.push((file.path.clone(), err.to_string()));
                }
            }
        }
        if probed_tracks.is_empty() {
            return Err(LibraryError::Format(
                "no readable audio tracks in multi-file audiobook folder".into(),
            ));
        }

        let first_file = probed_tracks[0].0;
        let first_meta = &probed_tracks[0].1.metadata;
        let path_meta = infer_metadata_from_path(root_path, &first_file.path);

        let title = path_meta
            .title
            .clone()
            .or_else(|| non_empty(first_meta.title.clone()))
            .or_else(|| dir.file_name().map(|s| s.to_string_lossy().to_string()))
            .unwrap_or_else(|| "Untitled Audiobook".into());

        let raw_authors = if first_meta.authors.is_empty() {
            path_meta.authors
        } else {
            first_meta
                .authors
                .iter()
                .flat_map(|a| split_author_names(a))
                .collect()
        };
        let series_name = non_empty(first_meta.series_name.clone()).or(path_meta.series_name);
        let series_index = non_empty(first_meta.series_index.clone()).or(path_meta.series_index);

        let cover_path = probed_tracks
            .iter()
            .find_map(
                |(_, p)| match (&p.metadata.cover_bytes, &p.metadata.cover_mime) {
                    (Some(bytes), mime) => cache_cover_bytes(
                        covers_dir,
                        bytes,
                        mime.as_deref().unwrap_or("application/octet-stream"),
                    )
                    .ok()
                    .map(|path| path.display().to_string()),
                    _ => None,
                },
            )
            .or_else(|| caches.resolve_folder_cover(dir, covers_dir));

        let existing_first = existing_by_path.get(&normalize_path_str(&first_file.path));
        let work_id = self
            .resolve_or_create_work(
                db,
                caches,
                report,
                existing_first,
                &title,
                &raw_authors,
                series_name.as_deref(),
                series_index.as_deref(),
                first_meta.language.as_deref(),
                first_meta.description.as_deref(),
                first_meta.published_year,
                first_meta.isbn.as_deref(),
                Some(dir),
                cover_path.as_deref(),
            )
            .await?;

        let total_duration_ms: u64 = probed_tracks.iter().map(|(_, p)| p.duration_ms).sum();
        let now = Utc::now();
        let edition = Edition {
            id: edition_id,
            work_id,
            kind: EditionKind::Audiobook,
            format: MediaFormat::MultiAudio,
            title: title.clone(),
            language: non_empty(first_meta.language.clone()),
            publisher: non_empty(first_meta.publisher.clone()),
            isbn: non_empty(first_meta.isbn.clone()),
            narrator: non_empty(first_meta.narrator.clone()),
            is_abridged: false,
            total_duration_ms: Some(total_duration_ms),
            page_count: None,
            content_fingerprint: None,
            created_at: now,
            updated_at: now,
        };
        db.upsert_edition(&edition).await?;

        let mut cursor_ms = 0u64;
        let mut chapters = Vec::with_capacity(probed_tracks.len());
        let mut indexed_count = 0usize;

        for (idx, (file, probed)) in probed_tracks.into_iter().enumerate() {
            let path_str = normalize_path_str(&file.path);
            let content_hash = compute_partial_sha256(&file.path)?;
            if let Some(orig) = caches.record_hash(&content_hash, &file.path) {
                report.duplicate_paths.push((file.path.clone(), orig));
            }
            let asset_id = existing_by_path
                .get(&path_str)
                .map(|a| a.id)
                .unwrap_or_else(MediaAssetId::new);

            let asset = MediaAsset {
                id: asset_id,
                edition_id,
                library_root_id: Some(root.id),
                file_path: path_str,
                file_format: file.format,
                file_size_bytes: file.file_size_bytes,
                modified_ns: file.modified_ns,
                sequence_index: idx as i32,
                duration_ms: Some(probed.duration_ms),
                bitrate_kbps: probed.bitrate_kbps,
                sample_rate_hz: probed.sample_rate_hz,
                channels: probed.channels,
                content_hash: Some(content_hash),
                is_available: true,
                created_at: now,
                updated_at: now,
            };
            db.upsert_media_asset(&asset).await?;

            let chapter_title = non_empty(probed.metadata.title)
                .or_else(|| {
                    file.path
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                })
                .unwrap_or_else(|| format!("Track {}", idx + 1));
            chapters.push(AudioChapter {
                id: AudioChapterId::new(),
                edition_id,
                media_asset_id: Some(asset_id),
                chapter_index: idx as i32,
                title: chapter_title,
                start_ms: cursor_ms,
                end_ms: cursor_ms + probed.duration_ms,
                source: AudioChapterSource::File,
            });
            cursor_ms += probed.duration_ms;
            indexed_count += 1;
        }

        db.replace_audio_chapters(edition_id, &chapters).await?;
        Ok(indexed_count)
    }

    #[allow(clippy::too_many_arguments)]
    async fn resolve_or_create_work(
        &self,
        db: &Database,
        caches: &mut ScanCaches,
        report: &mut ScanReport,
        existing_asset: Option<&MediaAsset>,
        title: &str,
        raw_authors: &[String],
        series_name: Option<&str>,
        series_index: Option<&str>,
        language: Option<&str>,
        description: Option<&str>,
        published_year: Option<i32>,
        isbn: Option<&str>,
        directory: Option<&Path>,
        cover_path: Option<&str>,
    ) -> Result<WorkId, LibraryError> {
        // Re-indexing an already known asset keeps it attached to its existing Work.
        if let Some(asset) = existing_asset {
            for w in &caches.works {
                let editions = db.list_editions_for_work(w.work.id).await?;
                if editions.iter().any(|e| e.id == asset.edition_id) {
                    return Ok(w.work.id);
                }
            }
        }

        let candidate = MatchCandidate {
            title: title.to_string(),
            authors: raw_authors.to_vec(),
            series_name: series_name.map(ToString::to_string),
            series_index: series_index.map(ToString::to_string),
            language: language.map(ToString::to_string),
            isbn: isbn.map(ToString::to_string),
            directory: directory.map(Path::to_path_buf),
        };

        if let Some(match_idx) = caches.find_matching_work(&self.matcher, &candidate) {
            let entry = &mut caches.works[match_idx];
            let mut changed = false;
            if entry.work.cover_cache_path.is_none() {
                if let Some(c) = cover_path {
                    entry.work.cover_cache_path = Some(c.to_string());
                    changed = true;
                }
            }
            if entry.work.description.is_none() {
                if let Some(d) = description.filter(|s| !s.trim().is_empty()) {
                    entry.work.description = Some(d.to_string());
                    changed = true;
                }
            }
            if entry.isbn.is_none() {
                entry.isbn = isbn.map(ToString::to_string);
            }
            if changed {
                entry.work.updated_at = Utc::now();
                db.upsert_work(&entry.work).await?;
            }
            report.merged_into_existing_work += 1;
            return Ok(entry.work.id);
        }

        let series_id = match series_name.filter(|s| !s.trim().is_empty()) {
            Some(name) => Some(caches.get_or_create_series(db, name).await?.id),
            None => None,
        };

        let now = Utc::now();
        let work = Work {
            id: WorkId::new(),
            title: title.to_string(),
            sort_title: normalize_sort_title(title),
            original_title: None,
            language: language
                .filter(|s| !s.trim().is_empty())
                .map(ToString::to_string),
            description: description
                .filter(|s| !s.trim().is_empty())
                .map(ToString::to_string),
            published_year,
            series_id,
            series_index: series_index
                .filter(|s| !s.trim().is_empty())
                .map(ToString::to_string),
            cover_cache_path: cover_path.map(ToString::to_string),
            is_favorite: false,
            created_at: now,
            updated_at: now,
        };
        db.upsert_work(&work).await?;

        let mut author_names = Vec::new();
        for (pos, raw_author) in raw_authors.iter().enumerate() {
            let trimmed = raw_author.trim();
            if trimmed.is_empty() {
                continue;
            }
            let author = caches.get_or_create_author(db, trimmed).await?;
            db.link_work_author(&WorkAuthor {
                work_id: work.id,
                author_id: author.id,
                role: AuthorRole::Author,
                position: pos as i32,
            })
            .await?;
            author_names.push(author.name);
        }

        let work_id = work.id;
        caches.works.push(ExistingWorkCache {
            work,
            authors: author_names,
            series_name: series_name.map(ToString::to_string),
            isbn: isbn.map(ToString::to_string),
            directory: directory.map(Path::to_path_buf),
        });
        Ok(work_id)
    }
}

fn emit_progress<F>(
    cb: &F,
    report: &ScanReport,
    processed: usize,
    total: usize,
    current: Option<&Path>,
) where
    F: Fn(ScanProgress) + Send + Sync,
{
    let fraction = if total == 0 {
        1.0
    } else {
        (processed as f32 / total as f32).clamp(0.0, 1.0)
    };
    cb(ScanProgress {
        job_id: report.job_id,
        root_id: report.root_id,
        discovered: total,
        processed,
        indexed: report.indexed,
        skipped: report.skipped,
        failed: report.errors.len(),
        current_path: current.map(Path::to_path_buf),
        fraction,
    });
}

fn normalize_path_str(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn non_empty(opt: Option<String>) -> Option<String> {
    opt.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}
