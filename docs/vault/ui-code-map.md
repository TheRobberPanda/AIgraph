---
title: UI code map (ui/)
tags: [aigraph, ui, map]
---

# UI code map — `ui/`

One line per module. The "Was" column names the React file it replaced, where the module doc says so.
Read the module's `//!` comment for why it is the way it is. Find a symbol with Grep first.

## Root

- `ui/src/lib.rs` — WASM exports: `mountApp` (the whole interface) and `mountCredits`.
- `ui/src/app.rs` — the window's root and its three layouts. Was `App.tsx`.
- `ui/src/tauri.rs` — the one door to the backend: `invoke`, `call`, `listen`, `listen_scoped`, dialogs,
  `open_path`. See [[tauri-contract]].
- `ui/src/local.rs` — browser glue: cleanup, closures, DOM listeners, storage, timers, `Bus`.
- `ui/src/format.rs` — dates, money, names. Was `lib/format.ts`.
- `ui/src/icons.rs` — **generated** icon set. Was `Icons.tsx`. Do not hand-edit casually.
- `ui/src/credits.rs` — OpenRouter credits (the display is `components/credits.rs`).

## App shell (`ui/src/app/`)

- `app/shell.rs` — the window's state and loops. Was the top of `App.tsx`. `mode` (a `ChatMode`) is what the composer
  does; `auto_note` and `context*` are the open-note-as-context state. Where-you-are helpers sit together:
  `show_notes`, `show_chat` and `show_note(id)` (open it in the editor and bring the editor up).
- `app/chat.rs` — the conversation pane, the composer, the Notes list beside it. Was `chatPane`.
  `ChatNotes` is the chip above the composer naming the notes the chat is grounded in (`chat_notes`); it names the
  note attached for the person because it is open first, with a small "open note" label (`Shell::auto_note`).
  `folder_banner` is "This note goes in …" with its Change: it no longer sits above the composer but is
  the footer `places::note_list` hands to every Notes list. The composer's **mode pill** (`ModeMenu`,
  `Shell::mode`) decides what Send and Enter (`submit`) do: Chat and Ask say the draft (`Shell::send`; Ask only with
  a note open, and records the mode), Edit goes to `send_edit`, which asks `components::notes::instruct_note` to
  change the open note; see [[notes-subsystem]] "Modes". The conversation's head (`live_head`, `resumed_head`)
  carries New and Make note as icons (`head_actions`). Past conversations are reached from the chat's own head,
  not from inside the pane (`places::chat_history`).
- `app/overlays.rs` — everything that opens over the window.
- `app/resume.rs` — the shell's half of Resume: `keep_window` records which places are open as they change,
  `pick_up` puts them back, picks the last conversation up and has the last words written out again.
- `app/places.rs` — the places (`Place`: Notes, NoteList, Chat, Outputs, Map, Ideas, Definitions, Archive, Trash)
  and what each draws (the Map is `MapPlace`: the Map ideas strip, `MapStrip`, above the map); `note_list` wires the Notes
  list to the shell; `note_callback` turns `show_note` into the callback the components take.
  There is no Ask place: the slug `ask` parses as Chat (and `Tab::from_slug("ask")` as the Chat tab), `make` as
  Outputs, so an old layout or a saved address still opens something sensible. `Shell::follow_open_note`
  (in `shell.rs`) keeps the chat's attached notes following the open note while the mode is Ask, by
  `shared/chat_context.rs`.
- `app/topbar.rs` — top bar, ribbon, status bar.
- `app/read_button.rs` — Map ideas (was Read, in the Notes list head): the button in the Map place's strip; shows
  progress, a click opens the waiting page, "Map ideas (3)" counts the folder's notes waiting to be mapped
  (`shared::notes::unread_count`). Drawn by `places::MapStrip` inside `places::MapPlace`, which wraps the map
  (`Graph`) for every layout (`app.rs` Simple page and `render_place`). Was `ReadButton`. The click opens the
  queue (`Shell::open_queue`), which first runs `map_notes` for the folder so the page lists what mapping put
  on the list; the queue's confirm (`overlays.rs`) runs it again before `extract_now`.
- `app/voice.rs` — call-mode toggle and read-aloud. Was `CallToggle`.

## Components (`ui/src/components/`)

Module per feature; `mod.rs` lists them. Grouped by what they are for.

Conversation and reading:
- `notes_list.rs` — the Notes list place (`Place::NoteList`): every note in the folder (a note made from a
  conversation wears the chat mark `nt-row-chat`). One ordering control, `FilterBubble` (a button in the head
  opening a speech bubble: Age newest/oldest/off, Ideas most/fewest/off, stacking, kept in local storage under
  `rail.sortRules`, unknown or removed rules ignored on load), the archive toggle, the filter-by-name box; one flat
  list (no Recently opened, Notes (n) or Likely repeated sections), and a deleted row waits 8 s behind a bar that
  drains (`DeletedNotice`, `.rail-deleted-bar`). One row menu for every note (`menu_items`, unfolds under the row as
  `RailMenu`: Rename first, Pin / Unpin and Tag (`TagPicker`, the eight built-in names, one a note), Open the
  transcript (greyed, with a reason, for a note with no conversation), Make note (a conversation row with no page),
  Set aside (hint "Archive"), Move to folder, Delete, repeat actions). Pinned notes lead the notes
  (`pinned_first`); a pinned row wears `nt-row-pin`, a tagged one `nt-tag` in its subtext. The conversations filed under a note are child rows under
  it (`Line::Conv`, `conv_row`, `conv_menu_items`), its newest `rail_convs_per_note` with a more/less line
  (`Line::More`, `more_row`); **above the notes**, the folding "Noteless conversations" (`Line::Loose`, `loose_row`,
  `rail.looseOpen`). `notes_list/drag.rs` (`Drag`, `DragLayer`) drags a conversation's row to another note or out, by
  pointer events. A conversation with no listed page is not a row of its own (`listed_rows`) except while the find box
  holds a query and it is filed under a note. Clicking a conversation picks it up in the chat and leaves the
  editor's page alone.
  See [[note-conversations]]. No category, rating, reading-state or
  "what is all this about?" UI is here any more, and the Read button is gone from the head (it is Map ideas, in the
  Map place). Was `conversations_rail.rs`, itself `ConversationsRail.tsx`. Each note row shows two lines of its note under
  the name (`rail-preview`, text from `shared::notes::row_preview`: `NoteSummary.preview` less what the name already
  said) and one subtext line (`rail-sub`, parts from `row_subtext_parts`: the date, then its word count, or for a
  conversation row the ideas found). The preview span is always drawn, empty or not, at a fixed height: the
  windowed list measures a note row once and every note row is that height. The optional `footer` prop is a row under
  the scrolling part, always in view (`rail-foot`); the shell passes the chat's folder banner ("This note goes in …").
- `deep.rs` — a conversation's file and an idea's file. Was `Deep.tsx`. `IdeaFile` wraps `IdeaFileBody` (the
  extracted idea's page) and `MainIdeaFile` (a main idea's page: claim, made by, rating, sparks, part of), and opens
  linked ideas in place with a Back trail. `ConversationFile` of a note's source session (`ConversationView.kind =
  "note"`) shows its log as the transcript it is, with an **Open the note** button in the head (`OPEN_NOTE`).
- `source.rs` — click-to-source (`SourceView.note_id` gives it the same **Open the note** button; unused by the
  window at present). Was `Source.tsx`.
- `queue.rs` — what is waiting to be read: **notes** (each row a note's source session, titled by the note;
  "Notes waiting to be mapped"); the moment reading is agreed to. Set-aside archives the note. Was `Queue.tsx`.
- `review.rs` — what the engine would not settle alone (Review). Was `Review.tsx`.
- `downloads.rs` — the list of everything being downloaded, each row with pause, resume and a two-click cancel.
  New (no React original). Opened from the top bar's downloads button; the list itself is `Shell::downloads`.
- `resolve.rs` — settling a contradiction. Was `Resolve.tsx`.
- `ideas.rs` — the ideas panel: **By note** (grouped by the note's log that first said the idea, subject filter,
  repeat nudges; `IdeasView::ByConversation`, i18n key `ideas_tree_by_conversation`, keep their old names) or
  Hierarchy, chosen by the switch in its head (`IdeasView`, remembered). The by-note view skips main ideas. A group
  that is a real conversation (ideas read before notes were mapped) still says "conversation": the wording is
  chosen by `SessionSummary::is_note_log`.
- `idea_tree.rs` — the Hierarchy view: `IdeaTree` (nested collapsible rows, selection bar, row menu), `ViewSwitch`,
  `IdeasView`. Rows are one height for `WindowedList`.
- `main_idea.rs` — the windows that make or change a main idea: `GatherSheet`, `SuggestSheet`, `IdeaPicker`,
  `EditClaimSheet`, and `attach` / `detach`.
- `fork_map.rs`, `fork_minimap.rs` — the forks of a conversation.
- `conv_rail.rs` — the conversations filed under notes: `use_conversations` / `use_conversations_by_note` keep the list
  current (the Notes list draws them as child rows itself). Logic and tests in `shared/note_convs.rs` (`by_note`,
  `noteless`, `behind_more`, and the `file_conversation` / `show_conversation_page` wrappers). See
  [[note-conversations]].
- `chat_history.rs` — `ChatHistory`: the "Conversations" button in the chat's head and its menu, a find box over
  the folder's conversations, newest first; a row picks one up.
- `graph.rs` — the map: canvas-2D force graph, hand-rolled simulation (no d3, no WebGL). Main ideas (kind `main`)
  and `holds` edges are drawn and laid out here; "Separate" mode picks ideas to gather (see [[ui-architecture]]).
  The simulation steps once per frame by the time that frame covers (`Sim::tick(k)`, 1.0 = 1/60 s), so a new
  force must scale with `k`.
- `session_menu.rs` — the actions a conversation has, wherever it is right-clicked.
- `category_picker.rs`, `category_manager.rs` — filing a conversation under one category; the categories table.
- `folders.rs` — folder picker, folder-mismatch question, moving conversations.
- `bin.rs` — trash and archive. Was `Trash.tsx` and `Archive.tsx`.
- `addenda.rs`, `no_ideas.rs`, `definitions.rs` — addenda, empty state, definitions.
  Definitions has the "Coin terms" button; a coined row (`origin == "coined"`) opens its first note, not a conversation.
- `coin_terms.rs` — "Terms from your notes": the model's proposals (`coin_terms`), kept (`accept_term`) or dismissed.
- `file_panel.rs` — a node's or row's file, opened beside it.

Import:
- `drop_import.rs` — drop anything on the window; progress shown in place. Was `DropImport.tsx`.
- `import_chat.rs` — bring in a conversation from elsewhere, previewed first. Was `ImportChat.tsx`.
- `import_batches.rs` — past imports as batches. Was `ImportBatches.tsx`.

Making and asking:
- `mode_menu.rs` — `ModeMenu`: the composer's mode pill and the small menu it opens above itself (Chat, Ask, Edit;
  number keys 1 to 3, Up/Down + Enter, Esc through the layer stack, an outside press). The keys are taken in the capture phase.
  (`ask_card.rs`, Ask mode's answer card, was deleted with Ask mode.)
- `books.rs` — the Outputs place: `Outputs` (the three rooms: the shelf, the composer `Make`, one output's page
  `OutputFile`, with Back to the shelf; right-click a book for Rename, Re-try, Archive, Delete) and `BookShelf` (the
  grid of books, "Create new" first).
- `notes.rs` — the editor `NoteEditor` (the Notes place; contenteditable page, the selection bar and the three-dot
  menu `SelectionMenu`, the Continue arrow, **Accept all changes** and the page-wide before/after flip in the head,
  the page's right-click menu (`context.rs`: spelling suggestions, accept/deny of one change, cut/copy/paste),
  paragraph ids in the live page (`ensure_pids`, `block_by_pid`), the model naming an unnamed note a
  minute after the last edit or after opening it (`Ed::schedule_title` / `name_note`, `TITLE_QUIET_MS`, the title
  field's placeholder follows `auto_title`; [[notes-subsystem]] "Automatic titles"), and the tracked-change menu
  `ChangeMenu` for pages that still hold one; `instruct_note` is how the chat's Edit mode puts yellow changes
  into the open note, live editor or stored body, via `apply_rewritten`) and `Notes`, the
  Simple layout's page that sets the list (passed in as children) beside it. Which note shows is `Shell::open_note`.
  A small muted line under the title says how much of the page is on the map (`nt-map-line`, from `Note.map_state`,
  read with the note and again on every `notes:changed`).
  Its submodules are in `ui/src/components/notes/` (they see `Ed`, the editor's shared handles, which is private
  to `notes.rs`):
  - `notes/decisions.rs` — `Decisions`: undo and redo (Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z) for accept and deny and for what the editor
    writes, the page and its originals before and after each. `decide` wraps a call; `snapshot` + `record` wrap a run
    that takes a while (Editor menu rewrite, Edit mode, History restore).
  - `notes/changes.rs` — `ChangeLayer`: per paragraph with the model's ink, accept and deny in the left margin and a
    before/after flip under it (`EditSpot`, `Ed::edits`, `Ed::before`); `accept_edit`, `deny_edit`, `accept_all`,
    `flip_all`; the ink's colour and diff pieces as html (`page_hue`, `pieces_html`); the removed-word markers
    (`mark_removed`, `decorate`, `decorate_all`); one change at a time (`changes_in`, `change_under`,
    `accept_one`, `deny_one`, `baseline`); a split paragraph (`split_block` cuts it, `Split`, `accept_split`,
    `deny_split`, `rejoin`: `accept_edit` and `deny_edit` send a member of a split group there). Pure parts are
    `shared/word_diff.rs` and `shared/polish.rs`.
  - `notes/context.rs` — the page's right-click menu (`at_click`, `ContextBox`): spelling rows (`spell_suggest`,
    `word_at`), accept / deny the change clicked on, cut / copy / paste (`insert_pasted` in `notes.rs`).
  - `notes/selbar.rs` — `SelectionBar` (bold, underline, highlight, three dots) and `Ed::highlight` (`<mark>` wrap and
    unwrap). The three dots open `SelectionMenu` in `notes.rs`; its two first questions come from
    `shared/note_questions.rs`, edited in Settings (`NoteQuestions`).
  - `notes/editor_menu.rs` — `EditorMenu`: the accent-filled toolbar button, its panel (`EditorPanel`: scope line,
    the ticks remembered as `editor-tasks`, the Reasoning order fold remembered as `editor-order-open`, Rewrite /
    progress and Stop), and the run (`start_rewrite`,
    `run_rewrite`, `wave_jobs`, `polish_one`, `apply_polished`): waves of one task each, one request in flight, each
    reply applied as it comes after the paragraph's `original` version is kept (once in a run). The Editor and Simplify windows (`EditorSheet`,
    `simplify_page`) are gone.
  - `notes/comments.rs` — `CommentLayer`: the editor's notes as an overlay beside the page (icon in the right gutter,
    notes opening under the paragraph and pushing the text down, Dismiss), plus the `<style>` rules keyed by
    paragraph id that make the room and mark a paragraph with a request out. `relayout` reads positions back.
  - `notes/history.rs` — `HistoryButton` (the plain toolbar button, `IconClock`, beside the Editor one) and the
    History `Sheet` it opens (`HistorySheet`, `CardView`, `VersionView`): a card per paragraph with versions, newest
    first, and "No longer on the page". `read_page`/`read` load the page's paragraphs (live editor after `Ed::flush`, else
    the stored body via `detached`) and `list_note_versions`; `restore` keeps what it replaces and what it puts in as
    `edited` rows, then replaces the paragraph with plain words (or appends a gone one) and saves, on the live editor
    or the stored body. Logic is in `shared/history.rs`.
- `make.rs` — make something out of a folder: the composer behind the Outputs place's "Create new" book, with a Back
  control to the shelf and an optional output to ask again (Re-try). Was `Make.tsx`.
- `outputs.rs` — one output's page (`OutputFile`) and the pieces the shelf and the composer share (`DocThumb`,
  `ExportFiles`). Was `Outputs.tsx`; its tile grid became `books.rs`.
- `book_writer.rs` — the book writer (beta). Was `BookWriter.tsx`.
- `prompt_helper.rs` — write a Make instruction by showing rather than describing.
- `preset_preview.rs` — the wording before it is sent.

Model, voice and runtime:
- `models.rs` — where the model comes from: this computer (`Source::Local`, the bundled model), a cloud API, a
  local server (`Source::Server`: LM Studio or Ollama, the button under Cloud API, autodetected while its tab is
  open), or an agent's CLI. Was `Models.tsx`.
- `route_picker.rs` — which OpenRouter provider serves the model. Was `RoutePicker.tsx`.
- `engine.rs` — the llama.cpp build the app runs. Was `Engine.tsx`.
- `runtime.rs` — how the embedded model is started. Was `Runtime.tsx`.
- `vitals.rs` — what the model is doing. Was `Vitals.tsx`.
- `wire_log.rs` — the debug log of what came back.
- `quick_tune.rs` — one question about how the AI is behaving. Was `QuickTune.tsx`.
- `mic.rs` — push-to-think dictation. Was `Mic.tsx`.
- `speak_into.rs` — a microphone inside one text box. Was `SpeakInto.tsx`.
- `call.rs` — call mode: the screen becomes a waveform. Was `Call.tsx`.

Helper and onboarding:
- `helper.rs` — Bubik, the helper at the top left. Was `Helper.tsx`.
- `first_run.rs` — the two questions before anything else. Was `FirstRun.tsx`.
- `classic_tour.rs` — the first start in Classic.
- `agents.rs` — connecting an outside agent over MCP; snippets with the real binary path. Was `Agents.tsx`.

Settings and system:
- `settings.rs` — settings sorted by the question you arrive with. Was `Settings.tsx`.
- `credits.rs` — OpenRouter credits.
- `crash_notice.rs` — the last run did not close cleanly: your work was saved (Okay, never again, Resume). Was
  `CrashNotice.tsx`.
- `resume.rs` — what Resume puts back: the record in local storage (`resume.window`, `resume.typed`,
  `resume.scroll`) of the places open, the last text typed in a page and each page's scroll, and the typewriter
  replay (`replay_all`: a CSS highlight hides the words not yet "written"; the document is never changed).
- `boundary.rs` — keeps one broken panel from taking the window down. Was `Boundary.tsx`.
- `markdown.rs` — renders model replies and recall hover cards. Was `Markdown.tsx`, `RecallHighlight.tsx`.
- `lists.rs` — context menu (`MenuItem` may carry a hover `tip` and an `off` reason that greys it), windowed list (rows
  of one or more *kinds*, each measured once: `kind=` and the pure `row_starts` / `rows_in_window`), folder glyph, bin
  sections. Was the list primitives.
- `kit.rs` — Sheet, Confirm, ArmedButton, Select, Hint, Tooltip, Notice. Was `Sheet.tsx`, `Confirm.tsx`,
  `ArmedButton.tsx`, `Select.tsx`, `Hint.tsx`, `Tooltip.tsx`, `Notice.tsx`.

## Shared (`ui/src/shared/`)

Data and logic, no drawing (except pure text helpers).

- `mod.rs` — module list.
- `chat.rs` — the conversation being had, providers that can answer it, filed conversations, and `record_chat_mode`.
- `ideas.rs` — ideas, the reading that finds them, what is known about a read. Also the hierarchy fields on `Idea`
  and the wrappers for main ideas (`create_main_idea`, `link_ideas`, `unlink_ideas`, `suggest_main_ideas`,
  `rate_ideas`, `rate_idea`, `MainProposal`).
- `hierarchy.rs` — the idea hierarchy as plain logic: `Forest`, `flatten` into `Line`s, the picker choices,
  selection toggling. Tested.
- `views.rs` — a conversation and an idea as read; pairs waiting on a person. Was `views.ts`.
- `live_read.rs` — what a read has found so far, pulled from a reply still being written.
- `graph.rs` — the map as the backend sends it (`GraphNode.quality`, kind `main`, edge kind `holds`).
- `minimap.rs` — the shape of a conversation's forks, laid out for drawing.
- `forks.rs` — branches of a conversation.
- `folders.rs` — folders; where conversations are filed.
- `categories.rs` — the category a conversation is filed under (one word saying what it is).
- `labels.rs` — colours for labels (tag, category).
- `settings.rs` — settings, runtime, providers, voices.
- `chat_mode.rs` — `ChatMode` (Chat, Ask, Edit): names, tips, number keys, stepping. Tested.
- `chat_context.rs` — the open note as Ask mode's context (`follow`: which ids to attach, with `Context` and `Why`).
  Plain logic, tested.
- `compose.rs` — Make's commands, outputs, the book writer, asking a folder (`ask_load`, `ask_send`, `ask_clear`).
- `document.rs` — a made document read the way its file will be written.
- `notes.rs` — note types and one wrapper per notes command; how the Notes list joins notes to conversations
  (`NoteRow`, `join_rows`), orders (`sort_rows`, `Metric`, then `pinned_first`), searches (a note's tag counts) and
  sections them, and leaves out conversations with no listed page (`listed_rows`, `NoteSummary.hidden`); `pin_note`,
  `tag_note`; AI paragraph html;
  `NOTES_CHANGED`, `NOTE_CHANGED`, `CHAT_NOTES_CHANGED` (the chat chip) and `OPEN_NOTE` (a panel asks the window
  to open a note). The map is made from notes: `NoteSummary.map_state`, `map_state_key` (the string key that says
  it, none for an empty note), and the wrappers `map_notes` / `map_note`. The model's help lives here too, as
  types, wrappers and pure logic: `TermProposal` → `note_titles`, `set_chat_notes` / `chat_notes` (there is no
  `Probe` or `note_probe` wrapper: nothing in the UI asks for a reading of the notes).
  `is_strong`, `quality_score` and `quality_tip` stay for the ideas' ratings (a note's rating has no UI: no
  `Metric::Quality`, no `rate_notes` wrapper). The Editor menu's commands are here too (`note_polish`, `add_note_version`, `list_note_versions`, `add_note_comment`,
  `list_note_comments`, `delete_note_comment`, with `Polished`, `NoteVersion`, `NoteComment`), `note_auto_title`,
  `unread_count` (the Map ideas button's number), and for the chat's Edit
  mode `note_instruct_para` (returns the paragraph as a `String`) and `PageBlock` (a block's words and whether it is `pending`). The wrappers for `note_edits`,
  `note_simplify` and `note_styles` and the style rows (`StyleHint`, `StyleRole`, `StyleRow`, `style_rows`) are gone.
- `helper.rs` — Bubik's data layer: what he knows, what an action does, how a reply is read. Prompt text in
  `prompts/self.txt`.
- `talks.rs` — every talk with Bubik, kept apart from real work.
- `imports.rs` — bringing conversations in from outside; each import is a batch. Was `import.ts`, `imports.ts`.
- `polish.rs` — the Editor menu's logic with no drawing in it: `Task`, `set_task` (one reasoning order at most) and
  how the ticks are remembered, `plan` (which paragraphs a run takes: `p` blocks of 3 words or more, inside the
  selection, with nothing pending), `selection_scope`, `neighbours`, `fix_pids` (paragraph ids, same rule as the
  backend's `assign_pids`), a split reply and a pending split (`reply_parts`, `same_words`, `part_starts`,
  `SplitMark`, `split_groups`, `in_split`), `Tally`/`Outcome` (`Outcome::merge`) for a run's notice, `wave_order`, `PID_ATTR`, `SPLIT_ATTR`. Tested.
- `history.rs` — the History window's logic: `group` (versions by paragraph, newest first, in page order, with the
  paragraphs that left the page set apart; which row is `current`), `plain` (a version's words), `unwrap_spans`,
  `restore_plan` (what a Restore keeps first and what it puts in), `Kind`, `Row`, `Card`, `History`. Tested.
- `notice.rs` — short warnings the app raises; intake notices. Was `notice.ts`, `intake.ts`.
- `recall.rs` — recall markers pulled out of a reply.
- `similarity.rs` — repeated thinking.
- `voice.rs` — speaking replies aloud; letting a reply open part of the app.
- `small.rs` — thin wrappers and browser-storage conveniences; `Definition` (with `origin` and `note_ids`).
- `downloads.rs` — wrappers and types for the downloads list (`list_downloads`, `pause_download`, `resume_download`,
  `cancel_download`, `DOWNLOADS_CHANGED`) and `is_cancelled`, which every caller of a download command uses to
  stay quiet about the person's own cancel.
- `escape.rs` — the Escape stack.
- `hooks.rs` — hook equivalents (remembered flags, drafts, undo, sliders).
- `i18n.rs` — `t`, `tv`, language detection. `i18n_table.rs` — **generated** strings table (EN/PL/ES).
- `prompts/` — `self.txt` (helper), `docs.txt`, `actions.txt`, `chat_suggest.txt`. Plain text.

## Entry in the web page

- `src/main.ts` (outside `ui/`) — imports the stylesheets, starts the WASM, calls `mountApp`.
- `src/dev-mock.ts` — browser-only stand-in backend.

## Tests in `ui/`

`graph.rs` (23), `hierarchy.rs` in shared (16), `models.rs` (6), `review.rs` (7), `notes.rs` in shared (38), `polish.rs` in shared (24), `history.rs` in shared (10), `small.rs` (1), `recall.rs` (7), `helper.rs`
(7), `voice.rs` (4), `markdown.rs` (3), `format.rs` (3), `forks.rs` (3), `similarity.rs` (3),
`notes_list.rs` (9), `lists.rs` (5), `note_convs.rs` in shared (7), `live_read.rs` (3), `downloads.rs` in shared (5), and a few more. Run `cargo test --manifest-path ui/Cargo.toml`.
