# Database Design

Audionia stores all catalog metadata, text structure, audio chapters, synchronization mappings, progress histories, bookmarks, and settings in a single local SQLite database (`audionia.db`).

## Engine Configuration

- **Journal Mode:** WAL (`SqliteJournalMode::Wal`)
- **Synchronous:** `NORMAL`
- **Foreign Keys:** Enforced on every connection (`PRAGMA foreign_keys = ON`)
- **Busy Timeout:** 10 seconds
- **Migrations:** Embedded compile-time via `sqlx::migrate!("./migrations")` starting at `0001_initial_schema.sql`

## Three-Position Progress Model

Audionia separates reading and listening histories from the unified active narrative position:

1. `reading_progress` — Last ebook position (`work_id`, `edition_id`, `chapter_id`, `text_block_id`, `char_offset`, `page_number`, `fraction`).
2. `listening_progress` — Last audiobook position (`work_id`, `edition_id`, `audio_chapter_id`, `media_asset_id`, `position_ms`, `total_duration_ms`, `playback_speed`, `fraction`).
3. `active_narrative_positions` — Unified current narrative state across modes (`active_mode`, last ebook/audio editions, mapped chapter/offset/audio timestamp, `sync_confidence`).

Switching modes updates `active_narrative_positions` only. It **never** overwrites the other mode's historical record.

## Entity Relationship Diagram

```mermaid
erDiagram
    series ||--o{ works : groups
    works ||--o{ work_authors : credits
    authors ||--o{ work_authors : credited_in
    works ||--o{ editions : has
    editions ||--o{ media_assets : stored_as
    library_roots ||--o{ media_assets : contains
    editions ||--o{ chapters : contains
    chapters ||--o{ text_blocks : contains
    editions ||--o{ audio_chapters : defines
    media_assets ||--o{ audio_chapters : spans
    works ||--o{ sync_mappings : aligns
    editions ||--o{ sync_mappings : ebook_edition
    editions ||--o{ sync_mappings : audio_edition
    sync_mappings ||--o{ sync_segments : maps
    chapters ||--o{ sync_segments : targets
    text_blocks ||--o{ sync_segments : anchors
    audio_chapters ||--o{ sync_segments : aligns_with
    works ||--o| reading_progress : tracks_read
    works ||--o| listening_progress : tracks_listen
    works ||--o| active_narrative_positions : tracks_active
    works ||--o{ bookmarks : saves
```

## Schema Tables (18 Entities)

| Table | Purpose | Key Constraints & Indexes |
|---|---|---|
| `series` | Book series metadata | `idx_series_sort_name` |
| `works` | Canonical literary works | FK `series_id` (`ON DELETE SET NULL`), `idx_works_series_id`, `idx_works_sort_title` |
| `authors` | Authors, narrators, translators, editors | `idx_authors_sort_name` |
| `work_authors` | Many-to-many credit join table | PK `(work_id, author_id, role)`, `CHECK` role |
| `library_roots` | Configured local folders / SAF URIs | `UNIQUE(path)`, `CHECK` platform & content_hint |
| `editions` | Ebook or audiobook editions of a work | FK `work_id` (`CASCADE`), `idx_editions_work_kind`, `CHECK` kind & format |
| `media_assets` | Physical files backing an edition | `UNIQUE(file_path)`, FK `edition_id` (`CASCADE`), FK `library_root_id` (`SET NULL`) |
| `chapters` | Ebook chapter structure | `UNIQUE(edition_id, chapter_index)` |
| `text_blocks` | Paragraphs/headings with char offsets | `UNIQUE(chapter_id, block_index)` |
| `audio_chapters` | Embedded/file/heuristic audio chapters | `UNIQUE(edition_id, chapter_index)` |
| `sync_mappings` | Alignment metadata between two editions | FK `work_id`, `ebook_edition_id`, `audio_edition_id`; `CHECK` confidence `0..1` |
| `sync_segments` | Sentence/paragraph/word timestamp links | `idx_sync_segments_mapping_audio`, `idx_sync_segments_chapter_char` |
| `reading_progress` | Independent last-reading position | PK `work_id`, `CHECK` fraction `0..1` |
| `listening_progress` | Independent last-listening position | PK `work_id`, `CHECK` speed `0.5..3.0` |
| `active_narrative_positions` | Unified active reading/listening state | PK `work_id`, `CHECK` mode & confidence |
| `bookmarks` | Bookmarks, highlights, notes | `idx_bookmarks_work`, `CHECK` kind |
| `import_jobs` | Background scan/parse/sync job tracking | `CHECK` job_type, status, progress |
| `application_settings` | Key/value JSON settings store | PK `key` |

## Transaction Boundaries

- `replace_sync_segments` executes `DELETE` + all `INSERT` rows inside a single SQLite transaction so interrupted sync updates never leave partial mappings.
- Future library batch imports (Stage 2) will commit each book/edition import inside one transaction to preserve catalog integrity.
