---
title: Invariants
tags: [aigraph, invariants, must-read]
---

# Invariants

These hold across the app. Each one names where it is enforced and what checks it. If a
change would break one, stop and say so; do not work around it quietly. See
[[architecture]] for the stages.

| # | Invariant | Enforced in | Checked by |
|---|---|---|---|
| 1 | **The chat is unsteered, unless the person switches something on.** The request carries only the person's own turns and fixed text: a house-voice prompt, or with the default stance only a navigation marker and a language line. No persona, no extraction instructions. Two things may add a fixed paragraph to the system prompt and a marked block to the *latest* message, and nothing else: recall (their earlier ideas) and attached notes (pages of their own notebook, including, automatically, the note that is open in the editor). Neither is ever stored. Ask and Edit in the chat's mode pill are not turns at all. See below. | `chat/mod.rs` (`Conversation`), `chat/style.rs` | `src-tauri/tests/chat_purity.rs` |
| 2 | **Quotes are verbatim or dropped.** A model's quote must be found in the real transcript or the idea is discarded. Never guessed. | `extract/verify.rs`; `RawIdea` has no offset fields | `verify.rs` unit tests |
| 3 | **Model offsets are never trusted.** Positions are computed in Rust. | `extract/verify.rs`, `session/transcript.rs` | verify tests; `tests/real_session.rs` (ignored, live) |
| 4 | **One place renders the transcript.** Text and offsets are produced together, once. Two offset frames are never mixed: turn-relative bytes on `evidence`, absolute = `turn.start + located.start` via `transcript::absolute`. | `session/transcript.rs` (`render`, `absolute`) | transcript tests |
| 5 | **Paragraphing never edits the text.** The model names paragraph opening words; those are located like quotes. | `extract/paragraphs.rs` | paragraphs tests |
| 6 | **Under-merge, never over-merge.** A wrong merge misrepresents someone silently; a duplicate is visible. Low confidence falls back to `Distinct`. A main idea is never merged at all (#25). | `reconcile/policy.rs` (thresholds), `reconcile/mod.rs` | policy tests (17); `tests/reconcile_fixtures.rs` (live, ignored) |
| 7 | **An LLM vote alone never changes the map** (except a sure walk-back, which only links). The NLI judge must agree; uncertain pairs go to the review queue. | `reconcile/policy.rs` `decide_pair` | policy tests |
| 8 | **Nothing is lost.** Sessions archive, never discard. Ideas are archived, not deleted, when evidence goes (also when a note is deleted and takes its hidden source session with it; a mapped paragraph that is edited or deleted stays in that log) (a main idea has none and is never archived that way, #25). Merges keep `merged_into` and `idea_merges` so they can be undone (a merge moves the folded idea's links to the survivor; undo does not move them back). Trash is recoverable, and a binned idea's links ride in its snapshot. Journals move to `filed/`, never deleted. The one thing deleted for good is a note nothing was ever put in (no title, no words, no conversation, version or comment: `Store::purge_empty_notes`, at exit and start-up, [[notes-subsystem]]). | `session/mod.rs`, `store/schema.rs`, `journal.rs` | journal tests |
| 9 | **Written before asked.** A sent message is on disk before the model is called; every change to the live conversation is saved atomically (temp file, flush, rename). | `journal.rs`, `commands.rs` `send_message` | journal tests |
| 10 | **Nothing is read back on its own, and what waits is notes.** The map is made from notes, not conversations: a conversation reaches it through the note it became (`sync_session_notes`), and only a note's hidden source session (`sessions.kind = 'note'`, a log of what was mapped of it) is ever queued, never a conversation. Mapping puts a note's unmapped paragraphs on the list (`map_notes`, no model); reading (extraction) waits for the person, except for sessions interrupted mid-extraction that are requeued. Imports and MCP-added material become conversations, then notes, and wait to be mapped. A source session is a log, not a conversation: it is hidden from every conversation list, and quotes, offsets and reconcile treat it like any session (#2, #3, #4, #6). | `lib.rs` setup, `session/mod.rs`, `store/note_maps.rs`, `notes/mapping.rs`, `mcp.rs` | manual; `store/note_maps.rs` tests |
| 11 | **The model never writes over the person's words unasked, and never without keeping them.** In notes, model text is `<span class="ai">` (yellow, until the person takes it as their own) and is inserted. It writes **over** the person's words in exactly two places, both asked for: the Editor menu's **Rewrite** (the person ticked what to do and pressed it) and the chat's **Edit** mode (the instruction is the ask, and nothing is applied that was not in reply to it). In both the result is put in place of the paragraph's words (the whole paragraph for Rewrite, the matched phrase for Edit mode), and **only the words that are new are `<span class="ai">`** (`shared/word_diff.rs`; the words the person already had stay their plain text, so a reply that says the whole paragraph again does not turn all of it to ink; an edit's ink has a colour of its own, `ai ai-N`), **the person's original paragraph is saved first as a `note_versions` `original` row, and nothing is ever applied unless that row was written** (the paragraph is then left as it was). The paragraph must still say what the model was shown. Every stage of a paragraph the model has touched is kept and can be restored from the History window: the `original`, the model's `ai` rewrite (written right after the change; if that write fails the change stands, because the `original` is kept) and the person's `edited` stages of model text still in yellow (`save_note` writes them); an `original` or `ai` row is never deleted except with its note, and only `edited` rows are capped. Restoring a version replaces a paragraph with plain words, after what it replaces has been kept. Merging or accepting yellow text, and putting an original back, are the person's acts and nothing else does them; merging deletes no version row. A conversation becomes a note once (`sync_session_notes`) and is never rewritten from the transcript. The model also gives an **unnamed** note a title (`note_auto_title`), but only one with no title of the person's: a title the person typed (`notes.title_auto = 0`) is never written over, and the write itself re-checks that ([[notes-subsystem]] "Automatic titles"). (Older pages may hold a tracked change `<span class="chg-KIND" data-was="…">`; nothing makes a new one.) | `components/notes/editor_menu.rs` (`apply_polished`), `components/notes.rs` (`apply_instructed`), `components/notes/history.rs` (`restore`), `notes/polish.rs`, `notes/versions.rs`, `store/notes.rs` (`save_note`, `record_edited_snapshots`) | `notes/polish.rs`, `notes/versions.rs` and `store/notes.rs` tests; `shared/history.rs` tests |
| 12 | **Generated output never joins the record.** Make outputs, Ask answers, book chapters, PDFs, slides are not ideas, quotes or map nodes. The one carve-out is #25: a main idea the model wrote joins only because the person accepted it. | `compose/mod.rs`, `export/mod.rs`, `writer/` | module docs; review |
| 13 | **Local by default.** Embeddings never leave the machine. Extraction defaults to Ollama. Only a chosen cloud provider sends data out. | `embed/mod.rs`, `llm/ollama.rs`, `settings.rs` | review |
| 14 | **Keys never in `settings.json`.** Desktop: OS keychain. Android: a file in the sandboxed app directory. | `secrets.rs` | review |
| 15 | **The command contract is shared.** Name, argument keys, and return shape must match `commands.rs` and the wrapper in `ui/src/shared/`. Change both sides together. | `lib.rs` `generate_handler!`, `ui/src/shared/*.rs` | `cargo test` in `ui/` (shared), review |
| 16 | **Hot store reads use `prepare_cached`.** | `store/mod.rs` (21 call sites), `store/hierarchy.rs` | review |
| 17 | **CSS class names are a contract.** `ui/` markup uses the same class names as `src/styles*.css`. Renaming in Rust breaks the look silently. | `ui/src/components/*`, `src/styles*.css` | visual check; [[styles-and-classes]] |
| 18 | **Escape is layered.** A panel inside `Sheet` adds no Escape handler of its own. | `ui/src/shared/escape.rs`, `kit.rs` | review |
| 19 | **Nothing outlives its component.** Window listeners, timers, animation loops and signals read after disposal are bugs. Use `on_cleanup`, `listen_scoped`, `listen_dom`, and `try_set` inside async blocks. | `ui/src/local.rs`, `ui/src/tauri.rs` | review; `ui/PORTING.md` |
| 20 | **The store lock is never held across a model call.** It is a `tokio::sync::Mutex` on `AppState`. | `commands.rs` (see the comment above `extract_session_inner`'s progress block) | review |
| 21 | **Engine version bumps re-check everything.** `reconcile::ENGINE_VERSION` marks ideas; bumping it queues a background sweep. | `reconcile/mod.rs`, `store/schema.rs` `engine_version` | `engine_sweep` command |
| 22 | **`wasm-bindgen` is pinned `=0.2.130`** and must equal the installed CLI. Bump both together. | `ui/Cargo.toml`, `npm run build:ui` | CI installs the CLI at that version |
| 23 | **No new crates without a reason.** The reason goes in the module doc comment. | `Cargo.toml` files | review |
| 24 | **What the model says about notes is shown, not kept, and never untrue to the text.** A probe, a proposed look, proposed edits (`note_instruct` too: it only returns them) and a coined term are returned for the person to accept; only `accept_term` stores anything, and a rating is a number beside the note, never in its body. A phrase to italicise or to replace (look hints, the chat's Edit mode, the old tracked changes), or a quote that supports a term, must be found word for word in the person's own text or it is dropped, and a term needs at least two notes that were really sent. **The Editor menu's paragraph rewrites are bounded differently**, because they replace a whole paragraph: `notes/polish.rs` checks the reply against the paragraph (with only punctuation ticked the words must be the original's, give or take two typos; otherwise 25% to 130% of the words and at least half of the distinct words kept), and #11's saved original is what makes a bad one recoverable. A reply that fails is an error, never applied. `note_polish` itself stores nothing. | `notes/styles.rs`, `notes/edits.rs`, `notes/polish.rs`, `notes/terms.rs`, `notes/rating.rs`, `notes/reading.rs` | their unit tests |
| 25 | **A main idea is curated, never read, and never reconciled.** A main idea (`ideas.kind = 'main'`) is a synthesis held over the ideas that sparked it. It has no quote and no evidence. A main idea the model wrote is generated output, and it joins the record **only because the person accepted it** (`create_main_idea` is the only way in, and the model's `suggest_main_ideas` stores nothing); it is always marked `made_by` (`model` or `person`); and it is never extracted, shortlisted, judged, embedded, swept, merged or recalled to the chat. Every query that reads "no evidence" as "dead" or as "a candidate" must skip `kind = 'main'`. A rating of an idea is an opinion beside it (`quality`, `quality_why`), never part of its claim. A model's proposal may only name ideas that were sent to it. | `store/hierarchy.rs`, `store/mod.rs` (each guard), `hierarchy/mod.rs`, `commands.rs` "Idea hierarchy" | `store/hierarchy/tests.rs`, `hierarchy/mod.rs` tests; hazard table in [[store-and-schema]] |

## The two exceptions to invariant 1: recall and attached notes

Both are the person's to switch (recall is a setting; notes are attached by hand, or automatically for the open
note, and the chip above the box takes them off), both ride on the latest user message only (never in the stored
turns, the journal, the transcript or the markdown copy), and both add one fixed constant to the
system prompt. With neither on, the request is byte for byte what it was without them.

**Recall.** `Settings.recall` defaults to **true** (`settings.rs`, `impl Default for Settings`).
When on, `commands.rs` `choose_recall` attaches up to `RECALL_LIMIT` (200) recent ideas
from the current folder to each message, as titles and claims, under a fixed
`[earlier ideas]` block (`chat/style.rs` `RECALL`). The reply may cite them with
`[[recall:N]]` markers; these are parsed (`chat::recall_ids`) and stripped from stored
text (`chat::strip_markers`).

**Attached notes.** (When the conversation is filed, the ids of the notes then attached are kept as
links, `session_notes`, so the notebook can list the conversations had about a page: a pair of numbers,
not the block. [[note-conversations]].) Up to 12 notes are attached (`set_chat_notes`): by the person, and, since the
open note became the chat's context, automatically for the note open in the editor. The automatic attachment is made
by the window through the same `set_chat_notes` call (`ui/src/shared/chat_context.rs`, `Shell::follow_open_note`): the
chat follows the page, a note attached by hand is never taken off by it, and taking the open note off the chip keeps
it off until a different note opens. Nothing about it is new in the backend, so everything below holds. Each send re-reads them
from the database and adds a `[notes]` block (title and plain text of each, ~8,000 characters in
all, longest cut first) to the latest message, and `style::NOTES` to the system prompt. That
constant is the one place the chat is told what it is for while notes are attached: say what the
notes seem to circle, tentatively, ask one probing question at a time, never flatter, never write
their notes back at them, never mention the block. The owner decided that grounding the chat in
notes is wanted, so this *is* steering, on purpose, and only while the person has attached notes.
See [[chat-pipeline]].

`tests/chat_purity.rs` asserts: nothing recorded reaches the chat unless recall is on; with no notes
attached the request is unchanged; with notes attached the system prompt gains exactly
`style::NOTES`, the block is on the latest message only, and neither the turns, the journal, the
transcript nor the archived markdown contain it. So the test passes, but in the default configuration
recorded ideas do reach the chat. The doc at `chat/mod.rs` now says so. See [[drift-log]].

## Read next

[[chat-pipeline]] · [[extraction]] · [[reconciliation]] · [[store-and-schema]]
