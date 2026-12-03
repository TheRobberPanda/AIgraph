//! SQLite persistence.

pub mod schema;

mod hierarchy;
mod note_conversations;
mod note_maps;
mod notes;
pub use note_conversations::NoteConversation;
pub use notes::{Note, NoteComment, NoteSummary, NoteVersion, TitleCandidate};

use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;

use crate::embed;
use crate::extract::verify::{Rejection, Turn};
use crate::extract::{Extraction, VerifiedIdea};
use crate::llm::types::Role;
use crate::reconcile::{Decision, WALKBACK_MARK};
use crate::session::transcript::Rendered;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("writing transcript: {0}")]
    Io(#[from] std::io::Error),
    /// Stored offsets no longer select the stored quote. Should be impossible;
    /// surfaced loudly rather than papered over, because a wrong highlight is
    /// worse than a missing one.
    #[error(
        "evidence {evidence_id} no longer matches its source (expected {quote:?}, found {found:?})"
    )]
    Provenance { evidence_id: i64, quote: String, found: String },
    #[error("trash: {0}")]
    Bin(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, StoreError>;

pub struct Store {
    conn: Connection,
}

/// One folder folded into another, remembered so it can be taken apart.
#[derive(Debug, Clone, Serialize)]
pub struct FolderMerge {
    pub id: i64,
    pub from_id: i64,
    pub from_name: String,
    pub into_id: i64,
    pub into_name: String,
    pub session_ids: Vec<i64>,
    pub output_ids: Vec<i64>,
    pub merged_at: String,
    pub undone_at: Option<String>,
}

/// A place to keep one line of thinking apart from another.
#[derive(Debug, Clone, Serialize)]
pub struct Folder {
    pub id: i64,
    pub name: String,
    /// How many conversations are filed here.
    pub session_count: i64,
}

/// Root always exists and cannot be removed — unsorted thinking lands here.
pub const ROOT_FOLDER: i64 = 1;

/// One thing sitting in the bin, without its contents.
#[derive(Debug, Clone, Serialize)]
pub struct TrashItem {
    pub id: i64,
    pub kind: String,
    pub label: String,
    pub detail: String,
    pub deleted_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionSummary {
    pub id: i64,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub md_path: Option<String>,
    pub model: String,
    pub extract_state: String,
    pub turn_count: i64,
    /// How many ideas came out of it — the reason to go back to a conversation.
    pub idea_count: i64,
    /// The tags it turned out to be about, taken from the ideas it produced.
    ///
    /// Derived rather than typed in: tags nobody maintains go stale, and the
    /// ideas are already being tagged.
    pub tags: Vec<String>,
    /// First thing the user said, for identifying a session at a glance.
    pub opening: String,
    /// Short AI-generated title, e.g. "American Economic Empire". Empty until
    /// extraction has run once, or set by hand.
    pub title: String,
    /// The conversation's category, set while it is being had and re-told when
    /// it is digested. One word, chosen by the person from the categories in
    /// use. It is the whole of what a lived-in title shows up top.
    pub category: String,
    /// The conversation's identity, given once and never changed by anything:
    /// renaming, recategorising, moving, reading again — none of it touches
    /// this. Recall bookkeeping keys on it, so none of those can cut what a
    /// conversation recalled loose from it.
    pub uid: String,
    /// What the read says is concretely in the conversation — its topics,
    /// things, concepts. Up to two words each, kept for the model to find
    /// ideas with; shown only where a person asks for the detail.
    pub subtags: Vec<String>,
    pub archived: bool,
    pub folder_id: i64,
    /// When the conversation was last picked back up in the chat. Null until it
    /// has been opened since this was recorded; the recent list reads it, so a
    /// conversation's recency lives with the conversation.
    pub last_opened_at: Option<String>,
    /// Waiting to be read again. A conversation that was already read keeps its
    /// ideas and its `done` state while this is set — it is only queued.
    pub reread_queued: bool,
    /// How many turns the last read covered. Fewer than `turn_count` on a
    /// conversation continued after it was read: the rest wait to be read.
    pub digested_turns: i64,
    /// Characters said across every turn, so "short" can mean little was
    /// said rather than few turns: one pasted essay is one turn.
    pub text_chars: i64,
    /// The modes of the chat this conversation used: ask, edit, chat, in that
    /// order. `["chat"]` for every conversation filed before modes were kept.
    pub modes: Vec<String>,
    /// `chat` for a conversation, `note` for the hidden source session of a note
    /// (see [`Store::list_sessions_of`]: only the lists that need one ask for it).
    pub kind: String,
    /// The note a `note` session is the log of; `None` for a conversation.
    pub note_id: Option<i64>,
}

/// Which sessions a listing means. Almost every list is of the person's
/// conversations, and a note's source session is not one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kinds {
    /// The conversations the person had (`kind = 'chat'`).
    Chats,
    /// The source sessions of notes (`kind = 'note'`): what waits to be read.
    Notes,
    /// Both: the places that name where an idea came from.
    All,
}

impl Kinds {
    /// The value bound to `?` in `(?n IS NULL OR s.kind = ?n)`.
    fn bound(self) -> Option<&'static str> {
        match self {
            Kinds::Chats => Some("chat"),
            Kinds::Notes => Some("note"),
            Kinds::All => None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct StoredIdea {
    pub id: i64,
    pub claim: String,
    /// A short, glanceable name — see the column comment on `ideas.title`.
    /// Falls back to the claim itself for ideas extracted before this existed.
    pub title: String,
    /// The idea's tag. Carried so a list can colour by subject the same way
    /// the map does.
    pub tag: String,
    /// `extracted` (read out of a conversation, stands on evidence) or `main`
    /// (a synthesis held over other ideas: no quote, no evidence).
    pub kind: String,
    /// `model` for an extracted idea, and for a main idea the model proposed
    /// and the person accepted; `person` for one they wrote.
    pub made_by: String,
    /// The main ideas this one sits under, still standing.
    pub parents: Vec<i64>,
    /// The ideas that sparked this one, still standing. Empty unless it is a
    /// main idea.
    pub children: Vec<i64>,
    /// The model's rating, 0..1, once it has made one.
    pub quality: Option<f64>,
    pub quality_why: String,
    pub evidence: Vec<StoredEvidence>,
    /// What settling a contradiction added beside the claim.
    pub addenda: Vec<Addendum>,
}

/// A note kept beside a claim, from settling a contradiction.
#[derive(Debug, Clone, Serialize)]
pub struct Addendum {
    pub id: i64,
    pub text: String,
    /// `reword` — said about this idea alone; `resolution` — what made it and
    /// the idea it clashed with both stand.
    pub kind: String,
    /// The other side of the contradiction this came from, when it still exists.
    pub other_claim: Option<String>,
}

/// One live idea and its current vector, for the engine's shortlist.
#[derive(Debug, Clone)]
pub struct PoolIdea {
    pub id: i64,
    pub claim: String,
    pub title: String,
    pub created_at: String,
    pub vec: Vec<f32>,
}

/// One pair waiting on a person, both claims and names resolved for display.
#[derive(Debug, Clone, Serialize)]
pub struct ReviewItem {
    pub id: i64,
    pub idea_a: i64,
    pub idea_b: i64,
    pub claim_a: String,
    pub claim_b: String,
    pub title_a: String,
    pub title_b: String,
    pub kind: String,
    pub confidence: f32,
    pub reason: Option<String>,
    pub merged_claim: Option<String>,
    pub votes: String,
    pub created_at: String,
}

/// One merge that can still be undone, with the claim kept and the one folded in.
#[derive(Debug, Clone, Serialize)]
pub struct MergeItem {
    pub id: i64,
    pub kept_id: i64,
    pub kept_claim: String,
    pub absorbed_id: Option<i64>,
    pub claim: String,
    pub verdict: String,
    pub confidence: f32,
    pub created_at: String,
}

/// An idea a re-read left without evidence. Kept, not shown as a live idea.
#[derive(Debug, Clone, Serialize)]
pub struct ArchivedIdea {
    pub id: i64,
    pub title: String,
    pub claim: String,
    pub tag: String,
}

/// A conversation that could not be read, and why. See [`Store::stalled`].
#[derive(Debug, Clone, Serialize)]
pub struct Stalled {
    pub session_id: i64,
    pub title: String,
    pub error: String,
    pub state: String,
    /// How long until it is tried again, when a backoff is running.
    pub retry_in_minutes: Option<i64>,
    pub attempts: u32,
}

/// One conversation and what came out of it. See [`Store::selectable`].
#[derive(Debug, Clone, Serialize)]
pub struct Selectable {
    pub session_id: i64,
    pub title: String,
    pub started_at: String,
    /// `pending` or `extracting` until it has been read for ideas.
    pub extract_state: String,
    pub ideas: Vec<SelectableIdea>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SelectableIdea {
    pub idea_id: i64,
    pub title: String,
}

/// One conversation as it happened. See [`Store::folder_turns`].
#[derive(Debug, Clone)]
pub struct Recorded {
    pub session_id: i64,
    pub title: String,
    pub started_at: String,
    /// The read's retrieval labels for what is in the conversation, if any —
    /// shown to the model with the conversation, never to the person.
    pub subtags: Vec<String>,
    /// `(role, text)` in the order they were said.
    pub turns: Vec<(String, String)>,
}

/// How strongly two recurring ideas must be tied to count as one thread.
/// One conversation holding just the pair is 1; three holding them among
/// ten ideas each is a third.
pub const THREAD_TIE: f64 = 0.3;

/// One idea in a thread, and how many conversations brought it up.
#[derive(Debug, Clone, Serialize)]
pub struct ThreadIdea {
    pub id: i64,
    pub title: String,
    pub mentions: usize,
}

/// A line of thought that keeps coming back. See `Store::idea_threads`.
#[derive(Debug, Clone, Serialize)]
pub struct IdeaThread {
    /// Named after its most mentioned idea.
    pub title: String,
    pub score: f64,
    pub ideas: Vec<ThreadIdea>,
    /// The conversations it runs through.
    pub sessions: Vec<i64>,
}

/// One quote, with the idea it supports. See [`Store::book_rows`].
#[derive(Debug, Clone)]
pub struct BookRow {
    pub idea_id: i64,
    pub title: String,
    pub claim: String,
    pub tag: String,
    pub quote: String,
    pub reasoning: String,
    pub said_on: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoredEvidence {
    pub id: i64,
    pub session_id: i64,
    pub turn_id: i64,
    pub quote: String,
    pub start_byte: i64,
    pub end_byte: i64,
    pub normalized: bool,
    pub ambiguous: bool,
}

/// A conversation's file: the transcript, pre-split around every extracted span.
///
/// Split in Rust for the same reason as [`SourceView`] — Rust counts UTF-8
/// bytes and JavaScript indexes UTF-16 code units, so only whole strings cross
/// the boundary.
#[derive(Debug, Clone, Serialize)]
pub struct ConversationView {
    pub session_id: i64,
    pub started_at: String,
    pub title: String,
    pub model: String,
    pub turns: Vec<ViewTurn>,
    /// Contradictions that touch an idea this conversation produced, so a
    /// clash is visible where the person is reading rather than only on the
    /// map. One row per relation, with the side that belongs here named first.
    pub contradictions: Vec<SessionClash>,
    /// Walk-backs that touch an idea this conversation produced. Same shape as
    /// a contradiction; the reason has its marker stripped.
    pub walkbacks: Vec<SessionClash>,
    /// The AI settings this conversation ran under, where they were recorded.
    /// An open map rather than a named field per setting: what the model was
    /// told is going to grow, and the screen can show whatever is in here
    /// without another round trip through the schema.
    pub ai_profile: std::collections::BTreeMap<String, String>,
    /// What the conversation was used for: a subset of ask, edit, chat, so the
    /// header can carry the same labels as its row.
    pub modes: Vec<String>,
    /// `chat` or `note`: a note's source session is shown as the transcript it is,
    /// with a button that opens the note.
    pub kind: String,
    /// The note a `note` session is the log of.
    pub note_id: Option<i64>,
}

/// A relation between two ideas where one side came from this conversation:
/// a contradiction, or a walk-back, shown on the conversation's own file.
#[derive(Debug, Clone, Serialize)]
pub struct SessionClash {
    pub relation_id: i64,
    /// The side that belongs to this conversation. When both do, the lower id.
    pub idea_id: i64,
    pub idea_claim: String,
    pub idea_title: String,
    pub other_id: i64,
    pub other_claim: String,
    pub other_title: String,
    /// Why the model read them this way. For a walk-back the marker is gone.
    pub reasoning: Option<String>,
    pub resolved: bool,
    pub resolution: Option<String>,
}

/// One turn, split around the spans that produced ideas.
///
/// Grouped by turn rather than returned as one flat run, so the reader can show
/// who is speaking without the `USER:` / `ASSISTANT:` markers leaking through —
/// those exist to tell the extraction prompt whose words are whose, and are not
/// something a person should ever have to read.
#[derive(Debug, Clone, Serialize)]
pub struct ViewTurn {
    pub id: i64,
    pub role: String,
    pub segments: Vec<Segment>,
    /// A short version of an answer. The answer itself is always in `segments`.
    pub digest: Option<String>,
}

/// One idea's quote, located in a turn: where it sits and what it produced.
///
/// Internal to building a conversation view — the rendered form is [`Segment`].
struct Span {
    turn_id: i64,
    idea_id: i64,
    claim: String,
    title: String,
    reasoning: String,
    /// Byte offsets into the turn's own text.
    start: usize,
    end: usize,
    tag: String,
}

/// A run of transcript. Highlighted runs carry the idea they produced.
#[derive(Debug, Clone, Serialize)]
pub struct Segment {
    pub text: String,
    pub idea_id: Option<i64>,
    pub claim: Option<String>,
    /// The idea's short, simplified name — shown instead of the claim, which
    /// is often the quote's own words and so reads as a pointless repeat of
    /// the highlighted text right above it.
    pub title: Option<String>,
    /// Why the model read these words as carrying that claim.
    pub reasoning: Option<String>,
    /// The idea's tag, so a highlight can be coloured to match its node on the
    /// map rather than being one undifferentiated gold.
    pub tag: Option<String>,
    /// This run opens a paragraph. Derived, never stored in the text — see
    /// `turn_paragraphs`.
    pub paragraph_start: bool,
}

/// An idea's file.
#[derive(Debug, Clone, Serialize)]
pub struct IdeaView {
    pub id: i64,
    pub claim: String,
    pub title: String,
    pub revision: i64,
    pub evidence: Vec<IdeaEvidence>,
    pub revisions: Vec<IdeaRevision>,
    /// What this idea is recorded as contradicting, and has not been settled.
    /// The map has drawn these since reconciliation started recording them;
    /// the idea's own file has never mentioned them, which is the one place
    /// somebody reading the idea would want to know.
    pub contradictions: Vec<Contradiction>,
    /// Where this idea was later softened or walked back. The mirror of
    /// `contradictions`: the map has drawn these since reconciliation started
    /// recording them, and the idea's own file is where a person would look.
    pub walkbacks: Vec<Contradiction>,
    pub addenda: Vec<Addendum>,
}

/// Another idea that cannot be true at the same time as this one.
#[derive(Debug, Clone, Serialize)]
pub struct Contradiction {
    /// The `relations` row, so it can be settled without naming both sides.
    pub relation_id: i64,
    pub other_id: i64,
    pub other_claim: String,
    pub other_title: String,
    /// Why the model read the two as incompatible.
    pub reasoning: Option<String>,
    /// Already dealt with — by rewording, dropping a side, or deciding both
    /// can stand. Settled ones are kept in the view so the decision itself
    /// can be taken back.
    pub resolved: bool,
    /// How both stand, in the person's words, if they settled it by saying.
    pub resolution: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IdeaEvidence {
    pub id: i64,
    pub session_id: i64,
    pub turn_id: i64,
    pub started_at: String,
    pub quote: String,
    pub reasoning: String,
    pub normalized: bool,
    /// The conversation this was said in, by name. A citation needs to say
    /// which piece of thinking it came out of, and a date cannot.
    pub session_title: String,
    /// The words either side of the quote in the turn it was taken from,
    /// already trimmed to whole words and marked with an ellipsis where they
    /// were cut. Empty at the start or end of a turn.
    ///
    /// A quote on its own is the one sentence the model chose, which is
    /// exactly the sentence you cannot check it against — whether it means
    /// what the claim says depends on what surrounded it. Cut here rather
    /// than in the UI: these are byte offsets into UTF-8, and JavaScript
    /// indexes UTF-16, so slicing on the other side of the boundary works
    /// until somebody types an accent.
    pub before: String,
    pub after: String,
}

/// How much of the turn either side of a quote comes back with it.
///
/// Enough to see what the sentence was answering and where it went next;
/// not so much that the citation becomes the transcript, which is a click
/// away on the quote itself.
const CONTEXT_BYTES: usize = 220;

/// The words either side of a span, cut to whole words and to char
/// boundaries, with an ellipsis where they were cut.
fn context_around(text: &str, start: usize, end: usize) -> (String, String) {
    if start > text.len()
        || end > text.len()
        || !text.is_char_boundary(start)
        || !text.is_char_boundary(end)
    {
        // Offsets that do not land on this text describe some other text.
        // Nothing here is load-bearing enough to be worth a guess.
        return (String::new(), String::new());
    }

    let mut from = start.saturating_sub(CONTEXT_BYTES);
    while from < start && !text.is_char_boundary(from) {
        from += 1;
    }
    let mut before = &text[from..start];
    // Two ways the window can fall short of the turn's edge: it was clamped,
    // or it was drawn back to the blank line that ends the previous paragraph.
    // Either way the citation shows an ellipsis where the words went.
    let mut cut_start = from > 0;
    if let Some(at) = before.rfind("\n\n") {
        // The context stays inside the quote's own paragraph. Left to the raw
        // window it trailed the tail of the thought before it — and worse on
        // the far side, where it ran straight into the next paragraph's
        // opening words and put them in this quote's mouth.
        before = &before[at..];
        cut_start = true;
    } else if cut_start {
        // Whatever word the window landed inside belongs to the part that was
        // cut off, not to the context.
        if let Some(space) = before.find(char::is_whitespace) {
            before = &before[space..];
        }
    }

    let mut to = (end + CONTEXT_BYTES).min(text.len());
    while to > end && !text.is_char_boundary(to) {
        to -= 1;
    }
    let mut after = &text[end..to];
    let mut cut_end = to < text.len();
    if let Some(at) = after.find("\n\n") {
        after = &after[..at];
        cut_end = true;
    } else if cut_end {
        if let Some(space) = after.rfind(char::is_whitespace) {
            after = &after[..space];
        }
    }

    // Trimmed on both sides: the turn's own spacing around the quote is
    // whitespace this is about to supply itself.
    let before = before.trim();
    let after = after.trim();
    (
        if before.is_empty() {
            String::new()
        } else if cut_start {
            format!("…{before} ")
        } else {
            format!("{before} ")
        },
        if after.is_empty() {
            String::new()
        } else if cut_end {
            format!(" {after}…")
        } else {
            format!(" {after}")
        },
    )
}

#[derive(Debug, Clone, Serialize)]
pub struct IdeaRevision {
    pub id: i64,
    pub prev_claim: String,
    pub new_claim: String,
    pub confidence: f32,
    pub created_at: String,
    pub reverted_at: Option<String>,
}

/// One node in the bipartite map.
///
/// Ids are prefixed (`s3`, `i7`) because conversations and ideas share a single
/// node namespace in the renderer, and a collision would silently draw edges to
/// the wrong thing.
#[derive(Debug, Clone, Serialize)]
pub struct GraphNode {
    pub id: String,
    pub kind: &'static str,
    pub label: String,
    /// Conversations: how many ideas came out of it.
    /// Ideas: how many conversations it appears in — an idea you keep returning
    /// to earns a bigger dot. Main ideas: how many ideas sparked it, and one.
    pub weight: i64,
    pub session_id: Option<i64>,
    pub idea_id: Option<i64>,
    /// Whether this node is the answer to a note. Retained in the node shape;
    /// the app no longer draws answers, so it is always null.
    pub answer_id: Option<i64>,
    /// Bridges only: the two ideas whose contradiction it settled. It sits
    /// between them and belongs to no conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub between: Option<(i64, i64)>,
    /// The idea's tag. Empty for conversations.
    pub tag: String,
    /// The model's rating of an idea, 0..1. Null for a conversation, a bridge
    /// and an idea not yet rated.
    pub quality: Option<f64>,
    /// When a conversation happened. Empty for ideas.
    pub date: String,
    /// Ideas only: true when more than one conversation supports it. These are
    /// the nodes that actually connect the map together.
    pub shared: bool,
    /// Rewritten in the last few minutes. The map marks these so a claim that
    /// changed while you were away does not change silently.
    pub just_revised: bool,
    /// Conversations only: brought in from outside — a pasted transcript, a
    /// Claude log, a note, a document read back — rather than lived here.
    pub imported: bool,
    /// Conversations only: the note this is the log of, when the "conversation"
    /// is a note's source session. Its menu then opens the note instead of
    /// offering to file or delete what is not a conversation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GraphEdge {
    /// The `relations` row this came from, where there is one. Structural
    /// edges — a conversation to its ideas, a subject chain — are computed
    /// rather than stored, so they have none, and nothing can be done to them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    pub source: String,
    pub target: String,
    /// `from` (conversation → idea), `related`, `contradicts`, `walkback`,
    /// `tag`, `bridges`, or `holds` (an idea → the main idea it sparked).
    pub kind: String,
    pub weight: f32,
    /// Why these two relate, where reconciliation said so. Absent on the
    /// structural edges, and on links drawn from similarity alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Graph {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

/// Title, claim and quotes for a set of ideas, batched.
pub type IdeaMaterials = std::collections::HashMap<i64, (String, String, Vec<String>)>;

/// The pair an accepted review item hands to the caller to apply.
pub type AcceptedReview = (i64, i64, String, Option<String>);

/// The honesty metric, as shown in Diagnostics.
#[derive(Debug, Clone, Serialize, Default)]
pub struct Diagnostics {
    pub ideas: i64,
    pub rejected: i64,
    pub drop_rate: f32,
    /// Ideas found only via the normalized fallback rather than an exact match.
    /// Still real spans, but worth watching: a rising share means the model is
    /// paraphrasing quotes rather than copying them.
    pub normalized: i64,
    pub sessions_extracted: i64,
    pub sessions_pending: i64,
    /// Rejections grouped by reason — `NotFound` climbing means invention,
    /// `AttributedToAssistant` climbing means the prompt is losing track of who
    /// said what. Different problems, different fixes.
    pub by_reason: Vec<(String, i64)>,
}

/// Binned definitions are listed under ids at and below minus this, clear of
/// the deleted messages' negative ids.
const DEFINITION_BIN_OFFSET: i64 = 1_000_000_000_000;

/// Deleted for good: the text goes, the row and term stay so a re-read does
/// not find the same definition again.
const PURGE_DEFINITION: &str =
    "UPDATE definitions SET archived = 2, binned_at = NULL, definition = '' WHERE id = ?1";

/// The definition a bin id stands for, if it stands for one.
fn binned_definition(trash_id: i64) -> Option<i64> {
    (trash_id <= -DEFINITION_BIN_OFFSET).then(|| -trash_id - DEFINITION_BIN_OFFSET)
}

/// What a word means to the person, with the words that show it.
///
/// Either something they said in a conversation (`origin` is `said`, and
/// `session_id` names it), or a term they accepted from a suggestion made out of
/// their notes (`coined`: `session_id` is 0, `session_title` is empty,
/// `started_at` is when it was accepted, and `note_ids` are the notes it was
/// drawn from).
#[derive(Debug, Clone, Serialize)]
pub struct Definition {
    pub id: i64,
    pub term: String,
    pub definition: String,
    pub quote: String,
    pub session_id: i64,
    pub started_at: String,
    pub session_title: String,
    pub origin: String,
    pub note_ids: Vec<i64>,
}

/// An archived transcript, pre-split around one highlighted quote.
///
/// The split is done here rather than in the UI on purpose. Rust offsets count
/// UTF-8 bytes; JavaScript strings are indexed in UTF-16 code units. Handing
/// raw offsets across that boundary works perfectly until someone types an
/// emoji or an accent, then silently highlights the wrong text — the exact
/// class of failure the verifier exists to prevent. Slicing on this side means
/// the boundary only ever carries whole strings.
#[derive(Debug, Clone, Serialize)]
pub struct SourceView {
    pub session_id: i64,
    pub started_at: String,
    pub before: String,
    pub highlight: String,
    pub after: String,
    /// The note this session is the log of, when the quote was read from a note:
    /// the sheet then offers to open it.
    pub note_id: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct StoredTurn {
    pub id: i64,
    pub ord: i64,
    pub role: String,
    pub text: String,
    pub start_byte: i64,
    pub end_byte: i64,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        // Foreign keys are off by default in SQLite; without this the ON DELETE
        // CASCADE rules in the schema are silently decorative.
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // Speed pragmas. All are harmless on an in-memory database (they are
        // simply ignored there), and NORMAL is crash-safe under WAL.
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.pragma_update(None, "cache_size", -65536)?;
        conn.pragma_update(None, "mmap_size", 268_435_456_i64)?;
        conn.set_prepared_statement_cache_capacity(64);
        conn.execute_batch(schema::SCHEMA)?;
        schema::migrate(&conn)?;
        conn.pragma_update(None, "user_version", schema::VERSION)?;
        // Refresh planner statistics for the (possibly just-added) indexes.
        let _ = conn.execute_batch("PRAGMA optimize");
        Ok(Self { conn })
    }

    /// Archive a finished session.
    ///
    /// The transcript and its turn offsets are written in one transaction, so a
    /// crash can never leave turns pointing into a transcript that was never
    /// stored. If `md_dir` is given, a markdown copy is written too — the
    /// database is for the app, the markdown is for the user.
    pub fn archive_session(
        &mut self,
        rendered: &Rendered,
        model: &str,
        started_at: DateTime<Utc>,
        md_dir: Option<&Path>,
    ) -> Result<i64> {
        self.archive_session_with(rendered, model, started_at, md_dir, &Default::default())
    }

    /// As [`Self::archive_session`], recording the AI settings it ran under.
    pub fn archive_session_with(
        &mut self,
        rendered: &Rendered,
        model: &str,
        started_at: DateTime<Utc>,
        md_dir: Option<&Path>,
        ai_profile: &std::collections::BTreeMap<String, String>,
    ) -> Result<i64> {
        let ended_at = Utc::now();

        // Written before the transaction so a failing disk doesn't leave a
        // committed session pointing at a file that isn't there.
        let md_path = match md_dir {
            Some(dir) => Some(write_markdown(dir, rendered, model, started_at, ended_at)?),
            None => None,
        };

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO sessions
               (uid, started_at, ended_at, md_path, transcript, model, extract_state, ai_profile)
             VALUES (lower(hex(randomblob(16))), ?1, ?2, ?3, ?4, ?5, 'pending', ?6)",
            params![
                started_at.to_rfc3339(),
                ended_at.to_rfc3339(),
                md_path.as_ref().map(|p| p.to_string_lossy().to_string()),
                rendered.text,
                model,
                (!ai_profile.is_empty()).then(|| serde_json::to_string(ai_profile).ok()).flatten(),
            ],
        )?;
        let session_id = tx.last_insert_rowid();

        {
            let mut stmt = tx.prepare(
                "INSERT INTO turns (session_id, ord, role, text, start_byte, end_byte)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for span in &rendered.spans {
                let role = match span.role {
                    Role::User => "user",
                    Role::Assistant => "assistant",
                };
                stmt.execute(params![
                    session_id,
                    span.ord as i64,
                    role,
                    &rendered.text[span.start..span.end],
                    span.start as i64,
                    span.end as i64,
                ])?;
            }
        }

        tx.commit()?;
        Ok(session_id)
    }

    /// Replace an archived conversation with a longer version of itself.
    ///
    /// Used when a conversation is picked back up: the transcript grows at the
    /// end and nothing before the join moves, so every byte offset already
    /// recorded in `evidence` still points at the same words. That is the whole
    /// reason continuing is safe and editing a past turn would not be.
    ///
    /// The turns are rewritten and the session goes back in the queue. Existing
    /// ideas are left alone — reconciliation will meet them again on the way
    /// through and attach, rewrite, or leave them as it sees fit.
    pub fn extend_session(
        &mut self,
        session_id: i64,
        rendered: &Rendered,
        model: &str,
        md_dir: Option<&Path>,
    ) -> Result<()> {
        let started_at: String = self.conn.query_row(
            "SELECT started_at FROM sessions WHERE id = ?1",
            [session_id],
            |r| r.get(0),
        )?;
        let started = DateTime::parse_from_rfc3339(&started_at)
            .map(|d| d.with_timezone(&Utc))
            .unwrap_or_else(|_| Utc::now());
        let ended_at = Utc::now();

        let md_path = match md_dir {
            Some(dir) => Some(write_markdown(dir, rendered, model, started, ended_at)?),
            None => None,
        };

        let before = self.turns(session_id)?;
        let tx = self.conn.transaction()?;
        write_extension(
            &tx,
            session_id,
            rendered,
            &before,
            md_path.as_ref().map(|p| p.to_string_lossy().to_string()),
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Conversations, optionally only those in one folder.
    ///
    /// `None` means every folder. A folder exists to keep one line of thinking
    /// apart from another, so when one is chosen everything derived from a
    /// conversation outside it is out of view as well — otherwise the folders
    /// are labels rather than separations.
    ///
    /// The person's conversations only. A note's source session is the hidden
    /// log of what was mapped of it and is never one of these; the few lists that
    /// do need it (the queue, and the places that name where an idea came from)
    /// ask with [`Self::list_sessions_of`].
    pub fn list_sessions(&self, limit: i64, folder: Option<i64>) -> Result<Vec<SessionSummary>> {
        self.list_sessions_of(limit, folder, Kinds::Chats)
    }

    /// [`Self::list_sessions`] for the kind of session named.
    pub fn list_sessions_of(
        &self,
        limit: i64,
        folder: Option<i64>,
        kinds: Kinds,
    ) -> Result<Vec<SessionSummary>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.id, s.started_at, s.ended_at, s.md_path, s.model, s.extract_state,
                    (SELECT COUNT(*) FROM turns t WHERE t.session_id = s.id),
                    (SELECT COUNT(DISTINCT e.idea_id) FROM evidence e JOIN ideas i ON i.id = e.idea_id
                     WHERE e.session_id = s.id AND i.archived = 0),
                    COALESCE((SELECT t.text FROM turns t
                              WHERE t.session_id = s.id AND t.role = 'user'
                              ORDER BY t.ord LIMIT 1), ''),
                    s.title, s.archived, s.folder_id, s.digested_turns,
                    (SELECT COALESCE(SUM(LENGTH(t.text)), 0) FROM turns t WHERE t.session_id = s.id),
                    s.category, s.subtags, s.uid, s.last_opened_at, s.reread_queued,
                    m.modes, s.kind,
                    (SELECT nm.note_id FROM note_maps nm WHERE nm.session_id = s.id)
             FROM sessions s
             LEFT JOIN (SELECT session_id, GROUP_CONCAT(mode) AS modes
                        FROM session_modes GROUP BY session_id) m ON m.session_id = s.id
             WHERE (?2 IS NULL OR s.folder_id = ?2) AND (?3 IS NULL OR s.kind = ?3)
             ORDER BY s.started_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit, folder, kinds.bound()], |r| {
            Ok(SessionSummary {
                id: r.get(0)?,
                started_at: r.get(1)?,
                ended_at: r.get(2)?,
                md_path: r.get(3)?,
                model: r.get(4)?,
                extract_state: r.get(5)?,
                turn_count: r.get(6)?,
                idea_count: r.get(7)?,
                tags: Vec::new(),
                opening: r.get(8)?,
                title: r.get(9)?,
                archived: r.get::<_, i64>(10)? != 0,
                folder_id: r.get(11)?,
                digested_turns: r.get(12)?,
                text_chars: r.get(13)?,
                category: r.get(14)?,
                subtags: r
                    .get::<_, String>(15)?
                    .split(',')
                    .map(|t| t.trim().to_string())
                    .filter(|t| !t.is_empty())
                    .collect(),
                uid: r.get(16)?,
                last_opened_at: r.get(17)?,
                reread_queued: r.get::<_, i64>(18)? != 0,
                modes: note_conversations::modes_from_concat(r.get(19)?),
                kind: r.get(20)?,
                note_id: r.get(21)?,
            })
        })?;

        let mut summaries: Vec<SessionSummary> = rows.collect::<rusqlite::Result<_>>()?;

        // One query for the returned sessions' idea tags rather than one per
        // session — and scoped to those sessions, so a limited page does not
        // scan the tags of the whole table. Most-common first: a conversation
        // is mostly about the tag most of its ideas carry.
        let mut by_session: std::collections::HashMap<i64, Vec<String>> = Default::default();
        if !summaries.is_empty() {
            let placeholders =
                std::iter::repeat("?").take(summaries.len()).collect::<Vec<_>>().join(",");
            let mut tag_stmt = self.conn.prepare(&format!(
                "SELECT e.session_id, i.tag, COUNT(*) AS n
                 FROM evidence e JOIN ideas i ON i.id = e.idea_id
                 WHERE i.tag <> '' AND e.session_id IN ({placeholders})
                 GROUP BY e.session_id, i.tag
                 ORDER BY n DESC, i.tag"
            ))?;
            let ids = summaries.iter().map(|s| s.id);
            for row in tag_stmt.query_map(rusqlite::params_from_iter(ids), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })? {
                let (id, tag) = row?;
                by_session.entry(id).or_default().push(tag);
            }
        }
        for s in &mut summaries {
            s.tags = by_session.remove(&s.id).unwrap_or_default();
        }

        Ok(summaries)
    }

    /// Remember that a conversation was picked back up, so the recent list can
    /// be read from the conversations themselves.
    pub fn touch_session_opened(&self, session_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET last_opened_at = strftime('%Y-%m-%dT%H:%M:%fZ','now') WHERE id = ?1",
            [session_id],
        )?;
        Ok(())
    }

    /// Whether this exact transcript is already stored, so a re-dropped export
    /// does not file every conversation twice.
    pub fn has_transcript(&self, text: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM sessions WHERE transcript = ?1 AND kind = 'chat' LIMIT 1",
                [text],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn transcript(&self, session_id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT transcript FROM sessions WHERE id = ?1", [session_id], |r| r.get(0))
            .optional()?)
    }

    pub fn turns(&self, session_id: i64) -> Result<Vec<StoredTurn>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, ord, role, text, start_byte, end_byte
             FROM turns WHERE session_id = ?1 ORDER BY ord",
        )?;
        let rows = stmt.query_map([session_id], |r| {
            Ok(StoredTurn {
                id: r.get(0)?,
                ord: r.get(1)?,
                role: r.get(2)?,
                text: r.get(3)?,
                start_byte: r.get(4)?,
                end_byte: r.get(5)?,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Note sessions waiting to be read: what the map has been asked to take in
    /// and has not yet.
    ///
    /// Only a note's source session is ever queued. A conversation the person had
    /// reaches the map through the note it became, so it is never read on its own
    /// and never waits here, whatever state it was left in (one that was `pending`
    /// before notes were mapped simply stays filed).
    ///
    /// Extraction can be interrupted by a crash or a quit, so it is driven off
    /// this queue rather than fired once and hoped for. Oldest first — except
    /// that anything which already failed goes last, so one note a model keeps
    /// choking on is not the first thing every digest spends its time on while
    /// the rest wait behind it.
    pub fn pending_extraction(&self) -> Result<Vec<i64>> {
        self.pending_extraction_in(None)
    }

    /// [`Self::pending_extraction`] for one folder, or every folder.
    pub fn pending_extraction_in(&self, folder: Option<i64>) -> Result<Vec<i64>> {
        // Never-read notes first, then the ones queued for a re-read; failures
        // ahead of both. A re-read is real work in the queue but not an unread
        // note, which is why it has its own flag.
        let mut stmt = self.conn.prepare(
            "SELECT id FROM sessions
              WHERE kind = 'note'
                AND (extract_state IN ('pending','extracting') OR reread_queued = 1)
                AND archived = 0
                AND (?1 IS NULL OR folder_id = ?1)
              ORDER BY COALESCE(extract_error, '') <> '', reread_queued, id",
        )?;
        let rows = stmt.query_map([folder], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Queue every already-read note in a folder for a full re-read.
    ///
    /// Only the flag: nothing is cleared and nothing starts. A note that has
    /// never been read, or is being read right now, is already in the queue and
    /// is left alone. Returns how many were newly queued. Conversations are not
    /// queued (see [`Self::pending_extraction`]).
    pub fn queue_reread(&self, folder: Option<i64>) -> Result<usize> {
        let n = self.conn.execute(
            "UPDATE sessions SET reread_queued = 1
              WHERE kind = 'note' AND archived = 0 AND reread_queued = 0
                AND extract_state NOT IN ('pending','extracting')
                AND (?1 IS NULL OR folder_id = ?1)",
            [folder],
        )?;
        Ok(n)
    }

    /// Queue one already-read note for a full re-read. The same rules as
    /// `queue_reread`, for a single note's source session.
    pub fn queue_reread_one(&self, session_id: i64) -> Result<bool> {
        let n = self.conn.execute(
            "UPDATE sessions SET reread_queued = 1
              WHERE id = ?1 AND kind = 'note' AND archived = 0 AND reread_queued = 0
                AND extract_state NOT IN ('pending','extracting')",
            [session_id],
        )?;
        Ok(n > 0)
    }

    /// What kind of session this is (`chat` or `note`), or `None` if it is gone.
    pub fn session_kind(&self, session_id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT kind FROM sessions WHERE id = ?1", [session_id], |r| r.get(0))
            .optional()?)
    }

    /// Whether this conversation is waiting to be read again.
    pub fn is_reread_queued(&self, session_id: i64) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT reread_queued FROM sessions WHERE id = ?1", [session_id], |r| {
                r.get::<_, i64>(0)
            })
            .optional()?
            .unwrap_or(0)
            != 0)
    }

    pub fn set_reread_queued(&self, session_id: i64, on: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET reread_queued = ?2 WHERE id = ?1",
            params![session_id, on as i64],
        )?;
        Ok(())
    }

    /// Turns in the shape the verifier expects.
    pub fn verify_turns(&self, session_id: i64) -> Result<Vec<Turn>> {
        Ok(self
            .turns(session_id)?
            .into_iter()
            .map(|t| Turn {
                id: t.id,
                role: if t.role == "user" { Role::User } else { Role::Assistant },
                text: t.text,
            })
            .collect())
    }

    /// Persist one session's extraction.
    ///
    /// Ideas are inserted as new here. Milestone 5 puts reconciliation in front
    /// of this, at which point most extracted ideas will attach evidence to an
    /// existing bubble instead of creating one.
    ///
    /// Rejected ideas are stored too, not discarded — the drop rate can only be
    /// honest if the failures are kept.
    pub fn save_extraction(
        &mut self,
        session_id: i64,
        extraction: &Extraction,
        provider: &str,
        model: &str,
    ) -> Result<Vec<i64>> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;
        let mut ids = Vec::new();

        for v in &extraction.ideas {
            tx.execute(
                "INSERT INTO ideas (claim, revision, created_at, updated_at) VALUES (?1, 0, ?2, ?2)",
                params![v.raw.claim, now],
            )?;
            let idea_id = tx.last_insert_rowid();
            ids.push(idea_id);

            tx.execute(
                "INSERT INTO evidence
                   (idea_id, session_id, turn_id, quote, start_byte, end_byte,
                    ambiguous, normalized, provider, model, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    idea_id,
                    session_id,
                    v.located.turn_id,
                    v.located.matched_text,
                    v.located.start_byte as i64,
                    v.located.end_byte as i64,
                    v.located.ambiguous as i64,
                    v.located.normalized_match as i64,
                    provider,
                    model,
                    now,
                ],
            )?;
        }

        for r in &extraction.rejected {
            let reason = match r.reason {
                Rejection::NotFound => "not_found",
                Rejection::AttributedToAssistant => "attributed_to_assistant",
                Rejection::EmptyQuote => "empty_quote",
            };
            tx.execute(
                "INSERT INTO rejected_ideas (session_id, claim, quote, reason, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![session_id, r.raw.claim, r.raw.quote, reason, now],
            )?;
        }

        tx.execute(
            "UPDATE sessions SET extract_state = 'done', extract_error = NULL WHERE id = ?1",
            [session_id],
        )?;
        tx.commit()?;
        Ok(ids)
    }

    /// Titles and claims of what has already been thought, newest first.
    ///
    /// Scoped to a folder, because a folder is a separate line of thinking and
    /// crossing them is exactly what folders exist to prevent. Titled ideas
    /// only — an untitled one would be handed over as an empty bullet. The
    /// claim travels beside the title so the chat can read what the idea
    /// actually says, not just its name.
    pub fn recall_ideas(
        &self,
        folder: Option<i64>,
        limit: usize,
    ) -> Result<Vec<(i64, String, String)>> {
        let sql = match folder {
            Some(_) => {
                "SELECT DISTINCT i.id, i.title, i.claim FROM ideas i
                   JOIN evidence e ON e.idea_id = i.id
                   JOIN sessions s ON s.id = e.session_id
                  WHERE i.title <> '' AND i.archived = 0 AND COALESCE(s.folder_id, 1) = ?1
                  ORDER BY i.updated_at DESC LIMIT ?2"
            }
            // Recall is "ideas from earlier conversations", so a main idea,
            // which no conversation said, is never in it. The folder form
            // above leaves them out by joining evidence; this one has to say so.
            None => {
                "SELECT id, title, claim FROM ideas
                  WHERE title <> '' AND archived = 0 AND kind = 'extracted' AND ?1 IS NULL
                  ORDER BY updated_at DESC LIMIT ?2"
            }
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt
            .query_map(params![folder, limit as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn ideas(&self, folder: Option<i64>) -> Result<Vec<StoredIdea>> {
        let mut stmt = self
            .conn
            // Archiving a conversation archives what came out of it. An idea
            // still supported by a conversation that is not archived stays,
            // since it is that other conversation's idea too. A main idea has
            // no conversation: it is listed where it is filed.
            .prepare(
                "SELECT i.id, i.claim, i.title, i.tag, i.kind, i.made_by, i.quality, i.quality_why
                 FROM ideas i
                 WHERE i.archived = 0 AND (
                   (i.kind = 'extracted' AND EXISTS (
                     SELECT 1 FROM evidence e JOIN sessions s ON s.id = e.session_id
                     WHERE e.idea_id = i.id AND s.archived = 0
                       AND (?1 IS NULL OR s.folder_id = ?1)
                   ))
                   OR (i.kind = 'main' AND (?1 IS NULL OR i.folder_id = ?1))
                 )
                 ORDER BY i.updated_at DESC, i.id DESC",
            )?;
        type Head = (i64, String, String, String, String, String, Option<f64>, String);
        let rows: Vec<Head> = stmt
            .query_map([folder], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;

        // Prepared once and reused; preparing the same SQL per idea was the
        // bulk of this call's cost on the Ideas tab. Scoped to the folder like
        // the ideas above — an idea said in one folder and returned to in
        // another still carries only the quotes from the folder being shown,
        // so it cannot be filed under a conversation that is not on the page.
        let mut ev = self.conn.prepare_cached(
            "SELECT e.id, e.session_id, e.turn_id, e.quote, e.start_byte, e.end_byte,
                    e.normalized, e.ambiguous
             FROM evidence e JOIN sessions s ON s.id = e.session_id
             WHERE e.idea_id = ?1 AND (?2 IS NULL OR s.folder_id = ?2)
             ORDER BY e.created_at",
        )?;

        // Addenda for all of them in one query rather than one per idea.
        let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
        let mut addenda = self.addenda_for_ideas(&ids)?;
        let (mut parents, mut children) = self.idea_family()?;

        let mut out = Vec::with_capacity(rows.len());
        for (id, claim, title, tag, kind, made_by, quality, quality_why) in rows {
            // A main idea has no quotes to look up.
            let evidence = if kind == "main" {
                Vec::new()
            } else {
                ev.query_map(params![id, folder], |r| {
                    Ok(StoredEvidence {
                        id: r.get(0)?,
                        session_id: r.get(1)?,
                        turn_id: r.get(2)?,
                        quote: r.get(3)?,
                        start_byte: r.get(4)?,
                        end_byte: r.get(5)?,
                        normalized: r.get::<_, i64>(6)? != 0,
                        ambiguous: r.get::<_, i64>(7)? != 0,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
            };

            out.push(StoredIdea {
                id,
                title: if title.is_empty() { claim.clone() } else { title },
                claim,
                tag,
                kind,
                made_by,
                parents: parents.remove(&id).unwrap_or_default(),
                children: children.remove(&id).unwrap_or_default(),
                quality,
                quality_why,
                evidence,
                addenda: addenda.remove(&id).unwrap_or_default(),
            });
        }
        Ok(out)
    }

    /// Ideas that no longer stand on anything. Kept and listed, never deleted.
    ///
    /// Two ways to end up here: a re-read left the idea with no evidence, or a
    /// restore brought an idea back whose quotes could not. Both are the same
    /// thing — a claim nothing in the record supports — and both are shown
    /// rather than quietly disappearing.
    pub fn archived_ideas(&self) -> Result<Vec<ArchivedIdea>> {
        let mut stmt = self.conn.prepare_cached(
            // A main idea has no evidence by design, so "no evidence" says
            // nothing about it: only being set aside lists it here.
            "SELECT id, title, claim, tag FROM ideas
              WHERE merged_into IS NULL
                AND (archived = 1
                  OR (kind = 'extracted'
                      AND NOT EXISTS (SELECT 1 FROM evidence e WHERE e.idea_id = ideas.id)))
              ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let title: String = r.get(1)?;
            let claim: String = r.get(2)?;
            Ok(ArchivedIdea {
                id: r.get(0)?,
                title: if title.trim().is_empty() { claim.clone() } else { title },
                claim,
                tag: r.get(3)?,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    pub fn diagnostics(&self) -> Result<Diagnostics> {
        // One round trip rather than five: this runs on every progress emit.
        let (ideas, rejected, normalized, done, pending) = self.conn.query_row(
            "SELECT
               -- Read ideas only: the drop rate below is about what extraction
               -- kept against what it dropped, and a main idea is neither.
               (SELECT COUNT(*) FROM ideas WHERE archived = 0 AND kind = 'extracted'),
               (SELECT COUNT(*) FROM rejected_ideas WHERE archived = 0),
               (SELECT COUNT(*) FROM evidence WHERE normalized = 1),
               (SELECT COUNT(*) FROM sessions WHERE extract_state = 'done'),
               -- Only notes wait to be read: a conversation is read through
               -- the note it became, and is never in this count.
               (SELECT COUNT(*) FROM sessions
                  WHERE kind = 'note' AND extract_state IN ('pending','extracting')
                    AND archived = 0)",
            [],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                ))
            },
        )?;

        let mut stmt = self.conn.prepare(
            "SELECT reason, COUNT(*) FROM rejected_ideas
              WHERE archived = 0 GROUP BY reason ORDER BY 2 DESC",
        )?;
        let by_reason = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let total = ideas + rejected;
        Ok(Diagnostics {
            ideas,
            rejected,
            drop_rate: if total == 0 { 0.0 } else { rejected as f32 / total as f32 },
            normalized,
            sessions_extracted: done,
            sessions_pending: pending,
            by_reason,
        })
    }

    /// The archived transcript, split around one piece of evidence.
    ///
    /// Verifies as it goes: the text at those offsets must still equal the quote
    /// that was stored. If it doesn't, something has drifted, and the honest
    /// response is an error rather than confidently highlighting the wrong
    /// sentence.
    pub fn source_view(&self, evidence_id: i64) -> Result<SourceView> {
        let (session_id, turn_id, quote, start, end): (i64, i64, String, i64, i64) =
            self.conn.query_row(
                "SELECT session_id, turn_id, quote, start_byte, end_byte
                 FROM evidence WHERE id = ?1",
                [evidence_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;

        let (transcript, started_at): (String, String) = self.conn.query_row(
            "SELECT transcript, started_at FROM sessions WHERE id = ?1",
            [session_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;

        // Offsets on `evidence` are relative to the turn; `turns` locates the
        // turn within the transcript. Combining them is the only correct way to
        // get an absolute position.
        let turn_start: i64 =
            self.conn
                .query_row("SELECT start_byte FROM turns WHERE id = ?1", [turn_id], |r| r.get(0))?;

        let (abs_start, abs_end) = ((turn_start + start) as usize, (turn_start + end) as usize);

        let valid = abs_end <= transcript.len()
            && transcript.is_char_boundary(abs_start)
            && transcript.is_char_boundary(abs_end)
            && transcript[abs_start..abs_end] == quote;

        if !valid {
            return Err(StoreError::Provenance {
                evidence_id,
                quote,
                found: transcript
                    .get(abs_start..abs_end)
                    .map(str::to_string)
                    .unwrap_or_else(|| "<out of range>".into()),
            });
        }

        Ok(SourceView {
            session_id,
            started_at,
            before: transcript[..abs_start].to_string(),
            highlight: transcript[abs_start..abs_end].to_string(),
            after: transcript[abs_end..].to_string(),
            note_id: self.note_of_session(session_id)?,
        })
    }

    /// A conversation with every extracted span marked in place.
    pub fn conversation_view(&self, session_id: i64) -> Result<ConversationView> {
        let (started_at, title, model, profile): (String, String, String, Option<String>) =
            self.conn.query_row(
                "SELECT started_at, COALESCE(title, ''), model, ai_profile
                 FROM sessions WHERE id = ?1",
                [session_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
        let ai_profile =
            profile.as_deref().and_then(|j| serde_json::from_str(j).ok()).unwrap_or_default();

        // Offsets on `evidence` are relative to the turn, which is exactly the
        // frame needed here.
        let mut stmt = self.conn.prepare_cached(
            "SELECT e.turn_id, e.idea_id, i.claim, i.title, e.reasoning, e.start_byte, e.end_byte, i.tag
             FROM evidence e JOIN ideas i ON i.id = e.idea_id
             WHERE e.session_id = ?1
             ORDER BY e.turn_id, e.start_byte",
        )?;
        let spans: Vec<Span> = stmt
            .query_map([session_id], |r| {
                Ok(Span {
                    turn_id: r.get(0)?,
                    idea_id: r.get(1)?,
                    claim: r.get(2)?,
                    title: r.get(3)?,
                    reasoning: r.get(4)?,
                    start: r.get::<_, i64>(5)? as usize,
                    end: r.get::<_, i64>(6)? as usize,
                    tag: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;

        // Paragraph breaks and reply digests are each read in one batched
        // query rather than two per turn: opening an archived conversation
        // otherwise runs 2·N queries.
        let all_turns = self.turns(session_id)?;
        let turn_ids: Vec<i64> = all_turns.iter().map(|t| t.id).collect();
        let mut paragraph_map: std::collections::HashMap<i64, Vec<usize>> =
            std::collections::HashMap::new();
        let mut digest_map: std::collections::HashMap<i64, String> =
            std::collections::HashMap::new();
        if !turn_ids.is_empty() {
            let placeholders =
                std::iter::repeat("?").take(turn_ids.len()).collect::<Vec<_>>().join(",");
            let mut para_stmt = self.conn.prepare(&format!(
                "SELECT turn_id, offsets FROM turn_paragraphs WHERE turn_id IN ({placeholders})"
            ))?;
            let rows = para_stmt.query_map(rusqlite::params_from_iter(turn_ids.iter()), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, raw) = row?;
                paragraph_map
                    .insert(id, serde_json::from_str::<Vec<usize>>(&raw).unwrap_or_default());
            }

            let mut digest_stmt = self.conn.prepare(&format!(
                "SELECT turn_id, content FROM reply_digests WHERE turn_id IN ({placeholders})"
            ))?;
            let rows = digest_stmt.query_map(rusqlite::params_from_iter(turn_ids.iter()), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (id, content) = row?;
                digest_map.insert(id, content);
            }
        }

        let mut turns = Vec::new();
        for turn in all_turns {
            let text = &turn.text;

            // Two independent sets of positions over the same string: where an
            // idea was taken from, and where a paragraph starts. Both are byte
            // offsets into this exact text, so they merge by sorting.
            let mut kept: Vec<&Span> = Vec::new();
            let mut cursor = 0usize;
            for span in spans.iter().filter(|s| s.turn_id == turn.id) {
                let (start, end) = (span.start, span.end);
                // Skip overlaps and anything that no longer lands on a character
                // boundary. A mangled highlight is worse than none.
                if start < cursor
                    || end > text.len()
                    || start >= end
                    || !text.is_char_boundary(start)
                    || !text.is_char_boundary(end)
                {
                    continue;
                }
                kept.push(span);
                cursor = end;
            }

            let breaks = paragraph_map.remove(&turn.id).unwrap_or_default();

            // Every position where the run has to end: a highlight starting or
            // ending, or a paragraph beginning.
            let mut cuts: Vec<usize> = Vec::with_capacity(kept.len() * 2 + breaks.len() + 2);
            cuts.push(0);
            cuts.push(text.len());
            for span in &kept {
                cuts.push(span.start);
                cuts.push(span.end);
            }
            for at in &breaks {
                // A break inside a quote would cut a highlight in half; the
                // quote is the more important of the two, so it wins.
                let inside = kept.iter().any(|k| *at > k.start && *at < k.end);
                if *at <= text.len() && text.is_char_boundary(*at) && !inside {
                    cuts.push(*at);
                }
            }
            cuts.sort_unstable();
            cuts.dedup();

            let mut segments = Vec::new();
            for pair in cuts.windows(2) {
                let (from, to) = (pair[0], pair[1]);
                if from >= to {
                    continue;
                }
                let span = kept.iter().find(|k| k.start <= from && to <= k.end);
                let paragraph_start = breaks.contains(&from);
                match span {
                    Some(s) => {
                        segments.push(Segment {
                            text: text[from..to].to_string(),
                            idea_id: Some(s.idea_id),
                            claim: Some(s.claim.clone()),
                            title: Some(if s.title.is_empty() {
                                s.claim.clone()
                            } else {
                                s.title.clone()
                            }),
                            reasoning: Some(s.reasoning.clone()),
                            tag: Some(s.tag.clone()),
                            paragraph_start,
                        });
                    }
                    None => segments.push(Segment {
                        text: text[from..to].to_string(),
                        idea_id: None,
                        claim: None,
                        title: None,
                        reasoning: None,
                        tag: None,
                        paragraph_start,
                    }),
                }
            }

            let digest = digest_map.remove(&turn.id);
            turns.push(ViewTurn { id: turn.id, role: turn.role, segments, digest });
        }

        // Contradictions and walk-backs that touch an idea this conversation
        // produced. One row per relation; the side with evidence here is named
        // first, with the lower id when both sides are here. Unsettled before
        // settled, so an open tension reads above one already dealt with.
        let mut clash = self.conn.prepare_cached(
            "SELECT r.id, r.idea_a, r.idea_b, r.kind, r.reasoning, r.resolved_at, r.resolution,
                    ia.claim, ia.title, ib.claim, ib.title,
                    EXISTS(SELECT 1 FROM evidence e
                           WHERE e.idea_id = r.idea_a AND e.session_id = ?1),
                    EXISTS(SELECT 1 FROM evidence e
                           WHERE e.idea_id = r.idea_b AND e.session_id = ?1)
             FROM relations r
             JOIN ideas ia ON ia.id = r.idea_a
             JOIN ideas ib ON ib.id = r.idea_b
             WHERE (r.kind = 'contradicts'
                    OR (r.kind = 'related' AND r.reasoning LIKE 'Walk-back: %'))
               AND ia.archived = 0 AND ia.merged_into IS NULL
               AND ib.archived = 0 AND ib.merged_into IS NULL
               AND (EXISTS(SELECT 1 FROM evidence e
                           WHERE e.idea_id = r.idea_a AND e.session_id = ?1)
                    OR EXISTS(SELECT 1 FROM evidence e
                               WHERE e.idea_id = r.idea_b AND e.session_id = ?1))
             ORDER BY r.resolved_at IS NOT NULL, r.created_at",
        )?;
        let clashes = clash
            .query_map([session_id], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, String>(10)?,
                    r.get::<_, i64>(11)? != 0,
                    r.get::<_, i64>(12)? != 0,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut contradictions = Vec::new();
        let mut walkbacks = Vec::new();
        for (
            relation_id,
            kind,
            reasoning,
            resolved_at,
            resolution,
            a,
            a_claim,
            a_title,
            b,
            b_claim,
            b_title,
            a_here,
            b_here,
        ) in clashes
        {
            let (idea_id, idea_claim, idea_title, other_id, other_claim, other_title) =
                if b_here && (!a_here || b < a) {
                    (b, b_claim, b_title, a, a_claim, a_title)
                } else {
                    (a, a_claim, a_title, b, b_claim, b_title)
                };
            let entry = SessionClash {
                relation_id,
                idea_id,
                idea_claim: idea_claim.clone(),
                idea_title: if idea_title.is_empty() { idea_claim } else { idea_title },
                other_id,
                other_claim: other_claim.clone(),
                other_title: if other_title.is_empty() { other_claim } else { other_title },
                reasoning: if kind == "related" {
                    reasoning.map(|why| why.strip_prefix(WALKBACK_MARK).unwrap_or(&why).to_string())
                } else {
                    reasoning
                },
                resolved: resolved_at.is_some(),
                resolution,
            };
            if kind == "related" {
                walkbacks.push(entry);
            } else {
                contradictions.push(entry);
            }
        }

        Ok(ConversationView {
            session_id,
            started_at,
            title,
            model,
            turns,
            contradictions,
            walkbacks,
            ai_profile,
            modes: self.session_modes(session_id)?,
            kind: self.session_kind(session_id)?.unwrap_or_else(|| "chat".into()),
            note_id: self.note_of_session(session_id)?,
        })
    }

    /// One idea, with everything that supports it and how it has changed.
    pub fn idea_view(&self, idea_id: i64) -> Result<IdeaView> {
        let (claim, title, revision): (String, String, i64) = self.conn.query_row(
            "SELECT claim, title, revision FROM ideas WHERE id = ?1",
            [idea_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let title = if title.is_empty() { claim.clone() } else { title };

        // The turn's own text comes along so the quote can be shown with what
        // surrounded it. `evidence` offsets are relative to `turns.text`,
        // which is exactly the frame needed.
        let mut ev = self.conn.prepare_cached(
            "SELECT e.id, e.session_id, e.turn_id, s.started_at, e.quote, e.reasoning,
                    e.normalized, t.text, e.start_byte, e.end_byte, COALESCE(s.title, '')
             FROM evidence e
             JOIN sessions s ON s.id = e.session_id
             JOIN turns t ON t.id = e.turn_id
             WHERE e.idea_id = ?1 ORDER BY s.started_at",
        )?;
        let evidence = ev
            .query_map([idea_id], |r| {
                let turn_text: String = r.get(7)?;
                let (start, end) = (r.get::<_, i64>(8)? as usize, r.get::<_, i64>(9)? as usize);
                let (before, after) = context_around(&turn_text, start, end);
                Ok(IdeaEvidence {
                    id: r.get(0)?,
                    session_id: r.get(1)?,
                    turn_id: r.get(2)?,
                    started_at: r.get(3)?,
                    quote: r.get(4)?,
                    reasoning: r.get(5)?,
                    normalized: r.get::<_, i64>(6)? != 0,
                    session_title: r.get(10)?,
                    before,
                    after,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut rev = self.conn.prepare_cached(
            "SELECT id, prev_claim, new_claim, confidence, created_at, reverted_at
             FROM idea_revisions WHERE idea_id = ?1 ORDER BY created_at DESC",
        )?;
        let revisions = rev
            .query_map([idea_id], |r| {
                Ok(IdeaRevision {
                    id: r.get(0)?,
                    prev_claim: r.get(1)?,
                    new_claim: r.get(2)?,
                    confidence: r.get(3)?,
                    created_at: r.get(4)?,
                    reverted_at: r.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        // Either side of the pair may be this idea: `relations` stores the
        // pair once, ordered by id, so which column holds which is an accident
        // of when they were coined. Settled ones come too — deciding a tension
        // was only apparent is a decision about it, and being unable to take
        // it back made settling a permanent act over something the person
        // might simply have been wrong about that day.
        let mut con = self.conn.prepare_cached(
            "SELECT r.id, i.id, i.claim, i.title, r.reasoning, r.resolved_at, r.resolution
             FROM relations r
             JOIN ideas i ON i.id = CASE WHEN r.idea_a = ?1 THEN r.idea_b ELSE r.idea_a END
             WHERE r.kind = 'contradicts'
               AND (r.idea_a = ?1 OR r.idea_b = ?1)
             ORDER BY r.resolved_at IS NOT NULL, r.created_at",
        )?;
        let contradictions = con
            .query_map([idea_id], |r| {
                let other_claim: String = r.get(2)?;
                let other_title: String = r.get(3)?;
                Ok(Contradiction {
                    relation_id: r.get(0)?,
                    other_id: r.get(1)?,
                    other_title: if other_title.is_empty() {
                        other_claim.clone()
                    } else {
                        other_title
                    },
                    other_claim,
                    reasoning: r.get(4)?,
                    resolved: r.get::<_, Option<String>>(5)?.is_some(),
                    resolution: r.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        // Walk-backs live as `related` rows whose reason carries the marker.
        // Shown beside the contradictions, with the marker stripped so the
        // person reads the reason and not the plumbing.
        let mut wb = self.conn.prepare_cached(
            "SELECT r.id, i.id, i.claim, i.title, r.reasoning
             FROM relations r
             JOIN ideas i ON i.id = CASE WHEN r.idea_a = ?1 THEN r.idea_b ELSE r.idea_a END
             WHERE r.kind = 'related' AND r.reasoning LIKE 'Walk-back: %'
               AND (r.idea_a = ?1 OR r.idea_b = ?1)
             ORDER BY r.created_at",
        )?;
        let walkbacks = wb
            .query_map([idea_id], |r| {
                let other_claim: String = r.get(2)?;
                let other_title: String = r.get(3)?;
                let reasoning: Option<String> = r.get(4)?;
                Ok(Contradiction {
                    relation_id: r.get(0)?,
                    other_id: r.get(1)?,
                    other_title: if other_title.is_empty() {
                        other_claim.clone()
                    } else {
                        other_title
                    },
                    other_claim,
                    reasoning: reasoning
                        .map(|why| why.strip_prefix(WALKBACK_MARK).unwrap_or(&why).to_string()),
                    resolved: false,
                    resolution: None,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        Ok(IdeaView {
            id: idea_id,
            claim,
            title,
            revision,
            evidence,
            revisions,
            contradictions,
            walkbacks,
            addenda: self.addenda_for(idea_id)?,
        })
    }

    /// Which conversation an idea was first drawn from.
    ///
    /// An idea can be supported from several, so this is the earliest — which
    /// is the one whose transcript already carries it, and therefore the one
    /// worth checking against before packing the idea a second time.
    pub fn idea_session(&self, idea_id: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row(
                "SELECT session_id FROM evidence WHERE idea_id = ?1 ORDER BY id LIMIT 1",
                [idea_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Notes that were read and could not be, with what went wrong.
    ///
    /// The failure is already recorded per session; this is how it gets in
    /// front of anyone. A digest that quietly does nothing is the same picture
    /// as a digest with nowhere to start, and only the error tells them apart.
    pub fn stalled(&self) -> Result<Vec<Stalled>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, COALESCE(title, ''), COALESCE(extract_error, ''), extract_state
             FROM sessions
             WHERE kind = 'note' AND archived = 0
               AND extract_error IS NOT NULL AND extract_error <> ''
             ORDER BY id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Stalled {
                session_id: r.get(0)?,
                title: r.get(1)?,
                error: r.get(2)?,
                state: r.get(3)?,
                retry_in_minutes: None,
                attempts: 0,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// A folder's conversations with the ideas each produced.
    ///
    /// What the Make tab offers to choose from. Ideas hang under the
    /// conversation they were first found in — an idea supported by two
    /// conversations appears under the earlier one rather than twice, because
    /// a list that shows the same thing in two places invites you to pick it
    /// twice and then sends it twice.
    pub fn selectable(&self, folder: Option<i64>) -> Result<Vec<Selectable>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, COALESCE(s.title, ''), s.started_at, i.id, i.title, i.claim, s.extract_state
             FROM sessions s
             LEFT JOIN evidence e ON e.session_id = s.id
             LEFT JOIN ideas i ON i.id = e.idea_id
             -- A note's source session is offered for the ideas read from it
             -- (titled by the note) and not before: an unread one is no
             -- conversation to pick from.
             WHERE s.archived = 0 AND (?1 IS NULL OR s.folder_id = ?1)
               AND (s.kind = 'chat' OR i.id IS NOT NULL)
             ORDER BY s.started_at DESC, s.id DESC, i.id",
        )?;
        let rows = stmt.query_map([folder], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<i64>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;

        let mut out: Vec<Selectable> = Vec::new();
        let mut seen: std::collections::HashSet<i64> = Default::default();
        for row in rows {
            let (id, title, started_at, idea_id, idea_title, claim, extract_state) = row?;
            if out.last().map(|c: &Selectable| c.session_id != id).unwrap_or(true) {
                out.push(Selectable {
                    session_id: id,
                    title,
                    started_at,
                    extract_state,
                    ideas: Vec::new(),
                });
            }
            let Some(idea_id) = idea_id else { continue };
            if !seen.insert(idea_id) {
                continue;
            }
            let label = idea_title.filter(|t| !t.trim().is_empty()).or(claim).unwrap_or_default();
            out.last_mut()
                .expect("just pushed")
                .ideas
                .push(SelectableIdea { idea_id, title: label });
        }
        Ok(out)
    }

    /// One idea's own material, for a context built from ideas rather than
    /// whole conversations.
    pub fn idea_material(&self, idea_id: i64) -> Result<Option<(String, String, Vec<String>)>> {
        let head: Option<(String, String)> = self
            .conn
            .query_row("SELECT title, claim FROM ideas WHERE id = ?1", [idea_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let Some((title, claim)) = head else { return Ok(None) };

        let mut stmt =
            self.conn.prepare("SELECT quote FROM evidence WHERE idea_id = ?1 ORDER BY id")?;
        let quotes: Vec<String> =
            stmt.query_map([idea_id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        let label = if title.trim().is_empty() { claim.clone() } else { title };
        Ok(Some((label, claim, quotes)))
    }

    /// The conversation each idea's earliest piece of evidence came from,
    /// batched. Same choice as `idea_session` — the row with the lowest id.
    pub fn idea_sessions(&self, ids: &[i64]) -> Result<std::collections::HashMap<i64, i64>> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let placeholders = std::iter::repeat("?").take(ids.len()).collect::<Vec<_>>().join(",");
        let mut stmt = self.conn.prepare(&format!(
            "SELECT idea_id, session_id FROM evidence
             WHERE id IN (
               SELECT MIN(id) FROM evidence WHERE idea_id IN ({placeholders}) GROUP BY idea_id
             )"
        ))?;
        let mut out = std::collections::HashMap::with_capacity(ids.len());
        for row in stmt.query_map(rusqlite::params_from_iter(ids.iter()), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })? {
            let (id, session) = row?;
            out.insert(id, session);
        }
        Ok(out)
    }

    /// Title, claim and quotes for a set of ideas, batched. Mirrors
    /// `idea_material` without three queries per idea.
    pub fn idea_materials(&self, ids: &[i64]) -> Result<IdeaMaterials> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let placeholders = std::iter::repeat("?").take(ids.len()).collect::<Vec<_>>().join(",");
        let mut out = std::collections::HashMap::with_capacity(ids.len());
        let mut head = self
            .conn
            .prepare(&format!("SELECT id, title, claim FROM ideas WHERE id IN ({placeholders})"))?;
        for row in head.query_map(rusqlite::params_from_iter(ids.iter()), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })? {
            let (id, title, claim) = row?;
            let label = if title.trim().is_empty() { claim.clone() } else { title };
            out.insert(id, (label, claim, Vec::new()));
        }
        let mut quotes = self.conn.prepare(&format!(
            "SELECT idea_id, quote FROM evidence
             WHERE idea_id IN ({placeholders}) ORDER BY idea_id, id"
        ))?;
        for row in quotes.query_map(rusqlite::params_from_iter(ids.iter()), |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })? {
            let (id, quote) = row?;
            if let Some((_, _, q)) = out.get_mut(&id) {
                q.push(quote);
            }
        }
        Ok(out)
    }

    /// Every turn of every conversation in one folder, in order.
    ///
    /// The whole record rather than what was extracted from it. The ideas are
    /// a reading of these conversations; anything that wants to make something
    /// *new* out of them — a script, a chapter, an argument — needs the
    /// conversations themselves, because the reading has already thrown away
    /// the phrasing, the digressions, and the order things arrived in.
    pub fn folder_turns(&self, folder: Option<i64>) -> Result<Vec<Recorded>> {
        // Conversations only. A note's source session logs words that are in
        // the note already, and a conversation's note logs the conversation's
        // own words a second time: packing both would say everything twice.
        let mut stmt = self.conn.prepare(
            "SELECT s.id, COALESCE(s.title, ''), s.started_at, s.subtags, t.role, t.text
             FROM sessions s JOIN turns t ON t.session_id = s.id
             WHERE s.archived = 0 AND s.kind = 'chat' AND (?1 IS NULL OR s.folder_id = ?1)
             ORDER BY s.started_at, s.id, t.ord",
        )?;
        let rows = stmt.query_map([folder], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;

        let mut out: Vec<Recorded> = Vec::new();
        for row in rows {
            let (id, title, started_at, subtags, role, text) = row?;
            if out.last().map(|c: &Recorded| c.session_id != id).unwrap_or(true) {
                out.push(Recorded {
                    session_id: id,
                    title,
                    started_at,
                    subtags: subtags
                        .split(',')
                        .map(|t| t.trim())
                        .filter(|t| !t.is_empty())
                        .map(|t| t.to_string())
                        .collect(),
                    turns: Vec::new(),
                });
            }
            out.last_mut().expect("just pushed").turns.push((role, text));
        }
        Ok(out)
    }

    /// One folder's ideas in reading order, with everything a page needs.
    ///
    /// Flat rather than nested: one row per quote, grouped by the caller. The
    /// ordering is the book's — by subject, then by when the thought was first
    /// had — so a chapter reads as the thinking developed rather than as the
    /// database happened to store it.
    ///
    /// Quotes are restricted to the folder as well as the ideas. An idea
    /// supported by conversations in two folders belongs to both, but a book
    /// of this folder should only ever quote what was said in it.
    pub fn book_rows(&self, folder: Option<i64>) -> Result<Vec<BookRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT i.id, i.title, i.claim, i.tag, e.quote, e.reasoning, s.started_at,
                    (SELECT MIN(s2.started_at) FROM evidence e2
                       JOIN sessions s2 ON s2.id = e2.session_id
                      WHERE e2.idea_id = i.id AND s2.archived = 0
                        AND (?1 IS NULL OR s2.folder_id = ?1)) AS first_said
             FROM ideas i
             JOIN evidence e ON e.idea_id = i.id
             JOIN sessions s ON s.id = e.session_id
             WHERE s.archived = 0 AND (?1 IS NULL OR s.folder_id = ?1)
             ORDER BY i.tag, first_said, i.id, s.started_at",
        )?;
        let rows = stmt.query_map([folder], |r| {
            let title: String = r.get(1)?;
            let claim: String = r.get(2)?;
            Ok(BookRow {
                idea_id: r.get(0)?,
                // Ideas extracted before titles existed have none; the claim
                // is what they were always shown under.
                title: if title.trim().is_empty() { claim.clone() } else { title },
                claim,
                tag: r.get(3)?,
                quote: r.get(4)?,
                reasoning: r.get(5)?,
                said_on: r.get(6)?,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// The whole map: conversations, ideas, and what links them.
    ///
    /// Small enough to send in one go — a few thousand nodes is a few hundred
    /// kilobytes of JSON, and paging it would complicate the layout for no
    /// benefit at the scale a person's own thinking reaches.
    pub fn graph(&self, folder: Option<i64>) -> Result<Graph> {
        let mut g = Graph::default();

        let mut sessions = self.conn.prepare_cached(
            "SELECT s.id, s.started_at,
                    COALESCE((SELECT t.text FROM turns t
                              WHERE t.session_id = s.id AND t.role = 'user'
                              ORDER BY t.ord LIMIT 1), ''),
                    (SELECT COUNT(DISTINCT e.idea_id) FROM evidence e JOIN ideas i ON i.id = e.idea_id
                     WHERE e.session_id = s.id AND i.archived = 0),
                    s.title,
                    s.model,
                    (SELECT nm.note_id FROM note_maps nm WHERE nm.session_id = s.id)
             FROM sessions s
             WHERE s.archived = 0
               AND (?1 IS NULL OR s.folder_id = ?1)
               -- A note's source session is on the map as the source of the
               -- ideas read from it, labelled by the note, once there are any.
               AND (s.kind = 'chat'
                    OR EXISTS (SELECT 1 FROM evidence ev WHERE ev.session_id = s.id))",
        )?;
        for row in sessions.query_map([folder], |r| {
            let id: i64 = r.get(0)?;
            let started: String = r.get(1)?;
            let opening: String = r.get(2)?;
            let title: String = r.get(4)?;
            let model: String = r.get(5)?;
            Ok(GraphNode {
                id: format!("s{id}"),
                kind: "conversation",
                label: conversation_label(&title, &opening, &started),
                weight: r.get(3)?,
                session_id: Some(id),
                idea_id: None,
                answer_id: None,
                between: None,
                tag: String::new(),
                quality: None,
                date: started.get(..10).unwrap_or(&started).to_string(),
                just_revised: false,
                shared: false,
                imported: model.starts_with("imported") || model.starts_with("learned"),
                note_id: r.get(6)?,
            })
        })? {
            g.nodes.push(row?);
        }

        let mut ideas = self.conn.prepare_cached(
            "SELECT i.id, i.claim,
                    (SELECT COUNT(DISTINCT e.session_id) FROM evidence e WHERE e.idea_id = i.id),
                    i.tag,
                    (i.revision > 0 AND i.updated_at > datetime('now', '-10 minutes')),
                    i.title, i.quality
             FROM ideas i
             WHERE i.archived = 0 AND i.kind = 'extracted' AND (
               EXISTS (
                 SELECT 1 FROM evidence e JOIN sessions s ON s.id = e.session_id
                 WHERE e.idea_id = i.id AND s.archived = 0
                   AND (?1 IS NULL OR s.folder_id = ?1)
               )
               -- A contradiction between two ideas is the one thing that can be
               -- on the map without a quote behind it: a pair added by hand to
               -- try the settling UI with has no transcript, and leaving it off
               -- the map would hide the very link the button was pressed for.
               -- Only on the all-folders map, though: a relation carries no
               -- folder, so on a folder's map it would drag in the other side
               -- of the pair from wherever it happens to live — a node from
               -- another folder, connected by a line to this one's.
               OR (?1 IS NULL AND EXISTS (
                 SELECT 1 FROM relations r
                 WHERE r.kind = 'contradicts' AND r.resolved_at IS NULL
                   AND (r.idea_a = i.id OR r.idea_b = i.id)
               ))
             )",
        )?;
        for row in ideas.query_map([folder], |r| {
            let id: i64 = r.get(0)?;
            let claim: String = r.get(1)?;
            let sessions: i64 = r.get(2)?;
            let title: String = r.get(5)?;
            Ok(GraphNode {
                id: format!("i{id}"),
                kind: "idea",
                label: if title.is_empty() { claim } else { title },
                weight: sessions,
                session_id: None,
                idea_id: Some(id),
                answer_id: None,
                between: None,
                tag: r.get(3)?,
                quality: r.get(6)?,
                date: String::new(),
                just_revised: r.get::<_, i64>(4)? != 0,
                shared: sessions > 1,
                imported: false,
                note_id: None,
            })
        })? {
            g.nodes.push(row?);
        }

        // Main ideas have no conversation to be found through, so they come
        // in by the folder they are filed in. Weighted by what sparked them,
        // and one for itself, so a main idea always draws larger than a
        // single spark.
        let mut mains = self.conn.prepare_cached(
            "SELECT i.id, i.claim, i.title, i.tag, i.quality,
                    (SELECT COUNT(*) FROM idea_links l JOIN ideas c ON c.id = l.child_id
                      WHERE l.parent_id = i.id AND c.archived = 0) + 1
             FROM ideas i
             WHERE i.kind = 'main' AND i.archived = 0
               AND (?1 IS NULL OR i.folder_id = ?1)",
        )?;
        for row in mains.query_map([folder], |r| {
            let id: i64 = r.get(0)?;
            let claim: String = r.get(1)?;
            let title: String = r.get(2)?;
            Ok(GraphNode {
                id: format!("i{id}"),
                kind: "main",
                label: if title.is_empty() { claim } else { title },
                weight: r.get(5)?,
                session_id: None,
                idea_id: Some(id),
                answer_id: None,
                between: None,
                tag: r.get(3)?,
                quality: r.get(4)?,
                date: String::new(),
                just_revised: false,
                shared: false,
                imported: false,
                note_id: None,
            })
        })? {
            g.nodes.push(row?);
        }

        // Which ideas actually made this map, so a bridge is only drawn where
        // the things it joins are there to join. Read ideas only: a main idea
        // is never one side of a contradiction.
        let on_map: std::collections::HashSet<i64> =
            g.nodes.iter().filter(|n| n.kind == "idea").filter_map(|n| n.idea_id).collect();

        // Bridges: what the person said made two contradicting ideas both
        // stand. It belongs to no conversation, only to the pair, so it is
        // drawn between them with a tether to each.
        let mut bridges = self.conn.prepare_cached(
            "SELECT id, idea_a, idea_b, resolution FROM relations
             WHERE kind = 'contradicts' AND resolved_at IS NOT NULL
               AND resolution IS NOT NULL AND trim(resolution) <> ''",
        )?;
        let bridge_rows = bridges
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<Vec<(i64, i64, i64, String)>>>()?;
        for (id, a, b, said) in bridge_rows {
            if !on_map.contains(&a) || !on_map.contains(&b) {
                continue;
            }
            g.nodes.push(GraphNode {
                id: format!("r{id}"),
                kind: "bridge",
                label: said.trim().to_string(),
                weight: 1,
                session_id: None,
                idea_id: None,
                answer_id: None,
                between: Some((a, b)),
                tag: String::new(),
                quality: None,
                date: String::new(),
                just_revised: false,
                shared: false,
                imported: false,
                note_id: None,
            });
            for side in [a, b] {
                g.edges.push(GraphEdge {
                    source: format!("i{side}"),
                    target: format!("r{id}"),
                    id: Some(id),
                    kind: "bridges".into(),
                    weight: 1.0,
                    reasoning: None,
                });
            }
        }

        // Which nodes actually made it onto this map, so an edge can be
        // checked against them. Computed before any edge is added: a link that
        // points at a node which was never added draws as a line to nowhere,
        // and on a folder's map the unfiltered queries below reach ideas and
        // conversations in other folders.
        let here: std::collections::HashSet<String> =
            g.nodes.iter().map(|n| n.id.clone()).collect();

        // A conversation links to every idea it produced. An idea supported by
        // two conversations therefore joins them — which is the whole point of
        // the shape: shared ideas are the only thing connecting one stretch of
        // thinking to another. Filtered against `here` so only links between
        // nodes that are actually on this map survive.
        let mut from =
            self.conn.prepare_cached("SELECT DISTINCT session_id, idea_id FROM evidence")?;
        for row in from.query_map([], |r| {
            let (s, i): (i64, i64) = (r.get(0)?, r.get(1)?);
            Ok(GraphEdge {
                source: format!("s{s}"),
                target: format!("i{i}"),
                id: None,
                kind: "from".into(),
                weight: 1.0,
                reasoning: None,
            })
        })? {
            let edge = row?;
            if here.contains(&edge.source) && here.contains(&edge.target) {
                g.edges.push(edge);
            }
        }

        // Faint links between ideas judged related but not the same. Without
        // these a conservative merge threshold leaves the map with no structure
        // at all; with them it has structure without claiming false identity.
        let mut rel = self.conn.prepare_cached(
            "SELECT id, idea_a, idea_b, kind, confidence, reasoning
             FROM relations WHERE resolved_at IS NULL",
        )?;
        for row in rel.query_map([], |r| {
            let (a, b): (i64, i64) = (r.get(1)?, r.get(2)?);
            let kind: String = r.get(3)?;
            let reasoning: Option<String> = r.get(5)?;
            // A walk-back is stored as a `related` row carrying a marker in
            // its reason. Drawn as its own kind, with the marker stripped, so
            // the map can tell a softening apart from a plain association.
            let (kind, reasoning) = match reasoning {
                Some(why) if kind == "related" && why.starts_with(WALKBACK_MARK) => {
                    ("walkback".to_string(), Some(why[WALKBACK_MARK.len()..].to_string()))
                }
                other => (kind, other),
            };
            Ok(GraphEdge {
                id: Some(r.get(0)?),
                source: format!("i{a}"),
                target: format!("i{b}"),
                kind,
                weight: r.get(4)?,
                reasoning,
            })
        })? {
            let edge = row?;
            // Relations are stored without a folder, so this query alone would
            // drag in links to ideas that are not on this map — an edge to a
            // node that was never added, which draws as a line to nowhere.
            if here.contains(&edge.source) && here.contains(&edge.target) {
                g.edges.push(edge);
            }
        }

        // A main idea holds the ideas that sparked it: one line from each
        // spark up to it. Links are stored without a folder, so only those
        // whose two ends are both on this map are drawn.
        let mut holds = self.conn.prepare_cached("SELECT child_id, parent_id FROM idea_links")?;
        for row in holds.query_map([], |r| {
            let (child, parent): (i64, i64) = (r.get(0)?, r.get(1)?);
            Ok(GraphEdge {
                id: None,
                source: format!("i{child}"),
                target: format!("i{parent}"),
                kind: "holds".into(),
                weight: 1.0,
                reasoning: None,
            })
        })? {
            let edge = row?;
            if here.contains(&edge.source) && here.contains(&edge.target) {
                g.edges.push(edge);
            }
        }

        // Ideas sharing a tag are chained together — idea 1 to idea 2,
        // idea 2 to idea 3, and so on — rather than fully connected pairwise.
        // Reconciliation's "related" edges require the model to judge two
        // claims as substantively connected, which is conservative by design
        // and often leaves a map with plenty of ideas but no lines between
        // most of them. A shared tag is a much weaker claim than "these two
        // thoughts are related", so it earns a fainter, cheaper line rather
        // than the one reconciliation draws.
        let mut cat_stmt = self
            .conn
            .prepare_cached("SELECT id, tag FROM ideas WHERE tag <> '' ORDER BY tag, id")?;
        let by_tag: Vec<(i64, String)> = cat_stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        // Only ideas that are on this map take part in a chain. Leaving an
        // off-map idea in would break the chain at every folder boundary: the
        // next on-map idea would be linked to a node that is not there, and
        // the link would be dropped, stranding the rest of the tag.
        // A main idea is not part of the chain: it would cut the line between
        // two ideas of one subject in half, and it already has its own lines.
        let on_map_ideas: std::collections::HashSet<i64> =
            g.nodes.iter().filter(|n| n.kind == "idea").filter_map(|n| n.idea_id).collect();
        let mut prev: Option<(i64, String)> = None;
        for (id, tag) in by_tag {
            if !on_map_ideas.contains(&id) {
                continue;
            }
            if let Some((prev_id, prev_tag)) = &prev {
                if *prev_tag == tag {
                    g.edges.push(GraphEdge {
                        source: format!("i{prev_id}"),
                        target: format!("i{id}"),
                        id: None,
                        kind: "tag".into(),
                        weight: 0.3,
                        reasoning: None,
                    });
                }
            }
            prev = Some((id, tag));
        }

        collapse_repeated_ideas(&mut g);
        Ok(g)
    }

    /// Record the ideas that could not be traced, and mark the session done.
    ///
    /// Split from `apply_decision` because reconciliation decides each idea
    /// individually, while rejections are a property of the session as a whole.
    pub fn save_rejections(&mut self, session_id: i64, extraction: &Extraction) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;

        for r in &extraction.rejected {
            let reason = match r.reason {
                Rejection::NotFound => "not_found",
                Rejection::AttributedToAssistant => "attributed_to_assistant",
                Rejection::EmptyQuote => "empty_quote",
            };
            tx.execute(
                "INSERT INTO rejected_ideas (session_id, claim, quote, reason, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![session_id, r.raw.claim, r.raw.quote, reason, now],
            )?;
        }
        tx.execute(
            "UPDATE sessions SET extract_state = 'done', extract_error = NULL,
                    digested_turns = (SELECT COUNT(*) FROM turns t WHERE t.session_id = ?1)
              WHERE id = ?1",
            [session_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Answers in a session that have not been condensed yet.
    pub fn replies_needing_digest(&self, session_id: i64) -> Result<Vec<(i64, i64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.ord, t.text FROM turns t
             WHERE t.session_id = ?1 AND t.role = 'assistant'
               AND NOT EXISTS (SELECT 1 FROM reply_digests d WHERE d.turn_id = t.id)
             ORDER BY t.ord",
        )?;
        let rows = stmt.query_map([session_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Where this turn's paragraphs start, if anyone has worked it out.
    ///
    /// Offsets that no longer land inside the turn are dropped on the way out
    /// rather than trusted: the text they were computed against is the text
    /// they are read against, but an offset is cheap to check and a paragraph
    /// break in the middle of a character is not.
    pub fn paragraphs_for(&self, turn_id: i64) -> Result<Vec<usize>> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT offsets FROM turn_paragraphs WHERE turn_id = ?1", [turn_id], |r| {
                r.get(0)
            })
            .optional()?;
        let Some(raw) = raw else { return Ok(Vec::new()) };
        Ok(serde_json::from_str::<Vec<usize>>(&raw).unwrap_or_default())
    }

    /// Turns long enough to be worth breaking up, that nobody has yet.
    ///
    /// User turns only. Assistant answers get a digest instead, and the two
    /// are different problems: an answer is too long and gets shortened, a
    /// person thinking out loud is the right length and just unreadable.
    pub fn turns_needing_paragraphs(
        &self,
        session_id: i64,
        at_least: usize,
    ) -> Result<Vec<(i64, i64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.id, t.ord, t.text FROM turns t
             WHERE t.session_id = ?1 AND t.role = 'user'
               AND LENGTH(t.text) >= ?2
               AND NOT EXISTS (SELECT 1 FROM turn_paragraphs p WHERE p.turn_id = t.id)
             ORDER BY t.ord",
        )?;
        let rows = stmt.query_map(params![session_id, at_least as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    pub fn set_paragraphs(&self, turn_id: i64, offsets: &[usize], model: &str) -> Result<()> {
        let json = serde_json::to_string(offsets).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "INSERT INTO turn_paragraphs (turn_id, offsets, model, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(turn_id) DO UPDATE SET offsets = ?2, model = ?3, created_at = ?4",
            params![turn_id, json, model, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn set_reply_digest(&self, turn_id: i64, content: &str, model: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO reply_digests (turn_id, content, model, created_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(turn_id) DO UPDATE SET content = ?2, model = ?3, created_at = ?4",
            params![turn_id, content, model, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// Idea tags already in use, most-used first.
    ///
    /// Offered to the model at extraction time so it reuses a tag it has met
    /// before rather than inventing a near-synonym.
    pub fn tags(&self) -> Result<Vec<String>> {
        self.tags_in(None)
    }

    /// The idea tags in one folder, or in all of them.
    ///
    /// Scoped, because this list is handed to the extractor as "reuse one of
    /// these exactly as written" — and a Polish conversation offered a list of
    /// English tags takes the invitation, files itself under "business
    /// planning", and the tags on that folder's map come out in a language
    /// nobody there is speaking. Folders already separate what belongs
    /// together; the vocabulary should follow them.
    pub fn tags_in(&self, folder: Option<i64>) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT i.tag, COUNT(*) c FROM ideas i
             WHERE i.tag <> '' AND i.archived = 0 AND i.kind = 'extracted'
               AND (?1 IS NULL OR EXISTS (
                     SELECT 1 FROM evidence e JOIN sessions s ON s.id = e.session_id
                     WHERE e.idea_id = i.id AND s.folder_id = ?1))
             GROUP BY i.tag ORDER BY c DESC, i.tag
             LIMIT 40",
        )?;
        let rows = stmt.query_map([folder], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// The conversation categories already in use in one folder, or in all of
    /// them.
    ///
    /// The same list the rail's category picker offers, so a category assigned
    /// to a new conversation reuses one a conversation already wears. One
    /// category per conversation, so no splitting is needed.
    pub fn session_categories_in(&self, folder: Option<i64>) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT category, COUNT(*) c FROM sessions
             WHERE category <> '' AND kind = 'chat'
               AND (?1 IS NULL OR folder_id = ?1)
             GROUP BY category ORDER BY c DESC, category
             LIMIT 40",
        )?;
        let rows = stmt.query_map([folder], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Read conversations with no category that the person has not locked,
    /// each with its folder and the tags of the ideas it evidences — what a
    /// digest would file it by, for filling in ones an older read left bare.
    pub fn uncategorised_read_sessions(&self) -> Result<Vec<BareSession>> {
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.folder_id, i.tag
             FROM sessions s
             JOIN evidence e ON e.session_id = s.id
             JOIN ideas i ON i.id = e.idea_id
             WHERE s.category = '' AND s.category_locked = 0 AND s.kind = 'chat'
               AND s.extract_state = 'done' AND i.tag <> ''
             ORDER BY s.id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, String>(2)?))
        })?;
        let mut out: Vec<BareSession> = Vec::new();
        for row in rows {
            let (id, folder, tag) = row?;
            match out.last_mut() {
                Some(last) if last.0 == id => last.2.push(tag),
                _ => out.push((id, folder, vec![tag])),
            }
        }
        Ok(out)
    }

    /// Every idea with its stored vector, for shortlisting.
    ///
    /// Vectors from a different embedding model are skipped rather than
    /// compared — cosine between two models' spaces is meaningless, and would
    /// silently produce nonsense candidates.
    pub fn ideas_with_embeddings(&self) -> Result<Vec<(i64, String, Vec<f32>)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT i.id, i.claim, e.vec
             FROM ideas i JOIN embeddings e ON e.idea_id = i.id
             WHERE e.model = ?1 AND i.kind = 'extracted'",
        )?;
        let rows = stmt.query_map([embed::MODEL_ID], |r| {
            let blob: Vec<u8> = r.get(2)?;
            Ok((r.get(0)?, r.get(1)?, embed::unpack(&blob)))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Ideas whose claim has no vector for the current embedding model. A main
    /// idea never needs one: vectors are for shortlisting what to compare a new
    /// idea with, and a main idea is never compared.
    pub fn ideas_needing_embedding(&self) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare(
            "SELECT i.id, i.claim FROM ideas i
             WHERE i.kind = 'extracted' AND NOT EXISTS (
               SELECT 1 FROM embeddings e WHERE e.idea_id = i.id AND e.model = ?1
             )",
        )?;
        let rows = stmt.query_map([embed::MODEL_ID], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Vectors for a chosen set of ideas, for the recall shortlist.
    ///
    /// Reading only these rather than every stored vector keeps a chat message
    /// from unpacking the whole embedding table; the shortlist only ever needs
    /// the recent ideas it was handed. Unknown or other-model ids are absent.
    pub fn embeddings_for(&self, ids: &[i64]) -> Result<std::collections::HashMap<i64, Vec<f32>>> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let placeholders = std::iter::repeat("?").take(ids.len()).collect::<Vec<_>>().join(",");
        let mut stmt = self.conn.prepare(&format!(
            "SELECT idea_id, vec FROM embeddings
             WHERE model = ?1 AND idea_id IN ({placeholders})"
        ))?;
        let model = embed::MODEL_ID.to_string();
        let mut binds: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(ids.len() + 1);
        binds.push(&model);
        for id in ids {
            binds.push(id);
        }
        let rows = stmt.query_map(rusqlite::params_from_iter(binds), |r| {
            let blob: Vec<u8> = r.get(1)?;
            Ok((r.get::<_, i64>(0)?, embed::unpack(&blob)))
        })?;
        let mut out = std::collections::HashMap::with_capacity(ids.len());
        for row in rows {
            let (id, vec) = row?;
            out.insert(id, vec);
        }
        Ok(out)
    }

    pub fn set_embedding(&self, idea_id: i64, vec: &[f32]) -> Result<()> {
        self.conn.execute(
            "INSERT INTO embeddings (idea_id, dims, vec, model) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(idea_id) DO UPDATE SET dims = ?2, vec = ?3, model = ?4",
            params![idea_id, vec.len() as i64, embed::pack(vec), embed::MODEL_ID],
        )?;
        Ok(())
    }

    /// Apply one reconciliation decision, returning the idea it landed on.
    pub fn apply_decision(
        &mut self,
        session_id: i64,
        idea: &VerifiedIdea,
        decision: &Decision,
        provider: &str,
        model: &str,
    ) -> Result<i64> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;

        let idea_id = match decision {
            Decision::New { .. } | Decision::Conflict { .. } => {
                tx.execute(
                    "INSERT INTO ideas (claim, title, tag, revision, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 0, ?4, ?4)",
                    params![idea.raw.claim, idea.raw.title, normalize_tag(&idea.raw.tag), now],
                )?;
                tx.last_insert_rowid()
            }
            Decision::Attach { idea_id, .. } => *idea_id,
            Decision::Rewrite { idea_id, new_claim, confidence } => {
                let prev: String =
                    tx.query_row("SELECT claim FROM ideas WHERE id = ?1", [idea_id], |r| r.get(0))?;
                tx.execute(
                    "UPDATE ideas SET claim = ?2, revision = revision + 1, updated_at = ?3
                     WHERE id = ?1",
                    params![idea_id, new_claim, now],
                )?;
                // A rewritten claim gets a fresh title too, when the model
                // extracting the new phrasing offered one.
                if !idea.raw.title.is_empty() {
                    tx.execute(
                        "UPDATE ideas SET title = ?2 WHERE id = ?1",
                        params![idea_id, idea.raw.title],
                    )?;
                }
                // History first, so a revert is always possible. A rewrite with
                // no recoverable previous claim would be destruction, not editing.
                tx.execute(
                    "INSERT INTO idea_revisions
                       (idea_id, prev_claim, new_claim, verdict, confidence, created_at)
                     VALUES (?1, ?2, ?3, 'refines', ?4, ?5)",
                    params![idea_id, prev, new_claim, confidence, now],
                )?;
                *idea_id
            }
        };

        tx.execute(
            "INSERT INTO evidence
               (idea_id, session_id, turn_id, quote, start_byte, end_byte,
                ambiguous, normalized, reasoning, provider, model, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                idea_id,
                session_id,
                idea.located.turn_id,
                idea.located.matched_text,
                idea.located.start_byte as i64,
                idea.located.end_byte as i64,
                idea.located.ambiguous as i64,
                idea.located.normalized_match as i64,
                idea.raw.reasoning,
                provider,
                model,
                now,
            ],
        )?;

        // An idea a previous re-read set aside comes back the moment a
        // conversation supports it again.
        tx.execute("UPDATE ideas SET archived = 0 WHERE id = ?1", [idea_id])?;

        match decision {
            Decision::New { related } => {
                for (other, sim, why) in related {
                    relate(&tx, idea_id, *other, "related", *sim, why.as_deref(), &now)?;
                }
            }
            Decision::Conflict { idea_id: other, confidence, reason } => {
                relate(&tx, idea_id, *other, "contradicts", *confidence, reason.as_deref(), &now)?;
            }
            _ => {}
        }

        tx.commit()?;
        Ok(idea_id)
    }

    /// Every live idea with its current vector, for the engine's shortlist.
    ///
    /// A folder scopes the pool to ideas with evidence in that folder's
    /// sessions; `None` is every idea, as before. A folder-scoped sweep only
    /// compares ideas to each other inside the folder — that is what running
    /// the engine on one folder means.
    pub fn engine_pool(&self, folder: Option<i64>) -> Result<Vec<PoolIdea>> {
        let mut stmt = self.conn.prepare(
            "SELECT i.id, i.claim, i.title, i.created_at, e.vec
             FROM ideas i JOIN embeddings e ON e.idea_id = i.id
             WHERE e.model = ?1 AND i.archived = 0 AND i.merged_into IS NULL
               AND i.kind = 'extracted'
               AND (?2 IS NULL OR EXISTS (
                 SELECT 1 FROM evidence ev JOIN sessions s ON s.id = ev.session_id
                 WHERE ev.idea_id = i.id AND s.archived = 0 AND s.folder_id = ?2
               ))",
        )?;
        let rows = stmt.query_map(params![embed::MODEL_ID, folder], |r| {
            let blob: Vec<u8> = r.get(4)?;
            Ok(PoolIdea {
                id: r.get(0)?,
                claim: r.get(1)?,
                title: r.get(2)?,
                created_at: r.get(3)?,
                vec: embed::unpack(&blob),
            })
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Record a link the engine is sure of, ignoring one already there.
    pub fn record_relation(
        &mut self,
        a: i64,
        b: i64,
        kind: &str,
        confidence: f32,
        reasoning: Option<&str>,
    ) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;
        relate(&tx, a, b, kind, confidence, reasoning, &now)?;
        tx.commit()?;
        Ok(())
    }

    /// Put a pair in front of a person, unless it was already queued or settled.
    // The shape is set by what the engine has to hand at the call site.
    #[allow(clippy::too_many_arguments)]
    pub fn queue_review(
        &self,
        a: i64,
        b: i64,
        kind: &str,
        confidence: f32,
        reason: Option<&str>,
        merged_claim: Option<&str>,
        votes_json: &str,
    ) -> Result<()> {
        if a == b {
            return Ok(());
        }
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        self.conn.execute(
            "INSERT OR IGNORE INTO review_queue
               (idea_a, idea_b, kind, confidence, reason, merged_claim, votes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                lo,
                hi,
                kind,
                confidence,
                reason,
                merged_claim,
                votes_json,
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(())
    }

    /// True when a person has already settled this pair, one way or another.
    pub fn pair_settled(&self, a: i64, b: i64) -> Result<bool> {
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        let settled: i64 = self.conn.query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM review_queue
                  WHERE idea_a = ?1 AND idea_b = ?2 AND status IN ('rejected','accepted')
               ) OR EXISTS(
                 SELECT 1 FROM relations
                  WHERE idea_a = ?1 AND idea_b = ?2 AND kind = 'contradicts'
                    AND resolved_at IS NOT NULL
               )",
            params![lo, hi],
            |r| r.get(0),
        )?;
        Ok(settled != 0)
    }

    /// Open review items, newest first, for the human queue.
    pub fn list_review(&self) -> Result<Vec<ReviewItem>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT q.id, q.idea_a, q.idea_b, a.claim, b.claim, a.title, b.title,
                    q.kind, q.confidence, q.reason, q.merged_claim, q.votes, q.created_at
             FROM review_queue q
             JOIN ideas a ON a.id = q.idea_a
             JOIN ideas b ON b.id = q.idea_b
             WHERE q.status = 'open'
               AND a.archived = 0 AND a.merged_into IS NULL
               AND b.archived = 0 AND b.merged_into IS NULL
             ORDER BY q.created_at DESC, q.id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(ReviewItem {
                id: r.get(0)?,
                idea_a: r.get(1)?,
                idea_b: r.get(2)?,
                claim_a: r.get(3)?,
                claim_b: r.get(4)?,
                title_a: r.get(5)?,
                title_b: r.get(6)?,
                kind: r.get(7)?,
                confidence: r.get(8)?,
                reason: r.get(9)?,
                merged_claim: r.get(10)?,
                votes: r.get(11)?,
                created_at: r.get(12)?,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Settle one open review item; a rejection returns nothing to apply.
    pub fn decide_review(&mut self, id: i64, accept: bool) -> Result<Option<AcceptedReview>> {
        let now = Utc::now().to_rfc3339();
        let status = if accept { "accepted" } else { "rejected" };
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE review_queue SET status = ?2, decided_at = ?3
              WHERE id = ?1 AND status = 'open'",
            params![id, status, now],
        )?;
        let out = if accept && changed == 1 {
            tx.query_row(
                "SELECT idea_a, idea_b, kind, merged_claim FROM review_queue WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
        } else {
            None
        };
        tx.commit()?;
        Ok(out)
    }

    /// Fold `absorbed` into `kept`, recording enough to take it apart again.
    pub fn merge_ideas(
        &mut self,
        kept: i64,
        absorbed: i64,
        new_claim: Option<&str>,
        verdict: &str,
        confidence: f32,
        votes_json: &str,
    ) -> Result<i64> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;

        // Merging is for ideas read out of conversations. A main idea is a
        // synthesis the person made; folding it into another would erase it.
        let mains: i64 = tx.query_row(
            "SELECT COUNT(*) FROM ideas WHERE id IN (?1, ?2) AND kind = 'main'",
            params![kept, absorbed],
            |r| r.get(0),
        )?;
        if mains > 0 {
            return Err(StoreError::Other("A main idea is never merged into another.".into()));
        }

        let (claim, title, tag): (String, String, String) =
            tx.query_row("SELECT claim, title, tag FROM ideas WHERE id = ?1", [absorbed], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
        let evidence_ids: Vec<i64> = {
            let mut stmt = tx.prepare("SELECT id FROM evidence WHERE idea_id = ?1")?;
            let ids = stmt.query_map([absorbed], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
            ids
        };

        tx.execute("UPDATE evidence SET idea_id = ?2 WHERE idea_id = ?1", params![absorbed, kept])?;
        tx.execute(
            "UPDATE ideas SET merged_into = ?2, archived = 1 WHERE id = ?1",
            params![absorbed, kept],
        )?;
        // Wherever the folded idea sat under a main idea, the survivor does.
        // `undo_merge` does not put the links back: they stay with the survivor.
        hierarchy::move_links(&tx, absorbed, kept)?;

        // A merge that rewords the surviving claim owes the same recoverable
        // history a rewrite does — see `apply_decision`.
        let mut revision_id: Option<i64> = None;
        if let Some(nc) = new_claim {
            let prev: String =
                tx.query_row("SELECT claim FROM ideas WHERE id = ?1", [kept], |r| r.get(0))?;
            if nc != prev {
                tx.execute(
                    "UPDATE ideas SET claim = ?2, revision = revision + 1, updated_at = ?3
                     WHERE id = ?1",
                    params![kept, nc, now],
                )?;
                tx.execute(
                    "INSERT INTO idea_revisions
                       (idea_id, prev_claim, new_claim, verdict, confidence, created_at)
                     VALUES (?1, ?2, ?3, 'refines', ?4, ?5)",
                    params![kept, prev, nc, confidence, now],
                )?;
                revision_id = Some(tx.last_insert_rowid());
                // The vector described the claim that just changed.
                tx.execute("DELETE FROM embeddings WHERE idea_id = ?1", [kept])?;
            }
        }

        let evidence_json = serde_json::to_string(&evidence_ids).unwrap_or_else(|_| "[]".into());
        tx.execute(
            "INSERT INTO idea_merges
               (kept_id, absorbed_id, claim, title, tag, evidence_ids, revision_id,
                verdict, confidence, votes, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                kept,
                absorbed,
                claim,
                title,
                tag,
                evidence_json,
                revision_id,
                verdict,
                confidence,
                votes_json,
                now
            ],
        )?;
        let merge_id = tx.last_insert_rowid();
        tx.execute("UPDATE ideas SET updated_at = ?2 WHERE id = ?1", params![kept, now])?;
        tx.commit()?;
        Ok(merge_id)
    }

    /// Record an attach that made no separate node, so it can be undone.
    // The shape is set by what the engine has to hand at the call site.
    #[allow(clippy::too_many_arguments)]
    pub fn record_attach(
        &self,
        kept: i64,
        claim: &str,
        title: &str,
        tag: &str,
        evidence_id: i64,
        revision_id: Option<i64>,
        verdict: &str,
        confidence: f32,
        votes_json: &str,
    ) -> Result<i64> {
        let evidence_json = serde_json::to_string(&[evidence_id]).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "INSERT INTO idea_merges
               (kept_id, absorbed_id, claim, title, tag, evidence_ids, revision_id,
                verdict, confidence, votes, created_at)
             VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                kept,
                claim,
                title,
                tag,
                evidence_json,
                revision_id,
                verdict,
                confidence,
                votes_json,
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// The evidence just written to an idea, for recording an attach or rewrite.
    pub fn last_evidence_id(&self, idea_id: i64) -> Result<i64> {
        self.conn
            .query_row(
                "SELECT COALESCE(MAX(id), 0) FROM evidence WHERE idea_id = ?1",
                [idea_id],
                |r| r.get(0),
            )
            .map_err(Into::into)
    }

    /// The revision just written to an idea, if any.
    pub fn last_revision_id(&self, idea_id: i64) -> Result<Option<i64>> {
        self.conn
            .query_row("SELECT MAX(id) FROM idea_revisions WHERE idea_id = ?1", [idea_id], |r| {
                r.get(0)
            })
            .map_err(Into::into)
    }

    /// Take a merge apart, returning the idea that comes back.
    pub fn undo_merge(&mut self, merge_id: i64) -> Result<i64> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;
        let (
            kept_id,
            absorbed_id,
            claim,
            title,
            tag,
            evidence_json,
            revision_id,
            verdict,
            confidence,
        ): (i64, Option<i64>, String, String, String, String, Option<i64>, String, f64) = tx
            .query_row(
                "SELECT kept_id, absorbed_id, claim, title, tag, evidence_ids,
                        revision_id, verdict, confidence
                 FROM idea_merges WHERE id = ?1 AND undone_at IS NULL",
                [merge_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                },
            )?;
        let evidence_ids: Vec<i64> = serde_json::from_str(&evidence_json).unwrap_or_default();

        // Undo the reword first, the same way `revert_revision` does.
        if let Some(rev) = revision_id {
            let prev: Option<String> = tx
                .query_row(
                    "SELECT prev_claim FROM idea_revisions WHERE id = ?1 AND reverted_at IS NULL",
                    [rev],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(prev) = prev {
                tx.execute(
                    "UPDATE ideas SET claim = ?2, updated_at = ?3 WHERE id = ?1",
                    params![kept_id, prev, now],
                )?;
                tx.execute(
                    "UPDATE idea_revisions SET reverted_at = ?2 WHERE id = ?1",
                    params![rev, now],
                )?;
                tx.execute("DELETE FROM embeddings WHERE idea_id = ?1", [kept_id])?;
            }
        }

        let restored_id = match absorbed_id {
            Some(absorbed) => {
                tx.execute(
                    "UPDATE ideas SET merged_into = NULL, archived = 0, updated_at = ?2
                     WHERE id = ?1",
                    params![absorbed, now],
                )?;
                absorbed
            }
            None => {
                tx.execute(
                    "INSERT INTO ideas (claim, title, tag, revision, created_at, updated_at)
                     VALUES (?1, ?2, ?3, 0, ?4, ?4)",
                    params![claim, title, tag, now],
                )?;
                tx.last_insert_rowid()
            }
        };
        for id in &evidence_ids {
            tx.execute("UPDATE evidence SET idea_id = ?2 WHERE id = ?1", params![id, restored_id])?;
        }

        tx.execute("UPDATE idea_merges SET undone_at = ?2 WHERE id = ?1", params![merge_id, now])?;

        // Settle the pair against the engine, so the same merge is never
        // proposed again.
        let kind = if verdict == "duplicate" { "duplicate" } else { "refines" };
        let (lo, hi) =
            if kept_id < restored_id { (kept_id, restored_id) } else { (restored_id, kept_id) };
        tx.execute(
            "INSERT OR IGNORE INTO review_queue
               (idea_a, idea_b, kind, confidence, reason, merged_claim, votes,
                status, created_at, decided_at)
             VALUES (?1, ?2, ?3, ?4, NULL, NULL, '[]', 'rejected', ?5, ?5)",
            params![lo, hi, kind, confidence, now],
        )?;

        tx.commit()?;
        Ok(restored_id)
    }

    /// Merges that can still be undone, newest first.
    pub fn list_merges(&self, limit: i64) -> Result<Vec<MergeItem>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT m.id, m.kept_id, k.claim, m.absorbed_id, m.claim,
                    m.verdict, m.confidence, m.created_at
             FROM idea_merges m JOIN ideas k ON k.id = m.kept_id
             WHERE m.undone_at IS NULL
             ORDER BY m.created_at DESC, m.id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit], |r| {
            Ok(MergeItem {
                id: r.get(0)?,
                kept_id: r.get(1)?,
                kept_claim: r.get(2)?,
                absorbed_id: r.get(3)?,
                claim: r.get(4)?,
                verdict: r.get(5)?,
                confidence: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Ideas the current engine has not checked and that are new or changed.
    ///
    /// `force` (the sweep's `all`) drops the engine-version test, so a folder
    /// can be re-checked in full no matter what the current engine is. A
    /// `folder` scopes to ideas with evidence in that folder's sessions.
    #[allow(clippy::too_many_arguments)]
    pub fn ideas_for_sweep(
        &self,
        engine_version: i64,
        since: &str,
        limit: i64,
        folder: Option<i64>,
        force: bool,
    ) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM ideas i
              WHERE i.archived = 0 AND i.merged_into IS NULL AND i.kind = 'extracted'
                AND (?5 = 1 OR i.engine_version < ?1)
                AND (i.created_at >= ?2 OR i.updated_at >= ?2)
                AND (?4 IS NULL OR EXISTS (
                  SELECT 1 FROM evidence ev JOIN sessions s ON s.id = ev.session_id
                  WHERE ev.idea_id = i.id AND s.archived = 0 AND s.folder_id = ?4
                ))
              ORDER BY i.updated_at DESC, i.id DESC
              LIMIT ?3",
        )?;
        let rows = stmt
            .query_map(params![engine_version, since, limit, folder, force as i64], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Remember that the current engine has checked this idea.
    pub fn mark_engine_checked(&self, idea_id: i64, engine_version: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE ideas SET engine_version = ?2 WHERE id = ?1",
            params![idea_id, engine_version],
        )?;
        Ok(())
    }

    /// An idea's claim and title.
    pub fn idea_claim(&self, idea_id: i64) -> Result<(String, String)> {
        self.conn
            .query_row("SELECT claim, title FROM ideas WHERE id = ?1", [idea_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(Into::into)
    }

    /// Undo a rewrite, restoring the previous claim.
    pub fn revert_revision(&mut self, revision_id: i64) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;
        let (idea_id, prev): (i64, String) = tx.query_row(
            "SELECT idea_id, prev_claim FROM idea_revisions
             WHERE id = ?1 AND reverted_at IS NULL",
            [revision_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        tx.execute(
            "UPDATE ideas SET claim = ?2, updated_at = ?3 WHERE id = ?1",
            params![idea_id, prev, now],
        )?;
        tx.execute(
            "UPDATE idea_revisions SET reverted_at = ?2 WHERE id = ?1",
            params![revision_id, now],
        )?;
        // The vector described the claim that has just been undone.
        tx.execute("DELETE FROM embeddings WHERE idea_id = ?1", [idea_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Settle a contradiction: it stops being drawn and stops being asked about.
    ///
    /// Marked rather than deleted. The pair really was judged incompatible,
    /// and that is part of how the ideas got their present shape; and without
    /// a record, reconciliation would draw the same link again the next time
    /// either side is touched, which is how a settled question becomes a
    /// recurring one.
    ///
    /// `note` is how both stand, when the person said. A reword, a drop or a
    /// dismissal comes without one, and records none.
    ///
    /// A note is also kept beside both claims as an addendum, and the map
    /// draws it as a small idea of its own between the two.
    pub fn resolve_relation(&mut self, relation_id: i64, note: Option<&str>) -> Result<()> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;
        let changed = tx.execute(
            "UPDATE relations SET resolved_at = ?2, resolution = ?3
             WHERE id = ?1 AND resolved_at IS NULL",
            params![relation_id, now, note],
        )?;
        if let (1, Some(note)) = (changed, note) {
            tx.execute(
                "INSERT INTO addenda (idea_id, text, kind, relation_id, created_at)
                 SELECT idea_a, ?2, 'resolution', id, ?3 FROM relations WHERE id = ?1
                 UNION ALL
                 SELECT idea_b, ?2, 'resolution', id, ?3 FROM relations WHERE id = ?1",
                params![relation_id, note, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Keep something beside a claim, rather than rewriting it.
    pub fn add_addendum(
        &mut self,
        idea_id: i64,
        text: &str,
        kind: &str,
        relation_id: Option<i64>,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO addenda (idea_id, text, kind, relation_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![idea_id, text, kind, relation_id, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// Everything kept beside one claim, oldest first.
    pub fn addenda_for(&self, idea_id: i64) -> Result<Vec<Addendum>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT d.id, d.text, d.kind, o.claim
             FROM addenda d
             LEFT JOIN relations r ON r.id = d.relation_id
             LEFT JOIN ideas o ON o.id = CASE WHEN r.idea_a = d.idea_id
                                              THEN r.idea_b ELSE r.idea_a END
             WHERE d.idea_id = ?1 ORDER BY d.created_at, d.id",
        )?;
        let rows = stmt
            .query_map([idea_id], |r| {
                Ok(Addendum {
                    id: r.get(0)?,
                    text: r.get(1)?,
                    kind: r.get(2)?,
                    other_claim: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Addenda for a set of ideas, batched. Mirrors `addenda_for` without one
    /// query per idea.
    pub fn addenda_for_ideas(
        &self,
        ids: &[i64],
    ) -> Result<std::collections::HashMap<i64, Vec<Addendum>>> {
        if ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let placeholders = std::iter::repeat("?").take(ids.len()).collect::<Vec<_>>().join(",");
        let mut stmt = self.conn.prepare(&format!(
            "SELECT d.idea_id, d.id, d.text, d.kind, o.claim
             FROM addenda d
             LEFT JOIN relations r ON r.id = d.relation_id
             LEFT JOIN ideas o ON o.id = CASE WHEN r.idea_a = d.idea_id
                                              THEN r.idea_b ELSE r.idea_a END
             WHERE d.idea_id IN ({placeholders})
             ORDER BY d.idea_id, d.created_at, d.id"
        ))?;
        let mut out: std::collections::HashMap<i64, Vec<Addendum>> =
            std::collections::HashMap::new();
        for row in stmt.query_map(rusqlite::params_from_iter(ids.iter()), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                Addendum {
                    id: r.get(1)?,
                    text: r.get(2)?,
                    kind: r.get(3)?,
                    other_claim: r.get(4)?,
                },
            ))
        })? {
            let (idea_id, a) = row?;
            out.entry(idea_id).or_default().push(a);
        }
        Ok(out)
    }

    /// The longer account of a clash, once one has been written.
    pub fn contradiction_explanation(&self, relation_id: i64) -> Result<Option<String>> {
        Ok(self.conn.query_row(
            "SELECT explanation FROM relations WHERE id = ?1",
            [relation_id],
            |r| r.get::<_, Option<String>>(0),
        )?)
    }

    pub fn set_contradiction_explanation(&mut self, relation_id: i64, text: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE relations SET explanation = ?2 WHERE id = ?1",
            params![relation_id, text],
        )?;
        Ok(())
    }

    /// The first quote behind an idea, with a little of what surrounded it,
    /// so the model explaining a clash reads the claim as it was said.
    pub fn first_quote(&self, idea_id: i64) -> Result<Option<String>> {
        let row: Option<(String, i64, i64)> = self
            .conn
            .query_row(
                "SELECT t.text, e.start_byte, e.end_byte FROM evidence e
                 JOIN turns t ON t.id = e.turn_id
                 WHERE e.idea_id = ?1 ORDER BY e.created_at LIMIT 1",
                [idea_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        Ok(row.map(|(text, start, end)| {
            let (start, end) = (start as usize, end as usize);
            let (before, after) = context_around(&text, start, end);
            let quote = text.get(start..end).unwrap_or_default();
            format!("{before} «{quote}» {after}").trim().to_string()
        }))
    }

    /// Take a settled contradiction back.
    ///
    /// Settling was a judgement, and judgements get revised. The record of
    /// having settled it is cleared rather than the row deleted: if
    /// reconciliation meets the pair again it will draw the same link, which
    /// is the honest outcome of deciding the earlier answer was wrong. What
    /// was said about how both stand is kept, so settling it again starts
    /// from those words rather than an empty box.
    pub fn unresolve_relation(&mut self, relation_id: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE relations SET resolved_at = NULL WHERE id = ?1", [relation_id])?;
        // The statement no longer settles anything, so it leaves both claims.
        tx.execute(
            "DELETE FROM addenda WHERE relation_id = ?1 AND kind = 'resolution'",
            [relation_id],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Which two ideas a link is between, in the order it stores them.
    pub fn relation_ideas(&self, relation_id: i64) -> Result<(i64, i64)> {
        Ok(self.conn.query_row(
            "SELECT idea_a, idea_b FROM relations WHERE id = ?1",
            [relation_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    }

    /// Both claims of a contradiction, and the reason recorded for it.
    pub fn contradiction_pair(&self, relation_id: i64) -> Result<(String, String, Option<String>)> {
        Ok(self.conn.query_row(
            "SELECT a.claim, b.claim, r.reasoning
             FROM relations r
             JOIN ideas a ON a.id = r.idea_a
             JOIN ideas b ON b.id = r.idea_b
             WHERE r.id = ?1",
            [relation_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?)
    }

    /// Keep a reason for a link that was drawn without one.
    ///
    /// Never over one that is already there: the reason given when the link
    /// was judged is the better witness to why it was drawn.
    pub fn set_relation_reasoning(&mut self, relation_id: i64, reasoning: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE relations SET reasoning = ?2
             WHERE id = ?1 AND (reasoning IS NULL OR trim(reasoning) = '')",
            params![relation_id, reasoning],
        )?;
        Ok(())
    }

    /// Reword an idea by hand.
    ///
    /// Written as a revision, exactly as the model's own rewrites are, so the
    /// previous wording is kept and `revert_revision` undoes this for free.
    /// A person editing their own idea should not be a less reversible act
    /// than a model editing it for them.
    pub fn set_claim(&mut self, idea_id: i64, claim: &str) -> Result<()> {
        let claim = claim.trim();
        if claim.is_empty() {
            return Ok(());
        }
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;
        let prev: String =
            tx.query_row("SELECT claim FROM ideas WHERE id = ?1", [idea_id], |r| r.get(0))?;
        if prev == claim {
            return Ok(());
        }
        tx.execute(
            "INSERT INTO idea_revisions (idea_id, prev_claim, new_claim, verdict, confidence, created_at)
             VALUES (?1, ?2, ?3, 'edited', 1.0, ?4)",
            params![idea_id, prev, claim, now],
        )?;
        tx.execute(
            "UPDATE ideas SET claim = ?2, revision = revision + 1, updated_at = ?3 WHERE id = ?1",
            params![idea_id, claim, now],
        )?;
        // The vector described the old wording.
        tx.execute("DELETE FROM embeddings WHERE idea_id = ?1", [idea_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Undo one session's extraction, so it can be run again.
    ///
    /// Needed whenever the extraction prompt changes — which it will, since
    /// prompt quality *is* product quality here — and to recover from a bad run.
    ///
    /// **Never destructive.** It removes only what this session contributed:
    /// its evidence, its notes. An idea that other conversations also support
    /// survives, minus this session's quote. Ideas left with no evidence at all
    /// are *archived* rather than deleted — the provenance rule keeps them off
    /// the map, but nothing a person thought is destroyed by re-reading; see
    /// `archived_ideas`. Rejections are archived too, never dropped.
    ///
    /// Their vectors are deliberately kept: reconciliation then matches the next
    /// read against the idea that was already there and re-attaches the quote,
    /// instead of leaving an archived copy beside a live duplicate.
    ///
    /// Returns (evidence removed, ideas archived).
    pub fn clear_extraction(&mut self, session_id: i64) -> Result<(usize, usize)> {
        let tx = self.conn.transaction()?;

        let evidence = tx.execute("DELETE FROM evidence WHERE session_id = ?1", [session_id])?;
        tx.execute(
            "DELETE FROM definitions WHERE session_id = ?1 AND archived = 0 AND edited = 0",
            [session_id],
        )?;
        tx.execute(
            "UPDATE rejected_ideas SET archived = 1
              WHERE session_id = ?1 AND archived = 0",
            [session_id],
        )?;

        let now = Utc::now().to_rfc3339();
        // An idea with nothing behind it is hidden, not removed. It is kept so
        // the thinking survives a re-read, and listed under Archived on the
        // waiting-to-be-read page. Keeping its vector lets the next read find
        // it and support it again rather than make a second copy.
        //
        // Only ideas read out of a conversation: a main idea has no evidence
        // by design and is never read, so a re-read has nothing to say about
        // it. Its sparks that are archived here stay held; they come back
        // under it when a read supports them again.
        let archived = tx.execute(
            "UPDATE ideas SET archived = 1, updated_at = ?1
              WHERE archived = 0 AND kind = 'extracted' AND NOT EXISTS (
                SELECT 1 FROM evidence e WHERE e.idea_id = ideas.id
              )",
            [&now],
        )?;

        tx.execute(
            "UPDATE sessions SET extract_state = 'pending', extract_error = NULL,
                    digested_turns = 0
              WHERE id = ?1",
            [session_id],
        )?;
        tx.commit()?;
        Ok((evidence, archived))
    }

    /// Move a conversation to the bin, with everything derived from it.
    ///
    /// Someone's own thinking is theirs to remove, but a delete that cannot
    /// be taken back sits one twitch away from destruction. The whole record
    /// goes into the bin in one JSON snapshot: the conversation, its turns,
    /// its evidence and rejected ideas, and every idea it was the only
    /// supporter of, each with its own positions, revisions and links. Restore
    /// puts the rows back under their own ids where those are still free.
    ///
    /// The notes the conversation became go with it, inside the same snapshot
    /// and the same transaction. Leaving them behind would cut their link when
    /// the session row goes, and the next sync would make a second note of the
    /// conversation once it was restored. Returns their ids, for the caller to
    /// take their markdown copies away.
    pub fn trash_session(&mut self, session_id: i64) -> Result<Vec<i64>> {
        self.refuse_note_session(session_id)?;
        let Some(session) =
            capture_rows(&self.conn, "SELECT * FROM sessions WHERE id = ?1", [session_id])?
                .into_iter()
                .next()
        else {
            // Already gone — nothing to bin.
            return Ok(Vec::new());
        };

        let md_path = session.get("md_path").and_then(|v| v.as_str()).map(str::to_string);
        let md_text = md_path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());

        let turns = capture_rows(
            &self.conn,
            "SELECT * FROM turns WHERE session_id = ?1 ORDER BY ord",
            [session_id],
        )?;
        let evidence =
            capture_rows(&self.conn, "SELECT * FROM evidence WHERE session_id = ?1", [session_id])?;
        let rejected = capture_rows(
            &self.conn,
            "SELECT * FROM rejected_ideas WHERE session_id = ?1",
            [session_id],
        )?;
        let mut notes = capture_rows(
            &self.conn,
            "SELECT * FROM notes WHERE source_session_id = ?1 ORDER BY id",
            [session_id],
        )?;
        let note_ids: Vec<i64> = notes.iter().filter_map(|n| n["id"].as_i64()).collect();
        // What was kept of the notes' paragraphs goes with them.
        for (note, id) in notes.iter_mut().zip(&note_ids) {
            notes::attach_extras(&self.conn, note, *id)?;
        }

        // Ideas supported only by this conversation would be left with no
        // evidence behind them once it is gone. They are *archived* rather than
        // deleted: deleting a conversation is not a decision to destroy the
        // thinking that came out of it, and emptying the bin later must not turn
        // into one. Restoring the conversation brings them back with it.
        let orphan_ids: Vec<i64> = {
            let mut stmt = self.conn.prepare(
                "SELECT DISTINCT i.id FROM ideas i
                   JOIN evidence e ON e.idea_id = i.id
                  WHERE e.session_id = ?1
                    AND NOT EXISTS (
                      SELECT 1 FROM evidence e2
                       WHERE e2.idea_id = i.id AND e2.session_id <> ?1
                    )",
            )?;
            let rows = stmt.query_map([session_id], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };

        // A name for the list: what the rail would have shown.
        let opening = turns
            .iter()
            .find(|t| t.get("role").and_then(|r| r.as_str()) == Some("user"))
            .and_then(|t| t.get("text"))
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let title = session.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let label = if title.trim().is_empty() { opening } else { title };
        let label = label.trim();
        let label =
            if label.is_empty() { format!("Conversation {session_id}") } else { label.to_string() };
        let detail = format!(
            "{} {} · {} {}",
            turns.len(),
            if turns.len() == 1 { "turn" } else { "turns" },
            orphan_ids.len(),
            if orphan_ids.len() == 1 { "idea" } else { "ideas" },
        );

        // The ideas themselves are not snapshotted: they stay in the table,
        // hidden, so the bin entry is just the conversation. Old entries that
        // still carry their ideas restore exactly as they did.
        let payload = serde_json::json!({
            "session": session,
            "turns": turns,
            "evidence": evidence,
            "rejected_ideas": rejected,
            "notes": notes,
            "md": md_text,
        });

        let tx = self.conn.transaction()?;
        // The notes first: the session's delete would only clear their link. A
        // note that was mapped has a hidden source session of its own, which goes
        // with it (its ideas archived, as for any session): mapping is not
        // carried through the bin, and a note restored from it is mapped anew.
        let mut read_from_notes: Vec<i64> = Vec::new();
        for note in &note_ids {
            read_from_notes.extend(note_maps::drop_note_source(&tx, *note)?);
        }
        tx.execute("DELETE FROM notes WHERE source_session_id = ?1", [session_id])?;
        // Turns, evidence and rejected ideas go by cascade. The ideas stay
        // behind, archived, with their own links intact.
        tx.execute("DELETE FROM sessions WHERE id = ?1", [session_id])?;
        for id in &orphan_ids {
            tx.execute("UPDATE ideas SET archived = 1 WHERE id = ?1", [id])?;
        }
        // An idea read from the conversation and again from its note stood on
        // both; neither pass above saw it as left with nothing. Now it is.
        for id in &read_from_notes {
            tx.execute(
                "UPDATE ideas SET archived = 1
                  WHERE id = ?1 AND kind = 'extracted'
                    AND NOT EXISTS (SELECT 1 FROM evidence e WHERE e.idea_id = ?1)",
                [id],
            )?;
        }
        tx.execute(
            "INSERT INTO trash (kind, label, detail, deleted_at, payload)
             VALUES ('session', ?1, ?2, ?3, ?4)",
            params![label, detail, Utc::now().to_rfc3339(), payload.to_string()],
        )?;
        tx.commit()?;

        // The markdown copy is the user's own file, and a copy of it rides in
        // the bin. Removed only after the bin row committed, so a failure here
        // cannot orphan the bin entry.
        if let Some(path) = md_path {
            std::fs::remove_file(path).ok();
        }
        Ok(note_ids)
    }

    /// Move one idea to the bin with everything that hangs off it.
    pub fn trash_idea(&mut self, idea_id: i64) -> Result<()> {
        let Some(idea) = capture_rows(&self.conn, "SELECT * FROM ideas WHERE id = ?1", [idea_id])?
            .into_iter()
            .next()
        else {
            return Ok(());
        };
        let idea_positions =
            capture_rows(&self.conn, "SELECT * FROM positions WHERE idea_id = ?1", [idea_id])?;
        let idea_revisions =
            capture_rows(&self.conn, "SELECT * FROM idea_revisions WHERE idea_id = ?1", [idea_id])?;
        // A link is a pair: when one side is binned the pair goes too, and a
        // restore puts the pair back beside whatever idea still stands.
        let relations = capture_rows(
            &self.conn,
            "SELECT * FROM relations WHERE idea_a = ?1 OR idea_b = ?1",
            [idea_id],
        )?;
        // The idea's quotes cascade away with it — they are its proof, so
        // they ride in the bin. Whether they can come back depends on their
        // conversation still standing when the idea is restored.
        let idea_evidence =
            capture_rows(&self.conn, "SELECT * FROM evidence WHERE idea_id = ?1", [idea_id])?;
        // Where it sat under a main idea, or held others. They cascade away
        // with the row, and a restore draws back the ones whose other end is
        // still there.
        let idea_links = self.links_of(idea_id)?;

        let title = idea.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let claim = idea.get("claim").and_then(|v| v.as_str()).unwrap_or("");
        let label = if title.trim().is_empty() { claim } else { title };
        let detail = if idea.get("kind").and_then(|v| v.as_str()) == Some("main") {
            "main idea"
        } else {
            ""
        };

        let payload = serde_json::json!({
            "idea": idea,
            "idea_evidence": idea_evidence,
            "idea_positions": idea_positions,
            "idea_revisions": idea_revisions,
            "relations": relations,
            "idea_links": idea_links,
        });

        let tx = self.conn.transaction()?;
        // Embeddings, positions, revisions and links go by cascade.
        tx.execute("DELETE FROM ideas WHERE id = ?1", [idea_id])?;
        tx.execute(
            "INSERT INTO trash (kind, label, detail, deleted_at, payload)
             VALUES ('idea', ?1, ?2, ?3, ?4)",
            params![label.trim(), detail, Utc::now().to_rfc3339(), payload.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Move an output to the bin. One row, no dependents.
    pub fn trash_make_output(&mut self, id: i64) -> Result<()> {
        let Some(output) =
            capture_rows(&self.conn, "SELECT * FROM make_outputs WHERE id = ?1", [id])?
                .into_iter()
                .next()
        else {
            return Ok(());
        };
        let title = output.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let summary = output.get("summary").and_then(|v| v.as_str()).unwrap_or("");
        let label = if title.trim().is_empty() { summary } else { title };

        let payload = serde_json::json!({ "output": output });
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM make_outputs WHERE id = ?1", [id])?;
        tx.execute(
            "INSERT INTO trash (kind, label, detail, deleted_at, payload)
             VALUES ('make_output', ?1, '', ?2, ?3)",
            params![label.trim(), Utc::now().to_rfc3339(), payload.to_string()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// An idea already on record that says the same thing, by claim or by
    /// name, once case, punctuation and spacing are set aside.
    ///
    /// Asked before the embedding shortlist: a repeat is the one case where
    /// no model has to be consulted, and where leaving it to the adjudicator
    /// (or to having an embedder at all) put the same thought on the map twice.
    pub fn same_idea(&self, claim: &str, title: &str) -> Result<Option<i64>> {
        let (claim, title) = (same_idea_key(claim), same_idea_key(title));
        let mut stmt = self.conn.prepare(
            "SELECT id, claim, title FROM ideas
                  WHERE archived = 0 AND kind = 'extracted' ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        })?;
        for row in rows {
            let (id, c, t) = row?;
            if (!claim.is_empty() && same_idea_key(&c) == claim)
                || (!title.is_empty() && same_idea_key(&t) == title)
            {
                return Ok(Some(id));
            }
        }
        Ok(None)
    }

    /// Keep messages taken out of the live conversation, by deleting one or
    /// rewinding past it. They show in the bin under Messages.
    /// A conversation's identity, read by id. The live conversation carries
    /// its own copy so bookkeeping recorded while it is being had matches
    /// what it is filed as, whatever its name, tag or digest state is by then.
    pub fn session_uid(&self, session_id: i64) -> Result<String> {
        self.conn
            .query_row("SELECT uid FROM sessions WHERE id = ?1", [session_id], |r| r.get(0))
            .map_err(Into::into)
    }

    /// What a reply tied the conversation to, kept for the threads and the
    /// mention counts: the earlier ideas it recalled, under the conversation
    /// it was said in.
    pub fn record_recall(
        &mut self,
        idea_ids: &[i64],
        conversation_uid: Option<&str>,
        session_id: Option<i64>,
    ) -> Result<()> {
        if idea_ids.is_empty() {
            return Ok(());
        }
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;
        for id in idea_ids {
            tx.execute(
                "INSERT INTO recall_mentions (idea_id, conversation_uid, session_id, created_at)
                 SELECT ?1, ?2, ?3, ?4 WHERE EXISTS (SELECT 1 FROM ideas WHERE id = ?1)",
                params![id, conversation_uid, session_id, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// A live conversation was filed: its recalls now belong to the session.
    ///
    /// Matched on the conversation's own identifier, carried unchanged from
    /// the first message to the filing — so renaming, retagging, moving or
    /// reading the conversation again between the two changes nothing, and a
    /// clock that does not round-trip through a restart cannot either. Filed
    /// rows are then stamped with the session's own identifier, the one the
    /// sync layer gave it, so everything said here stays tied to it whatever
    /// its name, tag or digest state is called later. The started-at fallback
    /// catches rows recorded before identifiers existed.
    pub fn file_recall_mentions(
        &mut self,
        conversation_uid: &str,
        started_at: Option<&str>,
        session_id: i64,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE recall_mentions
                SET session_id = ?3,
                    conversation_uid = (SELECT uid FROM sessions WHERE id = ?3)
              WHERE session_id IS NULL
                AND (conversation_uid = ?1
                     OR (?2 <> '' AND conversation_started_at = ?2))",
            params![conversation_uid, started_at, session_id],
        )?;
        Ok(())
    }

    /// Folders holding ideas the live conversation recalled that `folder` does
    /// not — one row per folder, most-referenced first.
    ///
    /// Scoped to the current stretch of talking: a resumed conversation keeps
    /// the identity it was born with, so `since` (its `started_at`) keeps an
    /// earlier stretch's recalls from warning about a folder that this one
    /// never reached out to. An idea also evidenced in `folder` is left out —
    /// it is at home here, and switching would gain nothing.
    pub fn recalls_elsewhere(
        &self,
        conversation_uid: &str,
        since: &str,
        folder: i64,
    ) -> Result<Vec<(i64, String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT f.id, f.name, COUNT(DISTINCT rm.idea_id)
               FROM recall_mentions rm
               JOIN evidence e ON e.idea_id = rm.idea_id
               JOIN sessions s ON s.id = e.session_id
               JOIN folders f ON f.id = COALESCE(s.folder_id, 1)
              WHERE rm.conversation_uid = ?1
                AND rm.created_at >= ?2
                AND f.id <> ?3
                AND NOT EXISTS (
                  SELECT 1 FROM evidence e2
                    JOIN sessions s2 ON s2.id = e2.session_id
                   WHERE e2.idea_id = rm.idea_id
                     AND COALESCE(s2.folder_id, 1) = ?3
                )
              GROUP BY f.id, f.name
              ORDER BY COUNT(DISTINCT rm.idea_id) DESC, f.name",
        )?;
        let rows = stmt.query_map(params![conversation_uid, since, folder], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Lines of thought: ideas that keep coming back, and come back together.
    ///
    /// Every conversation is a set of ideas — the ones read out of it, plus
    /// the earlier ones its replies recalled. An idea's `mentions` is how many
    /// conversations hold it. Two ideas are tied by
    ///
    ///   w(a, b) = Σ over conversations holding both of 1 / (|conversation| − 1)
    ///           + the confidence of a duplicate, refines or related link,
    ///
    /// so a long conversation that holds everything ties nothing much, and a
    /// pair brought up together over and over ties strongly. Ideas mentioned
    /// in at least two conversations and tied by at least [`THREAD_TIE`] are
    /// joined; each joined group is a thread, scored
    ///
    ///   score = Σ (mentions − 1) + Σ w over the ties inside it,
    ///
    /// which is how much of the folder's thinking keeps returning to it.
    pub fn idea_threads(&self, folder: Option<i64>) -> Result<Vec<IdeaThread>> {
        use std::collections::{BTreeSet, HashMap};

        let mut titles: HashMap<i64, String> = HashMap::new();
        // Conversation → ideas. Sessions by id; recalls not filed yet by start.
        let mut units: HashMap<String, (Option<i64>, BTreeSet<i64>)> = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT DISTINCT i.id, CASE WHEN i.title = '' THEN i.claim ELSE i.title END, e.session_id
                   FROM evidence e
                   JOIN ideas i ON i.id = e.idea_id
                   JOIN sessions s ON s.id = e.session_id
                  WHERE i.archived = 0 AND s.archived = 0
                    AND (?1 IS NULL OR s.folder_id = ?1)",
            )?;
            let rows = stmt.query_map([folder], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            })?;
            for row in rows {
                let (idea, title, session) = row?;
                titles.insert(idea, title);
                units
                    .entry(format!("s{session}"))
                    .or_insert((Some(session), BTreeSet::new()))
                    .1
                    .insert(idea);
            }
        }
        {
            let mut stmt = self
                .conn
                .prepare("SELECT idea_id, session_id, conversation_uid FROM recall_mentions")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, String>(2)?))
            })?;
            for row in rows {
                let (idea, session, uid) = row?;
                // Only ideas this folder holds; a recall reaching outside it
                // is not part of any thread here.
                if !titles.contains_key(&idea) {
                    continue;
                }
                // The conversation's own identifier first; the started-at
                // string only where an old row never got one.
                let key = match (session, uid.is_empty()) {
                    (Some(id), _) => format!("s{id}"),
                    (None, false) => format!("u{uid}"),
                    (None, true) => continue,
                };
                units.entry(key).or_insert((session, BTreeSet::new())).1.insert(idea);
            }
        }

        let mut mentions: HashMap<i64, usize> = HashMap::new();
        let mut ties: HashMap<(i64, i64), f64> = HashMap::new();
        for (_, ideas) in units.values() {
            for id in ideas {
                *mentions.entry(*id).or_default() += 1;
            }
            if ideas.len() < 2 {
                continue;
            }
            let share = 1.0 / (ideas.len() - 1) as f64;
            let list: Vec<i64> = ideas.iter().copied().collect();
            for (n, a) in list.iter().enumerate() {
                for b in &list[n + 1..] {
                    *ties.entry((*a, *b)).or_default() += share;
                }
            }
        }
        {
            let mut stmt = self.conn.prepare(
                "SELECT idea_a, idea_b, confidence FROM relations
                  WHERE kind IN ('duplicate','refines','related')
                    AND COALESCE(reasoning,'') NOT LIKE 'Walk-back: %'",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, f64>(2)?))
            })?;
            for row in rows {
                let (a, b, c) = row?;
                if a == b || !titles.contains_key(&a) || !titles.contains_key(&b) {
                    continue;
                }
                *ties.entry((a.min(b), a.max(b))).or_default() += c.clamp(0.0, 1.0);
            }
        }

        let recurring = |id: &i64| mentions.get(id).copied().unwrap_or(0) >= 2;
        let mut parent: HashMap<i64, i64> = HashMap::new();
        fn root(parent: &mut HashMap<i64, i64>, id: i64) -> i64 {
            let up = *parent.entry(id).or_insert(id);
            if up == id {
                return id;
            }
            let top = root(parent, up);
            parent.insert(id, top);
            top
        }
        for (&(a, b), &w) in &ties {
            if w >= THREAD_TIE && recurring(&a) && recurring(&b) {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                if ra != rb {
                    parent.insert(ra.max(rb), ra.min(rb));
                }
            }
        }

        let mut groups: HashMap<i64, Vec<i64>> = HashMap::new();
        for id in parent.keys().copied().collect::<Vec<_>>() {
            let r = root(&mut parent, id);
            groups.entry(r).or_default().push(id);
        }
        let mut threads: Vec<IdeaThread> = groups
            .into_values()
            .filter(|g| g.len() >= 2)
            .map(|mut ideas| {
                let inside: BTreeSet<i64> = ideas.iter().copied().collect();
                let tied: f64 = ties
                    .iter()
                    .filter(|((a, b), w)| {
                        inside.contains(a) && inside.contains(b) && **w >= THREAD_TIE
                    })
                    .map(|(_, w)| *w)
                    .sum();
                let returns: usize = ideas.iter().map(|id| mentions[id] - 1).sum();
                ideas.sort_by(|a, b| mentions[b].cmp(&mentions[a]).then(a.cmp(b)));
                let sessions: BTreeSet<i64> = units
                    .values()
                    .filter(|(_, held)| held.iter().any(|id| inside.contains(id)))
                    .filter_map(|(session, _)| *session)
                    .collect();
                IdeaThread {
                    title: titles[&ideas[0]].clone(),
                    score: returns as f64 + tied,
                    ideas: ideas
                        .iter()
                        .map(|id| ThreadIdea {
                            id: *id,
                            title: titles[id].clone(),
                            mentions: mentions[id],
                        })
                        .collect(),
                    sessions: sessions.into_iter().collect(),
                }
            })
            .collect();
        threads.sort_by(|a, b| b.score.total_cmp(&a.score));
        threads.truncate(12);
        Ok(threads)
    }

    pub fn keep_deleted_messages(
        &mut self,
        messages: &[crate::llm::types::Message],
        conversation_started_at: Option<&str>,
        session_id: Option<i64>,
    ) -> Result<()> {
        if messages.is_empty() {
            return Ok(());
        }
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;
        for m in messages {
            let role = match m.role {
                Role::User => "user",
                Role::Assistant => "assistant",
            };
            tx.execute(
                "INSERT INTO deleted_messages
                   (role, text, conversation_started_at, session_id, deleted_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![role, m.content, conversation_started_at, session_id, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// What is in the bin, newest first.
    ///
    /// Deleted messages live in a table of their own and are listed under
    /// negative ids, so the bin can hold both without their ids colliding.
    pub fn trash_list(&self) -> Result<Vec<TrashItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, label, detail, deleted_at
             FROM trash
             ORDER BY deleted_at DESC, id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(TrashItem {
                id: r.get(0)?,
                kind: r.get(1)?,
                label: r.get(2)?,
                detail: r.get(3)?,
                deleted_at: r.get(4)?,
            })
        })?;
        let mut items: Vec<TrashItem> = rows.collect::<rusqlite::Result<_>>()?;
        let mut msgs =
            self.conn.prepare("SELECT id, role, text, deleted_at FROM deleted_messages")?;
        for row in msgs.query_map([], |r| {
            let role: String = r.get(1)?;
            Ok(TrashItem {
                id: -r.get::<_, i64>(0)?,
                kind: "message".into(),
                label: r.get(2)?,
                detail: if role == "user" { "you said" } else { "the AI replied" }.into(),
                deleted_at: r.get(3)?,
            })
        })? {
            items.push(row?);
        }
        let mut defs = self.conn.prepare(
            "SELECT id, term, definition, binned_at FROM definitions WHERE binned_at IS NOT NULL",
        )?;
        for row in defs.query_map([], |r| {
            Ok(TrashItem {
                id: -(DEFINITION_BIN_OFFSET + r.get::<_, i64>(0)?),
                kind: "definition".into(),
                label: r.get(1)?,
                detail: r.get(2)?,
                deleted_at: r.get(3)?,
            })
        })? {
            items.push(row?);
        }
        items.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at).then(b.id.cmp(&a.id)));
        Ok(items)
    }

    /// Put a binned thing back.
    ///
    /// Rows come back under their own ids where those are still free. Where
    /// an id has been taken in the meantime the row lands under a new one and
    /// everything pointing at the old id is re-pointed, so restoring an old
    /// conversation beside new work cannot corrupt either.
    pub fn trash_restore(&mut self, trash_id: i64, md_dir: Option<&Path>) -> Result<()> {
        if let Some(def) = binned_definition(trash_id) {
            self.conn.execute(
                "UPDATE definitions SET binned_at = NULL, archived = 0 WHERE id = ?1",
                [def],
            )?;
            return Ok(());
        }
        if trash_id < 0 {
            return Err(StoreError::Bin(
                "a deleted message has no conversation to go back into".into(),
            ));
        }
        let (kind, payload): (String, String) = self
            .conn
            .query_row("SELECT kind, payload FROM trash WHERE id = ?1", [trash_id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?
            .ok_or(StoreError::Bin("the bin entry is gone".into()))?;
        let data: serde_json::Value = serde_json::from_str(&payload)
            .map_err(|e| StoreError::Bin(format!("the binned record does not parse: {e}")))?;

        // The markdown copy goes back to the folder it came from, under the
        // name its conversation started on, with a suffix when that name is
        // taken — the same rule the archive write runs on.
        let md_file = md_dir.and_then(|dir| {
            data["md"].as_str().filter(|s| !s.is_empty()).map(|_md| {
                let started = data["session"]["started_at"].as_str().unwrap_or("");
                bin_markdown_path(dir, started)
            })
        });
        if let Some(path) = &md_file {
            let md = data["md"].as_str().unwrap_or_default();
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            std::fs::write(path, md).ok();
        }
        let md_path = md_file
            .map(|p| serde_json::json!(p.to_string_lossy().into_owned()))
            .unwrap_or(serde_json::Value::Null);

        let tx = self.conn.transaction()?;
        let mut session_map: std::collections::HashMap<i64, i64> = Default::default();
        let mut turn_map: std::collections::HashMap<i64, i64> = Default::default();
        let mut idea_map: std::collections::HashMap<i64, i64> = Default::default();
        let mut evidence_map: std::collections::HashMap<i64, i64> = Default::default();
        // Notes that came back, for their markdown copies once the rows stand.
        let mut restored_notes: Vec<notes::RestoredNote> = Vec::new();

        match kind.as_str() {
            "session" => {
                // A folder deleted since the conversation was binned does not
                // come back with it; the conversation lands in Root instead.
                let folder = data["session"]["folder_id"].as_i64().unwrap_or(ROOT_FOLDER);
                let folder_gone = !tx
                    .query_row("SELECT 1 FROM folders WHERE id = ?1", [folder], |_| Ok(()))
                    .optional()?
                    .is_some();
                let mut overrides: Vec<(&str, serde_json::Value)> = vec![("md_path", md_path)];
                if folder_gone {
                    overrides.push(("folder_id", serde_json::json!(ROOT_FOLDER)));
                }
                let (old, new) = insert_row(&tx, "sessions", &data["session"], &overrides)?;
                session_map.insert(old, new);
                let sid = serde_json::json!(new);

                for t in data["turns"].as_array().into_iter().flatten() {
                    let (old, new) = insert_row(&tx, "turns", t, &[("session_id", sid.clone())])?;
                    turn_map.insert(old, new);
                }
                // The ideas it was the only supporter of come back before the
                // evidence that points at them.
                for i in data["ideas"].as_array().into_iter().flatten() {
                    let (old, new) = insert_row(&tx, "ideas", i, &[])?;
                    idea_map.insert(old, new);
                }
                for e in data["evidence"].as_array().into_iter().flatten() {
                    // An idea binned in its own right since this conversation
                    // was trashed has nothing left to support; the quote is
                    // dropped rather than failing the whole restore.
                    let idea_id = remapped(&idea_map, e["idea_id"].as_i64());
                    let idea_stands = match idea_id.as_i64() {
                        Some(i) => tx
                            .query_row("SELECT 1 FROM ideas WHERE id = ?1", [i], |_| Ok(()))
                            .optional()?
                            .is_some(),
                        None => false,
                    };
                    if !idea_stands {
                        continue;
                    }
                    let (old, new) = insert_row(
                        &tx,
                        "evidence",
                        e,
                        &[
                            ("session_id", sid.clone()),
                            ("idea_id", idea_id),
                            ("turn_id", remapped(&turn_map, e["turn_id"].as_i64())),
                        ],
                    )?;
                    evidence_map.insert(old, new);
                }
                for r in data["rejected_ideas"].as_array().into_iter().flatten() {
                    insert_row(&tx, "rejected_ideas", r, &[("session_id", sid.clone())])?;
                }
                // Its notes come back linked to wherever it landed, so the
                // next sync finds a note for it already and makes none. Bin
                // entries from before notes rode along have no such key.
                for n in data["notes"].as_array().into_iter().flatten() {
                    restored_notes.push(notes::restore_note(&tx, n, Some(new))?);
                }
                // The ideas this conversation was the only supporter of come
                // back out of the archive with it.
                tx.execute(
                    "UPDATE ideas SET archived = 0 WHERE id IN (
                       SELECT DISTINCT idea_id FROM evidence WHERE session_id = ?1
                     )",
                    [new],
                )?;
            }
            "idea" => {
                // A main idea is filed in a folder, which may be gone by now:
                // it comes back in Root, as a conversation does.
                let mut overrides: Vec<(&str, serde_json::Value)> = Vec::new();
                if data["idea"]["kind"].as_str() == Some("main") {
                    let folder = data["idea"]["folder_id"].as_i64().unwrap_or(ROOT_FOLDER);
                    let folder_gone = tx
                        .query_row("SELECT 1 FROM folders WHERE id = ?1", [folder], |_| Ok(()))
                        .optional()?
                        .is_none();
                    if folder_gone {
                        overrides.push(("folder_id", serde_json::json!(ROOT_FOLDER)));
                    }
                }
                let (old, new) = insert_row(&tx, "ideas", &data["idea"], &overrides)?;
                idea_map.insert(old, new);
            }
            "note" => {
                let was = data["note"]["source_session_id"].as_i64();
                let session = notes::linkable_session(&tx, was)?;
                restored_notes.push(notes::restore_note(&tx, &data["note"], session)?);
            }
            "make_output" => {
                // The output remembers which conversations were in front of
                // the model by id; those follow the restore's remapping.
                let sources = data["output"]["sessions"].as_str().unwrap_or("[]");
                let ids: Vec<i64> =
                    serde_json::from_str(sources).map_err(|e| StoreError::Bin(format!("{e}")))?;
                let remapped_ids: Vec<i64> =
                    ids.iter().map(|id| *session_map.get(id).unwrap_or(id)).collect();
                let sources = serde_json::to_string(&remapped_ids)
                    .map_err(|e| StoreError::Bin(format!("{e}")))?;
                let folder = data["output"]["folder_id"].as_i64().unwrap_or(ROOT_FOLDER);
                let folder_gone = !tx
                    .query_row("SELECT 1 FROM folders WHERE id = ?1", [folder], |_| Ok(()))
                    .optional()?
                    .is_some();
                let mut overrides: Vec<(&str, serde_json::Value)> =
                    vec![("sessions", serde_json::json!(sources))];
                if folder_gone {
                    overrides.push(("folder_id", serde_json::json!(ROOT_FOLDER)));
                }
                insert_row(&tx, "make_outputs", &data["output"], &overrides)?;
            }
            other => return Err(StoreError::Bin(format!("unknown bin entry kind: {other}"))),
        }

        // The ideas' own things, for both kinds that carry ideas. Nudge and
        // dispute rows in an old export are ignored rather than restored.
        for row in data["idea_positions"].as_array().into_iter().flatten() {
            insert_row(
                &tx,
                "positions",
                row,
                &[("idea_id", remapped(&idea_map, row["idea_id"].as_i64()))],
            )?;
        }
        // The quotes of a binned idea come back when the words they quote
        // still stand; a quote whose conversation is gone has nothing to
        // point at and is left behind.
        for row in data["idea_evidence"].as_array().into_iter().flatten() {
            let turn = row["turn_id"].as_i64();
            let turn_stands = match turn {
                Some(t) => tx
                    .query_row("SELECT 1 FROM turns WHERE id = ?1", [t], |_| Ok(()))
                    .optional()?
                    .is_some(),
                None => false,
            };
            if !turn_stands {
                continue;
            }
            match insert_row(
                &tx,
                "evidence",
                row,
                &[
                    ("idea_id", remapped(&idea_map, row["idea_id"].as_i64())),
                    ("session_id", row["session_id"].clone()),
                    ("turn_id", row["turn_id"].clone()),
                ],
            ) {
                Ok((old, new)) => {
                    evidence_map.insert(old, new);
                }
                Err(StoreError::Db(inner)) if is_unique_violation(&inner) => {}
                Err(other) => return Err(other),
            }
        }
        for row in data["idea_revisions"].as_array().into_iter().flatten() {
            // The revision's cause may point at an evidence row that came
            // back under a new id — or that was never binned at all.
            let cause = row["cause_evidence_id"]
                .as_i64()
                .map(|c| serde_json::json!(evidence_map.get(&c).copied().unwrap_or(c)));
            let cause = cause.unwrap_or(serde_json::Value::Null);
            insert_row(
                &tx,
                "idea_revisions",
                row,
                &[
                    ("idea_id", remapped(&idea_map, row["idea_id"].as_i64())),
                    ("cause_evidence_id", cause),
                ],
            )?;
        }
        for row in data["relations"].as_array().into_iter().flatten() {
            // The pair may have been drawn again by reconciliation while the
            // idea sat in the bin. A duplicate pair is dropped rather than
            // failing the whole restore.
            if let Err(e) = insert_row(
                &tx,
                "relations",
                row,
                &[
                    ("idea_a", remapped(&idea_map, row["idea_a"].as_i64())),
                    ("idea_b", remapped(&idea_map, row["idea_b"].as_i64())),
                ],
            ) {
                match e {
                    StoreError::Db(inner) if is_unique_violation(&inner) => {}
                    other => return Err(other),
                }
            }
        }
        // And its place in the hierarchy, where the idea at the other end of
        // each link is still standing.
        if let Some(links) = data["idea_links"].as_array() {
            hierarchy::restore_links(&tx, links, &idea_map)?;
        }

        tx.execute("DELETE FROM trash WHERE id = ?1", [trash_id])?;
        tx.commit()?;

        // Their markdown copies sit beside the conversations' own, as they do
        // for notes everywhere else.
        if let Some(dir) = md_dir.map(crate::notes::mirror_dir) {
            for n in &restored_notes {
                crate::notes::write_mirror(&dir, n.id, &n.title, &n.body);
            }
        }
        Ok(())
    }

    /// Drop one bin entry and its snapshot. This is the delete that cannot be
    /// taken back.
    pub fn trash_purge(&mut self, trash_id: i64) -> Result<()> {
        if let Some(def) = binned_definition(trash_id) {
            self.conn.execute(PURGE_DEFINITION, [def])?;
            return Ok(());
        }
        if trash_id < 0 {
            self.conn.execute("DELETE FROM deleted_messages WHERE id = ?1", [-trash_id])?;
            return Ok(());
        }
        self.conn.execute("DELETE FROM trash WHERE id = ?1", [trash_id])?;
        Ok(())
    }

    /// Empty the bin.
    pub fn trash_empty(&mut self) -> Result<()> {
        self.conn.execute("DELETE FROM trash", [])?;
        self.conn.execute("DELETE FROM deleted_messages", [])?;
        self.conn.execute(
            "UPDATE definitions SET archived = 2, binned_at = NULL, definition = ''
              WHERE binned_at IS NOT NULL",
            [],
        )?;
        Ok(())
    }

    /// Set the AI-generated title, unless someone has already named this
    /// conversation by hand — a re-extraction must never quietly rename it back.
    pub fn set_session_title_ai(&mut self, session_id: i64, title: &str) -> Result<()> {
        let title = crate::extract::prompt::clean_title(title);
        if title.is_empty() {
            return Ok(());
        }
        self.conn.execute(
            "UPDATE sessions SET title = ?2 WHERE id = ?1 AND title_locked = 0",
            params![session_id, title],
        )?;
        Ok(())
    }

    /// Clean the model titles an older read stored with the reply's structure
    /// still on them (see `clean_title`). A title the person wrote is theirs
    /// and is left as it is. Returns how many were changed.
    pub fn repair_leaked_titles(&mut self) -> Result<usize> {
        let rows: Vec<(i64, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, title FROM sessions WHERE title_locked = 0 AND title IS NOT NULL",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut n = 0;
        for (id, title) in rows {
            let clean = crate::extract::prompt::clean_title(&title);
            if clean != title {
                self.conn
                    .execute("UPDATE sessions SET title = ?2 WHERE id = ?1", params![id, clean])?;
                n += 1;
            }
        }
        Ok(n)
    }

    /// Write the category and a working title a live conversation was given
    /// onto its filed session. The title respects the person's own rename; a
    /// category the person has already chosen is never overwritten by the
    /// guess.
    pub fn set_session_annotation(
        &mut self,
        session_id: i64,
        title: &str,
        category: &str,
    ) -> Result<()> {
        // The category here is a guess made from the first words. Once the
        // person has picked one themselves the column is locked, and the guess
        // leaves it alone: the title is still written.
        self.conn.execute(
            "UPDATE sessions SET
                    category = CASE WHEN category_locked = 0 AND ?2 <> '' THEN ?2 ELSE category END,
                    title = CASE WHEN title_locked = 0 THEN ?3 ELSE title END
              WHERE id = ?1",
            params![session_id, category, title],
        )?;
        Ok(())
    }

    /// File a conversation under one category — what the person's own picker
    /// writes. Locked, so the app's own guesses never move it again.
    pub fn set_session_category(&mut self, session_id: i64, category: &str) -> Result<()> {
        self.refuse_note_session(session_id)?;
        self.conn.execute(
            "UPDATE sessions SET category = ?2, category_locked = 1 WHERE id = ?1",
            params![session_id, category.trim()],
        )?;
        Ok(())
    }

    /// The categories the person added, with their kind and what they hold.
    pub fn category_meta(&self) -> Result<Vec<CategoryMeta>> {
        let mut stmt =
            self.conn.prepare("SELECT name, kind, hint FROM category_kinds ORDER BY name")?;
        let rows = stmt.query_map([], |r| {
            Ok(CategoryMeta { name: r.get(0)?, kind: r.get(1)?, hint: r.get(2)? })
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Say which kind a category the person added sits under, and what it holds.
    pub fn set_category_meta(&mut self, name: &str, kind: &str, hint: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO category_kinds (name, kind, hint) VALUES (?1, ?2, ?3)
             ON CONFLICT(name) DO UPDATE SET kind = excluded.kind, hint = excluded.hint",
            params![name.trim(), kind.trim(), hint.trim()],
        )?;
        Ok(())
    }

    /// The defaults the person hid: never offered and never guessed.
    pub fn hidden_categories(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("SELECT name FROM hidden_categories ORDER BY name")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Bring every hidden default back.
    pub fn reset_hidden_categories(&mut self) -> Result<()> {
        self.conn.execute("DELETE FROM hidden_categories", [])?;
        Ok(())
    }

    /// How many conversations wear each category, bin included.
    pub fn category_usage(&self) -> Result<Vec<(String, i64)>> {
        let mut stmt = self.conn.prepare(
            "SELECT category, COUNT(*) FROM sessions WHERE category <> '' AND kind = 'chat'
             GROUP BY category ORDER BY category",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Rename a category the person added: every conversation wearing it wears
    /// the new word, and its kind and hint go with it. Never onto a name
    /// already there — two categories are not merged by a rename. A default
    /// keeps its name. Returns how many conversations moved.
    pub fn rename_category(&mut self, from: &str, to: &str) -> Result<usize> {
        let (from, to) = (from.trim(), to.trim());
        if from.is_empty() || to.is_empty() || from == to {
            return Ok(0);
        }
        if DEFAULT_CATEGORIES.iter().any(|(n, _, _)| *n == from) {
            return Err(StoreError::Other(format!("\"{from}\" is a default and keeps its name")));
        }
        let taken: bool = DEFAULT_CATEGORIES.iter().any(|(n, _, _)| *n == to)
            || self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM sessions WHERE category = ?1)
                     OR EXISTS(SELECT 1 FROM category_kinds WHERE name = ?1)",
                [to],
                |r| r.get(0),
            )?;
        if taken {
            return Err(StoreError::Other(format!("\"{to}\" is already a category")));
        }
        let tx = self.conn.transaction()?;
        let n =
            tx.execute("UPDATE sessions SET category = ?2 WHERE category = ?1", params![from, to])?;
        tx.execute("UPDATE category_kinds SET name = ?2 WHERE name = ?1", params![from, to])?;
        tx.commit()?;
        Ok(n)
    }

    /// Delete a category: every conversation wearing it wears none, locked so
    /// the app's guesses do not put it straight back. A category the person
    /// added loses its kind and hint; a default is hidden instead, so resetting
    /// the defaults can bring it back. Returns how many conversations it left.
    pub fn delete_category(&mut self, name: &str) -> Result<usize> {
        let name = name.trim();
        if name.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            "UPDATE sessions SET category = '', category_locked = 1 WHERE category = ?1",
            [name],
        )?;
        tx.execute("DELETE FROM category_kinds WHERE name = ?1", [name])?;
        if DEFAULT_CATEGORIES.iter().any(|(n, _, _)| *n == name) {
            tx.execute("INSERT OR IGNORE INTO hidden_categories (name) VALUES (?1)", [name])?;
        }
        tx.commit()?;
        Ok(n)
    }

    /// File a conversation under a category the app inferred. Never a new one
    /// and never over a category the person chose: this only writes down a
    /// category already in use.
    pub fn file_session_category(&mut self, session_id: i64, category: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET category = ?2 WHERE id = ?1 AND category_locked = 0",
            params![session_id, category.trim()],
        )?;
        Ok(())
    }

    /// The read's retrieval labels for what is in the conversation. Written
    /// whole on each full read — the newest read has seen the whole of what
    /// the conversation now is, so its word is the one kept.
    pub fn set_session_subtags(&mut self, session_id: i64, subtags: &[String]) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET subtags = ?2 WHERE id = ?1",
            params![session_id, subtags.join(", ")],
        )?;
        Ok(())
    }

    /// Replace one session's definitions with what a read just found.
    ///
    /// One taken off the list stays off, and one the person rewrote stays as
    /// they wrote it: reading the conversation again does not put back a term
    /// hidden for it, or add a second copy beside an edited one.
    pub fn replace_definitions(
        &mut self,
        session_id: i64,
        found: &[crate::extract::VerifiedDefinition],
        partial: bool,
    ) -> Result<()> {
        let tx = self.conn.transaction()?;
        // A read of only the new turns adds to what the earlier read found.
        if !partial {
            tx.execute(
                "DELETE FROM definitions
                  WHERE session_id = ?1 AND archived = 0 AND edited = 0 AND binned_at IS NULL",
                [session_id],
            )?;
        }
        let now = Utc::now().to_rfc3339();
        for d in found {
            let term = d.raw.term.trim();
            // An edit can rename the term, so the quote it was said in counts too.
            let kept: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM definitions
                  WHERE session_id = ?1 AND (archived <> 0 OR edited = 1 OR binned_at IS NOT NULL)
                    AND (lower(term) = lower(?2) OR quote = ?3))",
                params![session_id, term, d.located.matched_text],
                |r| r.get(0),
            )?;
            if kept {
                continue;
            }
            tx.execute(
                "INSERT INTO definitions (session_id, turn_id, term, definition, quote, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    session_id,
                    d.located.turn_id,
                    term,
                    d.raw.definition.trim(),
                    d.located.matched_text,
                    now
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Definitions in one folder, or in all of them, newest conversation first.
    /// Only conversations that still exist: one in the bin hides its own. A term
    /// coined from notes has no conversation and is listed in the folder of its
    /// first note.
    pub fn definitions(&self, folder: Option<i64>) -> Result<Vec<Definition>> {
        self.definitions_where(folder, 0)
    }

    /// Definitions set aside, from every folder.
    pub fn archived_definitions(&self) -> Result<Vec<Definition>> {
        self.definitions_where(None, 1)
    }

    fn definitions_where(&self, folder: Option<i64>, archived: i64) -> Result<Vec<Definition>> {
        // `session_id = 0` is a term coined from notes: no conversation to join,
        // so it carries its own date and folder.
        let mut stmt = self.conn.prepare_cached(
            "SELECT d.id, d.term, d.definition, d.quote, d.session_id,
                    CASE WHEN d.session_id = 0 THEN d.created_at ELSE s.started_at END,
                    CASE WHEN d.session_id = 0 THEN '' ELSE s.title END,
                    d.origin, d.note_ids
               FROM definitions d LEFT JOIN sessions s ON s.id = d.session_id
              WHERE d.archived = ?2 AND d.binned_at IS NULL
                AND (d.session_id = 0 OR s.id IS NOT NULL)
                AND (?1 IS NULL OR COALESCE(
                       CASE WHEN d.session_id = 0 THEN d.folder_id ELSE s.folder_id END, 1) = ?1)
              ORDER BY 6 DESC, d.id",
        )?;
        let rows = stmt.query_map(params![folder, archived], |r| {
            let note_ids: String = r.get(8)?;
            Ok(Definition {
                id: r.get(0)?,
                term: r.get(1)?,
                definition: r.get(2)?,
                quote: r.get(3)?,
                session_id: r.get(4)?,
                started_at: r.get(5)?,
                session_title: r.get(6)?,
                origin: r.get(7)?,
                note_ids: note_ids.split(',').filter_map(|n| n.trim().parse().ok()).collect(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Set one aside, or put it back on the list. Either way a re-read
    /// leaves it where it is.
    pub fn set_definition_archived(&mut self, definition_id: i64, archived: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE definitions SET archived = ?2 WHERE id = ?1 AND binned_at IS NULL",
            params![definition_id, archived as i64],
        )?;
        Ok(())
    }

    /// Move one to the trash bin. The row stays, so a re-read knows not to
    /// add it back, and a restore puts it on the list.
    pub fn trash_definition(&mut self, definition_id: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE definitions SET binned_at = ?2 WHERE id = ?1 AND archived <> 2",
            params![definition_id, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// The person's own wording for a term or what it means. Marked edited,
    /// so a re-read keeps it instead of putting the found version back.
    pub fn edit_definition(
        &mut self,
        definition_id: i64,
        term: &str,
        definition: &str,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE definitions SET term = ?2, definition = ?3, edited = 1 WHERE id = ?1",
            params![definition_id, term.trim(), definition.trim()],
        )?;
        Ok(())
    }

    /// Keep a term coined from notes, and return its id.
    ///
    /// Stored beside the ones found in conversations but tied to no
    /// conversation (`session_id` and `turn_id` are 0, which no session is), so
    /// reading a conversation again never touches it. It can be set aside,
    /// binned and restored like any other. `quote` is the first of the words
    /// that supported it, if any. Notes that no longer exist are not recorded,
    /// and the folder is the first remaining note's, or Root.
    ///
    /// A name already on the list, whatever its case, is refused: two meanings
    /// for one word is a contradiction, not a second term.
    pub fn accept_term(
        &mut self,
        term: &str,
        definition: &str,
        note_ids: &[i64],
        quote: Option<&str>,
    ) -> Result<i64> {
        let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
        let definition = definition.trim();
        if term.is_empty() {
            return Err(StoreError::Other("A term needs a name.".into()));
        }
        if definition.is_empty() {
            return Err(StoreError::Other("A term needs a definition.".into()));
        }
        let lower = term.to_lowercase();
        if self.definitions_where(None, 0)?.iter().any(|d| d.term.to_lowercase() == lower) {
            return Err(StoreError::Other(format!("\"{term}\" is already one of your terms.")));
        }

        let mut ids: Vec<i64> = Vec::new();
        let mut folder: Option<i64> = None;
        for &id in note_ids {
            let filed: Option<i64> = self
                .conn
                .query_row("SELECT folder_id FROM notes WHERE id = ?1", [id], |r| r.get(0))
                .optional()?;
            if let Some(filed) = filed.filter(|_| !ids.contains(&id)) {
                folder.get_or_insert(filed);
                ids.push(id);
            }
        }
        self.conn.execute(
            "INSERT INTO definitions
               (session_id, turn_id, term, definition, quote, created_at, origin, note_ids,
                folder_id)
             VALUES (0, 0, ?1, ?2, ?3, ?4, 'coined', ?5, ?6)",
            params![
                term,
                definition,
                quote.map(str::trim).unwrap_or_default(),
                Utc::now().to_rfc3339(),
                ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","),
                folder.unwrap_or(ROOT_FOLDER),
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// A person's own name for the conversation. Locked in, so it survives
    /// re-extraction.
    pub fn rename_idea(&mut self, idea_id: i64, title: &str) -> Result<()> {
        self.conn.execute("UPDATE ideas SET title = ?2 WHERE id = ?1", params![idea_id, title])?;
        Ok(())
    }

    /// Every idea carrying `from` moves to `to`; "" leaves them untagged.
    pub fn rename_tag(&mut self, from: &str, to: &str) -> Result<usize> {
        Ok(self.conn.execute("UPDATE ideas SET tag = ?2 WHERE tag = ?1", params![from, to])?)
    }

    pub fn rename_session(&mut self, session_id: i64, title: &str) -> Result<()> {
        self.refuse_note_session(session_id)?;
        self.conn.execute(
            "UPDATE sessions SET title = ?2, title_locked = 1 WHERE id = ?1",
            params![session_id, title.trim()],
        )?;
        Ok(())
    }

    /// Every folder, Root first, then by name.
    pub fn folders(&self) -> Result<Vec<Folder>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT f.id, f.name,
                    (SELECT COUNT(*) FROM sessions s WHERE s.folder_id = f.id AND s.kind = 'chat')
             FROM folders f
             ORDER BY (f.id <> 1), f.name",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Folder { id: r.get(0)?, name: r.get(1)?, session_count: r.get(2)? })
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    pub fn create_folder(&mut self, name: &str) -> Result<i64> {
        let name = name.trim();
        if let Some(id) = self
            .conn
            .query_row("SELECT id FROM folders WHERE name = ?1", [name], |r| r.get::<_, i64>(0))
            .optional()?
        {
            return Ok(id);
        }
        self.conn.execute(
            "INSERT INTO folders (name, created_at) VALUES (?1, ?2)",
            params![name, Utc::now().to_rfc3339()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn rename_folder(&mut self, folder_id: i64, name: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE folders SET name = ?2 WHERE id = ?1",
            params![folder_id, name.trim()],
        )?;
        Ok(())
    }

    /// Remove a folder, moving whatever was in it back to Root.
    ///
    /// Deleting the conversations too would make a tidy-up destructive, which
    /// is never what moving things between folders should mean.
    pub fn delete_folder(&mut self, folder_id: i64) -> Result<()> {
        if folder_id == ROOT_FOLDER {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE sessions SET folder_id = ?2 WHERE folder_id = ?1",
            params![folder_id, ROOT_FOLDER],
        )?;
        // Things made from the folder go back to Root too, rather than being
        // left pointing at a folder that no longer exists.
        tx.execute(
            "UPDATE make_outputs SET folder_id = ?2 WHERE folder_id = ?1",
            params![folder_id, ROOT_FOLDER],
        )?;
        tx.execute(
            "UPDATE notes SET folder_id = ?2 WHERE folder_id = ?1",
            params![folder_id, ROOT_FOLDER],
        )?;
        // Terms coined from notes are filed by folder, as the notes are.
        tx.execute(
            "UPDATE definitions SET folder_id = ?2 WHERE session_id = 0 AND folder_id = ?1",
            params![folder_id, ROOT_FOLDER],
        )?;
        // So are main ideas, which have no conversation to follow.
        tx.execute(
            "UPDATE ideas SET folder_id = ?2 WHERE kind = 'main' AND folder_id = ?1",
            params![folder_id, ROOT_FOLDER],
        )?;
        tx.execute("DELETE FROM folders WHERE id = ?1", [folder_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Fold one folder into another.
    ///
    /// Everything filed in `from` — its conversations and everything made out
    /// of them — moves into `into`, and `from` goes away. Deliberately not a
    /// delete: nothing is destroyed, and the two lines of thinking end up
    /// beside each other where they can be told apart again by hand.
    pub fn merge_folders(&mut self, from: i64, into: i64) -> Result<()> {
        // Root cannot be absorbed, and a folder cannot be merged into itself.
        if from == into || from == ROOT_FOLDER {
            return Ok(());
        }
        // A folder deleted in the meantime is not a target; land in Root.
        let into = if self
            .conn
            .query_row("SELECT 1 FROM folders WHERE id = ?1", [into], |_| Ok(()))
            .optional()?
            .is_some()
        {
            into
        } else {
            ROOT_FOLDER
        };
        let name_of = |id: i64| -> Result<String> {
            Ok(self
                .conn
                .query_row("SELECT name FROM folders WHERE id = ?1", [id], |r| r.get(0))
                .optional()?
                .unwrap_or_default())
        };
        let (from_name, into_name) = (name_of(from)?, name_of(into)?);
        let ids_in = |sql: &str| -> Result<Vec<i64>> {
            Ok(self
                .conn
                .prepare(sql)?
                .query_map([from], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        };
        let sessions = ids_in("SELECT id FROM sessions WHERE folder_id = ?1")?;
        let outputs = ids_in("SELECT id FROM make_outputs WHERE folder_id = ?1")?;
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO folder_merges
                 (from_id, from_name, into_id, into_name, session_ids, output_ids, merged_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                from,
                from_name,
                into,
                into_name,
                serde_json::to_string(&sessions).unwrap_or_default(),
                serde_json::to_string(&outputs).unwrap_or_default(),
                Utc::now().to_rfc3339()
            ],
        )?;
        tx.execute("UPDATE sessions SET folder_id = ?2 WHERE folder_id = ?1", params![from, into])?;
        tx.execute(
            "UPDATE make_outputs SET folder_id = ?2 WHERE folder_id = ?1",
            params![from, into],
        )?;
        tx.execute("UPDATE notes SET folder_id = ?2 WHERE folder_id = ?1", params![from, into])?;
        tx.execute(
            "UPDATE definitions SET folder_id = ?2 WHERE session_id = 0 AND folder_id = ?1",
            params![from, into],
        )?;
        // Main ideas follow their folder. The merge record names conversations
        // and outputs only, so taking the merge apart leaves them where they are.
        tx.execute(
            "UPDATE ideas SET folder_id = ?2 WHERE kind = 'main' AND folder_id = ?1",
            params![from, into],
        )?;
        tx.execute("DELETE FROM folders WHERE id = ?1", [from])?;
        tx.commit()?;
        Ok(())
    }

    /// Every folder merge ever made, newest first.
    pub fn folder_merges(&self) -> Result<Vec<FolderMerge>> {
        let mut st = self.conn.prepare(
            "SELECT id, from_id, from_name, into_id, into_name, session_ids, output_ids,
                    merged_at, undone_at
             FROM folder_merges ORDER BY id DESC",
        )?;
        let rows = st
            .query_map([], |r| {
                let ids = |s: String| serde_json::from_str::<Vec<i64>>(&s).unwrap_or_default();
                Ok(FolderMerge {
                    id: r.get(0)?,
                    from_id: r.get(1)?,
                    from_name: r.get(2)?,
                    into_id: r.get(3)?,
                    into_name: r.get(4)?,
                    session_ids: ids(r.get(5)?),
                    output_ids: ids(r.get(6)?),
                    merged_at: r.get(7)?,
                    undone_at: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(rows)
    }

    /// Take a merge apart: the folder comes back under its old name and what
    /// came across with it goes back in — only what still sits where the merge
    /// left it, so anything moved since stays where the person put it.
    /// Returns the restored folder's id.
    pub fn unmerge_folders(&mut self, merge_id: i64) -> Result<i64> {
        let m = self
            .folder_merges()?
            .into_iter()
            .find(|m| m.id == merge_id)
            .ok_or_else(|| StoreError::Other(format!("no merge {merge_id}")))?;
        if m.undone_at.is_some() {
            return Err(StoreError::Other("that merge was already undone".into()));
        }
        let name = if m.from_name.trim().is_empty() { "Unmerged" } else { m.from_name.as_str() };
        let folder = self.create_folder(name)?;
        let tx = self.conn.transaction()?;
        for id in &m.session_ids {
            tx.execute(
                "UPDATE sessions SET folder_id = ?2 WHERE id = ?1 AND folder_id = ?3",
                params![id, folder, m.into_id],
            )?;
            // The notes of those conversations went across with them, so they
            // come back with them. A page with no conversation behind it was
            // not recorded by the merge and stays where it is.
            tx.execute(
                "UPDATE notes SET folder_id = ?2 WHERE source_session_id = ?1 AND folder_id = ?3",
                params![id, folder, m.into_id],
            )?;
        }
        for id in &m.output_ids {
            tx.execute(
                "UPDATE make_outputs SET folder_id = ?2 WHERE id = ?1 AND folder_id = ?3",
                params![id, folder, m.into_id],
            )?;
        }
        // The merge record named every session in the folder, a note's hidden log
        // among them, but not a page of its own. The logs go where their notes
        // are, so a note and its log are never in different folders.
        note_maps::follow_all(&tx)?;
        tx.execute(
            "UPDATE folder_merges SET undone_at = ?2, restored_id = ?3 WHERE id = ?1",
            params![merge_id, Utc::now().to_rfc3339(), folder],
        )?;
        tx.commit()?;
        Ok(folder)
    }

    /// Which folder a conversation is filed in.
    /// How many turns the last read of this conversation covered.
    pub fn digested_turns(&self, session_id: i64) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT digested_turns FROM sessions WHERE id = ?1",
            [session_id],
            |r| r.get(0),
        )?)
    }

    pub fn session_folder(&self, session_id: i64) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(folder_id, 1) FROM sessions WHERE id = ?1",
            [session_id],
            |r| r.get(0),
        )?)
    }

    /// File a conversation in a folder, and the notes it became with it.
    pub fn set_session_folder(&mut self, session_id: i64, folder_id: i64) -> Result<()> {
        self.refuse_note_session(session_id)?;
        let tx = self.conn.transaction()?;
        put_session_in_folder(&tx, session_id, folder_id)?;
        tx.commit()?;
        Ok(())
    }

    /// Where a filed conversation's branches sit among its turns.
    pub fn set_session_forks(
        &mut self,
        session_id: i64,
        spans: &[crate::journal::ForkSpan],
    ) -> Result<()> {
        let json = (!spans.is_empty()).then(|| serde_json::to_string(spans).unwrap_or_default());
        self.conn
            .execute("UPDATE sessions SET forks = ?2 WHERE id = ?1", params![session_id, json])?;
        Ok(())
    }

    pub fn session_forks(&self, session_id: i64) -> Result<Vec<crate::journal::ForkSpan>> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT forks FROM sessions WHERE id = ?1", [session_id], |r| r.get(0))
            .optional()?
            .flatten();
        Ok(json.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default())
    }

    /// Set a conversation aside or bring it back, and the notes it became with
    /// it.
    pub fn set_session_archived(&mut self, session_id: i64, archived: bool) -> Result<()> {
        self.refuse_note_session(session_id)?;
        let tx = self.conn.transaction()?;
        put_session_archived(&tx, session_id, archived)?;
        tx.commit()?;
        Ok(())
    }

    /// Clear `extracting` marks left behind by a crash or a hard quit.
    ///
    /// Called at startup. Without it a session interrupted mid-extraction stays
    /// marked as in-progress forever, and the queue quietly skips it — the user
    /// loses that session's ideas with no error anywhere.
    pub fn reset_stale_extractions(&self) -> Result<usize> {
        // A re-read interrupted by a crash goes back to being a read
        // conversation, still queued, still holding its earlier ideas; only a
        // first read goes back to waiting, unread. Either way it is picked up
        // again, so an interrupted read never silently drops out of the queue.
        Ok(self.conn.execute(
            "UPDATE sessions
                SET extract_state = CASE WHEN reread_queued = 1 THEN 'done' ELSE 'pending' END
              WHERE extract_state = 'extracting'",
            [],
        )?)
    }

    pub fn set_extract_state(
        &self,
        session_id: i64,
        state: &str,
        error: Option<&str>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE sessions SET extract_state = ?2, extract_error = ?3 WHERE id = ?1",
            params![session_id, state, error],
        )?;
        Ok(())
    }

    // ------------------------------------------------- things a folder made

    /// Keep what a folder was made into, and say where it came from.
    #[allow(clippy::too_many_arguments)]
    pub fn save_make_output(
        &mut self,
        folder_id: i64,
        title: &str,
        summary: &str,
        content: &str,
        format: &str,
        prompt: &str,
        session_ids: &[i64],
    ) -> Result<i64> {
        let now = Utc::now().to_rfc3339();
        let sessions = serde_json::to_string(session_ids).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "INSERT INTO make_outputs
                 (folder_id, title, summary, content, format, prompt, sessions, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?8)",
            params![folder_id, title, summary, content, format, prompt, sessions, now],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Everything a folder was made into, newest first. Empty folder means all
    /// of them, the same rule the ideas list runs on.
    pub fn list_make_outputs(&self, folder: Option<i64>) -> Result<Vec<MakeOutputRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, folder_id, title, summary, content, format, prompt, sessions,
                    archived, created_at, updated_at
             FROM make_outputs
             WHERE (?1 IS NULL OR folder_id = ?1)
             ORDER BY id DESC",
        )?;
        let rows = stmt
            .query_map([folder], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, String>(9)?,
                    r.get::<_, String>(10)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(
                |(
                    id,
                    folder_id,
                    title,
                    summary,
                    content,
                    format,
                    prompt,
                    sessions,
                    archived,
                    created_at,
                    updated_at,
                )| {
                    Ok(MakeOutputRow {
                        id,
                        folder_id,
                        title,
                        summary,
                        content,
                        format,
                        prompt,
                        sessions: self.output_sources(&sessions)?,
                        archived: archived != 0,
                        created_at,
                        updated_at,
                    })
                },
            )
            .collect()
    }

    /// Put an output out of the way, or bring it back. Nothing is destroyed.
    pub fn set_make_output_archived(&mut self, id: i64, archived: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE make_outputs SET archived = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, archived as i64, Utc::now().to_rfc3339()],
        )?;
        Ok(())
    }

    /// One output, by id.
    ///
    /// A direct lookup rather than listing every output (with the full text of
    /// each) and finding the one. Opening a document is the common path.
    pub fn get_make_output(&self, id: i64) -> Result<Option<MakeOutputRow>> {
        let row = self
            .conn
            .query_row(
                "SELECT id, folder_id, title, summary, content, format, prompt, sessions,
                        archived, created_at, updated_at
                 FROM make_outputs WHERE id = ?1",
                [id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, i64>(8)?,
                        r.get::<_, String>(9)?,
                        r.get::<_, String>(10)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            id,
            folder_id,
            title,
            summary,
            content,
            format,
            prompt,
            sessions,
            archived,
            created_at,
            updated_at,
        )) = row
        else {
            return Ok(None);
        };
        Ok(Some(MakeOutputRow {
            id,
            folder_id,
            title,
            summary,
            content,
            format,
            prompt,
            sessions: self.output_sources(&sessions)?,
            archived: archived != 0,
            created_at,
            updated_at,
        }))
    }

    /// Replace an output's text — by hand, or after the model revised it.
    ///
    /// The summary is cut from the new text, so the card never describes a
    /// version that is no longer there. An empty title keeps the stored one.
    pub fn update_make_output(
        &mut self,
        id: i64,
        content: &str,
        title: Option<&str>,
    ) -> Result<()> {
        let (_derived, summary) = summarize_output(content);
        self.conn.execute(
            "UPDATE make_outputs
             SET content = ?2, summary = ?3,
                 title = COALESCE(NULLIF(?4, ''), title),
                 updated_at = ?5
             WHERE id = ?1",
            params![
                id,
                content,
                summary,
                title.map(|t| t.trim()).unwrap_or(""),
                Utc::now().to_rfc3339()
            ],
        )?;
        Ok(())
    }

    /// Resolve a stored JSON id list into the conversations' current names,
    /// and what state each one is in now.
    fn output_sources(&self, json: &str) -> Result<Vec<MakeOutputSource>> {
        let ids: Vec<i64> = serde_json::from_str(json).unwrap_or_default();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for id in ids {
            // Still a live conversation: name it and say whether it is current
            // or archived.
            let live: Option<(String, i64)> = self
                .conn
                .query_row(
                    "SELECT COALESCE(NULLIF(title, ''), substr(transcript, 1, 60)), archived
                     FROM sessions WHERE id = ?1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((title, archived)) = live {
                out.push(MakeOutputSource {
                    session_id: id,
                    title,
                    status: if archived != 0 { "archived".into() } else { "active".into() },
                    trash_id: None,
                });
                continue;
            }
            // Gone from the table. It may be recoverable from the bin — the
            // snapshot stores the session under `payload.session.id` — or it
            // may be genuinely lost.
            let binned: Option<(i64, String)> = self
                .conn
                .query_row(
                    "SELECT id, label FROM trash
                     WHERE kind = 'session'
                       AND json_extract(payload, '$.session.id') = ?1
                     ORDER BY id DESC LIMIT 1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match binned {
                Some((trash_id, label)) => out.push(MakeOutputSource {
                    session_id: id,
                    title: if label.trim().is_empty() {
                        format!("Conversation {id}")
                    } else {
                        label
                    },
                    status: "trashed".into(),
                    trash_id: Some(trash_id),
                }),
                None => out.push(MakeOutputSource {
                    session_id: id,
                    title: format!("Conversation {id}"),
                    status: "missing".into(),
                    trash_id: None,
                }),
            }
        }
        Ok(out)
    }
}
/// One thing a folder was made into.
///
/// `sessions` is the resolved list of conversations that were in front of the
/// model — read from the stored ids, so a later rename is what the page shows.
#[derive(Debug, Clone, Serialize)]
pub struct MakeOutputRow {
    pub id: i64,
    pub folder_id: i64,
    pub title: String,
    pub summary: String,
    /// The whole text, carried by the list too: an output is read to be
    /// edited more often than not, and a second fetch per row would be a
    /// query each just to keep this struct honest about its own name.
    pub content: String,
    pub format: String,
    pub prompt: String,
    pub sessions: Vec<MakeOutputSource>,
    /// Put out of the way without being thrown away.
    pub archived: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// A conversation one of these was made out of.
#[derive(Debug, Clone, Serialize)]
pub struct MakeOutputSource {
    pub session_id: i64,
    pub title: String,
    /// active | archived | trashed | missing. The output remembers the
    /// conversations it was made from; what has since happened to them is
    /// what this says, so the page can offer to bring them back.
    pub status: String,
    /// The bin entry, when the conversation is sitting in it — the handle for
    /// putting it back.
    pub trash_id: Option<i64>,
}

/// Cut a title and a summary out of the text itself.
///
/// A model call to write one would double the cost of every output and could
/// disagree with what was actually written. The first paragraph, trimmed, is
/// the honest thing: it is the top of the document, not an opinion of it.
/// Returns the title and the summary.
pub fn summarize_output(content: &str) -> (String, String) {
    let mut title = String::new();
    let mut first_paragraph = String::new();
    let mut in_paragraph = false;
    for line in content.lines() {
        let line = line.trim();
        if line.is_empty() {
            if in_paragraph {
                break;
            }
            continue;
        }
        if line.starts_with('#') {
            if title.is_empty() {
                title = line.trim_start_matches('#').trim().to_string();
            }
            continue;
        }
        if line.starts_with("```") || line.starts_with('>') || line.starts_with("---") {
            continue;
        }
        if !in_paragraph {
            first_paragraph = line.to_string();
            in_paragraph = true;
        } else {
            first_paragraph.push(' ');
            first_paragraph.push_str(line);
        }
        // A couple of sentences is what a card wants; more is the document.
        if first_paragraph.len() > 320 {
            break;
        }
    }
    let mut summary = first_paragraph;
    if summary.chars().count() > 260 {
        summary = summary.chars().take(256).collect::<String>() + "…";
    }
    (title, summary)
}

/// What two ideas have to share to count as the same one: their words, with
/// case, punctuation and spacing set aside.
fn same_idea_key(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_alphanumeric() { c.to_lowercase().next().unwrap_or(c) } else { ' ' })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// One node per idea, however many times it was said.
///
/// Reconciliation attaches a repeat to the idea it repeats, but ideas saved
/// before that check still have rows of their own. Two nodes with the same
/// name read as one thought, so they are drawn as one: the oldest keeps its
/// node and every line to the others moves onto it. Nothing is merged in the
/// database — this is only how the map draws them. A pair recorded as
/// contradicting each other is left apart, since that line is the point.
fn collapse_repeated_ideas(g: &mut Graph) {
    use std::collections::{HashMap, HashSet};
    let idea_of = |node: &str| node.strip_prefix('i').and_then(|n| n.parse::<i64>().ok());

    let opposed: HashSet<(i64, i64)> = g
        .edges
        .iter()
        .filter(|e| e.kind == "contradicts")
        .filter_map(|e| {
            let (a, b) = (idea_of(&e.source)?, idea_of(&e.target)?);
            Some((a.min(b), a.max(b)))
        })
        .collect();

    let mut ideas: Vec<(i64, String)> = g
        .nodes
        .iter()
        .filter(|n| n.kind == "idea")
        .filter_map(|n| Some((n.idea_id?, same_idea_key(&n.label))))
        .filter(|(_, key)| !key.is_empty())
        .collect();
    ideas.sort_by_key(|(id, _)| *id);
    let mut kept: HashMap<String, Vec<i64>> = HashMap::new();
    let mut merged: HashMap<i64, i64> = HashMap::new();
    for (id, key) in ideas {
        let group = kept.entry(key).or_default();
        match group.iter().find(|&&c| !opposed.contains(&(c.min(id), c.max(id)))) {
            Some(&canon) => {
                merged.insert(id, canon);
            }
            None => group.push(id),
        }
    }
    if merged.is_empty() {
        return;
    }

    // What the folded-away nodes carried, handed to the one that stays:
    // whether it was just revised, and the largest weight among them.
    type Carried = (bool, i64);
    let mut carried: HashMap<i64, Carried> = HashMap::new();
    for n in g.nodes.iter().filter(|n| n.kind == "idea") {
        if let Some(&canon) = n.idea_id.and_then(|i| merged.get(&i)) {
            let c = carried.entry(canon).or_default();
            c.0 |= n.just_revised;
            c.1 = c.1.max(n.weight);
        }
    }
    g.nodes.retain(|n| !(n.kind == "idea" && n.idea_id.is_some_and(|i| merged.contains_key(&i))));

    let moved = |node: &str| match idea_of(node).and_then(|i| merged.get(&i)) {
        Some(canon) => format!("i{canon}"),
        None => node.to_string(),
    };
    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    for mut e in std::mem::take(&mut g.edges) {
        e.source = moved(&e.source);
        e.target = moved(&e.target);
        if e.source == e.target {
            continue;
        }
        let ends = if e.source < e.target {
            (e.source.clone(), e.target.clone())
        } else {
            (e.target.clone(), e.source.clone())
        };
        if seen.insert((ends.0, ends.1, e.kind.clone())) {
            g.edges.push(e);
        }
    }

    let mut conversations: HashMap<&str, HashSet<&str>> = HashMap::new();
    for e in g.edges.iter().filter(|e| e.kind == "from") {
        conversations.entry(e.target.as_str()).or_default().insert(e.source.as_str());
    }
    let reach: HashMap<String, i64> =
        conversations.into_iter().map(|(k, v)| (k.to_string(), v.len() as i64)).collect();
    for n in g.nodes.iter_mut().filter(|n| n.kind == "idea") {
        let Some((revised, weight)) = n.idea_id.and_then(|i| carried.remove(&i)) else {
            continue;
        };
        n.just_revised |= revised;
        n.weight = n.weight.max(weight).max(reach.get(&n.id).copied().unwrap_or(0));
        n.shared = n.weight > 1;
    }
}

/// An idea's tag, tidied: lowercase, one line, no trailing punctuation.
/// No head-word cut and no length cap — the extraction prompt asks for a short
/// tag but lets it take however many words the subject needs, and cutting
/// "central bank policy" to "central" threw the subject away.
fn normalize_tag(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .trim_end_matches(&['.', '!', '?', ',', ':'][..])
        .to_string()
}

/// A conversation with no category: its id, folder, and its ideas' tags.
pub type BareSession = (i64, Option<i64>, Vec<String>);

/// The six kinds every category sits under, each with the line the model is
/// told. Never shown: they exist so the model first answers the easy, broad
/// question — what is the person *doing* — and only then picks a category
/// among that kind's few.
pub const CATEGORY_KINDS: &[(&str, &str)] = &[
    ("build", "making something to ship or finish"),
    ("work", "my job: tasks, colleagues, career, admin"),
    ("learn", "understanding how something works"),
    ("think", "weighing ideas, beliefs and sides"),
    ("create", "imagining: fiction, art, invented worlds, dreams"),
    ("life", "their own days, feelings, body and relationships"),
];

/// The categories every folder starts with: name, kind, and the line the model
/// is told. The first under each kind is where a talk of that kind goes when no
/// category under it fits.
///
/// Named for what the person is *doing* in the conversation, never its subject:
/// a subject (health, politics, a game) cuts across kinds and already lives in
/// the ideas' tags. A person may file under any of these, or add one of their
/// own; the app's own guesses may only ever choose from here or from the
/// categories already in use, never coin a new one.
pub const DEFAULT_CATEGORIES: &[(&str, &str, &str)] = &[
    ("project", "build", "making something I mean to finish"),
    ("work", "work", "my job: tasks, colleagues, career"),
    ("study", "learn", "learning how something works"),
    ("philosophy", "think", "abstract questions: meaning, mind, ethics in general"),
    ("opinion", "think", "taking a side on a real-world issue: politics, news, society"),
    ("story", "create", "fiction, characters, invented worlds"),
    ("dream", "create", "a dream I had, told or interpreted"),
    ("personal", "life", "my own feelings, days, relationships, health"),
];

/// Former defaults that name a subject, not an activity. Kept where a person
/// chose them by hand, but the app's own guesses no longer use them.
pub const RETIRED_CATEGORIES: &[&str] = &["politics", "health", "game"];

/// The default categories' names, in order.
pub fn default_category_names() -> impl Iterator<Item = String> {
    DEFAULT_CATEGORIES.iter().map(|(name, _, _)| name.to_string())
}

/// A category the person added, with the kind it sits under and what it holds.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CategoryMeta {
    pub name: String,
    pub kind: String,
    pub hint: String,
}

/// Subtags as the read returned them: lowercase labels of at most two words,
/// comma-joined for storage, trimmed of punctuation and duplicates. They are
/// retrieval keys the model composes with, so two words are allowed — this is
/// the one place the one-word category rule does not reach.
pub fn normalize_subtags(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in raw {
        let clean = tag
            .trim()
            .trim_matches(|c| c == '"' || c == '\'')
            .trim_end_matches(&['.', '!', '?', ',', ':'][..])
            .to_lowercase();
        let words: Vec<&str> = clean.split_whitespace().collect();
        if words.is_empty() || words.len() > 2 {
            continue;
        }
        let clean = words.join(" ");
        if !out.contains(&clean) {
            out.push(clean);
        }
        if out.len() >= 5 {
            break;
        }
    }
    out
}

/// A conversation's name: what was said first.
///
/// The date used to lead, to keep this apart from an idea quoting the same
/// opening sentence — but it took over the label and pushed the words that
/// actually identify the conversation off the end. The date now lives in the
/// tooltip and in the weight of the node instead.
fn conversation_label(title: &str, opening: &str, started_at: &str) -> String {
    let title = title.trim();
    if !title.is_empty() {
        return title.to_string();
    }
    let trimmed = opening.trim();
    if trimmed.is_empty() {
        return started_at.get(..10).unwrap_or(started_at).to_string();
    }
    let mut words: String = trimmed.chars().take(64).collect();
    if trimmed.chars().count() > 64 {
        words.push('…');
    }
    words
}

fn relate(
    tx: &rusqlite::Transaction<'_>,
    a: i64,
    b: i64,
    kind: &str,
    confidence: f32,
    reasoning: Option<&str>,
    now: &str,
) -> Result<()> {
    if a == b {
        return Ok(());
    }
    // Stored with the lower id first so the pair is recorded once, not twice.
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    tx.execute(
        "INSERT OR IGNORE INTO relations (idea_a, idea_b, kind, confidence, reasoning, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![lo, hi, kind, confidence, reasoning, now],
    )?;
    // A pair seen again with a reason this time keeps the reason. The insert
    // above is IGNORE, so without this the first sighting wins forever — and
    // the first sighting is usually the one from a bare similarity score.
    if reasoning.is_some() {
        tx.execute(
            "UPDATE relations SET reasoning = ?4
             WHERE idea_a = ?1 AND idea_b = ?2 AND kind = ?3 AND reasoning IS NULL",
            params![lo, hi, kind, reasoning],
        )?;
    }
    Ok(())
}

/// Write the human-readable copy.
///
/// Plain markdown in a folder the user picked, so their thinking is never
/// trapped in our database — readable by Obsidian, grep, or anything else, and
/// still there if this project is abandoned.
/// Read stored rows as JSON objects keyed by column name.
///
/// Every table the bin captures holds plain text, numbers and nulls — the one
/// blob column in the schema (`embeddings.vec`) is never captured, because a
/// vector is derived from the claim it belongs to and is recomputed on the
/// next embedding pass anyway.
fn capture_rows<P: rusqlite::Params>(
    conn: &Connection,
    sql: &str,
    params: P,
) -> Result<Vec<serde_json::Value>> {
    let mut stmt = conn.prepare(sql)?;
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let mut rows = stmt.query(params)?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let mut map = serde_json::Map::new();
        for (i, name) in names.iter().enumerate() {
            map.insert(name.clone(), value_json(row.get_ref(i)?));
        }
        out.push(serde_json::Value::Object(map));
    }
    Ok(out)
}

fn value_json(value: rusqlite::types::ValueRef<'_>) -> serde_json::Value {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Null => serde_json::Value::Null,
        ValueRef::Integer(n) => serde_json::json!(n),
        ValueRef::Real(f) => serde_json::json!(f),
        ValueRef::Text(t) => serde_json::json!(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(_) => serde_json::Value::Null,
    }
}

fn json_value_to_sql(value: &serde_json::Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sql;
    match value {
        serde_json::Value::Null => Sql::Null,
        serde_json::Value::Bool(b) => Sql::Integer(*b as i64),
        serde_json::Value::Number(n) if n.is_i64() => Sql::Integer(n.as_i64().unwrap_or_default()),
        serde_json::Value::Number(n) => Sql::Real(n.as_f64().unwrap_or_default()),
        serde_json::Value::String(s) => Sql::Text(s.clone()),
        _ => Sql::Null,
    }
}

/// Where a binned markdown copy goes back to: the name its conversation
/// started on, suffixed when that name is already taken — the same rule the
/// archive write runs on.
fn bin_markdown_path(dir: &Path, started_at: &str) -> PathBuf {
    let stamp = DateTime::parse_from_rfc3339(started_at)
        .map(|d| d.with_timezone(&Utc).format("%Y-%m-%d-%H%M%S").to_string())
        .unwrap_or_else(|_| Utc::now().format("%Y-%m-%d-%H%M%S").to_string());
    let mut path = dir.join(format!("{stamp}.md"));
    let mut suffix = 2;
    while path.exists() {
        path = dir.join(format!("{stamp}-{suffix}.md"));
        suffix += 1;
    }
    path
}

/// Insert one captured row. When its id is free the row comes back under it;
/// when the id has been taken in the meantime the row is inserted without one
/// and the (old, new) pair is returned, so everything pointing at the old id
/// can be re-pointed. Returns (old id, new id).
fn insert_row(
    tx: &rusqlite::Transaction,
    table: &str,
    row: &serde_json::Value,
    overrides: &[(&str, serde_json::Value)],
) -> Result<(i64, i64)> {
    let Some(fields) = row.as_object() else {
        return Err(StoreError::Bin(format!("binned {table} row is not an object")));
    };
    let mut values: Vec<(String, serde_json::Value)> =
        fields.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
    let old_id = values.iter().find(|(k, _)| k == "id").and_then(|(_, v)| v.as_i64()).unwrap_or(-1);
    for (k, v) in overrides {
        match values.iter_mut().find(|(ck, _)| ck == k) {
            Some(slot) => slot.1 = v.clone(),
            None => values.push((k.to_string(), v.clone())),
        }
    }
    if old_id >= 0 {
        let taken: i64 =
            tx.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE id = ?1"), [old_id], |r| {
                r.get(0)
            })?;
        if taken > 0 {
            values.retain(|(k, _)| k != "id");
        }
    }
    let columns: Vec<&str> = values.iter().map(|(k, _)| k.as_str()).collect();
    let binds: Vec<rusqlite::types::Value> =
        values.iter().map(|(_, v)| json_value_to_sql(v)).collect();
    let sql = format!(
        "INSERT INTO {table} ({}) VALUES ({})",
        columns.join(", "),
        vec!["?"; columns.len()].join(", ")
    );
    tx.execute(&sql, rusqlite::params_from_iter(binds))?;
    let new_id = if values.iter().any(|(k, _)| k == "id") {
        values.iter().find(|(k, _)| k == "id").and_then(|(_, v)| v.as_i64()).unwrap_or(-1)
    } else {
        tx.last_insert_rowid()
    };
    Ok((old_id, new_id))
}

/// A captured foreign key, re-pointed when the row it named came back under
/// a new id.
fn remapped(map: &std::collections::HashMap<i64, i64>, old: Option<i64>) -> serde_json::Value {
    match old {
        Some(old) => serde_json::json!(map.get(&old).copied().unwrap_or(old)),
        None => serde_json::Value::Null,
    }
}

/// A duplicate (idea_a, idea_b, kind) pair drawn again while an idea sat in
/// the bin is dropped, not an error.
fn is_unique_violation(e: &rusqlite::Error) -> bool {
    matches!(
        e,
        rusqlite::Error::SqliteFailure(ffi, _)
            if ffi.code == rusqlite::ffi::ErrorCode::ConstraintViolation
    )
}

/// Make a session's turns and transcript those of `rendered`, which must be the
/// session's own turns with more at the end, or a changed version of them.
///
/// The turns that did not change keep their rows. Evidence points at a turn by
/// id and is deleted with it, so rewriting every turn threw away everything the
/// earlier read had found. Run it inside a transaction: it is what
/// `extend_session` does, and what mapping a note does for the paragraphs it
/// adds to the note's log, so both grow a transcript the same way.
fn write_extension(
    conn: &Connection,
    session_id: i64,
    rendered: &Rendered,
    before: &[StoredTurn],
    md_path: Option<String>,
) -> Result<()> {
    let role_of = |r: &Role| match r {
        Role::User => "user",
        Role::Assistant => "assistant",
    };
    let kept = rendered
        .spans
        .iter()
        .zip(before)
        .take_while(|(span, old)| {
            old.ord == span.ord as i64
                && old.role == role_of(&span.role)
                && old.text == rendered.text[span.start..span.end]
        })
        .count();

    // Filing again with nothing new said must not send the conversation back to
    // the unread pile: picking a read conversation up and filing it — which is
    // what clicking its row in the recents does — used to mark it `pending`
    // every time, and it waited to be read all over again as if nobody had read
    // it.
    let unchanged = kept == rendered.spans.len() && before.len() == rendered.spans.len();
    conn.execute(
        "UPDATE sessions
            SET ended_at = ?2, transcript = ?3,
                extract_state = CASE WHEN ?6 = 1 THEN extract_state ELSE 'pending' END,
                md_path = COALESCE(?4, md_path),
                digested_turns = MIN(digested_turns, ?5)
          WHERE id = ?1",
        params![
            session_id,
            Utc::now().to_rfc3339(),
            rendered.text,
            md_path,
            kept as i64,
            unchanged as i64,
        ],
    )?;
    for (span, old) in rendered.spans.iter().zip(before).take(kept) {
        conn.execute(
            "UPDATE turns SET start_byte = ?2, end_byte = ?3 WHERE id = ?1",
            params![old.id, span.start as i64, span.end as i64],
        )?;
    }
    for old in before.iter().skip(kept) {
        conn.execute("DELETE FROM turns WHERE id = ?1", [old.id])?;
    }
    let mut stmt = conn.prepare(
        "INSERT INTO turns (session_id, ord, role, text, start_byte, end_byte)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?;
    for span in rendered.spans.iter().skip(kept) {
        stmt.execute(params![
            session_id,
            span.ord as i64,
            role_of(&span.role),
            &rendered.text[span.start..span.end],
            span.start as i64,
            span.end as i64,
        ])?;
    }
    Ok(())
}

/// A conversation and the notes it became are one thing to the person, so the
/// folder and the archive flag are only ever written to both at once. These two
/// are the only writers, and `Store::move_note` / `Store::archive_note` come
/// through them too; run them inside a transaction. The notes' own source
/// sessions (the hidden logs of what was mapped) follow the notes, so a note
/// that is moved or set aside takes its log with it.
fn put_session_in_folder(conn: &Connection, session_id: i64, folder_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE sessions SET folder_id = ?2 WHERE id = ?1",
        params![session_id, folder_id],
    )?;
    conn.execute(
        "UPDATE notes SET folder_id = ?2 WHERE source_session_id = ?1",
        params![session_id, folder_id],
    )?;
    note_maps::follow_notes_of(conn, session_id)?;
    Ok(())
}

fn put_session_archived(conn: &Connection, session_id: i64, archived: bool) -> Result<()> {
    conn.execute(
        "UPDATE sessions SET archived = ?2 WHERE id = ?1",
        params![session_id, archived as i64],
    )?;
    conn.execute(
        "UPDATE notes SET archived = ?2 WHERE source_session_id = ?1",
        params![session_id, archived as i64],
    )?;
    note_maps::follow_notes_of(conn, session_id)?;
    Ok(())
}

fn write_markdown(
    dir: &Path,
    rendered: &Rendered,
    model: &str,
    started_at: DateTime<Utc>,
    ended_at: DateTime<Utc>,
) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let stamp = started_at.format("%Y-%m-%d-%H%M%S");
    let path = dir.join(format!("{stamp}.md"));

    let body = format!(
        "---\nstarted: {}\nended: {}\nmodel: {}\n---\n\n{}\n",
        started_at.to_rfc3339(),
        ended_at.to_rfc3339(),
        model,
        rendered.text,
    );
    std::fs::write(&path, body)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::types::Message;
    use crate::session::transcript;

    fn convo() -> Vec<Message> {
        vec![
            Message { role: Role::User, content: "latency is the problem".into() },
            Message { role: Role::Assistant, content: "say more".into() },
            Message { role: Role::User, content: "caf\u{e9} \u{1F600} it compounds".into() },
        ]
    }

    #[test]
    fn a_quote_in_the_middle_of_a_turn_comes_back_with_both_sides() {
        let text = "I said one thing. The deployment story blocks us. Then I said another.";
        let start = text.find("The deployment").unwrap();
        let end = start + "The deployment story blocks us.".len();
        let (before, after) = context_around(text, start, end);
        assert_eq!(before, "I said one thing. ");
        assert_eq!(after, " Then I said another.");
    }

    #[test]
    fn a_quote_at_the_edges_of_a_turn_has_nothing_beside_it() {
        let text = "The whole turn is the quote.";
        let (before, after) = context_around(text, 0, text.len());
        assert_eq!(before, "");
        assert_eq!(after, "");
    }

    #[test]
    fn context_is_cut_at_whole_words_and_says_so() {
        let long = "word ".repeat(200);
        let text = format!("{long}QUOTE{long}");
        let start = long.len();
        let (before, after) = context_around(&text, start, start + 5);
        assert!(before.starts_with('…'), "{before}");
        assert!(after.ends_with('…'), "{after}");
        // Whole words only: the window landed inside "word", and half of one
        // reads as a typo rather than as context.
        assert!(!before.contains("…ord"), "{before}");
        assert!(before.len() < CONTEXT_BYTES + 8, "{}", before.len());
    }

    /// The window would happily run past the blank line that ends the quote's
    /// paragraph and show the next paragraph's opening words as this quote's
    /// context — a sentence the quote was never part of.
    #[test]
    fn context_stops_at_the_paragraph_it_belongs_to() {
        let next = "The next paragraph is a different thought entirely.";
        let text = format!(
            "Earlier, in another paragraph, there was other business.\n\n{} QUOTE{} and the sentence carries on a little.\n\n{}",
            "Sentences of the quote's own paragraph. ",
            " ".repeat(0),
            next
        );
        let start = text.find("QUOTE").unwrap();
        let end = start + 5;
        let (before, after) = context_around(&text, start, end);
        assert!(before.starts_with('…'), "{before}");
        assert!(!before.contains("other business"), "{before}");
        assert!(after.contains("carries on") && !after.contains("different thought"), "{after}");
    }

    #[test]
    fn offsets_that_do_not_fit_the_text_produce_no_context() {
        // Rather than a panic on a byte index that is not a char boundary,
        // or a slice of some unrelated turn.
        let text = "caf\u{e9} au lait";
        assert_eq!(context_around(text, 3, 4), (String::new(), String::new()));
        assert_eq!(context_around(text, 0, 999), (String::new(), String::new()));
    }

    #[test]
    fn archived_turns_index_the_stored_transcript() {
        let mut store = Store::open_in_memory().unwrap();
        let rendered = transcript::render(&convo());
        let id = store.archive_session(&rendered, "test-model", Utc::now(), None).unwrap();

        let stored = store.transcript(id).unwrap().unwrap();
        assert_eq!(stored, rendered.text);

        // The guarantee that matters: every stored offset still selects the
        // stored turn text, after a full round trip through the database.
        for turn in store.turns(id).unwrap() {
            let (s, e) = (turn.start_byte as usize, turn.end_byte as usize);
            assert_eq!(&stored[s..e], turn.text, "turn {} offsets drifted", turn.ord);
        }
    }

    #[test]
    fn markdown_copy_contains_the_transcript() {
        let dir = std::env::temp_dir().join(format!("aigraph-test-{}", std::process::id()));
        let mut store = Store::open_in_memory().unwrap();
        let rendered = transcript::render(&convo());
        let id = store.archive_session(&rendered, "m", Utc::now(), Some(&dir)).unwrap();

        let summary = &store.list_sessions(10, None).unwrap()[0];
        assert_eq!(summary.id, id);
        let path = summary.md_path.clone().expect("markdown path recorded");
        let body = std::fs::read_to_string(&path).unwrap();
        assert!(body.contains("latency is the problem"));
        assert!(body.contains("model: m"));

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn summary_shows_the_opening_user_line() {
        let mut store = Store::open_in_memory().unwrap();
        store.archive_session(&transcript::render(&convo()), "m", Utc::now(), None).unwrap();
        let s = &store.list_sessions(10, None).unwrap()[0];
        assert_eq!(s.opening, "latency is the problem");
        assert_eq!(s.turn_count, 3);
        assert_eq!(s.extract_state, "pending");
    }

    /// Only a note's source session is ever queued (a conversation reaches the map
    /// through its note), so the queue tests file their sessions as one.
    fn as_note_session(store: &Store, id: i64) {
        store.conn.execute("UPDATE sessions SET kind = 'note' WHERE id = ?1", [id]).unwrap();
    }

    #[test]
    fn extraction_queue_tracks_state() {
        let mut store = Store::open_in_memory().unwrap();
        let id =
            store.archive_session(&transcript::render(&convo()), "m", Utc::now(), None).unwrap();
        assert!(store.pending_extraction().unwrap().is_empty(), "a conversation is never queued");

        as_note_session(&store, id);
        assert_eq!(store.pending_extraction().unwrap(), vec![id]);

        store.set_extract_state(id, "done", None).unwrap();
        assert!(store.pending_extraction().unwrap().is_empty());
    }

    #[test]
    fn a_conversation_that_failed_waits_behind_the_rest() {
        let mut store = Store::open_in_memory().unwrap();
        let mut ids = vec![];
        for _ in 0..3 {
            ids.push(
                store
                    .archive_session(&transcript::render(&convo()), "m", Utc::now(), None)
                    .unwrap(),
            );
        }
        for id in &ids {
            as_note_session(&store, *id);
        }
        store.set_extract_state(ids[0], "pending", Some("model returned nothing")).unwrap();
        assert_eq!(store.pending_extraction().unwrap(), vec![ids[1], ids[2], ids[0]]);
    }

    /// A re-read keeps what it can no longer support, and a later read that
    /// supports it again revives the same idea rather than making a second one.
    #[test]
    fn a_reread_archives_ideas_and_a_later_read_revives_them() {
        let mut store = Store::open_in_memory().unwrap();
        let (session, turns) = session_with(&mut store, "latency is the problem");
        let idea = verified("Latency is the problem", "latency is the problem", &turns);
        let idea_id = store
            .apply_decision(session, &idea, &Decision::New { related: vec![] }, "t", "m")
            .unwrap();

        // The re-read clears this session's evidence. The idea is hidden, not
        // lost.
        let (evidence, archived) = store.clear_extraction(session).unwrap();
        assert_eq!(evidence, 1);
        assert_eq!(archived, 1);
        assert!(store.ideas(None).unwrap().is_empty(), "no evidence, so not live");
        let kept = store.archived_ideas().unwrap();
        assert_eq!(kept.len(), 1, "the idea is kept, listed as archived");
        assert_eq!(kept[0].id, idea_id);

        // The next read finds the same claim and supports it again; it comes
        // back rather than leaving an archived copy beside a live duplicate.
        let again = verified("Latency is the problem", "latency is the problem", &turns);
        store
            .apply_decision(
                session,
                &again,
                &Decision::Attach { idea_id, confidence: 0.9 },
                "t",
                "m",
            )
            .unwrap();
        assert!(store.archived_ideas().unwrap().is_empty(), "supported again, so not archived");
        let live = store.ideas(None).unwrap();
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].id, idea_id, "the same idea, not a second one");
    }

    /// Queueing a re-read changes nothing but the flag: the conversation keeps
    /// its read state and its ideas, and only joins the queue.
    #[test]
    fn queueing_a_reread_leaves_the_earlier_read_alone() {
        let mut store = Store::open_in_memory().unwrap();
        let (session, turns) = session_with(&mut store, "latency is the problem");
        let idea = verified("Latency is the problem", "latency is the problem", &turns);
        store.apply_decision(session, &idea, &Decision::New { related: vec![] }, "t", "m").unwrap();
        store.set_extract_state(session, "done", None).unwrap();

        assert!(!store.queue_reread_one(session).unwrap(), "a conversation is not queued");
        as_note_session(&store, session);
        assert!(store.queue_reread_one(session).unwrap());
        let s = &store.list_sessions_of(10, None, Kinds::Notes).unwrap()[0];
        assert!(s.reread_queued);
        assert_eq!(s.extract_state, "done", "queued, not unread");
        assert_eq!(store.ideas(None).unwrap().len(), 1, "earlier ideas are kept");
        assert_eq!(store.pending_extraction().unwrap(), vec![session], "it is in the queue");
    }

    /// An interrupted re-read is still a read conversation: the flag survives
    /// and the state goes back to `done`, where a first read would go back to
    /// `pending` and look unread.
    #[test]
    fn an_interrupted_reread_is_still_a_read_conversation() {
        let mut store = Store::open_in_memory().unwrap();
        let (reread, _) = session_with(&mut store, "latency is the problem");
        as_note_session(&store, reread);
        store.set_extract_state(reread, "done", None).unwrap();
        store.queue_reread_one(reread).unwrap();
        store.set_extract_state(reread, "extracting", None).unwrap();

        let (first, _) = session_with(&mut store, "another line of thought");
        as_note_session(&store, first);
        store.set_extract_state(first, "extracting", None).unwrap();

        store.reset_stale_extractions().unwrap();

        let all = store.list_sessions_of(10, None, Kinds::Notes).unwrap();
        let r = all.iter().find(|s| s.id == reread).unwrap();
        let f = all.iter().find(|s| s.id == first).unwrap();
        assert_eq!(r.extract_state, "done", "keeps the state its earlier read earned");
        assert!(r.reread_queued, "and stays queued to be read again");
        assert_eq!(f.extract_state, "pending", "a first read waits unread");
    }

    /// The full chain: extract → verify → store → read back → highlight.
    ///
    /// Deliberately stuffed with emoji and accents *before* the quote, so any
    /// byte/char confusion anywhere in the chain shifts the highlight and fails
    /// here rather than in front of a user.
    #[test]
    fn source_view_highlights_the_real_words_through_multibyte_text() {
        use crate::extract::verify::{self, Turn};
        use crate::extract::{Extraction, VerifiedIdea};
        use crate::llm::types::RawIdea;

        let messages = vec![
            Message {
                role: Role::User,
                content: "caf\u{e9} \u{1F600} \u{1F680} na\u{ef}ve — latency is the real problem"
                    .into(),
            },
            Message { role: Role::Assistant, content: "\u{1F914} say more".into() },
            Message { role: Role::User, content: "\u{e9}verything compounds".into() },
        ];

        let mut store = Store::open_in_memory().unwrap();
        let rendered = transcript::render(&messages);
        let session_id = store.archive_session(&rendered, "m", Utc::now(), None).unwrap();

        let turns: Vec<Turn> = store.verify_turns(session_id).unwrap();
        let raw = RawIdea {
            claim: "Latency is the real problem".into(),
            title: String::new(),
            quote: "latency is the real problem".into(),
            reasoning: String::new(),
            tag: String::new(),
        };
        let located = verify::verify(&raw, &turns).expect("quote should verify");

        let extraction = Extraction {
            ideas: vec![VerifiedIdea { raw, located }],
            rejected: vec![],
            retried: false,
            title: String::new(),
            subtags: vec![],
            definitions: vec![],
        };
        store.save_extraction(session_id, &extraction, "test", "m").unwrap();

        let idea = &store.ideas(None).unwrap()[0];
        let view = store.source_view(idea.evidence[0].id).unwrap();

        assert_eq!(view.highlight, "latency is the real problem");
        // And it must sit in the right place, not merely contain the right text.
        assert_eq!(
            format!("{}{}{}", view.before, view.highlight, view.after),
            store.transcript(session_id).unwrap().unwrap()
        );
        assert!(view.before.contains("caf\u{e9}"));
        assert!(view.after.contains("compounds"));
    }

    #[test]
    fn source_view_refuses_to_highlight_drifted_offsets() {
        use crate::extract::verify::{self, Turn};
        use crate::extract::{Extraction, VerifiedIdea};
        use crate::llm::types::RawIdea;

        let mut store = Store::open_in_memory().unwrap();
        let rendered = transcript::render(&[Message {
            role: Role::User,
            content: "latency is the real problem".into(),
        }]);
        let session_id = store.archive_session(&rendered, "m", Utc::now(), None).unwrap();
        let turns: Vec<Turn> = store.verify_turns(session_id).unwrap();
        let raw = RawIdea {
            claim: "c".into(),
            title: String::new(),
            quote: "latency".into(),
            reasoning: String::new(),
            tag: String::new(),
        };
        let located = verify::verify(&raw, &turns).unwrap();
        store
            .save_extraction(
                session_id,
                &Extraction {
                    ideas: vec![VerifiedIdea { raw, located }],
                    rejected: vec![],
                    retried: false,
                    title: String::new(),
                    subtags: vec![],
                    definitions: vec![],
                },
                "t",
                "m",
            )
            .unwrap();

        // Corrupt the stored offsets, as a bad migration might.
        store.conn.execute("UPDATE evidence SET start_byte = start_byte + 3", []).unwrap();

        let id = store.ideas(None).unwrap()[0].evidence[0].id;
        assert!(
            matches!(store.source_view(id), Err(StoreError::Provenance { .. })),
            "a drifted highlight must error, never render"
        );
    }

    fn verified(claim: &str, quote: &str, turns: &[crate::extract::verify::Turn]) -> VerifiedIdea {
        use crate::llm::types::RawIdea;
        let raw = RawIdea {
            claim: claim.into(),
            title: String::new(),
            quote: quote.into(),
            reasoning: "because they said so".into(),
            tag: "testing".into(),
        };
        let located = crate::extract::verify::verify(&raw, turns).expect("verify");
        VerifiedIdea { raw, located }
    }

    fn session_with(store: &mut Store, text: &str) -> (i64, Vec<crate::extract::verify::Turn>) {
        let rendered = transcript::render(&[Message { role: Role::User, content: text.into() }]);
        let id = store.archive_session(&rendered, "m", Utc::now(), None).unwrap();
        let turns = store.verify_turns(id).unwrap();
        (id, turns)
    }

    /// The plan's worked example, end to end through the database.
    #[test]
    fn a_refinement_rewrites_the_bubble_and_keeps_both_quotes() {
        let mut store = Store::open_in_memory().unwrap();

        let (s1, t1) = session_with(&mut store, "Landlords are parasites");
        let first = verified("Landlords are parasites", "Landlords are parasites", &t1);
        let idea_id =
            store.apply_decision(s1, &first, &Decision::New { related: vec![] }, "t", "m").unwrap();

        let (s2, t2) =
            session_with(&mut store, "he acts like a bad person in certain circumstances");
        let second = verified(
            "He acts badly in certain circumstances",
            "he acts like a bad person in certain circumstances",
            &t2,
        );
        let same = store
            .apply_decision(
                s2,
                &second,
                &Decision::Rewrite {
                    idea_id,
                    new_claim: "He acts badly in certain circumstances".into(),
                    confidence: 0.9,
                },
                "t",
                "m",
            )
            .unwrap();

        assert_eq!(same, idea_id, "a refinement must not create a second bubble");

        let ideas = store.ideas(None).unwrap();
        assert_eq!(ideas.len(), 1, "one idea, not two");
        assert_eq!(ideas[0].claim, "He acts badly in certain circumstances");
        assert_eq!(ideas[0].evidence.len(), 2, "both moments support it");
        assert_eq!(ideas[0].evidence[0].session_id, s1, "the original quote survives the rewrite");
    }

    #[test]
    fn a_rewrite_can_always_be_undone() {
        let mut store = Store::open_in_memory().unwrap();
        let (s1, t1) = session_with(&mut store, "Landlords are parasites");
        let first = verified("Landlords are parasites", "Landlords are parasites", &t1);
        let idea_id =
            store.apply_decision(s1, &first, &Decision::New { related: vec![] }, "t", "m").unwrap();

        let (s2, t2) = session_with(&mut store, "he acts like a bad person sometimes");
        let second = verified("Nuanced", "he acts like a bad person sometimes", &t2);
        store
            .apply_decision(
                s2,
                &second,
                &Decision::Rewrite { idea_id, new_claim: "Nuanced".into(), confidence: 0.9 },
                "t",
                "m",
            )
            .unwrap();

        let revision: i64 = store
            .conn
            .query_row("SELECT id FROM idea_revisions WHERE idea_id = ?1", [idea_id], |r| r.get(0))
            .unwrap();
        store.revert_revision(revision).unwrap();

        assert_eq!(store.ideas(None).unwrap()[0].claim, "Landlords are parasites");
        // Reverting twice must not silently re-apply anything.
        assert!(store.revert_revision(revision).is_err());
    }

    #[test]
    fn attaching_adds_evidence_without_duplicating_the_idea() {
        let mut store = Store::open_in_memory().unwrap();
        let (s1, t1) = session_with(&mut store, "latency is the problem");
        let first = verified("Latency is the problem", "latency is the problem", &t1);
        let idea_id =
            store.apply_decision(s1, &first, &Decision::New { related: vec![] }, "t", "m").unwrap();

        let (s2, t2) = session_with(&mut store, "latency is the problem");
        let again = verified("Latency is the problem", "latency is the problem", &t2);
        store
            .apply_decision(s2, &again, &Decision::Attach { idea_id, confidence: 0.9 }, "t", "m")
            .unwrap();

        let ideas = store.ideas(None).unwrap();
        assert_eq!(ideas.len(), 1);
        assert_eq!(ideas[0].evidence.len(), 2);
    }

    #[test]
    fn a_merge_round_trips_through_undo() {
        let mut store = Store::open_in_memory().unwrap();
        let (s1, t1) = session_with(&mut store, "alpha one");
        let a = verified("Alpha one", "alpha one", &t1);
        let kept =
            store.apply_decision(s1, &a, &Decision::New { related: vec![] }, "t", "m").unwrap();
        let (s2, t2) = session_with(&mut store, "alpha too");
        let b = verified("Alpha too", "alpha too", &t2);
        let absorbed =
            store.apply_decision(s2, &b, &Decision::New { related: vec![] }, "t", "m").unwrap();
        let evidence = store.last_evidence_id(absorbed).unwrap();

        let merge = store.merge_ideas(kept, absorbed, None, "duplicate", 0.9, "[]").unwrap();
        assert!(
            !store.ideas(None).unwrap().iter().any(|i| i.id == absorbed),
            "a merged idea leaves the live map"
        );
        assert!(store
            .ideas(None)
            .unwrap()
            .iter()
            .find(|i| i.id == kept)
            .unwrap()
            .evidence
            .iter()
            .any(|e| e.id == evidence));

        let restored = store.undo_merge(merge).unwrap();
        assert_eq!(restored, absorbed);
        let (merged_into, archived): (Option<i64>, i64) = store
            .conn
            .query_row("SELECT merged_into, archived FROM ideas WHERE id = ?1", [absorbed], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!((merged_into, archived), (None, 0));
        let owner: i64 = store
            .conn
            .query_row("SELECT idea_id FROM evidence WHERE id = ?1", [evidence], |r| r.get(0))
            .unwrap();
        assert_eq!(owner, absorbed, "the quote goes back to the idea that owned it");
        assert!(store.pair_settled(kept, absorbed).unwrap());
    }

    #[test]
    fn a_merge_that_rewords_is_undone_with_its_old_claim() {
        let mut store = Store::open_in_memory().unwrap();
        let (s1, t1) = session_with(&mut store, "alpha one");
        let a = verified("Alpha one", "alpha one", &t1);
        let kept =
            store.apply_decision(s1, &a, &Decision::New { related: vec![] }, "t", "m").unwrap();
        let (s2, t2) = session_with(&mut store, "alpha too");
        let b = verified("Alpha too", "alpha too", &t2);
        let absorbed =
            store.apply_decision(s2, &b, &Decision::New { related: vec![] }, "t", "m").unwrap();

        let merge = store
            .merge_ideas(kept, absorbed, Some("Alpha, merged"), "duplicate", 0.9, "[]")
            .unwrap();
        assert_eq!(store.idea_claim(kept).unwrap().0, "Alpha, merged");
        let revision: i64 = store
            .conn
            .query_row("SELECT id FROM idea_revisions WHERE idea_id = ?1", [kept], |r| r.get(0))
            .unwrap();

        store.undo_merge(merge).unwrap();
        assert_eq!(store.idea_claim(kept).unwrap().0, "Alpha one");
        let reverted: Option<String> = store
            .conn
            .query_row("SELECT reverted_at FROM idea_revisions WHERE id = ?1", [revision], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(reverted.is_some());
    }

    #[test]
    fn undoing_an_attach_gives_the_evidence_its_own_idea() {
        let mut store = Store::open_in_memory().unwrap();
        let (s1, t1) = session_with(&mut store, "alpha one");
        let a = verified("Alpha one", "alpha one", &t1);
        let kept =
            store.apply_decision(s1, &a, &Decision::New { related: vec![] }, "t", "m").unwrap();
        let (s2, t2) = session_with(&mut store, "alpha too");
        let b = verified("Alpha too", "alpha too", &t2);
        store
            .apply_decision(s2, &b, &Decision::Attach { idea_id: kept, confidence: 0.9 }, "t", "m")
            .unwrap();
        let evidence = store.last_evidence_id(kept).unwrap();

        let merge = store
            .record_attach(
                kept,
                "Alpha too",
                "Alpha too",
                "testing",
                evidence,
                None,
                "refines",
                0.9,
                "[]",
            )
            .unwrap();
        let restored = store.undo_merge(merge).unwrap();
        assert_ne!(restored, kept, "the attach gets a node of its own back");
        assert_eq!(store.idea_claim(restored).unwrap().0, "Alpha too");
        let owner: i64 = store
            .conn
            .query_row("SELECT idea_id FROM evidence WHERE id = ?1", [evidence], |r| r.get(0))
            .unwrap();
        assert_eq!(owner, restored);
    }

    #[test]
    fn the_review_queue_queues_once_and_settles_once() {
        let mut store = Store::open_in_memory().unwrap();
        let (s1, t1) = session_with(&mut store, "alpha one");
        let a = verified("Alpha one", "alpha one", &t1);
        let x = store.apply_decision(s1, &a, &Decision::New { related: vec![] }, "t", "m").unwrap();
        let (s2, t2) = session_with(&mut store, "alpha too");
        let b = verified("Alpha too", "alpha too", &t2);
        let y = store.apply_decision(s2, &b, &Decision::New { related: vec![] }, "t", "m").unwrap();

        store
            .queue_review(x, y, "duplicate", 0.6, Some("looks same"), Some("Alpha"), "[]")
            .unwrap();
        store.queue_review(y, x, "duplicate", 0.6, None, None, "[]").unwrap();
        assert_eq!(store.list_review().unwrap().len(), 1, "the pair is queued once");

        let id = store.list_review().unwrap()[0].id;
        let decided = store.decide_review(id, true).unwrap().expect("accepted");
        assert_eq!((decided.0, decided.1), (x.min(y), x.max(y)));
        assert_eq!(decided.2, "duplicate");
        assert!(store.list_review().unwrap().is_empty(), "decided items leave the queue");
    }

    #[test]
    fn embeddings_from_another_model_are_not_offered_for_comparison() {
        let mut store = Store::open_in_memory().unwrap();
        let (s1, t1) = session_with(&mut store, "latency is the problem");
        let idea = verified("Latency", "latency is the problem", &t1);
        let id =
            store.apply_decision(s1, &idea, &Decision::New { related: vec![] }, "t", "m").unwrap();

        store.set_embedding(id, &[0.1; 384]).unwrap();
        assert_eq!(store.ideas_with_embeddings().unwrap().len(), 1);
        assert!(store.ideas_needing_embedding().unwrap().is_empty());

        store.conn.execute("UPDATE embeddings SET model = 'some-other-model'", []).unwrap();
        assert!(
            store.ideas_with_embeddings().unwrap().is_empty(),
            "cosine across two models' spaces is meaningless"
        );
        assert_eq!(store.ideas_needing_embedding().unwrap().len(), 1, "so it is re-embedded");
    }

    #[test]
    fn a_shared_idea_joins_two_conversations() {
        let mut store = Store::open_in_memory().unwrap();

        let (s1, t1) = session_with(&mut store, "latency is the problem");
        let a = verified("Latency is the problem", "latency is the problem", &t1);
        let idea_id =
            store.apply_decision(s1, &a, &Decision::New { related: vec![] }, "t", "m").unwrap();

        let (s2, t2) = session_with(&mut store, "latency is the problem");
        let b = verified("Latency is the problem", "latency is the problem", &t2);
        store
            .apply_decision(s2, &b, &Decision::Attach { idea_id, confidence: 0.9 }, "t", "m")
            .unwrap();

        let g = store.graph(None).unwrap();

        let idea = g.nodes.iter().find(|n| n.idea_id == Some(idea_id)).unwrap();
        assert!(idea.shared, "an idea in two conversations is shared");
        assert_eq!(idea.weight, 2);

        // The structural claim: both conversations reach the same idea node, so
        // the map is connected rather than two separate stars.
        let to_idea: Vec<_> = g
            .edges
            .iter()
            .filter(|e| e.target == format!("i{idea_id}") && e.kind == "from")
            .map(|e| e.source.clone())
            .collect();
        assert_eq!(to_idea.len(), 2);
        assert!(to_idea.contains(&format!("s{s1}")));
        assert!(to_idea.contains(&format!("s{s2}")));
    }

    #[test]
    fn a_repeated_idea_is_found_by_its_words() {
        let mut store = Store::open_in_memory().unwrap();
        let (s, t) = session_with(&mut store, "latency is the problem");
        let id = store
            .apply_decision(
                s,
                &verified("Latency is the problem.", "latency is the problem", &t),
                &Decision::New { related: vec![] },
                "t",
                "m",
            )
            .unwrap();
        assert_eq!(store.same_idea("latency  is THE problem", "").unwrap(), Some(id));
        assert_eq!(store.same_idea("cost is the problem", "").unwrap(), None);
        assert_eq!(store.same_idea("", "").unwrap(), None, "nothing is not a match");
    }

    #[test]
    fn repeated_ideas_share_one_node() {
        let mut store = Store::open_in_memory().unwrap();
        let mut idea = |said: &str| {
            let (s, t) = session_with(&mut store, said);
            let id = store
                .apply_decision(
                    s,
                    &verified("Latency is the problem", said, &t),
                    &Decision::New { related: vec![] },
                    "t",
                    "m",
                )
                .unwrap();
            (s, id)
        };
        let (s1, a) = idea("latency is the problem");
        let (s2, b) = idea("latency is the problem, again");
        assert_ne!(a, b, "saved as two rows, as older builds did");

        let g = store.graph(None).unwrap();
        let ideas: Vec<_> = g.nodes.iter().filter(|n| n.kind == "idea").collect();
        assert_eq!(ideas.len(), 1, "one thought, one node");
        assert_eq!(ideas[0].idea_id, Some(a), "the oldest keeps its node");
        assert!(ideas[0].shared);
        let from: Vec<_> = g
            .edges
            .iter()
            .filter(|e| e.kind == "from" && e.target == format!("i{a}"))
            .map(|e| e.source.clone())
            .collect();
        assert!(from.contains(&format!("s{s1}")) && from.contains(&format!("s{s2}")));
        assert!(!g
            .edges
            .iter()
            .any(|e| e.source == format!("i{b}") || e.target == format!("i{b}")));
    }

    #[test]
    fn deleted_messages_wait_in_the_bin() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .keep_deleted_messages(
                &[
                    Message { role: Role::User, content: "never mind".into() },
                    Message { role: Role::Assistant, content: "ok".into() },
                ],
                Some("2026-09-14T10:00:00Z"),
                None,
            )
            .unwrap();
        let bin = store.trash_list().unwrap();
        assert_eq!(bin.len(), 2);
        assert!(bin.iter().all(|i| i.kind == "message" && i.id < 0));
        assert!(store.trash_restore(bin[0].id, None).is_err(), "nothing to put it back into");
        store.trash_purge(bin[0].id).unwrap();
        assert_eq!(store.trash_list().unwrap().len(), 1);
        store.trash_empty().unwrap();
        assert!(store.trash_list().unwrap().is_empty());
    }

    #[test]
    fn the_make_picker_knows_which_conversations_are_unread() {
        let mut store = Store::open_in_memory().unwrap();
        let (s1, _) = session_with(&mut store, "latency is the problem");
        assert_eq!(store.selectable(None).unwrap()[0].extract_state, "pending");
        store
            .conn
            .execute("UPDATE sessions SET extract_state = 'done' WHERE id = ?1", [s1])
            .unwrap();
        assert_eq!(store.selectable(None).unwrap()[0].extract_state, "done");
    }

    #[test]
    fn a_conversation_with_no_ideas_is_kept_for_the_galaxy() {
        // It has nothing to hang a tree or an orbit from, but the galaxy draws
        // it as a failed star, so the store keeps it and the frontend drops it
        // from the arrangements that have no place for it.
        let mut store = Store::open_in_memory().unwrap();
        session_with(&mut store, "just saying hello");
        let g = store.graph(None).unwrap();
        assert_eq!(g.nodes.len(), 1);
        assert_eq!(g.nodes[0].weight, 0);
    }

    #[test]
    fn related_ideas_are_linked_without_being_merged() {
        let mut store = Store::open_in_memory().unwrap();
        let (s1, t1) = session_with(&mut store, "latency is the problem");
        let first = verified("Latency is the problem", "latency is the problem", &t1);
        let a =
            store.apply_decision(s1, &first, &Decision::New { related: vec![] }, "t", "m").unwrap();

        let (s2, t2) = session_with(&mut store, "speed matters most of all");
        let second = verified("Speed matters most", "speed matters most of all", &t2);
        let b = store
            .apply_decision(
                s2,
                &second,
                &Decision::New {
                    related: vec![(
                        a,
                        0.7,
                        Some("both treat latency as the binding constraint".into()),
                    )],
                },
                "t",
                "m",
            )
            .unwrap();

        assert_ne!(a, b, "related is not the same as merged");
        let g = store.graph(None).unwrap();
        assert_eq!(
            g.edges.iter().filter(|e| e.kind == "related").count(),
            1,
            "one faint link between two distinct ideas"
        );
    }

    /// A walk-back is a `related` row with a marker in its reason. The idea's
    /// file must name it, and the map must draw it as its own kind — a
    /// softening is not the same claim as a plain association.
    #[test]
    fn a_walk_back_is_listed_on_the_idea_and_drawn_as_its_own_kind() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, b) = two_ideas(&mut store);
        store
            .conn
            .execute(
                "INSERT INTO relations (idea_a, idea_b, kind, confidence, reasoning, created_at)
                 VALUES (?1, ?2, 'related', 0.8, ?3, ?4)",
                params![
                    a.min(b),
                    a.max(b),
                    format!("{WALKBACK_MARK}said it was only true on weekdays"),
                    Utc::now().to_rfc3339()
                ],
            )
            .unwrap();

        let listed = store.idea_view(a).unwrap().walkbacks;
        assert_eq!(listed.len(), 1, "the idea's file names its walk-back");
        assert_eq!(listed[0].other_id, b, "naming the other side, not itself");
        assert_eq!(
            listed[0].reasoning.as_deref(),
            Some("said it was only true on weekdays"),
            "the marker is stripped on the way out"
        );
        assert!(!listed[0].resolved);
        assert!(store.idea_view(a).unwrap().contradictions.is_empty());

        let edges = store.graph(None).unwrap().edges;
        assert_eq!(
            edges.iter().filter(|e| e.kind == "walkback").count(),
            1,
            "a walk-back is drawn as its own kind"
        );
        assert_eq!(
            edges.iter().filter(|e| e.kind == "related").count(),
            0,
            "and not also as a plain related link"
        );
        let edge = edges.iter().find(|e| e.kind == "walkback").unwrap();
        assert_eq!(
            edge.reasoning.as_deref(),
            Some("said it was only true on weekdays"),
            "the graph strips the marker too"
        );
    }

    /// A conversation's file names the contradictions that touch ideas it
    /// produced, with the side from this conversation named first.
    #[test]
    fn a_conversation_names_the_contradiction_that_touches_its_ideas() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, b) = two_ideas(&mut store);
        let session_id = store.idea_view(a).unwrap().evidence[0].session_id;
        store
            .conn
            .execute(
                "INSERT INTO relations (idea_a, idea_b, kind, confidence, reasoning, created_at)
                 VALUES (?1, ?2, 'contradicts', 0.9, 'both cannot hold', ?3)",
                params![a.min(b), a.max(b), Utc::now().to_rfc3339()],
            )
            .unwrap();

        let view = store.conversation_view(session_id).unwrap();
        assert_eq!(view.contradictions.len(), 1);
        let c = &view.contradictions[0];
        assert_eq!(c.idea_id, a.min(b), "both sides are here, so the lower id is first");
        assert_eq!(c.other_id, a.max(b));
        assert_eq!(c.reasoning.as_deref(), Some("both cannot hold"));
        assert!(!c.resolved);
        assert!(view.walkbacks.is_empty(), "a contradiction is not a walk-back");
    }

    #[test]
    fn conversations_are_labelled_by_their_opening_words() {
        assert_eq!(
            conversation_label("", "Landlords are parasites", "2026-08-22T10:00:00Z"),
            "Landlords are parasites",
            "the words identify the conversation; the date is shown elsewhere"
        );
        assert_eq!(conversation_label("", "   ", "2026-08-22T10:00:00Z"), "2026-08-22");
        let long = "x".repeat(100);
        assert!(
            conversation_label("", &long, "2026-08-22").ends_with('…'),
            "long openings are truncated"
        );
    }

    #[test]
    fn a_merge_is_remembered_and_can_be_taken_apart() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, _) = session_with(&mut store, "one");
        let (b, _) = session_with(&mut store, "two");
        let (c, _) = session_with(&mut store, "three");
        let work = store.create_folder("Work").unwrap();
        let play = store.create_folder("Play").unwrap();
        store.set_session_folder(a, work).unwrap();
        store.set_session_folder(b, play).unwrap();
        store.set_session_folder(c, play).unwrap();

        store.merge_folders(play, work).unwrap();
        let merges = store.folder_merges().unwrap();
        assert_eq!(merges.len(), 1);
        assert_eq!(merges[0].from_name, "Play");
        assert_eq!(merges[0].session_ids.len(), 2);

        // Moved on by hand since: it stays where it was put.
        store.set_session_folder(c, ROOT_FOLDER).unwrap();
        let back = store.unmerge_folders(merges[0].id).unwrap();
        assert_eq!(store.session_folder(a).unwrap(), work);
        assert_eq!(store.session_folder(b).unwrap(), back);
        assert_eq!(store.session_folder(c).unwrap(), ROOT_FOLDER);
        assert!(store.folder_merges().unwrap()[0].undone_at.is_some());
        assert!(store.unmerge_folders(merges[0].id).is_err(), "only once");
    }

    #[test]
    fn a_folder_hides_everything_outside_it() {
        let mut store = Store::open_in_memory().unwrap();
        let (kept, turns_a) = session_with(&mut store, "latency is the real problem");
        let (other, turns_b) = session_with(&mut store, "the garden needs weeding");

        store
            .apply_decision(
                kept,
                &verified("Latency is the problem", "latency is the real problem", &turns_a),
                &Decision::New { related: vec![] },
                "t",
                "m",
            )
            .unwrap();
        store
            .apply_decision(
                other,
                &verified("The garden needs weeding", "the garden needs weeding", &turns_b),
                &Decision::New { related: vec![] },
                "t",
                "m",
            )
            .unwrap();

        let work = store.create_folder("Work").unwrap();
        store.set_session_folder(kept, work).unwrap();

        // Unscoped sees both; scoped to Work sees only what was said there.
        assert_eq!(store.ideas(None).unwrap().len(), 2);
        assert_eq!(store.list_sessions(10, None).unwrap().len(), 2);

        let scoped = store.ideas(Some(work)).unwrap();
        assert_eq!(scoped.len(), 1, "a folder must hide ideas from outside it");
        assert!(scoped[0].claim.contains("Latency"));
        assert_eq!(store.list_sessions(10, Some(work)).unwrap().len(), 1);

        // And the map, or the folders are labels rather than separations.
        let g = store.graph(Some(work)).unwrap();
        assert_eq!(g.nodes.iter().filter(|n| n.kind == "conversation").count(), 1);
        assert_eq!(g.nodes.iter().filter(|n| n.kind == "idea").count(), 1);
    }

    /// An idea returned to in a second folder keeps only the quotes from the
    /// folder being looked at. Otherwise the Ideas tab, grouped by the first
    /// quote, filed it under a conversation that folder does not contain.
    #[test]
    fn evidence_is_scoped_to_the_folder_like_the_idea() {
        let mut store = Store::open_in_memory().unwrap();
        let (s1, t1) = session_with(&mut store, "latency is the real problem");
        let idea = store
            .apply_decision(
                s1,
                &verified("Latency is the problem", "latency is the real problem", &t1),
                &Decision::New { related: vec![] },
                "t",
                "m",
            )
            .unwrap();

        // Said again in another conversation, which is later filed elsewhere.
        let (s2, t2) = session_with(&mut store, "latency is the real problem");
        store
            .apply_decision(
                s2,
                &verified("Latency is the problem", "latency is the real problem", &t2),
                &Decision::Rewrite {
                    idea_id: idea,
                    new_claim: "Latency is the problem".into(),
                    confidence: 0.9,
                },
                "t",
                "m",
            )
            .unwrap();
        let work = store.create_folder("Work").unwrap();
        store.set_session_folder(s2, work).unwrap();

        assert_eq!(store.ideas(None).unwrap()[0].evidence.len(), 2, "both quotes kept");

        let scoped = store.ideas(Some(work)).unwrap();
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].evidence.len(), 1, "only the quote said in Work");
        assert_eq!(scoped[0].evidence[0].session_id, s2);

        let root = store.ideas(Some(ROOT_FOLDER)).unwrap();
        assert_eq!(root[0].evidence.len(), 1, "only the quote said in Root");
        assert_eq!(root[0].evidence[0].session_id, s1);
    }

    /// A conversation begun in one folder and carried on in another points back
    /// at the first. Filing it in the second would leave those connections
    /// behind, so the folders it reaches into are reported — unless the idea is
    /// at home in the folder it is about to go into too.
    #[test]
    fn a_recall_from_another_folder_is_reported() {
        let mut store = Store::open_in_memory().unwrap();
        let (work_session, turns) = session_with(&mut store, "the deadline is the real risk");
        store
            .apply_decision(
                work_session,
                &verified("The deadline is the real risk", "the deadline is the real risk", &turns),
                &Decision::New { related: vec![] },
                "t",
                "m",
            )
            .unwrap();
        let work = store.create_folder("Work").unwrap();
        store.set_session_folder(work_session, work).unwrap();
        let idea = store.ideas(Some(work)).unwrap()[0].id;

        let since = Utc::now().to_rfc3339();
        store.record_recall(&[idea], Some("c-live"), None).unwrap();

        let out = store.recalls_elsewhere("c-live", &since, ROOT_FOLDER).unwrap();
        assert_eq!(out.len(), 1, "the folder the idea lives in is named");
        assert_eq!(out[0].0, work);
        assert_eq!(out[0].2, 1, "one idea");

        // Filed into Work instead: the idea is already here, nothing to warn.
        assert!(store.recalls_elsewhere("c-live", &since, work).unwrap().is_empty());

        // A recall recorded before this stretch began is not this stretch's.
        let later = Utc::now().to_rfc3339();
        assert!(store.recalls_elsewhere("c-live", &later, ROOT_FOLDER).unwrap().is_empty());
    }

    #[test]
    fn a_short_ai_title_wins_over_the_opening_words() {
        assert_eq!(
            conversation_label(
                "American Economic Empire",
                "so today I wanted to talk about",
                "2026-08-22"
            ),
            "American Economic Empire"
        );
    }

    #[test]
    fn deleting_a_session_takes_its_turns_with_it() {
        let mut store = Store::open_in_memory().unwrap();
        let id =
            store.archive_session(&transcript::render(&convo()), "m", Utc::now(), None).unwrap();
        store.conn.execute("DELETE FROM sessions WHERE id = ?1", [id]).unwrap();
        assert!(store.turns(id).unwrap().is_empty(), "cascade did not fire");
    }

    /// A binned conversation comes back whole: same rows, same ids, same
    /// ideas with their evidence, and the bin entry consumed by the restore.
    #[test]
    fn a_trashed_session_comes_back_whole() {
        let mut store = Store::open_in_memory().unwrap();
        let (idea_a, idea_b) = two_ideas(&mut store);
        let session_id: i64 = store
            .conn
            .query_row("SELECT DISTINCT session_id FROM evidence", [], |r| r.get(0))
            .unwrap();

        store.trash_session(session_id).unwrap();

        assert!(
            store.list_sessions(10, None).unwrap().iter().all(|s| s.id != session_id),
            "gone from the record"
        );
        assert!(store.turns(session_id).unwrap().is_empty(), "turns went with it");
        assert!(store.ideas(None).unwrap().is_empty(), "ideas supported only by it went too");
        let bin = store.trash_list().unwrap();
        assert_eq!(bin.len(), 1, "one entry in the bin");
        assert!(!bin[0].label.is_empty(), "named so it can be found again");
        assert!(bin[0].detail.contains("turns"), "with a glanceable summary");

        store.trash_restore(bin[0].id, None).unwrap();

        let back = store.list_sessions(10, None).unwrap();
        assert_eq!(back.len(), 1, "the conversation is back");
        assert_eq!(back[0].id, session_id, "under its own id");
        assert_eq!(store.turns(session_id).unwrap().len(), 3, "its turns with it");
        let ideas = store.ideas(None).unwrap();
        assert_eq!(ideas.len(), 2, "both ideas back");
        assert!(ideas.iter().any(|i| i.id == idea_a), "with their own ids");
        assert!(ideas.iter().any(|i| i.id == idea_b));
        assert_eq!(store.trash_list().unwrap().len(), 0, "the bin entry is spent");
    }

    /// Trashing a conversation must not destroy the ideas only it supported —
    /// not even when the bin is emptied.
    #[test]
    fn deleting_a_conversation_archives_its_ideas() {
        let mut store = Store::open_in_memory().unwrap();
        let (idea_a, idea_b) = two_ideas(&mut store);
        let session_id: i64 = store
            .conn
            .query_row("SELECT DISTINCT session_id FROM evidence", [], |r| r.get(0))
            .unwrap();

        store.trash_session(session_id).unwrap();
        assert!(store.ideas(None).unwrap().is_empty(), "not live any more");
        let kept = store.archived_ideas().unwrap();
        assert!(kept.iter().any(|i| i.id == idea_a) && kept.iter().any(|i| i.id == idea_b));

        store.trash_empty().unwrap();
        let still = store.archived_ideas().unwrap();
        assert!(
            still.iter().any(|i| i.id == idea_a) && still.iter().any(|i| i.id == idea_b),
            "emptying the bin leaves the ideas in the archive"
        );
    }

    /// Restoring under an id that has been taken since: the rows land under a
    /// new id and everything that pointed at the old one is re-pointed, so
    /// neither the old work nor the restored conversation is corrupted.
    #[test]
    fn a_restore_under_taken_ids_repoints_everything() {
        let mut store = Store::open_in_memory().unwrap();
        let (idea_a, idea_b) = two_ideas(&mut store);
        let session_id: i64 = store
            .conn
            .query_row("SELECT DISTINCT session_id FROM evidence", [], |r| r.get(0))
            .unwrap();
        store.trash_session(session_id).unwrap();

        // The next conversation takes the freed id — which is exactly what
        // happens when work continues after the delete.
        let taken =
            store.archive_session(&transcript::render(&convo()), "m", Utc::now(), None).unwrap();
        assert_eq!(taken, session_id, "the id really was reused");

        let bin = store.trash_list().unwrap();
        store.trash_restore(bin[0].id, None).unwrap();

        let sessions = store.list_sessions(10, None).unwrap();
        assert_eq!(sessions.len(), 2, "both conversations stand");
        let restored = sessions.iter().find(|s| s.id != taken).expect("the restored one");
        let restored_id = restored.id;
        assert_ne!(restored_id, session_id, "under a new id");
        assert_eq!(store.turns(restored_id).unwrap().len(), 3, "its turns followed it");
        // Every turn's offsets still select its text out of the transcript.
        let stored = store.transcript(restored_id).unwrap().unwrap();
        for turn in store.turns(restored_id).unwrap() {
            let (s, e) = (turn.start_byte as usize, turn.end_byte as usize);
            assert_eq!(&stored[s..e], turn.text, "offsets survived the remap");
        }
        // The evidence followed both the conversation and its ideas.
        let ideas = store.ideas(None).unwrap();
        assert_eq!(ideas.len(), 2);
        assert!(ideas.iter().any(|i| i.id == idea_a) && ideas.iter().any(|i| i.id == idea_b));
        for idea in &ideas {
            for e in &idea.evidence {
                assert_eq!(e.session_id, restored_id, "evidence points at the restored session");
            }
        }
    }

    /// An idea binned on its own comes back with its quotes; a link that
    /// reconciliation drew again in the meantime is not duplicated.
    #[test]
    fn a_trashed_idea_comes_back_with_its_quotes() {
        let mut store = Store::open_in_memory().unwrap();
        let (idea_a, idea_b) = two_ideas(&mut store);

        store.trash_idea(idea_a).unwrap();
        assert!(store.ideas(None).unwrap().iter().all(|i| i.id != idea_a));
        assert_eq!(store.trash_list().unwrap().len(), 1);

        store.trash_restore(store.trash_list().unwrap()[0].id, None).unwrap();

        let ideas = store.ideas(None).unwrap();
        assert_eq!(ideas.len(), 2, "both ideas stand again");
        let back = ideas.iter().find(|i| i.id == idea_a).expect("restored under its own id");
        assert!(!back.evidence.is_empty(), "its quotes came back");
        let _ = idea_b;
    }

    /// Two ideas, each quoting its own turn, in one archived session — the
    /// minimum that puts a pair of ideas on the map, since an idea with no
    /// evidence behind it is not drawn at all.
    #[cfg(test)]
    fn two_ideas(store: &mut Store) -> (i64, i64) {
        use crate::extract::verify::{self, Turn};
        use crate::extract::{Extraction, VerifiedIdea};
        use crate::llm::types::RawIdea;

        let messages = vec![
            Message { role: Role::User, content: "working late is worth it".into() },
            Message { role: Role::Assistant, content: "say more".into() },
            Message { role: Role::User, content: "working late costs more than it earns".into() },
        ];
        let rendered = transcript::render(&messages);
        let session_id = store.archive_session(&rendered, "m", Utc::now(), None).unwrap();
        let turns: Vec<Turn> = store.verify_turns(session_id).unwrap();

        let idea = |claim: &str, quote: &str| RawIdea {
            claim: claim.into(),
            title: String::new(),
            quote: quote.into(),
            reasoning: String::new(),
            tag: "work".into(),
        };
        let ideas: Vec<VerifiedIdea> = [
            idea("Working late is worth it", "working late is worth it"),
            idea("Working late costs more than it earns", "working late costs more than it earns"),
        ]
        .into_iter()
        .map(|raw| {
            let located = verify::verify(&raw, &turns).expect("quote should verify");
            VerifiedIdea { raw, located }
        })
        .collect();

        store
            .save_extraction(
                session_id,
                &Extraction {
                    ideas,
                    rejected: vec![],
                    retried: false,
                    title: String::new(),
                    subtags: Vec::new(),
                    definitions: vec![],
                },
                "test",
                "m",
            )
            .unwrap();

        let stored = store.ideas(None).unwrap();
        assert_eq!(stored.len(), 2);
        (stored[0].id, stored[1].id)
    }

    /// A contradiction the person has settled must stop being drawn, and stop
    /// being brought up as an open tension on either idea's file — but must
    /// still be on record, or reconciliation redraws it the next time either
    /// side is touched. And since settling is a judgement, it can be taken
    /// back, which puts the link back on the map.
    #[test]
    fn a_settled_contradiction_stops_being_asked_about() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, b) = two_ideas(&mut store);
        store
            .conn
            .execute(
                "INSERT INTO relations (idea_a, idea_b, kind, confidence, reasoning, created_at)
                 VALUES (?1, ?2, 'contradicts', 0.9, 'both cannot hold', ?3)",
                params![a.min(b), a.max(b), Utc::now().to_rfc3339()],
            )
            .unwrap();

        let drawn = |s: &Store| {
            s.graph(None).unwrap().edges.into_iter().filter(|e| e.kind == "contradicts").count()
        };
        assert_eq!(drawn(&store), 1, "drawn before it is settled");
        let listed = store.idea_view(a).unwrap().contradictions;
        assert_eq!(listed.len(), 1, "and named on the idea's own file");
        assert_eq!(listed[0].other_id, b, "naming the other side, not itself");
        assert!(!listed[0].resolved);

        store.resolve_relation(listed[0].relation_id, None).unwrap();

        assert_eq!(drawn(&store), 0, "settled links are not drawn");
        let settled = store.idea_view(a).unwrap().contradictions;
        assert_eq!(settled.len(), 1, "still named, as a settled one");
        assert!(settled[0].resolved, "marked as dealt with, not open");
        assert!(store.idea_view(b).unwrap().contradictions[0].resolved, "from both sides");
        let still_there: i64 =
            store.conn.query_row("SELECT COUNT(*) FROM relations", [], |r| r.get(0)).unwrap();
        assert_eq!(still_there, 1, "kept on record, not deleted");

        // Taking the settlement back is the point of keeping it: the link is
        // drawn again and is an open tension once more.
        store.unresolve_relation(settled[0].relation_id).unwrap();
        assert_eq!(drawn(&store), 1, "reopened, it is drawn again");
        assert!(!store.idea_view(a).unwrap().contradictions[0].resolved);
    }

    /// How both stand is kept with the settlement, and survives the
    /// settlement being taken back so the next one can start from it.
    #[test]
    fn how_both_stand_is_kept_with_the_settlement() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, b) = two_ideas(&mut store);
        store
            .conn
            .execute(
                "INSERT INTO relations (idea_a, idea_b, kind, confidence, created_at)
                 VALUES (?1, ?2, 'contradicts', 0.9, ?3)",
                params![a.min(b), a.max(b), Utc::now().to_rfc3339()],
            )
            .unwrap();
        let id = store.idea_view(a).unwrap().contradictions[0].relation_id;
        let said = "one is about work, the other about home";

        store.resolve_relation(id, Some(said)).unwrap();
        let c = store.idea_view(a).unwrap().contradictions.remove(0);
        assert!(c.resolved);
        assert_eq!(c.resolution.as_deref(), Some(said));

        store.unresolve_relation(id).unwrap();
        let c = store.idea_view(b).unwrap().contradictions.remove(0);
        assert!(!c.resolved, "open again");
        assert_eq!(c.resolution.as_deref(), Some(said), "and the words are still there");

        // Dismissed without a word, it says nothing.
        store.resolve_relation(id, None).unwrap();
        assert_eq!(store.idea_view(a).unwrap().contradictions[0].resolution, None);
    }

    /// A link drawn without a reason can be given one; a link that has one
    /// keeps it.
    #[test]
    fn a_reason_is_filled_in_but_never_replaced() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, b) = two_ideas(&mut store);
        store
            .conn
            .execute(
                "INSERT INTO relations (idea_a, idea_b, kind, confidence, created_at)
                 VALUES (?1, ?2, 'contradicts', 0.9, ?3)",
                params![a.min(b), a.max(b), Utc::now().to_rfc3339()],
            )
            .unwrap();
        let id = store.idea_view(a).unwrap().contradictions[0].relation_id;
        assert_eq!(store.contradiction_pair(id).unwrap().2, None);

        store.set_relation_reasoning(id, "one says always, the other never").unwrap();
        store.set_relation_reasoning(id, "a second opinion").unwrap();
        let (first, second, why) = store.contradiction_pair(id).unwrap();
        assert!(!first.is_empty() && !second.is_empty(), "both claims come back");
        assert_eq!(why.as_deref(), Some("one says always, the other never"));
    }

    /// Rewording by hand has to be as reversible as the model rewording it,
    /// which means going through the same revision trail.
    #[test]
    fn rewording_an_idea_by_hand_can_be_undone() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = two_ideas(&mut store);
        let was = store.idea_view(id).unwrap().claim;

        store.set_claim(id, "Working late is rarely worth it").unwrap();
        let view = store.idea_view(id).unwrap();
        assert_eq!(view.claim, "Working late is rarely worth it");
        assert_eq!(view.revisions.len(), 1, "the edit is on the record");
        assert_eq!(view.revisions[0].prev_claim, was);

        store.revert_revision(view.revisions[0].id).unwrap();
        assert_eq!(store.idea_view(id).unwrap().claim, was);

        // An edit that changes nothing should not litter the trail.
        store.set_claim(id, &was).unwrap();
        store.set_claim(id, "   ").unwrap();
        assert_eq!(store.idea_view(id).unwrap().revisions.len(), 1);
    }

    /// The load-bearing test for paragraphing: breaking a turn up must not
    /// move a highlight by a single byte. Provenance is a byte range into the
    /// turn's exact text, and this is the change most able to break it
    /// silently — a highlight on the wrong words looks perfectly fine.
    #[test]
    fn paragraph_breaks_do_not_move_a_highlight() {
        use crate::extract::verify::{self, Turn};
        use crate::extract::{Extraction, VerifiedIdea};
        use crate::llm::types::RawIdea;

        let long = format!(
            "caf\u{e9} \u{1F600} thinking out loud here. {}latency is the real problem. {}",
            "Filler sentence one to make this long. ".repeat(6),
            "Filler sentence two to close it off. ".repeat(6),
        );
        let mut store = Store::open_in_memory().unwrap();
        let rendered = transcript::render(&[Message { role: Role::User, content: long.clone() }]);
        let session_id = store.archive_session(&rendered, "m", Utc::now(), None).unwrap();

        let turns: Vec<Turn> = store.verify_turns(session_id).unwrap();
        let raw = RawIdea {
            claim: "Latency is the real problem".into(),
            title: String::new(),
            quote: "latency is the real problem".into(),
            reasoning: String::new(),
            tag: "perf".into(),
        };
        let located = verify::verify(&raw, &turns).expect("quote should verify");
        store
            .save_extraction(
                session_id,
                &Extraction {
                    ideas: vec![VerifiedIdea { raw, located }],
                    rejected: vec![],
                    retried: false,
                    title: String::new(),
                    subtags: vec![],
                    definitions: vec![],
                },
                "test",
                "m",
            )
            .unwrap();

        // `save_extraction` is the pre-reconciliation path and does not set a
        // tag — real ideas get theirs from `apply_decision`. Set it here so the
        // join that carries a tag through to a highlight is exercised.
        store.conn.execute("UPDATE ideas SET tag = 'perf'", []).unwrap();

        let turn_id = turns[0].id;
        let breaks = crate::extract::paragraphs::locate(
            &turns[0].text,
            &["latency is the real problem.".into()],
        );
        assert_eq!(breaks.len(), 1, "the fixture should offer exactly one break");
        store.set_paragraphs(turn_id, &breaks, "test").unwrap();

        let view = store.conversation_view(session_id).unwrap();
        let segments = &view.turns[0].segments;

        // Nothing was added, removed or reordered.
        assert_eq!(
            segments.iter().map(|s| s.text.as_str()).collect::<String>(),
            turns[0].text,
            "the text must survive paragraphing character for character"
        );
        // The highlight is still on exactly the words it was taken from.
        let lit: Vec<&Segment> = segments.iter().filter(|s| s.idea_id.is_some()).collect();
        assert_eq!(lit.len(), 1);
        assert_eq!(lit[0].text, "latency is the real problem");
        assert_eq!(lit[0].tag.as_deref(), Some("perf"), "and carries its tag's name");
        // And there are now two paragraphs where there was one.
        assert_eq!(segments.iter().filter(|s| s.paragraph_start).count(), 1);
    }

    /// With no breaks recorded, a turn must come back exactly as it always has.
    #[test]
    fn a_turn_nobody_has_broken_up_is_unchanged() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, _) = two_ideas(&mut store);
        let session_id = store.idea_view(a).unwrap().evidence[0].session_id;
        let view = store.conversation_view(session_id).unwrap();
        for turn in &view.turns {
            assert!(
                !turn.segments.iter().any(|s| s.paragraph_start),
                "no breaks recorded, so nothing opens a paragraph"
            );
        }
    }

    #[test]
    fn a_summary_is_cut_from_the_text_not_written_about_it() {
        let (title, summary) = summarize_output(
            "# A talk on greed\n\nThis is the opening line. It carries on \
             for long enough that it has to be cut, because the card wants a \
             couple of sentences and not the whole first paragraph.",
        );
        assert_eq!(title, "A talk on greed");
        assert!(summary.contains("This is the opening line"));
        assert!(summary.len() < 280, "summary kept to a card-sized line: {summary}");
    }

    #[test]
    fn a_make_output_is_kept_listed_and_edited() {
        let mut store = Store::open_in_memory().unwrap();
        let id = store
            .save_make_output(
                1,
                "A talk",
                "This is a summary.",
                "# A talk\n\nFirst paragraph.",
                "markdown",
                "write a talk",
                &[1, 2],
            )
            .unwrap();
        let listed = store.list_make_outputs(None).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, id);
        assert_eq!(listed[0].title, "A talk");
        assert_eq!(listed[0].sessions.len(), 2);

        store.update_make_output(id, "# A talk\n\nSecond take.", None).unwrap();
        let got = store.get_make_output(id).unwrap().unwrap();
        assert!(got.content.contains("Second take"));
        assert_eq!(got.summary, "Second take.");

        store.trash_make_output(id).unwrap();
        assert!(store.list_make_outputs(None).unwrap().is_empty());
    }

    /// An output remembers the conversations it was made from. Once one of
    /// them is binned the output must still resolve it — and say where it went,
    /// so the page can offer to bring it back rather than showing a dead name.
    #[test]
    fn an_output_source_in_the_bin_is_found_and_named() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute(
                "INSERT INTO sessions (id, started_at, transcript, model, title)
                 VALUES (1, '2024-01-01T00:00:00Z', 'USER: hi', 'test', 'A talk')",
                [],
            )
            .unwrap();
        let id = store
            .save_make_output(1, "Made", "summary", "# Made", "markdown", "write", &[1])
            .unwrap();

        store.trash_session(1).unwrap();

        let listed = store.list_make_outputs(None).unwrap();
        let output = listed.iter().find(|o| o.id == id).unwrap();
        assert_eq!(output.sessions.len(), 1);
        assert_eq!(output.sessions[0].status, "trashed");
        assert!(output.sessions[0].trash_id.is_some());
        assert_eq!(output.sessions[0].title, "A talk");
    }

    /// A conversation's own category is stored on it and read back, and a
    /// working title given while it was live sticks unless the person renamed
    /// it by hand.
    #[test]
    fn a_live_annotation_is_stored_and_read_back() {
        let mut store = Store::open_in_memory().unwrap();
        let (s, _) = session_with(&mut store, "Debt binds the future");
        store.set_session_annotation(s, "Debt Binds the Future", "money").unwrap();

        let listed = store.list_sessions(-1, None).unwrap();
        assert_eq!(listed[0].category, "money");
        assert_eq!(listed[0].title, "Debt Binds the Future");

        // A person's own name wins forever; the working one cannot overwrite it.
        store.rename_session(s, "My Name").unwrap();
        store.set_session_annotation(s, "Should Not Stick", "debt").unwrap();
        let listed = store.list_sessions(-1, None).unwrap();
        assert_eq!(listed[0].title, "My Name", "a hand rename is never overwritten");
        assert_eq!(listed[0].category, "debt", "the category is still retold");
    }

    #[test]
    fn the_digest_reassigns_the_category() {
        let mut store = Store::open_in_memory().unwrap();
        let (s, _) = session_with(&mut store, "Debt binds the future");
        store.file_session_category(s, "money").unwrap();
        store.file_session_category(s, "debt").unwrap();
        let listed = store.list_sessions(-1, None).unwrap();
        assert_eq!(listed[0].category, "debt", "the later read's category wins");
    }

    /// Once the person files a conversation themselves, neither the live guess
    /// nor a later read may move it.
    #[test]
    fn a_hand_filed_category_is_never_overwritten() {
        let mut store = Store::open_in_memory().unwrap();
        let (s, _) = session_with(&mut store, "Debt binds the future");
        store.set_session_category(s, "personal").unwrap();
        store.set_session_annotation(s, "Title", "money").unwrap();
        store.file_session_category(s, "debt").unwrap();
        let listed = store.list_sessions(-1, None).unwrap();
        assert_eq!(listed[0].category, "personal");
    }

    #[test]
    fn a_rename_moves_the_conversations_and_the_kind() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, _) = session_with(&mut store, "One");
        store.set_category_meta("chess", "learn", "openings").unwrap();
        store.set_session_category(a, "chess").unwrap();
        assert_eq!(store.rename_category("chess", "games").unwrap(), 1);
        assert_eq!(store.list_sessions(-1, None).unwrap()[0].category, "games");
        let meta = store.category_meta().unwrap();
        assert_eq!(meta.len(), 1);
        assert_eq!(meta[0].name, "games");
        assert!(store.rename_category("games", "work").is_err(), "never merged");
        assert!(store.rename_category("work", "job").is_err(), "a default keeps its name");
    }

    #[test]
    fn deleting_a_default_hides_it_until_reset() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, _) = session_with(&mut store, "One");
        store.set_session_category(a, "dream").unwrap();
        assert_eq!(store.delete_category("dream").unwrap(), 1);
        assert_eq!(store.list_sessions(-1, None).unwrap()[0].category, "");
        assert_eq!(store.hidden_categories().unwrap(), ["dream"]);
        store.reset_hidden_categories().unwrap();
        assert!(store.hidden_categories().unwrap().is_empty());

        store.set_category_meta("chess", "learn", "").unwrap();
        store.delete_category("chess").unwrap();
        assert!(store.category_meta().unwrap().is_empty());
        assert!(store.hidden_categories().unwrap().is_empty(), "only defaults hide");
    }

    /// The list the rail's category picker and the annotation are told to
    /// reuse: the categories conversations already wear, most used first.
    #[test]
    fn session_categories_come_most_used_first() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, _) = session_with(&mut store, "One");
        let (b, _) = session_with(&mut store, "Two");
        let (c, _) = session_with(&mut store, "Three");
        store.file_session_category(a, "money").unwrap();
        store.file_session_category(b, "debt").unwrap();
        store.file_session_category(c, "money").unwrap();

        let listed = store.session_categories_in(None).unwrap();
        assert_eq!(listed, ["money", "debt"], "most worn first, then the rest");
    }

    /// A definition the read of `session` found in its one turn.
    fn said(
        session: &(i64, Vec<crate::extract::verify::Turn>),
        term: &str,
        meaning: &str,
        quote: &str,
    ) -> crate::extract::VerifiedDefinition {
        let shell = crate::llm::types::RawIdea {
            claim: meaning.into(),
            title: String::new(),
            quote: quote.into(),
            reasoning: String::new(),
            tag: String::new(),
        };
        let located = crate::extract::verify::verify(&shell, &session.1).expect("quote verifies");
        crate::extract::VerifiedDefinition {
            raw: crate::extract::prompt::RawDefinition {
                term: term.into(),
                definition: meaning.into(),
                quote: quote.into(),
            },
            located,
        }
    }

    fn note_in(store: &mut Store, folder: Option<i64>, title: &str) -> i64 {
        let n = store.create_note(folder).unwrap();
        store.save_note(n.id, title, "<p>words</p>", None).unwrap();
        n.id
    }

    fn terms(store: &Store, folder: Option<i64>) -> Vec<String> {
        store.definitions(folder).unwrap().into_iter().map(|d| d.term).collect()
    }

    #[test]
    fn a_term_coined_from_notes_is_listed_with_its_origin_and_its_notes() {
        let mut store = Store::open_in_memory().unwrap();
        let folder = store.create_folder("Ideas").unwrap();
        let a = note_in(&mut store, Some(folder), "Kings");
        let b = note_in(&mut store, None, "Bread");

        let id = store
            .accept_term(
                "  imaginary   self-martyrdom ",
                " Suffering for people who never asked. ",
                &[a, b, a, 9_999],
                Some(" I suffer so that nobody has to "),
            )
            .unwrap();

        let all = store.definitions(None).unwrap();
        assert_eq!(all.len(), 1);
        let d = &all[0];
        assert_eq!(d.id, id);
        assert_eq!(d.term, "imaginary self-martyrdom");
        assert_eq!(d.definition, "Suffering for people who never asked.");
        assert_eq!(d.quote, "I suffer so that nobody has to");
        assert_eq!((d.origin.as_str(), d.session_id, d.session_title.as_str()), ("coined", 0, ""));
        assert_eq!(d.note_ids, vec![a, b], "once each, and not the note that does not exist");
        let created: String = store
            .conn
            .query_row("SELECT created_at FROM definitions WHERE id = ?1", [id], |r| r.get(0))
            .unwrap();
        assert_eq!(d.started_at, created);
        assert!(DateTime::parse_from_rfc3339(&d.started_at).is_ok());

        // Filed where its first note is.
        assert_eq!(terms(&store, Some(folder)), vec!["imaginary self-martyrdom"]);
        assert!(terms(&store, Some(ROOT_FOLDER)).is_empty());
    }

    #[test]
    fn a_term_with_no_notes_left_is_filed_in_root_and_a_quote_is_optional() {
        let mut store = Store::open_in_memory().unwrap();
        store.accept_term("lone term", "Means something.", &[9_999], None).unwrap();
        let d = store.definitions(Some(ROOT_FOLDER)).unwrap().remove(0);
        assert_eq!((d.quote.as_str(), d.note_ids.len()), ("", 0));
    }

    #[test]
    fn what_was_said_in_a_conversation_reads_as_said() {
        let mut store = Store::open_in_memory().unwrap();
        let session = session_with(&mut store, "By debt I mean a promise that owns you");
        store
            .replace_definitions(
                session.0,
                &[said(&session, "debt", "A promise that owns you", "a promise that owns you")],
                false,
            )
            .unwrap();
        let d = store.definitions(None).unwrap().remove(0);
        assert_eq!((d.origin.as_str(), d.session_id), ("said", session.0));
        assert!(d.note_ids.is_empty());
        assert!(!d.session_title.is_empty() || !d.started_at.is_empty());
    }

    #[test]
    fn a_term_needs_a_name_a_meaning_and_a_name_not_already_in_use() {
        let mut store = Store::open_in_memory().unwrap();
        assert!(store.accept_term("  ", "x", &[], None).is_err());
        assert!(store.accept_term("x", " \n ", &[], None).is_err());

        let first = store.accept_term("Borrowed Crown", "Authority lent.", &[], None).unwrap();
        let again = store.accept_term("borrowed   crown", "Something else.", &[], None);
        assert!(again.unwrap_err().to_string().contains("already"));
        assert_eq!(store.definitions(None).unwrap().len(), 1);

        // Said in a conversation counts too.
        let session = session_with(&mut store, "By debt I mean a promise that owns you");
        store
            .replace_definitions(
                session.0,
                &[said(&session, "debt", "A promise", "a promise that owns you")],
                false,
            )
            .unwrap();
        assert!(store.accept_term("DEBT", "Another meaning.", &[], None).is_err());

        // Set aside, the name is free again.
        store.set_definition_archived(first, true).unwrap();
        store.accept_term("borrowed crown", "A second thought.", &[], None).unwrap();
    }

    #[test]
    fn a_coined_term_survives_reading_a_conversation_again() {
        let mut store = Store::open_in_memory().unwrap();
        let session = session_with(&mut store, "By debt I mean a promise that owns you");
        let found = said(&session, "debt", "A promise that owns you", "a promise that owns you");
        store.replace_definitions(session.0, std::slice::from_ref(&found), false).unwrap();
        store.accept_term("borrowed crown", "Authority lent.", &[], None).unwrap();
        assert_eq!(store.definitions(None).unwrap().len(), 2);

        // A full re-read clears and rewrites the conversation's own, and only those.
        store.replace_definitions(session.0, &[], false).unwrap();
        assert_eq!(terms(&store, None), vec!["borrowed crown"]);

        // So does undoing its extraction outright.
        store.replace_definitions(session.0, &[found], false).unwrap();
        store.clear_extraction(session.0).unwrap();
        assert_eq!(terms(&store, None), vec!["borrowed crown"]);
    }

    #[test]
    fn a_coined_term_can_be_set_aside_binned_restored_and_deleted_for_good() {
        let mut store = Store::open_in_memory().unwrap();
        let id = store.accept_term("borrowed crown", "Authority lent.", &[], None).unwrap();

        store.set_definition_archived(id, true).unwrap();
        assert!(store.definitions(None).unwrap().is_empty());
        assert_eq!(store.archived_definitions().unwrap()[0].term, "borrowed crown");
        assert_eq!(store.archived_definitions().unwrap()[0].origin, "coined");
        store.set_definition_archived(id, false).unwrap();
        assert_eq!(terms(&store, None), vec!["borrowed crown"]);

        store.trash_definition(id).unwrap();
        assert!(store.definitions(None).unwrap().is_empty());
        let bin = store.trash_list().unwrap();
        assert_eq!((bin[0].kind.as_str(), bin[0].label.as_str()), ("definition", "borrowed crown"));
        store.trash_restore(bin[0].id, None).unwrap();
        assert_eq!(terms(&store, None), vec!["borrowed crown"]);

        store.trash_definition(id).unwrap();
        let bin = store.trash_list().unwrap();
        store.trash_purge(bin[0].id).unwrap();
        assert!(store.trash_list().unwrap().is_empty());
        assert!(store.definitions(None).unwrap().is_empty());
        assert!(store.archived_definitions().unwrap().is_empty());
    }

    #[test]
    fn a_binned_conversation_hides_what_was_said_in_it_but_not_what_was_coined() {
        let mut store = Store::open_in_memory().unwrap();
        let session = session_with(&mut store, "By debt I mean a promise that owns you");
        store
            .replace_definitions(
                session.0,
                &[said(&session, "debt", "A promise", "a promise that owns you")],
                false,
            )
            .unwrap();
        store.accept_term("borrowed crown", "Authority lent.", &[], None).unwrap();

        store.trash_session(session.0).unwrap();
        assert_eq!(terms(&store, None), vec!["borrowed crown"]);

        let bin = store.trash_list().unwrap();
        let conversation = bin.iter().find(|b| b.kind == "session").unwrap();
        store.trash_restore(conversation.id, None).unwrap();
        let mut back = terms(&store, None);
        back.sort();
        assert_eq!(back, vec!["borrowed crown", "debt"]);
    }

    #[test]
    fn a_coined_term_follows_its_folder_when_the_folder_goes() {
        let mut store = Store::open_in_memory().unwrap();
        let doomed = store.create_folder("Doomed").unwrap();
        let merged = store.create_folder("Merged").unwrap();
        let target = store.create_folder("Target").unwrap();
        let a = note_in(&mut store, Some(doomed), "a");
        let b = note_in(&mut store, Some(merged), "b");
        store.accept_term("one", "First.", &[a], None).unwrap();
        store.accept_term("two", "Second.", &[b], None).unwrap();
        assert_eq!(terms(&store, Some(doomed)), vec!["one"]);

        store.delete_folder(doomed).unwrap();
        assert_eq!(terms(&store, Some(ROOT_FOLDER)), vec!["one"], "back to Root, like its note");

        store.merge_folders(merged, target).unwrap();
        assert_eq!(terms(&store, Some(target)), vec!["two"]);
        assert!(terms(&store, Some(merged)).is_empty());
    }
}
