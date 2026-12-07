---
title: UI architecture (ui/)
tags: [aigraph, ui, leptos]
---

# UI architecture — the interface in Rust

The whole interface is Rust compiled to WASM with Leptos 0.8 (`csr`), drawn inside the Tauri webview.
It was React and TypeScript until November 2026. It was ported, not redesigned, in one commit
(`0243cc7`), under the contract in `ui/PORTING.md`. Three surfaces were redesigned after the port
(`bc7fe0d`, `58b63db`): Review, the shared workbench for Ask and Make, and the conversation marks
(`ConvTag`, since replaced by mode labels, which were removed in turn along with the category chips). Ask then stopped being a place and became a mode of the chat's box; Make became Outputs, a shelf of
books with the Make composer behind its first book ("Chat modes" and "Outputs" below). Notes became the home screen in `03fbdf1`; the
Conversations list was merged into the Notes list in
`0434bc8` (`Place::Conversations` is now `Place::NoteList`, `conversations_rail.rs` is `notes_list.rs`); the model's help
for notes (reading, styles, ratings, coined terms, chatting about notes) came after that; the list was later
reworked (ratings and categories out, the conversations about a note as child rows, one filter bubble). The idea hierarchy (main
ideas, the Ideas tab's Hierarchy view, the map's Separate mode) is described in its own section below.

## Layers

```
src/main.ts ──► wasm (ui/)  mountApp()                 ui/src/lib.rs
                  │
                  ├─ app.rs, app/*.rs                  shape of the window: layouts, panes, overlays
                  │     shell.rs  the state every pane shares
                  │
                  ├─ components/*.rs                   one module per surface (draws, reads shared)
                  │
                  ├─ shared/*.rs                       data: command wrappers, types, pure logic
                  │     │
                  │     └─ tauri.rs  invoke / call / listen (the only door to the backend)
                  │
                  └─ local.rs, format.rs, icons.rs     browser glue, dates/money, icons
```

Rules, from `AGENTS.md` and `PORTING.md`:

- Components draw. Data comes from `shared`. A component never calls `invoke` itself. If a wrapper is
  missing, add it to `shared` ([[change-recipes]] recipe 1).
- Logic with no drawing in it lives in `shared` and is tested there (`cargo test --manifest-path ui/Cargo.toml`).
- Anything that outlives its component is a bug ([[invariants]] #19).

## Mapping from React (for porting or reading history)

| React idiom | Leptos here |
|---|---|
| `useState` | `RwSignal::new(…)`; read `.get()`, write `.set()` |
| `useEffect` | `Effect::new(move |_| …)`; async work with `spawn_local` |
| `useMemo` | `Memo` |
| function props | `Callback<T>` |
| lists | `<For each key let:item>` |
| `{x && <Y/>}` | `<Show>` or `.then(|| view!{…})` |
| `d3-force` | hand-rolled simulation in `components/graph.rs`, same constants and tick order |

Each module's doc comment says `Was \`Foo.tsx\`.` The original is in git history:
`git show 58b63db:src/components/Review.tsx`. Pre-redesign originals are at `1f1db00`. Use that form
(`git show <commit>:src/…`) when a Rust module's behaviour is unclear.

## The shell (`app.rs`, `app/`)

- `app.rs` — the root. Three layouts (the bars each one wears and the places each puts on screen).
  `App` itself is only the shape; the state lives in `shell`.
- `app/shell.rs` — **what the window holds**. Three kinds of state, deliberately apart:
  - signals, for anything the screen draws;
  - `StoredValue`s, for what only a loop or timer reads (the reply as it arrives, which exchange is in
    flight, what was heard and not sent). Reading them must not redraw the window;
  - module state in `shared`, for anything that outlives a surface.
  The loops that keep the window in step with the backend also live here.
- `app/chat.rs` — the conversation pane, wherever it is shown (main area or a docked panel). Its state
  is in the shell, so moving it loses nothing. Every reactive closure clones the shell first.
- `app/overlays.rs` — everything that opens over the window: folder picker, queue, bins, call screen,
  sheets. One `{x && <Y/>}` per thing that can be open, gathered here.
- `app/places.rs` — the places the window can show (about nine; `Place::NoteList` has the slug `note-list`, and the old
  `conversations` still parses; `Place::Outputs` has the slug `outputs` and the old `make` still parses; the old `ask`
  parses as Chat, since Ask is a mode of the chat's box). A place's icon and name are properties of
  the place, so the three bars cannot disagree about what it is called.
- `app/topbar.rs` — the top bar, classic's ribbon, the status bar.
- `app/read_button.rs` — Map ideas (it was Read, in the Notes list head), in a slim strip above the map
  (`places::MapPlace` / `MapStrip`, drawn wherever the Map is: the Simple layout's page and every panel). Keeps its
  own copy of the progress, because that moves twice a second; held in shell state it redrew the whole window on
  every tick.
- `app/voice.rs` — call mode toggle and the read-aloud button.

## Components

Ported surfaces are listed in `ui/PORTING.md` and in [[ui-code-map]]. Reuse these, do not duplicate:

- `components/kit.rs` — `Sheet` (a file opens in one), `Confirm`, `ConfirmThrice`, `ArmedButton`
  (two-click), `Select`, `Hint`, `Mark`, `Section`, `Tooltip` (global, reads `data-tip`), `Notice`.
- `components/lists.rs` — `ContextMenu`, `MenuItem`, `WindowedList` (draws only rows you can see),
  `FolderMark`, `BinSection`, `Tick`.
- `components/markdown.rs` — `Markdown` (renders a model reply) and the recall hover card.
- `components/definitions.rs` — `Addenda`, `NoIdeas`. Conversations wear no tags: neither a category chip nor
  mode pills are drawn on them (a note may carry one, [[ui-code-map]]).
- `components/mode_menu.rs` — the chat's box: the mode pill and its small menu. `components/chat_history.rs` — the
  chat head's "Conversations" menu. `components/books.rs` — the Outputs shelf.
- `components/folders.rs` — folder picker and the folder-mismatch question.
- `components/deep.rs` — a conversation file and an idea file.
- `components/source.rs` — click-to-source: the conversation with the quote highlighted in place.
- `components/notes.rs`, `notes_list.rs`, `coin_terms.rs` — the notebook; see below.
- `components/idea_tree.rs`, `main_idea.rs` — the idea hierarchy; see "The idea hierarchy" below.

## Chat modes (the composer's pill)

The box does one of three things with what is sent, chosen from the pill in the composer bar (`ModeMenu`, a small
menu of three names whose descriptions are on the hover, with number keys 1 to 3; state `Shell::mode: RwSignal<ChatMode>`, logic and tests in
`shared/chat_mode.rs`). The default is Chat, the mode is not remembered across restarts, and it is kept while the
person moves between conversations.

| Mode | Send does | Is it a turn? |
|---|---|---|
| **Chat** | `Shell::send`: the conversation. Nothing is attached for the person, so the model has what they type (and recall, or notes attached by hand) | yes |
| **Ask** | `Shell::send` too, with the open note attached (below), and `record_chat_mode("ask")`. With no note open the hint row says so and Send is off | yes |
| **Edit** | `send_edit` in `app/chat.rs`: `components::notes::instruct_note` changes the open note, only the words that are new in the model's ink ([[notes-subsystem]]) | no |

An older **Ask** put a question to the folder and showed the answer in a card above the box
(`components/ask_card.rs`). That one was removed; today's Ask is the chat about the open note. The backend commands
`ask_load` / `ask_send` / `ask_clear` and the `ask:token` events remain with no caller. A question about a passage is
still asked from the selection menu in a note (the three dots).

Edit is not journaled, sent to the chat model or written in the transcript ([[invariants]] #1, #12). The window tells
the backend that an Ask or an Edit happened (`record_chat_mode`); it is stored, and no longer drawn
([[note-conversations]]).

**The open note is Ask's context, and only Ask's.** `Shell::follow_open_note` (installed once, in `shell.rs`) keeps
what is attached to the chat in step with `Shell::open_note` and `Shell::mode`, through the same `set_chat_notes` path
a person uses by hand, so the note rides on the latest message only ([[chat-pipeline]], [[invariants]] #1). In Chat
and Edit `look_at_context` hands `follow` no open note at all. The rules are `shared/chat_context.rs::follow`
(tested): in Ask the open note is attached and marked "auto" (`Shell::auto_note`; the chip says "open note"); it
follows the page, so the auto note goes when another opens, and goes when Ask is left; a note attached by hand is never
taken off; taking the auto note off keeps it off until a *different* note opens or Ask is picked again; past twelve
notes nothing is attached. Looks are taken one at a time (`sync_context`) and what this window sets itself is told
from what the person sets (`context_own`). Edit works on the open note without it being attached.

**The conversation's head** (`.chat-file`, `app/chat.rs`) is the title, then two icon buttons (`head_actions`: New
and Make note), then the date. Both the live and the picked-up conversation wear it once there is a turn; the
composer bar has neither button.

**Past conversations** are a menu in the head of whatever holds the chat (`places::chat_history`): between the
name and Expand of a side panel (`.ws-head`), or in the middle chat's own `.chat-bar`. There is no list down the
chat's side in any layout.

## Outputs (the shelf)

`Place::Outputs` (the Simple layout's `Tab::Outputs`) draws `components/books.rs` `Outputs`, which has three rooms: the
shelf (`BookShelf`, a grid of books, the first always the dashed "Create new"), the composer (`Make`, with a Back
button), and one output's page (`OutputFile`, with its own Back). A right-click on a book offers Rename, Re-try (which
opens the composer asking the same instruction again), Archive and Delete, as the tile grid it replaced did. The
top bar's making chip opens a finished output straight onto its page (`request_open_make_output`).

## Notes (the home screen)

Two places, not one: `Place::Notes` is the editor (`NoteEditor`) and `Place::NoteList` is the list
(`NotesList`). They share no signal of their own. **`Shell::open_note`** (an `RwSignal<Option<i64>>`) names the
note the editor shows; anything that lists notes sets it, and the editor sets it back to `None` when its note has
gone. The Simple layout has no side panels, so its Notes tab is the `Notes` wrapper in `notes.rs`: the list
(handed in as children) beside a `NoteEditor`. `Shell::show_notes()` brings the editor up in any layout;
`Shell::show_note(id)` sets `open_note` and does that; `Shell::show_chat()` is its counterpart for the chat.
Components outside `app/` never see `Shell`: it reaches them as callbacks built in `app/places.rs`
(`note_callback`, and `on_open_note` on the list).

A conversation has a note only if the person asked for one (Make note), or it is a document brought in; it then
has exactly one (`source_session_id`) ([[note-conversations]]). A conversation is filed under the note that was open
when it began and drawn as a child row under it, or in the folding "Noteless conversations" **at the top of the
list**; its row can be dragged between them (`components/notes_list/drag.rs`, pointer events: HTML drag-and-drop does
not work in the Tauri window on Windows). Clicking one picks it up in the chat and leaves the editor's note where it
is. Pinned notes lead the notes. Joining,
ordering, searching and sectioning are plain logic in `shared/notes.rs` (`NoteRow`, `join_rows`, `sort_rows`,
`find_rows`; `sections` still exists with its tests but the list no longer uses it). **The list is one flat list**: no
Recently opened, Notes or Likely repeated headings and no copies of a row (a repeat keeps its own mark on its row; the
"Assistant" talks with Bubik are still a folding section of their own, below). A deleted row stays in place for
`HOLD_MS` (8 s) as a notice with Restore, over a bar that drains across it (`.rail-deleted-bar`, a CSS animation as long
as the hold) so the time left to take it back is visible. The one ordering control is a button that opens a speech bubble (`FilterBubble`); its rules are
remembered in local storage (`rail.sortRules`).

The editor's page is a `contenteditable` that is never bound to a signal (the caret would be lost on every key):
it is read out when something changes and written in once, when a note opens. Saving is a debounce plus a flush
on leaving. Anything that must act on the page goes through `Ed` (`flush`, `touch`, `insert_ai`).

### The model's help for notes

All of it is shown for the writer to accept, or inserted as `<span class="ai">` ink; nothing is written over the
writer's words except what they ask for in the Editor menu or the chat's Edit mode, which stands as ink with the
writer's paragraph kept as a version they can put back ([[invariants]] #11). **Only the words that are new are ink**:
`shared/word_diff.rs` `word_diff` sets a rewrite against the paragraph it replaced, so the words that were there stay the
writer's plain text even when the model said the whole paragraph again. **Each edit has its own colour**: the ink's
class is `ai` (yellow) or `ai ai-N` (N 1-5, `AI_HUES` = 6 in `word_diff.rs` and in `src-tauri/src/notes/mod.rs`, which
keeps only those); `changes::page_hue` picks the one after the highest on the page. Command wrappers are in
`shared/notes.rs`, the Editor menu's pure logic in `shared/polish.rs`; the backend side is [[notes-subsystem]].

| Feature | Where it is wired | Commands |
|---|---|---|
| Editor menu: tick what to do, Rewrite, paragraph by paragraph in ink | `notes/editor_menu.rs` `EditorMenu`, the toolbar's one accent-filled button and its `EditorPanel`. A run (`run_rewrite`) is waves, one for each ticked task (`shared::polish::wave_order`), each a pass over the paragraphs `shared::polish::plan` picks (not one that held any of the model's ink before the run), **one `note_polish` request at a time** for one paragraph and one task; `apply_polished` keeps the original once per paragraph per run (`add_note_version`), then sets the block's content to the plain words of the reply with only the words new against that original in `span.ai` (`changes::pieces_html`), keeps that as an `ai` version and marks the removed words (`changes::decorate`). State is on `Ed` (`run`, `wave`, `stop`, `working`), so closing the note ends it | `note_polish`, `add_note_version`, `add_note_comment` |
| Accept / deny an edit, before/after | `notes/changes.rs` `ChangeLayer`: an overlay like the editor's notes. Per paragraph with ink (`Ed::edits`, `EditSpot`): accept (`accept_edit`: the ink becomes the writer's) and deny (`deny_edit`: the kept original goes back, or with none the ink and an emptied paragraph go), stacked in the left margin and centred on it; and under it a flip between the edit and the paragraph as it was (`Ed::before`, a `<style>` rule keyed by `data-pid` that hides `span.ai` and makes the removed words plain). The head has the same flip for the page next to Accept all changes (`flip_all`). The removed words are empty `span.nt-del[data-del]` markers drawn red and struck through by `::before`; the backend drops them on save, and `decorate_all` finds them again when a note opens from the kept originals | none (reads `Ed::originals`, loaded with `list_note_versions`) |
| The selection bar and its menu | `notes.rs` `capture_selection` → `SelectionBar` (`notes/selbar.rs`): selecting words shows a small bar (bold, underline, highlight, three dots) and asks nothing. Bold and underline are the browser's commands; highlight wraps text in `<mark>` (`toggle_highlight`; the backend keeps `u` and `mark`). The three dots open `SelectionMenu`: the words in an accent box with a close ×, the two questions (worded in Settings, `shared/note_questions.rs`, local storage `notes.defaultQuestions`; unchanged or empty is the built-in Ask / Reorganise action, reworded is a Custom prompt), the model's suggested prompts, and an input | `note_ai`, `note_suggest_prompts` |
| Continue | `notes.rs`: no button with a word on it. An arrow after the last word of the active paragraph (`end_of_words`, `Ed::reposition`, `continue_at`); its hover asks "How do I continue from here?" | `note_ai` |
| Right-click menu on the page | `notes/context.rs`: spelling suggestions, accept / deny the one change clicked on (`changes::accept_one`, `deny_one`), cut / copy / paste. Only inside `.nt-doc` | `spell_suggest`, `add_note_version` |
| Version history, Restore | `notes/history.rs` `HistoryButton` (plain toolbar button) and its `Sheet`. Reads `list_note_versions` and the page's paragraphs when it opens and after each restore; `restore` keeps what it replaces (`add_note_version` kind `edited`), then puts the version in as plain words on the live editor (`live_editor`, after `Ed::flush`, then `touch` + `flush`) or on a detached copy of the stored body (`save`). Grouping and the restore plan are `shared/history.rs` | `list_note_versions`, `add_note_version`, `get_note`, `save_note` |
| Editor notes | `notes/comments.rs` `CommentLayer`: an overlay beside `.nt-doc` with an icon per paragraph that has notes; open ones push the text below down by a `<style>` rule keyed by `data-pid`. Nothing is written into the page | `list_note_comments`, `delete_note_comment` |
| Undo / redo | `notes/decisions.rs`, a `keydown` listener on the document in `notes.rs`: Ctrl+Z and Ctrl+Y over accept and deny, the List button, the model's words put in (`insert_ai`) and whole runs (the Editor menu's rewrite, Edit mode, a History restore: `snapshot` + `record`), only while the page is as that step left it | `add_note_version` |
| Accept all changes | `notes.rs`: the head's button (`merge_changes` → `changes::accept_all`, shown while `Ed::ai_spans > 0`). Every accept turns `span.ai` into `span.ai-kept` (`accept_change`) | none |
| The chat's Edit mode | `notes.rs` `instruct_note` / `run_instructed` / `apply_rewritten`: one `note_instruct_para` request per paragraph that holds no yellow words (one at a time), each reply (the whole paragraph) applied as it comes: keeps the original, replaces the paragraph's words with `pieces_html(word_diff(read, reply))` (only the new words are `span.ai`, the rest plain text), then keeps the paragraph as an `ai` version and marks what went (`decorate`) | `note_instruct_para`, `add_note_version` |
| Tracked-change menu | `notes.rs` `ChangeMenu`, a `position: fixed` menu over a `span[data-was]` the pointer rests on (or that is clicked): Accept change (`accept_change`), Suggest other (`note_edit_other`, shares `Ed::busy`), Revert to original (`revert_change`). `Hovered` is its anchor; `change_turn` is the counter that lets a later hover or leave call off an earlier one | `note_edit_other` |
| "What am I describing?": thesis, direction, questions | **None in the UI.** The reading panel (`NoteReading`, `note_reading.rs`), the Notes list's "What is all this about?" button, `Shell::talk_about_notes` and `places::chat_callback` were all removed, with the `Probe` type, the `note_probe` wrapper, the `notes_reading_*` strings and the `nt-read*` rules. The backend command `note_probe` and `notes/reading.rs` stay, with no caller | `note_probe` (no caller) |
| Chatting about notes | In Ask mode the open note is attached by `Shell::follow_open_note`; notes can also be attached by hand through `set_chat_notes`. The chip above the composer, `app/chat.rs` `ChatNotes`, reads `chat_notes` on mount, on `CHAT_NOTES_CHANGED` and when `rail_version` moves (a conversation was filed) | `set_chat_notes`, `chat_notes` |
| Ratings | **None in the UI.** The list's "Rate notes" button, the star, the rating sort and the editor head's chip were all removed; the backend commands `rate_note` / `rate_notes` and the `quality` fields stay ([[notes-subsystem]]). `STRONG_QUALITY`, `is_strong`, `quality_score` and `quality_tip` in `shared/notes.rs` remain, used by the ideas' ratings | `rate_note`, `rate_notes` (no caller) |
| Coined terms | Definitions page: "Coin terms" opens `coin_terms.rs` `CoinTerms`. A kept term (`accept_term`) is a `Definition` with `origin == "coined"`; its row opens its first note | `coin_terms`, `accept_term` |

Events: the backend sends `notes:changed` after ratings and `ideas:changed` when a term is coined. The one in-process
bus, `NOTE_CHANGED`, tells an open editor of a rename or a set-aside (`NoteChange::Renamed`, `Archived`).

## The idea hierarchy (Ideas tab, an idea's file, the map)

The owner thinks about many topics at once, and the ideas are pointers to larger ones. A **main idea** is the larger
idea some ideas point at; the ideas under it are its **sparks**. It runs upward: many branches merge into one, a main
idea can spark a higher main idea, and an idea can sit under several (a graph, not a strict tree). A main idea has no
quote and no evidence, only a claim, and is marked with who made it (`made_by`: "person", or "model" for a
proposal the person accepted). The backend side is [[store-and-schema]] and [[invariants]] #25; this is the UI.

Data shapes: `Idea` (`shared/ideas.rs`) carries `kind` ("extracted" | "main"), `made_by`, `parents`, `children`,
`quality`, `quality_why`, all `serde(default)` so an older shape still parses. `GraphNode.quality`, node kind
`"main"` and edge kind `"holds"` (source = the spark's node, target = its main idea) are in `shared/graph.rs`. The
command wrappers (`create_main_idea`, `link_ideas`, `unlink_ideas`, `suggest_main_ideas`, `rate_ideas`,
`rate_idea`) are in `shared/ideas.rs`; the backend sends `ideas:changed` after each, which every list and the map
already follow. Nothing in the UI invents a link: a refusal (a loop, an idea under itself) comes back as the
backend's error text and is shown with `warn`.

The structure as plain logic is `shared/hierarchy.rs` (tested there): `Forest` (links read from either end and
checked against the list), `flatten` (visible lines from the ideas and a `Folds` map; cycle-safe, depth cap
`MAX_DEPTH` = 12; a level reads strong first, then newest), `parent_choices` / `spark_choices` (what a picker may
offer, so a loop is never offered), `toggle_selected`, `refs_for` / `all_refs`. `IdeaRef { id, title }` names an
idea for the windows.

| Where | What |
|---|---|
| `components/ideas.rs` | The view switch in the head (`IdeasView`, remembered in local storage under `ideas.view`): **By note** (the existing view, `IdeasView::ByConversation`, now skipping `kind == "main"`; it keeps its own `ViewSwitch` row) and **Hierarchy** (`IdeaTree`). Opening a file from either uses the same `panel` sheet |
| `components/idea_tree.rs` | `IdeaTree`: nested collapsible rows in a `WindowedList` (fixed row height, so `.hy-row` must stay one line), a checkbox per row, a bottom bar for the selection ("Make a main idea…", "Suggest from these…", "Clear"), the head's "Suggest main ideas" and "Rate ideas", and the row menu (Detach from each parent, "Add under…", and for a main idea "Edit claim" and "Delete"). "Not yet gathered" is a folded heading over extracted ideas with no parent. `ViewSwitch` is drawn in the head of both views |
| `components/main_idea.rs` | `GatherSheet` (the person writes title and claim; `madeBy` "person"), `SuggestSheet` (proposals shown as dashed cards, nothing stored until "Make main idea", then `madeBy` "model"), `IdeaPicker` (a filtered list, for "Add under…" and "Add spark…"), `EditClaimSheet`, and `attach` / `detach`. All take `depth` to stack over a file. None adds an Escape handler (they sit in `Sheet`) |
| `components/deep.rs` | `IdeaFile` is a wrapper that opens other ideas in place (a trail, so Back walks the way you came before it closes). `IdeaFileBody` is the old extracted-idea page, untouched. A main idea is told apart by its file coming back with no evidence: only then is `list_ideas(None)` read, and if the idea is main, `MainIdeaFile` replaces the page (claim, made by, rating with reason, Sparks and Part of, each with Detach, "Add spark…", "Add under…", "Edit claim"). It follows `ideas:changed` |
| `components/graph.rs` | Nodes of kind `main` are larger (radius from `weight`), ringed in `--gold` (read into `Palette.gold`), and named all the time in bold (`Node.short`, a name cut once at build, so the draw loop allocates nothing). A strong rating (`quality >= 0.7`) is a small gold dot; hover adds the rating line. `holds` edges are thin gold lines with a small arrowhead (`arrow_points`). Layout: a `holds` link is short and stiff (`HOLDS_LINK`, `HOLDS_LINK_STRENGTH`), a main idea charges and collides harder (`MAIN_CHARGE_FACTOR`, `MAIN_COLLIDE`), a new main idea starts at its sparks' centroid (`seed_mains`), and under "Grouped by category" it joins the disc most sparks are in and its `holds` lines cross discs (`adopt_mains`). No other edge kind changed. **Separate** mode (the toolbar toggle beside Arrange): a click on an idea or main idea toggles a gold selection ring (`Map.selected`, by idea id, plus the ordered signal `Ui.selected`); the floating `hy-map-bar` offers "Make a main idea…", "Suggest from these…" and "Cancel". Leaving the mode or finishing an action clears the picks. With the mode off nothing about clicking changed |

Escape and lifetimes follow the usual rules ([[invariants]] #18, #19): the sheets are `Sheet`s, async blocks use
`try_set`, and the idea-file listener reads its memo with `try_get_untracked` because the event can arrive as the
file is being swapped.

## Shared layer (`ui/src/shared/`)

Command wrappers, the types the backend sends, pure logic. Modules: `chat`, `ideas`, `settings`, `folders`,
`forks`, `categories`, `labels`, `graph`, `views`, `compose`, `imports`, `notice`, `helper`, `talks`,
`notes`, `hierarchy`, `chat_mode`, `chat_context`, `recall`, `similarity`, `voice`, `i18n` (+ generated `i18n_table.rs`), `minimap`,
`live_read`, `document`, `escape`, `hooks`, `small`. Module list: `ui/src/shared/mod.rs`. Map of files:
[[ui-code-map]].

- `shared/escape.rs` — a stack of overlays that close on Escape, topmost first. `use_escape_layer`.
  A panel inside `Sheet` adds no Escape handler of its own.
- `shared/i18n.rs` — `t("key")` and `tv(key, vars)`. Languages: English, Polish and Spanish, in
  `i18n_table.rs` (`(key, English, Polish, Spanish)`). Missing translation falls back to English.
- `shared/notice.rs` — `notify`, `warn`: short warnings the app raises itself, including intake notices.
- `shared/hooks.rs` — what React hooks did: remembered flags, drafts, undo in a text box, sliders that
  ignore a passing scroll.
- `shared/small.rs` — thin wrappers and per-person conveniences in browser storage.

## Browser glue (`local.rs`, `tauri.rs`, `format.rs`)

- `local.rs` — `on_cleanup`, `cb` (non-`Send` closures; the webview is one thread), `listen_dom` and
  `listen_capture` (DOM listeners that remove themselves), `store` / `stored` / `unstore` (local storage),
  `sleep`, `within`, `frame` (animation frame), `now_ms`, `now_iso`, `fresh_id`, `Bus` (app-wide
  announcements).
- `tauri.rs` — `invoke`, `call`, `listen`, `listen_scoped`, `pick_paths`, `pick_save`, `open_path`. See
  [[tauri-contract]].
- `format.rs` — `long_date`, `short_date`, `time_only`, `date_time`, `when_ago`, `clock`, `grouped`,
  `dollars`, `pct`, `model_name`, `copy_text`. Dates and money are never formatted by hand.
- `icons.rs` — **generated** from an earlier icon set. Hand edits are deliberate; say so in the change.

## Errors and crashes

- `components/boundary.rs` — a panel-level boundary. One broken panel says what it was and offers a way
  back, so the composer and half-written text survive. Catches Leptos `Result` render errors; panics go to
  the shell.
- `console_error_panic_hook` is in the WASM build, so a panic names itself in the console.

## Performance habits

- Keep frequently-changing values out of the shell's signals. A signal that moves many times a second
  redraws everything that reads the shell.
- `WindowedList` for long lists; `Memo` for derived lists.
- `main.ts` toggles an `away` class on `<html>` when the window is in the background; CSS uses it to stop
  decorative loops ([[styles-and-classes]]).

## Dev without the desktop app

`npm run dev` serves the page at `http://localhost:1420`. `src/dev-mock.ts` answers the commands the ported
screens ask, with made-up data, so a screen can be looked at in a plain browser. Add a command to the mock
when a screen needs one. It is loaded only in dev and only outside Tauri.

## Read next

[[ui-code-map]] · [[styles-and-classes]] · [[tauri-contract]] · [[change-recipes]]
