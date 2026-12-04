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
| Notes rows: list, get, save, rename, move, archive, trash, conversation → note, and the reading and rating queries (`note_texts`, `recent_note_texts`, `rate_candidates`, `set_note_quality`, `note_summaries`); a paragraph's versions and comments (`add_note_version`, `list_note_versions`, `record_edited_snapshots` (called by `save_note`), `add_note_comment`, `list_note_comments`, `delete_note_comment`) and how they ride in the bin (`attach_extras`, `restore_note`) | `src-tauri/src/store/notes.rs` (what a body may contain is `crate::notes`) |
| A note's hidden source session and its status: `map_note`, `map_notes`, `map_index`, `follow_note`, `drop_note_source`, `refuse_note_session` | `src-tauri/src/store/note_maps.rs` (tests there; the pure half is `crate::notes::mapping`) |
| Definitions (found in conversations, and coined from notes): `replace_definitions`, `definitions_where`, `accept_term` | `src-tauri/src/store/mod.rs` |
| Main ideas and their links: `create_main_idea`, `link_ideas`, `unlink_ideas`, `groupable`, `ideas_to_rate`, `set_idea_quality` | `src-tauri/src/store/hierarchy.rs` (tests: `store/hierarchy/tests.rs`) |
| `AppState.store` (a `tokio::sync::Mutex<Store>`) | `src-tauri/src/commands.rs` |

`Store::open(path)` creates the directory, opens the connection and calls `init`, which runs
`schema::migrate`. `Store::open_in_memory()` is for tests.

## Migration pattern

The schema is additive. Three layers, each doing something different:

1. The main `CREATE TABLE IF NOT EXISTS` block in `schema.rs` creates everything for a new database, and is
   run on every open (`Store::init`), so a table added to it (`note_versions`, `note_comments`) also appears in an
   older database with no rebuild.
2. `migrate()` (around line 417) runs on **every** open. It repeats the `CREATE TABLE IF NOT EXISTS`
   for tables added later, so an older database gains them without a rebuild. It probes columns
   with `pragma_table_info`, renames with a check, and rebuilds only with `PRAGMA foreign_keys=OFF`.
3. Triggers and the sync tables are created by `sync_tracking()` (around line 962).

Never drop a column or table that holds the person's words. The journal, trash and merge tables
exist precisely so that nothing is lost.

Columns added by `migrate` after the first release, each probed with `pragma_table_info` and added
with `ALTER TABLE … ADD COLUMN` (and also in `SCHEMA` for new databases, where the table lives
there): `sessions.category`, `subtags`, `category_locked`, `kind` (`'chat'`: every old session is a
conversation); `definitions.edited`, `binned_at`, `origin`
(`'said'`), `note_ids` (`''`), `folder_id`; `notes.quality_rated_at`, `notes.title_auto` (`0`), `notes.titled_hash` (null). `ideas.kind` (`'extracted'`), `made_by` (`'model'`), `folder_id`, `quality`, `quality_why` (`''`),
`quality_rated_at`, and the table `idea_links` with its index (see Idea hierarchy below). `notes` is created by `SCHEMA`
only, so `migrate` adds its column only when the table is there. The `trash` table's `CHECK` on
`kind` is widened to take `'note'` by rebuilding it from its own SQL, keeping its rows. `user_version`
(`schema::VERSION`) is 1 and is not bumped for additive changes.

## Tables (grouped)

Folders and conversations:
- `folders`, `folder_merges`: where thinking is filed; merges are kept so they can be undone.
- `sessions`: one row per archived conversation. Has `category` (one word; the old comma list was
  reduced to its first entry), title, subtags, extraction state, forks, archive flag, and `kind`: `chat`
  (a conversation the person had) or `note` (the **hidden source session of a note**: a log of the
  paragraphs of it that were mapped, `model = 'note/<id>'`, `title` kept equal to the note's and
  `title_locked`, `folder_id` and `archived` kept in step). Which lists see which kind is the table below;
  never test `model LIKE 'note/%'` (an MCP `add_note` conversation has `note/mcp`), test `kind`.
- `turns`: messages, with `start`/`end` offsets into the whole transcript.
- `nudges`, `session_nudges`: repeat nudges. `recall_mentions`: recall marks filed with a conversation. Fork spans are stored on the session (`set_session_forks`).
- `deleted_messages`: messages rewound past, kept so the rewind can be restored; not in `trash`
  because its kinds are fixed by a `CHECK`.
- `category_kinds`, `hidden_categories`: the category vocabulary; defaults are hidden, not deleted.

Ideas and evidence:
- `ideas`: `claim`, `title`, `tag`, `revision`, `archived`, `engine_version`, `merged_into`, and for
  the hierarchy `kind` (`extracted` or `main`), `made_by` (`model` or `person`), `folder_id` (main ideas
  only), `quality`, `quality_why`, `quality_rated_at`. A **main idea** is a row with `kind = 'main'`:
  no `evidence`, only `idea_links` below it. See Idea hierarchy.
- `idea_links`: `(child_id, parent_id, made_by, created_at)`, primary key `(child_id, parent_id)`,
  `CHECK (child_id <> parent_id)`, both ends cascade, indexed on `parent_id`. `parent_id` is always a
  main idea; `child_id` is any idea, read or main. A graph, not a tree: an idea may have several
  parents. A synced table (it has a `uid` and triggers, like `relations`).
- `evidence`: verified quotes with `start_byte`/`end_byte` relative to `turns.text`.
- `idea_revisions`: past claims.
- `relations`: links between ideas (related, contradicts, walk-back) and their resolution.
- `addenda`: what settling a contradiction added to a claim (`kind`, `relation_id`).
- `review_queue`: uncertain pairs waiting for a person.
- `idea_merges`: every merge, for undo.
- `embeddings`: vectors per idea ([[embeddings-and-nli]]).
- `positions`: layout positions (see the comment in `schema.rs`).
- `rejected_ideas`: ideas the pipeline dropped, kept for diagnosis (see the comment in `schema.rs`).
- `definitions`: the person's own meanings for words. Two kinds, told apart by `origin`: `said`
  (found by a read of a conversation: `session_id` and `turn_id` point at it) and `coined` (accepted
  from a suggestion made out of notes: `session_id = 0`, `turn_id = 0`, plus `note_ids` comma
  separated and `folder_id`). The table was not rebuilt for this because `session_id` and `turn_id`
  are NOT NULL; no session has id 0. `archived` is 0 listed, 1 set aside, 2 deleted for good (the
  row stays, text cleared); `binned_at` is set while in the bin; `edited` protects a rewrite from a
  re-read. Every query on it must treat `session_id = 0` as "no conversation": list it by its own
  `folder_id`, never delete it by session.
- `turn_paragraphs`, `reply_digests`: paragraphing and condensed replies ([[extraction]]).
- `idea_deep_dives`, `dispute_answers`, `session_dispute_answers`: deeper passes and answers to the
  AI's notes.

Outputs and notes:
- `make_outputs`: documents made from folders; archive flag.
- `notes`: the notebook. `id`, `folder_id`, `title`, `body` (sanitised HTML subset, every block with a `data-pid`), `source_session_id`
  (unique, cleared when the conversation is binned), `quality` (0..1, null until rated), `quality_why`,
  `quality_rated_at` (the note's `updated_at` when the rating was made: later `updated_at` means
  edited since), `title_auto` (1 when the title is the model's, or the writer cleared it: the note is
  "unnamed" and may be named again; 0 for a title the writer typed and for every note from before the
  column), `titled_hash` (FNV-1a of the writer's words when the model last titled the note, so the same
  words are never titled twice; null until then), `archived`, `hidden` (`NOT NULL DEFAULT 0`, added by migration:
  1 for the page of a conversation filed without Make note, which the rail's list leaves out; set only by the filing
  that creates the page (`file_session_page`), cleared by `save_note` when something changed and by
  `show_conversation_page`; `rename_note` leaves it alone; only pages from earlier builds are still hidden),
  `pinned` (`NOT NULL DEFAULT 0`, added by migration: listed above the others), `tag` (`NOT NULL DEFAULT ''`,
  added by migration: one lower-case word, empty is none; `set_note_pinned`, `set_note_tag`, neither moves
  `updated_at`'s meaning for the words). A note with no title, no words, no
  conversation, versions or comments is deleted for good at exit and start-up (`purge_empty_notes`). See
  [[notes-subsystem]] "Empty notes" and "Automatic titles".
- `session_notes`: `session_id`, `note_id` (primary key both, both `ON DELETE CASCADE`): which note a
  conversation is filed under: its home at filing, or where the person dragged it (`file_conversation`). The
  table allows several, and rows made before this from attached notes may have them. A link, never the
  notes' text. Not synced. See [[note-conversations]].
- `session_modes`: `session_id` (cascade), `mode` (`CHECK` in `ask`, `edit`, `chat`), primary key both: which modes of the
  chat a conversation used. Written at filing from what the window reported (`record_chat_mode`) plus `chat`; a
  conversation with no rows (every one filed before this) reads as `["chat"]`. Not synced. A conversation restored from
  the bin has lost its rows and so reads as `["chat"]`. Read by `Store::session_modes` and, in bulk, by a left join in
  `note_conversations` and `list_sessions`. See [[note-conversations]].
- `note_versions`: `id`, `note_id` (`ON DELETE CASCADE`), `pid`, `kind` (`CHECK` in `original`, `ai`, `edited`),
  `html`, `created_at`; index on `(note_id, pid)`. What a paragraph said before the model's words went over it:
  `pid` is the paragraph's stable id (`data-pid` in the note's body, `notes::assign_pids`), not a row of anything
  (a paragraph is not a table), and `html` is the inside of the paragraph in the body's subset
  (`notes::sanitise_inner`). `original` and `ai` rows are written by the page (`add_note_version`) when the model
  rewrites a paragraph, and a further `original` when the person accepts one change of several (the latest one is
  what the editor goes back to); `edited` rows by `save_note` itself (`record_edited_snapshots`, same transaction) when the person
  changes model text that was still yellow, and by a Restore. An `edited` row that is the paragraph's latest and younger
  than 60 seconds is rewritten in place by the next such save, and a paragraph keeps its 50 newest `edited` rows. An
  `original` or `ai` row is never deleted by the app except with its note. Not synced, not an edit of the note
  (`updated_at` stays). See [[notes-subsystem]] ("Version history") and [[invariants]] #11.
- `note_comments`: `id`, `note_id` (`ON DELETE CASCADE`), `pid`, `text`, `created_at`; index on `(note_id, pid)`.
  An editor's note on a paragraph, shown beside it and never part of the body. Not synced.
- `note_maps`: `note_id` (primary key, `ON DELETE CASCADE`), `session_id` (`ON DELETE CASCADE`): a note and its
  source session. Not synced; not carried through the bin (a restored note is mapped anew). The code that
  deletes a note deletes the session in the same transaction (`drop_note_source`), archiving the ideas that stood
  only on it.
- `note_map_paras`: `(note_id, pid)` primary key, `hash` (FNV-1a of the person's words, stored, so the
  algorithm must not change), `words`, `mapped_at`; `note_id` cascades. What of each paragraph is in the log;
  the note's "mapped out" wording is worked out from it (`notes::mapping::map_state`). A row of a paragraph
  since deleted stays until the note goes.
- `trash`: the bin. Restorable until purged (`restore_trash_item`, `purge_trash_item`). `kind` is one of
  `session`, `idea`, `make_output`, `note`; a conversation's notes ride inside its own snapshot rather
  than as entries of their own. A note's snapshot is `SELECT * FROM notes`, so a column added later
  comes back with it, and an older snapshot restores into a newer table by column name. The note's
  `note_versions` and `note_comments` rows ride **inside the note's row** of the snapshot as `versions` and
  `comments` (arrays of rows; `attach_extras`, from `trash_note` and `trash_session`), and `restore_note` takes those
  two keys off before inserting the note and inserts the rows under the note's new id (an entry from before them has
  neither key and restores as it did). An idea's
  snapshot is `SELECT * FROM ideas` plus its quotes, positions, revisions, relations and (new)
  `idea_links` (`child_id`, `parent_id`, `made_by`, `created_at`, no `uid`). A binned main idea is a
  bin entry of kind `idea` with `detail = 'main idea'`.
  Binned definitions and deleted messages are not rows here: they are listed under negative ids
  (`trash_list`).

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
  no evidence archives it, **unless it is a main idea** (`clear_extraction` only touches
  `kind = 'extracted'`). "No evidence" says nothing about a main idea.
- `ENGINE_VERSION` is stored per idea, so a bump can find the stale ones ([[reconciliation]]).
- Timestamps are text (`created_at`, `updated_at`) as text. Format them with
  `ui/src/format.rs` on the UI side ([[ui-architecture]]).

## Idea hierarchy

The owner speaks about central ideas, and their ideas are pointers to larger truths. So there is a
reverse tree on the map: a **main idea** is held over the ideas that sparked it (its **sparks**),
and a main idea may itself spark a higher one. An idea may sit under several main ideas. Code:
`store/hierarchy.rs` (rules) and `hierarchy/mod.rs` (the model's side); commands are in
[[tauri-contract]]; the invariant is [[invariants]] #25.

**A main idea is a real `ideas` row** so that it can be edited, binned, drawn and listed, but it has
**no quote and no evidence**. It is never extracted, never reconciled, never embedded, never merged.
`made_by` is `person` when the person wrote it and `model` when the model proposed it and they
accepted (`create_main_idea`'s `made_by`); an idea read from a conversation is `model`. Its `tag` is
the most common tag among its children at creation (ties: the first child's) and does not follow later
links. Its `folder_id` files it (a read idea follows its conversations instead and leaves this null).
Deleting a folder or merging two moves main ideas with it; taking a folder merge apart leaves them in
the folder they went to, because the merge record names conversations and outputs only.

**Links.** `link_ideas(parent, child)` refuses a self-link, a parent that is not a main idea, a
missing or archived end, and any link that would make a loop (the parent is already below the child;
checked with a recursive query in `would_loop`). Linking twice and unlinking what is not there are
no-ops. A link changes the parent, so it bumps the parent's `updated_at` and the parent comes up for
rating again. Reading `ideas` gives each idea `parents` and `children` (ids, still standing only; one
query for the whole list).

**What gets rated.** `ideas.quality` (0..1, null until rated), `quality_why`, `quality_rated_at` (the
idea's `updated_at` when the model read it; a later `updated_at` means it changed since). Same shape as
`notes`. Rating is not an edit and does not move the idea. `ideas_to_rate` takes non-archived ideas
standing in the folder (a read idea has evidence in a conversation that is not archived and is filed
there; a main idea is filed there) that are unrated or changed since, newest change first.

### The hazard list

Everything that treated "an idea with no evidence" as dead, or as a candidate, had to learn about
`kind = 'main'`. Each is guarded where it is queried, and each has a test in
`store/hierarchy/tests.rs`. If you write a new query on `ideas`, decide which side it is on.

| Where | What would have gone wrong | Guard |
|---|---|---|
| `clear_extraction` (the re-read cleanup) | a main idea has no evidence, so it was archived | `AND kind = 'extracted'` |
| `archived_ideas` | no evidence listed it as archived | `kind = 'extracted'` for the no-evidence branch; only `archived = 1` lists a main idea |
| `engine_pool`, `ideas_for_sweep`, `ideas_with_embeddings`, `ideas_needing_embedding` | shortlisted, swept, judged, embedded | `i.kind = 'extracted'` in each ([[reconciliation]], [[embeddings-and-nli]]) |
| `same_idea` | a main idea's claim looked like a repeat | `kind = 'extracted'` |
| `merge_ideas` | a main idea folded into another | refuses with an error; `move_links` re-points the links of the idea that is folded |
| `recall_ideas` (chat recall) | the all-folders form listed main ideas | `kind = 'extracted'`; the folder form joins evidence |
| `tags_in` | main ideas' copied tags inflated the vocabulary counts | `kind = 'extracted'` |
| `diagnostics` | the drop rate counts main ideas as kept ideas | `ideas` counts `kind = 'extracted'` |
| `graph` | ideas appear only through evidence; the tag chain would thread main ideas in | main ideas by `folder_id`, `holds` edges, tag chain and bridges over read ideas only |
| `trash_idea`, `trash_restore` | links cascade away with the row; restoring could close a loop | links ride in the snapshot; `restore_links` redraws those whose ends stand and skips a loop |
| `delete_folder`, `merge_folders` | a main idea left in a folder that is gone | move `folder_id` with the folder |

Queries that join `evidence` need no guard and say nothing about main ideas: `list_sessions`'s counts,
`selectable` (Make's list), `book_rows`, `idea_threads`, `recalls_elsewhere`. **Make, Book and Ask never offer a main idea**, because they are built
on what was said; if that changes, decide it in [[invariants]] #12/#25 first. `export_everything`
writes a main idea as an ordinary idea note with no "From" section, and `ideas.json` carries the new
fields. The MCP `search_ideas` returns `kind`; `map` still lists read ideas only; `get_idea` gives a
main idea an empty evidence list.

**Merges and undo.** When `merge_ideas` folds one read idea into another, every link of the folded idea
is moved to the survivor (`UPDATE OR IGNORE`, then the leftovers are deleted, so a link the survivor
already had is not repeated and none ever names a folded idea). `undo_merge` brings the idea back
without its links: they stay with the survivor.

## Who sees a note's source session (`sessions.kind = 'note'`)

The filter is for **lists**; lookups by id never filter, so an idea's evidence, its file and click-to-source
always resolve. `Kinds` (`Chats` / `Notes` / `All`) is how a listing says which it means; `list_sessions` is
`Chats`. Every `sessions` query in `src-tauri/src` was decided once; a new one decides again.

| Query / place | Decision |
|---|---|
| `list_sessions` (the Notes list's conversation rows, the chat rail and recents, the helper, MCP `list_conversations`, `export_everything`) | **hidden** (`Kinds::Chats`) |
| `list_sessions_of(.., Notes)` (`pending_sessions`) and `(.., All)` (the Ideas panel via `list_sessions` with `kinds: "all"`, the idea file's tags) | **shown**, asked for |
| `archived_sessions` (Archive place) | **hidden**: conversations only; a set-aside note is in the Notes list |
| `pending_extraction(_in)`, `queue_reread*`, `stalled`, `diagnostics.sessions_pending`, `drain_pending_in` | **notes only**: a conversation is never queued, read automatically or counted as waiting |
| `reextract_session` on a conversation | refused with a plain sentence (the note is what is mapped) |
| `file_session_page` (and the test-only `sync_session_notes`) | **hidden**: never makes a note of a source session |
| `folder_turns` (Make and Ask packing) | **hidden**: the note's words are the record, and a conversation's note would repeat its turns |
| `has_transcript` (import duplicate check) | **hidden** |
| `folders().session_count` (conversations per folder) | **hidden** |
| `session_categories_in`, `category_usage` | **hidden** (the category lists are of conversations); `rename_category`/`delete_category` still touch every row |
| `selectable` (Make's picker) | **shown once it has ideas**, titled by the note |
| `graph` conversation nodes | **shown once it has ideas**, labelled by the note, with `note_id` so the menu opens the note |
| `ideas`, `idea_view`, `book_rows`, `idea_threads`, `recalls_elsewhere`, `recall_ideas`, `tags_in`, `engine_pool`, `ideas_for_sweep`, `definitions_where`, `hierarchy.rs` joins | **shown**: they go through `evidence`, and ideas read from notes are the person's ideas |
| `source_view`, `conversation_view`, `transcript`, `turns`, `session_*` by id, `extract_session_inner`, `save_*`, `clear_extraction`, `output_sources` | **by id, unfiltered**; the first two carry `kind`/`note_id` |
| `rename_session`, `set_session_category`, `set_session_folder`, `set_session_archived`, `trash_session` | **refused** for a note's session (`refuse_note_session`); the note is what changes, and its log follows (`follow_note`) |
| `delete_folder`, `merge_folders` | the log moves with its folder like any session; `unmerge_folders` ends with `follow_all` so a log is never left in another folder than its note |
| `trash_note`, `trash_session` | delete the notes' source sessions (`drop_note_source`), ideas archived |
| MCP `get_conversation` / `map` / `search_ideas` | by id / graph / ideas: a log is readable by id, its ideas are on the map |

Known and left alone: `idea_threads` counts a conversation and the note it became as two sources of an
idea read from both. (The Ideas panel's grouping reads "By note": a note's log is titled by the note, and
the words "note" / "conversation" are chosen by `SessionSummary::is_note_log` / `ConversationView.kind`.)

## Tests

`store/mod.rs` has the most unit tests of any file, using `open_in_memory()` (it is `cfg(test)`;
integration tests under `src-tauri/tests/` open a real file with `Store::open`). `store/notes.rs`
covers notes and rating selection, `store/schema.rs` the migrations (including the hierarchy columns
and `idea_links`), `store/mod.rs` the coined terms, and `store/hierarchy/tests.rs` main ideas: making
and linking, loops, listing, every hazard above, the map, folders, the bin, rating selection and
grouping.

## Read next

[[tauri-contract]] · [[reconciliation]] · [[session-and-journal]]
