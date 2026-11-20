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

- `app/shell.rs` — the window's state and loops. Was the top of `App.tsx`.
- `app/chat.rs` — the conversation pane, the composer, the folder banner, the rail beside it. Was `chatPane`.
- `app/overlays.rs` — everything that opens over the window.
- `app/places.rs` — the places and what each draws. Was the `PanelKind` half of `App.tsx`.
- `app/topbar.rs` — top bar, ribbon, status bar.
- `app/read_button.rs` — Read in the rail head; shows progress. Was `ReadButton`.
- `app/voice.rs` — call-mode toggle and read-aloud. Was `CallToggle`.

## Components (`ui/src/components/`)

Module per feature; `mod.rs` lists them. Grouped by what they are for.

Conversation and reading:
- `conversations_rail.rs` — the folder's conversations, beside the one being had. Was `ConversationsRail.tsx`.
- `deep.rs` — a conversation's file and an idea's file. Was `Deep.tsx`.
- `source.rs` — click-to-source. Was `Source.tsx`.
- `queue.rs` — what is waiting to be read; the moment reading is agreed to. Was `Queue.tsx`.
- `review.rs` — what the engine would not settle alone (Review). Was `Review.tsx`.
- `resolve.rs` — settling a contradiction. Was `Resolve.tsx`.
- `ideas.rs` — the ideas panel: grouped by first conversation, subject filter, repeat nudges.
- `fork_map.rs`, `fork_minimap.rs` — the forks of a conversation.
- `graph.rs` — the map: canvas-2D force graph, hand-rolled simulation (no d3, no WebGL).
- `session_menu.rs` — the actions a conversation has, wherever it is right-clicked.
- `category_picker.rs`, `category_manager.rs` — filing a conversation under one category; the categories table.
- `folders.rs` — folder picker, folder-mismatch question, moving conversations.
- `bin.rs` — trash and archive. Was `Trash.tsx` and `Archive.tsx`.
- `addenda.rs`, `no_ideas.rs`, `definitions.rs` — addenda, empty state, definitions, marks (`ConvTag`, `ImportNote`).
- `file_panel.rs` — a node's or row's file, opened beside it.

Import:
- `drop_import.rs` — drop anything on the window; progress shown in place. Was `DropImport.tsx`.
- `import_chat.rs` — bring in a conversation from elsewhere, previewed first. Was `ImportChat.tsx`.
- `import_batches.rs` — past imports as batches. Was `ImportBatches.tsx`.
- `import_note.rs` — "imported, not lived". Was `ImportNote.tsx`.

Making and asking:
- `notes.rs` — the notebook (home screen): list, contenteditable page, selection menu, Continue.
- `ask.rs` — ask a folder; the answer is read, not filed. Was `Ask.tsx`.
- `make.rs` — make something out of a folder. Was `Make.tsx`.
- `outputs.rs` — what a folder has been made into. Was `Outputs.tsx`.
- `book_writer.rs` — the book writer (beta). Was `BookWriter.tsx`.
- `prompt_helper.rs` — write a Make instruction by showing rather than describing.
- `preset_preview.rs` — the wording before it is sent.

Model, voice and runtime:
- `models.rs` — where the model comes from: this computer, a cloud API, or an agent's CLI. Was `Models.tsx`.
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
- `crash_notice.rs` — the last run did not close cleanly. Was `CrashNotice.tsx`.
- `boundary.rs` — keeps one broken panel from taking the window down. Was `Boundary.tsx`.
- `markdown.rs` — renders model replies and recall hover cards. Was `Markdown.tsx`, `RecallHighlight.tsx`.
- `lists.rs` — context menu, windowed list, folder glyph, bin sections. Was the list primitives.
- `kit.rs` — Sheet, Confirm, ArmedButton, Select, Hint, Tooltip, Notice. Was `Sheet.tsx`, `Confirm.tsx`,
  `ArmedButton.tsx`, `Select.tsx`, `Hint.tsx`, `Tooltip.tsx`, `Notice.tsx`.

## Shared (`ui/src/shared/`)

Data and logic, no drawing (except pure text helpers).

- `mod.rs` — module list.
- `chat.rs` — the conversation being had, providers that can answer it, filed conversations.
- `ideas.rs` — ideas, the reading that finds them, what is known about a read.
- `views.rs` — a conversation and an idea as read; pairs waiting on a person. Was `views.ts`.
- `live_read.rs` — what a read has found so far, pulled from a reply still being written.
- `graph.rs` — the map as the backend sends it.
- `minimap.rs` — the shape of a conversation's forks, laid out for drawing.
- `forks.rs` — branches of a conversation.
- `folders.rs` — folders; where conversations are filed.
- `categories.rs` — the category a conversation is filed under (one word saying what it is).
- `labels.rs` — colours for labels (tag, category).
- `settings.rs` — settings, runtime, providers, voices.
- `compose.rs` — Make's commands, outputs, the book writer, asking a folder.
- `document.rs` — a made document read the way its file will be written.
- `notes.rs` — note types, wrappers, `NOTES_CHANGED`, `LABEL_CHARS`, list label/filter, AI paragraph html.
- `helper.rs` — Bubik's data layer: what he knows, what an action does, how a reply is read. Prompt text in
  `prompts/self.txt`.
- `talks.rs` — every talk with Bubik, kept apart from real work.
- `imports.rs` — bringing conversations in from outside; each import is a batch. Was `import.ts`, `imports.ts`.
- `notice.rs` — short warnings the app raises; intake notices. Was `notice.ts`, `intake.ts`.
- `recall.rs` — recall markers pulled out of a reply.
- `similarity.rs` — repeated thinking.
- `voice.rs` — speaking replies aloud; letting a reply open part of the app.
- `small.rs` — thin wrappers and browser-storage conveniences.
- `escape.rs` — the Escape stack.
- `hooks.rs` — hook equivalents (remembered flags, drafts, undo, sliders).
- `i18n.rs` — `t`, `tv`, language detection. `i18n_table.rs` — **generated** strings table (EN/PL/ES).
- `prompts/` — `self.txt` (helper), `docs.txt`, `actions.txt`, `chat_suggest.txt`. Plain text.

## Entry in the web page

- `src/main.ts` (outside `ui/`) — imports the stylesheets, starts the WASM, calls `mountApp`.
- `src/dev-mock.ts` — browser-only stand-in backend.

## Tests in `ui/`

`graph.rs` (9), `models.rs` (6), `review.rs` (7), `notes.rs` in shared (12), `recall.rs` (7), `helper.rs`
(7), `voice.rs` (4), `markdown.rs` (3), `format.rs` (3), `forks.rs` (3), `similarity.rs` (3),
`conversations_rail.rs` (3), `live_read.rs` (3), and a few more. Run `cargo test --manifest-path ui/Cargo.toml`.
