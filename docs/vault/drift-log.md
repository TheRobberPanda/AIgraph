---
title: Drift log
tags: [aigraph, drift, known-issues]
updated: 2026-11-23
---

# Drift log

Places where a document or index says something the repo no longer matches, or where the code
contradicts itself. Each entry says how it was found. Fix the entry when you fix the thing.

## Stale index and docs

- **`PROJECT_INDEX.md` lists `extract/answer.rs` and `extract/deepen.rs`.** Neither exists. The
  functions (`answer_turn`, `deepen_contradiction`, `explain_contradiction`, `learn_document`) live
  in `src-tauri/src/commands.rs`.
- **`PROJECT_INDEX.md` lists `ui/src/shared/live_settings`.** Not present. Settings live in
  `ui/src/shared/settings.rs`.
- **`PROJECT_INDEX.md` lists `document/` as a frontend directory.** Not present. The module is
  `ui/src/shared/document.rs`.
- **`PROJECT_INDEX.md` and `.gitignore` mention `mock.html`, `maptest.html`, `shots.html`.** These
  are gitignored scratch pages, not part of the repo.
- **`AGENTS.md` lists the stylesheets without `src/styles/notes.css`.** `src/main.ts` imports it.
  See [[styles-and-classes]].
- **`ui/PORTING.md` "What not to touch"** speaks of a React `src/` and of `ui/src/kit.rs`. Both
  are out of date: `AGENTS.md` says so, and `kit.rs` is `ui/src/components/kit.rs`.
- **`TODO.md` names files from the React interface.** `settings.ts` (section 3), `lib/folders.ts`
  (section 6) and `lib/i18n.ts` (section W) no longer exist; they are now `ui/src/shared/settings.rs`,
  `ui/src/shared/folders.rs` and `ui/src/shared/i18n.rs`. Left alone on purpose: the owner had
  uncommitted edits to `TODO.md` in the main checkout. Found by grepping those names.
- **No release is tagged after `v0.8.0`.** `CHANGELOG.md` now covers 0.9.0 and 0.9.1 and an
  "Unreleased" section, but the README's "latest release" link still points at the 0.8.0 release.
- **`PROJECT_INDEX.md` describes `ui/src/components/` as "one module per React file, all ported".**
  True for the list it gives; the `Was \`Foo.tsx\`` comments are the reliable way to find the
  original, not the index.

## Contradictions in the code

- **Recall versus chat purity (resolved in text, 2026-11-21).** The owner said the chat being
  unsteered no longer binds it: grounding in recalled ideas and in attached notes is wanted. The
  module doc in `chat/mod.rs`, `llm/mod.rs` and `llm/types.rs` now say the chat is unsteered *by
  default* and name the two switches. `README.md` and the product pitch were not checked for the
  old wording; `tests/chat_purity.rs` says to change them before the test. See [[invariants]].
- **`commands.rs` is ~7,600 lines of Tauri command bodies** and `store/mod.rs` is ~7,200 lines.
  Both work, but a search for a symbol is the only reliable way in. This is not wrong, just large.

- **The idea hierarchy's contract names `list_ideas`; the backend command is `ideas`.** The UI
  wrapper in `ui/src/shared/ideas.rs` is `list_ideas` and invokes `ideas`. The new fields (`kind`,
  `made_by`, `parents`, `children`, `quality`, `quality_why`) are on `StoredIdea`, returned by `ideas`.
  Nothing was renamed. Found by grepping `fn list_ideas`.
- **`export_everything` and the MCP `map` tool know nothing of the hierarchy.** A main idea is written
  to the Obsidian export as an ordinary idea note with no "From" section and no list of its sparks, and
  the `holds` edges are not exported; `map` lists read ideas and `related` / `contradicts` links only.
  Deliberate for now ([[store-and-schema]], Idea hierarchy). MCP `search_ideas` returns `kind`.

## Naming left over from Idea Graph

- Keychain service is `dev.ideagraph.app` (`secrets.rs`). Intentional: renaming loses saved keys.
- The live-model env var is `IDEA_GRAPH_MODEL`. Still the name the tests read. Keep it.
- Old data is carried over once from `dev.ideagraph.app` (`lib.rs` `carry_over_old_data`).

## Known gaps (not drift, but agents trip on them)

- **MCP has one unit test** (`mcp.rs`). Changes to tool shapes are checked only by hand. Add a
  test with each tool.
- **Sync groundwork without a transport.** `store/schema.rs` creates `sync_state`, `sync_log`,
  `sync_peers` and their triggers. `TODO.md` lists sync as not built ("needs a sync layer,
  identity, and permissions"). Do not assume the app syncs.
- **`src/wasm/` is generated** and absent until `npm run build:ui` runs. A missing `wasm/` import
  error means the build step was skipped, not a code bug.
- **`ui/src/icons.rs` and `ui/src/shared/i18n_table.rs` are "generated"** but no generator is in
  the repo. See [[change-recipes]] for how to edit them.
- **`cargo test` in `src-tauri` on Windows** can fail with "Access is denied … aigraph.exe" while
  the dev app holds the binary (`AGENTS.md`). Close the app or use another `CARGO_TARGET_DIR`.

## How to add an entry

Write what the doc says, what the code does, the file and symbol, and how you found it. Remove
the entry in the same change that fixes it.
