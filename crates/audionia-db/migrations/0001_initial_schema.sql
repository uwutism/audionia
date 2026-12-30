-- Audionia Initial SQLite Schema (Migration 0001)
-- Foreign keys are also enforced per-connection via SqliteConnectOptions.
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS series (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    sort_name TEXT NOT NULL,
    description TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_series_sort_name ON series (sort_name);

CREATE TABLE IF NOT EXISTS works (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    sort_title TEXT NOT NULL,
    original_title TEXT,
    language TEXT,
    description TEXT,
    published_year INTEGER,
    series_id TEXT REFERENCES series(id) ON DELETE SET NULL,
    series_index TEXT,
    cover_cache_path TEXT,
    is_favorite INTEGER NOT NULL DEFAULT 0 CHECK (is_favorite IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_works_series_id ON works (series_id);
CREATE INDEX IF NOT EXISTS idx_works_sort_title ON works (sort_title);

CREATE TABLE IF NOT EXISTS authors (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    sort_name TEXT NOT NULL,
    biography TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_authors_sort_name ON authors (sort_name);

CREATE TABLE IF NOT EXISTS work_authors (
    work_id TEXT NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    author_id TEXT NOT NULL REFERENCES authors(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('author', 'narrator', 'translator', 'editor')),
    position INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (work_id, author_id, role)
);

CREATE INDEX IF NOT EXISTS idx_work_authors_author_id ON work_authors (author_id);

CREATE TABLE IF NOT EXISTS library_roots (
    id TEXT PRIMARY KEY NOT NULL,
    path TEXT NOT NULL UNIQUE,
    display_name TEXT NOT NULL,
    platform TEXT NOT NULL CHECK (platform IN ('windows', 'android_saf', 'linux', 'other')),
    content_hint TEXT NOT NULL CHECK (content_hint IN ('mixed', 'ebooks', 'audiobooks')),
    is_enabled INTEGER NOT NULL DEFAULT 1 CHECK (is_enabled IN (0, 1)),
    last_scan_at TEXT,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS editions (
    id TEXT PRIMARY KEY NOT NULL,
    work_id TEXT NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('ebook', 'audiobook')),
    format TEXT NOT NULL CHECK (format IN ('epub', 'fb2', 'pdf', 'txt', 'mp3', 'm4b', 'm4a', 'flac', 'ogg', 'opus', 'multi_audio')),
    title TEXT NOT NULL,
    language TEXT,
    publisher TEXT,
    isbn TEXT,
    narrator TEXT,
    is_abridged INTEGER NOT NULL DEFAULT 0 CHECK (is_abridged IN (0, 1)),
    total_duration_ms INTEGER,
    page_count INTEGER,
    content_fingerprint TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_editions_work_kind ON editions (work_id, kind);

CREATE TABLE IF NOT EXISTS media_assets (
    id TEXT PRIMARY KEY NOT NULL,
    edition_id TEXT NOT NULL REFERENCES editions(id) ON DELETE CASCADE,
    library_root_id TEXT REFERENCES library_roots(id) ON DELETE SET NULL,
    file_path TEXT NOT NULL UNIQUE,
    file_format TEXT NOT NULL,
    file_size_bytes INTEGER NOT NULL DEFAULT 0,
    modified_ns INTEGER NOT NULL DEFAULT 0,
    sequence_index INTEGER NOT NULL DEFAULT 0,
    duration_ms INTEGER,
    bitrate_kbps INTEGER,
    sample_rate_hz INTEGER,
    channels INTEGER,
    content_hash TEXT,
    is_available INTEGER NOT NULL DEFAULT 1 CHECK (is_available IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_media_assets_edition ON media_assets (edition_id);
CREATE INDEX IF NOT EXISTS idx_media_assets_root ON media_assets (library_root_id);

CREATE TABLE IF NOT EXISTS chapters (
    id TEXT PRIMARY KEY NOT NULL,
    edition_id TEXT NOT NULL REFERENCES editions(id) ON DELETE CASCADE,
    chapter_index INTEGER NOT NULL,
    title TEXT NOT NULL,
    href TEXT,
    start_page INTEGER,
    char_length INTEGER NOT NULL DEFAULT 0,
    word_count INTEGER NOT NULL DEFAULT 0,
    UNIQUE (edition_id, chapter_index)
);

CREATE INDEX IF NOT EXISTS idx_chapters_edition_idx ON chapters (edition_id, chapter_index);

CREATE TABLE IF NOT EXISTS text_blocks (
    id TEXT PRIMARY KEY NOT NULL,
    chapter_id TEXT NOT NULL REFERENCES chapters(id) ON DELETE CASCADE,
    block_index INTEGER NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('heading', 'paragraph', 'quote', 'list_item', 'code', 'image_caption')),
    raw_text TEXT NOT NULL,
    normalized_text TEXT NOT NULL,
    char_start INTEGER NOT NULL,
    char_end INTEGER NOT NULL,
    UNIQUE (chapter_id, block_index)
);

CREATE INDEX IF NOT EXISTS idx_text_blocks_chapter_idx ON text_blocks (chapter_id, block_index);

CREATE TABLE IF NOT EXISTS audio_chapters (
    id TEXT PRIMARY KEY NOT NULL,
    edition_id TEXT NOT NULL REFERENCES editions(id) ON DELETE CASCADE,
    media_asset_id TEXT REFERENCES media_assets(id) ON DELETE SET NULL,
    chapter_index INTEGER NOT NULL,
    title TEXT NOT NULL,
    start_ms INTEGER NOT NULL,
    end_ms INTEGER NOT NULL,
    source TEXT NOT NULL CHECK (source IN ('embedded', 'file', 'heuristic', 'manual')),
    UNIQUE (edition_id, chapter_index)
);

CREATE INDEX IF NOT EXISTS idx_audio_chapters_edition_idx ON audio_chapters (edition_id, chapter_index);

CREATE TABLE IF NOT EXISTS sync_mappings (
    id TEXT PRIMARY KEY NOT NULL,
    work_id TEXT NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    ebook_edition_id TEXT NOT NULL REFERENCES editions(id) ON DELETE CASCADE,
    audio_edition_id TEXT NOT NULL REFERENCES editions(id) ON DELETE CASCADE,
    provider_id TEXT NOT NULL,
    model_version TEXT,
    granularity TEXT NOT NULL CHECK (granularity IN ('chapter', 'paragraph', 'sentence', 'word')),
    status TEXT NOT NULL CHECK (status IN ('pending', 'running', 'completed', 'partial', 'failed', 'cancelled')),
    overall_confidence REAL NOT NULL CHECK (overall_confidence >= 0.0 AND overall_confidence <= 1.0),
    ebook_fingerprint TEXT,
    audio_fingerprint TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_sync_mappings_work ON sync_mappings (work_id);
CREATE INDEX IF NOT EXISTS idx_sync_mappings_editions ON sync_mappings (ebook_edition_id, audio_edition_id);

CREATE TABLE IF NOT EXISTS sync_segments (
    id TEXT PRIMARY KEY NOT NULL,
    sync_mapping_id TEXT NOT NULL REFERENCES sync_mappings(id) ON DELETE CASCADE,
    chapter_id TEXT NOT NULL REFERENCES chapters(id) ON DELETE CASCADE,
    text_block_id TEXT REFERENCES text_blocks(id) ON DELETE SET NULL,
    audio_chapter_id TEXT REFERENCES audio_chapters(id) ON DELETE SET NULL,
    granularity TEXT NOT NULL CHECK (granularity IN ('chapter', 'paragraph', 'sentence', 'word')),
    char_start INTEGER NOT NULL,
    char_end INTEGER NOT NULL,
    audio_start_ms INTEGER NOT NULL,
    audio_end_ms INTEGER NOT NULL,
    confidence REAL NOT NULL CHECK (confidence >= 0.0 AND confidence <= 1.0),
    source TEXT NOT NULL CHECK (source IN ('forced_align', 'asr_align', 'metadata', 'manual')),
    is_manual_override INTEGER NOT NULL DEFAULT 0 CHECK (is_manual_override IN (0, 1)),
    normalized_excerpt TEXT
);

CREATE INDEX IF NOT EXISTS idx_sync_segments_mapping_audio ON sync_segments (sync_mapping_id, audio_start_ms);
CREATE INDEX IF NOT EXISTS idx_sync_segments_chapter_char ON sync_segments (chapter_id, char_start);

CREATE TABLE IF NOT EXISTS reading_progress (
    work_id TEXT PRIMARY KEY NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    edition_id TEXT NOT NULL REFERENCES editions(id) ON DELETE CASCADE,
    chapter_id TEXT REFERENCES chapters(id) ON DELETE SET NULL,
    text_block_id TEXT REFERENCES text_blocks(id) ON DELETE SET NULL,
    char_offset INTEGER NOT NULL DEFAULT 0,
    page_number INTEGER,
    fraction REAL NOT NULL CHECK (fraction >= 0.0 AND fraction <= 1.0),
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS listening_progress (
    work_id TEXT PRIMARY KEY NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    edition_id TEXT NOT NULL REFERENCES editions(id) ON DELETE CASCADE,
    audio_chapter_id TEXT REFERENCES audio_chapters(id) ON DELETE SET NULL,
    media_asset_id TEXT REFERENCES media_assets(id) ON DELETE SET NULL,
    position_ms INTEGER NOT NULL DEFAULT 0,
    total_duration_ms INTEGER NOT NULL DEFAULT 0,
    playback_speed REAL NOT NULL DEFAULT 1.0 CHECK (playback_speed >= 0.5 AND playback_speed <= 3.0),
    fraction REAL NOT NULL CHECK (fraction >= 0.0 AND fraction <= 1.0),
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS active_narrative_positions (
    work_id TEXT PRIMARY KEY NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    active_mode TEXT NOT NULL CHECK (active_mode IN ('reading', 'listening')),
    last_ebook_edition_id TEXT REFERENCES editions(id) ON DELETE SET NULL,
    last_audio_edition_id TEXT REFERENCES editions(id) ON DELETE SET NULL,
    chapter_id TEXT REFERENCES chapters(id) ON DELETE SET NULL,
    text_block_id TEXT REFERENCES text_blocks(id) ON DELETE SET NULL,
    char_offset INTEGER,
    audio_position_ms INTEGER,
    sync_confidence REAL CHECK (sync_confidence IS NULL OR (sync_confidence >= 0.0 AND sync_confidence <= 1.0)),
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS bookmarks (
    id TEXT PRIMARY KEY NOT NULL,
    work_id TEXT NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    edition_id TEXT REFERENCES editions(id) ON DELETE SET NULL,
    chapter_id TEXT REFERENCES chapters(id) ON DELETE SET NULL,
    text_block_id TEXT REFERENCES text_blocks(id) ON DELETE SET NULL,
    char_offset INTEGER,
    char_end INTEGER,
    audio_position_ms INTEGER,
    kind TEXT NOT NULL CHECK (kind IN ('bookmark', 'highlight', 'note')),
    label TEXT,
    excerpt TEXT,
    note TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_bookmarks_work ON bookmarks (work_id);

CREATE TABLE IF NOT EXISTS import_jobs (
    id TEXT PRIMARY KEY NOT NULL,
    job_type TEXT NOT NULL CHECK (job_type IN ('scan', 'parse_ebook', 'probe_audio', 'match_editions', 'sync_align')),
    target_id TEXT,
    status TEXT NOT NULL CHECK (status IN ('queued', 'running', 'completed', 'failed', 'cancelled')),
    progress_fraction REAL NOT NULL DEFAULT 0.0 CHECK (progress_fraction >= 0.0 AND progress_fraction <= 1.0),
    message TEXT,
    error_detail TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS application_settings (
    key TEXT PRIMARY KEY NOT NULL,
    value_json TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
