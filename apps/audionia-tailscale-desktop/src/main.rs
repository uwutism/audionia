use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use audionia_app::{AudiobookPlayer, AudioniaApp, PlaybackState, SleepTimerSpec, Utc};
use audionia_domain::{
    Chapter, ChapterId, ContentHint, Edition, EditionId, EditionKind, LibraryRoot,
    ListeningProgress, ReaderTheme, ReadingProgress, TextBlock, ThemeMode, Work, WorkId,
    WorkProgressState,
};
use audionia_remote::{
    tailscale_backend_state, AudioniaRemoteClient, EmbeddedTailscaleServer, PairedDevice,
    PendingPairingItem, DEFAULT_SYNC_PORT,
};
use slint::{Color, ComponentHandle, ModelRc, Timer, TimerMode, VecModel};

slint::include_modules!();

const SPEED_STEPS: &[f32] = &[0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

#[derive(Clone)]
struct CachedWork {
    work: Work,
    authors_label: String,
    editions: Vec<Edition>,
    progress: Option<WorkProgressState>,
}

#[derive(Default)]
struct LastAudioUi {
    is_playing: bool,
    pos_label: String,
    dur_label: String,
    speed_label: String,
    chapter: String,
    sleep_label: String,
    progress_bits: u32,
}

#[derive(Default)]
struct SyncAppState {
    is_ru: bool,
    search_query: String,
    works: Vec<CachedWork>,
    roots: Vec<LibraryRoot>,
    selected_work_id: Option<String>,
    // Reader state
    reader_work_id: Option<WorkId>,
    reader_edition_id: Option<EditionId>,
    reader_chapters: Vec<Chapter>,
    reader_chapter_id: Option<ChapterId>,
    reader_blocks: Vec<TextBlock>,
    reader_font_size: i32,
    // Player state
    player_work_id: Option<WorkId>,
    player_edition_id: Option<EditionId>,
    last_listen_save: Option<Instant>,
    last_audio_ui: LastAudioUi,
    // Network poll ticks & revision tracking (avoids idle DB queries)
    poll_tick: u32,
    last_pairing_rev: u64,
    last_catalog_rev: u64,
    is_scanning: bool,
    copied_until: Option<Instant>,
    last_ts_url: String,
    last_local_url: String,
}

fn normalize_locale(raw: Option<&str>) -> &'static str {
    match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some(l) if l.starts_with("ru") => "ru",
        _ => "en",
    }
}

fn tr<'a>(is_ru: bool, en: &'a str, ru: &'a str) -> &'a str {
    if is_ru {
        ru
    } else {
        en
    }
}

fn format_clock_ms(ms: u64) -> String {
    let total_sec = ms / 1000;
    let hours = total_sec / 3600;
    let minutes = (total_sec % 3600) / 60;
    let seconds = total_sec % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

fn format_lan_urls(lan_ips: &[String], port: u16) -> String {
    lan_ips
        .iter()
        .map(|ip| format!("http://{ip}:{port}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_tailscale_state(state: Option<&str>, is_ru: bool) -> (String, bool) {
    match state.map(str::trim) {
        Some("Running") | Some("OnLine") => {
            (tr(is_ru, "Connected", "Подключено").to_string(), true)
        }
        Some("Stopped") => (tr(is_ru, "Stopped", "Остановлено").to_string(), false),
        Some("NeedsLogin") => (
            tr(is_ru, "Needs Login", "Требуется вход").to_string(),
            false,
        ),
        Some(other) if !other.is_empty() => (other.to_string(), false),
        _ => (tr(is_ru, "Not detected", "Не обнаружен").to_string(), false),
    }
}

fn parse_sync_port() -> Option<u16> {
    std::env::var("AUDIONIA_SYNC_PORT")
        .ok()
        .and_then(|s| s.trim().parse::<u16>().ok())
        .filter(|&p| p > 0)
        .or(Some(DEFAULT_SYNC_PORT))
}

fn initials_for(title: &str) -> String {
    let chars: String = title
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .take(2)
        .collect();
    if chars.is_empty() {
        "BK".to_string()
    } else {
        chars.to_uppercase()
    }
}

fn cover_tint_for(title: &str) -> Color {
    let hash = title
        .bytes()
        .fold(0u32, |acc, b| acc.wrapping_add(u32::from(b)));
    match hash % 4 {
        0 => Color::from_rgb_u8(233, 227, 214),
        1 => Color::from_rgb_u8(224, 228, 222),
        2 => Color::from_rgb_u8(232, 222, 215),
        _ => Color::from_rgb_u8(223, 226, 232),
    }
}

thread_local! {
    static COVER_CACHE: RefCell<HashMap<String, slint::Image>> = RefCell::new(HashMap::new());
}

fn load_cover(path: Option<&str>) -> (bool, slint::Image) {
    let Some(p) = path else {
        return (false, slint::Image::default());
    };
    if p.is_empty() {
        return (false, slint::Image::default());
    }
    COVER_CACHE.with(|cache| match cache.borrow().get(p) {
        Some(img) => (true, img.clone()),
        None => (false, slint::Image::default()),
    })
}

fn decode_thumbnail_rgba8(path: &str, max_dim: u32) -> Option<(u32, u32, Vec<u8>)> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    let thumb = if max_dim > 0 && (img.width() > max_dim || img.height() > max_dim) {
        img.thumbnail(max_dim, max_dim)
    } else {
        img
    };
    let rgba = thumb.to_rgba8();
    let (w, h) = rgba.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    Some((w, h, rgba.into_raw()))
}

fn spawn_decode_covers_bg(
    paths: Vec<String>,
    rt: &Arc<tokio::runtime::Runtime>,
    st: Arc<Mutex<SyncAppState>>,
    weak: slint::Weak<SyncWindow>,
) {
    let uncached: Vec<String> = COVER_CACHE.with(|cache| {
        let borrow = cache.borrow();
        paths
            .into_iter()
            .filter(|p| !p.is_empty() && !borrow.contains_key(p))
            .collect()
    });
    if uncached.is_empty() {
        return;
    }
    rt.spawn(async move {
        let mut join_set = tokio::task::JoinSet::new();
        let sem = Arc::new(tokio::sync::Semaphore::new(6));
        for path in uncached {
            let Ok(permit) = sem.clone().acquire_owned().await else {
                continue;
            };
            join_set.spawn_blocking(move || {
                let _p = permit;
                let decoded = decode_thumbnail_rgba8(&path, 320)?;
                Some((path, decoded))
            });
        }
        let mut batch = Vec::new();
        while let Some(res) = join_set.join_next().await {
            if let Ok(Some(item)) = res {
                batch.push(item);
            }
        }
        if batch.is_empty() {
            return;
        }
        let _ = slint::invoke_from_event_loop(move || {
            COVER_CACHE.with(|cache| {
                let mut map = cache.borrow_mut();
                for (path, (w, h, rgba)) in batch {
                    let img = slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                        &rgba, w, h,
                    ));
                    map.insert(path, img);
                }
            });
            if let Some(win) = weak.upgrade() {
                let (works, query, selected_id, player_wid) = {
                    let g = st.lock().expect("state lock");
                    (
                        g.works.clone(),
                        g.search_query.clone(),
                        g.selected_work_id.clone(),
                        g.player_work_id,
                    )
                };
                win.set_works(filtered_works_model(&works, &query));
                if let Some(sel) = selected_id {
                    if let Some(entry) = works.iter().find(|w| w.work.id.to_string() == sel) {
                        win.set_detail_work(work_to_ui(entry));
                    }
                }
                if let Some(pwid) = player_wid {
                    if let Some(entry) = works.iter().find(|w| w.work.id == pwid) {
                        let (has_c, img_c) = load_cover(entry.work.cover_cache_path.as_deref());
                        win.set_player_has_cover(has_c);
                        win.set_player_cover_image(img_c);
                    }
                }
            }
        });
    });
}

fn work_to_ui(entry: &CachedWork) -> WorkItem {
    let has_ebook = entry.editions.iter().any(|e| e.kind == EditionKind::Ebook);
    let has_audio = entry
        .editions
        .iter()
        .any(|e| e.kind == EditionKind::Audiobook);
    let reading_progress = entry
        .progress
        .as_ref()
        .and_then(|p| p.reading.as_ref())
        .map(|r| r.fraction)
        .unwrap_or(0.0);
    let listening_progress = entry
        .progress
        .as_ref()
        .and_then(|p| p.listening.as_ref())
        .map(|l| l.fraction)
        .unwrap_or(0.0);
    let reading_label = if reading_progress > 0.0 {
        format!("{}%", (reading_progress * 100.0).round() as i32)
    } else {
        String::new()
    };
    let listening_label = if listening_progress > 0.0 {
        format!("{}%", (listening_progress * 100.0).round() as i32)
    } else {
        String::new()
    };
    let (has_cover_image, cover_image) = load_cover(entry.work.cover_cache_path.as_deref());

    WorkItem {
        id: entry.work.id.to_string().into(),
        title: entry.work.title.clone().into(),
        author: entry.authors_label.clone().into(),
        series_label: entry
            .work
            .series_index
            .as_ref()
            .map(|i| format!("#{i}"))
            .unwrap_or_default()
            .into(),
        has_ebook,
        has_audio,
        reading_progress,
        listening_progress,
        reading_label: reading_label.into(),
        listening_label: listening_label.into(),
        cover_initials: initials_for(&entry.work.title).into(),
        cover_tint: cover_tint_for(&entry.work.title),
        has_cover_image,
        cover_image,
        description: entry.work.description.clone().unwrap_or_default().into(),
    }
}

fn filtered_works_model(works: &[CachedWork], query: &str) -> ModelRc<WorkItem> {
    let q = query.trim().to_ascii_lowercase();
    let items: Vec<WorkItem> = works
        .iter()
        .filter(|w| {
            if q.is_empty() {
                true
            } else {
                w.work.title.to_ascii_lowercase().contains(&q)
                    || w.authors_label.to_ascii_lowercase().contains(&q)
            }
        })
        .map(work_to_ui)
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn pending_to_model(items: &[PendingPairingItem]) -> ModelRc<PendingPairItem> {
    let rows: Vec<PendingPairItem> = items
        .iter()
        .map(|p| PendingPairItem {
            request_id: p.request_id.clone().into(),
            device_name: p.device_name.clone().into(),
            device_type: p.device_type.clone().into(),
            verification_code: p.verification_code.clone().into(),
            created_at: p.created_at.clone().into(),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn format_last_seen(raw: &str) -> String {
    if raw.len() >= 16 && raw.as_bytes().get(10) == Some(&b'T') {
        format!("{} {}", &raw[..10], &raw[11..16])
    } else {
        raw.to_string()
    }
}

fn devices_to_model(items: &[PairedDevice]) -> ModelRc<PairedDeviceItem> {
    let rows: Vec<PairedDeviceItem> = items
        .iter()
        .map(|d| {
            let formatted_seen = d
                .last_seen_at
                .as_deref()
                .map(format_last_seen)
                .unwrap_or_default();
            PairedDeviceItem {
                id: d.id.clone().into(),
                name: d.name.clone().into(),
                device_type: d.device_type.clone().into(),
                created_at: d.created_at.clone().into(),
                last_seen_at: formatted_seen.into(),
            }
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn roots_to_model(roots: &[LibraryRoot], is_ru: bool) -> ModelRc<LibraryRootItem> {
    let not_scanned = tr(is_ru, "Not scanned", "Не сканировалась");
    let rows: Vec<LibraryRootItem> = roots
        .iter()
        .map(|r| LibraryRootItem {
            id: r.id.to_string().into(),
            display_name: r.display_name.clone().into(),
            path: r.path.clone().into(),
            last_scan_label: r
                .last_scan_at
                .map(|ts| ts.format("%Y-%m-%d").to_string())
                .unwrap_or_else(|| not_scanned.to_string())
                .into(),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn chapters_to_model(chapters: &[Chapter], active_id: Option<ChapterId>) -> ModelRc<ChapterItem> {
    let rows: Vec<ChapterItem> = chapters
        .iter()
        .map(|c| ChapterItem {
            id: c.id.to_string().into(),
            index: c.chapter_index,
            title: c.title.clone().into(),
            is_current: Some(c.id) == active_id,
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn blocks_to_model(blocks: &[TextBlock]) -> ModelRc<TextBlockItem> {
    let rows: Vec<TextBlockItem> = blocks
        .iter()
        .map(|b| TextBlockItem {
            id: b.id.to_string().into(),
            kind: b.kind.as_str().into(),
            text: b.raw_text.clone().into(),
        })
        .collect();
    ModelRc::new(VecModel::from(rows))
}

fn copy_to_clipboard(text: &str) -> bool {
    arboard::Clipboard::new()
        .and_then(|mut cb| cb.set_text(text.to_string()))
        .is_ok()
}

async fn load_cached_works(app: &AudioniaApp) -> Vec<CachedWork> {
    let Ok(snap) = app.library().load_catalog_snapshot(false).await else {
        return Vec::new();
    };
    let mut cached = Vec::with_capacity(snap.works.len());
    for work in snap.works {
        let authors = snap
            .authors_by_work
            .get(&work.id)
            .map(|list| list.join(", "))
            .unwrap_or_default();
        let editions = snap
            .editions_by_work
            .get(&work.id)
            .cloned()
            .unwrap_or_default();
        let reading = snap.reading_by_work.get(&work.id).cloned();
        let listening = snap.listening_by_work.get(&work.id).cloned();
        let progress = if reading.is_some() || listening.is_some() {
            Some(WorkProgressState {
                work_id: work.id,
                reading,
                listening,
                active: None,
            })
        } else {
            None
        };
        cached.push(CachedWork {
            work,
            authors_label: authors,
            editions,
            progress,
        });
    }
    cached
}

fn apply_reader_state(win: &SyncWindow, st: &SyncAppState) {
    win.set_reader_chapters(chapters_to_model(&st.reader_chapters, st.reader_chapter_id));
    win.set_reader_blocks(blocks_to_model(&st.reader_blocks));
    win.set_reader_chapter_count(st.reader_chapters.len() as i32);
    win.set_reader_font_size(st.reader_font_size);
    if let Some(cid) = st.reader_chapter_id {
        if let Some((idx, ch)) = st
            .reader_chapters
            .iter()
            .enumerate()
            .find(|(_, c)| c.id == cid)
        {
            win.set_reader_chapter_index(idx as i32);
            win.set_reader_chapter_title(ch.title.clone().into());
        }
    }
    win.set_reader_has_book(st.reader_edition_id.is_some());
}

fn refresh_library_async(
    app: AudioniaApp,
    rt: &Arc<tokio::runtime::Runtime>,
    st: Arc<Mutex<SyncAppState>>,
    weak: slint::Weak<SyncWindow>,
) {
    rt.spawn(async move {
        let works = load_cached_works(&app).await;
        let roots = app.library().list_roots().await.unwrap_or_default();
        let (query, is_ru, selected_id) = {
            let mut g = st.lock().expect("state lock");
            g.works = works.clone();
            g.roots = roots.clone();
            (g.search_query.clone(), g.is_ru, g.selected_work_id.clone())
        };
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(win) = weak.upgrade() {
                win.set_works(filtered_works_model(&works, &query));
                win.set_works_count(works.len() as i32);
                win.set_library_roots(roots_to_model(&roots, is_ru));
                if let Some(sel) = selected_id {
                    if let Some(entry) = works.iter().find(|w| w.work.id.to_string() == sel) {
                        win.set_detail_work(work_to_ui(entry));
                    }
                }
            }
        });
    });
}

fn run_library_scan(
    app: AudioniaApp,
    rt: &Arc<tokio::runtime::Runtime>,
    st: Arc<Mutex<SyncAppState>>,
    weak: slint::Weak<SyncWindow>,
) {
    {
        let mut g = st.lock().expect("state lock");
        if g.is_scanning {
            return;
        }
        g.is_scanning = true;
    }
    let is_ru = st.lock().expect("state lock").is_ru;
    let w_start = weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(win) = w_start.upgrade() {
            win.set_is_scanning(true);
            win.set_scan_status(
                tr(is_ru, "Scanning library...", "Сканирование библиотеки...").into(),
            );
        }
    });

    let rt_refresh = rt.clone();
    rt.spawn(async move {
        let cancel = AtomicBool::new(false);
        let weak_prog = weak.clone();
        let result = app
            .library()
            .scan_all_roots(&cancel, move |p| {
                let msg = format!(
                    "{}: {}/{}",
                    tr(is_ru, "Scanning", "Сканирование"),
                    p.processed,
                    p.discovered
                );
                let w = weak_prog.clone();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = w.upgrade() {
                        win.set_scan_status(msg.into());
                    }
                });
            })
            .await;
        let _ = app.library().cleanup_orphans().await;

        let status_msg = match result {
            Ok(reports) => {
                let total_new: usize = reports.iter().map(|r| r.indexed).sum();
                let total_skip: usize = reports.iter().map(|r| r.skipped).sum();
                if is_ru {
                    format!("Готово: добавлено {total_new}, пропущено {total_skip}")
                } else {
                    format!("Done: {total_new} indexed, {total_skip} skipped")
                }
            }
            Err(e) => format!("{}: {e}", tr(is_ru, "Scan failed", "Ошибка сканирования")),
        };

        st.lock().expect("state lock").is_scanning = false;
        let w_end = weak.clone();
        let _ = slint::invoke_from_event_loop(move || {
            if let Some(win) = w_end.upgrade() {
                win.set_is_scanning(false);
                win.set_scan_status(status_msg.into());
            }
        });
        refresh_library_async(app, &rt_refresh, st, weak);
    });
}

fn open_reader_for_work(
    work_id_str: String,
    app: AudioniaApp,
    rt: &Arc<tokio::runtime::Runtime>,
    st: Arc<Mutex<SyncAppState>>,
    weak: slint::Weak<SyncWindow>,
) {
    let target = {
        let g = st.lock().expect("state lock");
        g.works
            .iter()
            .find(|w| w.work.id.to_string() == work_id_str)
            .and_then(|w| {
                w.editions
                    .iter()
                    .find(|e| e.kind == EditionKind::Ebook)
                    .map(|e| (w.work.id, e.id, w.work.title.clone()))
            })
    };
    let Some((work_id, edition_id, title)) = target else {
        return;
    };
    rt.spawn(async move {
        if let Ok(opened) = app.reader().open_ebook_edition(work_id, edition_id).await {
            {
                let mut g = st.lock().expect("state lock");
                g.reader_work_id = Some(work_id);
                g.reader_edition_id = Some(edition_id);
                g.reader_chapters = opened.chapters;
                g.reader_chapter_id = opened.current_chapter_id;
                g.reader_blocks = opened.text_blocks;
            }
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = weak.upgrade() {
                    let g = st.lock().expect("state lock");
                    win.set_reader_title(title.into());
                    apply_reader_state(&win, &g);
                    win.set_active_tab(1);
                }
            });
        }
    });
}

fn switch_reader_chapter(
    delta: i32,
    app: AudioniaApp,
    rt: &Arc<tokio::runtime::Runtime>,
    st: Arc<Mutex<SyncAppState>>,
    weak: slint::Weak<SyncWindow>,
) {
    let target = {
        let g = st.lock().expect("state lock");
        let (Some(wid), Some(eid), Some(cid)) =
            (g.reader_work_id, g.reader_edition_id, g.reader_chapter_id)
        else {
            return;
        };
        let Some(pos) = g.reader_chapters.iter().position(|c| c.id == cid) else {
            return;
        };
        let new_pos = pos as i32 + delta;
        if new_pos < 0 || new_pos as usize >= g.reader_chapters.len() {
            return;
        }
        let next = &g.reader_chapters[new_pos as usize];
        let frac = if g.reader_chapters.len() > 1 {
            new_pos as f32 / (g.reader_chapters.len() - 1) as f32
        } else {
            1.0
        };
        (wid, eid, next.id, frac)
    };
    let (wid, eid, next_cid, frac) = target;
    rt.spawn(async move {
        if let Ok(blocks) = app.reader().load_chapter_blocks(next_cid).await {
            let _ = app
                .reader()
                .save_reading_position(ReadingProgress {
                    work_id: wid,
                    edition_id: eid,
                    chapter_id: Some(next_cid),
                    text_block_id: blocks.first().map(|b| b.id),
                    char_offset: 0,
                    page_number: None,
                    fraction: frac.clamp(0.0, 1.0),
                    updated_at: Utc::now(),
                })
                .await;
            {
                let mut g = st.lock().expect("state lock");
                g.reader_chapter_id = Some(next_cid);
                g.reader_blocks = blocks;
            }
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = weak.upgrade() {
                    let g = st.lock().expect("state lock");
                    apply_reader_state(&win, &g);
                }
            });
        }
    });
}

fn open_audio_for_work(
    work_id_str: String,
    app: AudioniaApp,
    player: Arc<AudiobookPlayer>,
    rt: &Arc<tokio::runtime::Runtime>,
    st: Arc<Mutex<SyncAppState>>,
    weak: slint::Weak<SyncWindow>,
) {
    let target = {
        let g = st.lock().expect("state lock");
        g.works
            .iter()
            .find(|w| w.work.id.to_string() == work_id_str)
            .and_then(|w| {
                w.editions
                    .iter()
                    .find(|e| e.kind == EditionKind::Audiobook)
                    .map(|e| {
                        let resume_ms = w
                            .progress
                            .as_ref()
                            .and_then(|p| p.listening.as_ref())
                            .map(|l| l.position_ms)
                            .unwrap_or(0);
                        (
                            w.work.id,
                            e.id,
                            w.work.title.clone(),
                            w.authors_label.clone(),
                            w.work.cover_cache_path.clone(),
                            resume_ms,
                        )
                    })
            })
    };
    let Some((wid, eid, title, author, cover_path, resume_ms)) = target else {
        return;
    };

    rt.spawn(async move {
        if let Ok((source, _chapters)) = app.audio().build_audiobook_source(eid).await {
            if app.audio().load_source(&player, source).is_ok() {
                if resume_ms > 0 {
                    let _ = player.seek_ms(resume_ms);
                }
                let _ = player.play();
                {
                    let mut g = st.lock().expect("state lock");
                    g.player_work_id = Some(wid);
                    g.player_edition_id = Some(eid);
                    g.last_listen_save = Some(Instant::now());
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak.upgrade() {
                        let (has_cover, cover_img) = load_cover(cover_path.as_deref());
                        win.set_has_active_audio(true);
                        win.set_player_title(title.clone().into());
                        win.set_player_author(author.into());
                        win.set_player_cover_initials(initials_for(&title).into());
                        win.set_player_has_cover(has_cover);
                        win.set_player_cover_image(cover_img);
                    }
                });
            }
        }
    });
}

fn run_smoke_test(
    rt: &tokio::runtime::Runtime,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    rt.block_on(async {
        let app = AudioniaApp::open_default().await?;
        let _ = app.library().cleanup_orphans().await;
        let server = EmbeddedTailscaleServer::start(app.clone(), Some(0)).await?;
        let local_url = server.local_url();
        let client = AudioniaRemoteClient::new(&local_url, None)?;
        let health = client.check_health().await?;
        assert_eq!(health.app, "Audionia Sync", "unexpected health app name");
        let port = server.port;
        let works_count = health.works_count;
        server.shutdown(Duration::from_secs(3)).await;
        app.shutdown().await;
        println!("Audionia Sync smoke-test passed (port={port}, works={works_count})");
        Ok(())
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let smoke_test = args.iter().any(|a| a == "--smoke-test");
    let software = args.iter().any(|a| a == "--software");

    if software {
        std::env::set_var("SLINT_BACKEND", "winit-software");
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .expect("failed to start tokio runtime"),
    );

    if smoke_test {
        if let Err(err) = run_smoke_test(&rt) {
            eprintln!("Audionia Sync smoke-test FAILED: {err}");
            std::process::exit(1);
        }
        return;
    }

    let sync_port = parse_sync_port();
    let (app, server, initial_works, initial_roots, initial_settings) = rt.block_on(async {
        let app = AudioniaApp::open_default()
            .await
            .expect("failed to open Audionia library database");
        let server = EmbeddedTailscaleServer::start(app.clone(), sync_port)
            .await
            .expect("failed to start embedded Tailscale server");
        let works = load_cached_works(&app).await;
        let roots = app.library().list_roots().await.unwrap_or_default();
        let settings = app.settings().load().await.unwrap_or_default();
        (app, server, works, roots, settings)
    });

    let player = Arc::new(
        app.audio()
            .create_default_player()
            .unwrap_or_else(|_| app.audio().create_headless_player()),
    );

    let initial_is_ru = normalize_locale(Some(initial_settings.locale.as_str())) == "ru";
    let initial_dark = matches!(initial_settings.theme_mode, ThemeMode::Dark);
    let initial_reader_theme = match initial_settings.reader.theme {
        ReaderTheme::Dark => 1,
        ReaderTheme::Sepia => 2,
        ReaderTheme::Light => 0,
    };

    let pairing = Arc::clone(&server.pairing);
    let catalog_rev = Arc::clone(&server.catalog_revision);
    let local_url = server.local_url();
    let ts_url = server.tailscale_url().unwrap_or_default();
    let lan_urls = format_lan_urls(&server.lan_ips, server.port);
    let server_name = server.server_name.clone();
    let (ts_state_label, ts_connected) =
        format_tailscale_state(tailscale_backend_state().as_deref(), initial_is_ru);

    let initial_cover_paths: Vec<String> = initial_works
        .iter()
        .filter_map(|w| w.work.cover_cache_path.clone())
        .collect();

    let st = Arc::new(Mutex::new(SyncAppState {
        is_ru: initial_is_ru,
        works: initial_works.clone(),
        roots: initial_roots.clone(),
        reader_font_size: 17,
        last_pairing_rev: pairing.revision(),
        last_catalog_rev: catalog_rev.load(Ordering::Relaxed),
        last_ts_url: ts_url.clone(),
        last_local_url: local_url.clone(),
        ..Default::default()
    }));

    let win = SyncWindow::new().expect("failed to create Audionia Sync window");
    win.set_is_ru(initial_is_ru);
    win.set_dark_mode(initial_dark);
    win.set_reader_theme_index(initial_reader_theme);
    win.set_reader_font_size(17);
    win.set_data_dir_label(app.data_dir().display().to_string().into());
    win.set_server_name(server_name.into());
    win.set_local_url(local_url.into());
    win.set_tailscale_url(ts_url.into());
    win.set_lan_urls(lan_urls.into());
    win.set_tailscale_state(ts_state_label.into());
    win.set_tailscale_connected(ts_connected);
    win.set_works(filtered_works_model(&initial_works, ""));
    win.set_works_count(initial_works.len() as i32);
    win.set_library_roots(roots_to_model(&initial_roots, initial_is_ru));
    win.set_pending_pairs(pending_to_model(&pairing.list_pending()));
    win.set_paired_devices(devices_to_model(&pairing.list_devices()));

    // Decode covers in parallel off the UI thread so window opens instantly.
    spawn_decode_covers_bg(initial_cover_paths, &rt, Arc::clone(&st), win.as_weak());

    // Heal orphan records off the blocking startup path.
    {
        let app_bg = app.clone();
        let rt_bg = Arc::clone(&rt);
        let st_bg = Arc::clone(&st);
        let w_bg = win.as_weak();
        rt.spawn(async move {
            if let Ok((m, e, w)) = app_bg.library().cleanup_orphans().await {
                if m > 0 || e > 0 || w > 0 {
                    refresh_library_async(app_bg, &rt_bg, st_bg, w_bg);
                }
            }
        });
    }

    // Callbacks: Library
    {
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_search_changed(move |q| {
            let query = q.to_string();
            let works = {
                let mut g = st_c.lock().expect("state lock");
                g.search_query = query.clone();
                g.works.clone()
            };
            if let Some(w) = weak.upgrade() {
                w.set_works(filtered_works_model(&works, &query));
            }
        });
    }
    {
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_select_work(move |id| {
            let id_s = id.to_string();
            let found = {
                let mut g = st_c.lock().expect("state lock");
                g.selected_work_id = Some(id_s.clone());
                g.works
                    .iter()
                    .find(|w| w.work.id.to_string() == id_s)
                    .cloned()
            };
            if let (Some(w), Some(entry)) = (weak.upgrade(), found) {
                w.set_detail_work(work_to_ui(&entry));
                w.set_show_detail(true);
            }
        });
    }
    {
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_close_detail(move || {
            st_c.lock().expect("state lock").selected_work_id = None;
            if let Some(w) = weak.upgrade() {
                w.set_show_detail(false);
            }
        });
    }
    {
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_open_reader(move |id| {
            open_reader_for_work(
                id.to_string(),
                app_c.clone(),
                &rt_c,
                Arc::clone(&st_c),
                weak.clone(),
            );
        });
    }
    {
        let app_c = app.clone();
        let pl_c = Arc::clone(&player);
        let rt_c = Arc::clone(&rt);
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_open_audio(move |id| {
            open_audio_for_work(
                id.to_string(),
                app_c.clone(),
                Arc::clone(&pl_c),
                &rt_c,
                Arc::clone(&st_c),
                weak.clone(),
            );
        });
    }

    // Callbacks: Tailscale / Pairing
    {
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_copy_tailscale_url(move || {
            let url = st_c.lock().expect("state lock").last_ts_url.clone();
            if !url.is_empty() && copy_to_clipboard(&url) {
                st_c.lock().expect("state lock").copied_until =
                    Some(Instant::now() + Duration::from_secs(2));
                if let Some(w) = weak.upgrade() {
                    w.set_url_copied(true);
                }
            }
        });
    }
    {
        let st_c = Arc::clone(&st);
        win.on_copy_local_url(move || {
            let url = st_c.lock().expect("state lock").last_local_url.clone();
            let _ = copy_to_clipboard(&url);
        });
    }
    {
        let pairing_c = Arc::clone(&pairing);
        let weak = win.as_weak();
        win.on_approve_pair(move |req_id| {
            let _ = pairing_c.approve_request(req_id.as_str());
            if let Some(w) = weak.upgrade() {
                w.set_pending_pairs(pending_to_model(&pairing_c.list_pending()));
                w.set_paired_devices(devices_to_model(&pairing_c.list_devices()));
            }
        });
    }
    {
        let pairing_c = Arc::clone(&pairing);
        let weak = win.as_weak();
        win.on_reject_pair(move |req_id| {
            let _ = pairing_c.reject_request(req_id.as_str());
            if let Some(w) = weak.upgrade() {
                w.set_pending_pairs(pending_to_model(&pairing_c.list_pending()));
            }
        });
    }
    {
        let pairing_c = Arc::clone(&pairing);
        let weak = win.as_weak();
        win.on_revoke_device(move |dev_id| {
            let _ = pairing_c.revoke_device(dev_id.as_str());
            if let Some(w) = weak.upgrade() {
                w.set_paired_devices(devices_to_model(&pairing_c.list_devices()));
            }
        });
    }
    {
        let pairing_c = Arc::clone(&pairing);
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_refresh_sync(move || {
            let is_ru = st_c.lock().expect("state lock").is_ru;
            let (label, conn) = format_tailscale_state(tailscale_backend_state().as_deref(), is_ru);
            if let Some(w) = weak.upgrade() {
                w.set_tailscale_state(label.into());
                w.set_tailscale_connected(conn);
                w.set_pending_pairs(pending_to_model(&pairing_c.list_pending()));
                w.set_paired_devices(devices_to_model(&pairing_c.list_devices()));
            }
            refresh_library_async(app_c.clone(), &rt_c, Arc::clone(&st_c), weak.clone());
        });
    }

    // Callbacks: Reader
    {
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_reader_prev_chapter(move || {
            switch_reader_chapter(-1, app_c.clone(), &rt_c, Arc::clone(&st_c), weak.clone());
        });
    }
    {
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_reader_next_chapter(move || {
            switch_reader_chapter(1, app_c.clone(), &rt_c, Arc::clone(&st_c), weak.clone());
        });
    }
    {
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_reader_font_dec(move || {
            let mut g = st_c.lock().expect("state lock");
            g.reader_font_size = (g.reader_font_size - 1).max(12);
            let sz = g.reader_font_size;
            if let Some(w) = weak.upgrade() {
                w.set_reader_font_size(sz);
            }
        });
    }
    {
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_reader_font_inc(move || {
            let mut g = st_c.lock().expect("state lock");
            g.reader_font_size = (g.reader_font_size + 1).min(30);
            let sz = g.reader_font_size;
            if let Some(w) = weak.upgrade() {
                w.set_reader_font_size(sz);
            }
        });
    }
    {
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let weak = win.as_weak();
        win.on_reader_set_theme(move |idx| {
            if let Some(w) = weak.upgrade() {
                w.set_reader_theme_index(idx);
            }
            let theme = match idx {
                1 => ReaderTheme::Dark,
                2 => ReaderTheme::Sepia,
                _ => ReaderTheme::Light,
            };
            let app_bg = app_c.clone();
            rt_c.spawn(async move {
                if let Ok(mut s) = app_bg.settings().load().await {
                    s.reader.theme = theme;
                    let _ = app_bg.settings().save(&s).await;
                }
            });
        });
    }

    // Callbacks: Settings
    {
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_set_language(move |is_ru| {
            let roots = {
                let mut g = st_c.lock().expect("state lock");
                g.is_ru = is_ru;
                g.roots.clone()
            };
            let (label, conn) = format_tailscale_state(tailscale_backend_state().as_deref(), is_ru);
            if let Some(w) = weak.upgrade() {
                w.set_is_ru(is_ru);
                w.set_tailscale_state(label.into());
                w.set_tailscale_connected(conn);
                w.set_library_roots(roots_to_model(&roots, is_ru));
            }
            let locale = if is_ru { "ru" } else { "en" }.to_string();
            let app_bg = app_c.clone();
            rt_c.spawn(async move {
                if let Ok(mut s) = app_bg.settings().load().await {
                    s.locale = locale;
                    let _ = app_bg.settings().save(&s).await;
                }
            });
        });
    }
    {
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let weak = win.as_weak();
        win.on_set_dark_mode(move |dark| {
            if let Some(w) = weak.upgrade() {
                w.set_dark_mode(dark);
            }
            let mode = if dark {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            let app_bg = app_c.clone();
            rt_c.spawn(async move {
                if let Ok(mut s) = app_bg.settings().load().await {
                    s.theme_mode = mode;
                    let _ = app_bg.settings().save(&s).await;
                }
            });
        });
    }
    {
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_add_folder(move |raw_path| {
            let path = raw_path.trim().to_string();
            if path.is_empty() {
                return;
            }
            let is_ru = st_c.lock().expect("state lock").is_ru;
            let app_bg = app_c.clone();
            let rt_bg = Arc::clone(&rt_c);
            let st_bg = Arc::clone(&st_c);
            let w_bg = weak.clone();
            rt_c.spawn(async move {
                match app_bg
                    .library()
                    .add_local_root(&path, ContentHint::Mixed)
                    .await
                {
                    Ok(_) => {
                        let w_clear = w_bg.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = w_clear.upgrade() {
                                w.set_new_folder_path("".into());
                            }
                        });
                        run_library_scan(app_bg, &rt_bg, st_bg, w_bg);
                    }
                    Err(err) => {
                        let msg =
                            format!("{}: {err}", tr(is_ru, "Invalid folder", "Неверная папка"));
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = w_bg.upgrade() {
                                w.set_scan_status(msg.into());
                            }
                        });
                    }
                }
            });
        });
    }
    {
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_remove_folder(move |id_str| {
            let Ok(root_id) = audionia_domain::LibraryRootId::parse(id_str.as_str()) else {
                return;
            };
            let app_bg = app_c.clone();
            let rt_bg = Arc::clone(&rt_c);
            let st_bg = Arc::clone(&st_c);
            let w_bg = weak.clone();
            rt_c.spawn(async move {
                let _ = app_bg.library().remove_root(root_id).await;
                let _ = app_bg.library().cleanup_orphans().await;
                refresh_library_async(app_bg, &rt_bg, st_bg, w_bg);
            });
        });
    }
    {
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        win.on_rescan_library(move || {
            run_library_scan(app_c.clone(), &rt_c, Arc::clone(&st_c), weak.clone());
        });
    }

    // Callbacks: Audio Player
    {
        let pl_c = Arc::clone(&player);
        win.on_player_toggle_play(move || {
            let snap = pl_c.snapshot();
            if snap.state == PlaybackState::Playing {
                let _ = pl_c.pause();
            } else {
                let _ = pl_c.play();
            }
        });
    }
    {
        let pl_c = Arc::clone(&player);
        win.on_player_seek_back(move || {
            let _ = pl_c.seek_relative_ms(-15_000);
        });
    }
    {
        let pl_c = Arc::clone(&player);
        win.on_player_seek_forward(move || {
            let _ = pl_c.seek_relative_ms(30_000);
        });
    }
    {
        let pl_c = Arc::clone(&player);
        win.on_player_prev_chapter(move || {
            let _ = pl_c.previous_chapter();
        });
    }
    {
        let pl_c = Arc::clone(&player);
        win.on_player_next_chapter(move || {
            let _ = pl_c.next_chapter();
        });
    }
    {
        let pl_c = Arc::clone(&player);
        win.on_player_cycle_speed(move || {
            let current = pl_c.snapshot().speed;
            let idx = SPEED_STEPS
                .iter()
                .position(|&s| (s - current).abs() < 0.05)
                .unwrap_or(2);
            let next = SPEED_STEPS[(idx + 1) % SPEED_STEPS.len()];
            let _ = pl_c.set_speed(next);
        });
    }
    {
        let pl_c = Arc::clone(&player);
        win.on_player_cycle_sleep(move || {
            let next = match pl_c.snapshot().sleep_timer {
                SleepTimerSpec::Off => SleepTimerSpec::Minutes(15),
                SleepTimerSpec::Minutes(15) => SleepTimerSpec::Minutes(30),
                SleepTimerSpec::Minutes(30) => SleepTimerSpec::Minutes(45),
                SleepTimerSpec::Minutes(45) => SleepTimerSpec::Minutes(60),
                SleepTimerSpec::Minutes(_) | SleepTimerSpec::EndOfChapter => SleepTimerSpec::Off,
            };
            let _ = pl_c.set_sleep_timer(next);
        });
    }
    {
        let pl_c = Arc::clone(&player);
        win.on_player_seek_fraction(move |frac| {
            let dur = pl_c.snapshot().duration_ms;
            if dur > 0 {
                let target = (dur as f64 * f64::from(frac.clamp(0.0, 1.0))) as u64;
                let _ = pl_c.seek_ms(target);
            }
        });
    }

    // Timer 1: Revision-gated pairing/catalog sync (ZERO idle DB queries!) + async netdiag every 15s
    let pairing_timer = Timer::default();
    {
        let pairing_c = Arc::clone(&pairing);
        let catalog_rev_c = Arc::clone(&catalog_rev);
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        pairing_timer.start(
            TimerMode::Repeated,
            Duration::from_millis(1500),
            move || {
                let cur_pair_rev = pairing_c.revision();
                let cur_cat_rev = catalog_rev_c.load(Ordering::Relaxed);
                let (tick, is_ru, clear_copied, pair_changed, cat_changed) = {
                    let mut g = st_c.lock().expect("state lock");
                    g.poll_tick = g.poll_tick.wrapping_add(1);
                    let clear = g.copied_until.is_some_and(|t| Instant::now() >= t);
                    if clear {
                        g.copied_until = None;
                    }
                    let p_changed = g.last_pairing_rev != cur_pair_rev;
                    if p_changed {
                        g.last_pairing_rev = cur_pair_rev;
                    }
                    let c_changed = g.last_catalog_rev != cur_cat_rev;
                    if c_changed {
                        g.last_catalog_rev = cur_cat_rev;
                    }
                    (g.poll_tick, g.is_ru, clear, p_changed, c_changed)
                };
                if let Some(w) = weak.upgrade() {
                    if pair_changed {
                        w.set_pending_pairs(pending_to_model(&pairing_c.list_pending()));
                        w.set_paired_devices(devices_to_model(&pairing_c.list_devices()));
                    }
                    if clear_copied {
                        w.set_url_copied(false);
                    }
                }
                if tick % 10 == 0 {
                    let w_bg = weak.clone();
                    rt_c.spawn(async move {
                        let raw_state = tokio::task::spawn_blocking(tailscale_backend_state)
                            .await
                            .ok()
                            .flatten();
                        let (label, conn) = format_tailscale_state(raw_state.as_deref(), is_ru);
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(w) = w_bg.upgrade() {
                                w.set_tailscale_state(label.into());
                                w.set_tailscale_connected(conn);
                            }
                        });
                    });
                }
                if cat_changed {
                    refresh_library_async(app_c.clone(), &rt_c, Arc::clone(&st_c), weak.clone());
                }
            },
        );
    }

    // Timer 2: Audio player UI tick every 250ms (dirty-checked so idle audio causes 0 UI redraws)
    let audio_timer = Timer::default();
    {
        let pl_c = Arc::clone(&player);
        let app_c = app.clone();
        let rt_c = Arc::clone(&rt);
        let st_c = Arc::clone(&st);
        let weak = win.as_weak();
        audio_timer.start(TimerMode::Repeated, Duration::from_millis(250), move || {
            let snap = pl_c.snapshot();
            if let Some(w) = weak.upgrade() {
                if w.get_has_active_audio() {
                    let is_playing = snap.state == PlaybackState::Playing;
                    let pos_lbl = format_clock_ms(snap.position_ms);
                    let dur_lbl = format_clock_ms(snap.duration_ms);
                    let frac = if snap.duration_ms > 0 {
                        (snap.position_ms as f32 / snap.duration_ms as f32).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let speed_lbl = format!(
                        "{}x",
                        format!("{:.2}", snap.speed)
                            .trim_end_matches('0')
                            .trim_end_matches('.')
                    );
                    let sleep_lbl = match snap.sleep_timer_remaining_ms {
                        Some(ms) if ms > 0 => format_clock_ms(ms),
                        _ => String::new(),
                    };

                    let save_payload = {
                        let mut g = st_c.lock().expect("state lock");
                        if g.last_audio_ui.is_playing != is_playing {
                            g.last_audio_ui.is_playing = is_playing;
                            w.set_is_playing(is_playing);
                        }
                        if g.last_audio_ui.pos_label != pos_lbl {
                            g.last_audio_ui.pos_label = pos_lbl.clone();
                            w.set_player_position_label(pos_lbl.into());
                        }
                        if g.last_audio_ui.dur_label != dur_lbl {
                            g.last_audio_ui.dur_label = dur_lbl.clone();
                            w.set_player_duration_label(dur_lbl.into());
                        }
                        let bits = frac.to_bits();
                        if g.last_audio_ui.progress_bits != bits {
                            g.last_audio_ui.progress_bits = bits;
                            w.set_player_progress(frac);
                        }
                        if g.last_audio_ui.speed_label != speed_lbl {
                            g.last_audio_ui.speed_label = speed_lbl.clone();
                            w.set_player_speed(snap.speed);
                            w.set_player_speed_label(speed_lbl.into());
                        }
                        if let Some(ch) = snap.chapter_title {
                            if g.last_audio_ui.chapter != ch {
                                g.last_audio_ui.chapter = ch.clone();
                                w.set_player_chapter(ch.into());
                            }
                        }
                        if g.last_audio_ui.sleep_label != sleep_lbl {
                            g.last_audio_ui.sleep_label = sleep_lbl.clone();
                            w.set_sleep_timer_label(sleep_lbl.into());
                        }

                        if is_playing {
                            let should_save = g
                                .last_listen_save
                                .map(|t| t.elapsed() >= Duration::from_secs(5))
                                .unwrap_or(true);
                            if should_save {
                                g.last_listen_save = Some(Instant::now());
                                match (g.player_work_id, g.player_edition_id) {
                                    (Some(wid), Some(eid)) => Some((
                                        wid,
                                        eid,
                                        snap.position_ms,
                                        snap.duration_ms,
                                        snap.speed,
                                        frac,
                                    )),
                                    _ => None,
                                }
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    };
                    if let Some((wid, eid, pos, dur, speed, frac)) = save_payload {
                        let app_bg = app_c.clone();
                        rt_c.spawn(async move {
                            let _ = app_bg
                                .audio()
                                .save_listening_position(ListeningProgress {
                                    work_id: wid,
                                    edition_id: eid,
                                    audio_chapter_id: None,
                                    media_asset_id: None,
                                    position_ms: pos,
                                    total_duration_ms: dur,
                                    playback_speed: speed,
                                    fraction: frac,
                                    updated_at: Utc::now(),
                                })
                                .await;
                        });
                    }
                }
            }
        });
    }

    win.run().expect("Slint event loop error");

    // Graceful shutdown
    let _ = player.stop();
    rt.block_on(async {
        server.shutdown(Duration::from_secs(3)).await;
        app.shutdown().await;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_and_code_contain_no_em_dashes() {
        let slint_src = include_str!("../ui/app.slint");
        let rs_src = include_str!("main.rs");
        assert!(
            !slint_src.contains('\u{2014}'),
            "ui/app.slint must not contain em dashes"
        );
        assert!(
            !rs_src.contains('\u{2014}'),
            "src/main.rs must not contain em dashes"
        );
    }

    #[test]
    fn url_and_locale_helpers_work() {
        assert_eq!(normalize_locale(Some("ru-RU")), "ru");
        assert_eq!(normalize_locale(Some("EN")), "en");
        assert_eq!(normalize_locale(None), "en");

        let lan = vec!["192.168.1.10".to_string(), "10.0.0.5".to_string()];
        assert_eq!(
            format_lan_urls(&lan, 8095),
            "http://192.168.1.10:8095, http://10.0.0.5:8095"
        );
        assert_eq!(format_clock_ms(65_000), "1:05");
        assert_eq!(format_clock_ms(3_665_000), "1:01:05");

        let (label_en, conn_en) = format_tailscale_state(Some("Running"), false);
        assert!(conn_en);
        assert_eq!(label_en, "Connected");
        let (label_ru, conn_ru) = format_tailscale_state(None, true);
        assert!(!conn_ru);
        assert_eq!(label_ru, "Не обнаружен");
    }
}
