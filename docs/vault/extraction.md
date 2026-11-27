---
title: Extraction (reading back)
tags: [aigraph, backend, extract]
---

# Extraction — transcript in, verified ideas out

Stage invariant: **no unverified quote**. A model may propose an idea and a quote; the app
keeps the idea only if the quote is found verbatim in the transcript. The model's offsets are
never used. See [[invariants]] #2–#5.

## Code

| Piece | Where |
|---|---|
| Driver: `run`, `run_with_progress`, result types (`Extraction`, `VerifiedIdea`, `VerifiedDefinition`, `Rejected`, `Phase`) | `src-tauri/src/extract/mod.rs` |
| Prompt and output contract (JSON schema, field order is load-bearing) | `extract/prompt.rs` |
| Locating quotes; `Located`; `Rejection` | `extract/verify.rs` |
| Paragraph starts, not rewritten prose | `extract/paragraphs.rs` |
| Condensing long assistant replies (reply stays untouched underneath) | `extract/replies.rs` |
| House style appended to every generating prompt (prohibitions) | `extract/style.rs` |
| Opening and closing of a book (one call, from ideas alone, marked generated) | `extract/closing.rs` |
| Long account of a contradiction, on request; names the conflict only | `extract/clash.rs` |
| Command layer: `extract_session`, `extract_session_inner` (around line 1938), `extract_now`, `reextract_session`, `reextract_all`, `stop_digest`, `extraction_progress`, `extraction_trouble` | `src-tauri/src/commands.rs` |
| Model access for extraction | [[llm-providers]] — `IdeaExtractor` trait |
| Ideas then go to reconciliation | [[reconciliation]] |
| UI | `ui/src/components/queue.rs`, `ui/src/app/read_button.rs`, `ui/src/components/deep.rs` (idea files), `ui/src/components/source.rs` (click-to-source) |

## What is read: notes, through a source session

The map is made from notes ([[notes-subsystem]] "The map is made from notes"). Extraction is unchanged, and
still reads a **session**; the session it reads is a note's hidden source session (`sessions.kind = 'note'`),
whose turns are the note's mapped paragraphs. Only such sessions are queued (`pending_extraction`); a
conversation reaches the map through the note it became and is never queued or read on its own. Ideas already
read from conversations keep their evidence untouched. Because a source session only grows at the end (turns
are appended by `write_extension`, the code that continues a conversation), a second read takes only the
turns after `digested_turns`, and every quote is still checked verbatim against the turn it came from
([[invariants]] #2-#4). A note's session title is the note's and is locked, so a read never renames it.
Mapping itself calls no model.

## Pipeline for one session

1. **Load.** The session's turns, with forks resolved to the main path (`journal::main_turns`).
   The transcript is rendered once by `session::transcript::render`, which gives each turn a
   `TurnSpan` in the whole transcript.
2. **Ask** (`Phase::Asking`). The extractor is asked for ideas as JSON. Each item carries a
   claim and a quote, and the prompt names the output contract. No offsets are requested.
3. **Verify** (`Phase::Verifying`). Each quote is searched in the turn it came from. Found: the
   idea becomes a `VerifiedIdea` with a `Located` range (relative to the turn). Not found: the
   idea goes to `rejected` with a reason.
4. **Retry** (`Phase::Retrying`), if some quotes could not be traced. The model is asked again
   with those quotes named. `Extraction.retried` records it. This roughly doubles the time on a
   local model, which is why the UI says so.
5. **Definitions.** Things the person has said words mean are verified the same way, against
   USER lines only (`VerifiedDefinition`). Saved with `replace_definitions`.
6. **Paragraphs.** The model names where paragraphs start in a long turn; the starts are located
   like quotes. Stored in `turn_paragraphs`. The text is never edited.
7. **Replies.** Long assistant replies get a short version (`reply_digests`). The original stays
   beneath it.
8. **Title and category.** A short title (`set_session_title_ai`), subtags
   (`set_session_subtags`) and a category are suggested. The category is only filed when it is
   one of the folder's guessable categories (`guessable_categories`).
9. **Save.** Ideas go to reconciliation one at a time ([[reconciliation]]). Each survivor writes
   `evidence` rows with byte ranges relative to `turns.text`. The session's extract state moves to
   `done` (or back to `pending` with an error message).

Progress is emitted as `extraction:progress` with a snapshot (phase, counts, pending). The UI
reads it in the read button and in the queue. The store lock is not held during the model call.

## What extraction never makes

An idea made by extraction always has a verified quote. A **main idea** (a synthesis held over other
ideas, see [[store-and-schema]]) has none, is never produced by a read, and is never touched by one:
the re-read cleanup (`clear_extraction`, "retire what the earlier read left") archives only
`kind = 'extracted'` ideas, so a main idea is not archived when its sparks lose their evidence. Its
sparks that are archived stay held, and come back under it when a read supports them again. The model
that proposes main ideas (`suggest_main_ideas`) is not this stage and is not asked for quotes.

## Evidence offsets — the one rule that must not break

- `evidence.start_byte` / `end_byte` are relative to the **turn's** text.
- Absolute position in the transcript = `turn.start + located.start`, computed with
  `transcript::absolute`. Never add them by hand.
- Two frames, one place to convert. Mixing them makes a dot highlight the wrong sentence with
  full confidence.

## Settling and deepening

- `explain_contradiction` asks once for the longer account and keeps it (`clash.rs`).
- `deepen_contradiction` (`commands.rs`, around line 3518) takes a further pass at a contradiction.
- `answer_turn` replies to the AI's notes on a turn (`dispute_answers`), and
  `session_dispute_answers` covers the whole conversation.
- `resolve_relation` records the outcome as an **addendum** (`addenda` table), shown in brackets
  after the claim. The app never says which side is right.

## Quality

- The drop rate is the number the prompt exists to move. Measure before and after a prompt
  change: `src-tauri/examples/engine_probe.rs` for pairs, `src-tauri/tests/real_session.rs`
  (ignored, works on a copy of the live database), `src-tauri/tests/openrouter_live.rs` (ignored,
  spends money).
- Unit tests: `verify.rs` (12), `prompt.rs` (10), `paragraphs.rs` (6), `replies.rs` (3),
  `style.rs` (3), `closing.rs` (4), `clash.rs` (2), `extract/mod.rs` (4).

## Read next

[[reconciliation]] · [[llm-providers]] · [[store-and-schema]]
