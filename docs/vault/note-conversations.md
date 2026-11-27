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
  class `from-chat` to `.nt-doc` when the note has a `source_session_id` (`ui/src/components/notes.rs`).
  The yellow is no longer special to such a page: **every** `.nt-doc .ai` is `--gold` now, in every note
  ([[notes-subsystem]], "Yellow"), so the class is only a marker. The body grammar did not change: no new class
  is stored.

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
  session_id, title, turns, started_at, modes }`, longest first within a note, the newer of two equals first,
  conversations set aside left out. `title` is the name of the note that conversation became (it may have
  been renamed), else the conversation's title, else "Conversation of YYYY-MM-DD".
- Command `note_conversations` (no arguments; returns every link, which is few). Listed in
  [[tauri-contract]].

## The modes a conversation used

The chat's box has three modes (Ask, Edit, Chat; [[ui-architecture]] "Chat modes"). Ask and Edit are not turns, so
nothing in the transcript says they happened; a conversation carries **labels** for the modes used in it instead.

- Table `session_modes (session_id, mode)`, `mode` one of `ask`, `edit`, `chat`, in `SCHEMA`. Not synced.
- The window calls `record_chat_mode("ask" | "edit")` when a question is put to the notes or an instruction is given
  for the open note (`ui/src/shared/chat.rs`). The command adds to `AppState.chat_modes` (a set), next to
  `chat_notes`. `"chat"` is not accepted: it is implied.
- `end_session_inner` writes `session_modes` from that set plus `chat` (a filed conversation always has turns) right
  after `link_session_notes`, then clears the set; the empty-conversation `Done` clears it too, and `continue_session`
  seeds it from the stored rows so filing the conversation again keeps them.
- Read as `modes: Vec<String>` on `NoteConversation` and on `SessionSummary` (`list_sessions`), sorted ask, edit, chat;
  `["chat"]` when no row exists. The list query joins one grouped subquery, so the cost is once, not per row.
- Showing the labels is the Notes list's and the rail's job, not this note's.

## UI

| Piece | Where |
|---|---|
| Wrapper, `NoteConversation` (with `modes`), and the choosing: `by_note` (newest first, for the list), `for_chat` (longest first, for the chat), `mode_labels` / `MODES`. Tested | `ui/src/shared/note_convs.rs` |
| `use_conversations`, `use_conversations_by_note` (re-read on `session:archived`, `notes:changed`, `SESSIONS_CHANGED`) | `ui/src/components/conv_rail.rs` |
| **Child rows**: every conversation about a note, no cap, a row of its own under the note in the Notes list (`Line::Conv` in `notes_list.rs`, drawn by `conv_row`): chat mark, title, the mode labels at the right. A click picks it back up in the chat (`on_continue`); right-click unfolds Rename, Set aside (hover hint "Archive"), Delete | `notes_list.rs` |
| `ModeLabels`: one muted pill per mode, always in the order ask, edit, chat | `ui/src/components/definitions.rs` |
| `ConvMiniRail`: the chat's rail, one chip per conversation, showing its turns | `conv_rail.rs`, first child of `.think` in `ui/src/app/chat.rs` `ChatPane` |
| CSS (`rail-child`, `has-kids`, `rail-conv-row`, `conv-mini*`; `mode-labels`, `mode-label` are in `styles.css`) | `src/styles/conv-rail.css`, imported by `src/main.ts` |

**Child rows.** The list is one flat list now (it had Recent and Likely repeated copies of rows, which are gone); a note
waiting behind its delete notice takes its rows out of sight). The note's own source conversation is not
among them (above). Because a conversation that was filed also has a note of its own, a conversation about
note X can appear twice: as X's child row and as the row of the note it became. Rename on a child row renames
the note the conversation became when the list holds it (that is the name the row shows), else the
conversation; Delete deletes the conversation (and so its note and ideas, with a restore notice).

**Mode labels.** `NoteConversation.modes`, `SessionSummary.modes` and `ConversationView.modes` are `Vec<String>`,
`#[serde(default)]`, a subset of `"ask"`, `"edit"`, `"chat"` (an ordinary conversation is `["chat"]`). The
backend fills them from the `session_modes` table; until it does the field is empty and nothing draws. They
are drawn on child rows, the open conversation's head in the chat, a conversation's file header
(`deep.rs`) and the Ideas tab's conversation rows. They replace the computed marks (Imported, Short, No
model: `ConvTag`), which are gone, and the conversation's topic tags and read subtags are no longer shown
on any conversation row or header (nor in an idea's file head, which used to list the tags of the conversations the
idea came from).

`ConvMiniRail` is **per chat**: it shows the conversations about the notes attached to this chat now
and, when a filed conversation was picked back up, those about the notes *that* conversation was about
(`for_chat`, so siblings stay one click apart even though picking one up clears what was attached). A
fresh conversation shows as the lit dot at the top. The chip of the conversation being had is lit and
does nothing when clicked (clicking the open conversation closes it, as in the big rail). A chat with no
attached notes and no linked conversation draws nothing.

Notes and conversation rows are not one height. The list is flattened into lines (`Line::Note`,
`Line::Conv`) and `WindowedList` is told each line's kind (`kind=line_kind`): it measures the first drawn row of
each kind and lays the list out by the sum of heights (`row_starts`, `rows_in_window` in `lists.rs`, tested).

## Why these choices

The request was: a button to turn a chat into a note like the old Done, with the AI's messages in
yellow; a conversation rail per chat; a minirail inside the chat for each conversation; and, in the Notes
list, the first three conversations from a note under its title, most turns first (the list now shows
every one, newest first, as child rows). The app had no
grouping of conversations by note, so `session_notes` is that grouping, and it is filled from what was
already the person's own act (attaching a note), not guessed from the text.

## Tests

`store/note_conversations.rs` (11, five of them for the modes), `commands.rs`
`chat_notes_tests::filing_records_which_notes_it_was_about_and_none_of_what_they_said` and `chat_modes_tests` (3),
`ui/src/shared/note_convs.rs` (6, the mode-label ordering and newest-first among them), `ui/src/shared/chat_mode.rs` (5),
`ui/src/shared/chat_context.rs` (12), `ui/src/components/notes_list.rs` (`lines_of`, saved sort rules, the filter's rule logic)
and `ui/src/components/lists.rs` (the windowed list's row arithmetic).

## Read next

[[notes-subsystem]] · [[chat-pipeline]] · [[store-and-schema]] · [[styles-and-classes]]
