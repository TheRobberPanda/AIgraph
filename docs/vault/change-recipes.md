---
title: Change recipes
tags: [aigraph, recipes, how-to]
---

# Change recipes

Step lists for the common shapes of change. Each names the files to touch and the check
that must pass. Read [[invariants]] first. For UI work also read [[ui-architecture]].

Notation: **B** = backend (`src-tauri/`), **U** = UI (`ui/`), **S** = the thin shell (`src/`).

## 1. Add a Tauri command

1. **B** `src-tauri/src/commands.rs`: write `#[tauri::command] pub async fn name(state:
   State<'_, AppState>, arg: T) -> Result<R, String>`. Put logic that a background loop
   also needs in a `name_inner` function. Keep the store lock short; never hold it across
   a model call ([[invariants]] #20).
2. **B** `src-tauri/src/lib.rs`: add `commands::name,` to `generate_handler!` (around
   line 98–276). Forgetting this compiles and fails at runtime with "command not found".
3. **U** `ui/src/shared/<domain>.rs`: add a wrapper. Argument keys are the camelCase of
   the Rust parameter names:
   ```rust
   pub async fn name(note_id: i64) -> R<Out> {
       invoke("name", json!({ "noteId": note_id })).await
   }
   ```
   `call("name")` for no arguments. Put the Rust-side types the backend sends beside the
   wrapper, with `#[derive(Deserialize)]`.
4. **S** `src/dev-mock.ts`: add an answer if a screen you touch is opened in the browser
   dev server (`npm run dev`). Not needed for the real app.
5. Check: `cargo test --manifest-path src-tauri/Cargo.toml`, `cargo check --manifest-path ui/Cargo.toml --target wasm32-unknown-unknown`.
6. Update [[tauri-contract]] if the command is a new group or a new event.

## 2. Add a table or column

1. **B** `src-tauri/src/store/schema.rs`: add `CREATE TABLE IF NOT EXISTS …` to the main
   schema **and** to `migrate()`. Older databases gain it on open; that is the pattern for
   tables added in later versions, for example `addenda`, `review_queue`, `trash` and `definitions`.
2. For a column: probe with `SELECT name FROM pragma_table_info('table')`, then
   `ALTER TABLE … ADD COLUMN … DEFAULT …`. For a rename, check the old name exists and the
   new one does not first (see the `tag` → `category` migration).
3. For a rebuild, follow the existing `PRAGMA foreign_keys=OFF` pattern. Never drop a
   column that holds the person's words.
4. Add the row struct in `store/mod.rs` (or `store/notes.rs`) and the query. Use
   `prepare_cached` for anything read on each screen ([[invariants]] #16).
5. If the table is one a sync layer should see, add its triggers the way `sync_tracking`
   does. Note that sync transport is not built ([[store-and-schema]]).
6. Tests: `Store::open_in_memory()` in a `#[cfg(test)]` block.

### Adding a query on `ideas`, or a new kind of idea

`ideas` holds two kinds of row: ideas read out of a conversation (`kind = 'extracted'`, stand on
evidence) and main ideas (`kind = 'main'`, no evidence, [[invariants]] #25). Before you write a query
that selects from `ideas`, decide which it is for, and write `kind = 'extracted'` if "an idea with no
evidence" would be wrong, dead or a candidate for it. The hazard table in [[store-and-schema]] lists
every query already decided. A table that points at ideas and must survive a bin round trip needs its
rows captured in `trash_idea` and put back in `trash_restore` (see `idea_links`).

## 3. Add a screen or a panel (UI)

1. Read `ui/PORTING.md` rules 1–12 if you are porting a React original; otherwise follow
   the same rules for new code.
2. **U** `ui/src/components/<feature>.rs`: one module per surface. Doc comment at the top
   says what it is for, and `Was \`Foo.tsx\`.` if it replaced one. Export it from
   `components/mod.rs`.
3. Reuse `kit.rs` (Sheet, Confirm, Select, Tooltip, Notice, Hint), `lists.rs` (ContextMenu,
   WindowedList, FolderMark), `markdown.rs`, `definitions.rs`. Do not duplicate them.
4. Data comes from `ui/src/shared/`. Never call `invoke` from a component directly. If a
   wrapper is missing, add it to `shared` (recipe 1).
5. Text: `t("key")` from `shared::i18n`. Dates and money: `format.rs`. Tooltips: `data-tip`.
   Notices: `shared::notice::{notify, warn}`.
6. Places: a new surface that the window can show is added in `app/places.rs` (its icon
   and name live there), then mounted from `app/chat.rs`, `app/overlays.rs` or `app.rs`
   depending on whether it is a pane or a sheet.
7. Escape: `shared::escape::use_escape_layer` for overlays. No own Escape listener inside a
   `Sheet`.
8. Lifetimes: `on_cleanup`, `listen_scoped`, `listen_dom`, and `try_set`/`try_get` in async
   blocks ([[invariants]] #19).
9. Classes: copy the markup and class names from the stylesheet that already styles the
   surface. New rules go in the matching `src/styles/*.css`, using existing variables
   ([[styles-and-classes]]).
10. Check: `cargo check --manifest-path ui/Cargo.toml --target wasm32-unknown-unknown` with no
    warnings from your file, then `npm run dev` and open `http://localhost:1420` to look at
    it in the browser with the mock backend.

## 4. Add a model provider

1. **B** `src-tauri/src/llm/<name>.rs`: implement `ChatProvider` (conversation only) and/or
   `IdeaExtractor` (archived transcript, own context) from `llm/mod.rs`. If the server speaks
   OpenAI's `/v1/chat/completions`, reuse `openai_compat.rs` instead of writing a new one.
2. Stream through `llm/cancel.rs` tickets, so Stop closes the connection. Report usage to
   `meter.rs` if the server gives timings.
3. Add a `LocalKind` variant in `llm/detect.rs` and, if it has a default address, probe it
   there. Key-based providers get a `secrets.rs` account and a `set_*_key` /`clear_*_key`
   pair, mirrored in `commands.rs`.
4. Settings: `ModelChoice` (`settings.rs`) carries kind, host and model. Add a `serde(default)`
   field for anything new.
5. UI: the picker lives in `ui/src/components/models.rs`. Labels via `shared::settings`.
6. Tests: a live test in `src-tauri/tests/` marked `#[ignore]`, run with
   `IDEA_GRAPH_MODEL=<model>`. Never spend money in a default test run.

## 5. Add an MCP tool

1. **B** `src-tauri/src/mcp.rs`: add an entry to the tools list (`name`, `description`,
   `inputSchema`) and a `match` arm in `call()` (`mcp.rs`, which dispatches on the name). Map errors to the JSON-RPC error shape
   the other tools use.
2. Anything an agent adds is filed the way an import is, as a conversation. Words meant as a note get their page
   there and then (`file_session_page`, as `add_note` does); a conversation does not. Nothing is digested on its own
   ([[invariants]] #10, #11).
3. Test next to the existing `mcp.rs` test. Update [[mcp-server]].

## 6. Change a prompt

Prompts are the product's quality. Treat each change as a behaviour change.

- Extraction: `extract/prompt.rs` (the JSON schema; field order is load-bearing because
  the model commits to earlier fields first). House style in `extract/style.rs` is appended
  to every generating prompt.
- Reconciliation judge: `reconcile/prompt.rs`.
- Grouping ideas under main ideas and rating ideas: `hierarchy/mod.rs` (`SUGGEST_BRIEF` with the
  `MAIN: title | claim | ids: 3,7,12 | why: …` reply format and its parser, `RATE_BRIEF` with the
  `id | score | reason` format). Change a prompt and its parser together. A proposal may only name ideas
  that were sent; keep that check ([[invariants]] #25).
- Chat voice: `chat/style.rs`. This is a product decision, not a quiet addition. The purity
  test must still pass ([[invariants]] #1). `NOTES` and `RECALL` are fixed paragraphs that ride with
  a switch the person turns on; anything else added to the request is a new exception to write up.
- Notes and presets: `notes/mod.rs` (`system`, `request`), and for the notebook's readings
  `notes/reading.rs`, `styles.rs`, `edits.rs`, `rating.rs`, `terms.rs`, `title.rs` (each has the prompt and the parser for
  its reply: change both together, and a phrase or quote must stay verbatim-checked),
  `shared/prompts/*.txt`
  (`self.txt`, `docs.txt`, `actions.txt`, `chat_suggest.txt`; grep the name to see which surface reads each).
- Verify with `src-tauri/examples/engine_probe.rs` (pairs TSV) and the ignored live tests.
  If verdict meaning changes, bump `reconcile::ENGINE_VERSION` so existing ideas are
  re-checked.

## 7. Add a setting

1. **B** `src-tauri/src/settings.rs`: add the field with `#[serde(default)]` (or a default
   fn) so existing `settings.json` files still load; add it to `impl Default for Settings`.
2. Read it where it is used, from `state` via `commands::get_settings`.
3. **U** `ui/src/components/settings.rs` (sorted by the question you arrive with) and
   `ui/src/shared/settings.rs`.
4. A setting that changes the map's behaviour needs a note in [[settings-secrets-data]].

## 8. Add a user-visible string

- Keys live in `ui/src/shared/i18n_table.rs`, which is **generated** and has no generator in
  the repo. Edit it deliberately, say so in the change, and add English, Polish and Spanish
  (`(key, English, Polish, Spanish)`). A missing translation falls back to English.
- Prefer an existing key. `AGENTS.md` says the same.

## 9. Add an icon

`ui/src/icons.rs` is generated from an earlier icon set; its header says so. Adding one is a
deliberate hand edit: say so in the change, and keep the 24-unit box and stroke-current-colour
rules.

## After any recipe

- Run the checks in [[build-test-release]].
- Update the note that owns what you changed. If you found a note that was already wrong, add
  it to [[drift-log]].
