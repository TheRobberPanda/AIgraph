---
title: Backend code map (src-tauri)
tags: [aigraph, backend, map]
---

# Backend code map — `src-tauri/`

One line per file. Read the file's module doc comment (`//!` at the top) for the reasoning. Find a
symbol with Grep before opening a whole file; several files are very large.

Sizes (lines, approximate): `commands.rs` ~7,600 · `store/mod.rs` ~7,200 · `chat/mod.rs` ~890 ·
`extract/mod.rs` ~445 · `mcp.rs` ~356.

## Entry and wiring

- `src/main.rs` — binary entry. `--mcp` runs the MCP server; otherwise `aigraph_lib::run()`. Sets the
  WebKit DMA-BUF workaround on Linux.
- `src/lib.rs` — module list; `carry_over_old_data`; `run()` with the plugins, the `generate_handler!`
  command table, `setup` (state, recovery, idle ticker, MCP model adoption, queue requeue).
- `src/commands.rs` — every Tauri command body, `AppState`, `Active`/`Extractor` (the two model
  objects), the send, end, extract and reconcile drivers. See [[tauri-contract]].
- `src/settings.rs` — `Settings` and its nested types (`ModelChoice`, `Runtime`, `Preset`, `ChatStance`,
  `AnswerStyle`, `Theme`, `Layout`…). See [[settings-secrets-data]].
- `src/secrets.rs` — API keys in the OS keychain (service `dev.ideagraph.app`).
- `src/spell.rs` — `spell_suggest`, the note editor's spelling suggestions (Windows Spell Checking API through the
  `windows` crate; `Ok(None)` elsewhere), asked of one long-lived worker thread that `spell::warm` starts with the
  app. See [[tauri-contract]].
- `src/journal.rs` — the live conversation on disk, draft, filed copies, running marker. See
  [[session-and-journal]].
- `src/mcp.rs` — the MCP server (JSON-RPC over stdio). See [[mcp-server]].
- `src/intake.rs` — drop anything, get conversations: sniffs each input and files it. See
  [[export-import-intake]].

## Pipeline stages

- `src/chat/mod.rs` — the live conversation; purity rule; recall markers. See [[chat-pipeline]].
- `src/chat/style.rs` — the house voice constants (`SYSTEM_PROMPT`, `ORGANIZE_SYSTEM_PROMPT`), recall
  block text.
- `src/session/mod.rs` — `EndReason`, `ActiveSession`, boundaries and archiving.
- `src/session/transcript.rs` — `render`, `absolute`, `TurnSpan`: the one place a transcript is made.
- `src/session/import.rs` — roles and human detection for a conversation from another assistant.
- `src/extract/mod.rs` — `run`, `run_with_progress`; `Extraction`, `VerifiedIdea`, `Rejected`, `Phase`.
  See [[extraction]].
- `src/extract/prompt.rs` — extraction prompt and JSON schema (`RawIdea`, `RawDefinition`).
- `src/extract/verify.rs` — locating quotes; `Located`; `Rejection`.
- `src/extract/paragraphs.rs` — paragraph starts, located like quotes.
- `src/extract/replies.rs` — condensed assistant replies.
- `src/extract/style.rs` — house style appended to generating prompts.
- `src/extract/closing.rs` — book opening and closing (generated, marked).
- `src/extract/clash.rs` — the longer account of a contradiction.
- `src/reconcile/mod.rs` — `Verdict`, `Decision`, `Candidate`, `judge`, `outcome`, constants. See
  [[reconciliation]].
- `src/reconcile/policy.rs` — pure voting rules: `class_of`, `nli_vote`, `decide_pair`. No I/O.
- `src/reconcile/prompt.rs` — the language-model judge prompt for one pair.
- `src/reconcile/recall.rs` — candidate shortlist (embedding, shared words, recency).
- `src/embed/mod.rs` — sentence embeddings (`multilingual-e5-small`). See [[embeddings-and-nli]].
- `src/embed/nli.rs` — NLI cross-encoder, the second judge.
- `src/hierarchy/mod.rs` — the idea hierarchy's model side: the grouping prompt and its `MAIN:` line
  parser (`suggest_system`, `suggest_request`, `parse_proposals`, `MainProposal`), and the idea rating
  prompt (`rate_system`, `rate_request`; replies are read by `notes::rating::parse`, re-exported as
  `parse_ratings`). Not a pipeline stage: it only proposes and rates. See [[store-and-schema]]
  (the Idea hierarchy section), [[tauri-contract]] and [[invariants]] #25.

## Storage

- `src/store/mod.rs` — `Store`: every query and row struct. See [[store-and-schema]].
- `src/store/schema.rs` — schema, `migrate`, sync tracking triggers.
- `src/store/notes.rs` — note rows, conversation-to-note sync, and the reading and rating queries.
- `src/store/note_maps.rs` — the map is made from notes: a note's hidden source session (`map_note`,
  `map_notes`), the status index, keeping the log in step with the note, `drop_note_source`. Pure half:
  `src/notes/mapping.rs`.
- `src/store/hierarchy.rs` — main ideas: `create_main_idea`, `link_ideas`, `unlink_ideas`, the cycle
  check, `groupable` (what a grouping request may send), `ideas_to_rate`, `set_idea_quality`, and the
  bin helpers (`links_of`, `restore_links`, `move_links`). Tests in `store/hierarchy/tests.rs`, one
  per hazard in [[store-and-schema]]. The guards that keep main ideas out of the pipeline are in
  `store/mod.rs` beside each query (search for `kind = 'extracted'`).

## Model access

- `src/llm/mod.rs` — `ChatProvider` and `IdeaExtractor` traits; `LlmError`; `ChunkKind`. See
  [[llm-providers]].
- `src/llm/types.rs` — `Role`, `Message`, `ChatRequest`, `RawIdea`.
- `src/llm/detect.rs` — `LocalKind`, port probing for local servers.
- `src/llm/openai_compat.rs` — OpenAI-compatible chat (LM Studio, llama.cpp, OpenAI, OpenRouter, Groq).
- `src/llm/ollama.rs` — Ollama, the local default. `DEFAULT_HOST`.
- `src/llm/anthropic.rs` — Anthropic Messages API over HTTP.
- `src/llm/embedded.rs` — the app's own `llama-server` child process; `EMBEDDED_HOST`.
- `src/llm/claude_cli.rs` — the `claude` command-line tool as a provider. Never the default.
- `src/llm/cancel.rs` — stop tickets and the watermark.
- `src/llm/meter.rs` — measured tokens and rates from llama.cpp timings.
- `src/llm/pulse.rs` — is a read still going: how much came back, and when the last of it did.
- `src/llm/wire.rs` — per-second buckets for the debug log.

## Notes, documents and output

- `src/notes/mod.rs` — note body grammar, sanitiser, plain and markdown views, AI prompts and reply
  cleaning. See [[notes-subsystem]].
- `src/notes/reading.rs`, `styles.rs`, `edits.rs`, `rating.rs`, `terms.rs`, `title.rs`, `tidy.rs` (the Editor menu's punctuation rules and its check; `polish.rs` has the pipeline) — what the model is asked about notes
  (what they point at, a look for a page, a rating, coined terms, a title for an unnamed note), each with its reply parser and
  checks; `text.rs` is what they share. Commands in `commands.rs`, section "Notes". The commands
  for main ideas (`create_main_idea`, `link_ideas`, `unlink_ideas`, `suggest_main_ideas`,
  `rate_ideas`, `rate_idea`) are in the section "Idea hierarchy", after "Notes".
- `src/compose/mod.rs` — folder-wide model context for Make and Ask. Reads conversations, not ideas.
- `src/compose/helper.rs` — writes a Make instruction from an example of the result.
- `src/book/mod.rs` — a folder's ideas set as a book (PDF, A5).
- `src/writer/mod.rs` — the book writer (beta): chapter-at-a-time writing in the person's voice.
- `src/writer/typeset.rs` — a written book set for print.
- `src/export/mod.rs` — format dispatch for what a model wrote.
- `src/export/markdown.rs` — the narrow markdown reader every export starts from.
- `src/export/pdf.rs` — A4 report or essay as PDF.
- `src/export/ooxml.rs` — Word documents and slide decks as hand-written OOXML.
- `src/export/vault.rs` — the Obsidian vault export (`file_stem`, `build`).

## Speech and voice

- `src/stt/mod.rs` — speech recognition (Parakeet TDT via sherpa-onnx).
- `src/stt/parakeet.rs` — the Parakeet recogniser.
- `src/stt/capture.rs` — microphone capture, silence detection, transcription on its own thread.
- `src/stt/capture_android.rs` — dictation on the phone.
- `src/stt/model.rs` — fetching and locating the speech models, and `download`, the one function every download
  in the app goes through (resume by `Range`, pause, cancel; see [[downloads]]).
- `src/downloads.rs` — the list of downloads in flight, and the pause / resume / cancel switches they obey.
- `src/tts.rs` — reading a reply aloud in a downloaded voice; the system voice is the fallback.

## Tests and examples

- `tests/chat_purity.rs` — the chat carries only the person's words and the house voice (recall off).
- `tests/reconcile_fixtures.rs` — live pair-judge cases (ignored).
- `tests/real_session.rs` — extraction on a copy of a real archived session (ignored).
- `tests/speech.rs` — speech round trip with the real model (ignored; downloads about 488 MB).
- `tests/downloads.rs` — pause, resume, cancel and partial-file resumption against a local HTTP server that
  supports `Range`. No network.
- `tests/lmstudio_live.rs`, `tests/openrouter_live.rs` — live model tests (ignored; the OpenRouter one
  spends money).
- `examples/engine_probe.rs` — grade pairs from a TSV; calibrate the NLI judge.
- `examples/import-claude.rs` — one-off Claude JSONL import (app closed).
- `examples/voice-previews.rs` — render the sample line for each voice.

## Build inputs

- `Cargo.toml` — crate `aigraph` (bin) and `aigraph_lib`. Key dependencies: `tauri` 2, `rusqlite` 0.32
  (bundled), `reqwest` (rustls), `tokio`, `keyring`, `printpdf`, `ttf-parser`.
- `build.rs`, `tauri.conf.json`, `tauri.windows-bundle.conf.json`, `capabilities/default.json` — Tauri
  build and permissions.
- `.cargo/config.toml` — rpath for the speech libraries on Linux.
- `rustfmt.toml` — formatting.
- `assets/fonts/` — Noto Serif (book typesetting).
