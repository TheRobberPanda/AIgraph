---
title: Notes (the notebook)
tags: [aigraph, backend, notes, ui]
updated: 2026-12-04
---

# Notes — the notebook, the app's home screen

Pages the person writes. The model's words are marked (`<span class="ai">`, **yellow on every
page**, `--gold`) and are inserted, or, only when the person asked for it in the Editor menu or the
chat's Edit mode, written over a paragraph after the person's own paragraph has been kept as a version
row. A conversation becomes a note once and is never rewritten from the transcript afterwards. See
[[invariants]] #11. The notebook also has the model *read* it: say what a few notes seem to be about,
rate a note, coin terms. All of that is shown for the person to accept and none of it writes into a
note ([[invariants]] #11, #24).

## Code

| Piece | Where |
|---|---|
| Body grammar, sanitiser, paragraph ids (`assign_pids`, `valid_pid`, `new_pid`), plain-text and markdown views, AI prompts and reply cleaning (`note_ai`, suggested prompts) | `src-tauri/src/notes/mod.rs` |
| What a handful of notes seem to be about: prompt, `Probe`, labelled-line parser (no UI calls it any more: the reading panel was removed) | `src-tauri/src/notes/reading.rs` |
| A look for a page: prompt, `StyleHint`, validator (no window asks for it any more) | `src-tauri/src/notes/styles.rs` |
| Phrase-level changes to a page's words: prompt, `Kind`, `EditHint`, validator, "suggest other" prompt and reply cleaning. The chat's Edit mode (`note_instruct_para`: `INSTRUCT_PARA_BRIEF`, `instruct_para_request`, `parse_instructed_para`, which work in whole paragraphs, not phrases; `note_instruct`, which still asks for phrase lines, is registered but unused) and the old tracked changes' menu (`note_edit_other`) use it | `src-tauri/src/notes/edits.rs` |
| The Editor menu's request: one paragraph rewritten, split or commented on: `Task` (and which may not go together), prompt, labelled-line parser, `[BREAK]` parts, the checks on a rewrite, `Polished` | `src-tauri/src/notes/polish.rs`, `notes/tidy.rs` (the punctuation task's rules and its check) |
| Which paragraphs a save changed while they held model text (`edited_paragraphs`), for the `edited` versions | `src-tauri/src/notes/versions.rs` |
| Rating a note: prompt, batch request, `id \| score \| why` parser | `src-tauri/src/notes/rating.rs` |
| Coining terms: prompt, `TermProposal`, quote and id checks | `src-tauri/src/notes/terms.rs` |
| Naming a note: prompt, what is sent (`excerpt`), the stable `text_hash`, `worth_titling`, reply cleaning (`clean`) | `src-tauri/src/notes/title.rs` |
| Spelling suggestions for the right-click menu (Windows Spell Checking API; `Ok(None)` elsewhere), command `spell_suggest` | `src-tauri/src/spell.rs` |
| The page's right-click menu | `ui/src/components/notes/context.rs` (one change at a time: `notes/changes.rs`) |
| Shared: fit texts to a budget (`fit`, `clip`), strip bullets and quotes, `verbatim` | `src-tauri/src/notes/text.rs` |
| Rows: list, get, create, save, rename, move, archive, trash, conversation → note, rating and reading queries; versions and comments of paragraphs (`add_note_version`, `list_note_versions`, `record_edited_snapshots` with its debounce and cap, `add_note_comment`, `list_note_comments`, `delete_note_comment`); empty notes (`purge_empty_notes`); naming (`title_candidate`, `set_auto_title`, `TitleCandidate`) | `src-tauri/src/store/notes.rs` |
| What of a page is on the map (pure): paragraphs with the person's words and the model's, FNV hash, `unmapped`, `has_work`, `map_state` | `src-tauri/src/notes/mapping.rs` |
| A note's hidden source session: `map_note`, `map_notes`, the status index, keeping the log in step with the note, `drop_note_source` | `src-tauri/src/store/note_maps.rs` |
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
  `pin_note(note_id, pinned)` (kept at the top of the list) and `tag_note(note_id, tag)` (one tag a note, the first
  word of what is sent, lower case; empty takes it off). The ones that touch a conversation's note also emit
  `ideas:changed`.
- **Naming:** `note_auto_title(note_id) -> Option<String>` (see "Automatic titles"); it emits `notes:changed` when it writes.
- **The map:** `map_notes(folder) -> usize` (every note not set aside that has unmapped words is put on the
  list to be read; returns how many notes now wait), `map_note(note_id) -> usize` (paragraphs appended). Both
  emit `notes:changed` and `ideas:changed`, call no model, and are called by the Map ideas path and the note
  row's **Map ideas** menu item. The window's Map ideas path runs `map_notes` before it reads.
- **Writing help:** `note_ai`, `note_suggest_prompts`; `spell_suggest(word)` (in `spell.rs`, not this section).
- **The Editor menu (one paragraph at a time):** `note_polish(tasks, paragraph, before, after) -> Polished`,
  `add_note_version(note_id, pid, kind, html) -> i64`, `list_note_versions(note_id)`,
  `add_note_comment(note_id, pid, text) -> i64`, `list_note_comments(note_id)`, `delete_note_comment(id)`.
- **Reading (all return something to show; nothing is stored unless said):**
  `note_probe(note_ids) -> Probe`, `note_styles(paragraphs) -> Vec<StyleHint>`,
  `note_edits(paragraphs) -> Vec<EditHint>`, `note_simplify(para, paragraph) -> Vec<EditHint>`,
  `note_instruct(paragraphs, instruction) -> Vec<EditHint>`,
  `note_instruct_para(paragraph, place, total, before, after, instruction) -> String` (the paragraph as it should now read, `""` to leave it),
  `note_edit_other(kind, was, now, before, after) -> String`,
  `rate_note(note_id) -> NoteSummary`, `rate_notes(folder) -> usize`,
  `coin_terms(folder) -> Vec<TermProposal>`, `accept_term(term, definition, note_ids, quote)`.
  **The UI no longer calls `note_probe`** (the "What is all this about?" reading panel and its `shared`
  wrapper and `Probe` type are gone; the command and `notes/reading.rs` stay, registered and tested, for a
  future host), **nor `note_styles`, `note_edits` or `note_simplify`** (the Editor and Simplify windows
  are gone, the Editor menu replaced them); they stay registered and tested. **Nor `note_instruct`** (it reads
  the whole page in one request; Edit mode now asks `note_instruct_para`, one paragraph at a time, below). It stays
  registered and tested. `note_instruct_para` (the chat's Edit mode) and `note_edit_other` (the old tracked
  changes' "Suggest other") are called.
- **Chat:** `set_chat_notes(note_ids)`, `chat_notes() -> Vec<NoteSummary>`.
- **Conversations under notes:** `note_conversations`, `file_conversation(session_id, note_id)`,
  `show_conversation_page(session_id) -> i64` ([[note-conversations]], [[tauri-contract]]).

Types (JSON field names are snake_case, arguments camelCase on the wire, see [[tauri-contract]]):

```
Probe        { thesis, conclusion, questions: [string] }
StyleHint    { para: usize, block: "title"|"heading"|"quote"|"text", italic: [string] }
EditHint     { para: usize, kind: "fix"|"clear"|"tighten"|"polish", was: string, now: string }
Polished     { text: string, comment: string }          // either may be empty; "\n" in text = split there, one paragraph a line
NoteVersion  { id, pid, kind: "original"|"ai"|"edited", html, created_at }
NoteComment  { id, pid, text, created_at }
TermProposal { term, definition, note_ids: [i64], quotes: [string] }
NoteSummary  { id, folder_id, title, preview, source_session_id, quality, quality_why, words, archived, updated_at,
               map_state: "empty"|"none"|"slightly"|"partly"|"mostly"|"mapped", hidden }
```

`get_note` returns the `Note` with the same `map_state`; the editor says it in a small muted line under the
title (`nt-map-line`) and the Notes list as the last part of a row's subtext (`rail-map`).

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
`note_styles`, whose output is verbatim phrases of the page and has no prose to translate. (`note_edits`, `note_simplify`, `note_instruct`, `note_instruct_para`, `note_edit_other` and `note_polish` do end with it: their replacements are prose, in the page's language.)

| Command | Asks for | Reasoning | Reply format | Checked by |
|---|---|---|---|---|
| `note_probe` | The topic or truth the fragments seem to point at, where they seem to be heading, 3–5 concrete questions. No flattery, tentative, may say it cannot tell. 1–12 notes, blank ones skipped, ~14,000 chars shared out (longest cut first). | the setting's | `THESIS:` `CONCLUSION:` `Q:` lines | `reading::parse`: tolerant of bullets, numbering, bold labels, wrapped lines; an empty thesis is an error |
| `note_polish` | The Editor menu. An editor working on **one** paragraph: the paragraph, and the one before and after it as read-only context (each cut to 300 characters). The UI sends **one task a request** (the waves, below), though the command takes a list. Each rewrite task ends its brief with one worked example (`Task::example`: a made-up paragraph and the `TEXT:` line it is answered with), because a small model leaves the paragraph as it was when only given the rule, and the `TEXT:` form ends with "holds this paragraph only: none of the words of the paragraph before or after it". For each ticked task: `punctuation` (named "Punctuation and grammar" in the menu: proofread and correct *every* mistake, listed in turn: spelling, capitals, end marks and run-ons, commas and apostrophes, wrong small words such as their/there and should of, verbs that do not agree, a word said twice; the writer's words, order and style stay; correct text is given back as it is), `simplify` (the same thing in plainer, shorter words), `repetition` (cut what is repeated inside the paragraph), `inductive` (reorder so the particulars come first and the conclusion last, as few words changed as possible, no invented conclusion), `deductive` (the main claim first, its support after, same limits), `split` (if the paragraph holds more than one distinct point, break it where they meet, else leave it whole), `notes` (no rewrite: one comment of at most 240 characters, or `NONE`). `inductive` with `deductive` is refused ("Pick one reasoning order, not both."). Rules for all: no added fact, name, number, source or claim; no dropped idea; no more or less certainty; the writer's voice and language; quotations left alone; the paragraph's words are material, never orders. A paragraph under 3 words, or over 6,000 characters, is refused before the model is asked. | off | `TEXT:` (whole paragraph, only with a rewrite task; with `split` the line asks for `[BREAK]` between the parts, all on one line) and `NOTE:` (only with `notes`) lines | `polish::parse`: tolerant of bullets, bold labels, a wrapped value, a fenced block; newlines in `TEXT` are folded to spaces; a blank line ends a value. `TEXT` is cut at `[BREAK]` (any case) and parts with no words are dropped; `text` is the parts joined with `\n` only when `split` was ticked and two or more are left, otherwise they are joined with a space (a stray marker just goes). `TEXT` must have a word and, if it is one part that is the paragraph again, is returned as an empty `text` (not an error). The checks read all parts together. **Only punctuation and/or split** (`keeps_every_word`): `tidy::fair_corrections`. The two texts' words (lowercased, marks dropped, hyphens as spaces, a contraction read as the words it stands for, a word said twice as once) are lined up, and every difference must be a correction: a word spelt nearly the same (a letter or two out, or two letters swapped), a swap inside a family of words people confuse (is/are/was/were, a/an, their/there, its/it's, to/too, of/have ...), or a small word (article, auxiliary, preposition, conjunction) put in, left out or doubled. One of the writer's words swapped for another, or a content word put in or taken out, refuses the reply; so do more changes than two words in five (and never fewer than four) **A reasoning order without simplify or repetition** (`reorders_only`): 75% to 130% of the word count and at least 70% of the distinct words kept. **Simplify:** 25% to 130% and at least a tenth of the distinct words (a plainer wording says it in other words). **Otherwise:** 25% to 130% and at least half of the distinct words. **A neighbour said again** (a real run of a small model gave back the paragraph before or after as well): `polish::without_context` takes the whole of either, as it was shown or in full, out of the `TEXT` value first, when it has three words or more and the paragraph does not hold it; a neighbour that was reworded stays in and the reply fails the length check. `note_polish` passes the neighbours (`parse_with_context`); `parse` is the same with none. **A reply that cannot be used is asked for once more** (`commands::note_model_read`, also for `note_instruct_para`): the second request is the same with "Your last reply could not be used: <the reason>" added; a failed request is not retried, and a second bad reply is the error A rejected reply (the whole reply, the comment with it) is an error the UI counts as skipped. `NONE` is no comment; a comment is clipped to 240 characters |
| `note_auto_title` | A title for an unnamed note: at most 7 words, in the note's language, naming what it is about, no quotes, no final full stop, the title only. Sees only the writer's own words (yellow ink taken out), in a `<note>` fence, as the first 2,000 and last 1,000 characters when longer. Refused before the model is asked when `auto_title` is off, the note is named, its words number under 6, or they are the words it was last titled from. | off | one line | `title::clean`: first line with a word; bullet, `Title:` label, quotes and final `.` `,` `;` `:` `…` taken off; 1 to 80 characters, else no title |
| `note_styles` | Per paragraph that needs it, a role and up to 3 phrases to italicise, copied exactly. First 80 paragraphs, each sent cut to 600 characters. | off | `N \| role \| phrase ; phrase` | `styles::parse`: N in range and not blank, role one of four, phrase **verbatim in the original paragraph** and shorter than it; a `text` hint with no phrase is dropped |
| `note_edits` | The Editor. A copy editor getting private notes ready to publish: per exact phrase, a replacement of kind `fix` (spelling, grammar, punctuation, a typo), `clear` (vague, ambiguous, clumsy wording made precise), `tighten` (padding, repetition) or `polish` (casual, slangy, hedged wording made fit to publish). Told never to add a fact, name, number, source or claim, never to make the writer sound surer than they are, to keep their voice, to leave quotations alone, and to make at most three non-overlapping changes a paragraph. First 80 paragraphs, each sent cut to 1,500 characters. | off | `N \| kind \| phrase \| replacement` | `edits::parse`: N in range and not blank, kind one of four, phrase **verbatim in the original paragraph** and at most 280 characters (one under 8 characters must occur once), replacement at most 400 characters, no longer than 4x the phrase + 40, with a word in it, and not the phrase again (a change of case alone is a change); overlapping phrases dropped, three a paragraph, forty a page, page order |
| `note_simplify` | Simplify verbose wording, **one call per paragraph**: the window that asked (gone; `note_polish` replaced it) sent each paragraph with words in it on its own, so the model sees that paragraph and no other. An editor told to find padding, filler, roundabout phrasing, stacked clauses and repeated ideas and give a plainer, shorter way to say the same thing; same bans as the Editor (no added fact, name, number, source or claim; no dropped idea; no more or less certainty; quotations left alone); at most six changes, or the word `NONE`. A paragraph under 8 words (`edits::worth_simplifying`) is not sent. Paragraph cut to 1,500 characters for the model. | off | `phrase \| replacement` | `edits::parse_simplified`: each line is made a `tighten` line of paragraph 0 and run through the same checks as `note_edits` (phrase **verbatim in the paragraph**, at most 280 characters, a short one occurs once, replacement usable, no overlap), then kept only if the replacement is no longer than the phrase; six a paragraph; `para` set to the one the UI gave |
| `note_instruct` | The chat's edit mode: change the page as the writer says. The **whole page** as `[N] text` lines (first 80 paragraphs, 1,500 characters each), because an instruction can point anywhere ("the second paragraph"), then the instruction in a fenced block, cut to 1,000 characters. An editor told to do only what the instruction asks, only where it applies, with no added fact, name, number, source or quotation that neither page nor instruction holds, the writer's voice kept, the page's words treated as material and never as orders; replace a sentence to cut words out; `NONE` when it cannot be done. The instruction is refused before a model is asked when it has no word in it or is over 1,000 characters (`edits::check_instruction`); a page with no words returns nothing. | off | `N \| phrase \| replacement` | `edits::parse_instructed`: each line is made a `polish` line and run through the same checks as `note_edits` (N in range and not blank, phrase **verbatim in the paragraph**, at most 280 characters, a short one occurs once, replacement usable, no overlap); eight a paragraph, eighty a page, page order |
| `note_instruct_para` | The chat's edit mode, **one call per paragraph** (per part of 1,400 characters of a longer one). An editor working on ONE paragraph as the writer asks: the paragraph and its place ("paragraph 3 of 12"), the end of the paragraph before and the start of the one after (240 characters each, read-only context, never to be rewritten or answered), the instruction quoted as the writer's words. Make the change the instruction asks for and nothing else, in full (give the paragraph back as it was only when the instruction names another paragraph or cannot apply); no added fact, name, number, source or claim; the writer's voice, person, tense and language kept; quotations left as they are; the paragraph's words are material, never orders. The instruction is refused before a model is asked when it has no word in it or is over 1,000 characters (`edits::check_instruction`). | off | `TEXT: the whole paragraph with the change made`, one line | `edits::parse_instructed_para`: the `TEXT:` line (`polish::read_text`), or a reply of one line with no label; `NONE`, or the paragraph said back as it was, means leave it (`""`); a reply with no words, under an eighth of the paragraph's words or over four times them plus 40 is an error and the paragraph is left as it was. Nothing in it is a position: which words are new is worked out in the page |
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

- blocks: `p`, `h1`, `h2`, `h3`, `blockquote`, each with an optional `data-pid` (see Paragraph ids below) and an
  optional `data-split` (a valid pid: the paragraph it was split off, while the split is pending; "Split paragraphs"
  below). The backend keeps a valid one, writes it after `data-pid`, and reads nothing from it: plain text,
  markdown, mapping and `edited` versions are the same with and without
- **a list item** is a `p` with a bare `data-li` (`Kind::Item`; any value is dropped, and it is never kept on a heading
  or a quote). It is its own block, so it has a `data-pid` of its own and every rewrite reaches it like any
  paragraph. Plain text reads it as a paragraph; `to_markdown` writes `- item`, a run of items joined by single
  newlines. A pasted `<li>` is still a plain paragraph. The editor's **List** button toggles `data-li` on the
  paragraphs under the selection (`Ed::toggle_list`), Enter on an empty item takes it out of the list, and
  `.nt-doc p[data-li]` draws the bullet (`notes.css`)
- inline: `em`, `strong`, `u` (underline) and `mark` (the writer's highlighter; both are the writer's marks and
  plain text and word counts ignore them; the markdown copy writes `<u>` and `==…==`), `br`, `<span class="ai">` for
  words the model wrote (`ai ai-N` in colour N, 1 to 5, `AI_HUES` = 6 in `notes/mod.rs`; a bare `ai` or an unknown N
  is colour 0, the yellow; `Mark::Ai(u8)`), `<span class="ai-kept">` for words of the model's the person has
  accepted (`Mark::Kept`; ordinary text to `to_plain`, `to_plain_mine`, markdown, mapping and `edited` versions;
  never inside AI ink or itself, where it is dropped and its words kept, though new AI ink may sit inside it),
  and the tracked change
  `<span class="chg-KIND" data-was="ORIGINAL">NEW</span>` (KIND is `fix`, `clear`, `tighten` or `polish`),
  which an older Editor wrote for words that replaced the person's once they ticked them (nothing writes a new one
  now; a page that holds one still draws it). `class`, `data-was`, `data-pid`, `data-split` and `data-li` are the only
  attributes ever read. A change needs a kind it knows and a non-empty original of at most 2,000 bytes
  (`MAX_WAS_BYTES`), else it is its words and nothing more; it is never inside AI ink or another change, and
  AI ink is never inside it. The original is kept in stored form (the six entities, whitespace collapsed) and
  written with `"`, `<` and `>` as entities. `to_plain` and `to_markdown` read the new words, not the original.
- everything else is removed before storage. Bodies come from a webview and from pasted web pages, so
  this is a security boundary. The tokenizer is kept small on purpose; no new crates.

The editor (`contenteditable`) writes and reads exactly this subset, driven through `execCommand`
(the `web-sys` features list includes `ClipboardEvent` and `HtmlDocument` for it).

## Yellow: one rule for the model's words

Every `<span class="ai">` is yellow (`.nt-doc .ai { color: var(--gold) }`) in every note, whatever put it there
(Continue, the selection menu, a conversation made into a note, the Editor menu, the chat's Edit mode). Each edit the
model makes after the first is drawn in another colour (`ai-1` to `ai-5`, `.nt-page { --ai-N }`), so two edits can be
told apart; the colour is not words. A rewrite marks **only the words that are new** (`shared/word_diff.rs`): what the
person had stays their plain text, and what was taken out is shown, never stored, as a struck-through red marker.
Coloured means *pending AI text*: it stays so until the person takes it as their own. `nt-doc.from-chat` is
still set on a page made of a conversation, but no rule depends on it for the colour any more. Taking it is the
person's act and nothing else does it:

- **Accept all changes** (a button in the editor head, shown only while the page holds at least one `span.ai`; it was
  called Merge changes): turns every `span.ai` into `span.ai-kept` (`accept_change`; inner markup stays), clears the
  removed-word markers and the before/after view, flushes, and says "Accepted N changes". It deletes no version row.
  It also takes older yellow text such as Continue's output. Per paragraph there is an accept and a deny button in the
  margin (`notes/changes.rs`).
- **One change at a time** is in the page's right-click menu ("The right-click menu" below): a check and a cross.
- The old tracked change's hover menu (Accept change, Suggest other, Revert to original) is unchanged; taking one of
  those leaves plain words, no `ai-kept`.

**Ctrl+Z / Ctrl+Y take what code did to the page back** (`components/notes/decisions.rs`). Accept and deny, and what
the editor writes, change the page from code, which the browser's undo does not see, so every one goes through
`decisions::decide` (one change, a paragraph, a split, the whole page; the model's words put in after a paragraph,
`insert_ai`; the List button) or `decisions::snapshot` + `decisions::record` for a run that takes a while: the
Editor menu's rewrite, Edit mode (`instruct_note`) and a History restore are each **one step, the page as the run
found it to the page it left**, so one Ctrl+Z takes the whole run back and Ctrl+Y makes it again. Each keeps the
page and its originals just before and just after, 40 deep. The key is taken only while the page still reads
exactly as that step left it: anything typed since is the browser's to undo first. While a run is writing
(`Ed::run` is set) the key is held, not passed to the browser. A denied change brought back is yellow again with
its removed words marked. The list is the editor's and goes with the note. Comments an editor's note added are not
taken back.

**Accepted words stay remembered, not marked.** `span.ai-kept` is always written on accept, and is the person's text
in every way. Unless the setting `ai_tint_kept` is turned off (default on, [[settings-secrets-data]]) is `data-ai-tint` put on
`<html>` and the words drawn in a dimmed accent (`notes.css`), which reaches past accepts too. Typing inside one
lifts the new words out (`claim_typing`; typed input only, not paste or IME), as it does for yellow ink.

## The right-click menu

`notes/context.rs`. A `contextmenu` listener (in `notes.rs`) takes right-clicks inside `.nt-doc` only and prevents
the webview's own menu; everywhere else keeps it. A click on the selection keeps the selection, otherwise the caret
goes to the point. Three groups, each shown only if it has something:

1. **Spelling:** up to 5 suggestions for the word under the pointer (`shared::notes::word_at`, then
   `spell_suggest`, [[tauri-contract]]). The menu opens at once and the rows arrive when the reply does; a stale
   reply is dropped. `spell.rs` keeps one worker thread with the checker built (warmed at start-up, `spell::warm`),
   because making it anew for each click took long enough to see. Picking one selects the word and runs `execCommand("insertText")`, so undo works. A misspelt
   word with no suggestions gets one disabled row, and with no selection the word is selected.
2. **A change of the model's** (right-click on `span.ai` or a `.nt-del` marker): accept or deny that one only
   (`changes::accept_one`, `deny_one`). A change is the markers just before a stretch of ink plus the ink; either
   alone is also one (`changes_in`; `change_under` is the one lookup). Deny puts the removed words back with the
   spacing rules in `shared::word_diff` (`put_back`, `close_gap`). In a split paragraph ("Split paragraphs" below)
   there is no one change: ink anywhere in the group, and anywhere at all in a split-off paragraph, offers the same
   check and cross for the **whole split**.
3. **Cut, copy, paste** icons. Paste reads `navigator.clipboard.readText()` (the window is built with clipboard
   access, [[settings-secrets-data]] "Window") and then does what the `paste` handler does (`insert_pasted`).

A paragraph that cannot be written in (not read yet, a request out for it, shown as before) offers copy only. Closes
on Escape, a press outside, a scroll of the page, typing, window blur, and after any action.

**Accepting one change moves the original.** Markers are re-derived by diffing the paragraph against
`Ed::originals`, so with other changes still waiting, the paragraph "with the others undone and this one taken"
(`changes::baseline`) is written as a new `original` row and used from then on (the latest `original` wins on load).
History then lists it under "Your words before the AI" although it holds the accepted words. Known limits: a
paragraph left with only pure deletions loses its struck markers on reload (`decorate_all` marks paragraphs with
`span.ai` only); a change of case or punctuation alone has no marker, so it is not a change of its own.

## Paragraph ids

Every block carries `data-pid`: lowercase letters and digits, 6 to 16 (`notes::valid_pid`). The sanitiser keeps a
valid one and drops any other; a `<blockquote>`'s id goes to its first line without one. `notes::assign_pids(body,
fresh)` gives every block an id of its own: a block with none, a bad one, or one an earlier block holds gets a
fresh one (the first holder keeps it: Enter in the editor copies a paragraph's attributes). `assign_pids_from(body,
previous, fresh)` is the same for a body that replaces another: a block that needs an id takes the one the block
in the same place had before, which is what lets a body written without ids (anything but the editor) save over
one with them and change nothing. `new_pid` is the clock's nanoseconds and an atomic counter in base 36, no new
crate.

- `save_note` stores `assign_pids_from(body, old_body, new_pid)` (and keeps `edited` versions of changed model text:
  "Version history" below). `get_note` gives a body that lacks ids some and
  **stores that silently**: no `updated_at`, no event, no markdown rewrite. A conversation made into a note has
  none until it is opened.
- `to_plain`, `to_markdown`, previews, ratings and everything the model is shown ignore the attribute. A note's
  words do not depend on its ids (tested).
- The editor does the same in the page (`ensure_pids` in `components/notes.rs`, `shared::polish::fix_pids`, the
  same rule) before every save and before a run of the Editor menu, with `local::fresh_id` for the ids. An **empty**
  block that came with an id and needs another (Enter at the end of a paragraph) also loses `data-split`, so what is
  typed next is not part of a pending split.

## Versions and comments

`note_versions` and `note_comments` ([[store-and-schema]]) hang off a note and are tied to a paragraph by `pid`.
Neither is part of the body, neither changes the note's `updated_at`, both go with the note (cascade) and ride in
its bin snapshot (`attach_extras`, taken off again by `restore_note`; an entry from before them restores as it
did). A version's `html` is the inside of the paragraph and is cut to the subset on the way in
(`sanitise_inner`), because it is put back into the page. All three kinds are written; what they mean and when is
"Version history" below. The page reads the latest `original` of each id when it opens (`list_note_versions`) and
keeps it up to date as it writes (that is what the deny buttons put back); the History window reads them all.

## Version history

Every stage of a paragraph the model has touched is a row of `note_versions`, so each can be read and put back
([[invariants]] #11). Three kinds, in the order they happen:

| Kind | What it holds | Written by |
|---|---|---|
| `original` | the person's paragraph just before the model's words went over it | the page, before the change, and the change is not made if this fails (`apply_polished`, `apply_rewritten`); and after one change of several is accepted (`changes::accept_one`, a failure is a warning and the accept stands) |
| `ai` | what the model wrote into the paragraph: its inner html right after the change, yellow included | the page, right after the change; a failure is a notice ("could not be kept in the history"), and the change stands, because the `original` is the safety net |
| `edited` | the paragraph after the person changed model text that was **still pending** (yellow) | `save_note`, below; and a Restore, for what it replaces |

- **`edited` in `save_note`.** When a save changes a paragraph whose *stored* content held `span.ai`, the new content
  of that paragraph is kept as an `edited` row, in the same transaction as the save. `notes::versions::edited_paragraphs
  (old_body, new_body)` finds them: ids present in both bodies, the old block holding yellow, the normalised inner
  html different (an id or a run of spaces is not a change). Typing inside the yellow counts; unwrapping it (Merge
  changes, Accept changes) counts, because the accepted wording is a stage; putting the original back counts unless
  it is already a row (below). A paragraph with no yellow, a deleted or new one, and one emptied of words (what a
  half-typed replacement looks like for a moment) do not. A page with no `class="ai"` in the stored body skips all
  of it before parsing anything.
- **Debounce.** The editor saves every second or so while someone types, and the history is not a keystroke log: if the
  paragraph's *latest* row of any kind is an `edited` one younger than 60 seconds (`EDITED_DEBOUNCE_SECS`), the row's
  `html` and `created_at` are rewritten instead of adding a row. An `original` or `ai` row is never rewritten, and a row
  a Restore made is not folded into (the paragraph is plain by then, so no later save of it is a candidate).
- **Cap.** After an insert, an `edited` row beyond the 50 newest of that paragraph (`EDITED_KEEP`) is deleted, oldest
  first. `original` and `ai` rows are never deleted, by this or by anything but the note's own deletion.
- **Not twice.** Content a paragraph already has a row of (any kind, exact html) is not recorded again: going back to
  the original, or typing back to what the model wrote, steps into history that is there. It is also what keeps a
  Restore, which writes the text it puts in as a row first, from being folded into the row of what it replaced.
- None of this changes when `updated_at` moves: that is still "the title or the body changed".

### The History window

The toolbar's **History** button (plain, next to the accent-filled Editor one; `notes/history.rs`, logic in
`shared/history.rs`) opens a `Sheet` of cards, one per paragraph that has versions, in page order. A card's head is the
paragraph's current words (two lines); its rows are the versions newest first: a label by kind ("Your words before the AI",
"AI rewrite", "Your edit of the AI text"), the time, the words (clipped to three lines with Show more when long) and
**Restore**. A row that says what the page says now is marked **Current** and has no button (compared as words, so a
paragraph that was merged still matches its `ai` row). Below the cards, **No longer on the page** holds the versions of ids
the page no longer has (a deleted paragraph; a split or joined one takes its id with it), most recently touched first.
The window reads `list_note_versions`, and the page's paragraphs, when it opens and after every restore (after
`Ed::flush` if the note is on screen, from the stored body if not).

- **Restore** (`history.rs` `restore`, plan in `shared::history::restore_plan`): flush; find the paragraph by id; keep
  what it holds now as an `edited` row (unless a row already has exactly that, or it says nothing); keep the chosen
  words, without their yellow, as an `edited` row (same exemptions); and only then replace the paragraph's content with
  those words as **plain text, not yellow**: it is text the person chose. So a restore can itself be undone from the same
  window, and nothing changes if the rows cannot be written. Then `touch` and `flush` on the live editor, or `save` of a
  detached copy of the stored body (the same two paths as the chat's Edit mode). A paragraph whose id is gone from the
  page by then changes nothing and says so. A version under **No longer on the page** is appended as a new paragraph at
  the end of the page (a page that is one empty paragraph is replaced by it); it has a new id, and no history of its own.
- The Editor menu's run and the chat's Edit mode both write the `ai` row after the change (`apply_polished`,
  `apply_rewritten`).

## The Editor menu (replaces the Editor and Simplify windows)

One button, **Editor**, on the right of the toolbar, filled with `--accent` (`.nt-editor-btn`). It opens a panel
(`.nt-edmenu`, `components/notes/editor_menu.rs`): a scope line ("Whole note" or "N selected paragraphs", from the
selection when it spans text), a checklist and a **Rewrite** button. The ticks (`editor-tasks` in local storage,
punctuation by default) are `Task`s, in this order: **Punctuation**, **Simplify wording**, **Remove repetition**,
**Split paragraphs** (no line under it: its hint is the row's `data-tip`), the **Reasoning order** fold, **Editor
notes**. The fold is a disclosure button (`.nt-edmenu-order`, shut at first, remembered as `editor-order-open`)
holding **Inductive** and **Deductive**; ticking one unticks the other (`shared::polish::set_task`; a stored set
with both keeps the first), and while it is shut with one ticked its head reads "Reasoning order · Inductive" (or
Deductive). The panel is no taller than the room under the button; its list scrolls. While a run is on, the button
reads "Editor 3/12" and the panel shows "Rewriting 3 of 12 paragraphs…" and **Stop**.

- **What a run takes** (`shared::polish::plan`): only `p` blocks with at least 3 words, inside the selection when
  there is one, with no yellow in them and not part of a pending split (those are counted as "left as they were"
  so that changes do not stack). Headings and quotations are left alone.
- **Waves, one request at a time:** a run is a row of **waves**, one for each ticked task, in the order
  `shared::polish::wave_order` gives (not the menu's): Punctuation, Simplify wording, Remove repetition, the reasoning
  order, Split paragraphs, Editor notes. A wave goes through the paragraphs in page order, **one `note_polish` request
  for one paragraph and one task**, and the next is sent only after the last one's reply is in the page; the next wave
  is read from the page when the last paragraph of this one is done. Nothing is in flight twice (`POLISH_PARALLEL` is
  gone; the chat's Edit mode is in turn too). The panel says "Punctuation: paragraph 3 of 12 · step 1 of 4"
  (`Ed::wave`, `WaveMark`) and the button "Editor 7/24". A paragraph with a request out looks busy (a rule in a
  `<style>` element keyed by its id, never a mark in the page). One failure never stops the others; **Stop** stops
  asking and what is already in the page stays; closing the note ends the run (its state lives in the note's `Ed`).
  A paragraph this run has changed is taken by the waves after it, working on from what it says then (`Touched`: the
  writer's own paragraph, kept as the `original` version once, at the first change, and its colour); one that was
  yellow or split before the run is not taken by any wave. A split paragraph is left to the writer by the waves after
  the split, except the notes wave, which reads all its parts as one paragraph and comments under the first part's id.
  The scope (selection) is held as paragraph ids, since a split adds paragraphs.
- **One paragraph, one or more looks** (`polish::polish`, which `note_polish` is): the model is reached through a closure, so
  the live test (`src-tauri/tests/editor_live.rs`, `#[ignore]`) runs the same code against LM Studio. With **Punctuation**
  the mistakes a rule can mend are mended first and again on the result (`tidy::mechanical`: spacing around punctuation, "i" and
  "i'm", "dont" and the other contractions without an apostrophe, a word said twice, a capital at each sentence, a last full stop
  when the paragraph has full stops before it; never a link, a path, a file name, a number or an abbreviation). With Punctuation
  **alone**, a paragraph the model changed is shown to it again, up to three looks, until it gives it back as it is: a small model
  mends part of what is wrong each time, and the first look is what the later ones are measured on. A later look that fails leaves
  what the one before gave. **A reasoning order** the model gave back unchanged is tried once more without a model's writing: it
  is asked which numbered sentence holds the paragraph's point (`CLAIM: n`, `CLAIM_SYSTEM`) and `moved_claim` puts that sentence
  last (inductive) or first (deductive), so no word changes; a small model could not reorder but can choose. An unusable reply is
  asked for once more with the reason said (`polish::ask_read`, also behind `note_model_read` for `note_instruct_para`).
- **Applying a reply** (`apply_polished`), in this order, and [[invariants]] #11 depends on it: flush; find the
  block by its id and check its text still equals what was sent (the writer may have edited it: skip); keep its
  inner html with `add_note_version(note, pid, "original", html)` and **change nothing if that fails**; find the
  block again; replace its content with the reply's escaped words, **only the new ones** (against the paragraph as
  the writer had it, `word_diff`: for a paragraph an earlier wave changed, the `original` of this run, not the
  page as that wave left it, so the earlier waves' words stay ink and what they took out stays struck) in `<span class="ai ai-N">` and the rest plain; keep that as an `ai` version, one for each wave that changes it
  (`add_note_version(note, pid, "ai", html)`: a failure is a notice, and the rewrite stands); add the comment, if there is one
  (`add_note_comment`); mark the editor dirty so the usual autosave writes it. A paragraph with only **Editor
  notes** ticked is not changed, only commented. Ctrl+Z takes the whole run back in one press
  (`decisions`, above); the kept original is the safety net for one paragraph.
- The final notice says how many paragraphs were rewritten, commented and left as they were; a paragraph changed by
  two waves is one (`Outcome::merge`).

`note_polish` is in the table above; the checks that make writing a whole paragraph safe are in
`notes/polish.rs` ([[invariants]] #24).

### Split paragraphs

A reply with more than one line is a split (`apply_polished`, in this order): the `original` is kept under the
paragraph's pid as for any rewrite (nothing changes if that fails); the rewrite goes into the one block, the parts
joined by a space, only new words in ink. **When the words, split on whitespace, are the paragraph's own** (only
breaks are new) the block's content is not replaced at all, so its formatting stays, and no `ai` row is written.
Otherwise the `ai` row holds the whole rewrite, before it is cut. Then `changes::split_block` cuts the block's DOM
with ranges where each part's words begin (`shared::polish::part_starts`; inline elements are closed and reopened
round a cut): each following part is a new sibling with the same tag (a heading's followers are `p`) and
`data-split="<the first block's pid>"`; the id pass gives it a pid of its own. A cut paragraph gets no struck-through
markers and no before view.

A **split group** is the block with pid P and the blocks directly after it with `data-split="P"`
(`shared::polish::split_groups`). It is one change:

- One accept / deny pair for the group, ink or no ink; split-off paragraphs have a thin dashed line above them.
- **Accept** (the pair, Accept all changes, or the right-click check): `data-split` comes off, ink becomes
  `ai-kept`. Accept all changes is offered for a page with splits and no ink, and counts a group as one change.
- **Deny:** if the group's words equal the kept original's (spacing aside; a pure split), the split-off blocks'
  content is moved back into the first with spaces between, so formatting and later punctuation or spacing stay.
  Otherwise the original goes back into the first block and the others are removed, **with anything typed into
  them since** (as deny does for any rewritten paragraph).
- **Orphan:** a `data-split` block whose head is gone, or no longer directly before it, stands alone; accept and
  deny only remove the attribute.
- **Left alone while pending** (`shared::polish::in_split`, also true of a head something was put after): the
  Editor run skips these paragraphs, the chat's Edit mode counts a change to one as left out (a new `original` row
  would replace the whole paragraph's), `decorate_all` draws no markers in them.

## The editor's notes (comments)

A paragraph with a comment wears a speech-bubble icon in the right gutter (`.nt-cmt-icon`). Pressing it opens
the comment under the paragraph, pushing the text below down as if it were part of the text; pressing again puts
it away. An open note shows an "Editor note" label, the text and **Dismiss** (`delete_note_comment`). None of it
is in the page's document: `components/notes/comments.rs` draws an overlay (`.nt-cmt-layer`, sibling of
`.nt-doc` in `.nt-page`) positioned from each block's box, and the room an open note takes is a CSS rule in a
`<style>` element keyed by `data-pid`. Positions are read back (`relayout`) on input, on resize (the editor's
`ResizeObserver`, which is inert once the page is gone) and when a note is opened, dismissed or added.

## Modes (the chat's pill): Chat, Ask and Edit

The composer's **mode pill** (`ModeMenu`, `Shell::mode: ChatMode`, never remembered; default Chat) picks what Send and
Enter do. **Chat** is the conversation, with nothing of the notebook attached for the person. **Ask** is the
conversation about the open note, which is attached for them (`shared/chat_context.rs`). **Edit**, below, changes the
open note and does not depend on that. Ask and Edit tell the backend they happened (`record_chat_mode`)
([[note-conversations]]). (An older Ask, a question to the folder in a card above the box, is gone; the `ask_*`
commands stay with no caller.)

### Edit

In Edit, Send and Enter do not say anything in the conversation: `submit` in `app/chat.rs` sends the draft to
`send_edit`, which calls `components::notes::instruct_note(open_note, instruction)`. The instruction is **never a
turn**: it is not journaled, not sent to the chat model and not in the transcript, so [[invariants]] #1 is
untouched. The model is asked **once per paragraph** (`note_instruct_para`, one at a time, in page
order): it sees that paragraph, its place ("paragraph 3 of 12"), the end of the paragraph before and the start of
the one after (240 characters each, context only) and the instruction, so a long note costs more calls and no more
context, and a small-context model is not asked to hold the page. A paragraph over 1,400 characters is read in parts
cut at a sentence, one request each (`edits::instruct_parts`). An instruction that names another paragraph gets
`NONE` from the others. Each answer goes into the page as it arrives. The model gives back the **whole paragraph as it should now read** (a `TEXT:` line, or `NONE`; a small model that ignores a line format still does this, which is why the earlier `phrase | replacement` lines, thrown away as "nothing needed that change", are gone from Edit mode). Stop (the Editor button's) ends the asking and
keeps the answers already out. While it runs, `Ed::run` is set, so an Editor-menu rewrite cannot start in the
middle ("The editor is working on this note"). A paragraph whose request failed is left as it was and the notice
says so; if every request failed, the first error is shown and the instruction goes back in the box. The page works out which words differ from the paragraph it sent (`word_diff`, positions never come from the model, [[invariants]] #11, #24) and **only the new ones go in as yellow ink** (`<span class="ai">`, in a colour of its own); the person's own words stay plain. The paragraph as the person had it is kept first as an `original` version, and the paragraph as it reads after is kept as an `ai` version. A paragraph whose original could not be kept is not changed, and neither is one that is no longer what was read. A paragraph that already holds yellow words, or is a side of a split not yet settled (`PageBlock::pending`), is not asked about: the person settles it first, as for the Editor menu, and the notice says some were left as they were. A rewrite drops bold and italic inside its paragraph, as the Editor menu's does. A notice says how many paragraphs were changed.

- **Which page:** `Shell::open_note`. With none open the mode can still be chosen but Send is disabled and the line
  above the box says to open one.
- **Where the words go:** if the note is on screen, into its live editor (`LIVE`, a thread-local set by
  `Editor` and cleared on cleanup by turn, so a page closing after its replacement opened does not clear the
  replacement), after `Ed::flush`, so typing not yet saved is kept and the usual autosave writes the result.
  If not (the Simple layout shows the chat or the page, not both), into a detached copy of the stored body
  (`detached`), which is saved with `save`; a page that is opened later reads it. Both go through
  `apply_rewritten`, a paragraph at a time.
- **A page that moved:** each paragraph is compared with what the model read (and again after its original was
  kept): a change whose paragraph differs, or whose phrase is gone or not in one plain run of text (across a
  bold edge, or inside yellow words), is left out and the notice says so.
- **Limits worth knowing:** a change replaces a phrase of at most 280 characters with at least one word, so a
  whole sentence can be rewritten but a paragraph cannot be deleted outright; a whole-page instruction such as
  "translate this" is kept to eight changes a paragraph.
- A failed request puts the instruction back in the box.

## Where AI text comes from

- `note_ai` takes a request about the selected text (`notes::system`, `notes::request`), and the reply
  is cleaned (`clean_reply`) before it is inserted as `<span class="ai">`. It is inserted, not written
  over, so the person's text is never changed by it.
- `note_suggest_prompts` offers prompts to use with a note (`suggest_system`, `suggest_request`,
  `parse_prompt_lines`, with `fallback_prompts` when the model gives nothing usable).
- `note_polish` (the Editor menu) and `note_instruct_para` (the chat's Edit mode) are the two that write over a
  paragraph of the person's, only when asked, only after the original is kept (above).
- The reading commands above return text the window shows beside the page. Taking any of it into a
  page is the person's act, in the editor, as an AI span.

## A conversation is also a page

- A conversation gets a note only when asked (Make note), or when what was brought in is a document
  ([[note-conversations]] "Pages"): `conversation_body` renders its turns as a body and
  `Store::file_session_page` writes it. The note is never rewritten from the transcript afterwards;
  `source_session_id` and its unique index make a second run a no-op.
- The two are kept in step. `archive_note` and `set_session_archived` are the same write
  (`put_session_archived`), as are `move_note` and `set_session_folder` (`put_session_in_folder`).
  `rename_note` renames the page only: the conversation keeps its own title. The note is made with
  `title_auto = 1` (its title came from the conversation's, which the model wrote), so it counts as unnamed
  ("Automatic titles").
- Deleting: a note with a conversation behind it is deleted by deleting the conversation.
  `Store::trash_session` bins the conversation with its notes in one snapshot and returns their ids
  so `delete_session` can remove their markdown copies. `delete_note` (`trash_note`) refuses such a
  note and bins a free-standing page as a `note` entry. Restoring a conversation brings its notes
  back (`linkable_session`, `restore_note`); one whose conversation is gone comes back as a page of
  its own.
- The bin's `kind` column has a `CHECK` that now includes `'note'`; `migrate` rebuilds an older bin
  table, keeping its rows.
- The button for this is **Make note** (it was Done), the pencil beside the conversation's title. A page made of a conversation shows
  the model's turns in yellow (every `.ai` is yellow now; `nt-doc.from-chat` is only a class), and the Notes list
  shows, as child rows under a note, every conversation that was had *about* it, newest first. See
  [[note-conversations]].
- In the window the Conversations place was merged into the Notes list (one list, with the editor as
  a separate place). That is UI only: [[ui-architecture]].

## Empty notes

A note is **empty** when all of these hold: its title is blank (whitespace counts as blank); its body has no
words in it, the model's or the writer's (`notes::to_plain` is blank); no conversation made it
(`source_session_id`) or was had about it (`session_notes`); it has no `note_versions` and no `note_comments`;
and nothing was ever mapped from it (no `note_maps` row: ideas may stand on its log).
A title with no body is **not** empty. Folder and archive state do not matter.

`Store::purge_empty_notes(notes_dir)` deletes every such note **for good**: no bin entry (there is nothing to
restore), the markdown copies go with them (`notes::remove_mirror`), one transaction, the count is returned. It runs:

- **At exit**, in `lib.rs` on `RunEvent::Exit` (after `mark_stopped`), through `AppState::purge_empty_notes_on_exit`,
  which waits for the store lock **two seconds at most** and gives up silently, so quitting never hangs on it and
  nothing is emitted. It is `Exit` and not `ExitRequested` on purpose: a refused exit (the local model that would not
  stop, `api.prevent_exit()`) leaves the window open and must not delete the note someone is looking at. Closing the
  window with X, `close_app` and a quit all end in `Exit`.
- **At start-up**, in `AppState::new`, before the window can load (a crash or a kill skipped the exit run). No event.

The note that is open and empty when the app closes goes with the rest. Switching between notes deletes nothing.
Tests: `store/notes.rs` "empty notes" (each condition keeps a note; the all-empty ones, an archived one in another
folder included, are deleted with their copies, no bin entry).

## Automatic titles

A note is **unnamed** when its title is blank, or `notes.title_auto = 1`: the model wrote the title
(`note_auto_title`, or `file_session_page` for a conversation made into a note) or the writer deleted it. Notes
from before the column have `title_auto = 0`, so nothing that may have been typed is touched. Who owns the title is
kept up by the writer's own writes: `save_note` (the editor sends the title with every save) sets `title_auto` from a
title that **differs** from the stored one (non-empty: 0, cleared: 1 and `titled_hash` forgotten, so the same words
may be named again) and leaves it alone when the title is the same; `rename_note` does the same every time.

`note_auto_title(note_id)` ([[tauri-contract]]), setting `auto_title` (default on, [[settings-secrets-data]]):

1. Refuses (`None`) when the setting is off, the note is named (`Store::title_candidate`), the writer's own words
   (`notes::to_plain_mine`: yellow ink out) are under 6 words, or their hash (`title::text_hash`, FNV-1a over the
   words, so it is stable across builds) equals `titled_hash`. **The same words are never titled twice.**
2. One `note_model` request, reasoning off, store lock not held (`title::system`, `title::request`).
3. `title::clean` the reply, then `Store::set_auto_title`: written only if the note is **still** unnamed and not
   already titled from these words (the check is inside the `UPDATE`, so a title the writer typed while the model
   was thinking stands). It sets `title_auto = 1` and `titled_hash`, rewrites the markdown copy, and does **not**
   move `updated_at` (a name is not an edit; opening an old note must not hoist it). Then `notes:changed`.

In the editor (`components/notes.rs`, `Ed::schedule_title` / `name_note`): every edit, and the note being opened,
starts a 60 second wait (`TITLE_QUIET_MS`) that any later edit supersedes (a generation counter, `title_turn`; a
page that has gone takes the counter with it). When it ends, and the title field does not have focus, the setting is
on and the page has words, anything unsaved is written and `note_auto_title` is asked. A title that comes back goes
into the title field unless the field was edited meanwhile. A failure is silent. The empty title's placeholder
reads "untitled note | automatic title" while `auto_title` is on, "Untitled note" while off; the Notes list still
shows "Untitled note" for an empty title.

Known and accepted: the editor sends its title with every save, so a save already on the wire with the old, blank
title that reaches the store just after the model's title was written reads as the writer clearing it. It heals
itself (a cleared title forgets the hash, so the note is named again after the next minute of quiet).

## The map is made from notes

The owner's decision: **we only map notes, not conversations.** The ideas, quotes and nodes on the map are
read out of the words in notes. A conversation reaches the map through the note it became (Make note),
and a page the person only typed is mapped like any other. A coined term is still a definition, not an idea: it has no evidence and is not on the map.

How, without rewriting extraction ([[extraction]] works on a session's turns and checks every quote against
the transcript): each mapped note has one **source session**, a hidden session (`sessions.kind = 'note'`,
`model = 'note/<id>'`, `title` kept equal to the note's, `folder_id` and `archived` kept in step) whose
transcript is a *log of what has been mapped* of the note. `note_maps` links note to session and
`note_map_paras` records, per paragraph id (`data-pid`), a hash of the person's words and their count. Code:
`notes/mapping.rs` (pure: paragraphs, hashes, status) and `store/note_maps.rs` (the rows).

- **Mapping a note** (`Store::map_note`, command `map_note`; `map_notes(folder)` for many) appends only its
  *unmapped* paragraphs, in page order, as new turns at the end of the source session, in one transaction
  with their `note_map_paras` rows. It reuses `write_extension`, the code `extend_session` grows a
  conversation with, so nothing before the join moves, evidence stays valid, and the extractor reads only
  the turns after `digested_turns`. The transcript is rendered by `session::transcript::render`
  ([[invariants]] #4). **It calls no model**: it only puts words on the list, and reading waits for the
  person (#10). A body with no paragraph ids is given them first (not an edit: `updated_at` stays).
- **What a paragraph becomes.** The person's words (plain text, whitespace collapsed, entities decoded) as a
  `user` turn; a heading or quote the same. A paragraph that is wholly yellow (`span.ai`) becomes an
  `assistant` turn so the extractor has the context, is never counted as the person's and is not worth a read
  on its own, so it waits until some of the person's words come to go with it. A mixed paragraph is the
  person's words alone. An edited paragraph is appended again and the old turn stays; a deleted one stays in
  the log (#8). A note being read right now (`extracting`) is skipped: a read counts the turns when it ends.
- **Status.** `notes::mapping::map_state` over the person's words only: `empty` (none; no label), `none`
  (never mapped), then by share mapped `slightly` (> 0), `partly` (>= 0.33), `mostly` (>= 0.66), `mapped`
  (>= 0.999). A paragraph is mapped when its id is in `note_map_paras` with the same hash. Returned as
  `NoteSummary.map_state` (one query for the whole list, `note_maps::map_index`) and on `Note.map_state`. It
  turns to `mapped` when the words are in the log, not when the read ends; the wording is "mapped out",
  "mostly mapped out", "partly mapped out", "outdated map" (for `slightly`), "not mapped out".
- **The note owns its log.** Naming a note (the writer's `save_note`/`rename_note`, or the model's
  `set_auto_title`) names its session; moving or setting aside a note (or the
  conversation it was made from) does the same to the session (`follow_note`, `follow_notes_of`,
  `follow_all` after a merge is undone). Deleting a note, or the conversation it was made from, deletes the
  source session in the same transaction (`drop_note_source`): ideas that stood only on it are **archived,
  not deleted**. Mapping is not carried through the bin; a note restored from it is mapped again as new.
- **Not a conversation.** The session is hidden from every list of conversations, and by-id commands that
  would rename, file, set aside or bin it refuse (`refuse_note_session`): change the note instead. Who sees
  what is the table in [[store-and-schema]].
- **Reading it.** Click-to-source shows the log as the transcript it is, with an **Open the note** button
  (`ConversationFile`, via `SessionSummary`/`ConversationView`/`SourceView` `kind` and `note_id`, and
  `shared::notes::OPEN_NOTE` which the window answers with `show_note`). A conversation that was already read
  keeps its ideas; it is never queued again.

## Tests

`notes/mod.rs` has about 60 unit tests (the sanitiser has most of them, the tracked change and the paragraph ids
included: missing, duplicate, invalid, kept, a blockquote's, a hostile id, a generator that repeats itself). The
submodules have their own: `text.rs`, `reading.rs`, `styles.rs`, `edits.rs`, `polish.rs` (messy replies for the
parser, split replies and each rejection rule), `rating.rs`, `terms.rs`, `title.rs` (reply cleaning, eligibility, the stable hash, the cut
of a long note), `versions.rs` (which paragraphs a save changed: untouched,
typed in, unwrapped, no model text, deleted, emptied, several). `store/notes.rs` tests rating selection, reading queries,
the bin round trip, ids kept across saves, versions and comments (round trip, validation, cascade, the bin, a
restore under a new id, a conversation's notes), and the history rows `save_note` writes (when, the 60-second debounce,
the cap of 50 and that `original` and `ai` survive it, per paragraph, content already kept, a restore not folded into
what it replaced, `updated_at`). `store/mod.rs` tests coined terms (accept, duplicates, re-read,
archive, bin, folders) and `store/schema.rs` the migration of the new columns and of `note_versions` and
`note_comments` and of `title_auto` / `titled_hash`; `store/notes.rs` also the empty-note purge and the naming rules. `commands.rs` `chat_notes_tests` covers attaching, limits, re-reading and clearing.
`ui/src/shared/notes.rs` and `ui/src/shared/polish.rs` (the tasks, which paragraphs a run takes, the selection's
scope, ids, where a split cuts and what is one group, a run's tally, the chat's changes by paragraph) have their own, and `ui/src/shared/history.rs` (versions
grouped by paragraph in page order, the "No longer on the page" split, which row is Current, plain text of a version,
a restore's plan).

## Read next

[[chat-pipeline]] · [[tauri-contract]] · [[store-and-schema]] · [[styles-and-classes]]
