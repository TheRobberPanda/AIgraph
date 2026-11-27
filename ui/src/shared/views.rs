//! A conversation and an idea as they are read: transcript runs with the
//! ideas they produced, and the pairs waiting on a person. Was `views.ts` and
//! `review.ts`.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::json;

use crate::shared::ideas::Addendum;
use crate::tauri::{call, invoke};

type R<T> = Result<T, String>;

/// A run of transcript. Highlighted runs carry the idea they produced.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Segment {
    pub text: String,
    pub idea_id: Option<i64>,
    pub claim: Option<String>,
    pub title: Option<String>,
    pub reasoning: Option<String>,
    pub tag: Option<String>,
    /// This run opens a paragraph. Derived from stored offsets — the text
    /// itself is never edited, so highlights cannot drift.
    #[serde(default)]
    pub paragraph_start: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ViewTurn {
    pub id: i64,
    /// "user" or "assistant".
    pub role: String,
    pub segments: Vec<Segment>,
    /// A short version of an answer. The answer itself is always in `segments`.
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ConversationView {
    pub session_id: i64,
    pub started_at: String,
    pub title: String,
    pub model: String,
    pub turns: Vec<ViewTurn>,
    /// Contradictions touching an idea this conversation produced.
    #[serde(default)]
    pub contradictions: Vec<SessionClash>,
    /// Walk-backs touching an idea this conversation produced.
    #[serde(default)]
    pub walkbacks: Vec<SessionClash>,
    /// The AI settings this conversation ran under. An open map on purpose:
    /// what the model is told will grow, and the screen can show whatever is
    /// in here without another change to the schema.
    #[serde(default)]
    pub ai_profile: BTreeMap<String, Option<String>>,
    /// What the conversation was used for: a subset of "ask", "edit", "chat".
    /// Empty until the backend sends it with the view.
    #[serde(default)]
    pub modes: Vec<String>,
    /// `"note"` when this is the log of what was mapped of a note, which the
    /// header then offers to open; `"chat"` (or empty) for a conversation.
    #[serde(default)]
    pub kind: String,
    /// The note a `"note"` session is the log of.
    #[serde(default)]
    pub note_id: Option<i64>,
}

/// A relation between two ideas where one side came from this conversation.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct SessionClash {
    pub relation_id: i64,
    /// The side that belongs here. When both do, the lower id.
    pub idea_id: i64,
    pub idea_claim: String,
    pub idea_title: String,
    pub other_id: i64,
    pub other_claim: String,
    pub other_title: String,
    pub reasoning: Option<String>,
    pub resolved: bool,
    pub resolution: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct IdeaEvidence {
    pub id: i64,
    pub session_id: i64,
    pub turn_id: i64,
    pub started_at: String,
    pub quote: String,
    pub reasoning: String,
    pub normalized: bool,
    /// The conversation this was said in, by name.
    pub session_title: String,
    /// The words either side of the quote in the turn it came from, already
    /// cut to whole words. Sliced in the backend, on UTF-8 offsets.
    #[serde(default)]
    pub before: String,
    #[serde(default)]
    pub after: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct IdeaRevision {
    pub id: i64,
    pub prev_claim: String,
    pub new_claim: String,
    pub confidence: f64,
    pub created_at: String,
    pub reverted_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct IdeaView {
    pub id: i64,
    pub claim: String,
    pub title: String,
    pub revision: i64,
    pub evidence: Vec<IdeaEvidence>,
    pub revisions: Vec<IdeaRevision>,
    /// What this idea is recorded as contradicting, and has not been settled.
    #[serde(default)]
    pub contradictions: Vec<Contradiction>,
    /// Where this idea was later softened or walked back.
    #[serde(default)]
    pub walkbacks: Vec<Contradiction>,
    /// What settling a contradiction added beside the claim.
    #[serde(default)]
    pub addenda: Vec<Addendum>,
}

/// Another idea that cannot be true at the same time as this one.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Contradiction {
    pub relation_id: i64,
    pub other_id: i64,
    pub other_claim: String,
    pub other_title: String,
    pub reasoning: Option<String>,
    /// Already dealt with. Kept in the view so the decision can be taken back.
    pub resolved: bool,
    /// How both stand, in the person's words, when they said.
    pub resolution: Option<String>,
}

pub async fn conversation_view(session_id: i64) -> R<ConversationView> {
    invoke("conversation_view", json!({ "sessionId": session_id })).await
}

pub async fn idea_view(idea_id: i64) -> R<IdeaView> {
    invoke("idea_view", json!({ "ideaId": idea_id })).await
}

pub async fn revert_revision(revision_id: i64) -> R<()> {
    invoke("revert_revision", json!({ "revisionId": revision_id })).await
}

// ── review: pairs the engine was not sure enough to settle ──────────────────

/// One pair the engine judged, but not surely enough to settle on its own.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ReviewItem {
    pub id: i64,
    pub idea_a: i64,
    pub idea_b: i64,
    pub claim_a: String,
    pub claim_b: String,
    pub title_a: String,
    pub title_b: String,
    /// "duplicate" | "refines" | "contradicts".
    pub kind: String,
    pub confidence: f64,
    pub reason: Option<String>,
    pub merged_claim: Option<String>,
    /// JSON array of how each judge saw the pair. Read with `parse_votes`.
    pub votes: String,
    pub created_at: String,
}

/// What one judge made of a pair. Several are asked so an unsure one can be
/// told from a confident one, and so their disagreement is on record.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Vote {
    /// "llm" | "llm_swapped" | "nli".
    pub judge: String,
    pub verdict: String,
    pub confidence: f64,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub merged_claim: Option<String>,
}

/// One merge that can still be taken back.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct MergeItem {
    pub id: i64,
    pub kept_id: i64,
    pub kept_claim: String,
    pub absorbed_id: Option<i64>,
    pub claim: String,
    pub verdict: String,
    pub confidence: f64,
    pub created_at: String,
}

/// Pairs waiting on a person, with both claims and names resolved.
pub async fn list_review() -> R<Vec<ReviewItem>> {
    call("list_review").await
}

/// Settle one pair: accept the engine's read, or turn it down.
pub async fn decide_review(id: i64, accept: bool) -> R<()> {
    invoke("decide_review", json!({ "id": id, "accept": accept })).await
}

/// The merges the engine made that can still be undone, newest first.
pub async fn list_merges(limit: usize) -> R<Vec<MergeItem>> {
    invoke("list_merges", json!({ "limit": limit })).await
}

/// Put a folded idea back as its own. Resolves to how many ideas came back.
pub async fn undo_merge(id: i64) -> R<i64> {
    invoke("undo_merge", json!({ "id": id })).await
}

/// Read every pair again, rather than only the ones the last read could not
/// settle. Runs in the background; the change shows up as an event.
pub async fn sweep_engine(all: bool, folder: Option<i64>) -> R<()> {
    invoke("engine_sweep", json!({ "all": all, "folder": folder })).await
}

/// Fires when the review set can have changed — a sweep, or a merge undone.
/// Ideas moving can bring pairs with them, so `ideas:changed` is watched too.
pub const REVIEW_CHANGED: &str = "review:changed";

/// The judges' verdicts kept for one pair. Empty when the JSON is unreadable,
/// so a bad record shows the pair without a judgement.
pub fn parse_votes(json: &str) -> Vec<Vote> {
    serde_json::from_str(json).unwrap_or_default()
}

/// Where `quote` sits in `text`, as a byte range of `text`.
///
/// Matched on letters and digits only: the verifier lets a quote through
/// with small differences in punctuation and spacing, so an exact search
/// would miss words it has already vouched for.
pub fn locate(text: &str, quote: &str) -> Option<(usize, usize)> {
    // Each kept character, lowercased, with where it starts and ends.
    let mut flat: Vec<(char, usize, usize)> = Vec::new();
    for (i, c) in text.char_indices() {
        if c.is_alphanumeric() {
            flat.extend(c.to_lowercase().map(|l| (l, i, i + c.len_utf8())));
        }
    }
    let q: Vec<char> = quote.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    if q.is_empty() || q.len() > flat.len() {
        return None;
    }
    let s = (0..=flat.len() - q.len()).find(|s| flat[*s..*s + q.len()].iter().map(|f| f.0).eq(q.iter().copied()))?;
    Some((flat[s].1, flat[s + q.len() - 1].2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quote_is_found_past_differences_in_punctuation() {
        let text = "Well — by Freedom, I mean: choosing. Yes.";
        let (a, b) = locate(text, "by freedom I mean choosing").unwrap();
        assert_eq!(&text[a..b], "by Freedom, I mean: choosing");
        assert_eq!(locate(text, "not here"), None);
        assert_eq!(locate(text, "…"), None);
    }
}
