//! Ideas, the reading that finds them, and what is known about a read.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use leptos::prelude::*;
use serde::Deserialize;
use serde_json::json;

use crate::local::now_ms;
use crate::shared::chat::SessionSummary;
use crate::tauri::{call, invoke, listen_scoped};

type R<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Evidence {
    pub id: i64,
    pub session_id: i64,
    pub turn_id: i64,
    pub quote: String,
    pub start_byte: usize,
    pub end_byte: usize,
    /// Found via the normalized fallback rather than an exact match.
    pub normalized: bool,
    /// The quote appears more than once; the first occurrence was taken.
    pub ambiguous: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Idea {
    pub id: i64,
    pub claim: String,
    /// A short, glanceable name, written from context.
    pub title: String,
    /// The idea's tag — coloured the same way on the map and in lists.
    pub tag: String,
    pub evidence: Vec<Evidence>,
    /// What settling a contradiction added beside this claim.
    #[serde(default)]
    pub addenda: Vec<Addendum>,
    /// "extracted" (read out of a conversation) | "main" (a larger idea the
    /// ideas beneath it point at; it has no quote and no evidence of its own).
    #[serde(default = "extracted_kind")]
    pub kind: String,
    /// Who made a main idea: "person" or "model". A model's proposal that the
    /// person accepted stays "model". Extracted ideas are the model's reading.
    #[serde(default = "model_maker")]
    pub made_by: String,
    /// The main ideas this one sits under (those not set aside).
    #[serde(default)]
    pub parents: Vec<i64>,
    /// The ideas that sparked this one, if it is a main idea.
    #[serde(default)]
    pub children: Vec<i64>,
    /// How strong the model rated it, between nought and one. `None` if unrated.
    #[serde(default)]
    pub quality: Option<f64>,
    /// The model's reason for the rating.
    #[serde(default)]
    pub quality_why: String,
}

fn extracted_kind() -> String {
    "extracted".to_string()
}

fn model_maker() -> String {
    "model".to_string()
}

/// A note kept beside a claim rather than written over it.
///
/// Settling a contradiction leaves one of these: a reword, said about this
/// claim alone, or the statement that made this claim and the one it clashed
/// with both stand. The claim itself is never touched, so its quote still
/// matches what was said.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Addendum {
    pub id: i64,
    pub text: String,
    /// "reword" | "resolution".
    pub kind: String,
    /// The other side of the contradiction it came from, while that exists.
    pub other_claim: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Diagnostics {
    pub ideas: i64,
    pub rejected: i64,
    pub drop_rate: f64,
    pub normalized: i64,
    pub sessions_extracted: i64,
    pub sessions_pending: i64,
    pub by_reason: Vec<(String, i64)>,
}

/// Ideas from conversations in one folder, or every folder when `None`.
pub async fn list_ideas(folder: Option<i64>) -> R<Vec<Idea>> {
    invoke("ideas", json!({ "folder": folder })).await
}

pub async fn get_diagnostics() -> R<Diagnostics> {
    call("diagnostics").await
}

pub async fn extract_session(session_id: i64) -> R<i64> {
    invoke("extract_session", json!({ "sessionId": session_id })).await
}

/// Extraction fires `ideas:changed` many times a second, and every panel
/// listening reloads everything it shows each time.
const IDEAS_CHANGED_GAP_MS: f64 = 250.0;

/// Run `cb` when the idea set changes, for as long as the current scope lives:
/// at once for a lone change, then at most every `IDEAS_CHANGED_GAP_MS` while
/// more keep coming.
pub fn on_ideas_changed(cb: impl Fn() + 'static) {
    let cb = Rc::new(cb);
    let last = Rc::new(Cell::new(0.0_f64));
    let timer: Rc<Cell<Option<TimeoutHandle>>> = Rc::new(Cell::new(None));
    {
        let timer = timer.clone();
        crate::local::on_cleanup(move || {
            if let Some(t) = timer.take() {
                t.clear();
            }
        });
    }
    listen_scoped::<serde_json::Value>("ideas:changed", move |_| {
        if let Some(t) = timer.get() {
            timer.set(Some(t));
            return;
        }
        let run = {
            let (cb, last, timer) = (cb.clone(), last.clone(), timer.clone());
            move || {
                timer.set(None);
                last.set(now_ms());
                cb();
            }
        };
        let wait = last.get() + IDEAS_CHANGED_GAP_MS - now_ms();
        if wait <= 0.0 {
            run();
        } else {
            timer.set(set_timeout_with_handle(run, Duration::from_millis(wait as u64)).ok());
        }
    });
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RunningExtraction {
    pub session_id: i64,
    /// "asking" | "verifying" | "retrying" | "saving".
    pub phase: String,
    /// RFC3339. Elapsed time is derived from this so the display keeps counting.
    pub started_at: String,
    /// Which of the queued conversations this is, and how many there were.
    pub index: i64,
    pub total: i64,
    /// Characters of reply back so far, and how long since the last arrived.
    /// Only a streamed read reports these.
    #[serde(default)]
    pub received: f64,
    #[serde(default)]
    pub quiet_ms: Option<f64>,
}

/// What the model measured itself doing, summed over every pass.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct ExtractionCost {
    pub calls: i64,
    pub read_tokens: f64,
    pub read_ms: f64,
    pub wrote_tokens: f64,
    pub wrote_ms: f64,
    /// Tokens in and out as the provider billed them, where it said.
    pub usage_in: f64,
    pub usage_out: f64,
    /// US dollars — only providers that report a price fill this in.
    pub cost_usd: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct LastExtraction {
    pub session_id: i64,
    pub ideas: i64,
    pub dropped: i64,
    pub drop_rate: f64,
    pub seconds: f64,
    pub retried: bool,
    pub cost: ExtractionCost,
    /// Definitions the read found.
    #[serde(default)]
    pub definitions: Option<i64>,
    pub read_per_second: Option<f64>,
    pub wrote_per_second: Option<f64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ExtractionProgress {
    pub running: Option<RunningExtraction>,
    pub last: Option<LastExtraction>,
    pub pending: i64,
    /// A stop was asked for and has not happened yet. Reading stops between
    /// conversations, never inside one, so there is a wait worth explaining.
    #[serde(default)]
    pub stopping: bool,
}

pub async fn extraction_progress() -> R<ExtractionProgress> {
    call("extraction_progress").await
}

/// Start extraction now. Resolves false if a run is already in flight.
pub async fn extract_now(folder: Option<i64>) -> R<bool> {
    invoke("extract_now", json!({ "folder": folder })).await
}

pub const EXTRACTION_PROGRESS: &str = "extraction:progress";

/// Whether two snapshots say the same thing to a screen that only shows what a
/// read is doing — not how many characters have come back since.
///
/// A read in flight re-emits twice a second so a hung one can be told from a
/// working one. Screens that show the byte count take every snapshot; the rest
/// pass their updates through this and stay still.
pub fn same_progress_shape(a: Option<&ExtractionProgress>, b: Option<&ExtractionProgress>) -> bool {
    let (a, b) = match (a, b) {
        (None, None) => return true,
        (Some(a), Some(b)) => (a, b),
        _ => return false,
    };
    if a.pending != b.pending || a.stopping != b.stopping {
        return false;
    }
    let last = |p: &ExtractionProgress| {
        p.last.as_ref().map(|l| (l.session_id, l.seconds, l.error.clone(), l.ideas))
    };
    if last(a) != last(b) {
        return false;
    }
    match (&a.running, &b.running) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.session_id == y.session_id
                && x.phase == y.phase
                && x.started_at == y.started_at
                && x.index == y.index
                && x.total == y.total
        }
        _ => false,
    }
}

/// Set a progress signal, ignoring snapshots `same_progress_shape` calls
/// unchanged. The screen may have closed since the event was sent.
pub fn keep_progress(sig: RwSignal<Option<ExtractionProgress>>, p: ExtractionProgress) {
    let Some(same) = sig.try_with_untracked(|prev| same_progress_shape(prev.as_ref(), Some(&p)))
    else {
        return;
    };
    if !same {
        let _ = sig.try_set(Some(p));
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct SourceView {
    pub session_id: i64,
    pub started_at: String,
    pub before: String,
    pub highlight: String,
    pub after: String,
    /// The note the quote was read from, when it was read from one: the sheet
    /// offers to open it.
    #[serde(default)]
    pub note_id: Option<i64>,
}

/// The archived conversation, split around one quote. The split happens in
/// the backend, whose offsets are UTF-8 byte positions.
pub async fn source_view(evidence_id: i64) -> R<SourceView> {
    invoke("source_view", json!({ "evidenceId": evidence_id })).await
}

/// Throw away one conversation's ideas and read it again.
pub async fn reextract_session(session_id: i64) -> R<serde_json::Value> {
    invoke("reextract_session", json!({ "sessionId": session_id })).await
}

/// The conversations waiting to be read, in the order they will be.
pub async fn pending_sessions() -> R<Vec<SessionSummary>> {
    call("pending_sessions").await
}

/// Conversations put aside before they were read, so they are not lost.
pub async fn archived_sessions() -> R<Vec<SessionSummary>> {
    call("archived_sessions").await
}

/// An idea a re-read left without evidence. Kept, not shown as a live idea.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ArchivedIdea {
    pub id: i64,
    pub title: String,
    pub claim: String,
    pub tag: String,
}

pub async fn archived_ideas() -> R<Vec<ArchivedIdea>> {
    call("archived_ideas").await
}

/// Ask a running digest to stop after the conversation it is on.
pub async fn stop_digest() -> R<()> {
    call("stop_digest").await
}

/// Settle a contradiction, with what makes both stand if it was said. Kept on
/// record rather than deleted, or the pair would simply be drawn again.
pub async fn resolve_relation(relation_id: i64, note: Option<&str>) -> R<()> {
    invoke("resolve_relation", json!({ "relationId": relation_id, "note": note })).await
}

/// Why two ideas cannot both stand. The recorded reason when there is one;
/// otherwise the model is asked once and its answer kept on the link.
pub async fn explain_contradiction(relation_id: i64) -> R<String> {
    invoke("explain_contradiction", json!({ "relationId": relation_id })).await
}

/// The same explanation asked again, a little more fully.
pub async fn deepen_contradiction(relation_id: i64) -> R<String> {
    invoke("deepen_contradiction", json!({ "relationId": relation_id })).await
}

/// Take a settled contradiction back, so it can be settled differently.
pub async fn unresolve_relation(relation_id: i64) -> R<()> {
    invoke("unresolve_relation", json!({ "relationId": relation_id })).await
}

/// Add to a claim instead of rewriting it, and settle the contradiction that
/// prompted it.
pub async fn amend_idea(idea_id: i64, text: &str, relation_id: Option<i64>) -> R<()> {
    invoke("amend_idea", json!({ "ideaId": idea_id, "text": text, "relationId": relation_id })).await
}

/// Reword an idea by hand. Kept as a revision, so it can be reverted.
pub async fn edit_idea(idea_id: i64, claim: &str) -> R<()> {
    invoke("edit_idea", json!({ "ideaId": idea_id, "claim": claim })).await
}

/// Remove one recorded idea and everything supporting it.
pub async fn delete_idea(idea_id: i64) -> R<()> {
    invoke("delete_idea", json!({ "ideaId": idea_id })).await
}

// ── the hierarchy: main ideas and what sparked them ─────────────────────────

/// A main idea the model proposed from some ideas. Only a proposal: nothing is
/// stored until the person accepts it with `create_main_idea`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct MainProposal {
    pub title: String,
    pub claim: String,
    /// The ideas it would gather.
    pub child_ids: Vec<i64>,
    /// Why the model thinks they belong together.
    pub why: String,
}

/// Make a main idea out of the ideas that sparked it. `made_by` is "person"
/// for one the person wrote, "model" for a proposal they accepted. `folder` is
/// where it is filed.
pub async fn create_main_idea(
    title: &str,
    claim: &str,
    child_ids: &[i64],
    folder: i64,
    made_by: &str,
) -> R<i64> {
    invoke(
        "create_main_idea",
        json!({
            "title": title,
            "claim": claim,
            "childIds": child_ids,
            "folder": folder,
            "madeBy": made_by,
        }),
    )
    .await
}

/// Put `child_id` under the main idea `parent_id`. A self-link or a cycle comes
/// back as an error to show as it stands.
pub async fn link_ideas(parent_id: i64, child_id: i64) -> R<()> {
    invoke("link_ideas", json!({ "parentId": parent_id, "childId": child_id })).await
}

/// Take `child_id` out from under the main idea `parent_id`. Neither is deleted.
pub async fn unlink_ideas(parent_id: i64, child_id: i64) -> R<()> {
    invoke("unlink_ideas", json!({ "parentId": parent_id, "childId": child_id })).await
}

/// Ask the model which of these ideas point at something larger. `among` is
/// `None` for the folder's ideas that sit under nothing yet. Slow: the model
/// reads them all.
pub async fn suggest_main_ideas(
    folder: Option<i64>,
    hint: Option<&str>,
    among: Option<&[i64]>,
) -> R<Vec<MainProposal>> {
    invoke("suggest_main_ideas", json!({ "folder": folder, "hint": hint, "among": among })).await
}

/// Rate every idea that has no rating yet, and say how many were rated. Slow.
pub async fn rate_ideas(folder: Option<i64>) -> R<usize> {
    invoke("rate_ideas", json!({ "folder": folder })).await
}

/// Rate one idea again.
pub async fn rate_idea(idea_id: i64) -> R<()> {
    invoke("rate_idea", json!({ "ideaId": idea_id })).await
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct BookWritten {
    pub path: String,
    pub ideas: i64,
    pub chapters: i64,
    /// Set when the book came out missing something worth mentioning.
    pub note: Option<String>,
}

/// Set this folder's ideas as a book and write it to `path`. `format` is
/// "pdf" or "markdown".
pub async fn export_book(folder: Option<i64>, path: &str, format: &str) -> R<BookWritten> {
    invoke("export_book", json!({ "folder": folder, "path": path, "format": format })).await
}

/// One second of what came back over the wire. Characters, not tokens.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct WireSecond {
    pub at: f64,
    pub bytes: f64,
    pub content: f64,
    pub reasoning: f64,
    pub pings: f64,
}

/// The model request in flight, or the last one. Times are epoch ms.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct WireRequest {
    pub model: String,
    pub streamed: bool,
    pub prompt_chars: f64,
    pub started_ms: f64,
    pub first_byte_ms: Option<f64>,
    pub first_token_ms: Option<f64>,
    pub last_token_ms: Option<f64>,
    pub bytes: f64,
    pub content: f64,
    pub reasoning: f64,
    pub pings: f64,
    pub outcome: Option<String>,
    pub ended_ms: Option<f64>,
    /// The end of what it has written so far — answer and reasoning, apart.
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub thinking: String,
    /// Reasoning is on because this model refuses to answer with it off.
    #[serde(default)]
    pub reasoning_forced: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct WireEvent {
    pub at_ms: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct WireLog {
    pub now_ms: f64,
    pub seconds: Vec<WireSecond>,
    pub events: Vec<WireEvent>,
    pub request: Option<WireRequest>,
}

/// What has come back from the model lately, for the debug log.
pub async fn wire_log() -> R<WireLog> {
    call("wire_log").await
}

/// A conversation that could not be read, and why.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Stalled {
    pub session_id: i64,
    pub title: String,
    pub error: String,
    pub state: String,
    /// How long until it is tried again, when a backoff is running.
    pub retry_in_minutes: Option<f64>,
    pub attempts: i64,
}

/// Why nothing is happening, when nothing appears to be happening.
pub async fn extraction_trouble() -> R<Vec<Stalled>> {
    call("extraction_trouble").await
}

/// How a read in flight is going, in a few words. Elapsed time alone cannot
/// tell a working read from a hung one; what has come back can.
pub fn pace(r: &RunningExtraction) -> Option<String> {
    if r.received == 0.0 {
        return None;
    }
    let back = if r.received < 1000.0 {
        format!("{} back", r.received)
    } else {
        format!("{:.1}k back", r.received / 1000.0)
    };
    // Several seconds of nothing after something is worth naming.
    match r.quiet_ms {
        Some(q) if q > 4000.0 => Some(format!("{back}, quiet {}s", (q / 1000.0).round())),
        _ => Some(back),
    }
}
