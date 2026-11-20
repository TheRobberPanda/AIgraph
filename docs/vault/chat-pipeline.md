---
title: Chat pipeline
tags: [aigraph, backend, chat]
---

# Chat pipeline

The live conversation between the person and the chat model. Stage invariant: the chat is
**unsteered** — it carries the person's own words and one fixed house voice, nothing built
from extraction. See [[invariants]] #1 and the recall exception in the same note.

## Code

| Piece | Where |
|---|---|
| Conversation state (turns, system prompt, recall block, `awaits_reply_to`) | `src-tauri/src/chat/mod.rs` — `Conversation` |
| House voice, two constants | `src-tauri/src/chat/style.rs` — `SYSTEM_PROMPT` (argues), `ORGANIZE_SYSTEM_PROMPT` (doesn't), `RECALL`, `RECALL_ATTACHED` |
| Marker handling for recall (`[[recall:N]]`, `[633]`) | `chat/mod.rs` — `recall_ids`, `strip_recall_markers`, `strip_open_marker`, `strip_markers`, `drop_echoed_text` |
| Message send | `src-tauri/src/commands.rs` — `send_message` (around line 638) |
| Recall selection | `commands.rs` — `choose_recall`, `rank_by_relevance`, `rank_by_words` |
| Stop | `commands.rs` — `stop_generation`; mechanism in `llm/cancel.rs` |
| Provider calls | [[llm-providers]] — `ChatProvider` trait in `llm/mod.rs` |
| Purity test | `src-tauri/tests/chat_purity.rs` |
| UI | `ui/src/app/chat.rs` (the pane), `ui/src/shared/chat.rs` (wrappers, provider list), `ui/src/components/markdown.rs` (recall hover cards) |

## Flow for one message

1. UI calls `send_message(text)`. Empty text is rejected in Rust.
2. `commands.rs` reads the active provider (`Active`: provider, kind, model). If none is
   chosen, the call fails and the UI offers the model picker.
3. If recall is on (`Settings.recall`, **default true**), `choose_recall` takes the most
   recent folder ideas (up to `RECALL_LIMIT` = 200) and ranks them against the message by
   embedding, falling back to shared words when no embedder is loaded. The chosen ones
   (title and claim) are attached to this message only, as an `[earlier ideas]` block.
4. The person's turn is pushed onto `Conversation`, and the live conversation is written to
   `journal/live.json` **before** the model is asked (atomic write). See
   [[session-and-journal]].
5. The request body is built from the stored turns plus the one fixed system prompt, plus the
   recall block for this message only. The purity test serialises this body and checks it.
6. The reply streams as events: `chat:token` and `chat:reasoning` (the names are passed through
   a variable in `commands.rs`, so grep for `Token`). The UI draws them as they arrive.
7. If reasoning was off and the model refuses to answer without it, reasoning is switched on
   and `reasoning_on` tells the window so.
8. The reply is cleaned: recall markers and echoed text are removed. Confirm at the call site in
   `send_message` which text is stored before you rely on it. Extraction later reads the turn, and condenses long replies separately
   ([[extraction]]).
9. `SentReply` returns: the reply, timing (`ReplyTiming`), and, if the message settled them, a
   working `title` and `category` for the live conversation.

## Settings that shape the chat

- `chat_stance` (`ChatStance`) — which tone the house voice takes: Neutral, Challenge,
  Organize, Connect. Default is Neutral, which adds nothing beyond plumbing. The stance is chosen by the
  person; it is never built from what they said.
- `answer_styles` (`AnswerStyle`) — answer shapes the person can pick: Brief, Examples,
  Questions, Plain, Steps, Analogies, Layman, Further.
- `reasoning` and `reasoning_auto` — whether a reasoning model is asked to think first.
- `recall` — see the invariant note; this is the switch for step 3.
- `call_mode` — voice conversation; the same chat, a different screen ([[ui-architecture]]).

## Things that have bitten people

- Adding a system prompt, a tool definition or a retrieved snippet to the request body is a
  product decision. It must pass `chat_purity.rs`, and it must be written up in
  [[invariants]].
- Recall markers from the model can be numbered oddly. `[[1789]]` and `[633]` forms are both
  stripped; keep both working if you touch the parser.
- The chat and the extractor are different objects. Do not share a `Conversation` between
  them.
- Messages are journaled before they are sent. Do not move the journal write after the model
  call; the "never lose a sentence" promise depends on the order.

## Read next

[[session-and-journal]] · [[extraction]] · [[llm-providers]]
