//! Database schema.
//!
//! The whole schema from the plan is created up front, including tables the
//! current milestone doesn't write to yet. Ideas, evidence and revisions are
//! deliberately shaped for mutability from day one — retrofitting "an idea can
//! be rewritten and supported by several quotes" onto a one-row-per-idea table
//! would mean migrating live user data later.

pub const VERSION: i32 = 1;

pub const SCHEMA: &str = r#"
-- Somewhere to keep one line of thinking apart from another. A conversation
-- belongs to exactly one folder; the ideas it produced follow it there.
-- Folder 1 is "Root" and always exists — anything unsorted lands in it.
CREATE TABLE IF NOT EXISTS folders (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
    id            INTEGER PRIMARY KEY,
    started_at    TEXT NOT NULL,
    ended_at      TEXT,
    md_path       TEXT,
    transcript    TEXT NOT NULL,
    model         TEXT NOT NULL,
    -- pending | extracting | done | failed
    extract_state TEXT NOT NULL DEFAULT 'pending',
    extract_error TEXT,
    -- Short AI-generated title, e.g. "American Economic Empire". Empty until
    -- extraction runs once.
    title         TEXT NOT NULL DEFAULT '',
    -- Set once a person renames the session by hand, so a later re-extraction
    -- never overwrites their own choice.
    title_locked  INTEGER NOT NULL DEFAULT 0,
    archived      INTEGER NOT NULL DEFAULT 0,
    folder_id     INTEGER NOT NULL DEFAULT 1 REFERENCES folders(id),
    -- When the conversation was last picked back up. Written when it is opened
    -- from the rail; the recent list reads it, so recency lives with the
    -- conversation rather than in a list beside it. Null until first opened.
    last_opened_at TEXT,
    -- Set when the conversation has been put back in the queue for a full
    -- re-read. Kept apart from `extract_state` on purpose: a conversation that
    -- was already read must not turn unread while it waits, and keeps its old
    -- ideas until the new read has actually succeeded.
    reread_queued INTEGER NOT NULL DEFAULT 0,
    -- The AI settings this conversation ran under, as JSON. See `migrate`.
    ai_profile TEXT,
    -- `chat` is a conversation the person had. `note` is the hidden source
    -- session of a note: a log of the paragraphs of it that have been mapped,
    -- there so that reading and every quote's check run on a transcript like any
    -- other (`note_maps`). It is never listed as a conversation; see
    -- `docs/vault/store-and-schema.md` for who sees which.
    kind TEXT NOT NULL DEFAULT 'chat'
);

-- `start_byte`/`end_byte` locate this turn's CONTENT inside sessions.transcript.
-- Written only by session::transcript::render, which produces text and offsets
-- together so they cannot drift apart.
CREATE TABLE IF NOT EXISTS turns (
    id         INTEGER PRIMARY KEY,
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    ord        INTEGER NOT NULL,
    role       TEXT NOT NULL CHECK (role IN ('user','assistant')),
    text       TEXT NOT NULL,
    start_byte INTEGER NOT NULL,
    end_byte   INTEGER NOT NULL,
    UNIQUE (session_id, ord)
);

-- An idea owns no quote and no session: it is a claim that can be rewritten and
-- can draw support from many moments. See `evidence`.
CREATE TABLE IF NOT EXISTS ideas (
    id         INTEGER PRIMARY KEY,
    claim      TEXT NOT NULL,
    -- A short, glanceable name for the idea, written from its context rather
    -- than sliced out of the claim — "Giving as a hedge against envy", not the
    -- first sixty characters of the sentence.
    title      TEXT NOT NULL DEFAULT '',
    -- The idea's tag. Colours the map by subject rather than by which
    -- conversation happened to produce it. May span several words.
    tag        TEXT NOT NULL DEFAULT '',
    revision   INTEGER NOT NULL DEFAULT 0,
    -- Set when a re-read leaves an idea with no evidence behind it. The idea is
    -- kept rather than deleted: nothing a person thought should be destroyed by
    -- re-reading a conversation. Archived ideas are out of the map and the
    -- lists, and shown under Archived on the waiting-to-be-read page.
    archived   INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    -- Which version of the reconciliation engine last checked this idea
    -- against the rest. Bumping the engine re-checks everything in the
    -- background.
    engine_version INTEGER NOT NULL DEFAULT 0,
    -- Set when this idea was folded into another. The row stays, so the merge
    -- can be undone.
    merged_into INTEGER,
    -- 'extracted' is an idea read out of a conversation: it stands on evidence.
    -- 'main' is a synthesis the person (or the model, once the person accepted
    -- it) made out of other ideas: it has no quote and no evidence, only the
    -- ideas that sparked it (`idea_links`). Everything that treats an idea with
    -- no evidence as dead or as a candidate must skip 'main'.
    kind       TEXT NOT NULL DEFAULT 'extracted',
    -- Who wrote it: 'model' for anything extracted, and for a main idea the
    -- model proposed and the person accepted; 'person' for one they wrote.
    made_by    TEXT NOT NULL DEFAULT 'model',
    -- Where a main idea is filed. An extracted idea follows its conversations
    -- instead, so this stays null for it.
    folder_id  INTEGER,
    -- The model's opinion of the idea, 0..1, with one sentence of why. Null
    -- until rated. `quality_rated_at` is the idea's `updated_at` as it stood
    -- when the rating was made, so a later `updated_at` means it changed since.
    quality    REAL,
    quality_why TEXT NOT NULL DEFAULT '',
    quality_rated_at TEXT
);

-- A main idea held over the ideas that sparked it. A graph rather than a
-- tree: an idea may sit under several main ideas, and a main idea may itself
-- spark a higher one. `parent_id` is always a main idea; `link_ideas` refuses
-- a cycle. Deleting either end removes the link (the bin keeps it).
CREATE TABLE IF NOT EXISTS idea_links (
    child_id   INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    parent_id  INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    -- Who drew the link: 'person' or 'model' (a grouping the person accepted).
    made_by    TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (child_id, parent_id),
    CHECK (child_id <> parent_id)
);
CREATE INDEX IF NOT EXISTS idx_idea_links_parent ON idea_links(parent_id);

-- One verified quote supporting an idea. `start_byte`/`end_byte` are relative to
-- turns.text, not to the transcript; combine via session::transcript::absolute.
CREATE TABLE IF NOT EXISTS evidence (
    id          INTEGER PRIMARY KEY,
    idea_id     INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    session_id  INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    turn_id     INTEGER NOT NULL REFERENCES turns(id) ON DELETE CASCADE,
    quote       TEXT NOT NULL,
    start_byte  INTEGER NOT NULL,
    end_byte    INTEGER NOT NULL,
    ambiguous   INTEGER NOT NULL DEFAULT 0,
    normalized  INTEGER NOT NULL DEFAULT 0,
    -- Why the model read this passage as carrying this claim. Shown on hover in
    -- the conversation's deep dive.
    reasoning   TEXT NOT NULL DEFAULT '',
    provider    TEXT NOT NULL,
    model       TEXT NOT NULL,
    created_at  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS idea_revisions (
    id                INTEGER PRIMARY KEY,
    idea_id           INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    prev_claim        TEXT NOT NULL,
    new_claim         TEXT NOT NULL,
    cause_evidence_id INTEGER REFERENCES evidence(id) ON DELETE SET NULL,
    verdict           TEXT NOT NULL,
    confidence        REAL NOT NULL,
    reverted_at       TEXT,
    created_at        TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS relations (
    id         INTEGER PRIMARY KEY,
    idea_a     INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    idea_b     INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('duplicate','refines','contradicts','related')),
    confidence REAL NOT NULL,
    -- Why the two relate, in the adjudicator's words. Nullable: a link drawn
    -- from a similarity score alone has no reason, and a made-up one would be
    -- worse than none.
    reasoning  TEXT,
    created_at TEXT NOT NULL,
    -- Set once the person has dealt with this link; see `migrate`.
    resolved_at TEXT,
    -- How both stand, in the person's words, when they said.
    resolution  TEXT,
    -- The longer account of the clash shown when settling it. Asked for once.
    explanation TEXT,
    UNIQUE (idea_a, idea_b, kind)
);

-- What was added to an idea while settling a contradiction: a reword kept
-- beside the claim rather than over it, or the statement that made both sides
-- stand. The claim itself is never touched, so the quote still matches it.
CREATE TABLE IF NOT EXISTS addenda (
    id          INTEGER PRIMARY KEY,
    idea_id     INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    text        TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('reword','resolution')),
    relation_id INTEGER REFERENCES relations(id) ON DELETE CASCADE,
    created_at  TEXT NOT NULL
);

-- Pairs the engine was not sure enough about to act on alone. A person
-- settles each one; a rejected pair is never proposed again.
CREATE TABLE IF NOT EXISTS review_queue (
    id           INTEGER PRIMARY KEY,
    idea_a       INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    idea_b       INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    kind         TEXT NOT NULL CHECK (kind IN ('duplicate','refines','contradicts')),
    confidence   REAL NOT NULL,
    reason       TEXT,
    merged_claim TEXT,
    -- Every vote, as JSON, so a person (and a later eval) can see why.
    votes        TEXT NOT NULL DEFAULT '[]',
    status       TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','accepted','rejected')),
    created_at   TEXT NOT NULL,
    decided_at   TEXT,
    UNIQUE (idea_a, idea_b, kind)
);

-- Every merge the engine or a person made, kept so it can be undone.
CREATE TABLE IF NOT EXISTS idea_merges (
    id          INTEGER PRIMARY KEY,
    kept_id     INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    -- The idea folded in, when it had a node of its own; NULL when a new
    -- idea was attached before it ever got one.
    absorbed_id INTEGER REFERENCES ideas(id) ON DELETE SET NULL,
    claim       TEXT NOT NULL,
    title       TEXT NOT NULL DEFAULT '',
    tag         TEXT NOT NULL DEFAULT '',
    evidence_ids TEXT NOT NULL DEFAULT '[]',
    revision_id INTEGER,
    verdict     TEXT NOT NULL,
    confidence  REAL NOT NULL,
    votes       TEXT NOT NULL DEFAULT '[]',
    created_at  TEXT NOT NULL,
    undone_at   TEXT
);

-- Nudges on a whole conversation, as distinct from a single idea.
-- The feature was removed on 2026-10-01; the table stays for old exports.
CREATE TABLE IF NOT EXISTS session_nudges (
    id         INTEGER PRIMARY KEY,
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('strong','weak')),
    text       TEXT NOT NULL,
    quote      TEXT
);

-- Nudges on one idea. Also removed on 2026-10-01; the table stays for old
-- exports. See the purge in `migrate`.
CREATE TABLE IF NOT EXISTS nudges (
    id      INTEGER PRIMARY KEY,
    idea_id INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    kind    TEXT NOT NULL CHECK (kind IN ('strong','weak')),
    text    TEXT NOT NULL,
    quote   TEXT
);

-- `model` matters: vectors from different embedding models are not comparable,
-- so they are filtered on read rather than silently mixed.
-- A short version of one answer, made after the fact. The answer itself is
-- never altered — this sits beside it in `turns`.
-- Where a long turn's paragraphs start: byte offsets into `turns.text`, as a
-- JSON array. Beside the turn rather than in it, deliberately — every idea's
-- provenance is a byte range into that exact text, so nothing here is allowed
-- to be able to edit it. The worst this table can do is lay a turn out badly.
CREATE TABLE IF NOT EXISTS turn_paragraphs (
    turn_id    INTEGER PRIMARY KEY REFERENCES turns(id) ON DELETE CASCADE,
    offsets    TEXT NOT NULL,
    model      TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS reply_digests (
    turn_id    INTEGER PRIMARY KEY REFERENCES turns(id) ON DELETE CASCADE,
    content    TEXT NOT NULL,
    model      TEXT NOT NULL,
    created_at TEXT NOT NULL
);

-- A fuller argument about one idea, generated on first open and kept.
-- The feature was removed on 2026-10-01; the table stays for old exports.
-- Doing this for every idea at extraction time would multiply the cost of every
-- session for material most ideas are never asked about.
CREATE TABLE IF NOT EXISTS idea_deep_dives (
    idea_id    INTEGER PRIMARY KEY REFERENCES ideas(id) ON DELETE CASCADE,
    content    TEXT NOT NULL,
    model      TEXT NOT NULL,
    created_at TEXT NOT NULL
);

-- An answer to one of the AI's notes on an idea, and what it became.
-- The feature was removed on 2026-10-01; the table stays for old exports and
-- old bin snapshots, and its rows are purged on the next open.
--
-- The notes are the model's doubts about a claim; until now they were the end
-- of the conversation — the app said "no measurement is offered" and there was
-- nothing to do about it. This is the reply, in the person's own words.
--
-- It is deliberately *not* an `ideas` row. Every idea in this app owes its
-- existence to a verified span of transcript, and an answer typed into a box
-- has no transcript to point at. Rather than weaken that rule, an answer gets
-- its own table and its own kind of node: a moon, held by the idea it answers,
-- with the answer itself as its whole provenance.
--
-- `challenge` is stored verbatim rather than as a foreign key into `nudges`:
-- re-reading a conversation throws every nudge away and writes new ones, and
-- an answer must not evaporate because the note it replied to was rewritten.
CREATE TABLE IF NOT EXISTS dispute_answers (
    id          INTEGER PRIMARY KEY,
    idea_id     INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
    challenge   TEXT NOT NULL,
    answer      TEXT NOT NULL,
    -- What the answer says, in one short claim, and a name for it. Empty
    -- until it has been read back: digesting costs a model call, and an
    -- answer is worth keeping whether or not that call ever succeeds.
    claim       TEXT NOT NULL DEFAULT '',
    title       TEXT NOT NULL DEFAULT '',
    digested_at TEXT,
    created_at  TEXT NOT NULL
);

-- Replies to the AI's notes on a whole conversation. No single claim for the
-- answer to hang from, so it is filed against the session rather than an idea.
-- Removed on 2026-10-01; the table stays for old exports.
CREATE TABLE IF NOT EXISTS session_dispute_answers (
    id         INTEGER PRIMARY KEY,
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    challenge  TEXT NOT NULL,
    answer     TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS embeddings (
    idea_id INTEGER PRIMARY KEY REFERENCES ideas(id) ON DELETE CASCADE,
    dims    INTEGER NOT NULL,
    vec     BLOB NOT NULL,
    model   TEXT NOT NULL DEFAULT ''
);

CREATE TABLE IF NOT EXISTS positions (
    idea_id INTEGER PRIMARY KEY REFERENCES ideas(id) ON DELETE CASCADE,
    x       REAL NOT NULL,
    y       REAL NOT NULL
);

-- Ideas the model proposed that could not be traced to real words. Kept rather
-- than discarded: the drop rate is the product's honesty metric, and it can only
-- be computed and inspected if the failures are retained.
CREATE TABLE IF NOT EXISTS rejected_ideas (
    id         INTEGER PRIMARY KEY,
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    claim      TEXT NOT NULL,
    quote      TEXT NOT NULL,
    reason     TEXT NOT NULL,
    -- Set when a re-read replaces this session's rejections. Kept rather than
    -- deleted, like everything else a read produces.
    archived   INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

-- Something a folder was made into: an essay, a script, a deck. Kept here
-- rather than only on screen so it has a page of its own, an edit history of
-- one (the current text), and the conversations it came from beside it.
--
-- Deliberately not part of the record the rest of the app runs on: like the
-- compose module says, a script is not the kind of thing that joins the map.
-- This table holds what was made, where it came from, and nothing that claims
-- to be traceable to words that were said.
CREATE TABLE IF NOT EXISTS make_outputs (
    id         INTEGER PRIMARY KEY,
    folder_id  INTEGER NOT NULL DEFAULT 1 REFERENCES folders(id),
    title      TEXT NOT NULL DEFAULT '',
    -- A short line for the archive card and the list, cut from the text itself
    -- so it costs no model call and cannot disagree with what was written.
    summary    TEXT NOT NULL DEFAULT '',
    content    TEXT NOT NULL,
    -- markdown | pdf | docx | pptx — what the instruction asked for.
    format     TEXT NOT NULL DEFAULT 'markdown',
    -- The instruction that produced it, verbatim.
    prompt     TEXT NOT NULL DEFAULT '',
    -- The conversations that were in front of the model, as a JSON array of
    -- session ids. Resolved to titles on read, so renames are picked up.
    sessions   TEXT NOT NULL DEFAULT '[]',
    -- Put out of the way without being thrown away. Archived outputs stay on
    -- disk and can be brought back; only the bin destroys anything.
    archived   INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_outputs_folder ON make_outputs(folder_id);

-- A page in the notebook: a document the person writes in, with the model's own
-- words marked inside it so the editor can draw them differently. `body` is a
-- small sanitised HTML subset (see `notes::sanitise`), never markdown.
--
-- Every conversation also becomes a note, once, with the assistant's replies
-- marked as the model's. After that the note belongs to the person and is never
-- rewritten from the conversation — they may have edited it, and the transcript
-- it came from must stay untouched because evidence offsets point into it.
-- `source_session_id` remembers which conversation that was; the unique index
-- below is what keeps a second sync from making a second copy. It is cleared,
-- not cascaded, when the conversation goes to the bin: the note is theirs.
CREATE TABLE IF NOT EXISTS notes (
    id                INTEGER PRIMARY KEY,
    folder_id         INTEGER NOT NULL DEFAULT 1 REFERENCES folders(id),
    title             TEXT NOT NULL DEFAULT '',
    body              TEXT NOT NULL DEFAULT '',
    source_session_id INTEGER REFERENCES sessions(id) ON DELETE SET NULL,
    -- 0..1, written by `rate_note` / `rate_notes`. Null until the note has been
    -- rated, so "not rated" and "rated badly" are not the same thing.
    quality           REAL,
    quality_why       TEXT NOT NULL DEFAULT '',
    -- The note's `updated_at` as it stood when the rating was made. A later
    -- `updated_at` means the note was edited since, and wants rating again.
    quality_rated_at  TEXT,
    -- 1 when the title is the model's (`note_auto_title`, or a conversation made
    -- into a note) or the writer has cleared it: such a note is "unnamed" and the
    -- model may name it again. A title the writer typed is 0 and never touched.
    title_auto        INTEGER NOT NULL DEFAULT 0,
    -- A hash of the writer's words as they were when the model last titled this
    -- note, so the same words are never titled twice. Null until titled.
    titled_hash       INTEGER,
    -- Put out of the way without being thrown away.
    archived          INTEGER NOT NULL DEFAULT 0,
    -- 1 for the page of a conversation nobody asked to see as a page: the
    -- conversation is listed under the note it belongs to (or among the
    -- noteless) instead, and the page stays out of the rail until the person
    -- asks for it or changes it. Everything else about it is an ordinary note.
    hidden            INTEGER NOT NULL DEFAULT 0,
    -- 1 for a note the person keeps at the top of the list.
    pinned            INTEGER NOT NULL DEFAULT 0,
    -- The one word the person tagged the note with, empty for none.
    tag               TEXT NOT NULL DEFAULT '',
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL
);

CREATE UNIQUE INDEX IF NOT EXISTS notes_source_session
    ON notes(source_session_id) WHERE source_session_id IS NOT NULL;

-- Which notes a conversation was had about: the ones attached to the chat when
-- it was filed (`set_chat_notes`). Only the link is kept, never what the notes
-- said: the text rides on the latest message and goes nowhere else. A note's
-- own conversation (`notes.source_session_id`) is not listed here, since a
-- conversation is not about the page made of it. The link goes when either end
-- does; a conversation restored from the bin is not about its notes any more.
CREATE TABLE IF NOT EXISTS session_notes (
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    note_id    INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    PRIMARY KEY (session_id, note_id)
);

CREATE INDEX IF NOT EXISTS idx_session_notes_note ON session_notes(note_id);

-- Which modes of the chat a conversation used: `ask` (messages sent with the
-- open note), `edit` (instructions to change the open note, never turns) and
-- `chat` (turns were said). Written at
-- filing from what the window recorded (`record_chat_mode`); `chat` is added
-- there because a filed conversation always has turns. A conversation with no
-- rows here (every one filed before this existed) reads as `chat` alone. Not
-- synced; the rows go with the conversation.
CREATE TABLE IF NOT EXISTS session_modes (
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    mode       TEXT NOT NULL CHECK (mode IN ('ask','edit','chat')),
    PRIMARY KEY (session_id, mode)
);

-- What a paragraph of a note said before the model rewrote it, kept so the
-- writer's own words can always be put back. `pid` is the paragraph's stable id
-- (`data-pid` in the body, see `notes::assign_pids`), not a row of anything: a
-- paragraph is not a table. `kind` is `original` (the writer's words, written
-- before the model's went over them), and room is left for `ai` and `edited`
-- snapshots and a history panel. `html` is the inside of the paragraph, in the
-- body's subset (`notes::sanitise_inner`). Writing one is not an edit of the
-- note. Goes with the note: deleted with it, and carried through the bin.
CREATE TABLE IF NOT EXISTS note_versions (
    id         INTEGER PRIMARY KEY,
    note_id    INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    pid        TEXT NOT NULL,
    kind       TEXT NOT NULL CHECK (kind IN ('original','ai','edited')),
    html       TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_note_versions_pid ON note_versions(note_id, pid);

-- The editor's notes on a paragraph (the Editor menu's "Editor notes" task): a
-- comment to the writer, shown beside the paragraph and never part of the body.
-- Tied to the paragraph by `pid` like a version, and goes with the note.
CREATE TABLE IF NOT EXISTS note_comments (
    id         INTEGER PRIMARY KEY,
    note_id    INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    pid        TEXT NOT NULL,
    text       TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_note_comments_pid ON note_comments(note_id, pid);

-- The map is made from notes. A note that has been mapped has one hidden source
-- session (`sessions.kind = 'note'`), whose turns are the paragraphs of the note
-- that were put in the log, in the order they were. Deleting the note ends
-- the link, and the code that deletes a note deletes the session with it (its
-- ideas are archived, not lost). Not synced; not carried through the bin: a note
-- restored from it is mapped again as a new one.
CREATE TABLE IF NOT EXISTS note_maps (
    note_id    INTEGER PRIMARY KEY REFERENCES notes(id) ON DELETE CASCADE,
    session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE
);

-- What of each paragraph (by its `data-pid`) is in that log: a hash of the
-- person's words and how many there are. A paragraph is mapped when its id is
-- here with the hash of what it says now; the note's "mapped out" wording is
-- worked out from these (`notes::mapping`). Rows of paragraphs since deleted
-- stay until the note goes: they are what was read.
CREATE TABLE IF NOT EXISTS note_map_paras (
    note_id   INTEGER NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    pid       TEXT NOT NULL,
    hash      INTEGER NOT NULL,
    words     INTEGER NOT NULL,
    mapped_at TEXT NOT NULL,
    PRIMARY KEY (note_id, pid)
);

-- Deleted on purpose, destroyed by accident. Every delete of a conversation,
-- an idea, an output or a note moves its rows here whole, in one JSON snapshot,
-- until it is restored or the bin is emptied. No foreign keys: a bin entry
-- stands alone, holding its own copy of everything it needs to come back. A
-- conversation's notes ride inside its own snapshot rather than as entries of
-- their own, so restoring the conversation restores them with it.
CREATE TABLE IF NOT EXISTS trash (
    id         INTEGER PRIMARY KEY,
    kind       TEXT NOT NULL CHECK (kind IN ('session','idea','make_output','note')),
    label      TEXT NOT NULL DEFAULT '',
    detail     TEXT NOT NULL DEFAULT '',
    deleted_at TEXT NOT NULL,
    payload    TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_turns_session   ON turns(session_id);
CREATE INDEX IF NOT EXISTS idx_evidence_idea   ON evidence(idea_id);
CREATE INDEX IF NOT EXISTS idx_evidence_turn   ON evidence(turn_id);
CREATE INDEX IF NOT EXISTS idx_nudges_idea     ON nudges(idea_id);
CREATE INDEX IF NOT EXISTS idx_answers_idea    ON dispute_answers(idea_id);
CREATE INDEX IF NOT EXISTS idx_sessions_state  ON sessions(extract_state);
-- `evidence.session_id` drives every conversation-scoped lookup (the list's
-- idea counts, deep views, extraction clears and the map's edges). The table
-- grows with every session, so without this each one scans all of it.
CREATE INDEX IF NOT EXISTS idx_evidence_session ON evidence(session_id);
-- `idea_b` has no index of its own: the UNIQUE on (idea_a, idea_b, kind) only
-- helps lookups that start from `idea_a`, and views read relations both ways.
CREATE INDEX IF NOT EXISTS idx_relations_idea_b ON relations(idea_b);
CREATE INDEX IF NOT EXISTS idx_sessions_folder  ON sessions(folder_id);
CREATE INDEX IF NOT EXISTS idx_rejected_session ON rejected_ideas(session_id);
CREATE INDEX IF NOT EXISTS idx_ideas_archived   ON ideas(archived);
"#;

/// Additive migrations for databases created by an earlier build.
///
/// Deliberately tiny and idempotent: this is a local-first app, and a user's
/// only copy of their thinking lives in this file. Anything that could drop a
/// column or rewrite rows does not belong here.
pub fn migrate(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    let session_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('sessions')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    // A conversation's category. Renamed from `tag`: the words are the
    // person's, and the concept is what the conversation is, singular.
    if session_cols.iter().any(|c| c == "tag") && !session_cols.iter().any(|c| c == "category") {
        conn.execute_batch("ALTER TABLE sessions RENAME COLUMN tag TO category;")?;
    }
    let session_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('sessions')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !session_cols.iter().any(|c| c == "category") {
        conn.execute_batch("ALTER TABLE sessions ADD COLUMN category TEXT NOT NULL DEFAULT '';")?;
    }
    // A conversation wears exactly one category now. Older rows stored a
    // comma-joined list, primary first: keep the primary and drop the rest.
    conn.execute_batch(
        "UPDATE sessions SET category = lower(trim(
             CASE WHEN instr(category, ',') > 0
                  THEN substr(category, 1, instr(category, ',') - 1)
                  ELSE category END))
         WHERE category <> '';",
    )?;
    if !session_cols.iter().any(|c| c == "subtags") {
        // The read's own labels for what is concretely in the conversation —
        // up to two words each, unlike `category`, because these are retrieval
        // keys the model composes with rather than a label a person picks.
        conn.execute_batch("ALTER TABLE sessions ADD COLUMN subtags TEXT NOT NULL DEFAULT '';")?;
    }
    let session_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('sessions')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !session_cols.iter().any(|c| c == "category_locked") {
        // Set once the person picks a category by hand. The app guesses none
        // now, but older ones were guessed, and this tells the two apart.
        conn.execute_batch(
            "ALTER TABLE sessions ADD COLUMN category_locked INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    // Former default categories that named a subject, not what the person was
    // doing, moved to the activity they mostly were. Only the app's own guesses:
    // a category the person chose by hand stays theirs.
    conn.execute_batch(
        "UPDATE sessions SET category = CASE category
             WHEN 'health' THEN 'personal'
             WHEN 'politics' THEN 'opinion'
             WHEN 'game' THEN 'project' END
         WHERE category IN ('health', 'politics', 'game') AND category_locked = 0;
         -- The kind a category the person added sits under, and what it holds,
         -- as a default has.
         CREATE TABLE IF NOT EXISTS category_kinds (
             name TEXT PRIMARY KEY,
             kind TEXT NOT NULL,
             hint TEXT NOT NULL DEFAULT ''
         );
         -- Defaults the person took away: never offered, never guessed, until
         -- the defaults are reset. A default is hidden, not deleted.
         CREATE TABLE IF NOT EXISTS hidden_categories (
             name TEXT PRIMARY KEY
         );",
    )?;
    if !session_cols.iter().any(|c| c == "last_opened_at") {
        // When the conversation was last picked back up, so the Recent list can
        // be read from the conversations themselves instead of a list beside
        // them. Nullable and defaulted empty: every conversation filed before
        // this simply has no answer, which reads as "not opened since".
        conn.execute_batch("ALTER TABLE sessions ADD COLUMN last_opened_at TEXT;")?;
    }
    if !session_cols.iter().any(|c| c == "reread_queued") {
        // A conversation waiting to be read again. Not folded into
        // `extract_state`: that would make it look unread and would let a stop
        // lose what the earlier read found.
        conn.execute_batch(
            "ALTER TABLE sessions ADD COLUMN reread_queued INTEGER NOT NULL DEFAULT 0;",
        )?;
    }

    let columns: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('embeddings')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;

    let evidence_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('evidence')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !evidence_cols.iter().any(|c| c == "reasoning") {
        conn.execute_batch("ALTER TABLE evidence ADD COLUMN reasoning TEXT NOT NULL DEFAULT '';")?;
    }

    let idea_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('ideas')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if idea_cols.iter().any(|c| c == "category") && !idea_cols.iter().any(|c| c == "tag") {
        conn.execute_batch("ALTER TABLE ideas RENAME COLUMN category TO tag;")?;
    }
    let idea_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('ideas')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !idea_cols.iter().any(|c| c == "tag") {
        conn.execute_batch("ALTER TABLE ideas ADD COLUMN tag TEXT NOT NULL DEFAULT '';")?;
    }
    if !idea_cols.iter().any(|c| c == "title") {
        conn.execute_batch("ALTER TABLE ideas ADD COLUMN title TEXT NOT NULL DEFAULT '';")?;
    }
    if !idea_cols.iter().any(|c| c == "archived") {
        // An idea that loses its evidence to a re-read is hidden rather than
        // deleted. Additive and defaulted, so existing ideas stay live.
        conn.execute_batch("ALTER TABLE ideas ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;")?;
    }
    if !idea_cols.iter().any(|c| c == "engine_version") {
        // Which version of the reconciliation engine last checked this idea
        // against the rest. Bumping the engine re-checks everything in the
        // background.
        conn.execute_batch(
            "ALTER TABLE ideas ADD COLUMN engine_version INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    if !idea_cols.iter().any(|c| c == "merged_into") {
        // Set when this idea was folded into another. The row stays, so the
        // merge can be undone.
        conn.execute_batch("ALTER TABLE ideas ADD COLUMN merged_into INTEGER;")?;
    }
    // The idea hierarchy: a main idea is an `ideas` row of its own kind, held
    // over the ideas that sparked it. Every existing row is an extracted idea
    // made by the model, which is what the defaults say.
    for (column, ddl) in [
        ("kind", "ALTER TABLE ideas ADD COLUMN kind TEXT NOT NULL DEFAULT 'extracted';"),
        ("made_by", "ALTER TABLE ideas ADD COLUMN made_by TEXT NOT NULL DEFAULT 'model';"),
        ("folder_id", "ALTER TABLE ideas ADD COLUMN folder_id INTEGER;"),
        ("quality", "ALTER TABLE ideas ADD COLUMN quality REAL;"),
        ("quality_why", "ALTER TABLE ideas ADD COLUMN quality_why TEXT NOT NULL DEFAULT '';"),
        ("quality_rated_at", "ALTER TABLE ideas ADD COLUMN quality_rated_at TEXT;"),
    ] {
        if !idea_cols.iter().any(|c| c == column) {
            conn.execute_batch(ddl)?;
        }
    }
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS idea_links (
             child_id   INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
             parent_id  INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
             made_by    TEXT NOT NULL,
             created_at TEXT NOT NULL,
             PRIMARY KEY (child_id, parent_id),
             CHECK (child_id <> parent_id)
         );
         CREATE INDEX IF NOT EXISTS idx_idea_links_parent ON idea_links(parent_id);",
    )?;

    let rejected_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('rejected_ideas')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !rejected_cols.iter().any(|c| c == "archived") {
        conn.execute_batch(
            "ALTER TABLE rejected_ideas ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;",
        )?;
    }

    if !columns.iter().any(|c| c == "model") {
        conn.execute_batch(
            "ALTER TABLE embeddings ADD COLUMN model TEXT NOT NULL DEFAULT '';
             -- Existing vectors predate model tracking, so their provenance is
             -- unknown. Dropping them costs one re-embed; keeping them risks
             -- comparing incomparable spaces forever.
             DELETE FROM embeddings;",
        )?;
    }

    for table in ["nudges", "session_nudges"] {
        let cols: Vec<String> = conn
            .prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if !cols.iter().any(|c| c == "quote") {
            // The words a note presses on. Nullable: notes made before this
            // were never asked for them.
            conn.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN quote TEXT;"))?;
        }
    }

    let relation_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('relations')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !relation_cols.iter().any(|c| c == "reasoning") {
        // Nullable rather than defaulted: existing links were drawn before
        // anything was asked why, and an empty string would be indistinguishable
        // from a reason the model declined to give.
        conn.execute_batch("ALTER TABLE relations ADD COLUMN reasoning TEXT;")?;
    }
    if !relation_cols.iter().any(|c| c == "resolved_at") {
        // A contradiction the person has dealt with — by rewording one side,
        // deleting one, or deciding both can stand. Kept rather than deleted:
        // the pair is still true history, and reconciliation would otherwise
        // draw the same link again the next time either idea is touched.
        conn.execute_batch("ALTER TABLE relations ADD COLUMN resolved_at TEXT;")?;
    }
    if !relation_cols.iter().any(|c| c == "resolution") {
        // What the person said makes both stand, when they settled it that
        // way. Nullable: most settlements are a reword, a drop, or a
        // dismissal, and none of those comes with words.
        conn.execute_batch("ALTER TABLE relations ADD COLUMN resolution TEXT;")?;
    }
    if !relation_cols.iter().any(|c| c == "explanation") {
        conn.execute_batch("ALTER TABLE relations ADD COLUMN explanation TEXT;")?;
    }
    // Created here as well as in the schema so an older database gains it.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS addenda (
             id          INTEGER PRIMARY KEY,
             idea_id     INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
             text        TEXT NOT NULL,
             kind        TEXT NOT NULL CHECK (kind IN ('reword','resolution')),
             relation_id INTEGER REFERENCES relations(id) ON DELETE CASCADE,
             created_at  TEXT NOT NULL
          );
          CREATE INDEX IF NOT EXISTS idx_addenda_idea ON addenda(idea_id);",
    )?;

    // 'related' is a valid relation now, but an old database's CHECK does not
    // list it, so its `INSERT OR IGNORE` would be silently dropped. Rebuild the
    // table from its own stored SQL, which keeps every column added since the
    // first release, in order, so `SELECT *` still lines up. Create-copy-drop-
    // rename rather than drop-and-recreate: other tables' REFERENCES
    // relations(id) survive by name, which they would not if the table vanished.
    let relation_sql: String = conn.query_row(
        "SELECT sql FROM sqlite_master WHERE type='table' AND name='relations'",
        [],
        |r| r.get(0),
    )?;
    if !relation_sql.contains("'related'") {
        let rebuilt = relation_sql
            .replace("CREATE TABLE relations", "CREATE TABLE relations_new")
            .replace("'contradicts')", "'contradicts','related')");
        conn.execute_batch(&format!(
            "PRAGMA foreign_keys=OFF;
             BEGIN;
             {rebuilt};
             INSERT INTO relations_new SELECT * FROM relations;
             DROP TABLE relations;
             ALTER TABLE relations_new RENAME TO relations;
             COMMIT;
             PRAGMA foreign_keys=ON;"
        ))?;
    }

    // Pairs waiting on a person, and every merge, created here as well as in
    // the schema so an older database gains them on open.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS review_queue (
             id           INTEGER PRIMARY KEY,
             idea_a       INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
             idea_b       INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
             kind         TEXT NOT NULL CHECK (kind IN ('duplicate','refines','contradicts')),
             confidence   REAL NOT NULL,
             reason       TEXT,
             merged_claim TEXT,
             votes        TEXT NOT NULL DEFAULT '[]',
             status       TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','accepted','rejected')),
             created_at   TEXT NOT NULL,
             decided_at   TEXT,
             UNIQUE (idea_a, idea_b, kind)
         );
         CREATE TABLE IF NOT EXISTS idea_merges (
             id           INTEGER PRIMARY KEY,
             kept_id      INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
             absorbed_id  INTEGER REFERENCES ideas(id) ON DELETE SET NULL,
             claim        TEXT NOT NULL,
             title        TEXT NOT NULL DEFAULT '',
             tag          TEXT NOT NULL DEFAULT '',
             evidence_ids TEXT NOT NULL DEFAULT '[]',
             revision_id  INTEGER,
             verdict      TEXT NOT NULL,
             confidence   REAL NOT NULL,
             votes        TEXT NOT NULL DEFAULT '[]',
             created_at   TEXT NOT NULL,
             undone_at    TEXT
         );",
    )?;

    // Indexes added after the first release. `IF NOT EXISTS` makes this
    // idempotent, so it is safe to run on every open — see `SCHEMA`.
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_evidence_session ON evidence(session_id);
         CREATE INDEX IF NOT EXISTS idx_relations_idea_b ON relations(idea_b);
         CREATE INDEX IF NOT EXISTS idx_sessions_folder  ON sessions(folder_id);
         CREATE INDEX IF NOT EXISTS idx_rejected_session ON rejected_ideas(session_id);
         CREATE INDEX IF NOT EXISTS idx_ideas_archived   ON ideas(archived);
         CREATE INDEX IF NOT EXISTS idx_review_status    ON review_queue(status);
         CREATE INDEX IF NOT EXISTS idx_review_idea_b    ON review_queue(idea_b);
         CREATE INDEX IF NOT EXISTS idx_merges_kept      ON idea_merges(kept_id);
         CREATE INDEX IF NOT EXISTS idx_merges_absorbed  ON idea_merges(absorbed_id);
         CREATE INDEX IF NOT EXISTS idx_revisions_idea   ON idea_revisions(idea_id);",
    )?;

    let session_cols_ai: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('sessions')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !session_cols_ai.iter().any(|c| c == "ai_profile") {
        // JSON, not a `stance` column, deliberately. What the model was told
        // is going to grow — a stance today, a temperature or a house prompt
        // later — and each of those as its own column is a migration and a
        // struct change for something that is really one thing: the settings
        // this conversation ran under. Nullable, because every conversation
        // recorded before now ran under settings nobody wrote down.
        conn.execute_batch("ALTER TABLE sessions ADD COLUMN ai_profile TEXT;")?;
    }

    let session_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('sessions')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !session_cols.iter().any(|c| c == "title") {
        conn.execute_batch("ALTER TABLE sessions ADD COLUMN title TEXT NOT NULL DEFAULT '';")?;
    }
    if !session_cols.iter().any(|c| c == "title_locked") {
        conn.execute_batch(
            "ALTER TABLE sessions ADD COLUMN title_locked INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    if !session_cols.iter().any(|c| c == "archived") {
        conn.execute_batch("ALTER TABLE sessions ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;")?;
    }
    if !session_cols.iter().any(|c| c == "forks") {
        // JSON spans, see `journal::ForkSpan`. Null for a conversation that
        // never branched, which is every one filed before branches existed.
        conn.execute_batch("ALTER TABLE sessions ADD COLUMN forks TEXT;")?;
    }
    if !session_cols.iter().any(|c| c == "folder_id") {
        // No REFERENCES here: SQLite cannot add a column with a foreign key
        // that has a non-constant default. The constraint holds on new
        // databases, and every write goes through set_session_folder anyway.
        conn.execute_batch(
            "ALTER TABLE sessions ADD COLUMN folder_id INTEGER NOT NULL DEFAULT 1;",
        )?;
    }
    if !session_cols.iter().any(|c| c == "digested_turns") {
        // How many turns the last read covered. A conversation picked back up
        // after it was read has more turns than that, and only those are read
        // next time — what was already read keeps its ideas. Conversations
        // read before this existed count as read to the end.
        conn.execute_batch(
            "ALTER TABLE sessions ADD COLUMN digested_turns INTEGER NOT NULL DEFAULT 0;
             UPDATE sessions SET digested_turns =
                 (SELECT COUNT(*) FROM turns t WHERE t.session_id = sessions.id)
              WHERE extract_state = 'done';",
        )?;
    }

    // What a session is: a conversation the person had (`chat`, every row there
    // was before) or the hidden log of a note's mapped paragraphs (`note`). Probed
    // afresh, because the list above is from before the columns added since.
    let has_kind: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('sessions') WHERE name = 'kind')",
        [],
        |r| r.get(0),
    )?;
    if !has_kind {
        conn.execute_batch("ALTER TABLE sessions ADD COLUMN kind TEXT NOT NULL DEFAULT 'chat';")?;
    }

    // Answers to the AI's notes. Created here as well as in the schema so a
    // database made before them gains the table without a rebuild.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS dispute_answers (
             id          INTEGER PRIMARY KEY,
             idea_id     INTEGER NOT NULL REFERENCES ideas(id) ON DELETE CASCADE,
             challenge   TEXT NOT NULL,
             answer      TEXT NOT NULL,
             claim       TEXT NOT NULL DEFAULT '',
             title       TEXT NOT NULL DEFAULT '',
             digested_at TEXT,
             created_at  TEXT NOT NULL
          );
          CREATE INDEX IF NOT EXISTS idx_answers_idea ON dispute_answers(idea_id);",
    )?;

    // Replies to the AI's notes on a whole conversation. Created here as well
    // as in the schema so a database made before them gains the table.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS session_dispute_answers (
             id         INTEGER PRIMARY KEY,
             session_id INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
             challenge  TEXT NOT NULL,
             answer     TEXT NOT NULL,
             created_at TEXT NOT NULL
          );
          CREATE INDEX IF NOT EXISTS idx_session_answers ON session_dispute_answers(session_id);",
    )?;

    // Things a folder was made into. Same treatment: created here as well as
    // in the schema so an older database gains the table on open.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS make_outputs (
             id         INTEGER PRIMARY KEY,
             folder_id  INTEGER NOT NULL DEFAULT 1 REFERENCES folders(id),
             title      TEXT NOT NULL DEFAULT '',
             summary    TEXT NOT NULL DEFAULT '',
             content    TEXT NOT NULL,
             format     TEXT NOT NULL DEFAULT 'markdown',
             prompt     TEXT NOT NULL DEFAULT '',
             sessions   TEXT NOT NULL DEFAULT '[]',
             archived   INTEGER NOT NULL DEFAULT 0,
             created_at TEXT NOT NULL,
             updated_at TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_outputs_folder ON make_outputs(folder_id);",
    )?;

    let output_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('make_outputs')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !output_cols.iter().any(|c| c == "archived") {
        conn.execute_batch(
            "ALTER TABLE make_outputs ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;",
        )?;
    }

    // The trash bin. Created here as well as in the schema so a database made
    // before it gains the table on open.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS trash (
             id         INTEGER PRIMARY KEY,
             kind       TEXT NOT NULL CHECK (kind IN ('session','idea','make_output','note')),
             label      TEXT NOT NULL DEFAULT '',
             detail     TEXT NOT NULL DEFAULT '',
             deleted_at TEXT NOT NULL,
             payload    TEXT NOT NULL
         );",
    )?;

    // A bin made before notes existed refuses their kind. Rebuilt from its own
    // stored SQL, as `relations` is above, so the `uid` the sync layer added
    // keeps its place and `SELECT *` still lines up. The sync triggers and the
    // uid index go with the old table and are put back by `sync_tracking`
    // below, which runs after this.
    let trash_sql: String = conn.query_row(
        "SELECT sql FROM sqlite_master WHERE type='table' AND name='trash'",
        [],
        |r| r.get(0),
    )?;
    if !trash_sql.contains("'note'") {
        let rebuilt = trash_sql
            .replace("CREATE TABLE trash", "CREATE TABLE trash_new")
            .replace("'make_output')", "'make_output','note')");
        conn.execute_batch(&format!(
            "BEGIN;
             {rebuilt};
             INSERT INTO trash_new SELECT * FROM trash;
             DROP TABLE trash;
             ALTER TABLE trash_new RENAME TO trash;
             COMMIT;"
        ))?;
    }

    // Messages taken out of the live conversation — deleted one at a time or
    // rewound past. Not in `trash`: its kinds are fixed by a CHECK that only
    // a table rebuild could widen, and a message has nothing to restore into.
    // `session_id` is the archived conversation being continued, if any.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS deleted_messages (
             id                      INTEGER PRIMARY KEY,
             role                    TEXT NOT NULL,
             text                    TEXT NOT NULL,
             conversation_started_at TEXT,
             session_id              INTEGER,
             deleted_at              TEXT NOT NULL
         );",
    )?;

    // An earlier idea the chat tied what was being said to — a `[[recall:N]]`
    // marker in a reply. Keyed by the live conversation's start until it is
    // filed, then by the session it became. Read by `idea_threads`: ideas
    // brought back again and again, together, are one line of thought.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS recall_mentions (
             id                      INTEGER PRIMARY KEY,
             idea_id                 INTEGER NOT NULL,
             conversation_started_at TEXT,
             session_id              INTEGER,
             created_at              TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_recall_mentions_idea ON recall_mentions(idea_id);",
    )?;

    // What the person said their words mean, found by the same read that
    // finds ideas. No foreign key on the session: a conversation in the bin
    // hides its definitions through the join that lists them, and restoring
    // it brings them back.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS definitions (
             id         INTEGER PRIMARY KEY,
             session_id INTEGER NOT NULL,
             turn_id    INTEGER NOT NULL,
             term       TEXT NOT NULL,
             definition TEXT NOT NULL,
             quote      TEXT NOT NULL,
             created_at TEXT NOT NULL,
             archived   INTEGER NOT NULL DEFAULT 0,
             edited     INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS definitions_session ON definitions(session_id);",
    )?;
    let definition_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('definitions')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !definition_cols.iter().any(|c| c == "edited") {
        // One the person rewrote is theirs now: a re-read leaves it alone.
        conn.execute_batch(
            "ALTER TABLE definitions ADD COLUMN edited INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    if !definition_cols.iter().any(|c| c == "binned_at") {
        // In the trash bin since then. `archived` is 0 on the list, 1 set
        // aside, 2 deleted for good — kept as a row so a re-read skips it.
        conn.execute_batch("ALTER TABLE definitions ADD COLUMN binned_at TEXT;")?;
    }
    // A term the person accepted from a suggestion made out of their notes
    // (`accept_term`), rather than one found in a conversation. Such a row has
    // no conversation and no turn: `session_id` and `turn_id` are 0, which no
    // session ever is, so a re-read of a conversation cannot touch it. The
    // table is not rebuilt for that — both columns are NOT NULL. `note_ids` is
    // the notes it was drawn from, comma separated; `folder_id` is where the
    // first of them was filed, since there is no conversation to say.
    if !definition_cols.iter().any(|c| c == "origin") {
        conn.execute_batch(
            "ALTER TABLE definitions ADD COLUMN origin TEXT NOT NULL DEFAULT 'said';",
        )?;
    }
    if !definition_cols.iter().any(|c| c == "note_ids") {
        conn.execute_batch(
            "ALTER TABLE definitions ADD COLUMN note_ids TEXT NOT NULL DEFAULT '';",
        )?;
    }
    if !definition_cols.iter().any(|c| c == "folder_id") {
        conn.execute_batch("ALTER TABLE definitions ADD COLUMN folder_id INTEGER;")?;
    }

    // When a note was last rated, as the note's own `updated_at` of that moment.
    // Probed rather than assumed: a database from before notes has the table
    // from `SCHEMA` already, one from before ratings does not have the column.
    let note_cols: Vec<String> = conn
        .prepare("SELECT name FROM pragma_table_info('notes')")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    if !note_cols.is_empty() && !note_cols.iter().any(|c| c == "quality_rated_at") {
        conn.execute_batch("ALTER TABLE notes ADD COLUMN quality_rated_at TEXT;")?;
    }
    // Whose title a note wears, and what the model last titled it from. Notes
    // that exist already keep 0: whatever is there may have been typed.
    if !note_cols.is_empty() && !note_cols.iter().any(|c| c == "title_auto") {
        conn.execute_batch("ALTER TABLE notes ADD COLUMN title_auto INTEGER NOT NULL DEFAULT 0;")?;
    }
    if !note_cols.is_empty() && !note_cols.iter().any(|c| c == "titled_hash") {
        conn.execute_batch("ALTER TABLE notes ADD COLUMN titled_hash INTEGER;")?;
    }
    // Pages that are not listed. Every note there already is stays listed.
    if !note_cols.is_empty() && !note_cols.iter().any(|c| c == "hidden") {
        conn.execute_batch("ALTER TABLE notes ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;")?;
    }
    if !note_cols.is_empty() && !note_cols.iter().any(|c| c == "pinned") {
        conn.execute_batch("ALTER TABLE notes ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;")?;
    }
    if !note_cols.is_empty() && !note_cols.iter().any(|c| c == "tag") {
        conn.execute_batch("ALTER TABLE notes ADD COLUMN tag TEXT NOT NULL DEFAULT '';")?;
    }

    // Every folder merge, kept for good, so one can be taken apart again
    // however long ago it was: which conversations and outputs came across.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS folder_merges (
             id          INTEGER PRIMARY KEY,
             from_id     INTEGER NOT NULL,
             from_name   TEXT NOT NULL,
             into_id     INTEGER NOT NULL,
             into_name   TEXT NOT NULL,
             session_ids TEXT NOT NULL,
             output_ids  TEXT NOT NULL,
             merged_at   TEXT NOT NULL,
             undone_at   TEXT,
             restored_id INTEGER
         );",
    )?;

    // Root always exists, on a fresh database and on one made before folders.
    conn.execute(
        "INSERT OR IGNORE INTO folders (id, name, created_at) VALUES (1, 'Root', ?1)",
        [chrono::Utc::now().to_rfc3339()],
    )?;

    // The AI's per-idea and per-conversation notes, the answers to them and the
    // long-form write-ups were removed on 2026-10-01. The tables stay — old
    // exports and older builds still reference them — but nothing writes them
    // any more, so any rows left behind are inert and are cleared once here.
    // Each delete is guarded on the table existing: a database old enough to
    // predate one of these features may not have its table.
    let mut purge = String::new();
    for table in ["nudges", "session_nudges", "dispute_answers", "session_dispute_answers"] {
        let exists: i64 = conn.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |r| r.get(0),
        )?;
        if exists > 0 {
            purge.push_str(&format!("DELETE FROM {table};\n"));
        }
    }
    conn.execute_batch(&purge)?;

    sync_tracking(conn)?;
    Ok(())
}

/// Tables whose rows are shared between devices. Each gets a `uid` that is the
/// row's identity everywhere; the integer `id` stays local, so every existing
/// query and foreign key keeps working untouched. Tables keyed by another row
/// (`positions`, `embeddings`, `turn_paragraphs`, ...) travel under that row's
/// uid and need none of their own.
pub const SYNCED: &[&str] = &[
    "folders",
    "sessions",
    "turns",
    "ideas",
    "evidence",
    "idea_revisions",
    "relations",
    "idea_links",
    "session_nudges",
    "nudges",
    "dispute_answers",
    "session_dispute_answers",
    "rejected_ideas",
    "make_outputs",
    "trash",
];

/// Give every synced row a global id and log every change to it.
///
/// Done with triggers rather than at each write in `store`: there are hundreds
/// of write sites, and one that forgot to log would be a change that silently
/// never reaches the other device. A trigger cannot forget.
///
/// Changes applied *from* a peer are written with `sync_state.applying = 1`,
/// which the triggers skip — otherwise every received change would be logged
/// again and echoed straight back.
fn sync_tracking(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS sync_state (
             id        INTEGER PRIMARY KEY CHECK (id = 1),
             device_id TEXT NOT NULL,
             applying  INTEGER NOT NULL DEFAULT 0
         );
         INSERT OR IGNORE INTO sync_state (id, device_id) VALUES (1, lower(hex(randomblob(16))));
         -- A crash mid-apply must not leave logging switched off for good.
         UPDATE sync_state SET applying = 0;

         -- Append-only. `seq` is what a peer remembers as how far it has read.
         CREATE TABLE IF NOT EXISTS sync_log (
             seq INTEGER PRIMARY KEY AUTOINCREMENT,
             tbl TEXT NOT NULL,
             uid TEXT NOT NULL,
             op  TEXT NOT NULL CHECK (op IN ('upsert','delete')),
             at  TEXT NOT NULL
         );

         CREATE TABLE IF NOT EXISTS sync_peers (
             peer_id   TEXT PRIMARY KEY,
             name      TEXT NOT NULL DEFAULT '',
             last_sent INTEGER NOT NULL DEFAULT 0,
             last_recv INTEGER NOT NULL DEFAULT 0,
             paired_at TEXT NOT NULL
         );",
    )?;

    const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ','now')";
    const LOGGING: &str = "(SELECT applying FROM sync_state) = 0";

    for t in SYNCED {
        let cols: Vec<String> = conn
            .prepare(&format!("SELECT name FROM pragma_table_info('{t}')"))?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if !cols.iter().any(|c| c == "uid") {
            // Nullable, filled below and by the insert trigger: SQLite cannot
            // add a column whose default is a function call.
            conn.execute_batch(&format!("ALTER TABLE {t} ADD COLUMN uid TEXT;"))?;
        }
        // Backfill before the triggers exist, so existing rows are not logged
        // one by one; a new peer's first sync is a full copy anyway.
        conn.execute_batch(&format!(
            "UPDATE {t} SET uid = lower(hex(randomblob(16))) WHERE uid IS NULL;
             CREATE UNIQUE INDEX IF NOT EXISTS uid_{t} ON {t}(uid);

             CREATE TRIGGER IF NOT EXISTS sync_ins_{t} AFTER INSERT ON {t} BEGIN
                 UPDATE {t} SET uid = lower(hex(randomblob(16)))
                  WHERE rowid = NEW.rowid AND uid IS NULL;
                 INSERT INTO sync_log (tbl, uid, op, at)
                 SELECT '{t}', uid, 'upsert', {NOW} FROM {t}
                  WHERE rowid = NEW.rowid AND {LOGGING};
             END;

             -- `OLD.uid IS NOT NULL` skips the insert trigger's own fill-in.
             CREATE TRIGGER IF NOT EXISTS sync_upd_{t} AFTER UPDATE ON {t}
             WHEN OLD.uid IS NOT NULL AND {LOGGING} BEGIN
                 INSERT INTO sync_log (tbl, uid, op, at) VALUES ('{t}', NEW.uid, 'upsert', {NOW});
             END;

             CREATE TRIGGER IF NOT EXISTS sync_del_{t} AFTER DELETE ON {t}
             WHEN OLD.uid IS NOT NULL AND {LOGGING} BEGIN
                 INSERT INTO sync_log (tbl, uid, op, at) VALUES ('{t}', OLD.uid, 'delete', {NOW});
             END;"
        ))?;
    }

    // Recall bookkeeping carries the same identifier the sync layer gives
    // every conversation — given once, never derived from anything that
    // changes — so renaming, retagging, moving or reading a conversation
    // again cannot cut what it recalled loose from it. Filled in from the
    // conversations that already own the mentions: by session where one was
    // recorded, by the started-at match the filing used before otherwise.
    if conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'recall_mentions'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        > 0
    {
        let recall_cols: Vec<String> = conn
            .prepare("SELECT name FROM pragma_table_info('recall_mentions')")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        if !recall_cols.iter().any(|c| c == "conversation_uid") {
            conn.execute_batch(
                "ALTER TABLE recall_mentions ADD COLUMN conversation_uid TEXT NOT NULL DEFAULT '';
                 UPDATE recall_mentions SET conversation_uid = COALESCE(
                     (SELECT s.uid FROM sessions s WHERE s.id = recall_mentions.session_id),
                     (SELECT s.uid FROM sessions s
                       WHERE s.started_at = recall_mentions.conversation_started_at
                       LIMIT 1))
                  WHERE conversation_uid = '';",
            )?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod sync_tests {
    use super::*;
    use rusqlite::Connection;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", "ON").unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        migrate(&conn).unwrap();
        conn
    }

    fn log(conn: &Connection) -> Vec<(String, String, String)> {
        conn.prepare("SELECT tbl, uid, op FROM sync_log ORDER BY seq")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn add_session(conn: &Connection) -> i64 {
        conn.execute(
            "INSERT INTO sessions (started_at, transcript, model) VALUES ('t', 'hi', 'm')",
            [],
        )
        .unwrap();
        let s = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO turns (session_id, ord, role, text, start_byte, end_byte)
             VALUES (?1, 0, 'user', 'hi', 0, 2)",
            [s],
        )
        .unwrap();
        s
    }

    #[test]
    fn new_rows_get_distinct_uids_and_are_logged() {
        let conn = db();
        let a = add_session(&conn);
        let b = add_session(&conn);
        let uid = |id: i64| -> String {
            conn.query_row("SELECT uid FROM sessions WHERE id = ?1", [id], |r| r.get(0)).unwrap()
        };
        assert_eq!(uid(a).len(), 32);
        assert_ne!(uid(a), uid(b));

        let entries = log(&conn);
        assert_eq!(entries.len(), 4, "two sessions and two turns: {entries:?}");
        assert!(entries.iter().all(|(_, _, op)| op == "upsert"));
        assert_eq!(entries[0].1, uid(a));
    }

    #[test]
    fn updates_and_cascading_deletes_are_logged() {
        let conn = db();
        let s = add_session(&conn);
        let turn_uid: String = conn.query_row("SELECT uid FROM turns", [], |r| r.get(0)).unwrap();
        conn.execute("DELETE FROM sync_log", []).unwrap();

        conn.execute("UPDATE sessions SET title = 'x' WHERE id = ?1", [s]).unwrap();
        conn.execute("DELETE FROM sessions WHERE id = ?1", [s]).unwrap();

        let entries = log(&conn);
        assert_eq!(entries[0].2, "upsert");
        assert!(
            entries.iter().any(|(t, u, op)| t == "turns" && *u == turn_uid && op == "delete"),
            "the cascaded turn delete must reach the peer too: {entries:?}"
        );
        assert!(entries.iter().any(|(t, _, op)| t == "sessions" && op == "delete"));
    }

    #[test]
    fn changes_applied_from_a_peer_are_not_echoed() {
        let conn = db();
        conn.execute("UPDATE sync_state SET applying = 1", []).unwrap();
        add_session(&conn);
        assert!(log(&conn).is_empty());
        // The insert trigger still mints a uid while applying; a received row
        // arrives with its own, which is what the apply step writes over it.
        let missing: i64 = conn
            .query_row("SELECT count(*) FROM sessions WHERE uid IS NULL", [], |r| r.get(0))
            .unwrap();
        assert_eq!(missing, 0);
    }

    #[test]
    fn existing_rows_are_backfilled_and_migrate_is_idempotent() {
        // A database from before sync: schema and rows, no uid column yet.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute("INSERT INTO folders (id, name, created_at) VALUES (1, 'Root', 't')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO sessions (started_at, transcript, model) VALUES ('t', 'old', 'm')",
            [],
        )
        .unwrap();

        migrate(&conn).unwrap();
        migrate(&conn).unwrap();

        let uid: Option<String> =
            conn.query_row("SELECT uid FROM sessions", [], |r| r.get(0)).unwrap();
        assert!(uid.is_some());
        assert!(log(&conn).is_empty(), "backfill is not a stream of changes");
        let device: String =
            conn.query_row("SELECT device_id FROM sync_state", [], |r| r.get(0)).unwrap();
        assert_eq!(device.len(), 32);
    }

    #[test]
    fn removed_note_and_dispute_rows_are_purged_on_migrate() {
        // A database from before the feature was removed: rows still in every
        // table the feature used. The parent rows exist so the foreign keys
        // hold.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute("INSERT INTO folders (id, name, created_at) VALUES (1, 'Root', 't')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO sessions (id, started_at, transcript, model) VALUES (1, 't', 'hi', 'm')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO ideas (id, claim, created_at, updated_at) VALUES (1, 'c', 't', 't')",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO nudges (idea_id, kind, text) VALUES (1, 'strong', 'a note')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO session_nudges (session_id, kind, text) VALUES (1, 'weak', 'a note')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO dispute_answers (idea_id, challenge, answer, created_at)
             VALUES (1, 'a doubt', 'my answer', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO session_dispute_answers (session_id, challenge, answer, created_at)
             VALUES (1, 'a doubt', 'my answer', '2026-01-01T00:00:00Z')",
            [],
        )
        .unwrap();

        migrate(&conn).unwrap();

        for table in ["nudges", "session_nudges", "dispute_answers", "session_dispute_answers"] {
            let count: i64 =
                conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0)).unwrap();
            assert_eq!(count, 0, "{table} rows must be inert after migrate");
        }
    }

    fn columns(conn: &Connection, table: &str) -> Vec<String> {
        conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn a_new_database_has_the_rating_and_coined_term_columns() {
        let conn = db();
        assert!(columns(&conn, "notes").contains(&"quality_rated_at".to_string()));
        let defs = columns(&conn, "definitions");
        for column in ["origin", "note_ids", "folder_id"] {
            assert!(defs.contains(&column.to_string()), "{column}");
        }
    }

    #[test]
    fn a_database_from_before_paragraph_versions_gains_the_two_tables_and_keeps_its_notes() {
        let conn = db();
        conn.execute("INSERT INTO folders (id, name, created_at) VALUES (1, 'Root', 't')", []).ok();
        conn.execute(
            "INSERT INTO notes (title, body, created_at, updated_at) VALUES ('kept', '<p>x</p>', 't', 't')",
            [],
        )
        .unwrap();
        // The database as the last release left it: neither table.
        conn.execute_batch("DROP TABLE note_versions; DROP TABLE note_comments;").unwrap();

        // What every open does: the schema is run again, then the migrations.
        conn.execute_batch(SCHEMA).unwrap();
        migrate(&conn).unwrap();
        conn.execute_batch(SCHEMA).unwrap();

        for (table, expected) in [
            ("note_versions", ["id", "note_id", "pid", "kind", "html", "created_at"].as_slice()),
            ("note_comments", ["id", "note_id", "pid", "text", "created_at"].as_slice()),
        ] {
            assert_eq!(columns(&conn, table), expected, "{table}");
        }
        let kept: String = conn.query_row("SELECT title FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(kept, "kept");

        // The kind is checked by the table itself, and both go with their note.
        let bad = conn.execute(
            "INSERT INTO note_versions (note_id, pid, kind, html, created_at) VALUES (1, 'abc123', 'mine', 'x', 't')",
            [],
        );
        assert!(bad.is_err());
        conn.execute(
            "INSERT INTO note_versions (note_id, pid, kind, html, created_at) VALUES (1, 'abc123', 'original', 'x', 't')",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO note_comments (note_id, pid, text, created_at) VALUES (1, 'abc123', 'x', 't')", [])
            .unwrap();
        conn.execute("DELETE FROM notes", []).unwrap();
        for table in ["note_versions", "note_comments"] {
            let n: i64 =
                conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap();
            assert_eq!(n, 0, "{table} follows its note");
        }
    }

    #[test]
    fn a_database_from_before_automatic_titles_gains_the_columns_and_every_title_stays_the_writers()
    {
        let conn = db();
        assert!(columns(&conn, "notes").contains(&"title_auto".to_string()));
        assert!(columns(&conn, "notes").contains(&"titled_hash".to_string()));
        conn.execute("INSERT INTO folders (id, name, created_at) VALUES (1, 'Root', 't')", []).ok();
        conn.execute(
            "INSERT INTO notes (title, body, created_at, updated_at) VALUES ('typed', '<p>x</p>', 't', 't')",
            [],
        )
        .unwrap();
        conn.execute_batch(
            "ALTER TABLE notes DROP COLUMN title_auto; ALTER TABLE notes DROP COLUMN titled_hash;",
        )
        .unwrap();
        assert!(!columns(&conn, "notes").contains(&"title_auto".to_string()));

        migrate(&conn).unwrap();
        migrate(&conn).unwrap();

        let (title, auto, hash): (String, i64, Option<i64>) = conn
            .query_row("SELECT title, title_auto, titled_hash FROM notes", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .unwrap();
        assert_eq!(
            (title.as_str(), auto, hash),
            ("typed", 0, None),
            "nothing already there is the model's"
        );
    }

    #[test]
    fn an_older_database_gains_the_columns_without_losing_a_row() {
        let conn = db();
        conn.execute("INSERT INTO folders (id, name, created_at) VALUES (1, 'Root', 't')", []).ok();
        conn.execute(
            "INSERT INTO notes (title, body, quality, quality_why, created_at, updated_at)
             VALUES ('kept', '<p>x</p>', 0.6, 'fine', 't', 't')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO definitions (session_id, turn_id, term, definition, quote, created_at)
             VALUES (7, 3, 'debt', 'a promise', 'q', 't')",
            [],
        )
        .unwrap();
        // The tables as the last release made them.
        conn.execute_batch(
            "ALTER TABLE notes DROP COLUMN quality_rated_at;
             ALTER TABLE definitions DROP COLUMN origin;
             ALTER TABLE definitions DROP COLUMN note_ids;
             ALTER TABLE definitions DROP COLUMN folder_id;",
        )
        .unwrap();
        assert!(!columns(&conn, "notes").contains(&"quality_rated_at".to_string()));

        migrate(&conn).unwrap();
        migrate(&conn).unwrap();

        assert!(columns(&conn, "notes").contains(&"quality_rated_at".to_string()));
        let (quality, rated): (f64, Option<String>) = conn
            .query_row("SELECT quality, quality_rated_at FROM notes", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((quality, rated), (0.6, None), "kept, and not yet stamped");
        let (term, origin, note_ids, folder): (String, String, String, Option<i64>) = conn
            .query_row("SELECT term, origin, note_ids, folder_id FROM definitions", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap();
        assert_eq!(
            (term.as_str(), origin.as_str(), note_ids.as_str(), folder),
            ("debt", "said", "", None)
        );
    }

    #[test]
    fn a_new_database_has_the_idea_hierarchy_and_syncs_its_links() {
        let conn = db();
        let ideas = columns(&conn, "ideas");
        for column in ["kind", "made_by", "folder_id", "quality", "quality_why", "quality_rated_at"]
        {
            assert!(ideas.contains(&column.to_string()), "{column}");
        }
        assert!(columns(&conn, "idea_links").contains(&"uid".to_string()), "a synced table");
        assert!(SYNCED.contains(&"idea_links"));
    }

    #[test]
    fn an_older_database_gains_the_idea_hierarchy_without_losing_an_idea() {
        let conn = db();
        conn.execute(
            "INSERT INTO ideas (claim, title, tag, created_at, updated_at)
             VALUES ('kept', 'Kept', 'power', 't', 't')",
            [],
        )
        .unwrap();
        // The tables as the last release made them.
        conn.execute_batch(
            "DROP TABLE idea_links;
             ALTER TABLE ideas DROP COLUMN kind;
             ALTER TABLE ideas DROP COLUMN made_by;
             ALTER TABLE ideas DROP COLUMN folder_id;
             ALTER TABLE ideas DROP COLUMN quality;
             ALTER TABLE ideas DROP COLUMN quality_why;
             ALTER TABLE ideas DROP COLUMN quality_rated_at;",
        )
        .unwrap();
        assert!(!columns(&conn, "ideas").contains(&"kind".to_string()));

        migrate(&conn).unwrap();
        migrate(&conn).unwrap();

        let (claim, kind, made_by, folder, quality, why, rated): (
            String,
            String,
            String,
            Option<i64>,
            Option<f64>,
            String,
            Option<String>,
        ) = conn
            .query_row(
                "SELECT claim, kind, made_by, folder_id, quality, quality_why, quality_rated_at
                 FROM ideas",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(
            (claim.as_str(), kind.as_str(), made_by.as_str(), folder, quality, why.as_str(), rated),
            ("kept", "extracted", "model", None, None, "", None),
            "every old idea is one the model read out, unrated"
        );
        // The links table works: a loop on one idea is refused by its CHECK.
        assert!(conn
            .execute(
                "INSERT INTO idea_links (child_id, parent_id, made_by, created_at)
                 VALUES (1, 1, 'person', 't')",
                [],
            )
            .is_err());
        assert!(columns(&conn, "idea_links").contains(&"uid".to_string()));
    }

    #[test]
    fn an_old_relations_check_is_rebuilt_to_accept_related() {
        let conn = db();
        // A database whose relations predate 'related': old CHECK, one row, and
        // the extra column a later release added.
        conn.execute_batch(
            "DROP TABLE relations;
             CREATE TABLE relations (
                 id         INTEGER PRIMARY KEY,
                 idea_a     INTEGER NOT NULL,
                 idea_b     INTEGER NOT NULL,
                 kind       TEXT NOT NULL CHECK (kind IN ('duplicate','refines','contradicts')),
                 confidence REAL NOT NULL,
                 created_at TEXT NOT NULL,
                 uid        TEXT
             );
             INSERT INTO relations (idea_a, idea_b, kind, confidence, created_at, uid)
             VALUES (1, 2, 'duplicate', 0.9, 't', 'old-uid');",
        )
        .unwrap();

        migrate(&conn).unwrap();

        conn.execute(
            "INSERT INTO relations (idea_a, idea_b, kind, confidence, created_at)
             VALUES (1, 2, 'related', 0.5, 't2')",
            [],
        )
        .unwrap();

        let kept: String = conn
            .query_row("SELECT uid FROM relations WHERE kind = 'duplicate'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, "old-uid", "the pre-existing row survives the rebuild");
        let related: i64 = conn
            .query_row("SELECT count(*) FROM relations WHERE kind = 'related'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(related, 1, "a 'related' link is accepted after the rebuild");
    }

    #[test]
    fn a_database_from_before_notes_were_mapped_gains_the_kind_and_the_two_tables() {
        let conn = db();
        conn.execute("INSERT INTO folders (id, name, created_at) VALUES (1, 'Root', 't')", []).ok();
        conn.execute(
            "INSERT INTO sessions (started_at, transcript, model, title) VALUES ('t', 'USER: hi', 'm', 'kept')",
            [],
        )
        .unwrap();
        // The tables as the last release left them.
        conn.execute_batch(
            "DROP TABLE note_map_paras; DROP TABLE note_maps; ALTER TABLE sessions DROP COLUMN kind;",
        )
        .unwrap();
        assert!(!columns(&conn, "sessions").contains(&"kind".to_string()));

        // What every open does: the schema is run again, then the migrations.
        conn.execute_batch(SCHEMA).unwrap();
        migrate(&conn).unwrap();
        migrate(&conn).unwrap();

        assert!(columns(&conn, "sessions").contains(&"kind".to_string()));
        let (title, kind): (String, String) = conn
            .query_row("SELECT title, kind FROM sessions", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!(
            (title.as_str(), kind.as_str()),
            ("kept", "chat"),
            "every old session is a conversation"
        );
        assert_eq!(columns(&conn, "note_maps"), ["note_id", "session_id"]);
        assert_eq!(
            columns(&conn, "note_map_paras"),
            ["note_id", "pid", "hash", "words", "mapped_at"]
        );

        // Both go with the note, and the link goes with the session.
        conn.execute(
            "INSERT INTO notes (id, title, body, created_at, updated_at) VALUES (1, 'n', '', 't', 't')",
            [],
        )
        .unwrap();
        conn.execute("INSERT INTO note_maps (note_id, session_id) VALUES (1, 1)", []).unwrap();
        conn.execute(
            "INSERT INTO note_map_paras (note_id, pid, hash, words, mapped_at) VALUES (1, 'abcdef', 7, 3, 't')",
            [],
        )
        .unwrap();
        conn.execute("DELETE FROM sessions", []).unwrap();
        let links: i64 =
            conn.query_row("SELECT COUNT(*) FROM note_maps", [], |r| r.get(0)).unwrap();
        assert_eq!(links, 0, "the link follows its session");
        conn.execute("DELETE FROM notes", []).unwrap();
        let paras: i64 =
            conn.query_row("SELECT COUNT(*) FROM note_map_paras", [], |r| r.get(0)).unwrap();
        assert_eq!(paras, 0, "what was mapped goes with its note");
    }
}
