---
title: Sessions, journal and crash recovery
tags: [aigraph, backend, session, journal]
---

# Sessions, journal and crash recovery

Stage invariant: a session boundary archives and never discards. Everything said is on disk
before it is anywhere else. See [[invariants]] #8 and #9.

## Code

| Piece | Where |
|---|---|
| Session boundaries, `EndReason` (`Done`, `Idle`, `AppClosing`), `ActiveSession` | `src-tauri/src/session/mod.rs` |
| Transcript rendering: text and offsets produced together, once | `src-tauri/src/session/transcript.rs` — `render`, `absolute`, `TurnSpan` |
| Reading a conversation from another assistant (roles, human detection) | `src-tauri/src/session/import.rs` |
| Journal: live file, draft, filed copies, running marker, readable copies | `src-tauri/src/journal.rs` |
| End of session | `commands.rs` — `end_session`, `end_session_inner` (around line 1690) |
| Idle check | `commands.rs` — `is_session_idle`; ticker in `lib.rs` `setup` |
| Crash recovery at start | `commands.rs` — `recover_live` (around line 1490); `journal::mark_running`; `AppState::note_crash` |
| UI | `ui/src/components/crash_notice.rs` (the saved-work reminder), `ui/src/components/resume.rs` and `ui/src/app/resume.rs` (what Resume puts back), `ui/src/components/queue.rs` (waiting page), `ui/src/app/read_button.rs` |

## On-disk layout

Under the app data directory:

```
journal/
  live.json        the live conversation (and its home note, `home`); rewritten on every change
  draft.txt        typed but not yet sent
  running          marker: present while the app runs, so a crash is noticed
  filed/           every filed journal, kept; never deleted
conversations/     readable copies a person can open without the app
transcripts/       plain markdown transcripts (the archive)
```

Every write goes to a temporary file, is flushed, and is renamed over the old one. A crash
mid-write leaves the previous copy whole (`journal.rs` module doc).

## Life of a conversation

1. **Start.** The first message creates the live conversation.
2. **Every change.** `journal::save_live` writes `live.json`. `save_readable` writes the copy
   in `conversations/`. Typing (not sent) goes to `draft.txt`.
3. **Ending.** `end_session_inner` takes an `EndReason`:
   - `Done` — the person pressed Done.
   - `Idle` — no activity for `Settings.idle_minutes`; the 60 s ticker calls this.
   - `AppClosing` — the window is closing.

   All three archive. The transcript is rendered once (`transcript::render`), forks are split
   off (`journal::split_forks`, stored by `set_session_forks`), recall mentions are filed
   (`file_recall_mentions`), and the live journal is moved to `filed/` (`retire_live`). The
   session row now exists in `sessions`, linked to its home note if it is new and the note still
   exists. A note of it is made only if the person pressed Make note (`keep_page`: `file_session_page`
   in the same hold of the store; [[note-conversations]]). `session:archived` is emitted,
   then `notes_after_filing` emits `notes:changed` (not in
   `AppClosing`). Reading back is not started, and the conversation itself is **never queued**: the map
   is made from notes, so what waits "to be read" is the note it became, once the person maps it
   (`map_notes`; [[notes-subsystem]]). A conversation filed before this stays filed, whatever its
   `extract_state` says.
4. **Reading.** Extraction is the person's call ([[extraction]]), over notes' source sessions. See
   `map_notes`, `extract_session`, `extract_now` and the queue.

## Recovery

At start, before the window opens, `recover_live`:

1. loads `live.json` if it exists;
2. saves the draft, if any, so typed words survive;
3. renders the transcript, applies forks, files it as a session (linked to its home note, no note
   made of it), and retires the live file;
4. if the `running` marker says the last run did not shut down, `note_crash` tells the window,
   and the saved-work reminder (`startup_crash`, setting `show_crash_notice`) says the work was saved:
   **Okay**, a tick to never show it again, and **Resume**.

**Resume** is the window's own affair: while the app runs, `components/resume.rs` keeps in local storage which
places were open (`resume.window`), the last text typed in a page and where (`resume.typed`) and how far each
page was scrolled (`resume.scroll`). Resume puts the places back, picks the last conversation up again, scrolls
the note to the writing and plays the last typed text, the last message sent and the last answer back with a
typewriter effect (the text is only hidden by a CSS highlight while it plays: nothing is edited or saved).
A hard crash can lose the last second or so of what was being typed from this record.

Sessions interrupted mid-extraction keep `extracting` in the database. `reset_stale_extractions`
turns them back to pending at start, so the queue does not skip them forever.

## Forks

A conversation can be branched by editing or regenerating a turn. `journal::with_forks` lays
out main and branch turns; `split_forks` separates them on filing. The fork map is
`ui/src/components/fork_map.rs`, the forks data `ui/src/shared/forks.rs`.

## Rules to keep

- Do not write the journal after the model call. It must come first ([[chat-pipeline]]).
- Do not delete from `filed/` or `conversations/` in code paths. Those are the promise.
- Idle archiving must never start a read on its own.
- Filing a session never rewrites its turns. Turn text is what evidence offsets point into
  ([[extraction]]).
- The app data directory must be inspected from a real terminal on Windows, not from an agent
  sandbox (the view is virtualised; see `AGENTS.md`).

## Read next

[[chat-pipeline]] · [[extraction]] · [[settings-secrets-data]]
