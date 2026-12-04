---
title: MCP server (aigraph --mcp)
tags: [aigraph, backend, mcp, agents]
---

# MCP server — letting an outside agent read and add to the map

`aigraph --mcp` starts the app's own binary as a Model Context Protocol server: JSON-RPC over
stdin and stdout, **no window and no model loaded**. Agents such as Claude Desktop, Claude Code,
Cursor, Codex, Gemini CLI and VS Code can connect to it. They open the same SQLite file as the
app; WAL lets both be open at once. Stage invariant for anything added this way: it waits to be
read ([[invariants]] #10).

## Code

| Piece | Where |
|---|---|
| Entry point | `src-tauri/src/main.rs` — checks `--mcp` before anything else and calls `aigraph_lib::mcp::serve()` |
| Server loop and protocol | `src-tauri/src/mcp.rs` — `serve` (line ~61), `handle` (~89: `initialize`, `ping`, `tools/list`, `tools/call`), `error` |
| Tool list | `mcp.rs` — `tools()` (~119) |
| Tool dispatch | `mcp.rs` — `call(store, dir, name, args)` (~185) |
| Model request file | `mcp.rs` — `request_model`, `take_model_request`; read every 2 s by `commands::adopt_requested_model` |
| Info for the UI | `mcp.rs` — `mcp_info` (a command), `data_dir()` |
| Snippets the Agents page shows | `ui/src/components/agents.rs` — each snippet carries the real binary path |

## Protocol

- `initialize` answers with `serverInfo` name `aigraph` and the crate version.
- `tools/list` returns `tools()`.
- `tools/call` dispatches on `name` and returns the result, or an error object (`error(id, code, message)`).

## Tools (eight)

Descriptions and argument schemas are in `tools()`. Effect classes below.

| Tool | Effect | Notes |
|---|---|---|
| `search_ideas` | reads ideas | |
| `get_idea` | reads one idea | |
| `list_conversations` | reads conversations | conversations only: a note's hidden source session is not one |
| `get_conversation` | reads one conversation | by id; a note's source session can be read this way too (the ideas on the map cite it) |
| `map` | reads the map | |
| `add_note` | writes a conversation of the person's words, and its note | the note is listed and waits to be mapped |
| `import_conversation` | writes a conversation | filed the way an import is; it stays a conversation until the person presses Make note |
| `use_as_model` | asks the app to switch model (`claude`, `codex`, `gemini`) | a request file; the app adopts it within about 2 s, whether or not the window was open |

Rules the tools keep:

- Anything an agent adds is **never digested on its own**. What becomes an idea is still the person's
  call ([[session-and-journal]], [[extraction]]).
- `use_as_model` maps names to `LocalKind` values (`llm/detect.rs`).

## Adding a tool

See [[change-recipes]] recipe 5: an entry in `tools()` with a JSON Schema for `inputSchema`, a match arm
in `call()`, a test, and an update to this note. Keep the same error shape as the others.

## Tests

`mcp.rs` has one unit test. Coverage is thin. Add one per tool you change.

## Trying it by hand

Run the binary with `--mcp` from a real terminal, write newline-delimited JSON-RPC to stdin, and read
stdout. Start with `initialize`, then `tools/list`. Do not point it at the person's live database from
an agent sandbox on Windows; see [[settings-secrets-data]].

## Read next

[[tauri-contract]] · [[store-and-schema]]
