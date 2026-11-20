---
title: Notes (the notebook)
tags: [aigraph, backend, notes, ui]
---

# Notes — the notebook, the app's home screen

Pages the person writes. The model's words are marked and only ever inserted, never written over
the person's. A conversation becomes a note once and is never rewritten from the transcript
afterwards. See [[invariants]] #11.

## Code

| Piece | Where |
|---|---|
| Body grammar, sanitiser, plain-text and markdown views, AI prompts and reply cleaning | `src-tauri/src/notes/mod.rs` |
| Rows: list, get, create, save, archive, conversation → note | `src-tauri/src/store/notes.rs` |
| Mirror file: `<app data>/notes/<id>.md` with AI spans as `<ai>…</ai>` | `notes/mod.rs` `write_mirror`, `to_markdown` |
| Commands | `commands.rs` (end of file): `list_notes`, `get_note`, `create_note`, `save_note`, `archive_note`, `sync_session_notes`, `note_ai`, `note_suggest_prompts` |
| Event | `notes:changed` (constant `NOTES_CHANGED` in `ui/src/shared/notes.rs`) |
| UI | `ui/src/components/notes.rs` (list, contenteditable page, selection menu, Continue button), `ui/src/shared/notes.rs` (types, wrappers, list label, filter, AI paragraph html), `src/styles/notes.css` |

## Body grammar

Exactly this HTML subset, enforced **on save in the backend** (`sanitise`), and read by one parser for
everything (`to_plain`, `to_markdown`, previews, model context):

- blocks: `p`, `h1`, `h2`, `h3`, `blockquote`
- inline: `em`, `strong`, `br`, and `<span class="ai">` for words the model wrote
- everything else is removed before storage. Bodies come from a webview and from pasted web pages, so
  this is a security boundary. The tokenizer is kept small on purpose; no new crates.

The editor (`contenteditable`) writes and reads exactly this subset, driven through `execCommand`
(the `web-sys` features list includes `ClipboardEvent` and `HtmlDocument` for it).

## Where AI text comes from

- `note_ai` takes a request about the selected text (`notes::system`, `notes::request`), and the reply
  is cleaned (`clean_reply`) before it is inserted as `<span class="ai">`. It is inserted, not written
  over, so the person's text is never changed by it.
- `note_suggest_prompts` offers prompts to use with a note (`suggest_system`, `suggest_request`,
  `parse_prompt_lines`, with `fallback_prompts` when the model gives nothing usable).
- A conversation becomes a note with `sync_session_notes`: `conversation_body` renders its turns as a
  body, once. Filing an idle conversation calls the same sync (`commands::sync_notes`, from the idle
  ticker in `lib.rs`). It is never rewritten from the transcript afterwards.

## Notes are not the map

A note is writing the person keeps. It does not produce ideas or quotes by itself. Making ideas from a
conversation is extraction ([[extraction]]), and that works from transcripts, not from notes.

## Tests

`notes/mod.rs` has 43 unit tests (the sanitiser has most of them). `store/notes.rs` has 18.
`ui/src/shared/notes.rs` has 12.

## Read next

[[tauri-contract]] · [[store-and-schema]] · [[styles-and-classes]]
