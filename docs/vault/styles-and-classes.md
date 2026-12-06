---
title: Styles and class names
tags: [aigraph, ui, css]
---

# Styles and class names

The stylesheets are plain CSS in `src/`, imported by `src/main.ts`. The Rust markup in `ui/` uses the
same class names. **Class names are the contract** between `ui/` and the stylesheets. Renaming a class in
Rust breaks the look silently ([[invariants]] #17).

## Files

| File | Scope | Notes |
|---|---|---|
| `src/styles.css` | The main sheet, about 7,300 lines | Grep it; never read it whole. Most of the app lives here |
| `src/styles/review.css` | Review, `rv-` prefix | |
| `src/styles/workbench.css` | The layout Make (the Outputs place's composer) uses, `wb-` prefix | It was shared with Ask until Ask became a mode of the chat |
| `src/styles/make.css` | Make and the Outputs shelf: `mk2-` prefix, and `shelf-*` (the shelf of books: `shelf`, `shelf-book`, `shelf-book-new`, `shelf-cover`, `shelf-spine`, `shelf-plus`, `shelf-caption`, `shelf-name`, `shelf-meta`, `shelf-rename`, `shelf-page`) plus `make-back`. Not `book-*`: the book writer owns those | |
| `src/styles/chat-modes.css` | The chat's box: `mode-pick`, `mode-btn`, `mode-caret`, `mode-menu`, `mode-item*` (the mode pill and its small menu: names only, descriptions on the hover), `ws-head`, `ws-head-name` (a side panel's head: name, then for the chat its history, then Expand), `chat-bar`, `chat-bar-name` (the same head where the chat has the middle), `chat-hist*` (the Conversations button and its menu; `chat-hist-bar` is the find box with the `chat-hist-new` + button beside it, "New conversation"), `nt-chat-chip-auto` (the "open note" label), and the `.composer[data-mode]` accent (Edit only; Ask looks like Chat) | Imported by `src/main.ts` after `conv-rail.css`. Markup: `components/mode_menu.rs`, `chat_history.rs`, `app/chat.rs`, `app/places.rs`, `app.rs`. The Ask card's `ask-card*` rules were deleted with it |
| `src/styles/hierarchy.css` | The idea hierarchy: the Ideas tab's Hierarchy view, the windows that make a main idea, a main idea's file, the map's Separate mode | `hy-` prefix. Imported by `src/main.ts` after `notes.css`; see the table below |
| `src/styles/downloads.css` | The downloads list (`components/downloads.rs`) and the top-bar button's badge anchor | `dl-` prefix. Imported by `src/main.ts` after `hierarchy.css`. Borrows `.pulling-bar` from `styles.css` and `.review-badge` for the count |
| `src/styles/notes.css` | The notebook (home screen): the editor, the list's notes marks, the windows the model's help opens | `nt-` prefix. Imported by `src/main.ts` after `styles.css`, so it can override a `rail-` rule; not listed in `AGENTS.md` ([[drift-log]]) |

**The Map place** (`styles.css`, beside `.digest-btn`): `map-place` (the column the strip and the map share, `flex: 1`)
and `map-strip` (the slim strip above the canvas that holds the Map ideas button, `.digest-btn`; it takes the pill
look `.rail-head .digest-btn` had). Markup: `ui/src/app/places.rs` `MapPlace` / `MapStrip`.

Dead rules from before the redesign remain in `styles.css` (`.make-*`). They are safe to delete
once a Grep over `ui/src` shows no use. The old Ask place's rules (`ask.css`, `.ask-*`) and the outputs
tile grid (`.outputs-grid`, `.output-tile*`) went with the Ask place and the shelf of books.

**Selected text** is themed by one global `::selection` rule in `styles.css`, just under the `body`
rules: a translucent mix of `--accent`, so it follows every theme and every accent choice. Light themes
(`light`, `paper`, and the unset theme under a light system preference) use a lighter mix. Do not add
per-component `::selection` rules; change the mix there.

## App icon

`src-tauri/icons/icon.ico` must list its **256px image first**. Tauri's codegen embeds
`entries()[0]` of the `.ico` as the window icon on Windows, so a small-first ICO (what most tools write)
gives the taskbar a 16px image scaled up and it looks blurred. The file carries 13 sizes, 16 to 256, for
Windows' 100–200% scaling. `32x32.png`, `128x128.png` and `256x256.png` are Lanczos downscales of the
512px `icon.png`, which is the master. Rebuild all of them together from the master.

## Class names the notes code owns (`notes.css`)

Markup that uses them: `ui/src/components/notes.rs` (and its `notes/editor_menu.rs`, `notes/comments.rs`, `notes/history.rs`), `notes_list.rs`, `coin_terms.rs`,
`definitions.rs`, `ui/src/app/chat.rs`.

| Classes | What they style |
|---|---|
| `nt-shell`, `nt-grid`, `nt-list-col`, `nt-pane`, `nt-solo`, `nt-compact`, `nt-empty*` | The page of the Simple layout and the editor's frame |
| `nt-ed-head`, `nt-title`, `nt-status`, `nt-chat-mark`, `nt-toolbar`, `nt-tool*`, `nt-scroll`, `nt-page`, `nt-doc` (and `.ai`) | The editor: head, toolbar, the page. **`.nt-doc .ai` is the model's ink and is `--gold` (yellow) by default**: pending AI text until the person accepts it. `.ai-1` to `.ai-5` are the other colours (`--ai-N`, set on `.nt-page`, mixed with `--fg`); these class names are stored in note bodies and read by the backend sanitiser: never rename one. `.nt-doc u` and `.nt-doc mark` are the writer's underline and highlight (also stored). `.nt-doc p[data-li]` is a list item (an attribute, also stored): a bullet in its left padding, items close together, the last one carrying the space after the list. `.nt-doc .nt-del` is an empty marker that draws removed words red and struck through from `data-del` (not stored). `.nt-scroll` hides sideways overflow and keeps a right margin for the notes' icons. `.ai-kept` (stored too) is accepted words of the model's: drawn as ordinary text unless `<html data-ai-tint>` (setting `ai_tint_kept`) tints it with a dimmed `--accent` |
| `nt-ctx`, `nt-ctx-group` (`.nt-ctx-spell`, `.nt-ctx-change`, `.nt-ctx-row`), `nt-ctx-item`, `nt-ctx-btn`; `nt-chg-btn` inside it | The note page's own right-click menu (`notes/context.rs`), portalled to the body, z-index 120: spelling rows, the check and cross for one change (larger, gold), cut / copy / paste. A line between groups |
| `nt-editor-btn` (on `nt-tool`), `nt-edmenu-wrap`, `nt-edmenu` (on `nt-menu`), `nt-edmenu-head`, `nt-edmenu-title`, `nt-edmenu-scope`, `nt-edmenu-list`, `nt-edmenu-item`, `nt-edmenu-text`, `nt-edmenu-name`, `nt-edmenu-hint`, `nt-edmenu-order`, `nt-edmenu-sub`, `nt-edmenu-foot`, `nt-edmenu-progress`, `nt-edmenu-go` | The Editor menu: the toolbar's one accent-filled button (`--accent`, `--on-accent`), and its panel. The panel is `position: fixed`, placed and given its `max-height` by `editor_menu.rs` `panel_style`; `.nt-edmenu-list` is what scrolls. `.nt-edmenu-order` is the Reasoning order disclosure (its chevron turns with `aria-expanded`), `.nt-edmenu-sub` the two rows under it |
| `[data-split]` (an attribute, not a class; stored in note bodies) | A paragraph split off another while the split is pending: a thin dashed `--accent` line above it (`.nt-doc > [data-split]::after`) |
| `nt-merge` (and `.nt-compare`) | Accept all changes, in the editor head: gold, because it takes the ink; `.nt-compare` is the accent-coloured before/after flip for the whole page beside it |
| `nt-chg-layer`, `nt-chg-side` (`.h0`-`.h5`), `nt-chg-btn` (`.yes`, `.no`), `nt-chg-flip` (`.h0`-`.h5`) | The buttons of the paragraphs the model wrote in and of pending splits (`notes/changes.rs`): an overlay in `.nt-page`; accept and deny in the left margin centred on the paragraph (or the whole split group), the before/after flip under it (never for a split). `.hN` sets `--chg` to the edit's ink colour. The before view is a `<style>` rule per `data-pid`, not a class |
| `nt-selbar`, `nt-selbar-btn` (`.on`), `nt-selbar-sep` | The bar over a selection: bold, underline, highlight, three dots (`notes/selbar.rs`) |
| `nt-menu-context`, `nt-menu-context-text`, `nt-menu-x` | The accent box in the three-dots panel that holds the selected words, and its close × |
| `rail-deleted`, `rail-deleted-bar`, `rail-restore` | A row just deleted, held in place with Restore; the bar behind it drains over the 8 s hold (`@keyframes rail-drain`) |
| `note-questions` | Settings: the two inputs for the selection menu's first two questions |
| `nt-hist` (on `sheet nt-sheet`), `nt-hist-body`, `nt-hist-card`, `nt-hist-now` (`.blank`), `nt-hist-list`, `nt-hist-row` (`.k-original`, `.k-ai`, `.k-edited`, `.current`), `nt-hist-meta`, `nt-hist-kind`, `nt-hist-time`, `nt-hist-tag`, `nt-hist-restore` (on `btn`), `nt-hist-text` (`.clipped`), `nt-hist-more`, `nt-hist-gone` | The History window (`notes/history.rs`). The toolbar button is a plain `nt-tool`, not the accent-filled `nt-editor-btn`. A `k-ai` row's words are `--gold`, as on the page; `.k-original` and `.k-ai` set the left rule's colour; the clamp on `nt-hist-now` (2 lines) and `nt-hist-text.clipped` (3 lines) is CSS only |
| `nt-cmt-layer`, `nt-cmt-icon` (`.open`), `nt-cmt-panel`, `nt-cmt-note`, `nt-cmt-label`, `nt-cmt-text`, `nt-cmt-dismiss` | The editor's notes (`notes/comments.rs`): an overlay in `.nt-page` beside `.nt-doc` (pointer-events off, back on for the icons and panels). The room an open note takes under its paragraph, and the busy look of a paragraph with a request out (`@keyframes nt-working`), are `<style>` rules generated per `data-pid`, not classes |
| `chg-fix`, `chg-clear`, `chg-tighten`, `chg-polish`, `nt-kind`, `nt-change-menu`, `nt-change-head`, `nt-change-was` | The old tracked changes, drawn for a page that still holds one. The `chg-KIND` classes are stored in note bodies and read by the backend sanitiser (`edits::Kind::class`): never rename one. They set `--chg`; `.nt-doc span[data-was]` draws the tint and underline from it, `.nt-kind` is the chip. No yellow: `--gold` is the model's ink |
| `nt-continue` (`.busy`), `nt-menu*`, `nt-chip*` | The Continue arrow (a 22px round button just after the last word of a paragraph) and the floating selection panel |
| `nt-row-chat`, `nt-row-btn` | The Notes list: the chat mark (on a note made from a conversation, and on a conversation's child row) and the second button on a row in the Chat tab. `notes.css` also lets `.rail-head` wrap. Removed with ratings and the head's two buttons: `nt-list-tools`, `rail-strong`, `nt-quality` |
| `nt-sheet` (on `Sheet`), `nt-sheet-body`, `nt-sheet-foot`, `nt-sheet-note`, `nt-wait`, `nt-hint` | The small windows (Terms, History): content-height, not the fixed sheet height. Deleted: the Reading sheet's classes (`nt-read*`, `nt-questions`, `nt-question*`) and the editor head's `nt-head-btn` with the reading panel; the Styles sheet's classes (`nt-styles-list`, `nt-style-*`, `nt-role`, `nt-italic`) and `nt-edit-*` with the Editor window |
| `nt-term*` | One proposal in the Terms sheet |
| `nt-from-notes` | The "from notes" mark on a coined definition |
| `nt-chat-line`, `nt-chat-chip`, `nt-chat-chip-text`, `nt-chat-chip-x` | The chip above the chat composer |
| `composer-mode` (`.busy`), `rail-foot` | The line above the box in Edit mode, and in Ask mode when no note is open (the box is tinted by `.composer[data-mode]`, in `chat-modes.css`; the old Edit note switch `composer-edit` is gone, see `mode-*` there); the Notes list's footer row, where `.folder-banner` now sits (`styles.css`) |
| `nt-chat-chip-auto` (in `chat-modes.css`) | The "open note" label on the chip above the box, for the note attached because it is open |

## Class names the conversations code owns (`conv-rail.css`)

Markup that uses them: `ui/src/components/notes_list.rs` (the child rows) and `conv_rail.rs` (the chat's minirail).
Imported by `src/main.ts` after `notes.css`.

| Classes | What they style |
|---|---|
| `rail-child` (`.end`, `.last`), `has-kids` (on a note's `.rail-item`), `rail-conv-row` | A conversation's own row under its note in the Notes list: indented, one line, shorter than a note's row (the windowed list measures each kind of line apart). `.has-kids` and `.rail-child` draw no rule; the rule goes under the `.end` row. Removed with the old three-line list: `rail-convs`, `rail-conv`, `rail-conv-title`, `rail-conv-n`, `rail-conv-more` |
| `rail-more` (with `rail-child`), `rail-more-btn` | The quiet "more" / "less" line under a note's first conversations |
| `rail-loose` (`.shut`) | The row holding the head of the noteless conversations, at the top of the list; `.shut` while folded, when it draws the rule under itself |
| `rail-drop` | On every row of the group a dragged conversation would land on |
| `rail-drag` | The dragged conversation's name at the pointer, portalled to `body`; while it exists `body:has(.rail-drag)` stops text selection and shows the grabbing cursor |
| `nt-row-pin`, `nt-tag` (`.on`), `rail-tags` (in `notes.css`) | A pinned note's mark; the tag chip in a row's subtext; the row of eight chips the menu's Tag opens (`.on` is the note's) |
| `nt-doc.from-chat` (in `notes.css`) | Set by `notes.rs` on a page made of a conversation. It no longer changes a colour: `.ai` is `--gold` on every page |

## Class names the Notes list's head and menus own (`styles.css`)

Markup: `ui/src/components/notes_list.rs`, `lists.rs`, `definitions.rs`.

**Switched from the root:** `<html data-markers="off">` (setting `show_markers`) hides `nt-row-chat`, `nt-chat-mark`,
`rail-map`, `nt-map-line`, `reread-note` and `recent-note` (`notes.css`).

**After a sudden closure:** `src/styles/resume.css` holds `::highlight(resume-hidden)` (words the replay has not
written yet) and `resume-arrow` (where the writing ended, gone after a few seconds); `crash-notice-never` is the
reminder's tick box (`styles.css`). Markup: `components/resume.rs`, `crash_notice.rs`.

**The Models tab:** the four sources (`SOURCES` in `models.rs`) are half-width `source-tab` buttons in a two-column grid: this computer and the cloud, then MCP (`source-tab.source-mcp`, accent-coloured) under this computer and the local server under the cloud.

| Classes | What they style |
|---|---|
| `rail-filter`, `rail-filter-btn` (`.on`), `rail-filter-dot` | The head's one ordering control: the button at its right end, lit while open or while a rule is on, and the dot on its corner that says a rule is on |
| `rail-bubble`, `rail-bubble-group`, `rail-bubble-name`, `rail-bubble-opts`, `rail-sort-opt` (`.on`) | The speech bubble it opens: rounded, `z-index: 40`, anchored under the button, its tail a rotated `::before` square (the tail's `right` is worked from the button's width, so change them together). One group per rule; `rail-sort-opt` is a choice. Replaced `rail-sorts`, `rail-sort-open`, `rail-sort-slot`, `rail-sort-btn`, `rail-sort-current`, `rail-sort-name`, `rail-cat-dot`, `rail-cat-menu`, `rail-sort-empty`, `rail-find-cat` (the category filter went with them) |
| `rail-sub` (with `rail-meta`) | A note row's one line of subtext, its parts joined by dots (`row_subtext_parts`) |
| `rail-map` (`.none`, `.slightly`, `.partly`, `.mostly`, `.mapped`) | The last part of that line, a span after the dotted parts: how much of the note is on the map ("mapped out"…). `.none` ("not mapped out") is quieter, `.mapped` leans to the accent. `styles.css` |
| `nt-map-line` (`.none`…) | The editor's small muted line under the title, same words; `notes.css` |
| `open-note` | The **Open the note** button in a note's log (`ConversationFile` head, `source.rs`); no rule of its own, it is a `.btn` |
| `menu-btn` (`.off`), `context-item` (`.off`) | `.off` greys an action that cannot be used now; its hover hint says why (`MenuItem::off`). The row menu's folding arrow `rail-menu-collapse` was removed: Escape, a click elsewhere or a second right-click puts the words back |

**The conversation's head** (`styles.css`, `.chat-file*`; markup `ui/src/app/chat.rs`): `chat-file-actions` is the
pair of icon buttons right of the title (New, Make note), each an `icon-btn` made smaller and borderless until
hovered; `.icon-btn.busy` keeps Make note lit while it spins.

Removed with the category chips and mode pills: `chat-file-tag`, `mode-labels`, `mode-label`, `group-dot`.

Removed with the older tags: `conv-tag` rules, `.rail-row.imported`, `.import-note.compact` and the icon sizing on `.import-note`
(`.import-note` itself stays, for Bubik's talk mark), `rail-ideas.none`, `rail-continued`, `chat-subtags`.

## Class names the hierarchy code owns (`hierarchy.css`)

Markup that uses them: `ui/src/components/idea_tree.rs`, `main_idea.rs`, `deep.rs` (`MainIdeaFile`), `ideas.rs`
(the `hy-head` row), `graph.rs` (the toolbar row and the floating bar).

| Classes | What they style |
|---|---|
| `hy-head`, `hy-head-gap`, `hy-switch` (`button.on`) | The head of the Ideas tab: the "By note / Hierarchy" switch and, in the hierarchy, the two action buttons |
| `hy-list`, `hy-row` (`.main`, `.picked`, `.hy-section`) | The rows. **A row is one height and never wraps**: `WindowedList` measures the first one and does arithmetic with it. The heading is set apart by a border, not a margin, for the same reason. Depth is the inline `--hy-depth` |
| `hy-toggle`, `hy-check`, `hy-ring`, `hy-title` (`.muted`), `hy-star`, `hy-by` (`.you`), `hy-count`, `hy-also`, `hy-more`, `hy-none` | One row's parts. `hy-ring` is the gold ring that marks a main idea (also drawn on the map); `hy-star` is the gold star on a strongly rated idea; `hy-by` says who made a main idea; `hy-also` is "also under N". The chevron reuses `tree-toggle` and `tree-caret` from `styles.css` |
| `hy-bar`, `hy-bar-count` | The bar that floats at the foot of the list while ideas are ticked (sticky inside the pane that scrolls) |
| `hy-sheet` (on `Sheet`, with `nt-sheet`), `hy-label`, `hy-field`, `hy-gathers`, `hy-gather-list`, `hy-ask` | The small windows. `.sheet.hy-sheet` sets its width with `!important` because a sheet stacked over a file (`depth > 0`) sets an inline width |
| `hy-proposal`, `hy-prop-title`, `hy-prop-claim`, `hy-prop-gathers`, `hy-prop-why`, `hy-prop-btns` | A model's proposal: dashed and gold, because it is not a main idea until accepted |
| `hy-pick`, `hy-pick-btn` | The picker's list |
| `hy-file`, `hy-sec`, `hy-claim`, `hy-rating`, `hy-why`, `hy-rel`, `hy-link` | A main idea's own file |
| `hy-map-row`, `hy-map-bar` | The map: the row holding "Arrange" and "Separate", and the floating bar for the ideas picked |

## Rules

- **Copy class names from the existing markup.** A port copies the JSX structure and `className` values
  verbatim (`PORTING.md` rule 1). For new surfaces, reuse the names of the nearest existing surface.
- **Use existing CSS variables only** so every theme keeps working: `--accent`, `--muted`, `--gold`,
  `--mono`, and the surface and border variables. Grep `:root` in `styles.css` for the full set. Do not
  introduce hard-coded colours.
- Theme is a setting (`Theme`, default `Auto` in `settings.rs`); accent colour is the `accent` setting.
  Check a change in both light and dark.
- The page gets an `away` class on `<html>` while the window is in the background (`src/main.ts`).
  Decorative animation rules should respect it.
- Where a rule lives: put it beside the surface it styles. Surface-specific CSS goes in its own file if
  it is a redesigned surface (`review.css`, `make.css`, `notes.css`, `chat-modes.css`), otherwise in `styles.css`.

## Checking a style change

1. `npm run dev`, then open `http://localhost:1420` and look at the surface with the mock backend
   ([[ui-architecture]]).
2. Check the narrow window and the classic layout.
3. In a Tauri build, check that the class names you changed still match in Rust (`Grep` the name in `ui/src`).

## Read next

[[ui-architecture]] · [[change-recipes]] · [[build-test-release]]
