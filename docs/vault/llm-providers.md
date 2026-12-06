---
title: Model providers and runtime
tags: [aigraph, backend, llm]
---

# Model providers and runtime

How the app talks to models. Two traits, deliberately separate, and every stage gets its own
object. See [[invariants]] #1, #13, #14, #20.

## Traits (`src-tauri/src/llm/mod.rs`)

- `ChatProvider` — carries the person's conversation and nothing else. Used by [[chat-pipeline]].
- `IdeaExtractor` — runs over one archived transcript in its own context. Used by [[extraction]]
  and [[reconciliation]].

They never share a context. The chat's `Active` provider and the extraction `Extractor` are
separate `Arc`s in `commands.rs`, even when both point at one server.

Shared shapes: `llm/types.rs` (`Role`, `Message`, `ChatRequest`, `RawIdea`), `llm/wire.rs` (what
came back, second by second), `llm/meter.rs` (llama.cpp timings), `llm/pulse.rs` (how much came
back and when the last of it did), `llm/cancel.rs` (stop tickets).

## Providers

| File | Serves | Default address / notes |
|---|---|---|
| `llm/ollama.rs` | Ollama. Local default, used for chat **and** extraction defaults | `http://127.0.0.1:11434` (`DEFAULT_HOST`) |
| `llm/openai_compat.rs` | Anything speaking `/v1/chat/completions`: LM Studio, llama.cpp, OpenAI, OpenRouter, Groq | LM Studio `http://127.0.0.1:1234/v1` (`LM_STUDIO_HOST`). Key attached when present |
| `llm/anthropic.rs` | Anthropic Messages API over raw HTTP (no official Rust SDK). Keeps thinking blocks, structured outputs, the refusal stop reason | keys in keychain |
| `llm/embedded.rs` | The app's own `llama-server` child process, OpenAI-compatible | `http://127.0.0.1:8127` (`EMBEDDED_HOST`) |
| `llm/claude_cli.rs` | The `claude` command-line tool, for people with a Claude subscription and no API key | Never the default. The module doc says plainly that this rides a subscription intended for interactive use |

`LocalKind` (`llm/detect.rs`) names the kinds, including the agent CLIs (`Codex`, `GeminiCli`,
`ClaudeCli`) that the MCP `use_as_model` tool can request. `detect.rs` probes the known local ports
so the app works without configuration. Settings can override.

Every program the app starts on Windows (`claude`, `codex`, `gemini`, `llama-server`, `taskkill`)
goes through `llm::quiet_command`, which sets `CREATE_NO_WINDOW`; a bare `Command::new` flashes a
console window in the release build. Whether an agent CLI is installed is remembered for 60 s
(`ClaudeCli::has`), because the model picker's Local tab calls `detect_local` every 4 s.

Why a subprocess for the embedded model (`embedded.rs` doc): the quantisation format moves faster
than Rust bindings; GPU backends stay out of the build; a crash of the model is not a crash of the
app; and `llama-server` already speaks the API `openai_compat` drives.

## Settings

- `ModelChoice` (`settings.rs`) — `kind`, `host`, `model`. Two of them: `chat` and `extraction`.
- `Runtime` — GPU layers, context length, threads, parallel slots, batch sizes, KV cache type, flash
  attention, temperature, top-p, top-k, repeat penalty, draft model, Ollama context. Each has a
  default in `settings.rs`. The embedded server's `-c` is the context length **clamped to what the model was
  trained for** (read from the GGUF header, `trained_context` / `fit_context`): the slider offers up to 256K for any
  model, and a 128 GPU-layer, 256K setting on an 8B model once reserved some 20 GB of KV cache and froze the machine.
- `reasoning` / `reasoning_auto`. Reasoning models are avoided for the read-back step.
- OpenRouter: `openrouter_catalog`, `openrouter_endpoints`, `openrouter_measure`, and the route picker
  (`ui/src/components/route_picker.rs`).

## Keys

Stored in the OS keychain through `secrets.rs`. Commands: `key_status`, `set_anthropic_key`,
`clear_anthropic_key`, `set_openrouter_key`, `clear_openrouter_key`.
## Cancel, metering, and "is it alive"

- Every streaming call takes a ticket from `llm/cancel.rs`. Stop sets a watermark: every ticket
  issued so far is cancelled, later ones are not. Dropping the response body closes the connection,
  which is what actually stops llama.cpp.
- `meter.rs` reads the timings llama.cpp reports, so the app can say how many tokens were read and
  written, and at what rate.
- `pulse.rs` answers "how far along, is it alive" for the queue. `wire.rs` keeps per-second buckets
  for the debug log (the pulse icon in the top bar).

## Tests

- `openai_compat.rs` — 23 unit tests. `anthropic.rs` — 1.
- Live tests, `#[ignore]`d: `tests/lmstudio_live.rs`, `tests/openrouter_live.rs`. Run with
  `IDEA_GRAPH_MODEL=<model> cargo test -- --ignored`. The OpenRouter one needs a key and costs money.

## Read next

[[chat-pipeline]] · [[extraction]] · [[settings-secrets-data]]
