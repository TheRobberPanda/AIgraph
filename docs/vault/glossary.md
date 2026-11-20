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
- **Session** — an archived conversation (`sessions` row). Has a category, subtags, a
  title, an extraction state, a note once filed.
- **Fork** — a branch of a conversation made by editing or regenerating a turn.
  (`journal::Fork`, `session_forks`, `forks.rs`.)
- **Read / read back** — extraction of a session into ideas. Button: Read. Waiting
  page: "waiting to be read". Stop is a decision (`stop_digest`).
- **Digest** — the extraction pass itself (`extract::run`). Older name in comments.
- **Idea** — a verified claim, a node on the map. Has a `title` (glanceable name), a
  `claim` (the sentence), a `tag` (subject, colours the map), `revision`, and may be
  `archived` or `merged_into` another idea.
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
- **Definition** — what the person has said a word means. Their words, verified.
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
  of politics"). Each conversation wears exactly one. (`category_kinds`,
  `hidden_categories`.)
- **Tag** — an idea's subject, may span several words. Different from category.
- **Note** — a page in the notebook (home screen). Written by the person; model text is
  marked as AI and only inserted. (`notes` table, `notes/`.)
- **AI span** — `<span class="ai">` in a note body; the model's words.
- **Make** — writing a document from a folder's conversations. Outputs are `make_outputs`.
  Not part of the map.
- **Ask** — a question put to a folder; the answer is read, not filed.
- **Book** — a folder's ideas set as a PDF (`book/`), or written chapter by chapter in
  the person's voice (`writer/`, "book writer, beta").
- **Helper / Bubik** — the in-app helper character at the top left. Its talks are kept
  apart from real work (`talks`, `talks.rs`) and never read for ideas.
- **Recall** — ideas from the folder attached to a message so the model can refer to
  them (`Settings.recall`). See [[invariants]].
- **Preset** — a named Make instruction (`Preset`, `presets`). Ask has its own presets.
- **Place** — something the window can show (conversation, map, ideas, review, notes,
  make, settings…). Four layouts show the same places (`app/places.rs`).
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
