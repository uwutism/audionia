# Reader Engine Specification

The Reader Engine (`crates/audionia-formats` + Stage 3 implementation) handles parsing, chapter extraction, text normalization, encoding detection, and stable position restoration for electronic books.

## Supported Formats (Planned Implementation: Stage 3)

| Format | Key Requirements | Security & Integrity Safeguards |
|---|---|---|
| **EPUB** | Metadata, embedded cover, TOC, chapters, text extraction, images, reading position restoration | Zip Slip path validation (`validate_archive_entry_path`), entry size caps, safe XML parsing. |
| **FB2** | XML parsing, metadata, authors, sections/chapters, embedded images, text extraction | Safe XML parsing (no external entities), base64 image size limits, legacy Cyrillic encoding support. |
| **PDF** | Text extraction, page navigation, zoom, rendering, page-based progress, search | Distinguish text-based PDFs from scanned image-only PDFs honestly (OCR deferred to later extension). |
| **TXT** | UTF-8, UTF-16 LE/BE, common legacy encodings (e.g., Windows-1251), chapter heuristics | BOM inspection and bounded read buffers to avoid memory spikes on large files. |

## Stable Addressing

Progress is anchored using `WorkId`, `EditionId`, `ChapterId`, `TextBlockId`, and `char_offset` (plus `page_number` for PDFs), rather than fragile percentage-only progress. This allows accurate restoration across window resizes, font size changes, and bidirectional sync jumps.

## Reading Experience

- Light, Dark, and Sepia reading themes.
- Configurable font family, font size, line height, horizontal margins, and max text width.
- Distraction-free chrome that fades when reading.
- Search, bookmarks, and highlights persisted in SQLite.
