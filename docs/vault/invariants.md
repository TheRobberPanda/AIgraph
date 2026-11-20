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
| 1 | **The chat is unsteered.** The request carries only the person's own turns and fixed text: one of two house-voice prompts, or with the default stance only a navigation marker and a language line. No persona, no extraction instructions. Recall is the one switchable exception (see below). | `chat/mod.rs` (`Conversation`), `chat/style.rs` | `src-tauri/tests/chat_purity.rs` |
| 2 | **Quotes are verbatim or dropped.** A model's quote must be found in the real transcript or the idea is discarded. Never guessed. | `extract/verify.rs`; `RawIdea` has no offset fields | `verify.rs` unit tests |
| 3 | **Model offsets are never trusted.** Positions are computed in Rust. | `extract/verify.rs`, `session/transcript.rs` | verify tests; `tests/real_session.rs` (ignored, live) |
| 4 | **One place renders the transcript.** Text and offsets are produced together, once. Two offset frames are never mixed: turn-relative bytes on `evidence`, absolute = `turn.start + located.start` via `transcript::absolute`. | `session/transcript.rs` (`render`, `absolute`) | transcript tests |
| 5 | **Paragraphing never edits the text.** The model names paragraph opening words; those are located like quotes. | `extract/paragraphs.rs` | paragraphs tests |
| 6 | **Under-merge, never over-merge.** A wrong merge misrepresents someone silently; a duplicate is visible. Low confidence falls back to `Distinct`. | `reconcile/policy.rs` (thresholds), `reconcile/mod.rs` | policy tests (17); `tests/reconcile_fixtures.rs` (live, ignored) |
| 7 | **An LLM vote alone never changes the map** (except a sure walk-back, which only links). The NLI judge must agree; uncertain pairs go to the review queue. | `reconcile/policy.rs` `decide_pair` | policy tests |
| 8 | **Nothing is lost.** Sessions archive, never discard. Ideas are archived, not deleted, when evidence goes. Merges keep `merged_into` and `idea_merges` so they can be undone. Trash is recoverable. Journals move to `filed/`, never deleted. | `session/mod.rs`, `store/schema.rs`, `journal.rs` | journal tests |
| 9 | **Written before asked.** A sent message is on disk before the model is called; every change to the live conversation is saved atomically (temp file, flush, rename). | `journal.rs`, `commands.rs` `send_message` | journal tests |
| 10 | **Nothing is read back on its own.** Idle archiving files a session; reading (extraction) waits for the person, except for sessions interrupted mid-extraction that are requeued. Imports and MCP-added material wait "to be read". | `lib.rs` setup, `session/mod.rs`, `mcp.rs` | manual; `commands.rs` queue code |
| 11 | **The model never writes over the person's words.** In notes, model text is `<span class="ai">` and only inserted. A conversation becomes a note once (`sync_session_notes`) and is never rewritten from the transcript. | `notes/mod.rs`, `store/notes.rs` | notes tests (43) |
| 12 | **Generated output never joins the record.** Make outputs, Ask answers, book chapters, PDFs, slides are not ideas, quotes or map nodes. | `compose/mod.rs`, `export/mod.rs`, `writer/` | module docs; review |
| 13 | **Local by default.** Embeddings never leave the machine. Extraction defaults to Ollama. Only a chosen cloud provider sends data out. | `embed/mod.rs`, `llm/ollama.rs`, `settings.rs` | review |
| 14 | **Keys never in `settings.json`.** Desktop: OS keychain. Android: a file in the sandboxed app directory. | `secrets.rs` | review |
| 15 | **The command contract is shared.** Name, argument keys, and return shape must match `commands.rs` and the wrapper in `ui/src/shared/`. Change both sides together. | `lib.rs` `generate_handler!`, `ui/src/shared/*.rs` | `cargo test` in `ui/` (shared), review |
| 16 | **Hot store reads use `prepare_cached`.** | `store/mod.rs` (21 call sites) | review |
| 17 | **CSS class names are a contract.** `ui/` markup uses the same class names as `src/styles*.css`. Renaming in Rust breaks the look silently. | `ui/src/components/*`, `src/styles*.css` | visual check; [[styles-and-classes]] |
| 18 | **Escape is layered.** A panel inside `Sheet` adds no Escape handler of its own. | `ui/src/shared/escape.rs`, `kit.rs` | review |
| 19 | **Nothing outlives its component.** Window listeners, timers, animation loops and signals read after disposal are bugs. Use `on_cleanup`, `listen_scoped`, `listen_dom`, and `try_set` inside async blocks. | `ui/src/local.rs`, `ui/src/tauri.rs` | review; `ui/PORTING.md` |
| 20 | **The store lock is never held across a model call.** It is a `tokio::sync::Mutex` on `AppState`. | `commands.rs` (see the comment above `extract_session_inner`'s progress block) | review |
| 21 | **Engine version bumps re-check everything.** `reconcile::ENGINE_VERSION` marks ideas; bumping it queues a background sweep. | `reconcile/mod.rs`, `store/schema.rs` `engine_version` | `engine_sweep` command |
| 22 | **`wasm-bindgen` is pinned `=0.2.130`** and must equal the installed CLI. Bump both together. | `ui/Cargo.toml`, `npm run build:ui` | CI installs the CLI at that version |
| 23 | **No new crates without a reason.** The reason goes in the module doc comment. | `Cargo.toml` files | review |

## Recall is the one exception to invariant 1

`Settings.recall` defaults to **true** (`settings.rs`, `impl Default for Settings`).
When on, `commands.rs` `choose_recall` attaches up to `RECALL_LIMIT` (200) recent ideas
from the current folder to each message, as titles and claims, under a fixed
`[earlier ideas]` block (`chat/style.rs` `RECALL`). The reply may cite them with
`[[recall:N]]` markers; these are parsed (`chat::recall_ids`) and stripped from stored
text (`chat::strip_markers`).

`tests/chat_purity.rs` asserts that nothing recorded reaches the chat *unless recall is
on*. So the test passes, but in the default configuration recorded ideas do reach the
chat. The doc at `chat/mod.rs` still says "no retrieved context". This contradiction is
recorded in [[drift-log]]. Confirm intent before changing either side.

## Read next

[[chat-pipeline]] · [[extraction]] · [[reconciliation]] · [[store-and-schema]]
