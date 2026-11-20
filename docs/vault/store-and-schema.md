---
title: Store and schema (SQLite)
tags: [aigraph, backend, store, schema]
---

# Store and schema

SQLite via `rusqlite` 0.32 with the `bundled` feature. One file, `aigraph.db`, in the app data
directory. WAL mode, so the app and the MCP server can both have it open ([[mcp-server]]).
Stage invariant: no lock-in. Markdown copies of the person's material sit beside the database
([[settings-secrets-data]]).

## Code

| Piece | Where |
|---|---|
| `Store` type, all queries, all row structs (`SessionSummary`, `StoredIdea`, `ConversationView`, `IdeaView`, `Graph`, `Diagnostics`, `Definition`, `MakeOutputRow`, …) | `src-tauri/src/store/mod.rs` (about 7,200 lines; search by symbol) |
| Schema, migrations, sync tracking triggers | `src-tauri/src/store/schema.rs` |
| Notes rows | `src-tauri/src/store/notes.rs` (what a body may contain is `crate::notes`) |
| `AppState.store` (a `tokio::sync::Mutex<Store>`) | `src-tauri/src/commands.rs` |

`Store::open(path)` creates the directory, opens the connection and calls `init`, which runs
`schema::migrate`. `Store::open_in_memory()` is for tests.

## Migration pattern

The schema is additive. Three layers, each doing something different:

1. The main `CREATE TABLE IF NOT EXISTS` block in `schema.rs` creates everything for a new database.
2. `migrate()` (around line 417) runs on **every** open. It repeats the `CREATE TABLE IF NOT EXISTS`
   for tables added later, so an older database gains them without a rebuild. It probes columns
   with `pragma_table_info`, renames with a check, and rebuilds only with `PRAGMA foreign_keys=OFF`.
3. Triggers and the sync tables are created by `sync_tracking()` (around line 962).

Never drop a column or table that holds the person's words. The journal, trash and merge tables
exist precisely so that nothing is lost.

## Tables (grouped)

Folders and conversations:
- `folders`, `folder_merges`: where thinking is filed; merges are kept so they can be undone.
- `sessions`: one row per archived conversation. Has `category` (one word; the old comma list was
  reduced to its first entry), title, subtags, extraction state, forks, archive flag.
- `turns`: messages, with `start`/`end` offsets into the whole transcript.
- `nudges`, `session_nudges`: repeat nudges. `recall_mentions`: recall marks filed with a conversation. Fork spans are stored on the session (`set_session_forks`).
- `deleted_messages`: messages rewound past, kept so the rewind can be restored; not in `trash`
  because its kinds are fixed by a `CHECK`.
- `category_kinds`, `hidden_categories`: the category vocabulary; defaults are hidden, not deleted.

Ideas and evidence:
- `ideas`: `claim`, `title`, `tag`, `revision`, `archived`, `engine_version`, `merged_into`.
- `evidence`: verified quotes with `start_byte`/`end_byte` relative to `turns.text`.
- `idea_revisions`: past claims.
- `relations`: links between ideas (related, contradicts, walk-back) and their resolution.
- `addenda`: what settling a contradiction added to a claim (`kind`, `relation_id`).
- `review_queue`: uncertain pairs waiting for a person.
- `idea_merges`: every merge, for undo.
- `embeddings`: vectors per idea ([[embeddings-and-nli]]).
- `positions`: layout positions (see the comment in `schema.rs`).
- `rejected_ideas`: ideas the pipeline dropped, kept for diagnosis (see the comment in `schema.rs`).
- `definitions`: the person's own meanings for words.
- `turn_paragraphs`, `reply_digests`: paragraphing and condensed replies ([[extraction]]).
- `idea_deep_dives`, `dispute_answers`, `session_dispute_answers`: deeper passes and answers to the
  AI's notes.

Outputs and notes:
- `make_outputs`: documents made from folders; archive flag.
- `notes`: the notebook. `id`, `folder_id`, `title`, `body` (sanitised HTML subset), `source_session_id`,
  `quality`, `quality_why`, `archived`. See [[notes-subsystem]].
- `trash`: the bin. Restorable until purged (`restore_trash_item`, `purge_trash_item`).

Sync groundwork (not a transport):
- `sync_state` (includes an `applying` flag), `sync_log`, `sync_peers`, and triggers that log every
  change to the synced tables. Triggers, not call sites, so a write cannot forget to log. Changes
  applied from a peer set `applying = 1` so they are not echoed. **No transport exists**
  (`TODO.md`). Do not assume the app syncs.

## Rules

- Hot read queries use `prepare_cached` (21 call sites in `store/mod.rs`). Keep that when you edit
  one. ([[invariants]] #16.)
- The store is behind an async mutex on `AppState`. Do not hold the guard across a model call or a
  long loop. The pattern in the commands is: lock, read or write, drop.
- Ideas are never deleted when evidence goes; they are archived. A re-read that leaves an idea with
  no evidence archives it.
- `ENGINE_VERSION` is stored per idea, so a bump can find the stale ones ([[reconciliation]]).
- Timestamps are text (`created_at`, `updated_at`) as text. Format them with
  `ui/src/format.rs` on the UI side ([[ui-architecture]]).

## Tests

`store/mod.rs` has 58 unit tests, the most of any file, using `open_in_memory()`. `store/notes.rs`
has 18, `store/schema.rs` has 6.

## Read next

[[tauri-contract]] · [[reconciliation]] · [[session-and-journal]]
