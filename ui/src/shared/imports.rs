//! Bringing conversations in from outside, and remembering each import as its
//! own batch. Was `import.ts` and `imports.ts`.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::local::{now_iso, now_ms, store, stored, Bus};
use crate::shared::chat::SessionSummary;
use crate::tauri::{call, invoke};

type R<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ImportedTurn {
    /// "user" or "assistant".
    pub role: String,
    pub text: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Import {
    pub turns: Vec<ImportedTurn>,
    pub labels: Vec<String>,
    /// "recognised" | "length_heuristic" | "unlabelled".
    pub basis: String,
}

pub async fn preview_import(text: &str) -> R<Import> {
    invoke("preview_import", json!({ "text": text })).await
}

pub async fn import_conversation(text: &str, swap_roles: bool, source: &str) -> R<i64> {
    invoke("import_conversation", json!({ "text": text, "swapRoles": swap_roles, "source": source }))
        .await
}

/// Learning mode: read a document as an output and turn it back into ideas.
/// The document is imported as a conversation and waits in the queue until
/// the reading is asked for. Returns the session id.
pub async fn learn_document(path: &str) -> R<i64> {
    invoke("learn_document", json!({ "path": path })).await
}

/// Whether a conversation is an import rather than something that was lived.
///
/// Imports carry their kind in the session's `model` label — `imported/…` for
/// pasted transcripts, Claude logs and Obsidian notes, `learned/…` for
/// documents read back. They read as documents, so the rail marks them.
pub fn is_import_conversation(model: &str) -> bool {
    model != "imported/nomodel" && (model.starts_with("imported") || model.starts_with("learned"))
}

pub fn is_no_model_conversation(model: &str) -> bool {
    model == "imported/nomodel"
}

/// At or under this many turns a conversation may be marked short…
const SHORT_TURNS: i64 = 3;
/// …if it also says no more than this: one long pasted message is not short.
const SHORT_CHARS: f64 = 600.0;

pub fn is_short(s: &SessionSummary) -> bool {
    s.turn_count <= SHORT_TURNS && s.text_chars <= SHORT_CHARS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_short_needs_both_brief_and_small() {
        let mut s = SessionSummary { turn_count: 2, text_chars: 200.0, ..Default::default() };
        assert!(is_short(&s));
        s.text_chars = 900.0;
        assert!(!is_short(&s));
    }
}

/// One markdown note in an Obsidian vault, as an import.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ObsidianNote {
    pub path: String,
    pub title: String,
    pub modified: String,
    pub chars: f64,
}

pub async fn list_obsidian_notes(path: &str) -> R<Vec<ObsidianNote>> {
    invoke("list_obsidian_notes", json!({ "path": path })).await
}

pub async fn import_obsidian_note(path: &str, source: &str) -> R<i64> {
    invoke("import_obsidian_note", json!({ "path": path, "source": source })).await
}

/// One conversation Claude has already had on this machine.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ClaudeImport {
    pub path: String,
    pub project: String,
    pub modified: String,
    pub turns: i64,
    pub first: String,
    pub title: Option<String>,
}

pub async fn list_claude_imports() -> R<Vec<ClaudeImport>> {
    call("list_claude_imports").await
}

pub async fn import_claude_conversation(path: &str, source: &str) -> R<i64> {
    invoke("import_claude_conversation", json!({ "path": path, "source": source })).await
}

// ── every import, remembered as its own batch ───────────────────────────────
//
// An export zip lands a hundred conversations in whatever folder was open,
// and the next thing wanted is usually to put them somewhere of their own. A
// batch per import is what lets one of them be moved on its own later. Kept
// in the webview's storage: it is a convenience about where things came from.

const KEY: &str = "aigraph.imports";
/// Enough to find an import from weeks ago, not a history of everything.
const KEPT: usize = 50;

thread_local! {
    pub static IMPORTS_CHANGED: Bus<()> = const { Bus::new() };
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportBatch {
    pub id: String,
    /// When it ran, ISO.
    pub at: String,
    /// "12 from ChatGPT, 3 from files".
    pub what: String,
    #[serde(rename = "sessionIds")]
    pub session_ids: Vec<i64>,
    /// The folder it was last moved into from here, if it was.
    #[serde(rename = "movedTo", default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<String>,
}

pub fn import_batches() -> Vec<ImportBatch> {
    stored(KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn write(mut list: Vec<ImportBatch>) {
    list.truncate(KEPT);
    if let Ok(s) = serde_json::to_string(&list) {
        store(KEY, &s);
    }
    IMPORTS_CHANGED.with(|b| b.emit(()));
}

/// Remember one import. Newest first. `None` if nothing came in.
pub fn remember_import(what: &str, session_ids: Vec<i64>) -> Option<ImportBatch> {
    if session_ids.is_empty() {
        return None;
    }
    let salt = (js_sys::Math::random() * 60_466_176.0) as u32; // 36^5
    let batch = ImportBatch {
        id: format!("{}-{salt:x}", now_ms() as u64),
        at: now_iso(),
        what: what.to_string(),
        session_ids,
        moved_to: None,
    };
    let mut list = vec![batch.clone()];
    list.extend(import_batches());
    write(list);
    Some(batch)
}

/// Record the folder a batch was moved into.
pub fn set_import_moved(id: &str, moved_to: &str) {
    let mut list = import_batches();
    for b in list.iter_mut().filter(|b| b.id == id) {
        b.moved_to = Some(moved_to.to_string());
    }
    write(list);
}

pub fn forget_import(id: &str) {
    write(import_batches().into_iter().filter(|b| b.id != id).collect());
}
