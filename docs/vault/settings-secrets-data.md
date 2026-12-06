---
title: Settings, keys and data on disk
tags: [aigraph, backend, settings, data]
---

# Settings, keys and the data directory

Where the app keeps things, what is in `settings.json`, and what must never end up there.
See [[invariants]] #8, #14.

## The data directory

Tauri's app data directory for identifier `app.aigraph`. On Windows that is `%APPDATA%\app.aigraph`.

```
aigraph.db              SQLite: the map and everything derived from it     (store-and-schema)
settings.json           plain, readable settings — never keys              (this note)
transcripts/            plain markdown transcripts, the archive            (session-and-journal)
journal/                live.json, draft.txt, running, filed/              (session-and-journal)
conversations/          readable copies of conversations                   (session-and-journal)
notes/<id>.md           markdown mirror of each note, AI spans as <ai>     (notes-subsystem)
models/                 downloaded models (speech, NLI, etc.)              (embeddings-and-nli)
                        an unfinished download sits beside its target as    (downloads)
                        <name>.partial plus <name>.partial.etag
embeddings/             embedding model files                              (embeddings-and-nli)
llm/                    the llama.cpp engine build                         (llm-providers)
```

`carry_over_old_data` (`lib.rs`) moves an old `dev.ideagraph.app` install across once: it copies the
database and settings, and renames the big folders where it can. It only acts when the new directory
has no `aigraph.db` yet.

**Windows note (from `AGENTS.md`):** inspect or change this directory from a real terminal, not from an
agent's sandboxed shell. The sandbox's view of `%APPDATA%` is virtualised and can show stale or
missing files.

## settings.json

`src-tauri/src/settings.rs`, struct `Settings`. Loaded from and saved to `settings.json` next to the
database. Every field has a serde default, so an old file still loads. The defaults are in
`impl Default for Settings` (around line 749). The `Settings` file is "deliberately plain" so a person
can read, edit and copy it.

Fields by area (grep the field name in `settings.rs` for the type and default):

- **Look and language:** `theme` (default `Auto`), `ui_scale`, `accent`, `language`, `layout`,
  `show_timing`, `ai_tint_kept` (default `true`; Settings, Appearance: accepted words of the model's keep a dimmed
  accent tint. A file written before the default changed is turned on once, by `ai_tint_rebased`. The UI puts `data-ai-tint` on `<html>` where it applies the accent, `apply_ai_tint`),
  `show_markers` (default `true`; Settings, Appearance: the signs beside a note, made from a conversation and how
  much is on the map. Off puts `data-markers="off"` on `<html>`, `apply_markers`, and the stylesheet hides them).
- **Window:** `tauri.conf.json` has `"create": false` on the `main` window; `lib.rs` setup builds it from that
  config with `enable_clipboard_access()` (the note editor's Paste reads the clipboard), after `app.manage`.
  A new window setting still goes in the config.
- **Filing:** `auto_file`, `idle_minutes`, `transcripts_dir`, `current_folder`, `rail_recent_count`.
- **Rail:** `rail_convs_per_note` (u32, default 2: how many conversations the Notes list shows under each note
  before "more"; 0 shows none; Settings, Layout, offers Off, 2, 4, 8 and All, which is stored as 1000;
  [[note-conversations]]). Read by the rail live, off `settings:changed`.
- **Models:** `chat` and `extraction` (`ModelChoice`: kind, host, model), `runtime` (`Runtime`: GPU
  layers, context, threads, sampling, KV cache, draft model…), `router_routes` (model to route map,
  see the field doc).
- **Chat:** `recall` (default `true`; see [[invariants]]), `reasoning`, `reasoning_auto`, `chat_stance`,
  `answer_styles`, `helper`, `helper_asks_first`, `digest_talks`.
- **Notes:** `auto_title` (default `true`; the model names an unnamed note after a minute of quiet,
  `note_auto_title`; turned on and off by "Name notes automatically" in Settings, Conversation, Notes; the
  empty title's placeholder follows it). See [[notes-subsystem]] "Automatic titles".
- **Presets:** `presets` (Make instructions, `Preset` with `format`), `ask_presets`.
- **Voice:** `call_mode`, `voice`, `voice_id`, `call_silence_seconds`, `mic_timeout_seconds`.
- **Map:** `map_spread`, `map_family_repulsion`, `map_lock_nodes`, `advanced_swap`, `learning_mode`,
  `show_explanations`, `ask_why`, `quick_tune`.
- **Notices:** `show_crash_notice` (the saved-work reminder after a sudden closure, [[session-and-journal]]),
  `ui_scale_rebased`, `context_rebased`, `ai_tint_rebased` (migration flags; see the field docs).

`Settings.recall` changes what the chat sees; read [[chat-pipeline]] before changing its default.

## Secrets

API keys live in the OS keychain, through the `keyring` crate, under service `dev.ideagraph.app` and one
account per provider (`secrets.rs`). The service name is the old product name on purpose: renaming it
makes every saved key disappear.

- Never write a key to `settings.json`, a log line, a transcript or a note.
- Android has no keychain the crate can reach, so on the phone keys live in a file in the app's private
  directory, which Android sandboxes and encrypts at rest. Still never in `settings.json`.
- Commands: `key_status`, `set_anthropic_key`, `clear_anthropic_key`, `set_openrouter_key`,
  `clear_openrouter_key`. The UI shows whether a key exists, not its value.

## Changing a setting

[[change-recipes]] recipe 7. Add a serde default so old files load. Update this note when the
setting changes behaviour.
