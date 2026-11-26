---
title: Conversations about a note, Make note, the chat's minirail
tags: [aigraph, backend, ui, notes, chat]
updated: 2026-11-26
---

# Conversations about a note

A **conversation is about a note** when that note was attached to the chat (`set_chat_notes`, the chip
above the composer) at the moment the conversation was filed. Only the pair of ids is kept. What the
note said rides on the latest message and goes nowhere else ([[invariants]] #1); the link is not that.
A note's own conversation, the one it was made from (`notes.source_session_id`), is never listed against
it: a conversation is not about the page made of it.

## Make note

The composer's **Make note** button replaced **Done** (same code path: `Shell::done` in
`ui/src/app/shell.rs`, then `end_session("done")`). Filing a conversation has always made its note
(`sync_session_notes`, [[notes-subsystem]]), with the person's turns as plain paragraphs and the model's
as `<span class="ai">`. Two things are new:

- The label, tip and busy label ("Making note…") come from the string table
  (`chat_make_note`, `chat_making_note`, `chat_make_note_tip`).
- A page made of a conversation draws the model's turns in **yellow** (`--gold`). The editor adds the
  class `from-chat` to `.nt-doc` when the note has a `source_session_id` (`ui/src/components/notes.rs`),
  and `notes.css` has `.nt-doc.from-chat .ai { color: var(--gold) }`. Model words in an ordinary note
  keep the accent colour. The body grammar did not change: no new class is stored.

A conversation that was picked back up (`continue_session`) and filed again grows the same session and
keeps its one note, which is never rewritten from the transcript ([[invariants]] #11). Make note on it
therefore files the new turns but does not add them to the note. Known limit, by design of #11.

## Data

Table `session_notes (session_id, note_id)`, primary key both, both `ON DELETE CASCADE`
(`store/schema.rs`, in `SCHEMA` so it exists on every open). Not a synced table. A conversation restored
from the bin is not about its notes any more (its links went with the delete).

- Written by `Store::link_session_notes` from `end_session_inner` (`commands.rs`), from
  `state.chat_notes`, after the session id is known and before the attached notes are cleared. Every
  filing goes through it: Make note, New, picking another conversation, the idle timer.
- Read by `Store::note_conversations` (`store/note_conversations.rs`): `NoteConversation { note_id,
  session_id, title, turns, started_at }`, longest first within a note, the newer of two equals first,
  conversations set aside left out. `title` is the name of the note that conversation became (it may have
  been renamed), else the conversation's title, else "Conversation of YYYY-MM-DD".
- Command `note_conversations` (no arguments; returns every link, which is few). Listed in
  [[tauri-contract]].

## UI

| Piece | Where |
|---|---|
| Wrapper, `NoteConversation`, and the choosing: `by_note`, `for_chat`, `IN_LIST` (3). Tested | `ui/src/shared/note_convs.rs` |
| `use_conversations`, `use_conversations_by_note` (re-read on `session:archived`, `notes:changed`, `SESSIONS_CHANGED`) | `ui/src/components/conv_rail.rs` |
| `RailConversations`: up to three lines under a note's title in the Notes list, longest first, "+N more", each picks the conversation back up | `conv_rail.rs`, used in `notes_list.rs` `row` |
| `ConvMiniRail`: the chat's rail, one chip per conversation, showing its turns | `conv_rail.rs`, first child of `.think` in `ui/src/app/chat.rs` `ChatPane` |
| CSS (`rail-convs`, `rail-conv*`, `conv-mini*`) | `src/styles/conv-rail.css`, imported by `src/main.ts` |

`ConvMiniRail` is **per chat**: it shows the conversations about the notes attached to this chat now
and, when a filed conversation was picked back up, those about the notes *that* conversation was about
(`for_chat`, so siblings stay one click apart even though picking one up clears what was attached). A
fresh conversation shows as the lit dot at the top. The chip of the conversation being had is lit and
does nothing when clicked (clicking the open conversation closes it, as in the big rail). A chat with no
attached notes and no linked conversation draws nothing.

Rows under a note's title are not one height, so a very long list is windowed with slightly wrong
arithmetic (`WindowedList` measures the first row). It is only drawn for notes that have conversations.

## Why these choices

The request was: a button to turn a chat into a note like the old Done, with the AI's messages in
yellow; a conversation rail per chat; a minirail inside the chat for each conversation; and, in the Notes
list, the first three conversations from a note under its title, most turns first. The app had no
grouping of conversations by note, so `session_notes` is that grouping, and it is filled from what was
already the person's own act (attaching a note), not guessed from the text.

## Tests

`store/note_conversations.rs` (6), `commands.rs` `chat_notes_tests::filing_records_which_notes_it_was_about_and_none_of_what_they_said`,
`ui/src/shared/note_convs.rs` (4).

## Read next

[[notes-subsystem]] · [[chat-pipeline]] · [[store-and-schema]] · [[styles-and-classes]]
