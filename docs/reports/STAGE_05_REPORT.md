# Stage 05 Report — Work & Edition Matching

**Status:** COMPLETE
**Date:** 2026-12-24

## Implemented Functionality
- Conservative weighted `EditionMatcher` (`crates/audionia-library/src/matcher.rs`, `AUTO_MERGE_THRESHOLD = 0.82`) preventing false auto-merges on conflicting/missing authors without ISBN/same-dir corroboration.
- `LibraryService` exposes `suggest_edition_matches`, `link_edition_to_work`, and `unlink_edition_to_new_work`.
- `BookDetailView` (`apps/audionia-desktop/ui/views/book_detail_view.slint`) exposes `Open folder`, `Unlink`, and bookmark `Delete` actions, wired live in `apps/audionia-desktop/src/main.rs`.

## Verification
- `audionia-library`: 11/11 passed (ISBN merge, same-author+title merge, conflicting/missing author rejection, unlink/suggest/relink round-trip).
