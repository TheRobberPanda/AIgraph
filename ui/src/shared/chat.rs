//! The conversation being had, the providers that can answer it, and the
//! conversations already filed.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::local::Bus;
use crate::shared::categories::forget_category;
use crate::shared::forks::Variant;
use crate::tauri::{call, invoke, listen};

type R<T> = Result<T, String>;

/// A provider kind: "ollama" | "lmstudio" | "embedded" | "anthropic" |
/// "claudecli" | "codex" | "geminicli" | "openrouter".
pub type LocalKind = String;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// "user" or "assistant".
    pub role: String,
    pub content: String,
    /// How long the reply took, on replies written in this window.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<ReplyTiming>,
    /// Written with no model to answer it, and waiting for one. Only on screen
    /// (and in local storage) — the backend has not seen it yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queued: bool,
    /// Every answer this turn has had, and which is on screen — see
    /// `shared::forks`. The slot at `variant` is stale: the turn holds that one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variants: Option<Vec<Variant>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<usize>,
}

impl Turn {
    pub fn new(role: &str, content: impl Into<String>) -> Self {
        Self { role: role.to_string(), content: content.into(), ..Default::default() }
    }
}

/// Where the time went for one reply — see `ReplyTiming` in commands.rs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReplyTiming {
    pub recall_ms: Option<f64>,
    pub recall_titles: f64,
    pub recall_considered: f64,
    pub recall_ranked: bool,
    pub system_chars: f64,
    pub first_token_ms: Option<f64>,
    pub first_content_ms: Option<f64>,
    pub total_ms: f64,
    pub reply_chars: f64,
}

fn secs(ms: f64) -> String {
    if ms < 1000.0 {
        format!("{ms} ms")
    } else {
        format!("{:.1} s", ms / 1000.0)
    }
}

/// One line for under a reply.
pub fn timing_line(t: &ReplyTiming) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(recall) = t.recall_ms {
        let of = if t.recall_considered > t.recall_titles {
            format!(" of {}", t.recall_considered)
        } else {
            String::new()
        };
        let how = if t.recall_ranked { ", by relevance" } else { "" };
        parts.push(format!("recall {} ({}{of} titles{how})", secs(recall), t.recall_titles));
    } else if t.recall_titles > 0.0 {
        parts.push(format!("{} recall titles", t.recall_titles));
    }
    // Roughly four characters a token — near enough to see what a prompt costs.
    parts.push(format!("prompt ~{} tok", (t.system_chars / 4.0).round()));
    if let Some(first) = t.first_token_ms {
        parts.push(format!("first token {}", secs(first)));
        if let Some(content) = t.first_content_ms {
            if content > first {
                parts.push(format!("thinking {}", secs(content - first)));
            }
        }
    }
    let writing_from =
        t.recall_ms.unwrap_or(0.0) + t.first_content_ms.or(t.first_token_ms).unwrap_or(0.0);
    let writing = (t.total_ms - writing_from).max(0.0);
    if t.first_content_ms.is_some() {
        let rate = if writing > 0.0 {
            format!(" · ~{} tok/s", (t.reply_chars / 4.0 / (writing / 1000.0)).round())
        } else {
            String::new()
        };
        parts.push(format!("writing {}{rate}", secs(writing)));
    }
    parts.push(format!("total {}", secs(t.total_ms)));
    parts.join(" · ")
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ModelInfo {
    pub id: String,
    /// None when the server doesn't report load state (Ollama, remote APIs).
    pub loaded: Option<bool>,
    /// "chat" | "embedding".
    pub kind: String,
    /// What the server says about the weights. Each server fills a different part.
    #[serde(default)]
    pub details: Option<ModelDetails>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ModelDetails {
    /// Bytes on disk.
    pub size: Option<f64>,
    /// "8B", "70.6B".
    pub params: Option<String>,
    /// "Q4_K_M", "4bit".
    pub quant: Option<String>,
    /// Longest context the weights support, in tokens.
    pub context: Option<f64>,
    pub family: Option<String>,
    /// "gguf", "mlx".
    pub format: Option<String>,
    #[serde(default)]
    pub vision: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Detected {
    pub kind: LocalKind,
    pub host: String,
    pub models: Vec<ModelInfo>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Selected {
    pub kind: LocalKind,
    pub label: String,
    pub model: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Startup {
    pub servers: Vec<Detected>,
    pub selected: Option<Selected>,
}

/// Which local servers answer right now, without picking one.
pub async fn detect_local() -> R<Vec<Detected>> {
    call("detect_local").await
}

/// Probe for local model servers; auto-selects when there's no real choice.
pub async fn startup() -> R<Startup> {
    call("startup").await
}

pub async fn select_provider(kind: &str, host: &str, model: &str) -> R<Selected> {
    invoke("select_provider", json!({ "kind": kind, "host": host, "model": model })).await
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct SentReply {
    pub reply: String,
    pub timing: ReplyTiming,
    /// The model would not answer with reasoning off, so the backend switched
    /// the setting on and asked again.
    #[serde(default)]
    pub reasoning_on: bool,
    /// A working name for the live conversation, if just settled.
    #[serde(default)]
    pub title: Option<String>,
}

/// A working name the backend settled for the live conversation.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct SessionAnnotation {
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Deserialize)]
struct Token {
    text: String,
}

/// Send a message and stream the reply.
///
/// `note_id` is the note open in the editor. The backend takes it as the
/// conversation's home, which it is filed under, if this is the first message
/// and ignores it otherwise.
///
/// Reasoning models emit their scratchpad on a separate channel. It's surfaced
/// so the screen isn't frozen while the model thinks, but it is never part of
/// the reply and never reaches the archived transcript.
pub async fn send_message(
    text: &str,
    note_id: Option<i64>,
    mut on_content: impl FnMut(String) + 'static,
    mut on_reasoning: impl FnMut(String) + 'static,
) -> R<SentReply> {
    // Held until the reply is in: leaking these would cross-wire the next
    // message's tokens into this turn.
    let _content = listen("chat:token", move |t: Token| on_content(t.text)).await?;
    let _reasoning = listen("chat:reasoning", move |t: Token| on_reasoning(t.text)).await?;
    invoke("send_message", json!({ "text": text, "noteId": note_id })).await
}

pub const REASONING_REFUSED: &str = "This model will not answer with reasoning switched off.";

/// Whether a failure is the model refusing to answer with reasoning off —
/// "Reasoning is mandatory for this endpoint and cannot be disabled." The fix
/// is one setting, so the error offers it.
pub fn wants_reasoning(error: &str) -> bool {
    let e = error.to_lowercase();
    e.contains("reasoning")
        && ["mandatory", "cannot be disabled", "must be enabled", "is required", "required for this"]
            .iter()
            .any(|p| e.contains(p))
}

/// Keep what is typed and not yet sent, on disk.
pub async fn save_draft(text: &str) -> R<()> {
    invoke("save_draft", json!({ "text": text })).await
}

pub async fn load_draft() -> R<String> {
    call("load_draft").await
}

/// A conversation the last run left unfiled and this launch filed, if any.
pub async fn recovered_session() -> R<Option<i64>> {
    call("recovered_session").await
}

/// Where every conversation is kept, when the last run closed unexpectedly.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct StartupCrash {
    pub folder: String,
}

/// The last run closed without shutting down, once, or `None` if it did not.
pub async fn startup_crash() -> R<Option<StartupCrash>> {
    call("startup_crash").await
}

/// Remove one turn from the conversation still being had.
pub async fn delete_turn(index: usize) -> R<()> {
    invoke("delete_turn", json!({ "index": index })).await
}

/// Rewind to before a turn, dropping it and everything said after it.
pub async fn rewind_conversation(index: usize) -> R<()> {
    invoke("rewind_conversation", json!({ "index": index })).await
}

/// Answer one unanswered message, keeping everything said after it.
pub async fn answer_turn(index: usize, text: &str) -> R<SentReply> {
    invoke("answer_turn", json!({ "index": index, "text": text })).await
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Archived {
    pub session_id: i64,
    /// "done" | "idle" | "app_closing".
    pub reason: String,
    pub turn_count: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct SessionSummary {
    pub id: i64,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub md_path: Option<String>,
    pub model: String,
    pub extract_state: String,
    pub turn_count: i64,
    pub idea_count: i64,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub opening: String,
    #[serde(default)]
    pub title: String,
    /// The conversation's category, set while it was had and re-told by the
    /// digest. One word.
    #[serde(default)]
    pub category: String,
    /// The read's retrieval labels — at most two words each.
    #[serde(default)]
    pub subtags: Vec<String>,
    /// The conversation's identity, given once and never changed.
    #[serde(default)]
    pub uid: String,
    #[serde(default)]
    pub archived: bool,
    pub folder_id: i64,
    /// When the conversation was last picked back up in the chat.
    #[serde(default)]
    pub last_opened_at: Option<String>,
    /// Waiting to be read again. It keeps its ideas and its read state.
    #[serde(default)]
    pub reread_queued: bool,
    /// Turns the last read covered; fewer than `turn_count` once continued.
    #[serde(default)]
    pub digested_turns: i64,
    /// Characters said across every turn.
    #[serde(default)]
    pub text_chars: f64,
    /// What the conversation was used for: a subset of "ask", "edit", "chat".
    /// Kept by the backend and not drawn anywhere.
    #[serde(default)]
    pub modes: Vec<String>,
    /// `"chat"` for a conversation (empty until the backend sends it), `"note"`
    /// for the hidden source session of a note: a log of what was mapped of it,
    /// named by the note. Only the lists that name where an idea came from get
    /// one (`list_all_sessions`, `pending_sessions`).
    #[serde(default)]
    pub kind: String,
    /// The note a `"note"` session is the log of.
    #[serde(default)]
    pub note_id: Option<i64>,
}

impl SessionSummary {
    /// Whether this is a note's source session rather than a conversation.
    pub fn is_note_log(&self) -> bool {
        self.kind == "note"
    }
}

/// Archive the current session and clear the stream. `None` if nothing was
/// said. `reason` is "done", "idle" or "app_closing". Filing makes the
/// conversation's page; `keep_page` (Make note) lists it in the rail, and
/// without it the conversation is listed instead.
pub async fn end_session(reason: &str, keep_page: bool) -> R<Option<Archived>> {
    invoke("end_session", json!({ "reason": reason, "keepPage": keep_page })).await
}

/// Tell the backend the conversation being had used a mode of the chat other
/// than plain Chat: `"ask"` (a message sent with the open note) or `"edit"` (an
/// instruction for the open note, which is not a turn). It is kept with the
/// conversation when it is filed.
pub async fn record_chat_mode(mode: &str) -> R<()> {
    invoke("record_chat_mode", json!({ "mode": mode })).await
}

/// Conversations in one folder, or every folder when `None`. Never a note's
/// source session: that is the log of what was mapped, not a conversation.
pub async fn list_sessions(folder: Option<i64>) -> R<Vec<SessionSummary>> {
    invoke("list_sessions", json!({ "folder": folder })).await
}

/// The conversations and the notes' source sessions, for the places that name
/// where an idea came from (the Ideas panel): a note's is titled by the note.
pub async fn list_all_sessions(folder: Option<i64>) -> R<Vec<SessionSummary>> {
    invoke("list_sessions", json!({ "folder": folder, "kinds": "all" })).await
}

/// The notes' source sessions alone: what is waiting to be read, or has been.
pub async fn list_note_sessions(folder: Option<i64>) -> R<Vec<SessionSummary>> {
    invoke("list_sessions", json!({ "folder": folder, "kinds": "note" })).await
}

thread_local! {
    /// Tells every open list that a conversation changed, whoever changed it —
    /// the rail, the graph, the helper, the trash.
    pub static SESSIONS_CHANGED: Bus<()> = const { Bus::new() };
}

fn sessions_changed<T>(r: R<T>) -> R<T> {
    if r.is_ok() {
        SESSIONS_CHANGED.with(|b| b.emit(()));
    }
    r
}

pub async fn rename_session(session_id: i64, title: &str) -> R<()> {
    sessions_changed(
        invoke("rename_session", json!({ "sessionId": session_id, "title": title })).await,
    )
}

pub async fn set_session_archived(session_id: i64, archived: bool) -> R<()> {
    sessions_changed(
        invoke("set_session_archived", json!({ "sessionId": session_id, "archived": archived }))
            .await,
    )
}

/// Give a conversation its category by hand. Empty clears it.
pub async fn set_session_category(session_id: i64, category: &str) -> R<()> {
    sessions_changed(
        invoke("set_session_category", json!({ "sessionId": session_id, "category": category }))
            .await,
    )
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CategoryMeta {
    pub name: String,
    pub kind: String,
    pub hint: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct CategoryKinds {
    /// The kinds a category can sit under: (name, line).
    pub kinds: Vec<(String, String)>,
    /// The categories the person added.
    pub custom: Vec<CategoryMeta>,
    /// The defaults, with their fixed kind and line.
    pub defaults: Vec<CategoryMeta>,
    /// Defaults the person hid.
    pub hidden: Vec<String>,
    /// How many conversations wear each category.
    pub usage: Vec<(String, i64)>,
}

pub async fn category_kinds() -> R<CategoryKinds> {
    call("category_kinds").await
}

/// Rename a category the person added, on every conversation wearing it.
pub async fn rename_category(from: &str, to: &str) -> R<i64> {
    sessions_changed(invoke("rename_category", json!({ "from": from, "to": to })).await)
}

/// Delete a category from every conversation; a default is hidden instead.
pub async fn delete_category(name: &str) -> R<i64> {
    sessions_changed(invoke("delete_category", json!({ "name": name })).await)
}

/// Bring every hidden default back.
pub async fn reset_default_categories() -> R<()> {
    call("reset_default_categories").await
}

/// Say which kind a category the person added sits under, and what it holds.
pub async fn set_category_meta(name: &str, kind: &str, hint: &str) -> R<()> {
    invoke("set_category_meta", json!({ "name": name, "kind": kind, "hint": hint })).await
}

/// The model's read of a category about to be added.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct CategorySuggestion {
    pub kind: Option<String>,
    pub hint: Option<String>,
    /// Whether it is really a subject.
    pub topic: bool,
    /// An existing one it copies.
    pub close: Option<String>,
}

pub async fn suggest_category_meta(name: &str) -> R<CategorySuggestion> {
    invoke("suggest_category_meta", json!({ "name": name })).await
}

/// Remember that a conversation was picked back up.
pub async fn mark_session_opened(session_id: i64) -> R<()> {
    sessions_changed(invoke("mark_session_opened", json!({ "sessionId": session_id })).await)
}

pub async fn delete_session(session_id: i64) -> R<()> {
    sessions_changed::<()>(invoke("delete_session", json!({ "sessionId": session_id })).await)?;
    // The conversation leaves the store, so its category leaves the cache with
    // it. A restore is re-seeded from the bin snapshot.
    forget_category(session_id);
    Ok(())
}

/// Fires when a session is archived — including by idle timeout.
pub const SESSION_ARCHIVED: &str = "session:archived";
/// The live conversation's working title and subject, as it is being had.
pub const SESSION_ANNOTATION: &str = "session:annotation";

/// Pick an archived conversation back up as the live one. Anything currently
/// being said is filed first. Returns how many turns were loaded back in.
pub async fn continue_session(session_id: i64) -> R<i64> {
    invoke("continue_session", json!({ "sessionId": session_id })).await
}
