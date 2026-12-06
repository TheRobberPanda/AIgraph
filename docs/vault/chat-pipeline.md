---
title: Chat pipeline
tags: [aigraph, backend, chat]
---

# Chat pipeline

The live conversation between the person and the chat model. Stage invariant: the chat is
**unsteered** by default — it carries the person's own words and fixed text, nothing built from
extraction. Two switches the person controls add to that for the latest message only: recall and
attached notes. See [[invariants]] #1 and the exceptions in the same note.

## Code

| Piece | Where |
|---|---|
| Conversation state (turns, system prompt, recall block, notes block, `awaits_reply_to`) | `src-tauri/src/chat/mod.rs` — `Conversation` (`set_recall`, `set_notes`, `outgoing_messages`, `to_request`) |
| House voice and the fixed paragraphs | `src-tauri/src/chat/style.rs` — `SYSTEM_PROMPT` (argues), `ORGANIZE_SYSTEM_PROMPT` (doesn't), `CONNECT_SYSTEM_PROMPT`, `RECALL`, `RECALL_ATTACHED`, `NOTES`, `NOTES_ATTACHED` |
| Marker handling for recall (`[[recall:N]]`, `[633]`) | `chat/mod.rs` — `recall_ids`, `strip_recall_markers`, `strip_open_marker`, `strip_markers`, `drop_echoed_text` |
| Message send | `src-tauri/src/commands.rs` — `send_message` (around line 638) |
| Recall selection | `commands.rs` — `choose_recall`, `rank_by_relevance`, `rank_by_words` |
| Attached notes | `commands.rs` — `AppState.chat_notes` (ids), `read_chat_notes`, `set_chat_notes`, `chat_notes`; the pages are re-read from the database for every send |
| Stop | `commands.rs` — `stop_generation`; mechanism in `llm/cancel.rs` |
| Provider calls | [[llm-providers]] — `ChatProvider` trait in `llm/mod.rs` |
| Purity test | `src-tauri/tests/chat_purity.rs` |
| UI | `ui/src/app/chat.rs` (the pane), `ui/src/shared/chat.rs` (wrappers, provider list), `ui/src/components/markdown.rs` (recall hover cards) |

## Flow for one message

1. UI calls `send_message(text, note_id)`. Empty text is rejected in Rust. `note_id` is the note open in
   the editor; it is kept only when this message starts a conversation, as the home it is filed under
   (`record_home`, `AppState.chat_home`, journaled; never part of the request). See [[note-conversations]].
2. `commands.rs` reads the active provider (`Active`: provider, kind, model). If none is
   chosen, the call fails and the UI offers the model picker.
3. If recall is on (`Settings.recall`, **default true**), `choose_recall` takes the most
   recent folder ideas (up to `RECALL_LIMIT` = 200) and ranks them against the message by
   embedding, falling back to shared words when no embedder is loaded. The chosen ones
   (title and claim) are attached to this message only, as an `[earlier ideas]` block.
4. The person's turn is pushed onto `Conversation`, and the live conversation is written to
   `journal/live.json` **before** the model is asked (atomic write). See
   [[session-and-journal]].
5. If notes are attached, `read_chat_notes` reads each one again from the database (title and
   plain text; a deleted or empty one is skipped) and `Conversation::set_notes` cuts them to 8,000
   characters in all, longest first. They are never stored.
6. The request body is built from the stored turns plus the system prompt (a stance voice or
   nothing, the navigation marker, the language line, answer styles, and `style::RECALL` /
   `style::NOTES` when those are on), plus the recall block and then the `[notes]` block on the
   latest user message only. The purity test serialises this body and checks it.
7. The reply streams as events: `chat:token` and `chat:reasoning` (the names are passed through
   a variable in `commands.rs`, so grep for `Token`). The UI draws them as they arrive.
8. If reasoning was off and the model refuses to answer without it, reasoning is switched on
   and `reasoning_on` tells the window so.
9. The reply is cleaned: recall markers and echoed text are removed. Confirm at the call site in
   `send_message` which text is stored before you rely on it. Extraction later reads the turn, and condenses long replies separately
   ([[extraction]]).
10. `SentReply` returns: the reply, timing (`ReplyTiming`), and, if the message settled it, a
   working `title` for the live conversation. The title is asked of the model once, after the first
   message (`annotate_live`); no category is guessed, for a live conversation or at filing.

## Settings that shape the chat

- `chat_stance` (`ChatStance`) — which tone the house voice takes: Neutral, Challenge,
  Organize, Connect. Default is Neutral, which adds nothing beyond plumbing. The stance is chosen by the
  person; it is never built from what they said.
- `answer_styles` (`AnswerStyle`) — answer shapes the person can pick: Brief, Examples,
  Questions, Plain, Steps, Analogies, Layman, Further.
- `reasoning` and `reasoning_auto` — whether a reasoning model is asked to think first.
- `recall` — see the invariant note; this is the switch for step 3.
- Attached notes are not a setting: they live in memory on `AppState.chat_notes` (ids only), are set
  by `set_chat_notes` and read back by `chat_notes`, and are cleared when the live conversation is
  filed (`end_session_inner`), when a filed one is picked up (`continue_session`), and when the person
  presses Make note (the pencil beside the conversation's title, which replaced Done) on a conversation that has
  no turns yet.
  The idle timer on an empty conversation does not clear them. Recall may be on at the same time.
  What is attached is not what a conversation is filed under: `end_session_inner` links only its home note
  (`Store::link_session_notes`, table `session_notes`: ids only, never the block). It records the modes the
  conversation used beside it (`Store::write_session_modes`, table `session_modes`, from
  `AppState.chat_modes` plus `chat`). See [[note-conversations]].
- `call_mode` — voice conversation; the same chat, a different screen ([[ui-architecture]]).

## Things that have bitten people

- Adding a system prompt, a tool definition or a retrieved snippet to the request body is a
  product decision. It must pass `chat_purity.rs`, and it must be written up in
  [[invariants]]. Attached notes were added this way, on the owner's say-so.
- Anything attached to a message rides on `outgoing_messages`/`to_request` and nowhere else. Push the
  person's text to the conversation as it was typed; if the attachment ever appears in
  `Conversation::messages()` it will be journaled, filed as a transcript and read for ideas.
- `request_through` (answering a turn in the middle) leaves recall and notes out on purpose: they
  are chosen for the latest message.
- Recall markers from the model can be numbered oddly. `[[1789]]` and `[633]` forms are both
  stripped; keep both working if you touch the parser.
- The chat and the extractor are different objects. Do not share a `Conversation` between
  them.
- The composer's **Edit** mode is not the chat. Send runs `note_instruct_para` (once per paragraph) against the open note, and nothing
  reaches `send_message`, the journal or the transcript ([[notes-subsystem]], "Modes"). Keep it that way: an
  instruction to change a page is not something the person said to the model.
- **Ask** mode is the chat: Send calls `send_message` as Chat does, with the open note attached. It does not use
  `ask_send`. For both Ask and Edit the window reports that the mode was used (`record_chat_mode`, kept in
  `AppState.chat_modes` until filing).
- **In Ask mode only, the open note is attached automatically** (`ui/src/shared/chat_context.rs`, run by `Shell::follow_open_note`): the
  window calls `set_chat_notes` itself as the open note or the mode changes, so nothing here is new to the backend and the purity
  test still describes the request. The `[notes]` block, the 12-note limit and "ids only, never stored" are
  unchanged.
- Messages are journaled before they are sent. Do not move the journal write after the model
  call; the "never lose a sentence" promise depends on the order.

## Read next

[[session-and-journal]] · [[extraction]] · [[llm-providers]]
