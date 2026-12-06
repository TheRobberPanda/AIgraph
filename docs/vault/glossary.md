---
title: Glossary
tags: [aigraph, glossary]
---

# Glossary

Use these words in code, comments and UI. Where the UI and the code use different
words, the UI word is what the person sees and the code word is in parentheses.

- **Conversation** — one stretch of talk with the model, from start until archived.
  (`session`, `Conversation` in `chat/`.) Also "session" in code; the UI says
  conversation.
- **Live conversation** — the one being had right now, held in memory and journaled.
  (`commands::Conversation`, `journal::Live`.)
- **Turn** — one message, from the person or from the model. Stored in `turns`.
- **Session** — an archived conversation (`sessions` row, `kind = 'chat'`). Has a category (only if the person set one, or from before categories stopped being guessed), subtags, a
  title, an extraction state, a note once filed.
- **Source session (of a note)** — the hidden session (`sessions.kind = 'note'`) that logs what has been
  mapped of one note: its turns are the note's mapped paragraphs. Not a conversation; the reading pipeline
  hangs on it. `note_maps`, `store/note_maps.rs`. The UI calls it the note: the Ideas panel groups "By note",
  the map's hollow node is keyed "note", and a quote's tooltip says "Go to this in the note". A group that is
  still a real conversation (ideas read before notes were mapped) keeps the word "conversation".
- **Mapped / mapped out** — a paragraph is mapped when its id is in `note_map_paras` with the same hash of the
  person's words; a note's `map_state` ("mapped out", "mostly…", "partly…", "slightly…", "not mapped out")
  says how much of the person's own words is. `notes/mapping.rs`.
- **Map ideas** — put the notes' unmapped words on the list (`map_notes`, no model), then read what waits.
- **Fork** — a branch of a conversation made by editing or regenerating a turn.
  (`journal::Fork`, `session_forks`, `forks.rs`.)
- **Read / read back** — extraction of a note's source session into ideas (the map is made from notes, not
  conversations). Waiting page: "Notes waiting to be mapped". Stop is a decision (`stop_digest`).
- **Digest** — the extraction pass itself (`extract::run`). Older name in comments.
- **Idea** — a verified claim, a node on the map. Has a `title` (glanceable name), a
  `claim` (the sentence), a `tag` (subject, colours the map), `revision`, and may be
  `archived` or `merged_into` another idea.
- **Main idea** — a synthesis held over the ideas that sparked it: the larger truth several ideas
  point at. A real `ideas` row (`kind = 'main'`) so it can be edited, binned, drawn and listed, but
  with no quote and no evidence, only sparks. The person makes one, or the model proposes one and the
  person accepts it; `made_by` records which. Never extracted, reconciled, embedded or merged
  ([[invariants]] #25). The UI may say something else for it; the code word is `main`.
- **Spark** — an idea held under a main idea (`idea_links.child_id`; the main idea is the `parent_id`;
  in `StoredIdea`, `children` are the sparks and `parents` the main ideas above). A spark may be a read
  idea or another main idea, and may sit under several. The map draws a `holds` line from each spark up
  to its main idea.
- **Root (of the hierarchy)** — an idea under no main idea. `suggest_main_ideas` groups the roots by
  default, so a first call turns sparks into main ideas and a later one turns main ideas into higher ones.
- **Claim** — the idea's text, the sentence the map shows.
- **Evidence** — a verified quote supporting an idea. Stored as byte ranges relative to
  the turn's text (`evidence`).
- **Quote** — the exact words of the person, found verbatim in the transcript.
- **Revision** — a past claim of an idea (`idea_revisions`). Rewrites keep history.
- **Relation** — a link between two ideas (`relations`): related, contradicts,
  walk-back. "Conflict" is the decision name when a new idea contradicts an old one.
- **Contradiction** — two ideas that cannot both stand. Recorded now, drawn later.
  Settled with an addendum; the app never says which side is right.
- **Walk-back** — a later softening or partial retraction. Links two ideas, changes
  neither. Marked `Walk-back: ` (`reconcile::WALKBACK_MARK`).
- **Addendum** — what settling a contradiction added to a claim, shown in brackets.
- **Definition** — what a word means to the person. `said` ones are their own words, verified
  against a conversation; `coined` ones are terms they accepted from a suggestion made out of their
  notes (see *Coined term*).
- **Coined term** — a short name for an idea that recurs across several notes
  ("imaginary self-martyrdom"), proposed by `coin_terms` and kept only when the person accepts it
  (`accept_term`). Stored as a definition with `origin = 'coined'` and no conversation.
- **Review queue** — uncertain pairs waiting for a person (`review_queue`). "Review" in
  the UI.
- **Merge** — two ideas folded into one, undoable (`idea_merges`).
- **Engine** — the reconciliation pipeline and its models, as a whole. "Engine" also
  names the llama.cpp build the app runs (`components/engine.rs`).
- **Judge** — one of the two votes on a pair: the language model (`Llm`,
  `LlmSwapped`) or the NLI model (`Nli`).
- **Class** — what a verdict means for the map: `Same`, `Contra`, `Walkback`,
  `Distinct`. (`reconcile/policy.rs`.)
- **Verdict** — what a judge said about a pair: `Distinct`, `Duplicate`, `Refines`,
  `Contradicts`, `Walkback`.
- **Decision** — what the app does with a new idea: `New`, `Attach`, `Rewrite`,
  `Conflict`.
- **Folder** — where thinking is filed. A conversation is in one folder. Folders can be
  merged; the merge is kept and can be taken apart (`folder_merges`).
- **Category** — one word saying what a conversation *is* ("a project, a story, a piece
  of politics"). A conversation wears at most one, set by the person; the app does not guess it and no
  chip is drawn in a conversation's head. (`category_kinds`, `hidden_categories`.)
- **Tag** — an idea's subject, may span several words. Different from category.
- **Note** — a page in the notebook (home screen). Written by the person; model text is
  marked as AI and only inserted. (`notes` table, `notes/`.) A finished conversation is also a note
  (`source_session_id`), kept in step with it.
- **Home note** — the note open in the editor when a conversation's first message was sent; the conversation is
  filed under it (`session_notes`) and can be dragged to another or to none. See [[note-conversations]].
- **Hidden page** — a note that an earlier build made of a conversation filed without Make note (`notes.hidden`): it
  exists, but the rail's list does not give it a row (a find still does). Editing it, or **Make note** on its
  conversation's row, lists it; renaming does not. Nothing makes a new one: such a conversation now has no page.
- **Noteless conversations** — the ones filed under no note; a folding section at the top of the rail, above the
  notes.
- **Saved-work reminder** — what is said after a sudden closure, with **Resume** to put the windows back and write
  the last words out again ([[session-and-journal]]).
- **Probe / reading** — what the model says a few notes seem to be about: a thesis, a conclusion and
  questions (`note_probe`, `notes/reading.rs`). Shown, not stored. No screen calls it any more: the "What is
  all this about?" panel was removed; the backend command and module stay.
- **Style hint** — a proposed role (title, heading, quote, text) and phrases to italicise for one
  paragraph of a page (`note_styles`, `StyleHint`). The phrases are checked verbatim. No window asks for it now.
- **Edit hint** — a proposed replacement of one exact phrase (`EditHint`, `notes/edits.rs`), of kind `fix`, `clear`,
  `tighten` or `polish`. Only the old tracked-changes menu and the unused `note_edits`, `note_simplify` and
  `note_instruct` still use them. The chat's **Edit** mode (`note_instruct_para`) no longer works in phrases: the
  model gives back the whole paragraph, and the page works out which words are new.
- **Tracked change** — `<span class="chg-KIND" data-was="…">`, an older Editor's replacement that waited to be
  accepted or reverted. Still drawn and still has its hover menu; nothing makes a new one.
- **Yellow** — pending AI text: every `<span class="ai">` is yellow (`--gold`), or in another colour (`ai ai-N`, one
  per edit), until the person takes it as their own (Accept all changes, the accept button beside a paragraph, or
  the check on the right-click menu for one change). Only the words that are new are ink; the ones that were there
  stay plain.
- **Accepted words** — `<span class="ai-kept">`: what the model wrote and the person took. Theirs in every way;
  tinted unless the setting `ai_tint_kept` is turned off (it is on by default).
- **Paragraph id (`pid`)** — the `data-pid` every block of a note carries (`notes::assign_pids`). Versions and
  editor's notes are tied to it.
- **Version** — one kept stage of a paragraph (`note_versions`): `original` (what it said before the model's words went
  over it), `ai` (what the model wrote into it) or `edited` (after the person changed model text still in yellow).
  The deny buttons put the latest `original` back; the **History** window lists every version and has
  **Restore** for each ([[notes-subsystem]], "Version history").
- **Editor note** — a comment the editor left on a paragraph (`note_comments`, the Editor menu's "Editor notes" task).
- **Quality / rating** — a 0..1 score and one sentence for a note (`notes.quality`,
  `quality_why`), made by `rate_note` / `rate_notes` (no screen offers them now: the backend commands and
  columns stay, the Notes list and editor no longer rate or show it); and for an idea (`ideas.quality`,
  `quality_why`), made by `rate_idea` / `rate_ideas` so the strong ones can be highlighted on the map. An
  opinion beside the note or idea, not an edit, and null until rated.
- **Attached notes** — notes attached to the live chat (`set_chat_notes`): by the person, or, in Ask mode,
  automatically for the note that is open in the editor. They ride on the latest message under a `[notes]` block, are re-read
  every send, and are never stored. See [[chat-pipeline]].
- **Mode** — what the chat's box does with what is sent: **Chat** (the conversation, nothing attached for the
  person), **Ask** (the conversation about the open note, which is attached) or **Edit** (an instruction that changes
  the open note; not a turn). Chosen from the pill in the composer bar (`ChatMode`, `Shell::mode`). A filed
  conversation keeps the modes it used (`session_modes`); nothing draws them. See [[note-conversations]].
- **AI span** — `<span class="ai">` in a note body; the model's words.
- **Editor** — the editor toolbar's one accent-filled button: a menu of what to do (punctuation, simpler wording,
  repetition, splitting paragraphs, a reasoning order — inductive or deductive — and notes), and **Rewrite**, which goes through the page a paragraph at a time (`note_polish`,
  `notes/editor_menu.rs`). It replaced the Editor and Simplify windows (`EditorSheet`, gone).
- **Make** — writing a document from a folder's conversations: the composer behind the Outputs place's
  "Create new" book (`components/make.rs`). Outputs are `make_outputs`. Not part of the map.
- **Outputs** — the place (it was Make) whose front page is a shelf of books, one per thing the folder has been
  made into, with "Create new" first (`components/books.rs`). Opening a book shows that output (`OutputFile`).
- **Ask** — today, the chat mode that talks about the open note (see *Mode*). Earlier it was a question put to a
  folder's conversations: a place of its own (`Place::Ask`), then an answer card in the chat; both are gone, and
  the `ask_*` commands have no caller. A question about a passage is also asked from the three-dot menu a selection
  in a note offers.
- **Book** — a folder's ideas set as a PDF (`book/`), or written chapter by chapter in
  the person's voice (`writer/`, "book writer, beta").
- **Helper / Bubik** — the in-app helper character at the top left. Its talks are kept
  apart from real work (`talks`, `talks.rs`) and never read for ideas.
- **Recall** — ideas from the folder attached to a message so the model can refer to
  them (`Settings.recall`). See [[invariants]]. Attached notes are the same mechanism for pages of
  the notebook.
- **Preset** — a named Make instruction (`Preset`, `presets`). The setting `ask_presets` is left from the Ask place and unused.
- **Place** — something the window can show (conversation, map, ideas, review, notes,
  outputs, settings…). Four layouts show the same places (`app/places.rs`).
- **Layout** — the window has three layouts (`ui/src/app.rs`). Classic is the one with a ribbon and side panels.
- **Sheet** — a panel that opens over the window (`kit.rs`).
- **Journal** — on-disk copy of the live conversation (`journal/`). Not the same as the
  readable `conversations/` copies.
- **Dictation** — speech to text into the composer (`stt/`, Parakeet).
- **Call mode** — voice conversation: the screen becomes a waveform (`components/call.rs`).
- **Idle archive** — a conversation archived because it went quiet (`idle_minutes`).
- **Session archived** — event `session:archived`; the conversation is filed.
- **Vault (Obsidian)** — the export of the whole app as markdown files with
  `[[wikilinks]]` (`export/vault.rs`). Different from *this* vault, which documents the
  code.
