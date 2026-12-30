use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use notify::{Config, Event, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;
use walkdir::WalkDir;

use audionia_domain::LibraryRootId;

use crate::{is_ignored_directory, is_supported_media_file, LibraryError};

pub const DEFAULT_DEBOUNCE_MS: u64 = 750;

#[derive(Debug, Clone)]
pub struct LibraryWatchEvent {
    pub root_id: LibraryRootId,
    pub paths: Vec<PathBuf>,
}

/// Recursive filesystem watcher wrapping `notify` with a quiet-period debounce window
/// (default 750ms) that emits coalesced rescan signals.
pub struct LibraryWatcher {
    watcher: Option<RecommendedWatcher>,
    stop_flag: Arc<AtomicBool>,
}

impl LibraryWatcher {
    pub fn default_debounce() -> Duration {
        Duration::from_millis(DEFAULT_DEBOUNCE_MS)
    }

    /// Starts watching all supplied `(LibraryRootId, PathBuf)` pairs recursively.
    /// Returns the watcher handle and a channel receiving debounced `LibraryWatchEvent`s.
    pub fn watch(
        roots: Vec<(LibraryRootId, PathBuf)>,
        debounce: Duration,
    ) -> Result<(Self, mpsc::UnboundedReceiver<LibraryWatchEvent>), LibraryError> {
        let (tx, rx) = mpsc::unbounded_channel();
        let stop_flag = Arc::new(AtomicBool::new(false));
        let pending: Arc<Mutex<HashMap<LibraryRootId, (Instant, HashSet<PathBuf>)>>> =
            Arc::new(Mutex::new(HashMap::new()));

        let root_mappings = roots.clone();
        let pending_cb = Arc::clone(&pending);
        let mut watcher = RecommendedWatcher::new(
            move |res: notify::Result<Event>| {
                let Ok(event) = res else {
                    return;
                };
                if event.paths.is_empty() {
                    return;
                }
                let now = Instant::now();
                if let Ok(mut guard) = pending_cb.lock() {
                    for path in event.paths {
                        if let Some((root_id, _)) = root_mappings
                            .iter()
                            .find(|(_, root)| path.starts_with(root))
                        {
                            let entry = guard
                                .entry(*root_id)
                                .or_insert_with(|| (now, HashSet::new()));
                            entry.0 = now;
                            entry.1.insert(path);
                        }
                    }
                }
            },
            Config::default(),
        )
        .map_err(|e| LibraryError::Watch(e.to_string()))?;

        for (_, root_path) in &roots {
            if root_path.exists() {
                watcher
                    .watch(root_path, RecursiveMode::Recursive)
                    .map_err(|e| LibraryError::Watch(e.to_string()))?;
            }
        }

        let stop_worker = Arc::clone(&stop_flag);
        let pending_worker = Arc::clone(&pending);
        std::thread::Builder::new()
            .name("audionia-library-watcher".into())
            .spawn(move || {
                let tick = Duration::from_millis(100);
                while !stop_worker.load(Ordering::Relaxed) {
                    std::thread::sleep(tick);
                    let mut ready = Vec::new();
                    if let Ok(mut guard) = pending_worker.lock() {
                        let now = Instant::now();
                        let expired: Vec<LibraryRootId> = guard
                            .iter()
                            .filter(|(_, (last_ts, _))| now.duration_since(*last_ts) >= debounce)
                            .map(|(id, _)| *id)
                            .collect();
                        for id in expired {
                            if let Some((_, paths)) = guard.remove(&id) {
                                let mut sorted: Vec<PathBuf> = paths.into_iter().collect();
                                sorted.sort();
                                ready.push(LibraryWatchEvent {
                                    root_id: id,
                                    paths: sorted,
                                });
                            }
                        }
                    }
                    for ev in ready {
                        if tx.send(ev).is_err() {
                            return;
                        }
                    }
                }
            })
            .map_err(|e| LibraryError::Watch(e.to_string()))?;

        Ok((
            Self {
                watcher: Some(watcher),
                stop_flag,
            },
            rx,
        ))
    }

    /// Stops the watcher and its background debounce thread.
    pub fn stop(mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        self.watcher.take();
    }
}

impl Drop for LibraryWatcher {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        self.watcher.take();
    }
}

/// Fallback polling snapshot helper for filesystems where OS change notifications
/// are unreliable (e.g. network shares or restricted environments).
#[derive(Debug, Clone, Default)]
pub struct PollingSnapshot {
    entries: HashMap<PathBuf, (u64, i64)>,
}

impl PollingSnapshot {
    pub fn capture(root: &Path) -> Self {
        let mut entries = HashMap::new();
        for entry in WalkDir::new(root)
            .follow_links(true)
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
            if let Ok(meta) = entry.metadata() {
                let mtime_ns = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
                    .unwrap_or(0);
                entries.insert(path.to_path_buf(), (meta.len(), mtime_ns));
            }
        }
        Self { entries }
    }

    /// Returns all added, modified, or removed media paths compared to `previous`.
    pub fn diff(&self, previous: &PollingSnapshot) -> Vec<PathBuf> {
        let mut changed = HashSet::new();
        for (path, sig) in &self.entries {
            if previous.entries.get(path) != Some(sig) {
                changed.insert(path.clone());
            }
        }
        for path in previous.entries.keys() {
            if !self.entries.contains_key(path) {
                changed.insert(path.clone());
            }
        }
        let mut out: Vec<PathBuf> = changed.into_iter().collect();
        out.sort();
        out
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
