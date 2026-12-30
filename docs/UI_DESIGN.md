# UI Design System Direction (Stage 1)

Audionia uses an adaptive, calm literary aesthetic tailored for long reading and listening sessions. It avoids music-player dashboard clutter, neon gradients, excessive borders, glassmorphism, and decorative noise. No em dash characters are used in UI copy.

## Design Tokens (`apps/audionia-desktop/ui/theme.slint`)

### App Shell Palette

| Token | Light Theme | Dark Theme |
|---|---|---|
| `bg` | `#F7F5F0` | `#141413` |
| `surface` | `#FFFFFF` | `#1D1D1B` |
| `surface_secondary` | `#EFECE4` | `#252421` |
| `surface_hover` | `#E8E3D9` | `#2E2D29` |
| `border` | `#E2DDD3` | `#31312D` |
| `border_strong` | `#CEC7BA` | `#47453F` |
| `text_primary` | `#1F1E1B` | `#F2EFE9` |
| `text_secondary` | `#5F5B53` | `#B6B1A6` |
| `accent` | `#8A5A2B` (Warm Bronze) | `#C89B6E` |
| `accent_hover` | `#734A22` | `#D6AD84` |
| `accent_subtle` | `#F3EAE0` | `#2F261D` |
| `accent_text` | `#FFFFFF` | `#141413` |
| `success` | `#3B6B44` | `#7FA886` |
| `danger` | `#9E332B` | `#D47A72` |
| `danger_subtle` | `#F9EBE9` | `#33201E` |

All primary, secondary, and accent text pairs meet WCAG AA contrast (4.5:1 or higher for normal text).

### Reader Palette (`reader_theme_index`)

| Token | Light (`0`) | Dark (`1`) | Sepia (`2`) |
|---|---|---|---|
| `reader_bg` | `#F7F5F0` | `#141413` | `#F2E8D5` |
| `reader_surface` | `#FFFFFF` | `#1D1D1B` | `#FAF2E2` |
| `reader_border` | `#E2DDD3` | `#31312D` | `#DCCEB3` |
| `reader_ink` | `#1F1E1B` | `#F2EFE9` | `#2B241B` |
| `reader_ink_secondary` | `#5F5B53` | `#B6B1A6` | `#665847` |
| `reader_accent` | `#8A5A2B` | `#C89B6E` | `#8A5A2B` |
| `reader_highlight` | `#EFE5D5` | `#332A1F` | `#E6D6B8` |

### Spacing, Radii, Typography

- Spacing scale: `space_xs` (`4px`), `space_sm` (`8px`), `space_md` (`16px`), `space_lg` (`24px`), `space_xl` (`32px`).
- Radii: `radius_cover` (`4px`), `radius_sm` (`6px`), `radius_md` (`8px`), `radius_lg` (`12px`).
- Typography scale: `text_xs` (`11px`), `text_sm` (`12px`), `text_base` (`14px`), `text_md` (`16px`), `text_lg` (`20px`), `text_xl` (`26px`).

### Motion Tokens

| Token | Normal | Reduced (`Theme.reduced_motion == true`) |
|---|---|---|
| `dur_fast` | `120ms` | `0ms` |
| `dur_state` | `180ms` | `0ms` |
| `dur_panel` | `220ms` | `0ms` |

System theme (`AppsUseLightTheme`) and system reduced-motion (`SPI_GETCLIENTAREAANIMATION`) are detected via pure Win32 FFI in `apps/audionia-desktop/src/platform.rs` with safe fallbacks on non-Windows platforms.

## Responsive Breakpoints

- `mobile_breakpoint`: `760px`
  - **Desktop (`width >= 760px`):** Compact left navigation rail (`212px`), centered content workspace, persistent bottom mini-player (`68px`).
  - **Mobile portrait (`width < 760px`):** Compact top bar (`52px`), bottom navigation bar (`56px`, touch targets `>= 44px`), compact mini-player.
- **Full-focus Reader (`active_route == 7`):** Replaces app shell chrome with minimal reader header, collapsible TOC and Typography panels, centered text column, and thin bottom progress bar.

## Data Structs (`apps/audionia-desktop/ui/types.slint`)

- `UiWorkItem`
- `UiAuthorItem`
- `UiSeriesItem`
- `UiLibraryRootItem`
- `UiEditionItem`
- `UiBookmarkItem`
- `UiChapterItem`
- `UiTextBlockItem`

## Reusable Component Map (`apps/audionia-desktop/ui/components/`)

- `common.slint`: `AudioniaButton`, `SearchField`, `FilterChip`, `ProgressBar`, `SettingsRow`, `EmptyState`, `LoadingState`, `ModalDialog`.
- `book_card.slint`: `BookCard` (2:3 cover frame, title, author, Ebook/Audio/Synced tags, separate reading/listening bars), `BookListRow`.
- `author_series_cards.slint`: `AuthorCard`, `SeriesCard`.
- `navigation.slint`: `DesktopNavRail`, `MobileTopBar`, `MobileBottomNav`.
- `mini_player.slint`: `MiniPlayerBar`, `ExpandedPlayerOverlay`.

## Screen Map (All 9 Screens)

| Route / Overlay | File | Purpose |
|---|---|---|
| `0` Home | `views/home_view.slint` | Continue reading, Continue listening, Recently added, Favorites, honest empty state |
| `1` Library | `views/library_view.slint` | Grid/List toggle, Search, Format filter (All/Ebooks/Audiobooks/Synced), Sort, Empty/Loading/Error states |
| `2` Authors | `views/authors_view.slint` | Authors list and selected author detail pane |
| `3` Series | `views/series_view.slint` | Series list and reading order list |
| `4` Favorites | `views/favorites_view.slint` | Favorited works shelf |
| `5` Settings | `views/settings_view.slint` | Theme (System/Light/Dark), Motion (System/Normal/Reduced), Library folders add/remove, Reader/Audio/Sync defaults, local storage path, About |
| `6` Book Detail | `views/book_detail_view.slint` | Cover, metadata, available editions, separate Reading & Listening progress bars, Read/Listen/Sync buttons, Bookmarks |
| `7` Reader | `views/reader_view.slint` | Full-focus reading view, Light/Dark/Sepia theme popover, font size, line height, column width, TOC panel, search bar, Bookmark, Switch to Listen |
| Overlay | `components/mini_player.slint` | Expandable full Audiobook Player (cover, title, author, chapter, play/pause, -15s, +30s, prev/next chapter, seek bar, speed 0.5x..3.0x, sleep timer, Read button) |

## Synchronized Text Presentation (Stage 7)

- Calm, restrained sentence highlight (`Theme.reader_highlight`) tied to audio playback.
- Automatic scrolling toggle (`sync.auto_scroll_while_listening`) so users can inspect earlier/later passages without the viewport snapping back unexpectedly.
- Clear, honest indicators when sync confidence is medium or low.
