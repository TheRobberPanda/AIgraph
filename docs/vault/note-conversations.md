---
title: Conversations filed under a note, Make note, the rail, the chat's minirail
tags: [aigraph, backend, ui, notes, chat]
updated: 2026-12-03
---

# Conversations filed under a note

A conversation is filed under its **home note**: the one open in the editor when its **first message** was sent, in
any chat mode. The person can move it to another note or to none by dragging it. Only the pair of ids is kept. What
a note said rides on the latest message and goes nowhere else ([[invariants]] #1); the link is not that. Notes merely
attached to the chat (`set_chat_notes`) are **not** linked (they were, before; links made that way stay).
A note's own conversation, the one it was made from (`notes.source_session_id`), is never listed against it: a
conversation is not about the page made of it.

## The home note

- `send_message(text, note_id)`: the window passes the open note (`Shell::open_note`). `AppState::record_home` takes
  it only while the live conversation is still empty and is not a filed one picked back up. Rewinding to the very
  start and sending again therefore takes the note open then.
- Kept in `AppState.chat_home`, journaled as `Live.home` (`#[serde(default)]`), restored by `recover_live`.
  Cleared on filing, on an empty Done and by `continue_session`.
- At filing (`end_session_inner`) a **new** conversation is linked to its home and nothing else; a home that no
  longer exists is skipped. A continued conversation keeps the links it has: none added, none removed.
- `file_conversation(session_id, note_id | none)` deletes the session's `session_notes` rows and inserts one for
  `note_id`. A missing note, or the conversation's own page, is refused before anything changes. Emits
  `notes:changed`.

## Pages: listed or hidden

Every filed conversation still becomes exactly one note ([[invariants]] #11). Whether the rail **lists** that page is
decided at filing and kept in `notes.hidden`:

| Filed by | Page |
|---|---|
| Make note (`end_session("done", keepPage: true)`, `Shell::finish_done`) | listed, even if it was hidden before |
| New, picking another conversation, the idle timer, app closing, recovery | hidden, but only if this filing creates it |

- `Store::file_session_page(session_id, listed, notes_dir)` makes the page during the filing, inside the same hold of
  the store as the transcript: a later `sync_session_notes` from the window would list it. Filing a continued
  conversation again never hides a page it already has.
- Editing a hidden page (`save_note` with a different title or body) lists it. `rename_note` does not: it leaves
  `hidden` as it was, because renaming a conversation from the rail renames its page and naming one is not editing
  it.
- `show_conversation_page(session_id) -> note id` lists it ("Make note" in the conversation row's menu, offered only
  while the page is hidden), emits `notes:changed`, and the window opens it.
- Putting the conversation in the bin takes its page with it (`trash_session`, as before); restored, the page is
  hidden if it was.
- Only the rail's list leaves hidden pages out (`shared::notes::listed_rows`): a hidden page that has conversations
  filed under **it** stays listed, the archived view shows everything, and search, pickers and the map are unchanged.
  While the list's find box holds a query nothing is left out, so a find reaches conversations as it did before.
  The editor does not open a hidden page on its own (`open_newest` in `components/notes.rs`).
- Imported conversations, messages queued with no model, and every note that existed before the column did are listed.

## Make note

**Make note** replaced **Done** (same code path: `Shell::done` in `ui/src/app/shell.rs`, then
`end_session("done", true)`). It is the pencil beside the conversation's title (`head_actions` in
`ui/src/app/chat.rs`), next to the plus that starts another. The page has the person's turns as plain paragraphs and
the model's as `<span class="ai">` (`sync_session_notes`, [[notes-subsystem]]).

- The label, tip and busy label ("Making note…") come from the string table (`chat_make_note`, `chat_making_note`,
  `chat_make_note_tip`).
- A page made of a conversation draws the model's turns in **yellow** (`--gold`). The editor adds the class
  `from-chat` to `.nt-doc` when the note has a `source_session_id` (`ui/src/components/notes.rs`). The yellow is no
  longer special to such a page: **every** `.nt-doc .ai` is `--gold` now, in every note ([[notes-subsystem]],
  "Yellow"), so the class is only a marker. The body grammar did not change: no new class is stored.

A conversation that was picked back up (`continue_session`) and filed again grows the same session and keeps its one
note, which is never rewritten from the transcript ([[invariants]] #11). Make note on it therefore files the new turns
but does not add them to the note. Known limit, by design of #11.

## Data

Table `session_notes (session_id, note_id)`, primary key both, both `ON DELETE CASCADE` (`store/schema.rs`, in
`SCHEMA` so it exists on every open). Not a synced table. A conversation restored from the bin is not filed under any
note (its links went with the delete). The table allows several notes per conversation; filing and moving write one.

- Written by `Store::link_session_notes` (from `end_session_inner` and `recover_live`) and `Store::file_conversation`.
- Read by `Store::note_conversations` (`store/note_conversations.rs`): `NoteConversation { note_id, session_id, title,
  turns, started_at, modes, page_hidden }`, longest first within a note, the newer of two equals first, conversations
  set aside left out. `title` is the name of the note that conversation became (it may have been renamed), else the
  conversation's title, else "Conversation of YYYY-MM-DD".
- Command `note_conversations` (no arguments; returns every link, which is few). Listed in [[tauri-contract]].

## The modes a conversation used

The chat's box has three modes (Chat, Ask, Edit; [[ui-architecture]] "Chat modes"). Edit is not a turn, and the
transcript does not say which turns were Asks, so the modes used in a conversation are kept beside it. They are
recorded and read back, and nothing draws them.

- Table `session_modes (session_id, mode)`, `mode` one of `ask`, `edit`, `chat`, in `SCHEMA`. Not synced.
- The window calls `record_chat_mode("ask" | "edit")` when a message is sent about the open note or an instruction is
  given for it (`ui/src/shared/chat.rs`). The command adds to `AppState.chat_modes` (a set), next to
  `chat_notes`. `"chat"` is not accepted: it is implied.
- `end_session_inner` writes `session_modes` from that set plus `chat` (a filed conversation always has turns), then
  clears the set; the empty-conversation `Done` clears it too, and `continue_session` seeds it from the stored rows so
  filing the conversation again keeps them.
- Read as `modes: Vec<String>` on `NoteConversation` and on `SessionSummary` (`list_sessions`), sorted ask, edit, chat;
  `["chat"]` when no row exists. The list query joins one grouped subquery, so the cost is once, not per row.
- No part of the interface shows them any more.

## UI

| Piece | Where |
|---|---|
| `NoteConversation`, the wrappers (`note_conversations`, `file_conversation`, `show_conversation_page`) and the choosing: `by_note` (newest first, for the list), `noteless`, `for_chat` (longest first, for the chat), `behind_more` (would a conversation moved to a note sit behind its "more" line). Tested | `ui/src/shared/note_convs.rs` |
| Which rows the list draws given hidden pages: `listed_rows`. Tested | `ui/src/shared/notes.rs` |
| `use_conversations`, `use_conversations_by_note` (re-read on `session:archived`, `notes:changed`, `SESSIONS_CHANGED`) | `ui/src/components/conv_rail.rs` |
| **Child rows**, **more/less**, **noteless section**, the row menu | `ui/src/components/notes_list.rs` (`lines_of`, `conv_row`, `more_row`, `loose_row`) |
| Dragging a conversation's row | `ui/src/components/notes_list/drag.rs` (`DragLayer`) |
| `ConvMiniRail`: the chat's rail, one chip per conversation, showing its turns | `conv_rail.rs`, first child of `.think` in `ui/src/app/chat.rs` `ChatPane` |
| CSS (`rail-child`, `has-kids`, `rail-conv-row`, `rail-more*`, `rail-loose`, `rail-drop`, `rail-drag`, `conv-mini*`) | `src/styles/conv-rail.css`, imported by `src/main.ts` |

**Child rows.** Under each note, its newest conversations, one row each: chat mark and title. At most
`Settings.rail_convs_per_note` of them (default 2; 0 shows no rows and no button; "All" is stored as 1000), set in
Settings, Layout, "Conversations rail". With more than that, a "more" line shows the rest of that note's, then reads
"less"; which notes are opened out lives in memory only. A click picks the conversation back up in the chat
(`on_continue`); right-click unfolds Make note (only while its page is hidden), Rename, Set aside (hover hint
"Archive") and Delete. A note waiting behind its delete notice takes its rows out of sight. Rename on a child row
renames the note the conversation became when the list holds it (that is the name the row shows), else the
conversation; Delete deletes the conversation (and so its note and ideas, with a restore notice).

**Noteless conversations.** Below the notes, a folding section of the current folder's conversations that are not set
aside and have no link at all, newest first (`noteless`). Shut by default, remembered in local storage
(`rail.looseOpen`). Its head shows the count and is there whenever the list has a note or a noteless conversation,
because it is also where one is dropped. Not in the archived view. The find box narrows it as it does the notes; it
does **not** search the child rows of a note.

**Dragging.** Pointer events, not HTML drag-and-drop, which the Tauri window takes for itself on Windows. Only
conversation rows are dragged, after 5 px of movement, so a plain click still opens the conversation; the click that
follows a drag is swallowed. Every droppable row carries `data-drop` (a note id, or `loose`): a note's row, its
conversation and more/less rows, the noteless head and its rows. While dragging, the name follows the pointer
(`.rail-drag`), the target's rows light (`.rail-drop`), and holding near the top or bottom edge scrolls. Dropping
calls `file_conversation`; dropping where it came from, on its own page or elsewhere, or pressing Escape, does
nothing. `DragLayer` is mounted only while a row is held, so its listeners and timer end with it. A drop that would
leave the conversation behind the target's "more" line opens that note out (`move_conv`, `behind_more`), so what was
just dropped is in sight.

**No tags.** `NoteConversation.modes`, `SessionSummary.modes` and `ConversationView.modes` are still `Vec<String>`,
`#[serde(default)]`, a subset of `"ask"`, `"edit"`, `"chat"` (an ordinary conversation is `["chat"]`), filled from
`session_modes`. No row or header draws them, nor the category the app once guessed, nor the conversation's topic
tags and read subtags. The computed marks (Imported, Short, No model: `ConvTag`) are gone too.

`ConvMiniRail` is **per chat**: it shows the conversations filed under the notes attached to this chat now
and, when a filed conversation was picked back up, those under the note *that* conversation is filed under
(`for_chat`, so siblings stay one click apart even though picking one up clears what was attached). A
fresh conversation shows as the lit dot at the top. The chip of the conversation being had is lit and
does nothing when clicked (clicking the open conversation closes it, as in the big rail). A chat with no
attached notes and no linked conversation draws nothing.

Lines of the list are not one height. It is flattened into lines (`Line::Note`, `Line::Conv`, `Line::More`,
`Line::Loose`) and `WindowedList` is told each line's kind (`kind=line_kind`): it measures the first drawn row of
each kind and lays the list out by the sum of heights (`row_starts`, `rows_in_window` in `lists.rs`, tested). The
list element is kept while its lines change, so moving or opening something does not lose the scroll position.

## Why these choices

The owner asked for conversations to file themselves under the note that was selected when they were had, to be
draggable between notes and into a folding "noteless" group, and for each note to show two of them (adjustable, or
off) with a "more" button. Hidden pages follow from that: without them every conversation would be listed twice, as
its own page and as a row under its note. Earlier the same table was filled from attached notes, and a button to turn
a chat into a note like the old Done, with the AI's messages in yellow, and a rail per chat were asked for.

## Tests

`store/note_conversations.rs` (moving, hidden pages, the bin, the column's migration, the modes),
`commands.rs` `chat_notes_tests` (home filing, recovery, continuing) and `chat_modes_tests`,
`ui/src/shared/note_convs.rs`, `ui/src/shared/notes.rs` (`listed_rows`), `ui/src/shared/chat_mode.rs`,
`ui/src/shared/chat_context.rs`, `ui/src/components/notes_list.rs` (`lines_of`, saved sort rules, the filter's rule
logic) and `ui/src/components/lists.rs` (the windowed list's row arithmetic). Dragging has no automated test.

## Read next

[[notes-subsystem]] · [[chat-pipeline]] · [[store-and-schema]] · [[styles-and-classes]]
