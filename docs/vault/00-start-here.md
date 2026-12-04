---
title: AIgraph technical vault
tags: [aigraph, index]
updated: 2026-11-21
---

# AIgraph technical vault

Reference for agents changing this app. Open this note first. Then open only the
note(s) your task routes to below. Do not read source files cold.

Repository root is the folder that holds `AGENTS.md` and `PROJECT_INDEX.md`. Paths
in these notes are relative to it.

## Rules for every change

1. Read [[invariants]] before touching any pipeline stage. Several invariants are the
   product: break one and the app quietly misrepresents what someone thought.
2. Find your task in the routing table and read that note. Read the code map only
   when you need a file location: [[backend-code-map]], [[ui-code-map]].
3. For the common shapes of change (new command, table, screen, provider, MCP tool,
   prompt, setting, string) follow [[change-recipes]].
4. If your change alters a contract (command name, argument or return shape, event
   name, table or column, CSS class name, module boundary), update the note that owns
   that contract in the same change. A wrong note is worse than no note: [[drift-log]]
   lists the ones already known to be wrong.
5. Verify with [[build-test-release]]. Say in your report what you ran and what you
   could not run.
6. Edits to the app go through the project's own rules in `AGENTS.md` (caveman reply
   style, sub-agent workflow for code driven through Claude, no new crates without a
   reason). Finishing the change (commit, merge into `main`, push, remove your
   worktree) is in `AGENTS.md`, "Finishing a task: commit, merge, push, clean up".

## Routing table

| You are working on | Read |
|---|---|
| Learning the whole system | [[architecture]], [[glossary]] |
| Sending messages, the live conversation, the chat's prompts | [[chat-pipeline]] |
| Session end, idle archiving, the journal, crash recovery | [[session-and-journal]] |
| Idea extraction, quotes, paragraphing, condensing replies, definitions | [[extraction]] |
| Duplicate / refines / contradicts / walk-back decisions, review queue, merges | [[reconciliation]] |
| Embeddings, NLI judge, layout vectors | [[embeddings-and-nli]] |
| Model providers, runtime, cancel, meters, detection | [[llm-providers]] |
| Downloading a file: model weights, voices, the speech model, `llama-server`; pause, resume, cancel | [[downloads]] |
| SQLite schema, migrations, row types, sync groundwork | [[store-and-schema]] |
| The notebook (home screen), AI spans in notes | [[notes-subsystem]] |
| Make note (the pencil beside the conversation's title), conversations about a note, the chat's minirail, the modes a conversation used | [[note-conversations]] |
| The composer's mode pill (Chat / Ask / Edit), the open note as Ask's context, the Outputs shelf | [[ui-architecture]] ("Chat modes", "Outputs"), [[chat-pipeline]] |
| Any Tauri command, event, or the JS/Rust argument convention | [[tauri-contract]] |
| The MCP server (`aigraph --mcp`) | [[mcp-server]] |
| Settings fields, API keys, data directory layout | [[settings-secrets-data]] |
| Export (PDF, Word, slides, book, Obsidian vault), import, drag-and-drop intake | [[export-import-intake]] |
| Any UI change in `ui/` | [[ui-architecture]], [[ui-code-map]] |
| Any CSS or class name change | [[styles-and-classes]] |
| Building, running, testing, CI, release | [[build-test-release]] |
| Wording and terminology | [[glossary]] |

## Where things are (one screen)

- `src-tauri/src/` — backend, Rust. Pipeline modules: `chat/`, `session/`,
  `extract/`, `reconcile/`, `embed/`, `store/`. Support: `llm/`, `notes/`, `export/`,
  `book/`, `writer/`, `compose/`, `stt/`, `journal.rs`, `settings.rs`, `secrets.rs`,
  `mcp.rs`, `commands.rs` (every Tauri command body).
- `src-tauri/src/lib.rs` — module list, the `generate_handler!` command table, setup,
  background loops.
- `ui/` — the whole interface, Rust → WASM (Leptos 0.8, `csr`). `ui/src/lib.rs` exports
  `mountApp`. `ui/src/shared/` = data and command wrappers. `ui/src/components/` = one
  module per surface. `ui/src/app/` = shell, panes, overlays.
- `src/` — only what the WASM loads into: `main.ts`, `styles.css`, `styles/*.css`,
  `dev-mock.ts` (browser-only stand-in backend).
- `src-tauri/tests/` — integration tests; live-model ones are `#[ignore]`d.
- `docs/vault/` — this vault.

## Status of this vault

Written against the code at branch `claude/project-obsidian-vault-c94a95`, base
commit `03fbdf1`. Every claim names a file or symbol so it can be checked with Grep.
Line numbers are approximate; search for the symbol name instead.
