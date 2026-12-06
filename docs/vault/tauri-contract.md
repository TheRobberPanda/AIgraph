---
title: Tauri command and event contract
tags: [aigraph, contract, ipc]
---

# Tauri command and event contract

The only door between the interface (`ui/`) and the backend (`src-tauri/`). Changing a command
means changing both sides in one change ([[invariants]] #15).

## Registration

`src-tauri/src/lib.rs`, inside `tauri::generate_handler![ … ]` (around lines 98–276). A command that
is written in `commands.rs` but not listed there compiles and fails at runtime with "command not
found". The one command outside `commands.rs` is `mcp::mcp_info`.

## Arguments and returns

- Rust parameter names are snake_case. **JavaScript keys are camelCase** (Tauri's default), so
  `note_id` is sent as `noteId`. Example: `ui/src/shared/notes.rs` sends
  `json!({ "noteId": note_id })` for `get_note(note_id: i64)`.
- Arguments are passed as a JSON object. `State<'_, AppState>` and `AppHandle` are injected, never sent.
- Return types are `serde::Serialize`. Errors are `Result<T, String>`; the string is shown to the
  person, so keep it plain.
- The UI side deserialises with `#[derive(Deserialize)]` types kept beside the wrapper in
  `ui/src/shared/<domain>.rs`.

## The UI side of the wire (`ui/src/tauri.rs`)

- `invoke<T>(cmd, args)` — call with arguments.
- `call<T>(cmd)` — call without arguments.
- `listen<T>(event, handler)` and `listen_scoped` — subscribe to a backend event; `listen_scoped`
  unsubscribes when the component goes away ([[invariants]] #19).
- `pick_paths`, `pick_save` — native file dialogs (`tauri-plugin-dialog`). `open_path` — the
  system's handler for a file (`tauri-plugin-opener`). `err_text`, `to_js` — error and value helpers.
- Bound to the official `@tauri-apps/api` package through `wasm-bindgen` externs, not to Tauri internals.

## Events emitted by the backend

Grep for the name before relying on it; some names are passed through variables.

| Event | Payload (summary) | Emitted by / listened to by |
|---|---|---|
| `chat:token`, `chat:reasoning` | streamed fragment of the reply | `commands.rs` (a variable named `event`) / UI: grep `chat:token` |
| `extraction:progress` | progress snapshot: phase, counts, pending | `commands.rs` / read button, queue |
| `ideas:changed` | none | `commands.rs` (also from `accept_term`, `move_note`, `archive_note`, `delete_note`, `delete_session`, and the idea hierarchy: `create_main_idea`, `link_ideas`, `unlink_ideas`, `rate_idea`, and `rate_ideas` once at the end if any were rated) / UI: the ideas and definitions lists, the map |
| `session:archived` | the archived session | `lib.rs` idle ticker and `commands.rs` / UI (grep the name) |
| `session:annotation` | `{ title }`: the working title of the live conversation (no category) | `commands.rs` `annotate_live` / `app/shell.rs` |
| `settings:changed` | the settings | `commands.rs` |
| `model:changed` | selected kind, label, model | `commands.rs` |
| `notes:changed` | none | emitted by every command that changes a note or the note list: `create_note`, `save_note`, `rename_note`, `move_note`, `archive_note`, `delete_note`, `note_auto_title` (only when it wrote a title), `delete_session` (when it binned notes), `restore_trash_item`, `move_session`, `set_session_archived` (a conversation and its note move together), `pin_note`, `tag_note`, every filing, import and MCP add, `rate_note`, `rate_notes` (once, at the end, only if any were rated), `map_notes`, `map_note`, and the end of every read (`extract_session`, the queue drain: a note's wording and idea count move with it). UI constant `NOTES_CHANGED` in `ui/src/shared/notes.rs` |
| `speech:download`, `speech:ready` | download progress; model ready | `commands.rs` |
| `model:download`, `voice:download`, `server:download` | `{ what, received, total }` progress for one kind of download, each on its own channel | `commands.rs` / the picker, first run, settings: the bar beside the thing that asked |
| `downloads:changed` | the **whole** list of downloads as `[{ id, what, received, total, state, error }]`; `state` is `running`, `paused` or `failed`. Sent on every state change and at most every 250 ms for progress | `downloads.rs` through the notifier set in `lib.rs` setup / `Shell::downloads` (top-bar badge, `components/downloads.rs`). UI constant `DOWNLOADS_CHANGED` in `ui/src/shared/downloads.rs` |
| `dictation:phrase`, `dictation:speaking`, `dictation:error` | dictation state | UI: grep `dictation:phrase` |
| `intake:progress` | import progress | UI: grep `intake:progress` |

## Commands, grouped

The authoritative list is `generate_handler!` in `lib.rs`. Grouped here by domain so you know where
to look. Argument names are in the Rust signature in `commands.rs`.

- **Startup, runtime, models, keys:** `startup`, `use_no_model`, `select_provider`, `active_provider`,
  `active_models`, `choose_model`, `detect_local`, `test_model`, `trial_model`, `runtime_status`,
  `reset_runtime`, `install_llama_server`, `setup_cuda`, `embedded_status`, `set_engine_flavour`,
  `download_embedded_model`, `start_embedded`, `stop_embedded`, `search_models`, `model_files`,
  `download_model_file`, `list_downloads`, `pause_download`, `resume_download`, `cancel_download`,
  `openrouter_credits`, `openrouter_catalog`, `openrouter_endpoints`,
  `openrouter_measure`, `key_status`, `set_anthropic_key`, `clear_anthropic_key`,
  `set_openrouter_key`, `clear_openrouter_key`, `diagnostics`, `wire_log`, `close_app`,
  `startup_crash`, `recovered_session`.
- **Chat and conversations:** `send_message`, `transcript`, `stop_generation`, `end_session`, `record_chat_mode`,
  `session_idle`, `list_sessions`, `session_turns`, `conversation_view`, `source_view`,
  `file_conversation`, `show_conversation_page` (the rail; shapes below),
  `delete_session`, `delete_turn`, `rewind_conversation`, `continue_session`, `set_session_archived`,
  `rename_session`, `move_session`, `mark_session_opened`, `set_session_category`, `pending_sessions`,
  `archived_sessions`, `set_forks`, `live_forks`, `save_draft`, `load_draft`, `answer_turn`,
  `save_text`, `save_document`.
- **Reading and extraction:** `extract_session`, `extract_now`, `reextract_session`, `reextract_all`,
  `extraction_progress`, `extraction_trouble`, `stop_digest`, `engine_sweep`.
- **Idea hierarchy (main ideas over the ideas that sparked them):** `create_main_idea`, `link_ideas`,
  `unlink_ideas`, `suggest_main_ideas`, `rate_ideas`, `rate_idea`. Shapes below.
- **Ideas, map, review:** `ideas`, `archived_ideas`, `idea_view`, `idea_threads`, `graph`,
  `rename_idea`, `edit_idea`, `amend_idea`, `delete_idea`, `revert_revision`, `resolve_relation`,
  `unresolve_relation`, `explain_contradiction`, `deepen_contradiction`, `list_review`, `decide_review`,
  `list_merges`, `undo_merge`, `definitions`, `remove_definition`, `set_definition_archived`,
  `archived_definitions`, `edit_definition`.
- **Folders and categories:** `folders`, `create_folder`, `rename_folder`, `delete_folder`,
  `merge_folders`, `folder_merges`, `unmerge_folders`, `current_folder`, `set_current_folder`,
  `foreign_recall_folders`, `category_kinds`, `set_category_meta`, `rename_category`,
  `delete_category`, `reset_default_categories`, `suggest_category_meta`, `rename_tag`.
- **Notes:** `list_notes`, `get_note`, `create_note`, `save_note`, `rename_note`, `move_note`,
  `archive_note`, `delete_note`, `pin_note`, `tag_note`, `map_notes`, `map_note`, `note_ai`, `note_suggest_prompts` ([[notes-subsystem]]).
  **Naming a note:** `note_auto_title(noteId) -> string | null` (null: not asked, nothing usable; emits `notes:changed`
  when it writes a title; wrapper `note_auto_title` in `ui/src/shared/notes.rs`).
  **The Editor menu:** `note_polish`, `add_note_version`, `list_note_versions`, `add_note_comment`,
  `list_note_comments`, `delete_note_comment`.
  **Spelling:** `spell_suggest(word) -> string[] | null` (`spell.rs`, not `commands.rs`; no state, no event).
  `null`: spelt correctly, or cannot be checked (not Windows, no dictionary, over 64 characters, holds a digit).
  A list (at most 5, may be empty): misspelt by every dictionary there is (app language, user's locale, en-US).
  Wrapper `spell_suggest` in `ui/src/shared/notes.rs`; asked by the note page's right-click menu.
- **Reading the notebook (the model reads notes, the person decides):** `note_probe`, `note_styles`,
  `note_edits`, `note_simplify`, `note_instruct` (these are no longer called by the UI), `note_instruct_para`, `note_edit_other`, `rate_note`, `rate_notes`, `coin_terms`, `accept_term`. **Chat grounded in notes:** `set_chat_notes`,
  `chat_notes` ([[chat-pipeline]]), and `note_conversations` ([[note-conversations]]). Argument and return shapes below.
- **Make, Ask, book, helper:** (the `ask_*` commands have no caller now: the folder question, its card
  `ask_card.rs` and the Ask place were removed; the chat's Ask mode uses `send_message`) `compose_load`, `compose_selectable`, `compose_select`, `compose_clear`,
  `compose_send`, `compose_save_output`, `compose_revise_output`, `ask_load`, `ask_clear`, `ask_send`,
  `make_outputs`, `make_output`, `update_make_output`, `delete_make_output`,
  `set_make_output_archived`, `clear_output_thread`, `export_composed`, `export_book`, `book_project`,
  `book_save`, `book_outline`, `book_write_chapter`, `book_check`, `book_export`, `reset_presets`,
  `write_preset_prompt`, `helper_send`, `helper_warm`, `helper_suggest`.
- **Import, export, bin:** `preview_import`, `import_paths`, `scan_import`, `import_conversation`,
  `list_claude_imports`, `import_claude_conversation`, `list_obsidian_notes`, `import_obsidian_note`,
  `learn_document`, `export_everything`, `list_trash`, `restore_trash_item`, `purge_trash_item`,
  `empty_trash` ([[export-import-intake]]).
- **Voice and dictation:** `voice_status`, `voice_list`, `install_voice`, `speak`, `stop_speech`,
  `warm_voice`, `speech_model_status`, `download_speech_model`, `start_dictation`, `stop_dictation`,
  `dictation_active`.
- **Settings and folders on disk:** `get_settings`, `save_settings`, `transcripts_dir`,
  `set_transcripts_dir` ([[settings-secrets-data]]).

## Download commands, with their shapes

Every download the app makes goes through `stt::model::download`, so one list covers the speech model, the
voices, the model weights and the `llama-server` build ([[downloads]]).

| Command | Arguments | Returns | Emits |
|---|---|---|---|
| `list_downloads` | none | `Vec<Item { id, what, received, total, state, error }>`, oldest first | none |
| `pause_download` | `id: String` | `()` | `downloads:changed` |
| `resume_download` | `id: String` | `()` | `downloads:changed` |
| `cancel_download` | `id: String` | `()` | `downloads:changed` |

`id` is the path the finished file will have. An unknown or finished id is ignored, not an error. A cancelled
download makes the command that asked for the file return the error text `download cancelled`
(`downloads::CANCELLED`, matched by `shared::downloads::is_cancelled`); callers stay quiet about it.

## Notes commands, with their shapes

Rust parameter names; the wire key is the camelCase of each. Every error is a plain sentence meant to
be shown.

| Command | Arguments | Returns | Emits |
|---|---|---|---|
| `get_note` | `note_id: i64` | `Note`. A body with a block that has no paragraph id is given ids first and stored that way, silently (no `updated_at`, no event) | none |
| `save_note` | `note_id`, `title`, `body` | the note's `NoteSummary`. The body is sanitised and every block given a paragraph id of its own (`notes::assign_pids_from`: a block without one takes the id the block in the same place had before). A paragraph that held model text and now says something else is also kept as an `edited` version (debounced to one row a minute, at most 50 a paragraph; [[notes-subsystem]] "Version history"), in the same transaction | `notes:changed` |
| `note_polish` | `tasks: Vec<String>` (a non-empty subset of `"punctuation"`, `"simplify"`, `"repetition"`, `"inductive"`, `"deductive"`, `"split"`, `"notes"`; an unknown name is an error, and so is `"inductive"` with `"deductive"`), `paragraph: String` (3 words or more, at most 6,000 characters; the model is shown this), `before: String`, `after: String` (the paragraphs beside it, read-only context, cut to 300 characters) | `Polished { text: string, comment: string }`. `text` is the whole paragraph rewritten, or empty for "leave it"; with `"split"` ticked it may hold two or more paragraphs joined with `\n` (never otherwise); `comment` is the editor's note of at most 240 characters, or empty. A reply that fails `notes/polish.rs`'s checks is an error. Nothing is stored or applied | none |
| `add_note_version` | `note_id`, `pid: String` (a valid paragraph id), `kind: String` (`"original"`, `"ai"` or `"edited"`), `html: String` (the inside of the paragraph; cut to the body's subset) | the version's id; an error for a missing note, a bad id or kind | none; not an edit of the note |
| `list_note_versions` | `note_id` | `Vec<NoteVersion { id, pid, kind, html, created_at }>`, oldest first. Read by the editor (the latest `original` of each id) and by the History window (all of them) | none |
| `add_note_comment` | `note_id`, `pid`, `text` (needs a word; cut to 1,000 characters) | the comment's id | none; not an edit of the note |
| `list_note_comments` | `note_id` | `Vec<NoteComment { id, pid, text, created_at }>`, oldest first | none |
| `delete_note_comment` | `id: i64` | `()` (one already gone is fine) | none |
| `note_probe` | `note_ids: Vec<i64>` (1 to 12; more, or none that has text, is an error) | `Probe { thesis, conclusion, questions: [string] }` | none; not stored; no UI wrapper or caller (the reading panel was removed) |
| `note_styles` | `paragraphs: Vec<String>` (the plain text of the page's blocks in order; first 80 used) | `Vec<StyleHint { para: usize, block: "title"\|"heading"\|"quote"\|"text", italic: [string] }>`, in page order, possibly empty | none |
| `note_edits` | `paragraphs: Vec<String>` (as for `note_styles`) | `Vec<EditHint { para: usize, kind: "fix"\|"clear"\|"tighten"\|"polish", was: string, now: string }>`, in page order, possibly empty; every `was` is in its paragraph word for word | none |
| `note_simplify` | `para: usize` (the paragraph's place in the page), `paragraph: String` (its plain text; the model is shown this and nothing else) | `Vec<EditHint>`, every `kind` `"tighten"`, every `para` the one given, at most 6, in paragraph order, possibly empty (a paragraph under 8 words is not sent to the model); every `was` is in the paragraph word for word and every `now` is no longer than its `was` | none |
| `note_instruct_para` | `paragraph: String`, `place: usize` (its number among the page's blocks that have words, from 0, so that "the last line" can be found), `total: usize` (how many such blocks), `before`, `after: String` (the blocks beside it, cut to 240 characters each as context), `instruction: String` (as for `note_instruct`) | `String`: the whole paragraph as it should now read (one line), or `""` when it is to stay as it is. A paragraph over 1,400 characters is read in parts, one model request each, joined with spaces. A reply that is not the paragraph (no words, far shorter or longer, talk round it) is an error and the paragraph is left as it was | none |
| `note_instruct` | `paragraphs: Vec<String>` (as for `note_edits`), `instruction: String` (the writer's words from the chat's edit mode; empty, wordless or over 1,000 characters is an error) | `Vec<EditHint>`, every `kind` `"polish"`, at most 8 a paragraph and 80 a page, in page order, possibly empty; every `was` is in its paragraph word for word | none |
| `note_edit_other` | `kind: string`, `was: string` (the phrase as written, at most 280 characters), `now: string` (the change already proposed), `before: string`, `after: string` (the page round it) | one new replacement; an error when the model had nothing usable | none |
| `rate_note` | `note_id: i64` | the note's `NoteSummary` with `quality` and `quality_why` set | `notes:changed` |
| `rate_notes` | `folder: Option<i64>` (null is every folder) | how many were rated (at most 40 a call) | `notes:changed`, once, if any |
| `coin_terms` | `folder: Option<i64>` | `Vec<TermProposal { term, definition, note_ids: [i64], quotes: [string] }>`, at most 8; error if fewer than two notes have text | none; not stored |
| `accept_term` | `term`, `definition`, `note_ids: Vec<i64>`, `quote: Option<String>` (the UI passes the proposal's first quote) | `()`; error on an empty name or meaning, or a name already in use | `ideas:changed` |
| `map_notes` | `folder: Option<i64>` (null is every folder) | how many notes now wait to be read in that scope. Every note not set aside that has unmapped words has them appended to its hidden source session (made if missing) and recorded; calls no model | `notes:changed`, `ideas:changed` |
| `map_note` | `note_id: i64` | how many paragraphs were appended (0: nothing of the person's was unmapped, or the note is being read right now) | `notes:changed`, `ideas:changed` |
| `list_sessions` | `folder: Option<i64>`, `kinds: Option<String>` (`"chat"` default, `"note"`, `"all"`; anything else is an error) | `Vec<SessionSummary>`; the default is conversations only, a note's source session is never one | none |
| `set_chat_notes` | `note_ids: Vec<i64>` (empty detaches; more than 12 is an error; unknown ids ignored) | `()` | none |
| `chat_notes` | none | `Vec<NoteSummary>` of what is attached now, in order | none |
| `note_conversations` | none | `Vec<NoteConversation { note_id, session_id, title, turns, started_at, modes, page_hidden }>`: every conversation filed under a note ([[note-conversations]]), grouped by note, longest first; a note's own conversation is not among them; conversations set aside are left out. `modes` is the modes the conversation used, sorted ask, edit, chat (`["chat"]` for one filed before modes were kept); `page_hidden` is true while there is no listed page made of it (none, or a hidden one) | none |
| `send_message` | `text: String`, `note_id: Option<i64>` (the note open in the editor; kept only if this message starts a conversation, as its home) | `SentReply` ([[chat-pipeline]]) | the chat events |
| `end_session` | `reason: EndReason`, `keep_page: Option<bool>` (true only from Make note; absent is false: no page is made of the conversation) | `Option<Archived { session_id, reason, turn_count }>` (null: nothing to file) | `session:archived`, `notes:changed` |
| `pin_note` | `note_id: i64`, `pinned: bool` | `()` | `notes:changed` |
| `tag_note` | `note_id: i64`, `tag: String` (first word, lower case, 40 characters; empty takes it off) | `()` | `notes:changed` |
| `file_conversation` | `session_id: i64`, `note_id: Option<i64>` (null: under no note) | `()`; replaces whatever it was filed under; a missing note or the conversation's own page is an error and nothing changes | `notes:changed` |
| `show_conversation_page` | `session_id: i64` | the note's id: its page, made if missing and listed again; an error for a conversation that gets no page | `notes:changed` |
| `record_chat_mode` | `mode: String` (`"ask"`: a message sent about the open note; or `"edit"`: an instruction given for it; `"chat"` and anything else is an error: chat is implied by there being turns) | `()` | none. Remembered in `AppState.chat_modes` until the conversation is filed (`end_session_inner` writes `session_modes`), cleared when it is filed or another is picked up, seeded from the stored rows when a filed one is (`continue_session`) |

`list_sessions` and `archived_sessions` return `SessionSummary`, which gained `modes: Vec<String>` (the same list as
`NoteConversation.modes`, read in the one list query by a left join, never per row), and `kind: String` (`"chat"` or
`"note"`) and `note_id: Option<i64>` (the note a `"note"` session is the log of). `pending_sessions` returns the
**notes** waiting to be read, each as its source session titled by the note (a conversation is never queued);
`archived_sessions` stays conversations. `ConversationView` (from `conversation_view`) and `SourceView` (from
`source_view`) gained `kind`/`note_id` and `note_id`, so click-to-source can offer **Open the note**; a `graph`
conversation node carries `note_id` when it is a note's log. `NoteSummary` and `Note` gained `map_state`
(`"empty"`, `"none"`, `"slightly"`, `"partly"`, `"mostly"`, `"mapped"`). `NoteSummary` also has `hidden: bool` (a
conversation's page that was never asked for; only the rail's list leaves it out, [[note-conversations]]). `reextract_session` on a conversation is an
error ("Conversations are read through their notes now"); `rename_session`, `move_session`,
`set_session_archived`, `delete_session` on a note's source session are refused ("That is the record of a note's
words, not a conversation"). `extract_now` reads the queue, which is notes; the window runs `map_notes` first.

`EmbeddedStatus` (from `embedded_status`) gained `downloaded_contexts: Vec<u64>`: the context length each downloaded model was trained for, read from its GGUF header (`llm/embedded.rs` `trained_context`; empty where the file cannot be read). The Models tab limits the context slider to the largest of the model in use, and `Embedded::start` never passes `-c` above it (`fit_context`), whatever the saved setting says. `delete_session` on the conversation the chat is continuing (`AppState::continuing`) also releases the live conversation and emits `session:archived` (reason `done`, 0 turns), so the chat clears instead of carrying on into a trashed session.

`NoteSummary` gained `quality_why: String` (empty until rated). `Definition`, returned by
`definitions` and `archived_definitions`, gained `origin: String` (`"said"` or `"coined"`) and
`note_ids: Vec<i64>` (empty for `"said"`); for a coined one `session_id` is 0, `session_title` is
`""` and `started_at` is when it was accepted. `rate_note`, `rate_notes`, `note_styles`, `note_edits`, `note_simplify`, `note_instruct`, `note_instruct_para`, `note_edit_other`, `note_polish` and
`coin_terms` run with reasoning off; `note_probe` uses the setting. `Note.body` (from `get_note`) now carries
`data-pid` on its blocks; the UI sends it back as it is.

## Idea hierarchy commands, with their shapes

Rust parameter names; the wire key is the camelCase of each (`child_ids` is `childIds`, `parent_id`
is `parentId`). Errors are plain sentences. The invariant is [[invariants]] #25; the rules and the
hazard list are in [[store-and-schema]].

| Command | Arguments | Returns | Emits |
|---|---|---|---|
| `create_main_idea` | `title`, `claim`, `child_ids: Vec<i64>`, `folder: i64`, `made_by: String` | the new idea's id | `ideas:changed` |
| `link_ideas` | `parent_id`, `child_id` | `()` | `ideas:changed` |
| `unlink_ideas` | `parent_id`, `child_id` | `()` | `ideas:changed` |
| `suggest_main_ideas` | `folder: Option<i64>`, `hint: Option<String>`, `among: Option<Vec<i64>>` | `Vec<MainProposal { title, claim, child_ids, why }>`, at most 6, possibly empty; error if fewer than two ideas qualify; **nothing is stored** | none |
| `rate_ideas` | `folder: Option<i64>` (null is every folder) | how many were rated (at most 60 a call, 8 to a request) | `ideas:changed`, once, if any |
| `rate_idea` | `idea_id` | `()`; the idea's `quality` and `quality_why` are set (even if rated before) | `ideas:changed` |

- `create_main_idea`: `made_by` must be `"person"` (they wrote it) or `"model"` (the model proposed it
  and they accepted it), else an error. `title` and `claim` are trimmed and not empty; the title is at
  most 120 characters. At least one child, each an existing idea that is not archived (read or main);
  one named twice counts once. The tag is the most common among the children (ties: the first). A
  folder that is gone lands in Root. The links are drawn with the same `made_by`.
- `link_ideas` / `unlink_ideas`: the parent must be a main idea; an error for a self-link, for a missing
  or archived end, and for any link that would make a loop (the parent is already below the child).
  Linking twice and unlinking a link that is not there are no-ops. The UI's link is always `person`.
- `suggest_main_ideas`: `among` names the ideas to group. Without it, the **roots** of `folder`: ideas
  (read or main) that sit under no main idea, so a first call groups sparks into main ideas and a later
  one groups main ideas into higher ones. At most 150 are sent (higher rating first, an unrated one
  counts as middling, then newest), each as `id | title | claim` with the claim cut at 300 characters.
  A proposal names only ideas that were sent, at least two; one with the same ideas as an earlier one
  is dropped; a title is cut to 120 characters. The proposal is shown, and the person accepts it by
  calling `create_main_idea` with `made_by: "model"`.
- `rate_ideas` / `rate_idea` run with reasoning off. They write `ideas.quality` (0..1),
  `quality_why` (one short sentence) and `quality_rated_at`. `rate_ideas` takes non-archived ideas
  standing in the folder that are unrated or changed since (an edit, or a spark added or removed).

**Changed shapes.** `ideas` (the UI wrapper is `list_ideas`; the backend command is `ideas`) returns
`StoredIdea`, which gained `kind` (`"extracted"` or `"main"`), `made_by` (`"model"` or `"person"`),
`parents: [i64]`, `children: [i64]` (still-standing ones only), `quality: number | null` and
`quality_why: string`. It now also returns main ideas, with empty `evidence`; a main idea is listed
under the folder it is filed in (`folder` null lists all). `graph` nodes gained `quality: number |
null` (null for a conversation, a bridge and an idea not yet rated). A node of `kind: "main"` is drawn
for each main idea on the map (`idea_id` set, `label` its title, `weight` its sparks plus one,
`shared: false`), and a new edge kind `"holds"` runs from a spark's node (`i{id}`) to the main idea's
node, weight 1, drawn only when both ends are on the map. `edit_idea` works on a main idea (no quote to
match); `delete_idea` bins it with its links, and `restore_trash_item` brings the links back where
both ends stand and no loop would result. The bin lists a binned main idea as kind `idea` with detail
`main idea`. `amend_idea`, `resolve_relation` and the review commands never see one.

## Adding one

See [[change-recipes]] recipe 1. Short version: write the command, register it in `lib.rs`, add a
wrapper in `ui/src/shared/`, check both crates build, update this note.
