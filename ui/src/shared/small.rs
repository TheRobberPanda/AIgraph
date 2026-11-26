//! The frontend halves of small features: thin command wrappers and the
//! per-person conveniences kept in browser storage. One file because each is a
//! handful of lines; the TypeScript had a file apiece (`sessions.ts`,
//! `trash.ts`, `definitions.ts`, `dictation.ts`, `railView.ts`, `recent.ts`,
//! `making.ts`, `waiting.ts`).

use std::cell::RefCell;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::local::{now_iso, store, stored, Bus};
use crate::tauri::{call, invoke, listen, Unlisten};

type R<T> = Result<T, String>;

// ── sessions ────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct StoredTurn {
    pub id: i64,
    pub ord: i64,
    /// "user" or "assistant".
    pub role: String,
    pub text: String,
    pub start_byte: usize,
    pub end_byte: usize,
}

pub async fn session_turns(session_id: i64) -> R<Vec<StoredTurn>> {
    invoke("session_turns", json!({ "sessionId": session_id })).await
}

// ── trash ───────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct TrashedItem {
    pub id: i64,
    /// "session" | "idea" | "make_output" | "message" | "definition". A
    /// "message" can be read and deleted for good, but not restored.
    pub kind: String,
    pub label: String,
    /// What was in it — turns and ideas for a conversation, nothing for the rest.
    pub detail: String,
    pub deleted_at: String,
}

/// What is sitting in the trash, newest first.
pub async fn list_trash() -> R<Vec<TrashedItem>> {
    call("list_trash").await
}

/// Put a binned thing back where it was.
pub async fn restore_trashed(trash_id: i64) -> R<()> {
    invoke("restore_trash_item", json!({ "trashId": trash_id })).await
}

/// Drop a bin entry and its snapshot. The one delete that cannot be undone.
pub async fn purge_trashed(trash_id: i64) -> R<()> {
    invoke("purge_trash_item", json!({ "trashId": trash_id })).await
}

pub async fn empty_trash() -> R<()> {
    call("empty_trash").await
}

// ── definitions ─────────────────────────────────────────────────────────────

/// Something the person said a word means, found when a conversation is read.
/// Their meaning, not a dictionary's, with the exact words it was said in.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize)]
pub struct Definition {
    pub id: i64,
    pub term: String,
    pub definition: String,
    pub quote: String,
    pub session_id: i64,
    pub started_at: String,
    pub session_title: String,
    /// "said" for a meaning found in a conversation, "coined" for a term the
    /// model proposed from the writer's notes and the writer kept. A coined
    /// one has no conversation behind it.
    #[serde(default)]
    pub origin: String,
    /// The notes a coined term was drawn from; empty for one that was said.
    #[serde(default)]
    pub note_ids: Vec<i64>,
}

impl Definition {
    /// Coined from the writer's notes rather than said in a conversation.
    pub fn is_coined(&self) -> bool {
        self.origin == "coined"
    }
}

/// Definitions in one folder, or every folder when `None`.
pub async fn list_definitions(folder: Option<i64>) -> R<Vec<Definition>> {
    invoke("definitions", json!({ "folder": folder })).await
}

/// Definitions set aside, from every folder.
pub async fn archived_definitions() -> R<Vec<Definition>> {
    call("archived_definitions").await
}

pub async fn set_definition_archived(definition_id: i64, archived: bool) -> R<()> {
    invoke("set_definition_archived", json!({ "definitionId": definition_id, "archived": archived }))
        .await
}

/// Move one to the trash bin.
pub async fn remove_definition(definition_id: i64) -> R<()> {
    invoke("remove_definition", json!({ "definitionId": definition_id })).await
}

/// Reword a term or what it means. Kept as written through a re-read.
pub async fn edit_definition(definition_id: i64, term: &str, definition: &str) -> R<()> {
    invoke(
        "edit_definition",
        json!({ "definitionId": definition_id, "term": term, "definition": definition }),
    )
    .await
}

// ── dictation ───────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct SpeechModelStatus {
    pub installed: bool,
    pub download_mb: f64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct DownloadProgress {
    pub what: String,
    pub received: f64,
    pub total: f64,
}

pub async fn speech_model_status() -> R<SpeechModelStatus> {
    call("speech_model_status").await
}

pub async fn download_speech_model() -> R<()> {
    call("download_speech_model").await
}

pub async fn start_dictation() -> R<()> {
    call("start_dictation").await
}

pub async fn stop_dictation() -> R<()> {
    call("stop_dictation").await
}

/// Subscribe to dictation events. Phrases arrive whole, on silence boundaries,
/// rather than word by word. Dropping the result unsubscribes from all three.
pub async fn on_dictation(
    phrase: impl FnMut(String) + 'static,
    speaking: impl FnMut(bool) + 'static,
    error: impl FnMut(String) + 'static,
) -> R<Vec<Unlisten>> {
    Ok(vec![
        listen("dictation:phrase", phrase).await?,
        listen("dictation:speaking", speaking).await?,
        listen("dictation:error", error).await?,
    ])
}

pub const SPEECH_DOWNLOAD: &str = "speech:download";

// ── how the rail draws a category ───────────────────────────────────────────

const RAIL_CAT_KEY: &str = "rail.categoriesInRows";

thread_local! {
    pub static RAIL_CAT_CHANGED: Bus<()> = const { Bus::new() };
    pub static RECENT_CHANGED: Bus<()> = const { Bus::new() };
    pub static MAKING_CHANGED: Bus<Option<Making>> = const { Bus::new() };
    static MAKING: RefCell<Option<Making>> = const { RefCell::new(None) };
    static MAKE_OPEN_REQUEST: RefCell<Option<i64>> = const { RefCell::new(None) };
}

/// Whether a row says its category as a word, or only as a dot.
pub fn categories_in_rows() -> bool {
    stored(RAIL_CAT_KEY).as_deref() == Some("1")
}

pub fn set_categories_in_rows(on: bool) {
    store(RAIL_CAT_KEY, if on { "1" } else { "0" });
    RAIL_CAT_CHANGED.with(|b| b.emit(()));
}

// ── recently opened conversations ───────────────────────────────────────────

const RECENT_KEY: &str = "rail.recentlyRead";
/// How many are kept on disk. The rail shows fewer, per the setting.
pub const RECENT_KEEP: usize = 50;
/// Shown when the setting says nothing.
pub const RECENT_LIMIT: usize = 8;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecentEntry {
    pub id: i64,
    /// ISO time it was last opened; empty on entries from the old list.
    #[serde(default)]
    pub at: String,
}

/// The last conversations opened, newest first.
pub fn recently_read() -> Vec<RecentEntry> {
    let raw = stored(RECENT_KEY).unwrap_or_else(|| "[]".into());
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str(&raw) else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|x| match x {
            // The old shape was a bare list of ids, with no time kept.
            serde_json::Value::Number(n) => {
                n.as_i64().map(|id| RecentEntry { id, at: String::new() })
            }
            serde_json::Value::Object(o) => Some(RecentEntry {
                id: o.get("id")?.as_i64()?,
                at: o.get("at").and_then(|a| a.as_str()).unwrap_or("").to_string(),
            }),
            _ => None,
        })
        .collect()
}

/// Remember that a conversation was just opened, at the top of the list.
pub fn mark_read(id: i64) {
    let mut list = vec![RecentEntry { id, at: now_iso() }];
    list.extend(recently_read().into_iter().filter(|x| x.id != id));
    list.truncate(RECENT_KEEP);
    if let Ok(s) = serde_json::to_string(&list) {
        store(RECENT_KEY, &s);
    }
    RECENT_CHANGED.with(|b| b.emit(()));
}

// ── what the Outputs place is making right now ───────────────────────────────────

/// One line about a long make that follows the person around the app:
/// working, finished with a way to the result, or failed with the reason.
#[derive(Clone, Debug, PartialEq)]
pub struct Making {
    /// What was asked for — the preset's name, or the first words of the ask.
    pub name: String,
    /// "working" | "done" | "failed".
    pub status: &'static str,
    /// The finished output, when there is one to open.
    pub output_id: Option<i64>,
    pub error: Option<String>,
}

pub fn get_making() -> Option<Making> {
    MAKING.with(|m| m.borrow().clone())
}

pub fn set_making(m: Option<Making>) {
    MAKING.with(|c| *c.borrow_mut() = m.clone());
    MAKING_CHANGED.with(|b| b.emit(m));
}

/// Clear the notice once the person has seen it.
pub fn clear_making() {
    set_making(None);
}

/// Ask the Outputs place to open one output. It may not even be mounted when the
/// notice is pressed, so the request waits until it is.
pub fn request_open_make_output(id: i64) {
    MAKE_OPEN_REQUEST.with(|r| *r.borrow_mut() = Some(id));
    MAKING_CHANGED.with(|b| b.emit(get_making()));
}

pub fn take_make_open_request() -> Option<i64> {
    MAKE_OPEN_REQUEST.with(|r| r.borrow_mut().take())
}

// ── something to read while a model thinks ──────────────────────────────────
//
// These appear during *your* thinking, which is sometimes grief or a
// diagnosis. So nothing here comments on what you said, jokes about thinking
// hard, or implies the machine is impressed. They describe the machine.

const THINKING: [&str; 8] = [
    "warming up the silicon",
    "consulting the weights",
    "arranging tokens in a line",
    "shuffling probabilities",
    "the GPU is doing its best",
    "assembling a sentence",
    "picking words out of a hat",
    "loading opinions",
];

const DIGESTING: [&str; 6] = [
    "reading it back",
    "sifting for ideas",
    "underlining the good bits",
    "checking the quotes are real",
    "filing things away",
    "comparing with what you said before",
];

/// Nothing back for this long and the waiting words step aside for bare dots.
pub const QUIET_MS: f64 = 4_000.0;
/// Nothing back for this long and the wait is called off.
pub const STALL_MS: f64 = 120_000.0;
/// The same, for a local model that has not said a single word yet: loading
/// weights off a cold disk can take minutes, but no bound at all left a
/// failed server looking like a locked-up app.
pub const LOADING_STALL_MS: f64 = 600_000.0;

pub fn thinking_message(tick: usize) -> &'static str {
    THINKING[tick % THINKING.len()]
}

pub fn digesting_message(tick: usize) -> &'static str {
    DIGESTING[tick % DIGESTING.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_definition_from_before_coined_terms_was_said_in_a_conversation() {
        let sent = r#"{"id":1,"term":"Discipline","definition":"d","quote":"q","session_id":9,
            "started_at":"","session_title":""}"#;
        let old: Definition = serde_json::from_str(sent).unwrap();
        assert!(!old.is_coined());
        assert!(old.note_ids.is_empty());
        let coined = r#"{"id":2,"term":"Slack","definition":"d","quote":"","session_id":0,
            "started_at":"","session_title":"","origin":"coined","note_ids":[4,7]}"#;
        let new: Definition = serde_json::from_str(coined).unwrap();
        assert!(new.is_coined());
        assert_eq!(new.note_ids, vec![4, 7]);
    }
}
