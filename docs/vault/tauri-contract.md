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
| `ideas:changed` | none | `commands.rs` / UI (grep the name) |
| `session:archived` | the archived session | `lib.rs` idle ticker and `commands.rs` / UI (grep the name) |
| `session:annotation` | annotation for a session | `commands.rs` |
| `settings:changed` | the settings | `commands.rs` |
| `model:changed` | selected kind, label, model | `commands.rs` |
| `notes:changed` | none | defined in `ui/src/shared/notes.rs`; grep the backend before relying on it |
| `speech:download`, `speech:ready` | download progress; model ready | `commands.rs` |
| `dictation:phrase`, `dictation:speaking`, `dictation:error` | dictation state | UI: grep `dictation:phrase` |
| `intake:progress` | import progress | UI: grep `intake:progress` |

## Commands, grouped

The authoritative list is `generate_handler!` in `lib.rs`. Grouped here by domain so you know where
to look. Argument names are in the Rust signature in `commands.rs`.

- **Startup, runtime, models, keys:** `startup`, `use_no_model`, `select_provider`, `active_provider`,
  `active_models`, `choose_model`, `detect_local`, `test_model`, `trial_model`, `runtime_status`,
  `reset_runtime`, `install_llama_server`, `setup_cuda`, `embedded_status`, `set_engine_flavour`,
  `download_embedded_model`, `start_embedded`, `stop_embedded`, `search_models`, `model_files`,
  `download_model_file`, `openrouter_credits`, `openrouter_catalog`, `openrouter_endpoints`,
  `openrouter_measure`, `key_status`, `set_anthropic_key`, `clear_anthropic_key`,
  `set_openrouter_key`, `clear_openrouter_key`, `diagnostics`, `wire_log`, `close_app`,
  `startup_crash`, `recovered_session`.
- **Chat and conversations:** `send_message`, `transcript`, `stop_generation`, `end_session`,
  `session_idle`, `list_sessions`, `session_turns`, `conversation_view`, `source_view`,
  `delete_session`, `delete_turn`, `rewind_conversation`, `continue_session`, `set_session_archived`,
  `rename_session`, `move_session`, `mark_session_opened`, `set_session_category`, `pending_sessions`,
  `archived_sessions`, `set_forks`, `live_forks`, `save_draft`, `load_draft`, `answer_turn`,
  `save_text`, `save_document`.
- **Reading and extraction:** `extract_session`, `extract_now`, `reextract_session`, `reextract_all`,
  `extraction_progress`, `extraction_trouble`, `stop_digest`, `engine_sweep`.
- **Ideas, map, review:** `ideas`, `archived_ideas`, `idea_view`, `idea_threads`, `graph`,
  `rename_idea`, `edit_idea`, `amend_idea`, `delete_idea`, `revert_revision`, `resolve_relation`,
  `unresolve_relation`, `explain_contradiction`, `deepen_contradiction`, `list_review`, `decide_review`,
  `list_merges`, `undo_merge`, `definitions`, `remove_definition`, `set_definition_archived`,
  `archived_definitions`, `edit_definition`.
- **Folders and categories:** `folders`, `create_folder`, `rename_folder`, `delete_folder`,
  `merge_folders`, `folder_merges`, `unmerge_folders`, `current_folder`, `set_current_folder`,
  `foreign_recall_folders`, `category_kinds`, `set_category_meta`, `rename_category`,
  `delete_category`, `reset_default_categories`, `suggest_category_meta`, `rename_tag`.
- **Notes:** `list_notes`, `get_note`, `create_note`, `save_note`, `archive_note`, `sync_session_notes`,
  `note_ai`, `note_suggest_prompts` ([[notes-subsystem]]).
- **Make, Ask, book, helper:** `compose_load`, `compose_selectable`, `compose_select`, `compose_clear`,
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

## Adding one

See [[change-recipes]] recipe 1. Short version: write the command, register it in `lib.rs`, add a
wrapper in `ui/src/shared/`, check both crates build, update this note.
