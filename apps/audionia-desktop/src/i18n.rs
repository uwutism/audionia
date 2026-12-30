use slint::ComponentHandle;

use crate::{AudioniaWindow, Strings};

pub fn normalize_locale(raw: Option<&str>) -> &'static str {
    let Some(s) = raw else {
        return "en";
    };
    let trimmed = s.trim().to_ascii_lowercase();
    if trimmed == "ru" || trimmed.starts_with("ru-") || trimmed.starts_with("ru_") {
        "ru"
    } else {
        "en"
    }
}

pub fn detect_system_locale() -> &'static str {
    for var in ["LC_ALL", "LANG"] {
        if let Ok(val) = std::env::var(var) {
            if !val.trim().is_empty() {
                return normalize_locale(Some(&val));
            }
        }
    }
    "en"
}

pub fn tr<'a>(locale: &str, en: &'a str, ru: &'a str) -> &'a str {
    if normalize_locale(Some(locale)) == "ru" {
        ru
    } else {
        en
    }
}

pub struct LocaleStrings {
    pub app_name: &'static str,
    pub app_tagline: &'static str,
    pub nav_collection: &'static str,
    pub nav_home: &'static str,
    pub nav_library: &'static str,
    pub nav_authors: &'static str,
    pub nav_series: &'static str,
    pub nav_favorites: &'static str,
    pub nav_settings: &'static str,
    pub nav_fav_short: &'static str,
    pub page_book_details: &'static str,
    pub page_reader: &'static str,
    pub works_indexed_suffix: &'static str,

    pub close: &'static str,
    pub back: &'static str,
    pub save: &'static str,
    pub cancel: &'static str,
    pub edit: &'static str,
    pub delete: &'static str,
    pub open: &'static str,
    pub remove: &'static str,
    pub loading_library: &'static str,
    pub loading_catalog: &'static str,
    pub search_library_placeholder: &'static str,
    pub search_by_title_author: &'static str,
    pub search_in_book: &'static str,
    pub unknown_author: &'static str,
    pub format_ebook: &'static str,
    pub format_audio: &'static str,
    pub format_synced: &'static str,
    pub status_reading: &'static str,
    pub status_listening: &'static str,
    pub not_started: &'static str,
    pub on_label: &'static str,
    pub off_label: &'static str,
    pub open_library_folders: &'static str,
    pub browse_library: &'static str,

    pub home_subtitle: &'static str,
    pub home_empty_title: &'static str,
    pub home_no_indexed_title: &'static str,
    pub home_empty_message: &'static str,
    pub home_no_indexed_message: &'static str,
    pub home_continue_reading: &'static str,
    pub home_continue_listening: &'static str,
    pub home_recently_added: &'static str,
    pub home_stats_title: &'static str,

    pub library_grid: &'static str,
    pub library_list: &'static str,
    pub library_book_singular: &'static str,
    pub library_books_suffix: &'static str,
    pub library_filter_all: &'static str,
    pub library_filter_ebooks: &'static str,
    pub library_filter_audiobooks: &'static str,
    pub library_filter_synced: &'static str,
    pub library_sort_label: &'static str,
    pub library_sort_title: &'static str,
    pub library_sort_author: &'static str,
    pub library_sort_recent: &'static str,
    pub library_no_match_title: &'static str,
    pub library_empty_title: &'static str,
    pub library_no_match_message: &'static str,
    pub library_empty_message: &'static str,
    pub library_reset_filters: &'static str,

    pub authors_subtitle: &'static str,
    pub authors_empty_title: &'static str,
    pub authors_empty_message: &'static str,
    pub authors_select_prompt: &'static str,
    pub authors_works_header: &'static str,
    pub authors_no_linked_works: &'static str,
    pub author_works_suffix: &'static str,

    pub series_subtitle: &'static str,
    pub series_empty_title: &'static str,
    pub series_empty_message: &'static str,
    pub series_select_prompt: &'static str,
    pub series_reading_order: &'static str,
    pub series_no_linked_works: &'static str,
    pub series_books_suffix: &'static str,

    pub favorites_subtitle: &'static str,
    pub favorites_empty_title: &'static str,
    pub favorites_empty_message: &'static str,

    pub detail_back_to_library: &'static str,
    pub detail_favorited: &'static str,
    pub detail_add_favorite: &'static str,
    pub detail_read: &'static str,
    pub detail_listen: &'static str,
    pub detail_sync: &'static str,
    pub detail_synced: &'static str,
    pub detail_add_to_queue: &'static str,
    pub detail_reading_progress: &'static str,
    pub detail_listening_progress: &'static str,
    pub detail_description: &'static str,
    pub detail_editions: &'static str,
    pub detail_no_editions: &'static str,
    pub detail_narrated_by: &'static str,
    pub detail_open_folder: &'static str,
    pub detail_unlink: &'static str,
    pub detail_bookmarks: &'static str,
    pub detail_no_bookmarks: &'static str,
    pub detail_rename_placeholder: &'static str,

    pub reader_contents: &'static str,
    pub reader_find: &'static str,
    pub reader_bookmark: &'static str,
    pub reader_listen: &'static str,
    pub reader_scanned_pdf_notice: &'static str,
    pub reader_toc_title: &'static str,
    pub reader_no_chapters: &'static str,
    pub reader_empty_message: &'static str,
    pub reader_appearance: &'static str,
    pub reader_page_theme: &'static str,
    pub theme_light: &'static str,
    pub theme_dark: &'static str,
    pub theme_sepia: &'static str,
    pub theme_system: &'static str,
    pub reader_font_size_label: &'static str,
    pub reader_line_height: &'static str,
    pub reader_column_width: &'static str,
    pub reader_width_narrow: &'static str,
    pub reader_width_medium: &'static str,
    pub reader_width_wide: &'static str,
    pub reader_prev: &'static str,
    pub reader_next: &'static str,

    pub player_nothing_playing: &'static str,
    pub player_select_prompt: &'static str,
    pub player_select_from_library: &'static str,
    pub player_play: &'static str,
    pub player_pause: &'static str,
    pub player_read: &'static str,
    pub player_expand: &'static str,
    pub player_title: &'static str,
    pub player_audiobook: &'static str,
    pub player_no_selected: &'static str,
    pub player_read_this_book: &'static str,
    pub player_prev: &'static str,
    pub player_next: &'static str,
    pub player_seek_back: &'static str,
    pub player_seek_forward: &'static str,
    pub player_speed: &'static str,
    pub player_sleep_timer: &'static str,
    pub player_sleep_15: &'static str,
    pub player_sleep_30: &'static str,
    pub player_sleep_45: &'static str,
    pub player_sleep_60: &'static str,
    pub player_synced_text: &'static str,
    pub player_prev_sentence: &'static str,
    pub player_next_sentence: &'static str,
    pub player_auto_scroll_on: &'static str,
    pub player_auto_scroll_off: &'static str,
    pub player_no_synced_text: &'static str,
    pub queue_title: &'static str,
    pub queue_empty: &'static str,
    pub queue_next: &'static str,
    pub queue_up: &'static str,
    pub queue_down: &'static str,
    pub queue_unavailable: &'static str,

    pub settings_subtitle: &'static str,
    pub settings_appearance: &'static str,
    pub settings_language: &'static str,
    pub settings_language_subtitle: &'static str,
    pub settings_theme_mode: &'static str,
    pub settings_theme_subtitle: &'static str,
    pub settings_motion: &'static str,
    pub settings_motion_subtitle: &'static str,
    pub settings_motion_normal: &'static str,
    pub settings_motion_reduced: &'static str,
    pub settings_folders: &'static str,
    pub settings_folders_desc: &'static str,
    pub settings_folder_placeholder: &'static str,
    pub settings_browse: &'static str,
    pub settings_add_folder: &'static str,
    pub settings_rescan: &'static str,
    pub settings_scanning: &'static str,
    pub settings_cancel_scan: &'static str,
    pub settings_no_folders: &'static str,
    pub settings_reader_defaults: &'static str,
    pub settings_default_page_theme: &'static str,
    pub settings_default_font_size: &'static str,
    pub settings_audio_defaults: &'static str,
    pub settings_default_speed: &'static str,
    pub settings_pause_disconnect: &'static str,
    pub settings_sync_title: &'static str,
    pub settings_auto_sync: &'static str,
    pub settings_auto_sync_subtitle: &'static str,
    pub settings_auto_scroll: &'static str,
    pub settings_auto_scroll_subtitle: &'static str,
    pub settings_bookmarks_title: &'static str,
    pub settings_bookmarks_subtitle: &'static str,
    pub settings_export_bookmarks: &'static str,
    pub settings_import_bookmarks: &'static str,
    pub settings_storage_about: &'static str,
    pub settings_data_dir: &'static str,
    pub settings_not_initialized: &'static str,
    pub settings_about_subtitle: &'static str,
    pub settings_shortcuts_hint: &'static str,
}

impl LocaleStrings {
    #[cfg(test)]
    pub fn as_slice(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            ("app_name", self.app_name),
            ("app_tagline", self.app_tagline),
            ("nav_collection", self.nav_collection),
            ("nav_home", self.nav_home),
            ("nav_library", self.nav_library),
            ("nav_authors", self.nav_authors),
            ("nav_series", self.nav_series),
            ("nav_favorites", self.nav_favorites),
            ("nav_settings", self.nav_settings),
            ("nav_fav_short", self.nav_fav_short),
            ("page_book_details", self.page_book_details),
            ("page_reader", self.page_reader),
            ("works_indexed_suffix", self.works_indexed_suffix),
            ("close", self.close),
            ("back", self.back),
            ("save", self.save),
            ("cancel", self.cancel),
            ("edit", self.edit),
            ("delete", self.delete),
            ("open", self.open),
            ("remove", self.remove),
            ("loading_library", self.loading_library),
            ("loading_catalog", self.loading_catalog),
            (
                "search_library_placeholder",
                self.search_library_placeholder,
            ),
            ("search_by_title_author", self.search_by_title_author),
            ("search_in_book", self.search_in_book),
            ("unknown_author", self.unknown_author),
            ("format_ebook", self.format_ebook),
            ("format_audio", self.format_audio),
            ("format_synced", self.format_synced),
            ("status_reading", self.status_reading),
            ("status_listening", self.status_listening),
            ("not_started", self.not_started),
            ("on_label", self.on_label),
            ("off_label", self.off_label),
            ("open_library_folders", self.open_library_folders),
            ("browse_library", self.browse_library),
            ("home_subtitle", self.home_subtitle),
            ("home_empty_title", self.home_empty_title),
            ("home_no_indexed_title", self.home_no_indexed_title),
            ("home_empty_message", self.home_empty_message),
            ("home_no_indexed_message", self.home_no_indexed_message),
            ("home_continue_reading", self.home_continue_reading),
            ("home_continue_listening", self.home_continue_listening),
            ("home_recently_added", self.home_recently_added),
            ("home_stats_title", self.home_stats_title),
            ("library_grid", self.library_grid),
            ("library_list", self.library_list),
            ("library_book_singular", self.library_book_singular),
            ("library_books_suffix", self.library_books_suffix),
            ("library_filter_all", self.library_filter_all),
            ("library_filter_ebooks", self.library_filter_ebooks),
            ("library_filter_audiobooks", self.library_filter_audiobooks),
            ("library_filter_synced", self.library_filter_synced),
            ("library_sort_label", self.library_sort_label),
            ("library_sort_title", self.library_sort_title),
            ("library_sort_author", self.library_sort_author),
            ("library_sort_recent", self.library_sort_recent),
            ("library_no_match_title", self.library_no_match_title),
            ("library_empty_title", self.library_empty_title),
            ("library_no_match_message", self.library_no_match_message),
            ("library_empty_message", self.library_empty_message),
            ("library_reset_filters", self.library_reset_filters),
            ("authors_subtitle", self.authors_subtitle),
            ("authors_empty_title", self.authors_empty_title),
            ("authors_empty_message", self.authors_empty_message),
            ("authors_select_prompt", self.authors_select_prompt),
            ("authors_works_header", self.authors_works_header),
            ("authors_no_linked_works", self.authors_no_linked_works),
            ("author_works_suffix", self.author_works_suffix),
            ("series_subtitle", self.series_subtitle),
            ("series_empty_title", self.series_empty_title),
            ("series_empty_message", self.series_empty_message),
            ("series_select_prompt", self.series_select_prompt),
            ("series_reading_order", self.series_reading_order),
            ("series_no_linked_works", self.series_no_linked_works),
            ("series_books_suffix", self.series_books_suffix),
            ("favorites_subtitle", self.favorites_subtitle),
            ("favorites_empty_title", self.favorites_empty_title),
            ("favorites_empty_message", self.favorites_empty_message),
            ("detail_back_to_library", self.detail_back_to_library),
            ("detail_favorited", self.detail_favorited),
            ("detail_add_favorite", self.detail_add_favorite),
            ("detail_read", self.detail_read),
            ("detail_listen", self.detail_listen),
            ("detail_sync", self.detail_sync),
            ("detail_synced", self.detail_synced),
            ("detail_add_to_queue", self.detail_add_to_queue),
            ("detail_reading_progress", self.detail_reading_progress),
            ("detail_listening_progress", self.detail_listening_progress),
            ("detail_description", self.detail_description),
            ("detail_editions", self.detail_editions),
            ("detail_no_editions", self.detail_no_editions),
            ("detail_narrated_by", self.detail_narrated_by),
            ("detail_open_folder", self.detail_open_folder),
            ("detail_unlink", self.detail_unlink),
            ("detail_bookmarks", self.detail_bookmarks),
            ("detail_no_bookmarks", self.detail_no_bookmarks),
            ("detail_rename_placeholder", self.detail_rename_placeholder),
            ("reader_contents", self.reader_contents),
            ("reader_find", self.reader_find),
            ("reader_bookmark", self.reader_bookmark),
            ("reader_listen", self.reader_listen),
            ("reader_scanned_pdf_notice", self.reader_scanned_pdf_notice),
            ("reader_toc_title", self.reader_toc_title),
            ("reader_no_chapters", self.reader_no_chapters),
            ("reader_empty_message", self.reader_empty_message),
            ("reader_appearance", self.reader_appearance),
            ("reader_page_theme", self.reader_page_theme),
            ("theme_light", self.theme_light),
            ("theme_dark", self.theme_dark),
            ("theme_sepia", self.theme_sepia),
            ("theme_system", self.theme_system),
            ("reader_font_size_label", self.reader_font_size_label),
            ("reader_line_height", self.reader_line_height),
            ("reader_column_width", self.reader_column_width),
            ("reader_width_narrow", self.reader_width_narrow),
            ("reader_width_medium", self.reader_width_medium),
            ("reader_width_wide", self.reader_width_wide),
            ("reader_prev", self.reader_prev),
            ("reader_next", self.reader_next),
            ("player_nothing_playing", self.player_nothing_playing),
            ("player_select_prompt", self.player_select_prompt),
            (
                "player_select_from_library",
                self.player_select_from_library,
            ),
            ("player_play", self.player_play),
            ("player_pause", self.player_pause),
            ("player_read", self.player_read),
            ("player_expand", self.player_expand),
            ("player_title", self.player_title),
            ("player_audiobook", self.player_audiobook),
            ("player_no_selected", self.player_no_selected),
            ("player_read_this_book", self.player_read_this_book),
            ("player_prev", self.player_prev),
            ("player_next", self.player_next),
            ("player_seek_back", self.player_seek_back),
            ("player_seek_forward", self.player_seek_forward),
            ("player_speed", self.player_speed),
            ("player_sleep_timer", self.player_sleep_timer),
            ("player_sleep_15", self.player_sleep_15),
            ("player_sleep_30", self.player_sleep_30),
            ("player_sleep_45", self.player_sleep_45),
            ("player_sleep_60", self.player_sleep_60),
            ("player_synced_text", self.player_synced_text),
            ("player_prev_sentence", self.player_prev_sentence),
            ("player_next_sentence", self.player_next_sentence),
            ("player_auto_scroll_on", self.player_auto_scroll_on),
            ("player_auto_scroll_off", self.player_auto_scroll_off),
            ("player_no_synced_text", self.player_no_synced_text),
            ("queue_title", self.queue_title),
            ("queue_empty", self.queue_empty),
            ("queue_next", self.queue_next),
            ("queue_up", self.queue_up),
            ("queue_down", self.queue_down),
            ("queue_unavailable", self.queue_unavailable),
            ("settings_subtitle", self.settings_subtitle),
            ("settings_appearance", self.settings_appearance),
            ("settings_language", self.settings_language),
            (
                "settings_language_subtitle",
                self.settings_language_subtitle,
            ),
            ("settings_theme_mode", self.settings_theme_mode),
            ("settings_theme_subtitle", self.settings_theme_subtitle),
            ("settings_motion", self.settings_motion),
            ("settings_motion_subtitle", self.settings_motion_subtitle),
            ("settings_motion_normal", self.settings_motion_normal),
            ("settings_motion_reduced", self.settings_motion_reduced),
            ("settings_folders", self.settings_folders),
            ("settings_folders_desc", self.settings_folders_desc),
            (
                "settings_folder_placeholder",
                self.settings_folder_placeholder,
            ),
            ("settings_browse", self.settings_browse),
            ("settings_add_folder", self.settings_add_folder),
            ("settings_rescan", self.settings_rescan),
            ("settings_scanning", self.settings_scanning),
            ("settings_cancel_scan", self.settings_cancel_scan),
            ("settings_no_folders", self.settings_no_folders),
            ("settings_reader_defaults", self.settings_reader_defaults),
            (
                "settings_default_page_theme",
                self.settings_default_page_theme,
            ),
            (
                "settings_default_font_size",
                self.settings_default_font_size,
            ),
            ("settings_audio_defaults", self.settings_audio_defaults),
            ("settings_default_speed", self.settings_default_speed),
            ("settings_pause_disconnect", self.settings_pause_disconnect),
            ("settings_sync_title", self.settings_sync_title),
            ("settings_auto_sync", self.settings_auto_sync),
            (
                "settings_auto_sync_subtitle",
                self.settings_auto_sync_subtitle,
            ),
            ("settings_auto_scroll", self.settings_auto_scroll),
            (
                "settings_auto_scroll_subtitle",
                self.settings_auto_scroll_subtitle,
            ),
            ("settings_bookmarks_title", self.settings_bookmarks_title),
            (
                "settings_bookmarks_subtitle",
                self.settings_bookmarks_subtitle,
            ),
            ("settings_export_bookmarks", self.settings_export_bookmarks),
            ("settings_import_bookmarks", self.settings_import_bookmarks),
            ("settings_storage_about", self.settings_storage_about),
            ("settings_data_dir", self.settings_data_dir),
            ("settings_not_initialized", self.settings_not_initialized),
            ("settings_about_subtitle", self.settings_about_subtitle),
            ("settings_shortcuts_hint", self.settings_shortcuts_hint),
        ]
    }
}

pub const EN: LocaleStrings = LocaleStrings {
    app_name: "Audionia",
    app_tagline: "Digital library",
    nav_collection: "Collection",
    nav_home: "Home",
    nav_library: "Library",
    nav_authors: "Authors",
    nav_series: "Series",
    nav_favorites: "Favorites",
    nav_settings: "Settings",
    nav_fav_short: "Fav",
    page_book_details: "Book Details",
    page_reader: "Reader",
    works_indexed_suffix: "works indexed",

    close: "Close",
    back: "Back",
    save: "Save",
    cancel: "Cancel",
    edit: "Edit",
    delete: "Delete",
    open: "Open",
    remove: "Remove",
    loading_library: "Loading library...",
    loading_catalog: "Loading your local catalog...",
    search_library_placeholder: "Search library...",
    search_by_title_author: "Search by title or author...",
    search_in_book: "Search in this book...",
    unknown_author: "Unknown author",
    format_ebook: "Ebook",
    format_audio: "Audio",
    format_synced: "Synced",
    status_reading: "Reading",
    status_listening: "Listening",
    not_started: "Not started",
    on_label: "On",
    off_label: "Off",
    open_library_folders: "Open library folders",
    browse_library: "Browse library",

    home_subtitle: "One library for reading and listening.",
    home_empty_title: "Your library is empty",
    home_no_indexed_title: "No indexed books yet",
    home_empty_message: "Add a local folder containing ebooks or audiobooks to begin reading and listening offline. Your files stay on your device.",
    home_no_indexed_message: "Library folders are configured, but no works have been indexed into the local catalog yet.",
    home_continue_reading: "Continue reading",
    home_continue_listening: "Continue listening",
    home_recently_added: "Recently added",
    home_stats_title: "Activity (last 7 days)",

    library_grid: "Grid",
    library_list: "List",
    library_book_singular: "1 book shown",
    library_books_suffix: "books shown",
    library_filter_all: "All",
    library_filter_ebooks: "Ebooks",
    library_filter_audiobooks: "Audiobooks",
    library_filter_synced: "Synced",
    library_sort_label: "Sort:",
    library_sort_title: "Title",
    library_sort_author: "Author",
    library_sort_recent: "Recent",
    library_no_match_title: "No matching books",
    library_empty_title: "No books in your library",
    library_no_match_message: "Try clearing your search or choosing a different format filter.",
    library_empty_message: "Add a local folder containing EPUB, FB2, PDF, TXT, MP3, M4B, or FLAC files in Settings.",
    library_reset_filters: "Reset filters",

    authors_subtitle: "Browse authors and narrators indexed from your library.",
    authors_empty_title: "No authors indexed yet",
    authors_empty_message: "Authors and narrators will appear here once books are scanned from your local folders.",
    authors_select_prompt: "Select an author",
    authors_works_header: "Works",
    authors_no_linked_works: "No linked works for this author.",
    author_works_suffix: "works",

    series_subtitle: "Follow multi-book collections in reading order.",
    series_empty_title: "No series indexed yet",
    series_empty_message: "Multi-book series will appear here once metadata is extracted from your library folders.",
    series_select_prompt: "Select a series",
    series_reading_order: "Reading order",
    series_no_linked_works: "No books linked to this series yet.",
    series_books_suffix: "books in series",

    favorites_subtitle: "Books you marked for quick access.",
    favorites_empty_title: "No favorites yet",
    favorites_empty_message: "Open any book in your library and mark it as a favorite to keep it on this shelf.",

    detail_back_to_library: "Back to library",
    detail_favorited: "Favorited",
    detail_add_favorite: "Add to favorites",
    detail_read: "Read",
    detail_listen: "Listen",
    detail_sync: "Sync",
    detail_synced: "Synced",
    detail_add_to_queue: "Add to queue",
    detail_reading_progress: "Reading progress",
    detail_listening_progress: "Listening progress",
    detail_description: "Description",
    detail_editions: "Available editions",
    detail_no_editions: "No edition files attached to this work yet.",
    detail_narrated_by: "Narrated by",
    detail_open_folder: "Open folder",
    detail_unlink: "Unlink",
    detail_bookmarks: "Bookmarks and notes",
    detail_no_bookmarks: "No bookmarks saved for this book yet.",
    detail_rename_placeholder: "Bookmark label",

    reader_contents: "Contents",
    reader_find: "Find",
    reader_bookmark: "Bookmark",
    reader_listen: "Listen",
    reader_scanned_pdf_notice: "This PDF appears to be scanned images without embedded text. OCR is planned for a future update.",
    reader_toc_title: "Table of contents",
    reader_no_chapters: "No chapters available for this edition yet.",
    reader_empty_message: "Open an indexed ebook edition to begin reading here. Typography, reading theme, and chapter navigation are ready.",
    reader_appearance: "Reading appearance",
    reader_page_theme: "Page theme",
    theme_light: "Light",
    theme_dark: "Dark",
    theme_sepia: "Sepia",
    theme_system: "System",
    reader_font_size_label: "Font size:",
    reader_line_height: "Line height",
    reader_column_width: "Column width",
    reader_width_narrow: "Narrow",
    reader_width_medium: "Medium",
    reader_width_wide: "Wide",
    reader_prev: "Prev",
    reader_next: "Next",

    player_nothing_playing: "Nothing playing",
    player_select_prompt: "Select an audiobook to listen",
    player_select_from_library: "Select an audiobook from your library",
    player_play: "Play",
    player_pause: "Pause",
    player_read: "Read",
    player_expand: "Expand",
    player_title: "Audiobook Player",
    player_audiobook: "Audiobook",
    player_no_selected: "No audiobook selected",
    player_read_this_book: "Read this book",
    player_prev: "Prev",
    player_next: "Next",
    player_seek_back: "-15s",
    player_seek_forward: "+30s",
    player_speed: "Playback speed",
    player_sleep_timer: "Sleep timer",
    player_sleep_15: "15 min",
    player_sleep_30: "30 min",
    player_sleep_45: "45 min",
    player_sleep_60: "60 min",
    player_synced_text: "Synchronized text",
    player_prev_sentence: "Prev sentence",
    player_next_sentence: "Next sentence",
    player_auto_scroll_on: "Auto-scroll: On",
    player_auto_scroll_off: "Auto-scroll: Off",
    player_no_synced_text: "No synchronized text available for this audiobook yet. Link and sync an ebook edition to follow along here.",
    queue_title: "Playback queue",
    queue_empty: "Queue is empty. Add an audiobook from its details page.",
    queue_next: "Next in queue",
    queue_up: "Up",
    queue_down: "Down",
    queue_unavailable: "Unavailable",

    settings_subtitle: "All preferences are stored locally in SQLite.",
    settings_appearance: "Appearance",
    settings_language: "Language",
    settings_language_subtitle: "Choose the interface language.",
    settings_theme_mode: "Theme mode",
    settings_theme_subtitle: "Follow your system appearance or choose a fixed theme.",
    settings_motion: "Motion",
    settings_motion_subtitle: "Reduce or disable interface transitions.",
    settings_motion_normal: "Normal",
    settings_motion_reduced: "Reduced",
    settings_folders: "Library folders",
    settings_folders_desc: "Local directories scanned for ebooks and audiobooks. Files remain untouched on disk.",
    settings_folder_placeholder: "Enter folder path (for example D:\\Books)",
    settings_browse: "Browse",
    settings_add_folder: "Add folder",
    settings_rescan: "Rescan library",
    settings_scanning: "Scanning...",
    settings_cancel_scan: "Cancel scan",
    settings_no_folders: "No library folders added yet.",
    settings_reader_defaults: "Reader defaults",
    settings_default_page_theme: "Default page theme",
    settings_default_font_size: "Default font size",
    settings_audio_defaults: "Audio defaults",
    settings_default_speed: "Default playback speed",
    settings_pause_disconnect: "Pause when headphones disconnect",
    settings_sync_title: "Synchronization",
    settings_auto_sync: "Auto-sync on import",
    settings_auto_sync_subtitle: "Automatically align matching ebook and audiobook editions when scanning.",
    settings_auto_scroll: "Auto-scroll while listening",
    settings_auto_scroll_subtitle: "Keep the highlighted passage centered during synchronized playback.",
    settings_bookmarks_title: "Bookmarks backup",
    settings_bookmarks_subtitle: "Export or import all bookmarks as JSON in your local data directory.",
    settings_export_bookmarks: "Export bookmarks",
    settings_import_bookmarks: "Import bookmarks",
    settings_storage_about: "Storage and about",
    settings_data_dir: "Local data directory",
    settings_not_initialized: "Not initialized",
    settings_about_subtitle: "Offline-first ebook reader and audiobook player with local SQLite catalog and sync.",
    settings_shortcuts_hint: "Shortcuts: Space play/pause, Left/Right seek or chapter, [ / ] speed, Ctrl+F search, Ctrl+T contents, Esc close player.",
};

pub const RU: LocaleStrings = LocaleStrings {
    app_name: "Audionia",
    app_tagline: "Цифровая библиотека",
    nav_collection: "Коллекция",
    nav_home: "Главная",
    nav_library: "Библиотека",
    nav_authors: "Авторы",
    nav_series: "Серии",
    nav_favorites: "Избранное",
    nav_settings: "Настройки",
    nav_fav_short: "Избр.",
    page_book_details: "О книге",
    page_reader: "Читалка",
    works_indexed_suffix: "произв. в индексе",

    close: "Закрыть",
    back: "Назад",
    save: "Сохранить",
    cancel: "Отмена",
    edit: "Изменить",
    delete: "Удалить",
    open: "Открыть",
    remove: "Убрать",
    loading_library: "Загрузка библиотеки...",
    loading_catalog: "Загрузка локального каталога...",
    search_library_placeholder: "Поиск в библиотеке...",
    search_by_title_author: "Поиск по названию или автору...",
    search_in_book: "Поиск по книге...",
    unknown_author: "Неизвестный автор",
    format_ebook: "Текст",
    format_audio: "Аудио",
    format_synced: "Синхр.",
    status_reading: "Чтение",
    status_listening: "Прослушивание",
    not_started: "Не начато",
    on_label: "Вкл",
    off_label: "Выкл",
    open_library_folders: "Открыть папки библиотеки",
    browse_library: "Открыть библиотеку",

    home_subtitle: "Единая библиотека для чтения и прослушивания.",
    home_empty_title: "Библиотека пуста",
    home_no_indexed_title: "Книги еще не проиндексированы",
    home_empty_message: "Добавьте локальную папку с электронными книгами или аудиокнигами, чтобы читать и слушать офлайн. Файлы остаются на вашем устройстве.",
    home_no_indexed_message: "Папки библиотеки настроены, но произведения еще не добавлены в локальный каталог.",
    home_continue_reading: "Продолжить чтение",
    home_continue_listening: "Продолжить прослушивание",
    home_recently_added: "Недавно добавленные",
    home_stats_title: "Активность (последние 7 дней)",

    library_grid: "Сетка",
    library_list: "Список",
    library_book_singular: "Показана 1 книга",
    library_books_suffix: "книг показано",
    library_filter_all: "Все",
    library_filter_ebooks: "Книги",
    library_filter_audiobooks: "Аудиокниги",
    library_filter_synced: "Синхр.",
    library_sort_label: "Сорт.:",
    library_sort_title: "Название",
    library_sort_author: "Автор",
    library_sort_recent: "Недавние",
    library_no_match_title: "Совпадений не найдено",
    library_empty_title: "В библиотеке пока нет книг",
    library_no_match_message: "Очистите поиск или выберите другой фильтр формата.",
    library_empty_message: "Добавьте в настройках папку с файлами EPUB, FB2, PDF, TXT, MP3, M4B или FLAC.",
    library_reset_filters: "Сбросить фильтры",

    authors_subtitle: "Авторы и чтецы из вашей локальной библиотеки.",
    authors_empty_title: "Авторы еще не добавлены",
    authors_empty_message: "Авторы и чтецы появятся здесь после сканирования локальных папок.",
    authors_select_prompt: "Выберите автора",
    authors_works_header: "Произведения",
    authors_no_linked_works: "У этого автора пока нет связанных книг.",
    author_works_suffix: "произв.",

    series_subtitle: "Серии книг в порядке чтения.",
    series_empty_title: "Серии еще не добавлены",
    series_empty_message: "Серии появятся здесь после извлечения метаданных из локальных папок.",
    series_select_prompt: "Выберите серию",
    series_reading_order: "Порядок чтения",
    series_no_linked_works: "В этой серии пока нет книг.",
    series_books_suffix: "книг в серии",

    favorites_subtitle: "Книги для быстрого доступа.",
    favorites_empty_title: "Избранное пусто",
    favorites_empty_message: "Откройте любую книгу и отметьте ее как избранную, чтобы закрепить на этой полке.",

    detail_back_to_library: "Назад в библиотеку",
    detail_favorited: "В избранном",
    detail_add_favorite: "В избранное",
    detail_read: "Читать",
    detail_listen: "Слушать",
    detail_sync: "Синхр.",
    detail_synced: "Синхронизировано",
    detail_add_to_queue: "В очередь",
    detail_reading_progress: "Прогресс чтения",
    detail_listening_progress: "Прогресс прослушивания",
    detail_description: "Описание",
    detail_editions: "Доступные издания",
    detail_no_editions: "К этому произведению пока не прикреплены файлы.",
    detail_narrated_by: "Читает",
    detail_open_folder: "Открыть папку",
    detail_unlink: "Отвязать",
    detail_bookmarks: "Закладки и заметки",
    detail_no_bookmarks: "Для этой книги пока нет закладок.",
    detail_rename_placeholder: "Название закладки",

    reader_contents: "Оглавление",
    reader_find: "Найти",
    reader_bookmark: "Закладка",
    reader_listen: "Слушать",
    reader_scanned_pdf_notice: "Похоже, этот PDF состоит из сканированных изображений без текстового слоя. OCR запланирован в будущем обновлении.",
    reader_toc_title: "Оглавление",
    reader_no_chapters: "Для этого издания пока нет глав.",
    reader_empty_message: "Откройте проиндексированную электронную книгу для чтения. Настройки шрифта, темы и навигации по главам готовы.",
    reader_appearance: "Оформление чтения",
    reader_page_theme: "Тема страницы",
    theme_light: "Светлая",
    theme_dark: "Темная",
    theme_sepia: "Сепия",
    theme_system: "Системная",
    reader_font_size_label: "Размер шрифта:",
    reader_line_height: "Межстрочный интервал",
    reader_column_width: "Ширина колонки",
    reader_width_narrow: "Узкая",
    reader_width_medium: "Средняя",
    reader_width_wide: "Широкая",
    reader_prev: "Назад",
    reader_next: "Далее",

    player_nothing_playing: "Ничего не играет",
    player_select_prompt: "Выберите аудиокнигу для прослушивания",
    player_select_from_library: "Выберите аудиокнигу из библиотеки",
    player_play: "Пуск",
    player_pause: "Пауза",
    player_read: "Читать",
    player_expand: "Развернуть",
    player_title: "Аудиоплеер",
    player_audiobook: "Аудиокнига",
    player_no_selected: "Аудиокнига не выбрана",
    player_read_this_book: "Читать эту книгу",
    player_prev: "Назад",
    player_next: "Далее",
    player_seek_back: "-15с",
    player_seek_forward: "+30с",
    player_speed: "Скорость воспроизведения",
    player_sleep_timer: "Таймер сна",
    player_sleep_15: "15 мин",
    player_sleep_30: "30 мин",
    player_sleep_45: "45 мин",
    player_sleep_60: "60 мин",
    player_synced_text: "Синхронизированный текст",
    player_prev_sentence: "Пред. фраза",
    player_next_sentence: "След. фраза",
    player_auto_scroll_on: "Автопрокрутка: Вкл",
    player_auto_scroll_off: "Автопрокрутка: Выкл",
    player_no_synced_text: "Для этой аудиокниги еще нет синхронизированного текста. Привяжите и синхронизируйте электронную книгу.",
    queue_title: "Очередь воспроизведения",
    queue_empty: "Очередь пуста. Добавьте аудиокнигу со страницы книги.",
    queue_next: "След. в очереди",
    queue_up: "Вверх",
    queue_down: "Вниз",
    queue_unavailable: "Недоступно",

    settings_subtitle: "Все настройки хранятся локально в SQLite.",
    settings_appearance: "Внешний вид",
    settings_language: "Язык",
    settings_language_subtitle: "Выберите язык интерфейса.",
    settings_theme_mode: "Тема",
    settings_theme_subtitle: "Следовать системной теме или выбрать фиксированную.",
    settings_motion: "Анимация",
    settings_motion_subtitle: "Уменьшить или отключить переходы интерфейса.",
    settings_motion_normal: "Обычная",
    settings_motion_reduced: "Уменьшенная",
    settings_folders: "Папки библиотеки",
    settings_folders_desc: "Локальные каталоги для сканирования книг и аудиокниг. Файлы на диске не изменяются.",
    settings_folder_placeholder: "Введите путь к папке (например D:\\Books)",
    settings_browse: "Обзор",
    settings_add_folder: "Добавить папку",
    settings_rescan: "Сканировать",
    settings_scanning: "Сканирование...",
    settings_cancel_scan: "Остановить",
    settings_no_folders: "Папки библиотеки еще не добавлены.",
    settings_reader_defaults: "Настройки читалки",
    settings_default_page_theme: "Тема страницы по умолчанию",
    settings_default_font_size: "Размер шрифта по умолчанию",
    settings_audio_defaults: "Настройки аудио",
    settings_default_speed: "Скорость по умолчанию",
    settings_pause_disconnect: "Пауза при отключении наушников",
    settings_sync_title: "Синхронизация",
    settings_auto_sync: "Автосинхронизация при импорте",
    settings_auto_sync_subtitle: "Автоматически сопоставлять электронные книги и аудиокниги при сканировании.",
    settings_auto_scroll: "Автопрокрутка при прослушивании",
    settings_auto_scroll_subtitle: "Держать выделенный фрагмент в центре экрана при синхронном чтении.",
    settings_bookmarks_title: "Резервная копия закладок",
    settings_bookmarks_subtitle: "Экспорт или импорт всех закладок в формате JSON в локальной папке данных.",
    settings_export_bookmarks: "Экспорт закладок",
    settings_import_bookmarks: "Импорт закладок",
    settings_storage_about: "Хранилище и о программе",
    settings_data_dir: "Локальная папка данных",
    settings_not_initialized: "Не инициализировано",
    settings_about_subtitle: "Офлайн-читалка и аудиоплеер с локальным каталогом SQLite и синхронизацией.",
    settings_shortcuts_hint: "Клавиши: Пробел пуск/пауза, Влево/Вправо перемотка или глава, [ / ] скорость, Ctrl+F поиск, Ctrl+T оглавление, Esc закрыть плеер.",
};

pub fn apply_locale(ui: &AudioniaWindow, locale: &str) {
    let table = if normalize_locale(Some(locale)) == "ru" {
        &RU
    } else {
        &EN
    };
    let s = ui.global::<Strings>();

    s.set_app_name(table.app_name.into());
    s.set_app_tagline(table.app_tagline.into());
    s.set_nav_collection(table.nav_collection.into());
    s.set_nav_home(table.nav_home.into());
    s.set_nav_library(table.nav_library.into());
    s.set_nav_authors(table.nav_authors.into());
    s.set_nav_series(table.nav_series.into());
    s.set_nav_favorites(table.nav_favorites.into());
    s.set_nav_settings(table.nav_settings.into());
    s.set_nav_fav_short(table.nav_fav_short.into());
    s.set_page_book_details(table.page_book_details.into());
    s.set_page_reader(table.page_reader.into());
    s.set_works_indexed_suffix(table.works_indexed_suffix.into());

    s.set_close(table.close.into());
    s.set_back(table.back.into());
    s.set_save(table.save.into());
    s.set_cancel(table.cancel.into());
    s.set_edit(table.edit.into());
    s.set_delete(table.delete.into());
    s.set_open(table.open.into());
    s.set_remove(table.remove.into());
    s.set_loading_library(table.loading_library.into());
    s.set_loading_catalog(table.loading_catalog.into());
    s.set_search_library_placeholder(table.search_library_placeholder.into());
    s.set_search_by_title_author(table.search_by_title_author.into());
    s.set_search_in_book(table.search_in_book.into());
    s.set_unknown_author(table.unknown_author.into());
    s.set_format_ebook(table.format_ebook.into());
    s.set_format_audio(table.format_audio.into());
    s.set_format_synced(table.format_synced.into());
    s.set_status_reading(table.status_reading.into());
    s.set_status_listening(table.status_listening.into());
    s.set_not_started(table.not_started.into());
    s.set_on_label(table.on_label.into());
    s.set_off_label(table.off_label.into());
    s.set_open_library_folders(table.open_library_folders.into());
    s.set_browse_library(table.browse_library.into());

    s.set_home_subtitle(table.home_subtitle.into());
    s.set_home_empty_title(table.home_empty_title.into());
    s.set_home_no_indexed_title(table.home_no_indexed_title.into());
    s.set_home_empty_message(table.home_empty_message.into());
    s.set_home_no_indexed_message(table.home_no_indexed_message.into());
    s.set_home_continue_reading(table.home_continue_reading.into());
    s.set_home_continue_listening(table.home_continue_listening.into());
    s.set_home_recently_added(table.home_recently_added.into());
    s.set_home_stats_title(table.home_stats_title.into());

    s.set_library_grid(table.library_grid.into());
    s.set_library_list(table.library_list.into());
    s.set_library_book_singular(table.library_book_singular.into());
    s.set_library_books_suffix(table.library_books_suffix.into());
    s.set_library_filter_all(table.library_filter_all.into());
    s.set_library_filter_ebooks(table.library_filter_ebooks.into());
    s.set_library_filter_audiobooks(table.library_filter_audiobooks.into());
    s.set_library_filter_synced(table.library_filter_synced.into());
    s.set_library_sort_label(table.library_sort_label.into());
    s.set_library_sort_title(table.library_sort_title.into());
    s.set_library_sort_author(table.library_sort_author.into());
    s.set_library_sort_recent(table.library_sort_recent.into());
    s.set_library_no_match_title(table.library_no_match_title.into());
    s.set_library_empty_title(table.library_empty_title.into());
    s.set_library_no_match_message(table.library_no_match_message.into());
    s.set_library_empty_message(table.library_empty_message.into());
    s.set_library_reset_filters(table.library_reset_filters.into());

    s.set_authors_subtitle(table.authors_subtitle.into());
    s.set_authors_empty_title(table.authors_empty_title.into());
    s.set_authors_empty_message(table.authors_empty_message.into());
    s.set_authors_select_prompt(table.authors_select_prompt.into());
    s.set_authors_works_header(table.authors_works_header.into());
    s.set_authors_no_linked_works(table.authors_no_linked_works.into());
    s.set_author_works_suffix(table.author_works_suffix.into());

    s.set_series_subtitle(table.series_subtitle.into());
    s.set_series_empty_title(table.series_empty_title.into());
    s.set_series_empty_message(table.series_empty_message.into());
    s.set_series_select_prompt(table.series_select_prompt.into());
    s.set_series_reading_order(table.series_reading_order.into());
    s.set_series_no_linked_works(table.series_no_linked_works.into());
    s.set_series_books_suffix(table.series_books_suffix.into());

    s.set_favorites_subtitle(table.favorites_subtitle.into());
    s.set_favorites_empty_title(table.favorites_empty_title.into());
    s.set_favorites_empty_message(table.favorites_empty_message.into());

    s.set_detail_back_to_library(table.detail_back_to_library.into());
    s.set_detail_favorited(table.detail_favorited.into());
    s.set_detail_add_favorite(table.detail_add_favorite.into());
    s.set_detail_read(table.detail_read.into());
    s.set_detail_listen(table.detail_listen.into());
    s.set_detail_sync(table.detail_sync.into());
    s.set_detail_synced(table.detail_synced.into());
    s.set_detail_add_to_queue(table.detail_add_to_queue.into());
    s.set_detail_reading_progress(table.detail_reading_progress.into());
    s.set_detail_listening_progress(table.detail_listening_progress.into());
    s.set_detail_description(table.detail_description.into());
    s.set_detail_editions(table.detail_editions.into());
    s.set_detail_no_editions(table.detail_no_editions.into());
    s.set_detail_narrated_by(table.detail_narrated_by.into());
    s.set_detail_open_folder(table.detail_open_folder.into());
    s.set_detail_unlink(table.detail_unlink.into());
    s.set_detail_bookmarks(table.detail_bookmarks.into());
    s.set_detail_no_bookmarks(table.detail_no_bookmarks.into());
    s.set_detail_rename_placeholder(table.detail_rename_placeholder.into());

    s.set_reader_contents(table.reader_contents.into());
    s.set_reader_find(table.reader_find.into());
    s.set_reader_bookmark(table.reader_bookmark.into());
    s.set_reader_listen(table.reader_listen.into());
    s.set_reader_scanned_pdf_notice(table.reader_scanned_pdf_notice.into());
    s.set_reader_toc_title(table.reader_toc_title.into());
    s.set_reader_no_chapters(table.reader_no_chapters.into());
    s.set_reader_empty_message(table.reader_empty_message.into());
    s.set_reader_appearance(table.reader_appearance.into());
    s.set_reader_page_theme(table.reader_page_theme.into());
    s.set_theme_light(table.theme_light.into());
    s.set_theme_dark(table.theme_dark.into());
    s.set_theme_sepia(table.theme_sepia.into());
    s.set_theme_system(table.theme_system.into());
    s.set_reader_font_size_label(table.reader_font_size_label.into());
    s.set_reader_line_height(table.reader_line_height.into());
    s.set_reader_column_width(table.reader_column_width.into());
    s.set_reader_width_narrow(table.reader_width_narrow.into());
    s.set_reader_width_medium(table.reader_width_medium.into());
    s.set_reader_width_wide(table.reader_width_wide.into());
    s.set_reader_prev(table.reader_prev.into());
    s.set_reader_next(table.reader_next.into());

    s.set_player_nothing_playing(table.player_nothing_playing.into());
    s.set_player_select_prompt(table.player_select_prompt.into());
    s.set_player_select_from_library(table.player_select_from_library.into());
    s.set_player_play(table.player_play.into());
    s.set_player_pause(table.player_pause.into());
    s.set_player_read(table.player_read.into());
    s.set_player_expand(table.player_expand.into());
    s.set_player_title(table.player_title.into());
    s.set_player_audiobook(table.player_audiobook.into());
    s.set_player_no_selected(table.player_no_selected.into());
    s.set_player_read_this_book(table.player_read_this_book.into());
    s.set_player_prev(table.player_prev.into());
    s.set_player_next(table.player_next.into());
    s.set_player_seek_back(table.player_seek_back.into());
    s.set_player_seek_forward(table.player_seek_forward.into());
    s.set_player_speed(table.player_speed.into());
    s.set_player_sleep_timer(table.player_sleep_timer.into());
    s.set_player_sleep_15(table.player_sleep_15.into());
    s.set_player_sleep_30(table.player_sleep_30.into());
    s.set_player_sleep_45(table.player_sleep_45.into());
    s.set_player_sleep_60(table.player_sleep_60.into());
    s.set_player_synced_text(table.player_synced_text.into());
    s.set_player_prev_sentence(table.player_prev_sentence.into());
    s.set_player_next_sentence(table.player_next_sentence.into());
    s.set_player_auto_scroll_on(table.player_auto_scroll_on.into());
    s.set_player_auto_scroll_off(table.player_auto_scroll_off.into());
    s.set_player_no_synced_text(table.player_no_synced_text.into());
    s.set_queue_title(table.queue_title.into());
    s.set_queue_empty(table.queue_empty.into());
    s.set_queue_next(table.queue_next.into());
    s.set_queue_up(table.queue_up.into());
    s.set_queue_down(table.queue_down.into());
    s.set_queue_unavailable(table.queue_unavailable.into());

    s.set_settings_subtitle(table.settings_subtitle.into());
    s.set_settings_appearance(table.settings_appearance.into());
    s.set_settings_language(table.settings_language.into());
    s.set_settings_language_subtitle(table.settings_language_subtitle.into());
    s.set_settings_theme_mode(table.settings_theme_mode.into());
    s.set_settings_theme_subtitle(table.settings_theme_subtitle.into());
    s.set_settings_motion(table.settings_motion.into());
    s.set_settings_motion_subtitle(table.settings_motion_subtitle.into());
    s.set_settings_motion_normal(table.settings_motion_normal.into());
    s.set_settings_motion_reduced(table.settings_motion_reduced.into());
    s.set_settings_folders(table.settings_folders.into());
    s.set_settings_folders_desc(table.settings_folders_desc.into());
    s.set_settings_folder_placeholder(table.settings_folder_placeholder.into());
    s.set_settings_browse(table.settings_browse.into());
    s.set_settings_add_folder(table.settings_add_folder.into());
    s.set_settings_rescan(table.settings_rescan.into());
    s.set_settings_scanning(table.settings_scanning.into());
    s.set_settings_cancel_scan(table.settings_cancel_scan.into());
    s.set_settings_no_folders(table.settings_no_folders.into());
    s.set_settings_reader_defaults(table.settings_reader_defaults.into());
    s.set_settings_default_page_theme(table.settings_default_page_theme.into());
    s.set_settings_default_font_size(table.settings_default_font_size.into());
    s.set_settings_audio_defaults(table.settings_audio_defaults.into());
    s.set_settings_default_speed(table.settings_default_speed.into());
    s.set_settings_pause_disconnect(table.settings_pause_disconnect.into());
    s.set_settings_sync_title(table.settings_sync_title.into());
    s.set_settings_auto_sync(table.settings_auto_sync.into());
    s.set_settings_auto_sync_subtitle(table.settings_auto_sync_subtitle.into());
    s.set_settings_auto_scroll(table.settings_auto_scroll.into());
    s.set_settings_auto_scroll_subtitle(table.settings_auto_scroll_subtitle.into());
    s.set_settings_bookmarks_title(table.settings_bookmarks_title.into());
    s.set_settings_bookmarks_subtitle(table.settings_bookmarks_subtitle.into());
    s.set_settings_export_bookmarks(table.settings_export_bookmarks.into());
    s.set_settings_import_bookmarks(table.settings_import_bookmarks.into());
    s.set_settings_storage_about(table.settings_storage_about.into());
    s.set_settings_data_dir(table.settings_data_dir.into());
    s.set_settings_not_initialized(table.settings_not_initialized.into());
    s.set_settings_about_subtitle(table.settings_about_subtitle.into());
    s.set_settings_shortcuts_hint(table.settings_shortcuts_hint.into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_locale_variants() {
        assert_eq!(normalize_locale(Some("ru")), "ru");
        assert_eq!(normalize_locale(Some("ru-RU")), "ru");
        assert_eq!(normalize_locale(Some("ru_RU.UTF-8")), "ru");
        assert_eq!(normalize_locale(Some("en")), "en");
        assert_eq!(normalize_locale(Some("en-US")), "en");
        assert_eq!(normalize_locale(None), "en");
        assert_eq!(normalize_locale(Some("fr-FR")), "en");
        assert_eq!(normalize_locale(Some("")), "en");
    }

    #[test]
    fn all_locale_strings_non_empty_and_no_em_dash() {
        for (lang, table) in [("en", &EN), ("ru", &RU)] {
            for (key, value) in table.as_slice() {
                assert!(!value.trim().is_empty(), "{lang}.{key} must not be empty");
                assert!(
                    !value.contains('\u{2014}'),
                    "{lang}.{key} must not contain an em dash"
                );
            }
        }
    }

    #[test]
    fn tr_selects_expected_language() {
        assert_eq!(tr("en", "Hello", "Привет"), "Hello");
        assert_eq!(tr("ru", "Hello", "Привет"), "Привет");
        assert_eq!(tr("ru-RU", "Hello", "Привет"), "Привет");
    }
}
