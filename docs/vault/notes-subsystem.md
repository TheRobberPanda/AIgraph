---
title: Notes (the notebook)
tags: [aigraph, backend, notes, ui]
updated: 2026-11-21
---

# Notes — the notebook, the app's home screen

Pages the person writes. The model's words are marked and only ever inserted, never written over
the person's. A conversation becomes a note once and is never rewritten from the transcript
afterwards. See [[invariants]] #11. The notebook also has the model *read* it: say what a few
notes seem to be about, propose a look for a page, rate a note, coin terms. All of that is shown
for the person to accept and none of it writes into a note ([[invariants]] #11, #24).

## Code

| Piece | Where |
|---|---|
| Body grammar, sanitiser, plain-text and markdown views, AI prompts and reply cleaning (`note_ai`, suggested prompts) | `src-tauri/src/notes/mod.rs` |
| What a handful of notes seem to be about: prompt, `Probe`, labelled-line parser | `src-tauri/src/notes/reading.rs` |
| A look for a page: prompt, `StyleHint`, validator | `src-tauri/src/notes/styles.rs` |
| The Editor: changes to a page's words to make it fit to publish: prompt, `Kind`, `EditHint`, validator, "suggest other" prompt and reply cleaning | `src-tauri/src/notes/edits.rs` |
| Rating a note: prompt, batch request, `id \| score \| why` parser | `src-tauri/src/notes/rating.rs` |
| Coining terms: prompt, `TermProposal`, quote and id checks | `src-tauri/src/notes/terms.rs` |
| Shared: fit texts to a budget (`fit`, `clip`), strip bullets and quotes, `verbatim` | `src-tauri/src/notes/text.rs` |
| Rows: list, get, create, save, rename, move, archive, trash, conversation → note, rating and reading queries | `src-tauri/src/store/notes.rs` |
| Coined terms and the `definitions` table | `src-tauri/src/store/mod.rs` `accept_term`, `definitions_where` |
| Mirror file: `<app data>/notes/<id>.md` with AI spans as `<ai>…</ai>` | `notes/mod.rs` `mirror_dir`, `write_mirror`, `to_markdown` |
| Commands | `commands.rs`, section "Notes" at the end (see below) |
| Chat grounded in notes | `chat/mod.rs` `ChatNote`, `set_notes`; `chat/style.rs` `NOTES`; [[chat-pipeline]] |
| Event | `notes:changed` (constant `NOTES_CHANGED` in `ui/src/shared/notes.rs`) |
| UI | see [[ui-code-map]]; `ui/src/shared/notes.rs` has the wrappers |

`notes_dir(state)` in `commands.rs` is `crate::notes::mirror_dir(&state.md_dir)`: the `notes`
folder next to `transcripts/` (the sibling of `md_dir`), not a separate setting. The commands and the
bin (`trash_restore`) both go through it so they agree.

## Commands

Every one is in the "Notes" section at the end of `commands.rs`, registered in `lib.rs`:

- **Rows:** `list_notes(folder, archived)`, `get_note`, `create_note(folder)`, `save_note`,
  `rename_note`, `move_note(note_id, folder)`, `archive_note(note_id, archived)`,
  `delete_note` (the bin; refused for a note with a conversation behind it),
  `sync_session_notes`. The ones that touch a conversation's note also emit `ideas:changed`.
- **Writing help:** `note_ai`, `note_suggest_prompts`.
- **Reading (all return something to show; nothing is stored unless said):**
  `note_probe(note_ids) -> Probe`, `note_styles(paragraphs) -> Vec<StyleHint>`,
  `note_edits(paragraphs) -> Vec<EditHint>`, `note_simplify(para, paragraph) -> Vec<EditHint>`,
  `note_instruct(paragraphs, instruction) -> Vec<EditHint>`,
  `note_edit_other(kind, was, now, before, after) -> String`,
  `rate_note(note_id) -> NoteSummary`, `rate_notes(folder) -> usize`,
  `coin_terms(folder) -> Vec<TermProposal>`, `accept_term(term, definition, note_ids, quote)`.
- **Chat:** `set_chat_notes(note_ids)`, `chat_notes() -> Vec<NoteSummary>`.

Types (JSON field names are snake_case, arguments camelCase on the wire, see [[tauri-contract]]):

```
Probe        { thesis, conclusion, questions: [string] }
StyleHint    { para: usize, block: "title"|"heading"|"quote"|"text", italic: [string] }
EditHint     { para: usize, kind: "fix"|"clear"|"tighten"|"polish", was: string, now: string }
TermProposal { term, definition, note_ids: [i64], quotes: [string] }
NoteSummary  { id, folder_id, title, preview, source_session_id, quality, quality_why, words, archived, updated_at }
```

### The preview of a note with no words

`NoteSummary.preview` is the first `PREVIEW_CHARS` (140) of the note's own plain text, whitespace collapsed
(`notes::summarise`). A note whose plain text is empty (a new page, or one the person cleared) used to show a
blank row. `Store::list_notes` now gives it, instead, the opening of a conversation about it: the **first turn
the person said** (role `user`, not blank), clipped the same way (`notes::summarise_plain`; nothing in it is read
as markup). The conversation is the **longest** one linked to the note by `session_notes` (most turns, the newer
of two equals; set-aside conversations passed over), else the conversation the note was made from
(`source_session_id`). A note with neither, or whose conversation the person said nothing in, stays empty.
`words` stays the note's own count, so a note previewed this way still says 0 words.

It is a hot read, so it adds at most **one** query to `list_notes`, and none when no note is blank: the ids of the
blank notes go in as one comma-joined parameter of a static statement (`CONVERSATION_OPENINGS`, `prepare_cached`).
Only `list_notes` does this; `get_note`, `note_summaries` and the rating paths return the note's own preview.
Tests: `store/notes.rs`, "a note with no words is previewed by a conversation about it".

## What each model call asks for

All go through `note_model(state, system, user, reasoning)` in `commands.rs`: one request to the
loaded model, nothing around it, nothing kept. The store lock is never held across it
([[invariants]] #20). Each ends the system prompt with `settings::language_instruction()`, except
`note_styles`, whose output is verbatim phrases of the page and has no prose to translate. (`note_edits`, `note_simplify`, `note_instruct` and `note_edit_other` do end with it: their replacements are prose, in the page's language.)

| Command | Asks for | Reasoning | Reply format | Checked by |
|---|---|---|---|---|
| `note_probe` | The topic or truth the fragments seem to point at, where they seem to be heading, 3–5 concrete questions. No flattery, tentative, may say it cannot tell. 1–12 notes, blank ones skipped, ~14,000 chars shared out (longest cut first). | the setting's | `THESIS:` `CONCLUSION:` `Q:` lines | `reading::parse`: tolerant of bullets, numbering, bold labels, wrapped lines; an empty thesis is an error |
| `note_styles` | Per paragraph that needs it, a role and up to 3 phrases to italicise, copied exactly. First 80 paragraphs, each sent cut to 600 characters. | off | `N \| role \| phrase ; phrase` | `styles::parse`: N in range and not blank, role one of four, phrase **verbatim in the original paragraph** and shorter than it; a `text` hint with no phrase is dropped |
| `note_edits` | The Editor. A copy editor getting private notes ready to publish: per exact phrase, a replacement of kind `fix` (spelling, grammar, punctuation, a typo), `clear` (vague, ambiguous, clumsy wording made precise), `tighten` (padding, repetition) or `polish` (casual, slangy, hedged wording made fit to publish). Told never to add a fact, name, number, source or claim, never to make the writer sound surer than they are, to keep their voice, to leave quotations alone, and to make at most three non-overlapping changes a paragraph. First 80 paragraphs, each sent cut to 1,500 characters. | off | `N \| kind \| phrase \| replacement` | `edits::parse`: N in range and not blank, kind one of four, phrase **verbatim in the original paragraph** and at most 280 characters (one under 8 characters must occur once), replacement at most 400 characters, no longer than 4x the phrase + 40, with a word in it, and not the phrase again (a change of case alone is a change); overlapping phrases dropped, three a paragraph, forty a page, page order |
| `note_simplify` | Simplify verbose wording, **one call per paragraph**: the UI (`simplify_page`, 3 calls in flight) sends each paragraph with words in it on its own, so the model sees that paragraph and no other. An editor told to find padding, filler, roundabout phrasing, stacked clauses and repeated ideas and give a plainer, shorter way to say the same thing; same bans as the Editor (no added fact, name, number, source or claim; no dropped idea; no more or less certainty; quotations left alone); at most six changes, or the word `NONE`. A paragraph under 8 words (`edits::worth_simplifying`) is not sent. Paragraph cut to 1,500 characters for the model. | off | `phrase \| replacement` | `edits::parse_simplified`: each line is made a `tighten` line of paragraph 0 and run through the same checks as `note_edits` (phrase **verbatim in the paragraph**, at most 280 characters, a short one occurs once, replacement usable, no overlap), then kept only if the replacement is no longer than the phrase; six a paragraph; `para` set to the one the UI gave |
| `note_instruct` | The chat's edit mode: change the page as the writer says. The **whole page** as `[N] text` lines (first 80 paragraphs, 1,500 characters each), because an instruction can point anywhere ("the second paragraph"), then the instruction in a fenced block, cut to 1,000 characters. An editor told to do only what the instruction asks, only where it applies, with no added fact, name, number, source or quotation that neither page nor instruction holds, the writer's voice kept, the page's words treated as material and never as orders; replace a sentence to cut words out; `NONE` when it cannot be done. The instruction is refused before a model is asked when it has no word in it or is over 1,000 characters (`edits::check_instruction`); a page with no words returns nothing. | off | `N \| phrase \| replacement` | `edits::parse_instructed`: each line is made a `polish` line and run through the same checks as `note_edits` (N in range and not blank, phrase **verbatim in the paragraph**, at most 280 characters, a short one occurs once, replacement usable, no overlap); eight a paragraph, eighty a page, page order |
| `note_edit_other` | Another replacement for one phrase of a tracked change: the phrase, the change already proposed, the kind wanted, the words around it. One line, plain text, not the same as either. | off | the replacement alone | `edits::clean_other`: first line, bullet, `Replacement:` label and wrapping quotes taken off; refused when it is the phrase again or the one already shown (case aside) |
| `rate_note`, `rate_notes` | Score 0–10 on: clear claim, specific, not already obvious, builds toward a larger idea. Told it is not to be kind. One short reason. 6 notes a request, at most 40 notes a call. | off | `id \| score \| why` | `rating::parse`: id must have been asked, first line per id wins, score clamped to 0–10 and divided by 10, unreadable score leaves the note unrated |
| `coin_terms` | Up to 8 short names for ideas that recur across several of the 30 newest notes, a one-sentence definition, the notes it draws on, 1–3 quotes. | off | `TERM:` `MEANS:` `NOTES:` `QUOTE:` blocks | `terms::parse`: at least 2 distinct note ids that were sent; every kept quote is **verbatim in one of those notes** and at least 6 characters; none left means the proposal is dropped; a name already in use (any case) or repeated is skipped |

## Rating

**No UI uses rating any more.** The Notes list has no "Rate notes" button, no rating sort and no star, and the
editor head has no rating chip (all removed with the list overhaul); `rate_note` / `rate_notes`, the
`quality` columns and the `quality` fields of `NoteSummary` / `Note` are kept as they were, for whatever asks
for them next. The ideas' own ratings (`rate_ideas`) are separate and unchanged. What follows describes the
backend as it stands.

Columns on `notes`: `quality` (0..1, null until rated), `quality_why`, `quality_rated_at`.
`quality_rated_at` is the note's own `updated_at` *as read before the model call*, so a note edited
while the model was thinking comes up again. `Store::rate_candidates` selects notes that are not
archived, have at least `rating::MIN_WORDS` (20) words, and are unrated, unstamped, or have
`updated_at > quality_rated_at`. `rate_note` rates any note by name, short or already rated.
Rating is not an edit: it does not move the note in the list. A note the model did not answer for
stays unrated, which is not the same as rated badly.

`rate_notes` sends batches in order. If the first batch fails the error is returned; a later
failure stops and keeps what was rated. `notes:changed` goes out once, at the end.

## Coined terms

`accept_term` stores a term the person accepted in `definitions` with `origin = 'coined'`,
`session_id = 0`, `turn_id = 0` (the table is not rebuilt: both are NOT NULL, and no session has id
0), `note_ids` (comma separated), `folder_id` (the first existing note's folder, else Root) and
`quote` (the first supporting quote the UI passes). Consequences, all tested:

- `definitions_where` left-joins `sessions` and lists a `session_id = 0` row by its own
  `folder_id`, with `session_title = ""` and `started_at = created_at`. A binned conversation
  still hides its own definitions through the join, and not the coined ones.
- `replace_definitions` and `clear_extraction` filter by `session_id`, so a re-read of a
  conversation never touches a coined term.
- Archive, bin, restore and purge go by definition id and work as for any other.
- `delete_folder` and `merge_folders` move coined terms with the folder's notes. `unmerge_folders`
  does not, as for a page with no conversation.
- A name already on the list (not archived, not binned, any case, from a conversation or coined) is
  refused; an empty name or meaning is refused.
- `ideas:changed` is what the definitions list listens to, so `accept_term` emits that.

`Definition` (JSON, from `definitions` and `archived_definitions`) carries `origin` (`said` or
`coined`) and `note_ids` (empty for `said`).

## Body grammar

Exactly this HTML subset, enforced **on save in the backend** (`sanitise`), and read by one parser for
everything (`to_plain`, `to_markdown`, previews, model context):

- blocks: `p`, `h1`, `h2`, `h3`, `blockquote`
- inline: `em`, `strong`, `br`, `<span class="ai">` for words the model wrote, and the tracked change
  `<span class="chg-KIND" data-was="ORIGINAL">NEW</span>` (KIND is `fix`, `clear`, `tighten` or `polish`)
  for words that replaced the person's after they ticked them in the Editor. `class` and `data-was` are the only
  attributes ever read. A change needs a kind it knows and a non-empty original of at most 2,000 bytes
  (`MAX_WAS_BYTES`), else it is its words and nothing more; it is never inside AI ink or another change, and
  AI ink is never inside it. The original is kept in stored form (the six entities, whitespace collapsed) and
  written with `"`, `<` and `>` as entities. `to_plain` and `to_markdown` read the new words, not the original.
- everything else is removed before storage. Bodies come from a webview and from pasted web pages, so
  this is a security boundary. The tokenizer is kept small on purpose; no new crates.

The editor (`contenteditable`) writes and reads exactly this subset, driven through `execCommand`
(the `web-sys` features list includes `ClipboardEvent` and `HtmlDocument` for it).

## Tracked changes (the Editor)

The one place the model's words stand where the person's were. `note_edits` returns proposals; the window lists
them; only the ones ticked go into the page, each as a tracked change (above) over a phrase that sits whole in
one plain run of text, so that reverting restores exactly what was there. The page colours each kind (blue
clarity, red correction, teal concise, violet polish; never yellow, which is `--gold`'s). Hovering a change
offers **Accept change** (the new words become the person's own: the marking and original go), **Suggest
other** (`note_edit_other`; the span's words are replaced and its original kept) and **Revert to original**.
Nothing is stored by the commands; the page is saved like any other edit. See [[invariants]] #11.

**Simplify** is the same window (`EditorSheet` with `simplify = true`, opened by the toolbar's Simplify button
beside Editor) asked another question: no look list, and the wording list comes from `note_simplify`, one call
per paragraph, progress shown as "Simplifying: N of M paragraphs". Its proposals are ordinary `tighten`
changes (teal), so the body grammar, `sanitise`, the stylesheet and Apply, Accept, Suggest other and Revert are
all the Editor's own. Closing the window stops the calls still to be made. If some calls fail the others are
kept and the last error is shown; if all fail the window closes with the error.

## Modes (the chat's pill): Edit, Ask and Chat

The composer's **mode pill** (`ModeMenu`, `Shell::mode: ChatMode`, never remembered; default Chat) picks what Send and
Enter do. **Chat** is the conversation. **Ask** puts the draft to the folder's conversations as a question and shows the
answer in a card above the box (`components/ask_card.rs`; the wrappers are `ask_load` / `ask_send`, the stream
`ask:token`); it is not a turn and writes nothing to a note. **Edit**, below, changes the open note. The chat also
uses the open note as context (it is attached for the person, `shared/chat_context.rs`); Edit and Ask do not depend on
that. Both Edit and Ask tell the backend they happened (`record_chat_mode`) so the filed conversation can carry the
label ([[note-conversations]]).

### Edit

In Edit, Send and Enter do not say anything in the conversation: `submit` in `app/chat.rs` sends the draft to
`send_edit`, which calls `components::notes::instruct_note(open_note, instruction)`. The instruction is **never a
turn**: it is not journaled, not sent to the chat model and not in the transcript, so [[invariants]] #1 is
untouched. The model is asked once with the whole page (`note_instruct`); its changes go into the page as ordinary
tracked changes of kind `polish` (violet), checked word for word like every other ([[invariants]] #11, #24), and a
notice says how many.

- **Which page:** `Shell::open_note`. With none open the mode can still be chosen but Send is disabled and the line
  above the box says to open one.
- **Where the words go:** if the note is on screen, into its live editor (`LIVE`, a thread-local set by
  `Editor` and cleared on cleanup by turn, so a page closing after its replacement opened does not clear the
  replacement), after `Ed::flush`, so typing not yet saved is kept and the usual autosave writes the result.
  If not (the Simple layout shows the chat or the page, not both), into a detached copy of the stored body
  (`detached`, `apply_edits_to`), which is saved with `save`; a page that is opened later reads it.
- **A page that moved:** the same check as the Editor's Apply (`apply_edits_to` compares each paragraph with
  what the model read): a change whose paragraph differs, or whose phrase is gone, is left out and the notice
  says so.
- **Limits worth knowing:** a change replaces a phrase of at most 280 characters with at least one word, so a
  whole sentence can be rewritten but a paragraph cannot be deleted outright; a whole-page instruction such as
  "translate this" is kept to eight changes a paragraph. The tracked-change menu's "Suggest other" asks for
  another `polish` wording, not for another answer to the instruction.
- A failed request puts the instruction back in the box.

## Where AI text comes from

- `note_ai` takes a request about the selected text (`notes::system`, `notes::request`), and the reply
  is cleaned (`clean_reply`) before it is inserted as `<span class="ai">`. It is inserted, not written
  over, so the person's text is never changed by it.
- `note_suggest_prompts` offers prompts to use with a note (`suggest_system`, `suggest_request`,
  `parse_prompt_lines`, with `fallback_prompts` when the model gives nothing usable).
- The reading commands above return text the window shows beside the page. Taking any of it into a
  page is the person's act, in the editor, as an AI span.

## A conversation is also a page

- `sync_session_notes` gives every finished conversation its note, once: `conversation_body`
  renders its turns as a body. Filing an idle conversation calls the same sync
  (`commands::sync_notes`, from the idle ticker in `lib.rs`). The note is never rewritten from the
  transcript afterwards; `source_session_id` and its unique index make a second run a no-op.
- The two are kept in step. `archive_note` and `set_session_archived` are the same write
  (`put_session_archived`), as are `move_note` and `set_session_folder` (`put_session_in_folder`).
  `rename_note` renames the page only: the conversation keeps its own title.
- Deleting: a note with a conversation behind it is deleted by deleting the conversation.
  `Store::trash_session` bins the conversation with its notes in one snapshot and returns their ids
  so `delete_session` can remove their markdown copies. `delete_note` (`trash_note`) refuses such a
  note and bins a free-standing page as a `note` entry. Restoring a conversation brings its notes
  back (`linkable_session`, `restore_note`); one whose conversation is gone comes back as a page of
  its own.
- The bin's `kind` column has a `CHECK` that now includes `'note'`; `migrate` rebuilds an older bin
  table, keeping its rows.
- The composer's button for this is **Make note** (it was Done). A page made of a conversation shows
  the model's turns in yellow (`.nt-doc.from-chat .ai`), and the Notes list shows, as child rows under a
  note, every conversation that was had *about* it, newest first. See [[note-conversations]].
- In the window the Conversations place was merged into the Notes list (one list, with the editor as
  a separate place). That is UI only: [[ui-architecture]].

## Notes are not the map

A note is writing the person keeps. It does not produce ideas or quotes by itself. Making ideas from a
conversation is extraction ([[extraction]]), and that works from transcripts, not from notes. A coined
term is a definition, not an idea: it has no evidence and is not on the map.

## Tests

`notes/mod.rs` has 50 unit tests (the sanitiser has most of them, the tracked change included). The submodules have their own:
`text.rs`, `reading.rs`, `styles.rs`, `edits.rs`, `rating.rs`, `terms.rs`, each with messy-reply cases for its
parser. `store/notes.rs` tests rating selection, reading queries and the bin round trip.
`store/mod.rs` tests coined terms (accept, duplicates, re-read, archive, bin, folders) and
`store/schema.rs` the migration of the new columns. `commands.rs` `chat_notes_tests` covers
attaching, limits, re-reading and clearing. `ui/src/shared/notes.rs` has its own.

## Read next

[[chat-pipeline]] · [[tauri-contract]] · [[store-and-schema]] · [[styles-and-classes]]
