---
title: Architecture
tags: [aigraph, architecture]
---

# Architecture

AIgraph is a desktop app (Tauri v2) for thinking out loud. The person talks to a
model, and a conversation becomes a note. **The map is made from notes, not
conversations**: when the person asks to map their notes, another model reads the
notes' words, pulls out the ideas, and every idea becomes a node on a map linked to
the exact words it came from (through a hidden source session per note, a log of what
was mapped: [[notes-subsystem]]).
Everything is local by default; a cloud provider receives data only when one is
chosen.

Stack: Rust backend (`src-tauri/`), Rust UI compiled to WASM with Leptos 0.8 `csr`
(`ui/`), SQLite via `rusqlite` (bundled), a thin Vite shell (`src/`). No React, no
TypeScript UI code, no JS UI libraries.

## Processes

| Process | Entry | What runs |
|---|---|---|
| Tauri app | `src-tauri/src/main.rs` → `aigraph_lib::run()` (`lib.rs`) | `AppState` (commands.rs), SQLite, background loops, IPC |
| Webview | `index.html` → `src/main.ts` → `src/wasm/aigraph_ui.js` → `mountApp` | The whole interface |
| `llama-server` child | `llm/embedded.rs`, `127.0.0.1:8127` | Optional embedded chat model, OpenAI-compatible HTTP |
| MCP server | `aigraph --mcp` (same binary, `main.rs`) → `mcp::serve()` | JSON-RPC on stdin/stdout, no window, no model; shares the SQLite file (WAL) |

Background loops started in `lib.rs` `setup`:

- every 60 s: idle check → `end_session_inner(EndReason::Idle)` archives a quiet
  conversation, emits `session:archived` and `notes:changed`. No note is made of it
  ([[note-conversations]]). Reading it back is never automatic.
- every 2 s: `commands::adopt_requested_model` (an MCP agent can ask to be the model;
  the request is a file, so it lands even when the window was closed).
- on start: `commands::recover_live` files anything left open by a crash, before the
  window appears. Unextracted sessions are requeued but not started.

## Pipeline

```mermaid
flowchart LR
  U[Person types] --> CH[chat/ live conversation]
  CH -->|journal every change| J[(journal/live.json)]
  CH -->|Done / idle / quit| S[session/ archive]
  S --> EX[extract/ quotes verified]
  EX --> RC[reconcile/ new, merge, or conflict]
  RC --> EM[embed/ vectors + NLI]
  RC --> ST[(store/ SQLite)]
  EX --> ST
  ST --> UI[ui/ map, ideas, review]
  ST --> NT[notes/ notebook]
  ST --> EXP[export/ book, PDF, vault]
```

Stage invariants (see [[invariants]]):

- `chat/` — the conversation is provably unsteered.
- `session/` — boundaries and archiving; nothing is lost.
- `extract/` — transcript → proposed ideas → verified; no quote is kept unless it is
  found verbatim in the transcript.
- `reconcile/` — new idea, or change to an existing one; under-merge, never over-merge.
- `embed/` — local vectors for shortlisting and layout; never leaves the machine.
- `store/` — SQLite plus markdown the person owns; no lock-in.

## Who may talk to whom

- The UI calls the backend **only** through Tauri commands (`ui/src/tauri.rs` →
  `invoke`) and listens only to named events. It never touches the store. See
  [[tauri-contract]].
- Commands live in `src-tauri/src/commands.rs`. Thin `#[tauri::command]` wrappers call
  `*_inner` functions where logic is shared with background loops.
- Every stage that calls a model gets its own provider object. Chat and extraction are
  two traits and never share a context (`llm/mod.rs`). See [[llm-providers]].
- Model output is never trusted for offsets. Positions are computed in Rust from the
  real transcript. See [[extraction]].
- Generated text (Make, Ask, book, note AI) is read back to the person and never joins
  the map. See [[export-import-intake]] and [[notes-subsystem]].

## Data on disk

Under the app data directory (Windows: `%APPDATA%\app.aigraph`). Full listing in
[[settings-secrets-data]].

- `aigraph.db` — SQLite, the map and everything derived from it ([[store-and-schema]]).
- `settings.json` — plain, readable settings. Never keys.
- `transcripts/` — plain markdown transcripts the person can open without the app.
- `journal/` — the live conversation, typed-but-unsent draft, filed journals
  ([[session-and-journal]]).
- `conversations/` — readable copies of conversations, the place to look after a crash.
- `notes/<id>.md` — markdown mirror of each note; AI spans as `<ai>…</ai>`.
- `models/`, `llm/`, `embeddings/` — downloaded weights and the llama.cpp engine.
- API keys — OS keychain, never on disk in plain text ([[settings-secrets-data]]).

## Naming history

The app was called Idea Graph. `lib.rs` `carry_over_old_data` copies the old database
and settings once, into an empty data directory, from `dev.ideagraph.app`. The Tauri
identifier is now `app.aigraph`. The keychain service is still `dev.ideagraph.app`
(`secrets.rs`); do not rename it, or every saved key disappears.

## Read next

[[invariants]] · [[tauri-contract]] · [[backend-code-map]] · [[ui-architecture]]
