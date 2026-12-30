mod folder_picker;
mod i18n;
mod platform;
mod renderer;

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use audionia_app::AudioniaApp;
use audionia_domain::{
    ActivityKind, ActivitySummary, ApplicationSettings, Author, AuthorId, Bookmark, Chapter,
    ChapterId, ContentHint, Edition, EditionId, EditionKind, LibraryRoot, ListeningProgress,
    MotionPreference, QueueItem, ReaderTheme, ReadingProgress, Series, SeriesId, SyncGranularity,
    SyncMappingId, TextBlock, ThemeMode, Work, WorkId, WorkProgressState,
};
use slint::{Color, ComponentHandle, ModelRc, Timer, TimerMode, VecModel};

slint::include_modules!();

#[derive(Clone)]
struct CachedWork {
    work: Work,
    authors_label: String,
    editions: Vec<Edition>,
    progress: Option<WorkProgressState>,
}

#[derive(Default)]
struct DesktopState {
    locale: String,
    roots: Vec<LibraryRoot>,
    works: Vec<CachedWork>,
    authors: Vec<Author>,
    author_work_counts: HashMap<AuthorId, usize>,
    series: Vec<Series>,
    series_work_counts: HashMap<SeriesId, usize>,
    stats_summary: Option<ActivitySummary>,
    queue: Vec<QueueItem>,
    current_queue_pos: Option<usize>,
    search_query: String,
    format_filter: i32,
    sort_mode: i32,
    selected_work_id: Option<String>,
    // Active reader state
    active_reader_work_id: Option<WorkId>,
    active_reader_edition_id: Option<EditionId>,
    reader_chapters: Vec<Chapter>,
    active_reader_chapter_id: Option<ChapterId>,
    reader_blocks: Vec<TextBlock>,
    highlighted_block_id: Option<String>,
    reading_session_start: Option<Instant>,
    // Active player state
    active_player_work_id: Option<WorkId>,
    active_player_edition_id: Option<EditionId>,
    active_sync_mapping_id: Option<SyncMappingId>,
    last_listen_save: Option<Instant>,
    listening_last_tick: Option<Instant>,
    listening_accum_ms: u64,
}

fn theme_mode_to_index(mode: ThemeMode) -> i32 {
    match mode {
        ThemeMode::System => 0,
        ThemeMode::Light => 1,
        ThemeMode::Dark => 2,
    }
}

fn index_to_theme_mode(idx: i32) -> ThemeMode {
    match idx {
        1 => ThemeMode::Light,
        2 => ThemeMode::Dark,
        _ => ThemeMode::System,
    }
}

fn resolve_dark_mode(mode: ThemeMode, system_dark: bool) -> bool {
    match mode {
        ThemeMode::System => system_dark,
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
    }
}

fn motion_pref_to_index(pref: MotionPreference) -> i32 {
    match pref {
        MotionPreference::System => 0,
        MotionPreference::Normal => 1,
        MotionPreference::Reduced => 2,
    }
}

fn index_to_motion_pref(idx: i32) -> MotionPreference {
    match idx {
        1 => MotionPreference::Normal,
        2 => MotionPreference::Reduced,
        _ => MotionPreference::System,
    }
}

fn resolve_reduced_motion(pref: MotionPreference, system_reduced: bool) -> bool {
    match pref {
        MotionPreference::System => system_reduced,
        MotionPreference::Normal => false,
        MotionPreference::Reduced => true,
    }
}

fn reader_theme_to_index(theme: ReaderTheme) -> i32 {
    match theme {
        ReaderTheme::Light => 0,
        ReaderTheme::Dark => 1,
        ReaderTheme::Sepia => 2,
    }
}

fn index_to_reader_theme(idx: i32) -> ReaderTheme {
    match idx {
        1 => ReaderTheme::Dark,
        2 => ReaderTheme::Sepia,
        _ => ReaderTheme::Light,
    }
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

fn load_cover_from_path(path: Option<&str>) -> (bool, slint::Image) {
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
    st: Arc<Mutex<DesktopState>>,
    weak: slint::Weak<AudioniaWindow>,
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
            let permit = sem.clone().acquire_owned().await;
            let Ok(permit) = permit else { continue };
            join_set.spawn_blocking(move || {
                let _p = permit;
                let decoded = decode_thumbnail_rgba8(&path, 320)?;
                Some((path, decoded))
            });
        }
        let mut decoded_batch = Vec::new();
        while let Some(res) = join_set.join_next().await {
            if let Ok(Some(item)) = res {
                decoded_batch.push(item);
            }
        }
        if decoded_batch.is_empty() {
            return;
        }
        let _ = slint::invoke_from_event_loop(move || {
            COVER_CACHE.with(|cache| {
                let mut map = cache.borrow_mut();
                for (path, (w, h, rgba)) in decoded_batch {
                    let img = slint::Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                        &rgba, w, h,
                    ));
                    map.insert(path, img);
                }
            });
            if let Some(win) = weak.upgrade() {
                let guard = st.lock().expect("state lock");
                apply_work_models(&win, &guard);
                if let Some(sel) = guard.selected_work_id.as_deref() {
                    if let Some(entry) = guard.works.iter().find(|w| w.work.id.to_string() == sel) {
                        win.set_selected_work(work_to_ui(entry));
                    }
                }
                if let Some(pid) = guard.active_player_work_id {
                    if let Some(entry) = guard.works.iter().find(|w| w.work.id == pid) {
                        let (has_cov, cov_img) =
                            load_cover_from_path(entry.work.cover_cache_path.as_deref());
                        win.set_player_has_cover_image(has_cov);
                        win.set_player_cover_image(cov_img);
                    }
                }
            }
        });
    });
}

fn work_to_ui(entry: &CachedWork) -> UiWorkItem {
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

    let year_label = entry
        .work
        .published_year
        .map(|y| y.to_string())
        .unwrap_or_default();

    let (has_cover_image, cover_image) =
        load_cover_from_path(entry.work.cover_cache_path.as_deref());

    UiWorkItem {
        id: entry.work.id.to_string().into(),
        title: entry.work.title.clone().into(),
        author: entry.authors_label.clone().into(),
        series_label: entry
            .work
            .series_index
            .as_ref()
            .map(|idx| format!("Book {idx}"))
            .unwrap_or_default()
            .into(),
        year_label: year_label.into(),
        language: entry.work.language.clone().unwrap_or_default().into(),
        description: entry.work.description.clone().unwrap_or_default().into(),
        has_ebook,
        has_audio,
        is_synced: false,
        is_favorite: entry.work.is_favorite,
        reading_progress,
        listening_progress,
        reading_label: reading_label.into(),
        listening_label: listening_label.into(),
        cover_initials: initials_for(&entry.work.title).into(),
        cover_tint: cover_tint_for(&entry.work.title),
        has_cover_image,
        cover_image,
    }
}

fn locale_to_index(locale: &str) -> i32 {
    if i18n::normalize_locale(Some(locale)) == "ru" {
        1
    } else {
        0
    }
}

fn index_to_locale(idx: i32) -> &'static str {
    if idx == 1 {
        "ru"
    } else {
        "en"
    }
}

fn format_activity_duration(secs: u64, locale: &str) -> String {
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    if hours > 0 {
        if i18n::normalize_locale(Some(locale)) == "ru" {
            format!("{hours}ч {minutes:02}м")
        } else {
            format!("{hours}h {minutes:02}m")
        }
    } else if minutes > 0 {
        if i18n::normalize_locale(Some(locale)) == "ru" {
            format!("{minutes}м")
        } else {
            format!("{minutes}m")
        }
    } else if i18n::normalize_locale(Some(locale)) == "ru" {
        format!("{secs}с")
    } else {
        format!("{secs}s")
    }
}

fn apply_stats_summary(window: &AudioniaWindow, summary: Option<&ActivitySummary>, locale: &str) {
    let s = summary.cloned().unwrap_or(ActivitySummary {
        total_reading_seconds: 0,
        total_listening_seconds: 0,
        today_reading_seconds: 0,
        today_listening_seconds: 0,
        session_count: 0,
        daily: Vec::new(),
    });
    let today_r = format!(
        "{}: {}",
        i18n::tr(locale, "Today read", "Сегодня чтение"),
        format_activity_duration(s.today_reading_seconds, locale)
    );
    let today_l = format!(
        "{}: {}",
        i18n::tr(locale, "Today listen", "Сегодня аудио"),
        format_activity_duration(s.today_listening_seconds, locale)
    );
    let total_r = format!(
        "{}: {}",
        i18n::tr(locale, "Total read", "Всего чтение"),
        format_activity_duration(s.total_reading_seconds, locale)
    );
    let total_l = format!(
        "{}: {}",
        i18n::tr(locale, "Total listen", "Всего аудио"),
        format_activity_duration(s.total_listening_seconds, locale)
    );
    let sessions = format!(
        "{}: {}",
        i18n::tr(locale, "Sessions", "Сессии"),
        s.session_count
    );
    window.set_today_reading_label(today_r.into());
    window.set_today_listening_label(today_l.into());
    window.set_total_reading_label(total_r.into());
    window.set_total_listening_label(total_l.into());
    window.set_sessions_count_label(sessions.into());
}

fn queue_to_model(queue: &[QueueItem], works: &[CachedWork], locale: &str) -> ModelRc<UiQueueItem> {
    let items: Vec<UiQueueItem> = queue
        .iter()
        .map(|q| {
            let entry = works.iter().find(|w| w.work.id == q.work_id);
            let is_available = entry
                .map(|w| w.editions.iter().any(|e| e.id == q.edition_id))
                .unwrap_or(false);
            let title = entry.map(|w| w.work.title.clone()).unwrap_or_else(|| {
                i18n::tr(locale, "Unknown work", "Неизвестная книга").to_string()
            });
            let author = entry.map(|w| w.authors_label.clone()).unwrap_or_default();
            UiQueueItem {
                position: q.position as i32,
                work_id: q.work_id.to_string().into(),
                edition_id: q.edition_id.to_string().into(),
                title: title.into(),
                author: author.into(),
                is_available,
            }
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn refresh_stats_bg(
    app: AudioniaApp,
    rt: &Arc<tokio::runtime::Runtime>,
    st: Arc<Mutex<DesktopState>>,
    weak: slint::Weak<AudioniaWindow>,
) {
    rt.spawn(async move {
        if let Ok(summary) = app.stats().summary(7).await {
            let locale = {
                let mut guard = st.lock().expect("state lock");
                guard.stats_summary = Some(summary.clone());
                guard.locale.clone()
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = weak.upgrade() {
                    apply_stats_summary(&win, Some(&summary), &locale);
                }
            });
        }
    });
}

fn flush_reading_session(
    st: &Arc<Mutex<DesktopState>>,
    app: &AudioniaApp,
    rt: &Arc<tokio::runtime::Runtime>,
    weak: Option<slint::Weak<AudioniaWindow>>,
) {
    let payload = {
        let mut guard = st.lock().expect("state lock");
        let start = guard.reading_session_start.take();
        start.and_then(|t| {
            let secs = t.elapsed().as_secs();
            if secs > 0 {
                guard
                    .active_reader_work_id
                    .map(|wid| (wid, guard.active_reader_edition_id, secs))
            } else {
                None
            }
        })
    };
    if let Some((wid, eid, secs)) = payload {
        let app_bg = app.clone();
        let st_bg = st.clone();
        rt.spawn(async move {
            let _ = app_bg
                .stats()
                .record_session(wid, eid, ActivityKind::Reading, secs)
                .await;
            if let Some(w) = weak {
                if let Ok(summary) = app_bg.stats().summary(7).await {
                    let locale = {
                        let mut guard = st_bg.lock().expect("state lock");
                        guard.stats_summary = Some(summary.clone());
                        guard.locale.clone()
                    };
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = w.upgrade() {
                            apply_stats_summary(&win, Some(&summary), &locale);
                        }
                    });
                }
            }
        });
    }
}

fn flush_listening_session(
    st: &Arc<Mutex<DesktopState>>,
    app: &AudioniaApp,
    rt: &Arc<tokio::runtime::Runtime>,
    weak: Option<slint::Weak<AudioniaWindow>>,
) {
    let payload = {
        let mut guard = st.lock().expect("state lock");
        let secs = guard.listening_accum_ms / 1000;
        if secs > 0 {
            if let Some(wid) = guard.active_player_work_id {
                guard.listening_accum_ms %= 1000;
                Some((wid, guard.active_player_edition_id, secs))
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some((wid, eid, secs)) = payload {
        let app_bg = app.clone();
        let st_bg = st.clone();
        rt.spawn(async move {
            let _ = app_bg
                .stats()
                .record_session(wid, eid, ActivityKind::Listening, secs)
                .await;
            if let Some(w) = weak {
                if let Ok(summary) = app_bg.stats().summary(7).await {
                    let locale = {
                        let mut guard = st_bg.lock().expect("state lock");
                        guard.stats_summary = Some(summary.clone());
                        guard.locale.clone()
                    };
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = w.upgrade() {
                            apply_stats_summary(&win, Some(&summary), &locale);
                        }
                    });
                }
            }
        });
    }
}

fn roots_to_model(roots: &[LibraryRoot], locale: &str) -> ModelRc<UiLibraryRootItem> {
    let not_scanned = i18n::tr(locale, "Not scanned", "Не сканировалась");
    let items: Vec<UiLibraryRootItem> = roots
        .iter()
        .map(|r| UiLibraryRootItem {
            id: r.id.to_string().into(),
            display_name: r.display_name.clone().into(),
            path: r.path.clone().into(),
            content_hint: r.content_hint.as_str().into(),
            last_scan_label: r
                .last_scan_at
                .map(|ts| ts.format("%Y-%m-%d").to_string())
                .unwrap_or_else(|| not_scanned.to_string())
                .into(),
            is_enabled: r.is_enabled,
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn format_duration_ms(ms: u64) -> String {
    let total_sec = ms / 1000;
    let hours = total_sec / 3600;
    let minutes = (total_sec % 3600) / 60;
    if hours > 0 {
        format!("{hours}h {minutes:02}m")
    } else {
        format!("{minutes}m")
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

fn chapters_to_model(chapters: &[Chapter], active_id: Option<ChapterId>) -> ModelRc<UiChapterItem> {
    let items: Vec<UiChapterItem> = chapters
        .iter()
        .map(|ch| UiChapterItem {
            id: ch.id.to_string().into(),
            index: ch.chapter_index,
            title: ch.title.clone().into(),
            location_label: ch
                .start_page
                .map(|p| format!("p. {p}"))
                .unwrap_or_default()
                .into(),
            is_current: Some(ch.id) == active_id,
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn blocks_to_model(blocks: &[TextBlock], highlighted_id: Option<&str>) -> ModelRc<UiTextBlockItem> {
    let items: Vec<UiTextBlockItem> = blocks
        .iter()
        .map(|b| UiTextBlockItem {
            id: b.id.to_string().into(),
            kind: b.kind.as_str().into(),
            text: b.raw_text.clone().into(),
            is_highlighted: highlighted_id == Some(b.id.to_string().as_str()),
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn bookmarks_to_model(bookmarks: &[Bookmark]) -> ModelRc<UiBookmarkItem> {
    let items: Vec<UiBookmarkItem> = bookmarks
        .iter()
        .map(|bm| {
            let pos = if let Some(ms) = bm.audio_position_ms {
                format_clock_ms(ms)
            } else if let Some(off) = bm.char_offset {
                format!("Offset {off}")
            } else {
                String::new()
            };
            UiBookmarkItem {
                id: bm.id.to_string().into(),
                label: bm
                    .label
                    .clone()
                    .unwrap_or_else(|| "Bookmark".to_string())
                    .into(),
                excerpt: bm.excerpt.clone().unwrap_or_default().into(),
                position_label: pos.into(),
                kind_label: bm.kind.as_str().into(),
            }
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn sync_label(granularity: SyncGranularity, confidence: f32) -> String {
    let band = audionia_domain::ConfidenceBand::from_score(confidence);
    let band_str = match band {
        audionia_domain::ConfidenceBand::High => "High",
        audionia_domain::ConfidenceBand::Medium => "Medium",
        audionia_domain::ConfidenceBand::Low => "Low",
    };
    let gran = match granularity {
        SyncGranularity::Chapter => "Chapter sync",
        SyncGranularity::Paragraph => "Paragraph sync",
        SyncGranularity::Sentence => "Sentence sync",
        SyncGranularity::Word => "Word sync",
    };
    format!(
        "{gran} ({band_str}, {}%)",
        (confidence * 100.0).round() as i32
    )
}

fn editions_to_model(editions: &[Edition]) -> ModelRc<UiEditionItem> {
    let items: Vec<UiEditionItem> = editions
        .iter()
        .map(|e| {
            let detail_label = match e.kind {
                EditionKind::Ebook => e
                    .page_count
                    .map(|p| format!("{p} pages"))
                    .unwrap_or_default(),
                EditionKind::Audiobook => e
                    .total_duration_ms
                    .map(format_duration_ms)
                    .unwrap_or_default(),
            };
            UiEditionItem {
                id: e.id.to_string().into(),
                kind_label: if e.kind == EditionKind::Ebook {
                    "Ebook"
                } else {
                    "Audiobook"
                }
                .into(),
                format_label: e.format.as_str().to_uppercase().into(),
                title: e.title.clone().into(),
                detail_label: detail_label.into(),
                narrator: e.narrator.clone().unwrap_or_default().into(),
            }
        })
        .collect();
    ModelRc::new(VecModel::from(items))
}

fn apply_filtered_works_only(window: &AudioniaWindow, state: &DesktopState) {
    let q = state.search_query.trim().to_ascii_lowercase();
    let mut filtered: Vec<&CachedWork> = state
        .works
        .iter()
        .filter(|entry| {
            let matches_query = q.is_empty()
                || entry.work.title.to_ascii_lowercase().contains(&q)
                || entry.authors_label.to_ascii_lowercase().contains(&q);
            if !matches_query {
                return false;
            }
            let has_ebook = entry.editions.iter().any(|e| e.kind == EditionKind::Ebook);
            let has_audio = entry
                .editions
                .iter()
                .any(|e| e.kind == EditionKind::Audiobook);
            match state.format_filter {
                1 => has_ebook,
                2 => has_audio,
                3 => has_ebook && has_audio,
                _ => true,
            }
        })
        .collect();

    match state.sort_mode {
        2 => filtered.sort_by(|a, b| b.work.created_at.cmp(&a.work.created_at)),
        _ => filtered.sort_by(|a, b| a.work.sort_title.cmp(&b.work.sort_title)),
    }

    let ui_filtered: Vec<UiWorkItem> = filtered.iter().map(|e| work_to_ui(e)).collect();
    window.set_all_works(ModelRc::new(VecModel::from(ui_filtered)));
}

fn apply_work_models(window: &AudioniaWindow, state: &DesktopState) {
    apply_filtered_works_only(window, state);

    let continue_reading: Vec<UiWorkItem> = state
        .works
        .iter()
        .filter(|e| {
            e.progress
                .as_ref()
                .and_then(|p| p.reading.as_ref())
                .map(|r| r.fraction > 0.0 && r.fraction < 1.0)
                .unwrap_or(false)
        })
        .map(work_to_ui)
        .collect();
    window.set_continue_reading(ModelRc::new(VecModel::from(continue_reading)));

    let continue_listening: Vec<UiWorkItem> = state
        .works
        .iter()
        .filter(|e| {
            e.progress
                .as_ref()
                .and_then(|p| p.listening.as_ref())
                .map(|l| l.fraction > 0.0 && l.fraction < 1.0)
                .unwrap_or(false)
        })
        .map(work_to_ui)
        .collect();
    window.set_continue_listening(ModelRc::new(VecModel::from(continue_listening)));

    let mut recent = state.works.clone();
    recent.sort_by(|a, b| b.work.created_at.cmp(&a.work.created_at));
    let ui_recent: Vec<UiWorkItem> = recent.iter().take(12).map(work_to_ui).collect();
    window.set_recently_added(ModelRc::new(VecModel::from(ui_recent)));

    let ui_favs: Vec<UiWorkItem> = state
        .works
        .iter()
        .filter(|e| e.work.is_favorite)
        .map(work_to_ui)
        .collect();
    window.set_favorites(ModelRc::new(VecModel::from(ui_favs)));
    window.set_work_count(state.works.len() as i32);
}

fn apply_settings_to_window(
    window: &AudioniaWindow,
    settings: &ApplicationSettings,
    system_dark: bool,
    system_reduced: bool,
) {
    window.set_theme_mode_index(theme_mode_to_index(settings.theme_mode));
    window.set_dark_mode(resolve_dark_mode(settings.theme_mode, system_dark));

    window.set_motion_pref_index(motion_pref_to_index(settings.motion_preference));
    window.set_reduced_motion(resolve_reduced_motion(
        settings.motion_preference,
        system_reduced,
    ));

    window.set_reader_theme_index(reader_theme_to_index(settings.reader.theme));
    window.set_reader_font_size(settings.reader.font_size_px);
    window.set_reader_line_height(settings.reader.line_height);
    window.set_reader_max_width(settings.reader.max_text_width_px);

    window.set_default_audio_speed(settings.audio.default_speed);
    window.set_player_speed(settings.audio.default_speed);
    window.set_pause_on_disconnect(settings.audio.pause_on_disconnect);

    window.set_auto_sync_on_import(settings.sync.auto_sync_on_import);
    window.set_auto_scroll_while_listening(settings.sync.auto_scroll_while_listening);
}

fn persist_settings<F>(app: AudioniaApp, rt: Arc<tokio::runtime::Runtime>, mutate: F)
where
    F: FnOnce(&mut ApplicationSettings) + Send + 'static,
{
    rt.spawn(async move {
        match app.settings().load().await {
            Ok(mut settings) => {
                mutate(&mut settings);
                if let Err(err) = app.settings().save(&settings).await {
                    tracing::error!("failed to save settings: {err}");
                }
            }
            Err(err) => tracing::error!("failed to load settings: {err}"),
        }
    });
}

async fn load_cached_works(app: &AudioniaApp) -> Result<Vec<CachedWork>, audionia_app::AppError> {
    let snap = app.library().load_catalog_snapshot(false).await?;
    let mut cached = Vec::with_capacity(snap.works.len());
    for work in snap.works {
        let authors_label = snap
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
            authors_label,
            editions,
            progress,
        });
    }
    Ok(cached)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let args: Vec<String> = std::env::args().collect();
    let smoke_test = args.iter().any(|a| a == "--smoke-test");

    let system_dark = platform::detect_system_dark_mode();
    let system_reduced = platform::detect_system_reduced_motion();

    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?,
    );

    if smoke_test {
        let app = rt.block_on(AudioniaApp::open_in_memory())?;
        let works = rt.block_on(app.library().list_works())?;
        let roots = rt.block_on(app.library().list_roots())?;
        let mut settings = rt.block_on(app.settings().load())?;
        settings.theme_mode = ThemeMode::Dark;
        settings.motion_preference = MotionPreference::Reduced;
        rt.block_on(app.settings().save(&settings))?;
        let reloaded = rt.block_on(app.settings().load())?;
        assert_eq!(reloaded.theme_mode, ThemeMode::Dark);
        assert_eq!(reloaded.motion_preference, MotionPreference::Reduced);
        println!(
            "Audionia smoke-test passed (works={}, roots={}, theme={}, motion=reduced, system_dark={}, system_reduced={})",
            works.len(),
            roots.len(),
            reloaded.theme_mode.as_str(),
            system_dark,
            system_reduced
        );
        rt.block_on(app.shutdown());
        return Ok(());
    }

    let policy =
        renderer::resolve_renderer_policy(&args, std::env::var("SLINT_BACKEND").ok().as_deref());
    tracing::info!("selecting desktop renderer: {}", policy.label());
    renderer::select_desktop_backend(&policy)?;

    let app = rt.block_on(AudioniaApp::open_default())?;
    let (
        initial_settings,
        snap,
        initial_authors,
        initial_series,
        roots,
        initial_stats,
        initial_queue,
    ) = rt.block_on(async {
        let settings = app.settings().load().await?;
        let snap = app.library().load_catalog_snapshot(false).await?;
        let authors = app.library().list_authors().await.unwrap_or_default();
        let series = app.library().list_series().await.unwrap_or_default();
        let roots = app.library().list_roots().await?;
        let stats = app.stats().summary(7).await.ok();
        let queue = app.queue().list().await.unwrap_or_default();
        Ok::<_, audionia_app::AppError>((settings, snap, authors, series, roots, stats, queue))
    })?;

    let initial_locale = if initial_settings.locale.trim().is_empty() {
        i18n::detect_system_locale().to_string()
    } else {
        i18n::normalize_locale(Some(&initial_settings.locale)).to_string()
    };

    let author_work_counts = snap.author_work_counts.clone();
    let series_work_counts = snap.series_work_counts.clone();
    let cover_paths: Vec<String> = snap
        .works
        .iter()
        .filter_map(|w| w.cover_cache_path.clone())
        .collect();
    let cached_works: Vec<CachedWork> = snap
        .works
        .into_iter()
        .map(|work| {
            let authors_label = snap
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
            CachedWork {
                work,
                authors_label,
                editions,
                progress,
            }
        })
        .collect();

    let state = Arc::new(Mutex::new(DesktopState {
        locale: initial_locale.clone(),
        roots: roots.clone(),
        works: cached_works,
        authors: initial_authors,
        author_work_counts,
        series: initial_series,
        series_work_counts,
        stats_summary: initial_stats.clone(),
        queue: initial_queue,
        ..DesktopState::default()
    }));
    let scan_cancel = Arc::new(AtomicBool::new(false));
    let audio_player = Arc::new(app.audio().create_default_player().unwrap_or_else(|err| {
        tracing::warn!("default audio device unavailable ({err}); using headless sink");
        app.audio().create_headless_player()
    }));

    let window = AudioniaWindow::new()?;
    i18n::apply_locale(&window, &initial_locale);
    window.set_language_index(locale_to_index(&initial_locale));
    apply_settings_to_window(&window, &initial_settings, system_dark, system_reduced);
    apply_stats_summary(&window, initial_stats.as_ref(), &initial_locale);
    window.set_data_dir_label(app.data_dir().display().to_string().into());
    window.set_root_count(roots.len() as i32);
    window.set_library_roots(roots_to_model(&roots, &initial_locale));
    window.set_status_message(
        i18n::tr(
            &initial_locale,
            "Local SQLite catalog ready.",
            "Локальный каталог SQLite готов.",
        )
        .into(),
    );

    {
        let st = state.lock().expect("state lock");
        apply_work_models(&window, &st);
        window.set_queue_items(queue_to_model(&st.queue, &st.works, &st.locale));
        let author_items: Vec<UiAuthorItem> = st
            .authors
            .iter()
            .map(|a| UiAuthorItem {
                id: a.id.to_string().into(),
                name: a.name.clone().into(),
                initials: initials_for(&a.name).into(),
                biography: a.biography.clone().unwrap_or_default().into(),
                role_label: i18n::tr(&st.locale, "Author", "Автор").into(),
                work_count: st.author_work_counts.get(&a.id).copied().unwrap_or(0) as i32,
            })
            .collect();
        window.set_authors(ModelRc::new(VecModel::from(author_items)));
        let series_items: Vec<UiSeriesItem> = st
            .series
            .iter()
            .map(|s| UiSeriesItem {
                id: s.id.to_string().into(),
                name: s.name.clone().into(),
                description: s.description.clone().unwrap_or_default().into(),
                work_count: st.series_work_counts.get(&s.id).copied().unwrap_or(0) as i32,
            })
            .collect();
        window.set_series_list(ModelRc::new(VecModel::from(series_items)));
    }

    // Decode cover thumbnails asynchronously in parallel so window shows instantly.
    spawn_decode_covers_bg(cover_paths, &rt, state.clone(), window.as_weak());

    // Heal orphan records off the blocking startup path.
    {
        let app_bg = app.clone();
        let st_bg = state.clone();
        let rt_bg = rt.clone();
        let weak_bg = window.as_weak();
        rt.spawn(async move {
            if let Ok((migrated, del_ed, del_works)) = app_bg.library().cleanup_orphans().await {
                if migrated > 0 || del_ed > 0 || del_works > 0 {
                    tracing::info!(
                        "healed library orphans: migrated_progress={migrated}, deleted_empty_editions={del_ed}, deleted_empty_works={del_works}"
                    );
                    if let Ok(reloaded) = load_cached_works(&app_bg).await {
                        let new_covers: Vec<String> = reloaded
                            .iter()
                            .filter_map(|w| w.work.cover_cache_path.clone())
                            .collect();
                        st_bg.lock().expect("state lock").works = reloaded;
                        let st_ui = st_bg.clone();
                        let w_ui = weak_bg.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = w_ui.upgrade() {
                                let guard = st_ui.lock().expect("state lock");
                                apply_work_models(&win, &guard);
                            }
                        });
                        spawn_decode_covers_bg(new_covers, &rt_bg, st_bg, weak_bg);
                    }
                }
            }
        });
    }

    // Navigation hook: track reading session start/stop when entering/leaving Reader
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_navigate(move |route| {
            if route == 7 {
                let mut st = st_c.lock().expect("state lock");
                if st.reading_session_start.is_none() {
                    st.reading_session_start = Some(Instant::now());
                }
            } else {
                flush_reading_session(&st_c, &app_c, &rt_c, Some(weak.clone()));
            }
            if route == 0 {
                refresh_stats_bg(app_c.clone(), &rt_c, st_c.clone(), weak.clone());
            }
        });
    }

    // Language switch (EN / RU) with live UI update and SQLite persistence
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_language_changed(move |idx| {
            let locale = index_to_locale(idx);
            {
                let mut st = st_c.lock().expect("state lock");
                st.locale = locale.to_string();
                if let Some(win) = weak.upgrade() {
                    i18n::apply_locale(&win, locale);
                    win.set_library_roots(roots_to_model(&st.roots, locale));
                    win.set_queue_items(queue_to_model(&st.queue, &st.works, locale));
                    apply_stats_summary(&win, st.stats_summary.as_ref(), locale);
                    win.set_status_message(
                        i18n::tr(
                            locale,
                            "Local SQLite catalog ready.",
                            "Локальный каталог SQLite готов.",
                        )
                        .into(),
                    );
                }
            }
            persist_settings(app_c.clone(), rt_c.clone(), move |s| {
                s.locale = locale.to_string();
            });
        });
    }

    // Theme mode change (System / Light / Dark)
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let rt_c = rt.clone();
        window.on_theme_mode_changed(move |idx| {
            let mode = index_to_theme_mode(idx);
            if let Some(win) = weak.upgrade() {
                win.set_dark_mode(resolve_dark_mode(mode, system_dark));
            }
            persist_settings(app_c.clone(), rt_c.clone(), move |s| {
                s.theme_mode = mode;
            });
        });
    }

    // Motion preference change (System / Normal / Reduced)
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let rt_c = rt.clone();
        window.on_motion_pref_changed(move |idx| {
            let pref = index_to_motion_pref(idx);
            if let Some(win) = weak.upgrade() {
                win.set_reduced_motion(resolve_reduced_motion(pref, system_reduced));
            }
            persist_settings(app_c.clone(), rt_c.clone(), move |s| {
                s.motion_preference = pref;
            });
        });
    }

    // Reader theme change
    {
        let app_c = app.clone();
        let rt_c = rt.clone();
        window.on_reader_theme_changed(move |idx| {
            let theme = index_to_reader_theme(idx);
            persist_settings(app_c.clone(), rt_c.clone(), move |s| {
                s.reader.theme = theme;
            });
        });
    }

    // Reader typography change
    {
        let app_c = app.clone();
        let rt_c = rt.clone();
        window.on_reader_typography_changed(move |fs, lh, mw| {
            persist_settings(app_c.clone(), rt_c.clone(), move |s| {
                s.reader.font_size_px = fs;
                s.reader.line_height = lh;
                s.reader.max_text_width_px = mw;
            });
        });
    }

    // Audio defaults
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let rt_c = rt.clone();
        window.on_default_audio_speed_changed(move |speed| {
            if let Some(win) = weak.upgrade() {
                win.set_player_speed(speed);
            }
            persist_settings(app_c.clone(), rt_c.clone(), move |s| {
                s.audio.default_speed = speed;
            });
        });
    }
    {
        let app_c = app.clone();
        let rt_c = rt.clone();
        window.on_pause_on_disconnect_changed(move |val| {
            persist_settings(app_c.clone(), rt_c.clone(), move |s| {
                s.audio.pause_on_disconnect = val;
            });
        });
    }

    // Sync defaults
    {
        let app_c = app.clone();
        let rt_c = rt.clone();
        window.on_auto_sync_on_import_changed(move |val| {
            persist_settings(app_c.clone(), rt_c.clone(), move |s| {
                s.sync.auto_sync_on_import = val;
            });
        });
    }
    {
        let app_c = app.clone();
        let rt_c = rt.clone();
        window.on_auto_scroll_changed(move |val| {
            persist_settings(app_c.clone(), rt_c.clone(), move |s| {
                s.sync.auto_scroll_while_listening = val;
            });
        });
    }

    // Library search, filter, sort (only rebuilds filtered grid/list model!)
    {
        let weak = window.as_weak();
        let st_c = state.clone();
        window.on_search_changed(move |query| {
            let mut st = st_c.lock().expect("state lock");
            st.search_query = query.to_string();
            if let Some(win) = weak.upgrade() {
                apply_filtered_works_only(&win, &st);
            }
        });
    }
    {
        let weak = window.as_weak();
        let st_c = state.clone();
        window.on_format_filter_changed(move |filter| {
            let mut st = st_c.lock().expect("state lock");
            st.format_filter = filter;
            if let Some(win) = weak.upgrade() {
                apply_filtered_works_only(&win, &st);
            }
        });
    }
    {
        let weak = window.as_weak();
        let st_c = state.clone();
        window.on_sort_mode_changed(move |sort| {
            let mut st = st_c.lock().expect("state lock");
            st.sort_mode = sort;
            if let Some(win) = weak.upgrade() {
                apply_filtered_works_only(&win, &st);
            }
        });
    }

    // Open work detail
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_open_work(move |work_id| {
            let mut st = st_c.lock().expect("state lock");
            let id_str = work_id.to_string();
            let found = st
                .works
                .iter()
                .find(|e| e.work.id.to_string() == id_str)
                .cloned();
            if let Some(entry) = found {
                st.selected_work_id = Some(id_str);
                let wid = entry.work.id;
                let ebook_id = entry
                    .editions
                    .iter()
                    .find(|e| e.kind == EditionKind::Ebook)
                    .map(|e| e.id);
                let audio_id = entry
                    .editions
                    .iter()
                    .find(|e| e.kind == EditionKind::Audiobook)
                    .map(|e| e.id);
                if let Some(win) = weak.upgrade() {
                    win.set_selected_work(work_to_ui(&entry));
                    win.set_selected_work_editions(editions_to_model(&entry.editions));
                    win.set_reader_book_title(entry.work.title.clone().into());
                    win.set_selected_work_sync_status_label("".into());
                    win.set_active_route(6);
                }
                let app_bg = app_c.clone();
                let weak_bg = weak.clone();
                rt_c.spawn(async move {
                    let bookmarks = app_bg
                        .library()
                        .list_bookmarks_for_work(wid)
                        .await
                        .unwrap_or_default();
                    let sync_text = if let (Some(eb), Some(au)) = (ebook_id, audio_id) {
                        match app_bg.sync().get_latest_mapping(eb, au).await {
                            Ok(Some((m, _))) => sync_label(m.granularity, m.overall_confidence),
                            _ => "Not synced yet".to_string(),
                        }
                    } else {
                        String::new()
                    };
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = weak_bg.upgrade() {
                            win.set_selected_work_bookmarks(bookmarks_to_model(&bookmarks));
                            win.set_selected_work_sync_status_label(sync_text.into());
                        }
                    });
                });
            }
        });
    }

    // Open reader from Book Detail (loads parsed chapters/text blocks & saved position)
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_open_reader(move |work_id| {
            let entry = {
                let st = st_c.lock().expect("state lock");
                st.works
                    .iter()
                    .find(|e| e.work.id.to_string() == work_id.as_str())
                    .cloned()
            };
            let Some(entry) = entry else { return };
            let Some(ebook) = entry.editions.iter().find(|e| e.kind == EditionKind::Ebook) else {
                return;
            };
            let wid = entry.work.id;
            let eid = ebook.id;
            let title = entry.work.title.clone();
            if let Some(win) = weak.upgrade() {
                win.set_reader_book_title(title.into());
                win.set_reader_search_status("".into());
                win.set_reader_sync_notice("".into());
                win.set_active_route(7);
            }
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                match app_bg.reader().open_ebook_edition(wid, eid).await {
                    Ok(opened) => {
                        let ch_idx = opened
                            .chapters
                            .iter()
                            .position(|c| Some(c.id) == opened.current_chapter_id)
                            .unwrap_or(0);
                        let ch_title = opened
                            .chapters
                            .get(ch_idx)
                            .map(|c| c.title.clone())
                            .unwrap_or_default();
                        let total = opened.chapters.len().max(1);
                        let frac = ch_idx as f32 / total as f32;
                        let pos_label = format!("Chapter {}/{total}", ch_idx + 1);
                        let is_scanned = opened.is_scanned_pdf;
                        let active_ch = opened.current_chapter_id;
                        {
                            let mut st = st_bg.lock().expect("state lock");
                            st.active_reader_work_id = Some(wid);
                            st.active_reader_edition_id = Some(eid);
                            st.reader_chapters = opened.chapters;
                            st.active_reader_chapter_id = active_ch;
                            st.reader_blocks = opened.text_blocks;
                            st.highlighted_block_id = None;
                            st.reading_session_start = Some(Instant::now());
                        }
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_bg.upgrade() {
                                let st = st_bg.lock().expect("state lock");
                                win.set_reader_chapter_title(ch_title.into());
                                win.set_reader_is_scanned_pdf(is_scanned);
                                win.set_reader_chapters(chapters_to_model(
                                    &st.reader_chapters,
                                    st.active_reader_chapter_id,
                                ));
                                win.set_reader_text_blocks(blocks_to_model(
                                    &st.reader_blocks,
                                    st.highlighted_block_id.as_deref(),
                                ));
                                win.set_reader_progress(frac);
                                win.set_reader_position_label(pos_label.into());
                            }
                        });
                    }
                    Err(err) => {
                        let msg = format!("Could not open ebook: {err}");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_bg.upgrade() {
                                win.set_reader_sync_notice(msg.into());
                            }
                        });
                    }
                }
            });
        });
    }

    // Open player from Book Detail (loads real AudiobookSource and resumes saved position)
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let player_c = audio_player.clone();
        window.on_open_player(move |work_id| {
            let entry = {
                let st = st_c.lock().expect("state lock");
                st.works
                    .iter()
                    .find(|e| e.work.id.to_string() == work_id.as_str())
                    .cloned()
            };
            let Some(entry) = entry else { return };
            let Some(audio) = entry
                .editions
                .iter()
                .find(|e| e.kind == EditionKind::Audiobook)
            else {
                return;
            };
            let wid = entry.work.id;
            let aid = audio.id;
            let ebook_id = entry
                .editions
                .iter()
                .find(|e| e.kind == EditionKind::Ebook)
                .map(|e| e.id);
            let saved_ms = entry
                .progress
                .as_ref()
                .and_then(|p| p.listening.as_ref())
                .map(|l| l.position_ms)
                .unwrap_or(0);
            if let Some(win) = weak.upgrade() {
                let (has_cover, cover_img) =
                    load_cover_from_path(entry.work.cover_cache_path.as_deref());
                win.set_player_book_title(entry.work.title.clone().into());
                win.set_player_author(entry.authors_label.clone().into());
                win.set_player_has_cover_image(has_cover);
                win.set_player_cover_image(cover_img);
                win.set_show_mini_player(true);
            }
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            let player_bg = player_c.clone();
            rt_c.spawn(async move {
                match app_bg.audio().build_audiobook_source(aid).await {
                    Ok((source, _)) => {
                        if let Err(err) = app_bg.audio().load_source(&player_bg, source) {
                            let msg = format!("Audio load failed: {err}");
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(win) = weak_bg.upgrade() {
                                    win.set_player_sync_confidence_label(msg.into());
                                }
                            });
                            return;
                        }
                        if saved_ms > 0 {
                            let _ = player_bg.seek_ms(saved_ms);
                        }
                        let _ = player_bg.play();

                        let mut sync_id = None;
                        let mut sync_badge = "Not synced".to_string();
                        if let Some(eb) = ebook_id {
                            if let Ok(Some((m, _))) =
                                app_bg.sync().get_latest_mapping(eb, aid).await
                            {
                                sync_id = Some(m.id);
                                sync_badge = sync_label(m.granularity, m.overall_confidence);
                            }
                        }
                        {
                            let mut st = st_bg.lock().expect("state lock");
                            st.active_player_work_id = Some(wid);
                            st.active_player_edition_id = Some(aid);
                            st.active_sync_mapping_id = sync_id;
                            st.listening_last_tick = Some(Instant::now());
                        }
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_bg.upgrade() {
                                win.set_player_sync_confidence_label(sync_badge.into());
                                win.set_player_is_playing(true);
                            }
                        });
                    }
                    Err(err) => {
                        let msg = format!("Audio unavailable: {err}");
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_bg.upgrade() {
                                win.set_player_sync_confidence_label(msg.into());
                            }
                        });
                    }
                }
            });
        });
    }

    // Reader chapter selection, prev/next, block click, search, bookmark
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_reader_select_chapter(move |ch_id_str| {
            let Ok(ch_id) = ChapterId::parse(ch_id_str.as_str()) else {
                return;
            };
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                let Ok(blocks) = app_bg.reader().load_chapter_blocks(ch_id).await else {
                    return;
                };
                let (wid, eid, ch_idx, total, ch_title) = {
                    let mut st = st_bg.lock().expect("state lock");
                    st.active_reader_chapter_id = Some(ch_id);
                    st.reader_blocks = blocks;
                    st.highlighted_block_id = None;
                    let idx = st
                        .reader_chapters
                        .iter()
                        .position(|c| c.id == ch_id)
                        .unwrap_or(0);
                    let total = st.reader_chapters.len().max(1);
                    let title = st
                        .reader_chapters
                        .get(idx)
                        .map(|c| c.title.clone())
                        .unwrap_or_default();
                    (
                        st.active_reader_work_id,
                        st.active_reader_edition_id,
                        idx,
                        total,
                        title,
                    )
                };
                let frac = ch_idx as f32 / total as f32;
                if let (Some(w), Some(e)) = (wid, eid) {
                    let _ = app_bg
                        .reader()
                        .save_reading_position(ReadingProgress {
                            work_id: w,
                            edition_id: e,
                            chapter_id: Some(ch_id),
                            text_block_id: None,
                            char_offset: 0,
                            page_number: None,
                            fraction: frac,
                            updated_at: audionia_app::Utc::now(),
                        })
                        .await;
                }
                let pos_label = format!("Chapter {}/{total}", ch_idx + 1);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        let st = st_bg.lock().expect("state lock");
                        win.set_reader_chapter_title(ch_title.into());
                        win.set_reader_chapters(chapters_to_model(
                            &st.reader_chapters,
                            st.active_reader_chapter_id,
                        ));
                        win.set_reader_text_blocks(blocks_to_model(&st.reader_blocks, None));
                        win.set_reader_progress(frac);
                        win.set_reader_position_label(pos_label.into());
                    }
                });
            });
        });
    }
    {
        let st_c = state.clone();
        let weak = window.as_weak();
        window.on_reader_prev_chapter(move || {
            let prev_id = {
                let st = st_c.lock().expect("state lock");
                let idx = st
                    .reader_chapters
                    .iter()
                    .position(|c| Some(c.id) == st.active_reader_chapter_id)
                    .unwrap_or(0);
                if idx > 0 {
                    st.reader_chapters.get(idx - 1).map(|c| c.id)
                } else {
                    None
                }
            };
            if let (Some(id), Some(win)) = (prev_id, weak.upgrade()) {
                win.invoke_reader_select_chapter(id.to_string().into());
            }
        });
    }
    {
        let st_c = state.clone();
        let weak = window.as_weak();
        window.on_reader_next_chapter(move || {
            let next_id = {
                let st = st_c.lock().expect("state lock");
                let idx = st
                    .reader_chapters
                    .iter()
                    .position(|c| Some(c.id) == st.active_reader_chapter_id)
                    .unwrap_or(0);
                st.reader_chapters.get(idx + 1).map(|c| c.id)
            };
            if let (Some(id), Some(win)) = (next_id, weak.upgrade()) {
                win.invoke_reader_select_chapter(id.to_string().into());
            }
        });
    }
    {
        let weak = window.as_weak();
        let st_c = state.clone();
        window.on_reader_block_clicked(move |block_id| {
            let mut st = st_c.lock().expect("state lock");
            st.highlighted_block_id = Some(block_id.to_string());
            if let Some(win) = weak.upgrade() {
                win.set_reader_text_blocks(blocks_to_model(
                    &st.reader_blocks,
                    st.highlighted_block_id.as_deref(),
                ));
            }
        });
    }
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_reader_search_submitted(move |query| {
            let eid = st_c.lock().expect("state lock").active_reader_edition_id;
            let Some(eid) = eid else { return };
            let q = query.trim().to_string();
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            rt_c.spawn(async move {
                let status = match app_bg.reader().search_in_edition(eid, &q, 50).await {
                    Ok(hits) => format!("{} match(es) for \"{q}\"", hits.len()),
                    Err(err) => format!("Search error: {err}"),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        win.set_reader_search_status(status.into());
                    }
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_reader_add_bookmark(move || {
            let (wid, eid, ch_id, excerpt) = {
                let st = st_c.lock().expect("state lock");
                let ex = st
                    .reader_blocks
                    .first()
                    .map(|b| b.raw_text.chars().take(120).collect::<String>());
                (
                    st.active_reader_work_id,
                    st.active_reader_edition_id,
                    st.active_reader_chapter_id,
                    ex,
                )
            };
            let (Some(wid), Some(eid)) = (wid, eid) else {
                return;
            };
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            rt_c.spawn(async move {
                let _ = app_bg
                    .reader()
                    .add_bookmark(
                        wid,
                        eid,
                        ch_id,
                        None,
                        Some(0),
                        excerpt,
                        Some("Reading bookmark".into()),
                    )
                    .await;
                let bookmarks = app_bg
                    .library()
                    .list_bookmarks_for_work(wid)
                    .await
                    .unwrap_or_default();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        win.set_selected_work_bookmarks(bookmarks_to_model(&bookmarks));
                        win.set_reader_sync_notice("Bookmark saved.".into());
                    }
                });
            });
        });
    }
    // Rename bookmark inline
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_rename_bookmark(move |bm_id_str, new_label| {
            let Ok(bm_id) = audionia_domain::BookmarkId::parse(bm_id_str.as_str()) else {
                return;
            };
            let trimmed = new_label.trim().to_string();
            let wid = st_c
                .lock()
                .expect("state lock")
                .selected_work_id
                .as_deref()
                .and_then(|s| WorkId::parse(s).ok());
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            rt_c.spawn(async move {
                let label_opt = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.as_str())
                };
                let _ = app_bg.bookmarks().rename(bm_id, label_opt, None).await;
                if let Some(w) = wid {
                    let bookmarks = app_bg
                        .library()
                        .list_bookmarks_for_work(w)
                        .await
                        .unwrap_or_default();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = weak_bg.upgrade() {
                            win.set_selected_work_bookmarks(bookmarks_to_model(&bookmarks));
                        }
                    });
                }
            });
        });
    }
    // Export bookmarks JSON
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_export_bookmarks(move || {
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let locale = st_c.lock().expect("state lock").locale.clone();
            rt_c.spawn(async move {
                let msg = match app_bg.bookmarks().export_json().await {
                    Ok(raw) => {
                        let path = app_bg.data_dir().join("audionia-bookmarks.json");
                        if let Some(parent) = path.parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        match std::fs::write(&path, &raw) {
                            Ok(()) => {
                                let count = raw.matches("\"work_id\"").count();
                                format!(
                                    "{}: {} ({count})",
                                    i18n::tr(
                                        &locale,
                                        "Exported bookmarks to",
                                        "Закладки сохранены в"
                                    ),
                                    path.display()
                                )
                            }
                            Err(err) => format!(
                                "{}: {err}",
                                i18n::tr(&locale, "Export failed", "Ошибка экспорта")
                            ),
                        }
                    }
                    Err(err) => format!(
                        "{}: {err}",
                        i18n::tr(&locale, "Export failed", "Ошибка экспорта")
                    ),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        win.set_bookmarks_feedback(msg.into());
                    }
                });
            });
        });
    }
    // Import bookmarks JSON
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_import_bookmarks(move || {
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let (locale, selected_wid) = {
                let st = st_c.lock().expect("state lock");
                (
                    st.locale.clone(),
                    st.selected_work_id
                        .as_deref()
                        .and_then(|s| WorkId::parse(s).ok()),
                )
            };
            rt_c.spawn(async move {
                let path = app_bg.data_dir().join("audionia-bookmarks.json");
                let msg = match std::fs::read_to_string(&path) {
                    Ok(raw) => match app_bg.bookmarks().import_json(&raw).await {
                        Ok(report) => {
                            if let Some(w) = selected_wid {
                                let bookmarks = app_bg
                                    .library()
                                    .list_bookmarks_for_work(w)
                                    .await
                                    .unwrap_or_default();
                                let w_bm = weak_bg.clone();
                                let _ = slint::invoke_from_event_loop(move || {
                                    if let Some(win) = w_bm.upgrade() {
                                        win.set_selected_work_bookmarks(bookmarks_to_model(
                                            &bookmarks,
                                        ));
                                    }
                                });
                            }
                            format!(
                                "{}: {}, {}: {}, {}: {}",
                                i18n::tr(&locale, "Imported", "Импортировано"),
                                report.imported,
                                i18n::tr(&locale, "skipped missing work", "пропущено (нет книги)"),
                                report.skipped_missing_work,
                                i18n::tr(
                                    &locale,
                                    "cleared missing edition",
                                    "сброшено (нет издания)"
                                ),
                                report.cleared_missing_edition
                            )
                        }
                        Err(err) => format!(
                            "{}: {err}",
                            i18n::tr(&locale, "Import failed", "Ошибка импорта")
                        ),
                    },
                    Err(_) => format!(
                        "{}: {}",
                        i18n::tr(&locale, "File not found", "Файл не найден"),
                        path.display()
                    ),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        win.set_bookmarks_feedback(msg.into());
                    }
                });
            });
        });
    }
    // Queue management
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_add_to_queue(move |work_id| {
            let ids = {
                let st = st_c.lock().expect("state lock");
                st.works
                    .iter()
                    .find(|e| e.work.id.to_string() == work_id.as_str())
                    .and_then(|e| {
                        e.editions
                            .iter()
                            .find(|ed| ed.kind == EditionKind::Audiobook)
                            .map(|au| (e.work.id, au.id))
                    })
            };
            let Some((wid, aid)) = ids else { return };
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                if app_bg.queue().enqueue(wid, aid).await.is_ok() {
                    let list = app_bg.queue().list().await.unwrap_or_default();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = weak_bg.upgrade() {
                            let mut st = st_bg.lock().expect("state lock");
                            st.queue = list;
                            win.set_queue_items(queue_to_model(&st.queue, &st.works, &st.locale));
                            win.set_show_mini_player(true);
                            win.set_selected_work_sync_status_label(
                                i18n::tr(&st.locale, "Added to queue.", "Добавлено в очередь.")
                                    .into(),
                            );
                        }
                    });
                }
            });
        });
    }
    {
        let weak = window.as_weak();
        let st_c = state.clone();
        window.on_queue_play(move |pos| {
            let work_id = {
                let mut st = st_c.lock().expect("state lock");
                st.current_queue_pos = Some(pos.max(0) as usize);
                st.queue
                    .iter()
                    .find(|q| q.position as i32 == pos)
                    .map(|q| q.work_id.to_string())
            };
            if let (Some(wid), Some(win)) = (work_id, weak.upgrade()) {
                win.invoke_open_player(wid.into());
            }
        });
    }
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_queue_move_up(move |pos| {
            let from = pos.max(0) as usize;
            if from == 0 {
                return;
            }
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                let _ = app_bg.queue().move_item(from, from - 1).await;
                let list = app_bg.queue().list().await.unwrap_or_default();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        let mut st = st_bg.lock().expect("state lock");
                        st.queue = list;
                        win.set_queue_items(queue_to_model(&st.queue, &st.works, &st.locale));
                    }
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_queue_move_down(move |pos| {
            let from = pos.max(0) as usize;
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                let _ = app_bg.queue().move_item(from, from + 1).await;
                let list = app_bg.queue().list().await.unwrap_or_default();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        let mut st = st_bg.lock().expect("state lock");
                        st.queue = list;
                        win.set_queue_items(queue_to_model(&st.queue, &st.works, &st.locale));
                    }
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_queue_remove(move |pos| {
            let target = pos.max(0) as usize;
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                let _ = app_bg.queue().remove(target).await;
                let list = app_bg.queue().list().await.unwrap_or_default();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        let mut st = st_bg.lock().expect("state lock");
                        st.queue = list;
                        win.set_queue_items(queue_to_model(&st.queue, &st.works, &st.locale));
                    }
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_queue_next_available(move || {
            let current_pos = st_c
                .lock()
                .expect("state lock")
                .current_queue_pos
                .unwrap_or(0);
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                if let Ok(Some(item)) = app_bg.queue().next_available_after(current_pos).await {
                    let wid = item.work_id.to_string();
                    let pos = item.position;
                    let _ = slint::invoke_from_event_loop(move || {
                        st_bg.lock().expect("state lock").current_queue_pos = Some(pos);
                        if let Some(win) = weak_bg.upgrade() {
                            win.invoke_open_player(wid.into());
                        }
                    });
                }
            });
        });
    }
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_delete_bookmark(move |bm_id_str| {
            let Ok(bm_id) = audionia_domain::BookmarkId::parse(bm_id_str.as_str()) else {
                return;
            };
            let wid = st_c
                .lock()
                .expect("state lock")
                .selected_work_id
                .as_deref()
                .and_then(|s| WorkId::parse(s).ok());
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            rt_c.spawn(async move {
                let _ = app_bg.library().delete_bookmark(bm_id).await;
                if let Some(w) = wid {
                    let bookmarks = app_bg
                        .library()
                        .list_bookmarks_for_work(w)
                        .await
                        .unwrap_or_default();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = weak_bg.upgrade() {
                            win.set_selected_work_bookmarks(bookmarks_to_model(&bookmarks));
                        }
                    });
                }
            });
        });
    }
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_sync_work(move |work_id| {
            let entry = {
                let st = st_c.lock().expect("state lock");
                st.works
                    .iter()
                    .find(|e| e.work.id.to_string() == work_id.as_str())
                    .cloned()
            };
            let Some(entry) = entry else { return };
            let (Some(eb), Some(au)) = (
                entry.editions.iter().find(|e| e.kind == EditionKind::Ebook),
                entry
                    .editions
                    .iter()
                    .find(|e| e.kind == EditionKind::Audiobook),
            ) else {
                return;
            };
            let wid = entry.work.id;
            let eb_id = eb.id;
            let au_id = au.id;
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            rt_c.spawn(async move {
                let cancel = AtomicBool::new(false);
                let label = match app_bg
                    .sync()
                    .run_metadata_sync(wid, eb_id, au_id, &cancel)
                    .await
                {
                    Ok((m, _)) => sync_label(m.granularity, m.overall_confidence),
                    Err(err) => format!("Sync failed: {err}"),
                };
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        win.set_selected_work_sync_status_label(label.clone().into());
                        win.set_player_sync_confidence_label(label.into());
                    }
                });
            });
        });
    }
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_unlink_edition(move |ed_id_str| {
            let Ok(ed_id) = EditionId::parse(ed_id_str.as_str()) else {
                return;
            };
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                if app_bg
                    .library()
                    .unlink_edition_to_new_work(ed_id)
                    .await
                    .is_ok()
                {
                    let refreshed = load_cached_works(&app_bg).await.unwrap_or_default();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = weak_bg.upgrade() {
                            let mut st = st_bg.lock().expect("state lock");
                            st.works = refreshed;
                            apply_work_models(&win, &st);
                            win.set_active_route(1);
                        }
                    });
                }
            });
        });
    }

    // Toggle favorite (persisted to SQLite)
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_toggle_favorite(move |work_id| {
            let Ok(parsed_id) = WorkId::parse(work_id.as_str()) else {
                return;
            };
            let next_fav = {
                let mut st = st_c.lock().expect("state lock");
                if let Some(entry) = st.works.iter_mut().find(|e| e.work.id == parsed_id) {
                    entry.work.is_favorite = !entry.work.is_favorite;
                    let fav = entry.work.is_favorite;
                    if let Some(win) = weak.upgrade() {
                        win.set_selected_work(work_to_ui(entry));
                        apply_work_models(&win, &st);
                    }
                    Some(fav)
                } else {
                    None
                }
            };
            if let Some(fav) = next_fav {
                let app_bg = app_c.clone();
                rt_c.spawn(async move {
                    if let Err(err) = app_bg.library().set_work_favorite(parsed_id, fav).await {
                        tracing::error!("failed to persist favorite toggle: {err}");
                    }
                });
            }
        });
    }

    // Select author
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_select_author(move |author_id| {
            let Ok(parsed_id) = audionia_domain::AuthorId::parse(author_id.as_str()) else {
                return;
            };
            let author_meta = st_c
                .lock()
                .expect("state lock")
                .authors
                .iter()
                .find(|a| a.id == parsed_id)
                .cloned();
            let Some(author) = author_meta else {
                return;
            };
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                let works = app_bg
                    .library()
                    .list_works_by_author(parsed_id)
                    .await
                    .unwrap_or_default();
                let ids: std::collections::HashSet<WorkId> = works.iter().map(|w| w.id).collect();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        let ui_works: Vec<UiWorkItem> = {
                            let st = st_bg.lock().expect("state lock");
                            st.works
                                .iter()
                                .filter(|e| ids.contains(&e.work.id))
                                .map(work_to_ui)
                                .collect()
                        };
                        win.set_selected_author_id(author.id.to_string().into());
                        win.set_selected_author_name(author.name.into());
                        win.set_selected_author_bio(author.biography.unwrap_or_default().into());
                        win.set_selected_author_works(ModelRc::new(VecModel::from(ui_works)));
                    }
                });
            });
        });
    }

    // Select series
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_select_series(move |series_id| {
            let Ok(parsed_id) = audionia_domain::SeriesId::parse(series_id.as_str()) else {
                return;
            };
            let series_meta = st_c
                .lock()
                .expect("state lock")
                .series
                .iter()
                .find(|s| s.id == parsed_id)
                .cloned();
            let Some(series) = series_meta else {
                return;
            };
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                let works = app_bg
                    .library()
                    .list_works_in_series(parsed_id)
                    .await
                    .unwrap_or_default();
                let ordered_ids: Vec<WorkId> = works.iter().map(|w| w.id).collect();
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        let ui_works: Vec<UiWorkItem> = {
                            let st = st_bg.lock().expect("state lock");
                            ordered_ids
                                .iter()
                                .filter_map(|wid| {
                                    st.works.iter().find(|e| e.work.id == *wid).map(work_to_ui)
                                })
                                .collect()
                        };
                        win.set_selected_series_id(series.id.to_string().into());
                        win.set_selected_series_name(series.name.into());
                        win.set_selected_series_description(
                            series.description.unwrap_or_default().into(),
                        );
                        win.set_selected_series_works(ModelRc::new(VecModel::from(ui_works)));
                    }
                });
            });
        });
    }

    // Browse native folder picker
    {
        let weak = window.as_weak();
        window.on_browse_library_folder(move || {
            let weak_bg = weak.clone();
            std::thread::spawn(move || {
                match folder_picker::pick_library_folder_native(
                    "Select Audionia Library Folder",
                    None,
                ) {
                    Ok(Some(path)) => {
                        let clean = folder_picker::normalize_display_path(&path)
                            .display()
                            .to_string();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_bg.upgrade() {
                                win.set_new_root_path(clean.into());
                            }
                        });
                    }
                    Ok(None) => {}
                    Err(err) => {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_bg.upgrade() {
                                win.set_root_feedback(err.into());
                            }
                        });
                    }
                }
            });
        });
    }

    // Open library folder in Explorer
    {
        let weak = window.as_weak();
        window.on_open_root_location(move |raw_path| {
            if let Err(err) = folder_picker::reveal_in_file_manager(Path::new(raw_path.as_str())) {
                if let Some(win) = weak.upgrade() {
                    win.set_root_feedback(err.into());
                }
            }
        });
    }

    // Rescan all enabled library folders
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let cancel_c = scan_cancel.clone();
        window.on_rescan_library(move || {
            cancel_c.store(false, Ordering::SeqCst);
            if let Some(win) = weak.upgrade() {
                let locale = st_c.lock().expect("state lock").locale.clone();
                win.set_is_scanning(true);
                win.set_scan_progress(0.0);
                win.set_scan_status_label(
                    i18n::tr(
                        &locale,
                        "Scanning library folders...",
                        "Сканирование папок библиотеки...",
                    )
                    .into(),
                );
            }
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            let cancel_bg = cancel_c.clone();
            rt_c.spawn(async move {
                let weak_prog = weak_bg.clone();
                let st_prog = st_bg.clone();
                let res = app_bg
                    .library()
                    .scan_all_roots(&cancel_bg, move |prog| {
                        let frac = prog.fraction;
                        let current = prog
                            .current_path
                            .as_ref()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        let locale = st_prog.lock().expect("state lock").locale.clone();
                        let label = format!(
                            "{} ({}/{}): {current}",
                            i18n::tr(&locale, "Scanning", "Сканирование"),
                            prog.processed,
                            prog.discovered
                        );
                        let w = weak_prog.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = w.upgrade() {
                                win.set_scan_progress(frac.clamp(0.0, 1.0));
                                win.set_scan_status_label(label.into());
                            }
                        });
                    })
                    .await;

                let refreshed_works = load_cached_works(&app_bg).await.unwrap_or_default();
                let refreshed_authors = app_bg.library().list_authors().await.unwrap_or_default();
                let refreshed_series = app_bg.library().list_series().await.unwrap_or_default();
                let refreshed_roots = app_bg.library().list_roots().await.unwrap_or_default();
                let locale = {
                    let mut st = st_bg.lock().expect("state lock");
                    st.roots = refreshed_roots.clone();
                    st.works = refreshed_works;
                    st.authors = refreshed_authors;
                    st.series = refreshed_series;
                    st.locale.clone()
                };

                let summary = match res {
                    Ok(reports) => {
                        let indexed: usize = reports.iter().map(|r| r.indexed).sum();
                        let errors: usize = reports.iter().map(|r| r.errors.len()).sum();
                        if locale == "ru" {
                            format!("Сканирование завершено. Проиндексировано: {indexed}, ошибок: {errors}.")
                        } else {
                            format!("Scan complete. Indexed {indexed}, errors {errors}.")
                        }
                    }
                    Err(err) => format!(
                        "{}: {err}",
                        i18n::tr(&locale, "Scan failed", "Ошибка сканирования")
                    ),
                };

                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        win.set_is_scanning(false);
                        win.set_scan_progress(1.0);
                        win.set_scan_status_label(summary.into());
                        let st = st_bg.lock().expect("state lock");
                        win.set_library_roots(roots_to_model(&refreshed_roots, &st.locale));
                        win.set_root_count(refreshed_roots.len() as i32);
                        apply_work_models(&win, &st);
                        let author_items: Vec<UiAuthorItem> = st
                            .authors
                            .iter()
                            .map(|a| UiAuthorItem {
                                id: a.id.to_string().into(),
                                name: a.name.clone().into(),
                                initials: initials_for(&a.name).into(),
                                biography: a.biography.clone().unwrap_or_default().into(),
                                role_label: "Author".into(),
                                work_count: 0,
                            })
                            .collect();
                        win.set_authors(ModelRc::new(VecModel::from(author_items)));
                        let series_items: Vec<UiSeriesItem> = st
                            .series
                            .iter()
                            .map(|s| UiSeriesItem {
                                id: s.id.to_string().into(),
                                name: s.name.clone().into(),
                                description: s.description.clone().unwrap_or_default().into(),
                                work_count: 0,
                            })
                            .collect();
                        win.set_series_list(ModelRc::new(VecModel::from(series_items)));
                    }
                });
            });
        });
    }

    // Bidirectional Read -> Listen transition (preserves independent ReadingProgress)
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let player_c = audio_player.clone();
        window.on_switch_read_to_listen(move || {
            let (wid, eb_id, ch_id, block_id, char_offset, frac, au_id, title, author, cover_path) = {
                let st = st_c.lock().expect("state lock");
                let Some(wid) = st.active_reader_work_id else {
                    return;
                };
                let Some(eb_id) = st.active_reader_edition_id else {
                    return;
                };
                let Some(entry) = st.works.iter().find(|e| e.work.id == wid) else {
                    return;
                };
                let Some(au) = entry
                    .editions
                    .iter()
                    .find(|e| e.kind == EditionKind::Audiobook)
                else {
                    if let Some(win) = weak.upgrade() {
                        win.set_player_sync_confidence_label(
                            "No audiobook edition linked for this work.".into(),
                        );
                    }
                    return;
                };
                let (b_id, off) = st
                    .highlighted_block_id
                    .as_deref()
                    .and_then(|bid| st.reader_blocks.iter().find(|b| b.id.to_string() == bid))
                    .map(|b| (Some(b.id), b.char_start))
                    .unwrap_or((None, 0));
                let idx = st
                    .reader_chapters
                    .iter()
                    .position(|c| Some(c.id) == st.active_reader_chapter_id)
                    .unwrap_or(0);
                let total = st.reader_chapters.len().max(1);
                let f = idx as f32 / total as f32;
                (
                    wid,
                    eb_id,
                    st.active_reader_chapter_id,
                    b_id,
                    off,
                    f,
                    au.id,
                    entry.work.title.clone(),
                    entry.authors_label.clone(),
                    entry.work.cover_cache_path.clone(),
                )
            };
            if let Some(win) = weak.upgrade() {
                let (has_cover, cover_img) = load_cover_from_path(cover_path.as_deref());
                win.set_player_book_title(title.into());
                win.set_player_author(author.into());
                win.set_player_has_cover_image(has_cover);
                win.set_player_cover_image(cover_img);
                win.set_show_mini_player(true);
            }
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            let player_bg = player_c.clone();
            rt_c.spawn(async move {
                let res = app_bg
                    .sync()
                    .transition_read_to_listen(
                        wid,
                        eb_id,
                        au_id,
                        ch_id,
                        block_id,
                        char_offset,
                        frac,
                    )
                    .await;
                let (target_ms, notice) = match res {
                    Ok(outcome) => {
                        let ms = outcome.active.audio_position_ms.unwrap_or(0);
                        let msg = if let Some(reason) = outcome.fallback_reason {
                            reason
                        } else if let Some(conf) = outcome.confidence {
                            format!("Synced switch ({}%)", (conf * 100.0).round() as i32)
                        } else {
                            "Switched to audiobook".to_string()
                        };
                        (ms, msg)
                    }
                    Err(err) => (0, format!("Transition fallback: {err}")),
                };
                if let Ok((source, _)) = app_bg.audio().build_audiobook_source(au_id).await {
                    let _ = app_bg.audio().load_source(&player_bg, source);
                    if target_ms > 0 {
                        let _ = player_bg.seek_ms(target_ms);
                    }
                    let _ = player_bg.play();
                }
                {
                    let mut st = st_bg.lock().expect("state lock");
                    st.active_player_work_id = Some(wid);
                    st.active_player_edition_id = Some(au_id);
                }
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = weak_bg.upgrade() {
                        win.set_player_sync_confidence_label(notice.into());
                    }
                });
            });
        });
    }

    // Bidirectional Listen -> Read transition (preserves independent ListeningProgress)
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        let player_c = audio_player.clone();
        window.on_switch_listen_to_read(move || {
            let snap = player_c.snapshot();
            let (wid, au_id, eb_id, title) = {
                let st = st_c.lock().expect("state lock");
                let Some(wid) = st.active_player_work_id else {
                    return;
                };
                let Some(au_id) = st.active_player_edition_id else {
                    return;
                };
                let Some(entry) = st.works.iter().find(|e| e.work.id == wid) else {
                    return;
                };
                let Some(eb) = entry.editions.iter().find(|e| e.kind == EditionKind::Ebook) else {
                    if let Some(win) = weak.upgrade() {
                        win.set_reader_sync_notice("No ebook edition linked for this work.".into());
                    }
                    return;
                };
                (wid, au_id, eb.id, entry.work.title.clone())
            };
            if let Some(win) = weak.upgrade() {
                win.set_reader_book_title(title.into());
            }
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                let transition = app_bg
                    .sync()
                    .transition_listen_to_read(
                        wid,
                        eb_id,
                        au_id,
                        snap.position_ms,
                        snap.duration_ms,
                        snap.speed,
                    )
                    .await;
                let (target_ch, target_block, notice) = match transition {
                    Ok(outcome) => {
                        let msg = if let Some(reason) = outcome.fallback_reason {
                            reason
                        } else if let Some(conf) = outcome.confidence {
                            format!("Synced from audio ({}%)", (conf * 100.0).round() as i32)
                        } else {
                            String::new()
                        };
                        (
                            outcome.active.chapter_id,
                            outcome.active.text_block_id.map(|id| id.to_string()),
                            msg,
                        )
                    }
                    Err(err) => (None, None, format!("Transition fallback: {err}")),
                };
                if let Ok(opened) = app_bg.reader().open_ebook_edition(wid, eb_id).await {
                    let active_ch = target_ch.or(opened.current_chapter_id);
                    let blocks = if let Some(cid) = active_ch {
                        app_bg
                            .reader()
                            .load_chapter_blocks(cid)
                            .await
                            .unwrap_or(opened.text_blocks)
                    } else {
                        opened.text_blocks
                    };
                    let ch_idx = opened
                        .chapters
                        .iter()
                        .position(|c| Some(c.id) == active_ch)
                        .unwrap_or(0);
                    let ch_title = opened
                        .chapters
                        .get(ch_idx)
                        .map(|c| c.title.clone())
                        .unwrap_or_default();
                    let total = opened.chapters.len().max(1);
                    let frac = ch_idx as f32 / total as f32;
                    let pos_label = format!("Chapter {}/{total}", ch_idx + 1);
                    let is_scanned = opened.is_scanned_pdf;
                    {
                        let mut st = st_bg.lock().expect("state lock");
                        st.active_reader_work_id = Some(wid);
                        st.active_reader_edition_id = Some(eb_id);
                        st.reader_chapters = opened.chapters;
                        st.active_reader_chapter_id = active_ch;
                        st.reader_blocks = blocks;
                        st.highlighted_block_id = target_block;
                    }
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = weak_bg.upgrade() {
                            let st = st_bg.lock().expect("state lock");
                            win.set_reader_chapter_title(ch_title.into());
                            win.set_reader_is_scanned_pdf(is_scanned);
                            win.set_reader_sync_notice(notice.into());
                            win.set_reader_chapters(chapters_to_model(
                                &st.reader_chapters,
                                st.active_reader_chapter_id,
                            ));
                            win.set_reader_text_blocks(blocks_to_model(
                                &st.reader_blocks,
                                st.highlighted_block_id.as_deref(),
                            ));
                            win.set_reader_progress(frac);
                            win.set_reader_position_label(pos_label.into());
                        }
                    });
                }
            });
        });
    }

    // Cancel active scan
    {
        let cancel_c = scan_cancel.clone();
        let weak = window.as_weak();
        window.on_cancel_scan(move || {
            cancel_c.store(true, Ordering::SeqCst);
            if let Some(win) = weak.upgrade() {
                win.set_scan_status_label("Cancelling scan...".into());
            }
        });
    }

    // Add library root
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_add_library_root(move |raw_path| {
            let trimmed = raw_path.trim().to_string();
            if trimmed.is_empty() {
                if let Some(win) = weak.upgrade() {
                    let locale = st_c.lock().expect("state lock").locale.clone();
                    win.set_root_feedback(
                        i18n::tr(
                            &locale,
                            "Please enter a local folder path.",
                            "Введите путь к локальной папке.",
                        )
                        .into(),
                    );
                }
                return;
            }
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                match app_bg
                    .library()
                    .add_local_root(&trimmed, ContentHint::Mixed)
                    .await
                {
                    Ok(root) => {
                        let updated_roots = app_bg.library().list_roots().await.unwrap_or_default();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_bg.upgrade() {
                                let locale = {
                                    let mut st = st_bg.lock().expect("state lock");
                                    st.roots = updated_roots.clone();
                                    st.locale.clone()
                                };
                                win.set_library_roots(roots_to_model(&updated_roots, &locale));
                                win.set_root_count(updated_roots.len() as i32);
                                win.set_new_root_path("".into());
                                win.set_root_feedback(
                                    format!(
                                        "{}: {}",
                                        i18n::tr(&locale, "Added folder", "Папка добавлена"),
                                        root.display_name
                                    )
                                    .into(),
                                );
                                win.invoke_rescan_library();
                            }
                        });
                    }
                    Err(err) => {
                        let locale = st_bg.lock().expect("state lock").locale.clone();
                        let msg = format!(
                            "{}: {err}",
                            i18n::tr(&locale, "Could not add folder", "Не удалось добавить папку")
                        );
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_bg.upgrade() {
                                win.set_root_feedback(msg.into());
                            }
                        });
                    }
                }
            });
        });
    }

    // Remove library root
    {
        let weak = window.as_weak();
        let app_c = app.clone();
        let st_c = state.clone();
        let rt_c = rt.clone();
        window.on_remove_library_root(move |root_id| {
            let id_str = root_id.to_string();
            let Ok(parsed_id) = audionia_domain::LibraryRootId::parse(&id_str) else {
                if let Some(win) = weak.upgrade() {
                    let locale = st_c.lock().expect("state lock").locale.clone();
                    win.set_root_feedback(
                        i18n::tr(
                            &locale,
                            "Invalid library folder identifier.",
                            "Неверный идентификатор папки.",
                        )
                        .into(),
                    );
                }
                return;
            };
            let app_bg = app_c.clone();
            let weak_bg = weak.clone();
            let st_bg = st_c.clone();
            rt_c.spawn(async move {
                match app_bg.library().remove_root(parsed_id).await {
                    Ok(removed) => {
                        let updated_roots = app_bg.library().list_roots().await.unwrap_or_default();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_bg.upgrade() {
                                let locale = {
                                    let mut st = st_bg.lock().expect("state lock");
                                    st.roots = updated_roots.clone();
                                    st.locale.clone()
                                };
                                win.set_library_roots(roots_to_model(&updated_roots, &locale));
                                win.set_root_count(updated_roots.len() as i32);
                                win.set_root_feedback(
                                    if removed {
                                        i18n::tr(
                                            &locale,
                                            "Removed library folder.",
                                            "Папка библиотеки удалена.",
                                        )
                                    } else {
                                        i18n::tr(
                                            &locale,
                                            "Library folder was not found.",
                                            "Папка библиотеки не найдена.",
                                        )
                                    }
                                    .into(),
                                );
                            }
                        });
                    }
                    Err(err) => {
                        let locale = st_bg.lock().expect("state lock").locale.clone();
                        let msg = format!(
                            "{}: {err}",
                            i18n::tr(
                                &locale,
                                "Could not remove folder",
                                "Не удалось удалить папку"
                            )
                        );
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak_bg.upgrade() {
                                win.set_root_feedback(msg.into());
                            }
                        });
                    }
                }
            });
        });
    }

    // Live AudiobookPlayer transport controls
    {
        let weak = window.as_weak();
        let player_c = audio_player.clone();
        window.on_player_toggle_play(move || {
            let snap = player_c.snapshot();
            let playing = matches!(snap.state, audionia_app::PlaybackState::Playing);
            if playing {
                let _ = player_c.pause();
            } else {
                let _ = player_c.resume();
            }
            if let Some(win) = weak.upgrade() {
                win.set_player_is_playing(!playing);
            }
        });
    }
    {
        let player_c = audio_player.clone();
        window.on_player_seek_back(move || {
            let _ = player_c.seek_relative_ms(-(audionia_app::DEFAULT_SEEK_BACK_MS as i64));
        });
    }
    {
        let player_c = audio_player.clone();
        window.on_player_seek_forward(move || {
            let _ = player_c.seek_relative_ms(audionia_app::DEFAULT_SEEK_FORWARD_MS as i64);
        });
    }
    {
        let player_c = audio_player.clone();
        window.on_player_prev_chapter(move || {
            let _ = player_c.previous_chapter();
        });
    }
    {
        let player_c = audio_player.clone();
        window.on_player_next_chapter(move || {
            let _ = player_c.next_chapter();
        });
    }
    {
        let weak = window.as_weak();
        let player_c = audio_player.clone();
        window.on_player_set_speed(move |speed| {
            let _ = player_c.set_speed(speed);
            if let Some(win) = weak.upgrade() {
                win.set_player_speed(speed);
            }
        });
    }
    {
        let weak = window.as_weak();
        let player_c = audio_player.clone();
        window.on_player_set_sleep_timer(move |minutes| {
            let spec = if minutes <= 0 {
                audionia_app::SleepTimerSpec::Off
            } else {
                audionia_app::SleepTimerSpec::Minutes(minutes as u32)
            };
            let _ = player_c.set_sleep_timer(spec);
            if let Some(win) = weak.upgrade() {
                win.set_player_sleep_timer(minutes);
            }
        });
    }
    {
        let weak = window.as_weak();
        let player_c = audio_player.clone();
        window.on_player_seek_to(move |frac| {
            let clamped = frac.clamp(0.0, 1.0);
            let dur = player_c.snapshot().duration_ms;
            if dur > 0 {
                let target = (clamped as f64 * dur as f64).round() as u64;
                let _ = player_c.seek_ms(target);
            }
            if let Some(win) = weak.upgrade() {
                win.set_player_progress(clamped);
            }
        });
    }

    // Periodic non-blocking snapshot polling timer (250ms) + throttled SQLite listening persistence
    let _player_timer = {
        let timer = Timer::default();
        let weak = window.as_weak();
        let player_c = audio_player.clone();
        let st_c = state.clone();
        let app_c = app.clone();
        let rt_c = rt.clone();
        timer.start(TimerMode::Repeated, Duration::from_millis(250), move || {
            let snap = player_c.snapshot();
            let playing = matches!(snap.state, audionia_app::PlaybackState::Playing);
            if let Some(win) = weak.upgrade() {
                win.set_player_is_playing(playing);
                let frac = if snap.duration_ms > 0 {
                    (snap.position_ms as f64 / snap.duration_ms as f64).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                win.set_player_progress(frac);
                win.set_player_elapsed_label(format_clock_ms(snap.position_ms).into());
                win.set_player_total_label(format_clock_ms(snap.duration_ms).into());
                if let Some(ch_title) = snap.chapter_title.clone() {
                    win.set_player_chapter_title(ch_title.into());
                }
            }
            if playing {
                let should_save = {
                    let mut st = st_c.lock().expect("state lock");
                    let now = Instant::now();
                    if let Some(last) = st.listening_last_tick.replace(now) {
                        st.listening_accum_ms = st
                            .listening_accum_ms
                            .saturating_add(last.elapsed().as_millis() as u64);
                    }
                    let due = st
                        .last_listen_save
                        .map(|t| t.elapsed() >= Duration::from_secs(5))
                        .unwrap_or(true);
                    if due && snap.duration_ms > 0 {
                        st.last_listen_save = Some(now);
                        st.active_player_work_id.zip(st.active_player_edition_id)
                    } else {
                        None
                    }
                };
                if st_c.lock().expect("state lock").listening_accum_ms >= 15_000 {
                    flush_listening_session(&st_c, &app_c, &rt_c, Some(weak.clone()));
                }
                if let Some((wid, aid)) = should_save {
                    let frac =
                        (snap.position_ms as f64 / snap.duration_ms as f64).clamp(0.0, 1.0) as f32;
                    let app_bg = app_c.clone();
                    rt_c.spawn(async move {
                        let _ = app_bg
                            .audio()
                            .save_listening_position(ListeningProgress {
                                work_id: wid,
                                edition_id: aid,
                                audio_chapter_id: None,
                                media_asset_id: None,
                                position_ms: snap.position_ms,
                                total_duration_ms: snap.duration_ms,
                                playback_speed: snap.speed,
                                fraction: frac,
                                updated_at: audionia_app::Utc::now(),
                            })
                            .await;
                    });
                }
            } else {
                let had_tick = st_c
                    .lock()
                    .expect("state lock")
                    .listening_last_tick
                    .take()
                    .is_some();
                if had_tick {
                    flush_listening_session(&st_c, &app_c, &rt_c, Some(weak.clone()));
                }
            }
        });
        timer
    };

    window.run()?;
    flush_reading_session(&state, &app, &rt, None);
    flush_listening_session(&state, &app, &rt, None);
    let _ = audio_player.stop();
    drop(audio_player);
    rt.block_on(app.shutdown());
    Ok(())
}
