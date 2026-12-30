-- Audionia Stage 8 Additive Migration (Migration 0002)
-- Adds activity_sessions and playback_queue without altering existing Stage 1 tables.

CREATE TABLE IF NOT EXISTS activity_sessions (
    id TEXT PRIMARY KEY NOT NULL,
    work_id TEXT NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    edition_id TEXT REFERENCES editions(id) ON DELETE SET NULL,
    kind TEXT NOT NULL CHECK (kind IN ('reading', 'listening')),
    duration_seconds INTEGER NOT NULL CHECK (duration_seconds > 0),
    started_at TEXT NOT NULL,
    ended_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_activity_sessions_started_at ON activity_sessions (started_at);
CREATE INDEX IF NOT EXISTS idx_activity_sessions_work_id ON activity_sessions (work_id);

CREATE TABLE IF NOT EXISTS playback_queue (
    position INTEGER PRIMARY KEY NOT NULL,
    work_id TEXT NOT NULL REFERENCES works(id) ON DELETE CASCADE,
    edition_id TEXT NOT NULL REFERENCES editions(id) ON DELETE CASCADE,
    added_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_playback_queue_work_id ON playback_queue (work_id);
