//! Tauri commands — the frontend's entire surface area.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::{Emitter, Manager, State};
use tokio::sync::Mutex;

use crate::chat::Conversation;
use crate::embed::Embedder;
use crate::llm::detect::{self, Detected, LocalKind};
use crate::llm::types::{ChatRequest, Message, Role};
use crate::llm::{ChatProvider, ChunkKind, IdeaExtractor};
use crate::reconcile;
use crate::session::{ActiveSession, EndReason};
use crate::settings::{ModelChoice, Settings};
use crate::store::{
    normalize_subtags, CategoryMeta, ConversationView, Diagnostics, Graph, IdeaView, MergeItem,
    PoolIdea, ReviewItem, SessionSummary, SourceView, Store, StoredIdea, StoredTurn,
};
use crate::stt::capture::{Dictation, Event as SttEvent};
use crate::stt::model::{DownloadProgress, Models};

/// The provider currently in use, if one has been chosen.
struct Active {
    provider: Arc<dyn ChatProvider>,
    kind: LocalKind,
    model: String,
}

/// The model that reads sessions afterwards. Independent of the chat model, and
/// always a separate object even when both point at the same server — extraction
/// must never share the chat's context.
struct Extractor {
    provider: Arc<dyn IdeaExtractor>,
    label: String,
    model: String,
}

pub struct AppState {
    conversation: Mutex<Option<Conversation>>,
    /// Notes the person attached to the chat, by id, in the order they chose.
    ///
    /// Ids only: the pages are read from the notebook again for every message
    /// (`read_chat_notes`), so an edit made since the last one is what the model
    /// sees. In memory, like the conversation they belong to, and cleared when
    /// that conversation is filed or another one is picked up.
    chat_notes: Mutex<Vec<i64>>,
    /// The modes of the chat (`ask`, `edit`) used in the conversation being had.
    ///
    /// Neither an Ask question nor an Edit instruction is a turn, so nothing in
    /// the conversation says they happened; the window tells us
    /// (`record_chat_mode`) and the set is kept with the conversation at filing
    /// (`session_modes`). Like `chat_notes` it is in memory, cleared when the
    /// conversation is filed or another is picked up, and seeded from the
    /// stored rows when a filed one is.
    chat_modes: Mutex<std::collections::BTreeSet<String>>,
    /// The conversation's home: the note open in the editor when its first
    /// message was sent, which it is filed under. Journalled with the
    /// conversation, so a crash does not forget it.
    chat_home: Mutex<Option<i64>>,
    /// The Make tab's conversation, kept apart from the thinking one above.
    ///
    /// Two reasons they are not the same object. The context is different — a
    /// folder's whole record rather than the last few turns — and nothing said
    /// here is ever archived or extracted, so letting it share the live
    /// session would put a request for a TikTok script into the map.
    compose: Mutex<Option<Composing>>,
    /// The Ask tab's conversation. Apart from `compose` for the same reason
    /// that one is apart from the chat: asking a question of one folder must
    /// not wipe out a document being made from another.
    ask: Mutex<Option<Composing>>,
    /// One revision thread per output, for the AI chat on the outputs page.
    ///
    /// Kept apart from `compose` — that one reads a folder; these read one
    /// document each. Seeded with the document itself on first use, so "make
    /// the second section shorter" has something to be about.
    output_threads: Mutex<std::collections::HashMap<i64, Vec<crate::llm::types::Message>>>,
    active: Mutex<Option<Active>>,
    session: Mutex<Option<ActiveSession>>,
    store: Mutex<Store>,
    progress: Mutex<ExtractionProgress>,
    models: Models,
    dictation: Mutex<Option<Dictation>>,
    /// Loaded on first use — the model is ~90MB and most of a session's work
    /// happens before anything needs embedding.
    embedder: Mutex<Option<Embedder>>,
    /// The local NLI judge, a second opinion on every merge. Loaded on first
    /// use — it is ~340MB and nothing needs it until a reconciliation runs.
    nli: Mutex<Option<crate::embed::nli::Nli>>,
    /// One sweep at a time.
    engine_busy: Mutex<bool>,
    // The phone never embeds; see `claim_vectors`.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    embed_cache_dir: PathBuf,
    extractor: Mutex<Option<Extractor>>,
    settings: Mutex<Settings>,
    /// Where the conversation being had now will be filed once it ends.
    ///
    /// Backend state rather than frontend, because a session can be archived
    /// by the idle timer or by the app closing, with no UI involved.
    current_folder: Mutex<i64>,
    /// The model the app runs itself, when that is the one in use.
    embedded: Mutex<crate::llm::embedded::Embedded>,
    data_dir: PathBuf,
    /// Held for the duration of a drain. Extraction is serialized deliberately:
    /// two sessions decoding at once on one local model is slower than doing
    /// them in turn, and would make the progress display meaningless.
    drain_lock: tokio::sync::Mutex<()>,
    /// Sessions that failed and when to try them again.
    ///
    /// A failure puts a session back to `pending`, and the queue is drained on a
    /// timer — so with no model reachable, the same session was re-read every
    /// minute forever. Each failure now doubles the wait.
    retry_after: Mutex<std::collections::HashMap<i64, (chrono::DateTime<chrono::Utc>, u32)>>,
    /// Where the plain-markdown copies go. The user owns these.
    md_dir: PathBuf,
    /// Position in the current drain: (which one, how many). Read by the
    /// progress display so "digesting" can say how far along it is.
    queue_progress: Mutex<(i64, i64)>,
    /// Set when someone asks a drain to stop. The read in flight is abandoned
    /// on the spot and its conversation goes back to waiting, unread.
    stop_drain: Mutex<bool>,
    /// The archived conversation being added to, if one was picked back up.
    /// Set by `continue_session` and cleared when the session ends.
    continuing: Mutex<Option<i64>>,
    /// Branches of the live conversation that are not on screen. The window
    /// owns the tree; this is its copy, so filing — by the idle timer too —
    /// can keep them for the digest.
    forks: Mutex<Vec<crate::journal::Fork>>,
    /// A conversation the last run left unfiled, filed at launch. Taken once
    /// by the window so it can offer to continue it.
    recovered: Mutex<Option<i64>>,
    /// The folder of readable conversation copies, when the last run closed
    /// without reaching its own shut-down. Taken once by the window, which
    /// says so unless the setting asks it not to.
    crash_notice: Mutex<Option<String>>,
    /// OpenRouter's model listing, with the time it was fetched. The pickers
    /// re-read it on every open, and 400+ models is a download worth skipping
    /// when it is less than a few minutes old.
    router_catalog: Mutex<Option<(std::time::Instant, Vec<OpenRouterModel>)>>,
}

impl AppState {
    pub fn new(
        db_path: &std::path::Path,
        md_dir: PathBuf,
    ) -> Result<Self, crate::store::StoreError> {
        let settings = Settings::load(db_path.parent().unwrap_or(std::path::Path::new(".")));
        let mut store = Store::open(db_path)?;
        if let Err(e) = store.repair_leaked_titles() {
            tracing::warn!(error = %e, "could not repair conversation titles");
        }
        // Notes nothing was put into are removed when the app closes; one that
        // was open when it was killed or crashed is caught here, before the
        // window can show it.
        match store.purge_empty_notes(Some(&crate::notes::mirror_dir(&md_dir))) {
            Ok(n) if n > 0 => tracing::info!(count = n, "removed empty notes left from last time"),
            Ok(_) => {}
            Err(e) => tracing::warn!(error = %e, "could not remove empty notes"),
        }
        Ok(Self {
            conversation: Mutex::new(None),
            chat_notes: Mutex::new(Vec::new()),
            chat_modes: Mutex::new(Default::default()),
            chat_home: Mutex::new(None),
            compose: Mutex::new(None),
            ask: Mutex::new(None),
            output_threads: Mutex::new(Default::default()),
            active: Mutex::new(None),
            session: Mutex::new(None),
            store: Mutex::new(store),
            progress: Mutex::new(ExtractionProgress::default()),
            models: Models::new(db_path.parent().unwrap_or(std::path::Path::new("."))),
            dictation: Mutex::new(None),
            embedder: Mutex::new(None),
            nli: Mutex::new(None),
            engine_busy: Mutex::new(false),
            extractor: Mutex::new(None),
            settings: Mutex::new(settings.clone()),
            data_dir: db_path.parent().unwrap_or(std::path::Path::new(".")).to_path_buf(),
            embed_cache_dir: md_dir
                .parent()
                .unwrap_or(std::path::Path::new("."))
                .join("embeddings"),
            // Where the app was last time: the folder scopes everything on
            // screen, and opening in Root instead read as the work vanishing.
            current_folder: Mutex::new(settings.current_folder),
            queue_progress: Mutex::new((0, 0)),
            stop_drain: Mutex::new(false),
            continuing: Mutex::new(None),
            forks: Mutex::new(Vec::new()),
            recovered: Mutex::new(None),
            crash_notice: Mutex::new(None),
            router_catalog: Mutex::new(None),
            embedded: Mutex::new(crate::llm::embedded::Embedded::new(
                db_path.parent().unwrap_or(std::path::Path::new(".")),
            )),
            drain_lock: tokio::sync::Mutex::new(()),
            retry_after: Mutex::new(Default::default()),
            md_dir,
        })
    }

    /// Clear `extracting` marks left by a crash, so those sessions are picked up
    /// again instead of being skipped forever.
    pub async fn requeue_interrupted(&self) -> Result<usize, String> {
        self.store.lock().await.reset_stale_extractions().map_err(|e| e.to_string())
    }

    /// Delete the notes nothing was put into (`Store::purge_empty_notes`), as the
    /// app closes. Waits at most `wait` for the store, and gives up silently when
    /// it cannot have it (something is mid-write): closing must never hang on a
    /// note nobody wrote, and the start-up pass catches what this one misses.
    pub async fn purge_empty_notes_on_exit(&self, wait: std::time::Duration) -> usize {
        let Ok(mut store) = tokio::time::timeout(wait, self.store.lock()).await else {
            return 0;
        };
        match store.purge_empty_notes(Some(&notes_dir(self))) {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!(error = %e, "could not remove empty notes on exit");
                0
            }
        }
    }

    /// Remember that the last run closed without shutting down, and where the
    /// readable copies live. Called at launch, before the window can ask.
    pub fn note_crash(&self, folder: String) {
        if let Ok(mut n) = self.crash_notice.try_lock() {
            *n = Some(folder);
        }
    }
}

/// What extraction is doing right now, and what it did last.
#[derive(Serialize, Clone, Default)]
pub struct ExtractionProgress {
    pub running: Option<RunningExtraction>,
    pub last: Option<LastExtraction>,
    pub pending: i64,
    /// A stop has been asked for and has not happened yet.
    ///
    /// Reading stops between conversations, never inside one — half a reading
    /// is minutes spent for nothing. So there can be a long wait between
    /// pressing Stop and anything changing, and without saying so the button
    /// looks broken: you press it, and it goes on saying the same thing.
    pub stopping: bool,
}

#[derive(Serialize, Clone)]
pub struct RunningExtraction {
    pub session_id: i64,
    pub phase: crate::extract::Phase,
    /// RFC3339. The UI derives elapsed time from this rather than being told,
    /// so the display keeps counting between events.
    pub started_at: String,
    /// Which of the queued conversations this is, and how many there were.
    /// A phase name says what is happening; these say how much is left.
    pub index: i64,
    pub total: i64,
    /// Characters of reply that have come back from the model so far, and how
    /// long it has been since the last of them arrived. Only a streamed read
    /// reports these; elsewhere they stay 0 and None, which the screen reads
    /// as "no word either way" rather than as "nothing is happening".
    pub received: u64,
    pub quiet_ms: Option<u64>,
}

/// A Make-tab conversation in progress.
pub struct Composing {
    /// Which folder's record is loaded, so switching folders reloads it.
    folder: Option<i64>,
    system: String,
    messages: Vec<crate::llm::types::Message>,
    packed: crate::compose::Packed,
}

#[derive(Serialize, Clone)]
pub struct LastExtraction {
    pub session_id: i64,
    pub ideas: usize,
    pub dropped: usize,
    /// Definitions the read found.
    pub definitions: usize,
    pub drop_rate: f32,
    pub seconds: i64,
    pub retried: bool,
    /// What the model measured itself doing. Kept after the run finishes,
    /// because the question "why did that take four minutes" is always asked
    /// afterwards.
    pub cost: crate::llm::meter::Tally,
    pub read_per_second: Option<f64>,
    pub wrote_per_second: Option<f64>,
    pub error: Option<String>,
}

#[derive(Serialize, Clone)]
pub struct Token {
    pub text: String,
}

#[derive(Serialize)]
pub struct Startup {
    pub servers: Vec<Detected>,
    /// Set when exactly one usable server was found and we selected it outright.
    pub selected: Option<Selected>,
}

#[derive(Serialize, Clone)]
pub struct Selected {
    pub kind: LocalKind,
    pub label: String,
    pub model: String,
}

/// Which local servers answer right now, choosing nothing. Cheap enough to
/// ask every few seconds, which is what autodetect on the Models page does.
#[tauri::command]
pub async fn detect_local() -> Result<Vec<Detected>, String> {
    Ok(detect::probe_local().await)
}

/// Probe for local servers and, when the choice is unambiguous, make it.
#[tauri::command]
pub async fn startup(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<Startup, String> {
    let servers = detect::probe_local().await;

    // A saved choice wins over anything detected. Without this, picking a model
    // would be forgotten at the next launch, because auto-selection runs first
    // and would quietly overrule it.
    let saved = state.settings.lock().await.clone();
    if saved.recall {
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            let state = handle.state::<AppState>();
            warm_embedder(&state).await;
        });

        // With the vectors back, re-check what a previous engine left behind.
        // Waited out, so a launch is not competing with a sweep for the disk.
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            let state = handle.state::<AppState>();
            backfill_embeddings(&state).await;
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            sweep_engine(&handle, &state, false, 30, None).await;
        });
    }
    if let Some(choice) = &saved.chat {
        let still_there = servers
            .iter()
            .any(|s| s.kind == choice.kind && s.models.iter().any(|m| m.id == choice.model));
        if still_there {
            set_active(&state, choice.kind, &choice.host, &choice.model).await;
            if let Some(ex) = &saved.extraction {
                *state.extractor.lock().await = Some(Extractor {
                    provider: detect::extractor(ex.kind, &ex.host, &ex.model),
                    label: ex.kind.label().to_string(),
                    model: ex.model.clone(),
                });
            }
            return Ok(Startup {
                servers,
                selected: Some(Selected {
                    kind: choice.kind,
                    label: choice.kind.label().to_string(),
                    model: choice.model.clone(),
                }),
            });
        }
        tracing::info!(model = %choice.model, "saved model is no longer available");
    }

    // Auto-select only when there is genuinely nothing to decide: exactly one
    // server with exactly one ready chat model. Anything else is a real choice
    // and belongs to the user — guessing picks which model shapes their thinking,
    // and can pick one that cannot run at all.
    let selected = match detect::obvious_choice(&servers) {
        Some((server, model)) => {
            let (kind, host, id) = (server.kind, server.host.clone(), model.id.clone());
            set_active(&state, kind, &host, &id).await;
            // Written down, not just applied. Leaving the file naming a server
            // that is gone means every later save tries to go back to it.
            remember_choice(&state, kind, &host, &id).await;
            Some(Selected { kind, label: kind.label().to_string(), model: id })
        }
        None => None,
    };

    Ok(Startup { servers, selected })
}

#[tauri::command]
pub async fn select_provider(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    kind: LocalKind,
    host: String,
    model: String,
) -> Result<Selected, String> {
    let before = state.active.lock().await.as_ref().map(|a| a.model.clone());
    set_active(&state, kind, &host, &model).await;
    remember_choice(&state, kind, &host, &model).await;
    if before.as_deref() != Some(model.as_str()) {
        drop_auto_reasoning(&app, &state).await;
    }
    Ok(Selected { kind, label: kind.label().to_string(), model })
}

/// An agent asked, over MCP, to be the model for everything — see
/// `mcp::request_model`. Chat and extraction both move to it.
pub async fn adopt_requested_model(app: &tauri::AppHandle, state: &State<'_, AppState>) {
    let Some((kind, model)) = crate::mcp::take_model_request(&state.data_dir) else {
        return;
    };
    tracing::info!(?kind, model, "an agent asked to be the model");
    set_active(state, kind, "", &model).await;
    *state.extractor.lock().await = Some(Extractor {
        provider: detect::extractor(kind, "", &model),
        label: kind.label().to_string(),
        model: model.clone(),
    });
    {
        let mut s = state.settings.lock().await;
        let choice =
            crate::settings::ModelChoice { kind, host: String::new(), model: model.clone() };
        s.chat = Some(choice.clone());
        s.extraction = Some(choice);
        if let Err(e) = s.save(&state.data_dir) {
            tracing::error!(error = %e, "could not save the model an agent picked");
        }
        let _ = app.emit("settings:changed", s.clone());
    }
    let _ = app.emit("model:changed", Selected { kind, label: kind.label().to_string(), model });
}

/// No model in use: the Local tab was chosen with nothing local to run yet.
/// Chat and reading wait until one is loaded, rather than carrying on in the
/// cloud behind a tab that says otherwise.
#[tauri::command]
pub async fn use_no_model(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    *state.active.lock().await = None;
    *state.extractor.lock().await = None;
    let mut s = state.settings.lock().await;
    s.chat = None;
    s.extraction = None;
    s.save(&state.data_dir).map_err(|e| e.to_string())?;
    let _ = app.emit("settings:changed", s.clone());
    Ok(())
}

/// Reasoning the app switched on for one model goes back off when another is
/// picked — that model needed it, this one may not. Reasoning the person
/// turned on themselves stays.
async fn drop_auto_reasoning(app: &tauri::AppHandle, state: &State<'_, AppState>) {
    let mut s = state.settings.lock().await;
    if !(s.reasoning && s.reasoning_auto) {
        return;
    }
    s.reasoning = false;
    s.reasoning_auto = false;
    if let Err(e) = s.save(&state.data_dir) {
        tracing::error!(error = %e, "could not save reasoning being switched back off");
    }
    let _ = app.emit("settings:changed", s.clone());
}

/// Record which model is in use, so the settings file agrees with reality.
async fn remember_choice(state: &State<'_, AppState>, kind: LocalKind, host: &str, model: &str) {
    let mut settings = state.settings.lock().await;
    let choice =
        crate::settings::ModelChoice { kind, host: host.to_string(), model: model.to_string() };
    // Extraction follows only where it was following already — someone who
    // chose a separate extractor meant it.
    if settings.extraction == settings.chat {
        settings.extraction = Some(choice.clone());
    }
    settings.chat = Some(choice);
    let _ = settings.save(&state.data_dir);
}

/// Make a model the one answering.
///
/// The conversation on screen carries on under it. Switching used to file the
/// conversation and start a clean one, so a transcript was written by one
/// model — but the window then cleared, and what had just been said (a reply
/// stopped half way, say, to ask another model instead) vanished from the
/// chat the moment the other model was picked.
async fn set_active(state: &State<'_, AppState>, kind: LocalKind, host: &str, model: &str) {
    *state.active.lock().await = Some(Active {
        provider: detect::chat_provider(kind, host, model),
        kind,
        model: model.to_string(),
    });

    // Extraction follows the chat model unless it has been chosen explicitly.
    // Most people never touch it, and an unset extractor would mean sessions
    // silently piling up unextracted.
    if state.extractor.lock().await.is_none() {
        *state.extractor.lock().await = Some(Extractor {
            provider: detect::extractor(kind, host, model),
            label: kind.label().to_string(),
            model: model.to_string(),
        });
    }
    let mut convo = state.conversation.lock().await;
    match convo.as_mut() {
        Some(c) => c.set_model(model),
        None => *convo = Some(Conversation::new(model)),
    }
}

/// How many idea titles the chat is handed. Past a few hundred this stops
/// being a prompt and starts being a retrieval problem — the same
/// embedding-shortlist machinery reconciliation already uses.
const RECALL_LIMIT: usize = 200;

/// How many titles go out with one message, at most.
///
/// Few, on purpose. Every title is prompt the model reads before it writes a
/// word, and a long list of loosely related ideas invites a reply that reaches
/// for one because it is there. The closest six hold anything one message is
/// likely to touch.
const RECALL_PER_MESSAGE: usize = 6;

/// How close an idea has to be to the message to be attached, as the cosine
/// of their embeddings. e5 cosines sit high — random pairs have a median around
/// 0.795 and a 99th percentile around 0.862 — so below this a match is topic
/// words, not anything that was said.
const RECALL_MIN_SCORE: f32 = 0.82;

/// Where the time went for one reply. Shown under it when the setting asks.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ReplyTiming {
    /// Choosing the recall titles for this message.
    recall_ms: Option<u64>,
    /// Ideas in the prompt, and how many they were chosen from.
    recall_titles: usize,
    recall_considered: usize,
    /// Ranked by relevance to the message, rather than by recency.
    recall_ranked: bool,
    /// Size of the system prompt, which is read before every answer.
    system_chars: usize,
    /// From sending the request to the model's first output of any kind —
    /// mostly the model reading the prompt.
    first_token_ms: Option<u64>,
    /// From sending to the first word of the answer itself, after any thinking.
    first_content_ms: Option<u64>,
    /// The whole turn, recall included.
    total_ms: u64,
    reply_chars: usize,
}

#[derive(Debug, Serialize)]
pub struct SentReply {
    reply: String,
    timing: ReplyTiming,
    /// Reasoning was off, the model would not answer without it, and it has
    /// been switched on — so the window can say so.
    reasoning_on: bool,
    /// A working name for the live conversation, if the message just sent
    /// settled it.
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
}

/// The ideas attached to one message: the folder's ideas closest to it.
///
/// Returns each idea's id, title and claim, how many were considered, and
/// whether they were ranked by meaning. Without an embedder they are ranked by
/// shared words instead — cruder, but still about this message rather than
/// about what is recent.
async fn choose_recall(
    state: &AppState,
    folder: i64,
    message: &str,
) -> (Vec<crate::chat::RecallIdea>, usize, bool) {
    let recent =
        state.store.lock().await.recall_ideas(Some(folder), RECALL_LIMIT).unwrap_or_default();
    let considered = recent.len();
    if recent.is_empty() {
        return (Vec::new(), 0, false);
    }
    let to_ideas = |rows: Vec<(i64, String, String)>| {
        rows.into_iter()
            .map(|(id, title, claim)| crate::chat::RecallIdea { id, title, claim })
            .collect()
    };
    match rank_by_relevance(state, &recent, message).await {
        Some(ranked) => (to_ideas(ranked), considered, true),
        None => (to_ideas(rank_by_words(&recent, message)), considered, false),
    }
}

/// The embedder, loaded if it is not yet.
///
/// Waits a moment for it rather than giving up at once. Extraction holds it
/// while it embeds a session's claims, and giving up on the first try is how
/// recall quietly fell back to "most recent" whenever anything else had it.
async fn embedder_ready(state: &AppState) -> Option<tokio::sync::MutexGuard<'_, Option<Embedder>>> {
    let mut guard =
        tokio::time::timeout(std::time::Duration::from_millis(1500), state.embedder.lock())
            .await
            .ok()?;
    if guard.is_none() {
        let cache = state.embed_cache_dir.clone();
        *guard = Some(
            tauri::async_runtime::spawn_blocking(move || Embedder::load(&cache))
                .await
                .ok()?
                .ok()?,
        );
    }
    Some(guard)
}

/// Load the embedder in the background, so the first message after a launch
/// does not sit waiting for a model to come off disk.
pub async fn warm_embedder(state: &AppState) {
    let _ = embedder_ready(state).await;
}

async fn rank_by_relevance(
    state: &AppState,
    recent: &[(i64, String, String)],
    message: &str,
) -> Option<Vec<(i64, String, String)>> {
    // Only the recent ideas are ever shortlisted, so read only their vectors:
    // unpacking every embedding ever stored is the difference between a few
    // hundred floats and the whole table on every message.
    let ids: Vec<i64> = recent.iter().map(|(id, _, _)| *id).collect();
    let vectors: std::collections::HashMap<i64, Vec<f32>> =
        state.store.lock().await.embeddings_for(&ids).ok()?;
    if vectors.is_empty() {
        return None;
    }
    let query = {
        let mut guard = embedder_ready(state).await?;
        guard.as_mut()?.embed_one(message).ok()?
    };
    // In recency order, so ties keep it: `nearest` sorts stably.
    let pool: Vec<(i64, Vec<f32>)> =
        recent.iter().filter_map(|(id, _, _)| vectors.get(id).map(|v| (*id, v.clone()))).collect();
    Some(
        crate::embed::nearest(&query, &pool, RECALL_MIN_SCORE, RECALL_PER_MESSAGE)
            .into_iter()
            .filter_map(|(id, _)| recent.iter().find(|(r, _, _)| *r == id).cloned())
            .collect(),
    )
}

/// The notes attached to the chat as this message should carry them: title and
/// plain text, in the order attached, read from the notebook now. One that has
/// been deleted since is simply not there.
async fn read_chat_notes(state: &AppState) -> Vec<crate::chat::ChatNote> {
    let ids = state.chat_notes.lock().await.clone();
    if ids.is_empty() {
        return Vec::new();
    }
    let found = state.store.lock().await.note_texts(&ids).unwrap_or_default();
    found
        .into_iter()
        .map(|n| crate::chat::ChatNote {
            title: n.title.trim().to_string(),
            text: n.text.trim().to_string(),
        })
        .filter(|n| !n.title.is_empty() || !n.text.is_empty())
        .collect()
}

/// Titles sharing the most words with the message, for when there is no
/// embedder (the phone, a failed download).
fn rank_by_words(recent: &[(i64, String, String)], message: &str) -> Vec<(i64, String, String)> {
    let words = |s: &str| -> std::collections::HashSet<String> {
        s.split(|c: char| !c.is_alphanumeric())
            .filter(|w| w.chars().count() > 3)
            .map(str::to_lowercase)
            .collect()
    };
    let said = words(message);
    let mut scored: Vec<(usize, usize)> = recent
        .iter()
        .enumerate()
        .map(|(i, (_, title, _))| (words(title).intersection(&said).count(), i))
        .filter(|(n, _)| *n > 0)
        .collect();
    scored.sort_by_key(|a| std::cmp::Reverse(a.0));
    scored.into_iter().take(RECALL_PER_MESSAGE).map(|(_, i)| recent[i].clone()).collect()
}

#[tauri::command]
pub async fn send_message(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    text: String,
    note_id: Option<i64>,
) -> Result<SentReply, String> {
    let started = std::time::Instant::now();
    let mut timing = ReplyTiming::default();
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("empty message".into());
    }

    let provider = {
        let active = state.active.lock().await;
        let a = active.as_ref().ok_or("no model selected yet")?;
        a.provider.clone()
    };

    // First message of a stretch of thinking starts the session clock.
    {
        let mut session = state.session.lock().await;
        match session.as_mut() {
            Some(s) => s.touch(),
            None => {
                let model = state.active.lock().await.as_ref().map(|a| a.model.clone());
                let mut active = ActiveSession::new(model.unwrap_or_default());
                // Growing an old conversation rather than starting one: it
                // keeps the identity that conversation was born with, so what
                // its replies recall stays tied to it whatever happens after.
                if let Some(id) = *state.continuing.lock().await {
                    if let Ok(uid) = state.store.lock().await.session_uid(id) {
                        active.uid = uid;
                    }
                }
                *session = Some(active);
            }
        }
    }

    // Before the journal is written, so it has the home from the first line.
    state.record_home(note_id).await;

    // On disk before anything else happens: choosing recall and asking the
    // model can take seconds, and the words must not exist only in memory
    // for any of them.
    persist_live(&state, Some(&text)).await;

    let (call_mode, recall, reasoning, stance, answer_styles) = {
        let s = state.settings.lock().await;
        (s.call_mode, s.recall, s.reasoning, s.chat_stance, s.answer_styles.clone())
    };

    // The earlier ideas closest to what was just said, chosen again for every
    // message so a reply can connect this message — not the opening line —
    // to what came before. They go out with this message only.
    //
    // Not in a call. Choosing them embeds the message and ranks the folder
    // before the model sees a word, and the titles and claims lengthen the
    // prompt it has to read — seconds of dead air on a line where a pause
    // reads as a dropped call, for connections nobody can click in a
    // conversation they are only hearing.
    let ideas = if recall && !call_mode {
        let folder = *state.current_folder.lock().await;
        let chose = std::time::Instant::now();
        let (ideas, considered, ranked) = choose_recall(&state, folder, &text).await;
        timing.recall_ms = Some(chose.elapsed().as_millis() as u64);
        timing.recall_considered = considered;
        timing.recall_ranked = ranked;
        Some(ideas)
    } else {
        None
    };

    // The notes the person attached, read from the notebook now rather than
    // when they were attached: they may have been edited in between.
    let notes = read_chat_notes(&state).await;

    let mut request = {
        let mut guard = state.conversation.lock().await;
        let convo = guard.as_mut().ok_or("no conversation")?;
        convo.set_call_mode(call_mode);
        convo.set_stance(stance);
        convo.set_reasoning(reasoning);
        convo.set_answer_styles(answer_styles);
        convo.set_recall(ideas);
        convo.set_notes(notes);
        convo.push_user(&text);
        timing.recall_titles = convo.recall_len();
        convo.to_request()
    };
    persist_live(&state, None).await;
    timing.system_chars = request.system.as_ref().map(|s| s.chars().count()).unwrap_or(0);

    // Everything before the model is asked: saving, recall, building the prompt.
    let prep_ms = started.elapsed().as_millis() as u64;
    let emitter = app.clone();
    let sent_at = std::time::Instant::now();
    let first_any = Arc::new(std::sync::atomic::AtomicU64::new(u64::MAX));
    let first_content = Arc::new(std::sync::atomic::AtomicU64::new(u64::MAX));
    let (seen_any, seen_content) = (first_any.clone(), first_content.clone());
    let streamed = provider
        .chat_stream(&request, &move |kind, text| {
            use std::sync::atomic::Ordering::Relaxed;
            let ms = sent_at.elapsed().as_millis() as u64;
            let _ = seen_any.compare_exchange(u64::MAX, ms, Relaxed, Relaxed);
            if kind == ChunkKind::Content {
                let _ = seen_content.compare_exchange(u64::MAX, ms, Relaxed, Relaxed);
            }
            // Reasoning goes out on its own channel so the UI can show that
            // something is happening without ever treating it as the reply.
            let event = match kind {
                ChunkKind::Content => "chat:token",
                ChunkKind::Reasoning => "chat:reasoning",
            };
            let _ = emitter.emit(event, Token { text: text.to_string() });
        })
        .await;

    // A turn that got no answer is not a turn. Left in place, the next attempt
    // pushes the same words again and the conversation ends up holding the
    // question twice — which is then read as the person having said it twice,
    // and noted as such in the margin.
    let mut reply = match streamed {
        Ok(reply) => reply,
        Err(e) => {
            if let Some(convo) = state.conversation.lock().await.as_mut() {
                if convo.awaits_reply_to(&text) {
                    convo.drop_last_user();
                }
            }
            // Taken back from the conversation, but not from the disk.
            persist_live(&state, Some(&text)).await;
            log_action(
                &state,
                serde_json::json!({
                    "cmd": "send_message",
                    "model": state.active.lock().await.as_ref().map(|a| a.model.clone()),
                    "message": text.chars().take(200).collect::<String>(),
                    "recall_offered": timing.recall_titles,
                    "raw_reply": "",
                    "retried_without_recall": false,
                    "final_reply": "",
                    "outcome": "error",
                    "error": e.to_string(),
                }),
            );
            return Err(e.to_string());
        }
    };

    // Kept out of anything that persists: the markers mean nothing to a
    // future request, to extraction, or to the transcript file — they exist
    // only so this one response can be highlighted, or can open a tab, in
    // this one window. A stored turn that opens with `[[open:…]]` is worse
    // than noise: the model reads its own past answers, and starts offering
    // to open things nobody asked to see.
    // Markers out, then the person's own words out of it: a reply that
    // hands the message back is not a reply. See `drop_echoed_text`.
    let raw_reply = reply.clone();
    let mut retried_without_recall = false;
    let mut archived = crate::chat::drop_echoed_text(&crate::chat::strip_markers(&reply), &text);
    let mut recalled = crate::chat::recall_ids(&reply);
    if archived.trim().is_empty() {
        // Only markers, nothing, or the message handed back. Ask once more
        // with the earlier ideas left out: a reply that echoes the message
        // often does so because recall pulled it back onto what was said.
        retried_without_recall = true;
        request = {
            let mut guard = state.conversation.lock().await;
            let convo = guard.as_mut().ok_or("no conversation")?;
            convo.set_recall(None);
            convo.to_request()
        };
        let retried = provider.chat_stream(&request, &|_: ChunkKind, _: &str| {}).await;
        reply = match retried {
            Ok(reply) => reply,
            Err(e) => {
                if let Some(convo) = state.conversation.lock().await.as_mut() {
                    if convo.awaits_reply_to(&text) {
                        convo.drop_last_user();
                    }
                }
                persist_live(&state, Some(&text)).await;
                log_action(
                    &state,
                    serde_json::json!({
                        "cmd": "send_message",
                        "model": state.active.lock().await.as_ref().map(|a| a.model.clone()),
                        "message": text.chars().take(200).collect::<String>(),
                        "recall_offered": timing.recall_titles,
                        "raw_reply": raw_reply,
                        "retried_without_recall": true,
                        "final_reply": "",
                        "outcome": "error",
                        "error": e.to_string(),
                    }),
                );
                return Err(e.to_string());
            }
        };
        archived = crate::chat::drop_echoed_text(&crate::chat::strip_markers(&reply), &text);
        recalled = crate::chat::recall_ids(&reply);
    }
    if archived.trim().is_empty() {
        if let Some(convo) = state.conversation.lock().await.as_mut() {
            if convo.awaits_reply_to(&text) {
                convo.drop_last_user();
            }
        }
        persist_live(&state, Some(&text)).await;
        log_action(
            &state,
            serde_json::json!({
                "cmd": "send_message",
                "model": state.active.lock().await.as_ref().map(|a| a.model.clone()),
                "message": text.chars().take(200).collect::<String>(),
                "recall_offered": timing.recall_titles,
                "raw_reply": raw_reply,
                "retried_without_recall": retried_without_recall,
                "final_reply": reply,
                "outcome": "empty",
            }),
        );
        return Err("The model sent back an empty reply. Try again, or pick another model.".into());
    }
    if !recalled.is_empty() {
        // By the conversation's own identifier, carried unchanged from its
        // first message to its filing — nothing mutable in between.
        let uid = state.session.lock().await.as_ref().map(|s| s.uid.clone());
        let continuing = *state.continuing.lock().await;
        if let Err(e) =
            state.store.lock().await.record_recall(&recalled, uid.as_deref(), continuing)
        {
            tracing::error!(error = %e, "could not record what a reply recalled");
        }
    }
    {
        let mut guard = state.conversation.lock().await;
        match guard.as_mut() {
            Some(convo) if convo.awaits_reply_to(&text) => convo.push_assistant(&archived),
            // Replaced while this was being written — a model switch filed
            // the old one. Added to the new conversation it would stand there
            // as an answer to nothing.
            _ => {
                return Err("The conversation was filed while this reply was being written, \
                            so the reply was not added to it."
                    .into());
            }
        }
    }
    if let Some(s) = state.session.lock().await.as_mut() {
        s.touch();
    }
    persist_live(&state, None).await;
    let at = |cell: &std::sync::atomic::AtomicU64| {
        Some(cell.load(std::sync::atomic::Ordering::Relaxed)).filter(|&ms| ms != u64::MAX)
    };
    timing.first_token_ms = at(&first_any);
    timing.first_content_ms = at(&first_content);
    timing.total_ms = started.elapsed().as_millis() as u64;
    timing.reply_chars = reply.chars().count();
    log_timing(&timing, prep_ms, call_mode, reasoning);

    // Asked again with reasoning on, because this model refuses to answer
    // without it (see `openai_compat`). The setting follows, so it says what
    // is actually happening rather than a switch the model ignores.
    let reasoning_on = !reasoning && crate::llm::openai_compat::reasoning_mandatory(&request.model);
    if reasoning_on {
        let mut s = state.settings.lock().await;
        s.reasoning = true;
        s.reasoning_auto = true;
        if let Err(e) = s.save(&state.data_dir) {
            tracing::error!(error = %e, "could not save reasoning being switched on");
        }
        let _ = app.emit("settings:changed", s.clone());
    }
    // Called right before the reply is returned, so the annotation runs under
    // the same lock-free window as the rest of this command.
    let need_title = state.session.lock().await.as_ref().and_then(|s| s.title.as_ref()).is_none();
    let title = if need_title { annotate_live(&state, &app).await } else { None };

    log_action(
        &state,
        serde_json::json!({
            "cmd": "send_message",
            "model": state.active.lock().await.as_ref().map(|a| a.model.clone()),
            "message": text.chars().take(200).collect::<String>(),
            "recall_offered": timing.recall_titles,
            "raw_reply": raw_reply,
            "retried_without_recall": retried_without_recall,
            "final_reply": reply.clone(),
            "outcome": "ok",
        }),
    );

    Ok(SentReply { reply, timing, reasoning_on, title })
}

/// What a just-heard message let the conversation be called, live.
#[derive(Debug, Clone, Serialize)]
pub struct SessionAnnotation {
    pub title: Option<String>,
}

/// Give the live conversation a short working title from the words just sent.
/// Asked for only while it has none, so it has a name while it is still being
/// had rather than only after the digest. Conversations are not categorised
/// here or anywhere else on their own: a category is the person's to give.
///
/// Never fatal: a model that is busy, refuses a structured answer, or is absent
/// must not fail the message that prompted it.
async fn annotate_live(state: &AppState, app: &tauri::AppHandle) -> Option<String> {
    let (provider, model, text) = {
        let active = state.active.lock().await;
        let a = active.as_ref()?;
        let convo = state.conversation.lock().await;
        let text = convo
            .as_ref()
            .and_then(|c| c.messages().iter().rev().find(|m| m.role == Role::User))
            .map(|m| m.content.clone())?;
        (a.provider.clone(), a.model.clone(), text)
    };

    let instruction = "Give this message from the person a short name for the \
         conversation it starts. Return JSON only, nothing else, on one line: \
         {\"title\":\"...\"}. title: a working name for the conversation, 2-5 words, \
         title case, no punctuation, naming the subject."
        .to_string();

    let req = ChatRequest {
        model: model.clone(),
        messages: vec![Message { role: Role::User, content: text }],
        reasoning: false,
        system: Some(instruction),
    };
    let Ok(reply) = provider.chat_stream(&req, &|_kind, _text| {}).await else {
        return None;
    };
    let title = parse_title(&reply)?;
    if let Some(s) = state.session.lock().await.as_mut() {
        s.title = Some(title.clone());
    }

    let _ = app.emit("session:annotation", SessionAnnotation { title: Some(title.clone()) });
    Some(title)
}

/// Pull `title` out of a model reply that may wrap it in prose or backticks.
/// Tolerant by design: this is a nicety, not a contract.
fn parse_title(reply: &str) -> Option<String> {
    json_field(reply, "title")
        .map(|t| crate::extract::prompt::clean_title(&t))
        .filter(|t| !t.is_empty())
}

/// One string field out of a model reply that may wrap its JSON in prose or
/// backticks, or `None` when it is missing or empty.
fn json_field(reply: &str, name: &str) -> Option<String> {
    let obj = reply
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    // Take the first `{...}` region as the object.
    let start = obj.find('{').unwrap_or(0);
    let end = obj[start..].rfind('}').map(|i| start + i + 1).unwrap_or(obj.len());
    let seg = &obj[start..end];
    // Lowercase only the search: the value keeps the model's own case.
    let low = seg.to_ascii_lowercase();
    let pat = format!("\"{name}\"");
    let at = low.find(&pat)? + pat.len();
    let rel = low[at..].find(':')?;
    let after = &seg[at + rel + 1..].trim_start();
    let after = after.strip_prefix('"').unwrap_or(after);
    let value = after.split('"').next()?.trim().trim_end_matches(',');
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

/// A model's free-answer "category" collapsed into the category it was asked
/// for: exactly one short lowercase word, and only one the app already knows.
///
/// A conversation category is a broad grouping label the person gives, so a
/// drifted model that invents one ("things I want to remember about my health")
/// is refused rather than trusted: the result must be one of `allowed`, or the
/// category is left alone.
fn sanitize_category(raw: String, allowed: &[String]) -> Option<String> {
    let w = raw
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_end_matches(&['.', '!', '?', ',', ':'][..])
        .to_lowercase();
    if w.is_empty() || !allowed.iter().any(|a| a == &w) {
        return None;
    }
    Some(w)
}

/// The categories a folder's talks may be sorted by, as the model is shown them
/// when the person adds one: the defaults, then those already in use. A retired
/// default a person kept by hand stays theirs but is left out, unless they gave
/// it a kind. A default the person hid is never offered.
fn guessable_categories(store: &Store, folder: Option<i64>) -> Vec<String> {
    let custom = store.category_meta().unwrap_or_default();
    let hidden = store.hidden_categories().unwrap_or_default();
    let mut all: Vec<String> =
        crate::store::default_category_names().filter(|n| !hidden.contains(n)).collect();
    for u in store.session_categories_in(folder).unwrap_or_default() {
        if hidden.contains(&u) {
            continue;
        }
        let retired = crate::store::RETIRED_CATEGORIES.contains(&u.as_str())
            && !custom.iter().any(|m| m.name == u);
        if !retired && !all.contains(&u) {
            all.push(u);
        }
    }
    all
}

/// The kind a category sits under: a default's own, or the one the person gave it.
fn kind_of<'a>(category: &str, custom: &'a [CategoryMeta]) -> Option<&'a str> {
    crate::store::DEFAULT_CATEGORIES
        .iter()
        .find(|(name, _, _)| *name == category)
        .map(|(_, kind, _)| *kind)
        .or_else(|| custom.iter().find(|m| m.name == category).map(|m| m.kind.as_str()))
}

/// What a category holds, as the model is told it.
fn hint_of<'a>(category: &str, custom: &'a [CategoryMeta]) -> &'a str {
    crate::store::DEFAULT_CATEGORIES
        .iter()
        .find(|(name, _, _)| *name == category)
        .map(|(_, _, hint)| *hint)
        .or_else(|| custom.iter().find(|m| m.name == category).map(|m| m.hint.as_str()))
        .unwrap_or("")
}

/// The kinds, each with the categories under it, as the model is shown them.
/// Categories in use that no kind claims are listed last, still choosable.
fn category_menu(allowed: &[String], custom: &[CategoryMeta]) -> String {
    let line = |c: &str| match hint_of(c, custom) {
        "" => format!("\n  {c}"),
        h => format!("\n  {c} — {h}"),
    };
    let mut out = String::new();
    for (kind, hint) in crate::store::CATEGORY_KINDS {
        out.push_str(&format!("\n{kind}: {hint}"));
        for c in allowed.iter().filter(|c| kind_of(c, custom) == Some(*kind)) {
            out.push_str(&line(c));
        }
    }
    let loose: Vec<&String> = allowed.iter().filter(|c| kind_of(c, custom).is_none()).collect();
    if !loose.is_empty() {
        out.push_str("\nany kind: also in use");
        for c in loose {
            out.push_str(&line(c));
        }
    }
    out
}

/// One line per reply in the log, naming where the time went.
///
/// A slow reply has four places to be slow, and each has a different fix: the
/// app before the model is asked (recall, saving), the model reading the
/// prompt (prompt size, cache misses), thinking before it answers (reasoning),
/// and writing the answer (length, tokens a second). `slowest` names the
/// biggest so the line answers the question without arithmetic.
fn log_timing(t: &ReplyTiming, prep_ms: u64, call_mode: bool, reasoning: bool) {
    let sent = t.total_ms.saturating_sub(prep_ms);
    let reading = t.first_token_ms.unwrap_or(sent);
    let answering = t.first_content_ms.unwrap_or(sent);
    let thinking = answering.saturating_sub(reading);
    let writing = sent.saturating_sub(answering);
    let slowest =
        [("prep", prep_ms), ("reading", reading), ("thinking", thinking), ("writing", writing)]
            .into_iter()
            .max_by_key(|p| p.1)
            .map_or("", |p| p.0);
    // Measured from the first word, so it describes the model rather than
    // the wait before it.
    let chars_per_s = (t.reply_chars as u64 * 1000).checked_div(writing).unwrap_or(0);
    tracing::info!(
        call_mode,
        reasoning,
        total_ms = t.total_ms,
        prep_ms,
        recall_ms = t.recall_ms.unwrap_or(0),
        recall_titles = t.recall_titles,
        system_chars = t.system_chars,
        reading_ms = reading,
        thinking_ms = thinking,
        writing_ms = writing,
        reply_chars = t.reply_chars,
        chars_per_s,
        slowest,
        "reply timing"
    );
}

/// Answer one message that never got a reply, leaving everything said after
/// it in place.
///
/// The model sees the conversation only up to that message, and the answer is
/// slotted in right after it. Nothing is streamed to the window: the tokens
/// events belong to whatever is at the bottom of the chat, not to a turn in
/// the middle of it.
#[tauri::command]
pub async fn answer_turn(
    state: State<'_, AppState>,
    index: usize,
    text: String,
) -> Result<SentReply, String> {
    let started = std::time::Instant::now();
    let provider = {
        let active = state.active.lock().await;
        active.as_ref().ok_or("no model selected yet")?.provider.clone()
    };
    let (call_mode, reasoning, stance, answer_styles) = {
        let s = state.settings.lock().await;
        (s.call_mode, s.reasoning, s.chat_stance, s.answer_styles.clone())
    };
    let (at, request) = {
        let mut guard = state.conversation.lock().await;
        let convo = guard.as_mut().ok_or("no conversation")?;
        convo.set_call_mode(call_mode);
        convo.set_stance(stance);
        convo.set_reasoning(reasoning);
        convo.set_answer_styles(answer_styles);
        let at = convo.ensure_user_at(index, &text);
        (at, convo.request_through(at))
    };
    persist_live(&state, None).await;

    let mut reply = match provider.chat_stream(&request, &|_: ChunkKind, _: &str| {}).await {
        Ok(reply) => reply,
        Err(e) => {
            log_action(
                &state,
                serde_json::json!({
                    "cmd": "answer_turn",
                    "index": index,
                    "message": text.chars().take(200).collect::<String>(),
                    "raw_reply": "",
                    "retried": false,
                    "final_reply": "",
                    "outcome": "error",
                    "error": e.to_string(),
                }),
            );
            return Err(e.to_string());
        }
    };
    // Markers out, then the person's own words out of it: a reply that
    // hands the message back is not a reply. See `drop_echoed_text`.
    let raw_reply = reply.clone();
    let mut retried = false;
    let mut archived = crate::chat::drop_echoed_text(&crate::chat::strip_markers(&reply), &text);
    if archived.trim().is_empty() {
        retried = true;
        reply = match provider.chat_stream(&request, &|_: ChunkKind, _: &str| {}).await {
            Ok(reply) => reply,
            Err(e) => {
                log_action(
                    &state,
                    serde_json::json!({
                        "cmd": "answer_turn",
                        "index": index,
                        "message": text.chars().take(200).collect::<String>(),
                        "raw_reply": raw_reply,
                        "retried": true,
                        "final_reply": "",
                        "outcome": "error",
                        "error": e.to_string(),
                    }),
                );
                return Err(e.to_string());
            }
        };
        archived = crate::chat::drop_echoed_text(&crate::chat::strip_markers(&reply), &text);
        if archived.trim().is_empty() {
            log_action(
                &state,
                serde_json::json!({
                    "cmd": "answer_turn",
                    "index": index,
                    "message": text.chars().take(200).collect::<String>(),
                    "raw_reply": raw_reply,
                    "retried": true,
                    "final_reply": reply,
                    "outcome": "empty",
                }),
            );
            return Err(
                "The model sent back an empty reply. Try again, or pick another model.".into()
            );
        }
    }
    {
        let mut guard = state.conversation.lock().await;
        let answered = guard.as_mut().is_some_and(|c| c.answer_at(at, &text, &archived));
        if !answered {
            return Err("The conversation changed while this reply was being written, \
                        so the reply was not added to it."
                .into());
        }
    }
    persist_live(&state, None).await;
    let timing = ReplyTiming {
        total_ms: started.elapsed().as_millis() as u64,
        reply_chars: reply.chars().count(),
        system_chars: request.system.as_ref().map(|s| s.chars().count()).unwrap_or(0),
        ..Default::default()
    };
    log_action(
        &state,
        serde_json::json!({
            "cmd": "answer_turn",
            "index": index,
            "message": text.chars().take(200).collect::<String>(),
            "raw_reply": raw_reply,
            "retried": retried,
            "final_reply": reply.clone(),
            "outcome": "ok",
        }),
    );
    Ok(SentReply { reply, timing, reasoning_on: false, title: None })
}

/// The window's branches of the live conversation. With `messages`, the
/// conversation itself also becomes that branch — a different answer picked.
#[tauri::command]
pub async fn set_forks(
    state: State<'_, AppState>,
    forks: Vec<crate::journal::Fork>,
    messages: Option<Vec<crate::llm::types::Message>>,
) -> Result<(), String> {
    if let Some(messages) = messages {
        let mut guard = state.conversation.lock().await;
        match guard.as_mut() {
            Some(convo) => convo.replace_messages(messages),
            None => {
                let model =
                    state.active.lock().await.as_ref().map(|a| a.model.clone()).unwrap_or_default();
                let mut convo = Conversation::new(&model);
                convo.replace_messages(messages);
                *guard = Some(convo);
            }
        }
    }
    *state.forks.lock().await = forks;
    persist_live(&state, None).await;
    Ok(())
}

/// The live conversation's branches, for the window to rebuild its tree
/// after continuing a filed conversation.
#[tauri::command]
pub async fn live_forks(state: State<'_, AppState>) -> Result<Vec<crate::journal::Fork>, String> {
    Ok(state.forks.lock().await.clone())
}

/// Remove one turn from the conversation still being had, without touching
/// the rest of it.
#[tauri::command]
pub async fn delete_turn(state: State<'_, AppState>, index: usize) -> Result<(), String> {
    let removed = {
        let mut guard = state.conversation.lock().await;
        let convo = guard.as_mut().ok_or("no conversation")?;
        let removed: Vec<_> = convo.messages().get(index).cloned().into_iter().collect();
        convo.remove(index);
        removed
    };
    keep_deleted(&state, &removed).await;
    persist_live(&state, None).await;
    Ok(())
}

/// Rewind the conversation still being had to before one turn, dropping it
/// and everything said after it.
#[tauri::command]
pub async fn rewind_conversation(state: State<'_, AppState>, index: usize) -> Result<(), String> {
    let removed = {
        let mut guard = state.conversation.lock().await;
        let convo = guard.as_mut().ok_or("no conversation")?;
        let removed = convo.messages().get(index..).map(<[_]>::to_vec).unwrap_or_default();
        convo.rewind(index);
        removed
    };
    keep_deleted(&state, &removed).await;
    persist_live(&state, None).await;
    Ok(())
}

/// Put messages taken out of the live conversation in the bin. Logged rather
/// than returned on failure: the delete itself already happened.
async fn keep_deleted(state: &AppState, removed: &[crate::llm::types::Message]) {
    if removed.is_empty() {
        return;
    }
    let started_at = state.session.lock().await.as_ref().map(|s| s.started_at.to_rfc3339());
    let continuing = *state.continuing.lock().await;
    if let Err(e) =
        state.store.lock().await.keep_deleted_messages(removed, started_at.as_deref(), continuing)
    {
        tracing::error!(error = %e, "could not keep deleted messages");
    }
}

/// Append one action to the log: one line per model reply so a bad reply can be
/// traced afterwards — what was sent, what came back, what the app did with it.
fn log_action(state: &AppState, mut entry: serde_json::Value) {
    if let Some(obj) = entry.as_object_mut() {
        obj.insert("at".into(), serde_json::Value::String(chrono::Utc::now().to_rfc3339()));
    }
    let line = match serde_json::to_string(&entry) {
        Ok(line) => line,
        Err(e) => {
            tracing::warn!(error = %e, "could not encode an action log entry");
            return;
        }
    };
    let path = state.data_dir.join("chat-actions.jsonl");
    let mut file = match std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        Ok(file) => file,
        Err(e) => {
            tracing::warn!(error = %e, "could not open the action log");
            return;
        }
    };
    use std::io::Write;
    if let Err(e) = writeln!(file, "{line}") {
        tracing::warn!(error = %e, "could not write to the action log");
    }
}

/// Write the live conversation to the journal. See `crate::journal`.
///
/// `pending` is a message sent but not (or no longer) in the conversation.
/// A failure is logged loudly and not returned: refusing to answer because
/// the disk is full would lose the conversation a second way.
async fn persist_live(state: &AppState, pending: Option<&str>) {
    let messages =
        state.conversation.lock().await.as_ref().map(|c| c.messages().to_vec()).unwrap_or_default();
    let (started_at, model) = state
        .session
        .lock()
        .await
        .as_ref()
        .map(|s| (Some(s.started_at), s.model.clone()))
        .unwrap_or((None, String::new()));
    let live = crate::journal::Live {
        started_at,
        model,
        folder: *state.current_folder.lock().await,
        continuing: *state.continuing.lock().await,
        messages,
        pending: pending.map(str::to_string),
        forks: state.forks.lock().await.clone(),
        home: *state.chat_home.lock().await,
    };
    // The two writes fsync, which would otherwise block the async runtime
    // (and the chat stream) while the disk flushes. Awaited, so the existing
    // ordering guarantees are unchanged.
    let data_dir = state.data_dir.clone();
    let _ = tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = crate::journal::save_live(&data_dir, &live) {
            tracing::error!(error = %e, "could not write the live journal");
        }
        if let Err(e) = crate::journal::save_readable(&data_dir, &live) {
            tracing::error!(error = %e, "could not write the readable conversation");
        }
    })
    .await;
}

/// File whatever the last run left in the journal. Run once, at launch,
/// before anything else can touch the conversation.
///
/// A message that was sent and never answered goes back into the draft, so
/// it is in the box to send again. If filing fails the journal is left where
/// it is, and the next launch tries again.
pub async fn recover_live(state: &AppState) {
    let Some(live) = crate::journal::load_live(&state.data_dir) else { return };
    if let Some(p) = live.pending.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        let draft = crate::journal::load_draft(&state.data_dir);
        if !draft.contains(p) {
            let joined =
                if draft.trim().is_empty() { p.to_string() } else { format!("{draft}\n{p}") };
            if let Err(e) = crate::journal::save_draft(&state.data_dir, &joined) {
                tracing::error!(error = %e, "could not put an unsent message back in the draft");
                return;
            }
        }
    }
    if live.messages.is_empty() {
        let _ = crate::journal::retire_live(&state.data_dir, 0);
        return;
    }
    let (all, spans) = crate::journal::with_forks(&live.messages, &live.forks);
    let rendered = crate::session::transcript::render(&all);
    let filed = {
        let mut store = state.store.lock().await;
        let continued = live.continuing.and_then(|id| {
            // Grows the conversation it continued. If that no longer lines up
            // (turns deleted since), it is filed on its own instead.
            store.extend_session(id, &rendered, &live.model, Some(&state.md_dir)).ok().map(|_| id)
        });
        match continued {
            Some(id) => Ok(id),
            None => store
                .archive_session_with(
                    &rendered,
                    &live.model,
                    live.started_at.unwrap_or_else(chrono::Utc::now),
                    Some(&state.md_dir),
                    &Default::default(),
                )
                .inspect(|id| {
                    let _ = store.set_session_folder(*id, live.folder);
                    if let Some(note) = live.home {
                        if let Err(e) = store.link_session_notes(*id, &[note]) {
                            tracing::warn!(error = %e, "could not file it under its note");
                        }
                    }
                }),
        }
    };
    match filed {
        Ok(id) => {
            let _ = state.store.lock().await.set_session_forks(id, &spans);
            tracing::info!(
                session = id,
                turns = live.messages.len(),
                "recovered an unfiled conversation"
            );
            if let Err(e) = crate::journal::retire_live(&state.data_dir, id) {
                tracing::warn!(error = %e, "recovered, but the journal could not be moved aside");
            }
            *state.recovered.lock().await = Some(id);
        }
        Err(e) => {
            tracing::error!(error = %e, "could not file the recovered conversation; kept in the journal")
        }
    }
}

/// What is typed and not yet sent, kept as it is typed.
#[tauri::command]
pub async fn save_draft(state: State<'_, AppState>, text: String) -> Result<(), String> {
    crate::journal::save_draft(&state.data_dir, &text).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn load_draft(state: State<'_, AppState>) -> Result<String, String> {
    Ok(crate::journal::load_draft(&state.data_dir))
}

/// The conversation filed at launch from the journal, once.
#[tauri::command]
pub async fn recovered_session(state: State<'_, AppState>) -> Result<Option<i64>, String> {
    Ok(state.recovered.lock().await.take())
}

/// Where the readable copies of every conversation are, when the last run
/// closed unexpectedly. Once, so it is not said again on a window reload.
#[derive(Serialize, Clone)]
pub struct CrashNotice {
    pub folder: String,
}

#[tauri::command]
pub async fn startup_crash(state: State<'_, AppState>) -> Result<Option<CrashNotice>, String> {
    let folder = state.crash_notice.lock().await.take();
    Ok(folder.map(|folder| CrashNotice { folder }))
}

/// Pick an archived conversation back up.
///
/// The turns are loaded into the live conversation and the session is
/// remembered, so pressing Done again grows it rather than filing a second one
/// beside it. Anything already being said is archived first — losing it to a
/// button press would be the worst kind of bug this app could have.
///
/// Safe for provenance because it can only add at the end: the bytes before the
/// join do not move, so every span already recorded still points at the words
/// it was taken from. Editing an earlier turn would not be, and this does not
/// offer to.
#[tauri::command]
pub async fn continue_session(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: i64,
) -> Result<usize, String> {
    if let Some(a) = end_session_inner(&state, EndReason::Done, false).await? {
        announce_archived(&app, &a);
        notes_after_filing(&app);
    }

    let (turns, spans) = {
        let store = state.store.lock().await;
        let turns = store.turns(session_id).map_err(|e| e.to_string())?;
        (turns, store.session_forks(session_id).unwrap_or_default())
    };
    let model = state.active.lock().await.as_ref().map(|a| a.model.clone()).unwrap_or_default();

    // Filed branches come back as branches, not as more conversation.
    let as_message = |t: &crate::store::StoredTurn| crate::llm::types::Message {
        role: if t.role == "assistant" {
            crate::llm::types::Role::Assistant
        } else {
            crate::llm::types::Role::User
        },
        content: t.text.clone(),
    };
    let (main, forks) = crate::journal::split_forks(&turns, &spans);
    *state.forks.lock().await = forks
        .into_iter()
        .map(|(s, part)| crate::journal::Fork {
            parent: s.parent,
            from: s.from,
            messages: part.iter().map(as_message).collect(),
        })
        .collect();
    let turns = &turns[..main];

    let mut convo = Conversation::new(&model);
    convo.set_call_mode(state.settings.lock().await.call_mode);
    for turn in turns {
        if turn.role == "assistant" {
            convo.push_assistant(turn.text.clone());
        } else {
            convo.push_user(turn.text.clone());
        }
    }
    let n = turns.len();
    *state.conversation.lock().await = Some(convo);
    *state.continuing.lock().await = Some(session_id);
    // A different conversation: what was attached to the last one stays there,
    // and this one keeps the links it was filed with rather than taking a home.
    state.chat_notes.lock().await.clear();
    *state.chat_home.lock().await = None;
    // Its modes come back with it, so filing it again keeps them.
    let used = state.store.lock().await.session_modes(session_id).unwrap_or_default();
    *state.chat_modes.lock().await = used.into_iter().collect();

    // The folder follows the conversation being continued, not whatever was
    // last chosen — this is that conversation again, wherever it was filed.
    if let Ok(folder) = state.store.lock().await.session_folder(session_id) {
        *state.current_folder.lock().await = folder;
    }
    persist_live(&state, None).await;
    Ok(n)
}

#[derive(Serialize, Clone)]
pub struct Archived {
    pub session_id: i64,
    pub reason: EndReason,
    pub turn_count: usize,
}

/// Finish the current session: archive it, then clear the stream.
///
/// A conversation does not become a note by being filed. `keep_page` is the
/// person asking for one (Make note); without it no page is made, and one the
/// conversation already has stays as it is.
///
/// Archiving comes first and the stream is only cleared if it succeeded. Losing
/// someone's thinking to a failed write would be the worst bug this app could
/// have, and "it looked like it saved" is exactly how that happens.
pub async fn end_session_inner(
    state: &AppState,
    reason: EndReason,
    keep_page: bool,
) -> Result<Option<Archived>, String> {
    let (rendered, model) = {
        let guard = state.conversation.lock().await;
        let Some(convo) = guard.as_ref() else { return Ok(None) };
        if convo.is_empty() {
            // Nothing to file, but a person who pressed Done has started over,
            // and notes attached before the first message go with the old start.
            if reason == EndReason::Done {
                state.chat_notes.lock().await.clear();
                state.chat_modes.lock().await.clear();
                *state.chat_home.lock().await = None;
            }
            return Ok(None);
        }
        let model = state.active.lock().await.as_ref().map(|a| a.model.clone()).unwrap_or_default();
        // Every branch is filed so none is lost; the digest reads the main one.
        let forks = state.forks.lock().await;
        let (all, spans) = crate::journal::with_forks(convo.messages(), &forks);
        ((crate::session::transcript::render(&all), spans), model)
    };
    let (rendered, fork_spans) = rendered;

    let started_at =
        state.session.lock().await.as_ref().map(|s| s.started_at).unwrap_or_else(chrono::Utc::now);

    // Picked back up rather than started fresh: the same session grows instead
    // of a second one appearing beside it. Every offset already recorded points
    // into the part that has not moved.
    let resumed = state.continuing.lock().await.take();

    // What the model was told, kept with the conversation. Read back later it
    // is the difference between an answer that was argued with and one that
    // was not — and without it, two conversations that read very differently
    // look like the same thing happening twice.
    let ai_profile: std::collections::BTreeMap<String, String> = {
        let settings = state.settings.lock().await;
        [(
            "stance".to_string(),
            serde_json::to_value(settings.chat_stance)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default(),
        )]
        .into_iter()
        .filter(|(_, v)| !v.is_empty())
        .collect()
    };

    // Read before the store is taken: `send_message` locks the session first and
    // the store second.
    let title = state.session.lock().await.as_ref().and_then(|s| s.title.clone());
    let folder = *state.current_folder.lock().await;
    let home = *state.chat_home.lock().await;

    let session_id = {
        let mut store = state.store.lock().await;
        let session_id = match resumed {
            Some(id) => {
                store
                    .extend_session(id, &rendered, &model, Some(&state.md_dir))
                    .map_err(|e| e.to_string())?;
                id
            }
            None => store
                .archive_session_with(
                    &rendered,
                    &model,
                    started_at,
                    Some(&state.md_dir),
                    &ai_profile,
                )
                .map_err(|e| e.to_string())?,
        };

        // A conversation's working name goes with it to disk, so the rail shows
        // it before the digest has run. No category: the empty one keeps
        // whatever the stored row already has.
        if let Some(title) = title.as_deref() {
            if let Err(e) = store.set_session_annotation(session_id, title, "") {
                tracing::error!(error = %e, "could not save the live annotation");
            }
        }

        if resumed.is_none() {
            let _ = store.set_session_folder(session_id, folder);
            // Under its home note, and no other: what was merely attached to the
            // chat is not linked. Only the pair of ids, never anything the page
            // says. A home that has since gone is skipped.
            if let Some(note) = home {
                if let Err(e) = store.link_session_notes(session_id, &[note]) {
                    tracing::warn!(error = %e, "could not file the conversation under its note");
                }
            }
        }

        if keep_page {
            if let Err(e) = store.file_session_page(session_id, true, Some(&notes_dir(state))) {
                tracing::warn!(error = %e, "could not make a note of the conversation");
            }
        }
        session_id
    };

    // The live conversation's own identifier and clock, read before the state
    // clears: the mentions recorded while it was being had match the filing
    // on the identifier, whatever became of name, category or digest by now.
    let uid = state.session.lock().await.as_ref().map(|s| s.uid.clone()).unwrap_or_default();
    if let Err(e) = state.store.lock().await.file_recall_mentions(
        &uid,
        Some(&started_at.to_rfc3339()),
        session_id,
    ) {
        tracing::error!(error = %e, "could not file what this conversation recalled");
    }

    if let Err(e) = state.store.lock().await.set_session_forks(session_id, &fork_spans) {
        tracing::error!(error = %e, "could not record where the branches were filed");
    }

    // The modes it used. A filed conversation always has turns, so chat is
    // always one of them.
    let mut modes: Vec<String> = state.chat_modes.lock().await.iter().cloned().collect();
    modes.push("chat".to_string());
    if let Err(e) = state.store.lock().await.write_session_modes(session_id, &modes) {
        tracing::warn!(error = %e, "could not record which modes this conversation used");
    }

    let turn_count = rendered.spans.len();

    // In the database now, so the journal's copy is moved beside the others
    // it was filed with. Moved, never deleted.
    if let Err(e) = crate::journal::retire_live(&state.data_dir, session_id) {
        tracing::warn!(error = %e, "filed, but the journal could not be moved aside");
    }

    // Only now is it safe to let go of the conversation.
    *state.conversation.lock().await = Some(Conversation::new(&model));
    state.forks.lock().await.clear();
    // The next conversation starts with nothing attached, no mode used and no
    // home yet.
    state.chat_notes.lock().await.clear();
    state.chat_modes.lock().await.clear();
    *state.chat_home.lock().await = None;
    *state.session.lock().await = None;

    Ok(Some(Archived { session_id, reason, turn_count }))
}

#[tauri::command]
pub async fn end_session(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    reason: EndReason,
    keep_page: Option<bool>,
) -> Result<Option<Archived>, String> {
    let out = end_session_inner(&state, reason, keep_page.unwrap_or(false)).await?;
    if let Some(a) = &out {
        announce_archived(&app, a);
        notes_after_filing(&app);
    }
    Ok(out)
}

impl AppState {
    /// Take `note_id`, the note open in the editor, as the conversation's home
    /// if the message about to be sent is its first. One already going keeps the
    /// home it has, and a filed one picked back up keeps its links.
    async fn record_home(&self, note_id: Option<i64>) {
        if self.continuing.lock().await.is_some() {
            return;
        }
        let first = self.conversation.lock().await.as_ref().map_or(true, Conversation::is_empty);
        if first {
            *self.chat_home.lock().await = note_id;
        }
    }

    /// Note that the conversation being had used a mode of the chat. Only `ask`
    /// and `edit` are taken: chat is implied by there being turns at all.
    async fn note_chat_mode(&self, mode: &str) -> Result<(), String> {
        match mode {
            "ask" | "edit" => {
                self.chat_modes.lock().await.insert(mode.to_string());
                Ok(())
            }
            other => Err(format!("\"{other}\" is not a mode that is recorded.")),
        }
    }
}

/// The window sends this when a message is sent in Ask, with the open note
/// along (`ask`), or an instruction is given for the open note (`edit`, which is
/// not a turn). The transcript does not say which mode it was, so this is the
/// only way the conversation learns it; it is kept when the conversation is
/// filed.
#[tauri::command]
pub async fn record_chat_mode(state: State<'_, AppState>, mode: String) -> Result<(), String> {
    state.note_chat_mode(&mode).await
}

#[cfg(test)]
mod chat_modes_tests {
    use super::*;

    fn state(name: &str) -> (AppState, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("aigraph-chat-modes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::new(&dir.join("aigraph.db"), dir.join("transcripts")).unwrap();
        (state, dir)
    }

    async fn say_something(state: &AppState) {
        let mut convo = Conversation::new("m");
        convo.push_user("what are these about?");
        convo.push_assistant("Authority, I think.");
        *state.conversation.lock().await = Some(convo);
    }

    #[tokio::test]
    async fn only_ask_and_edit_are_recorded() {
        let (state, dir) = state("accepts");
        state.note_chat_mode("ask").await.unwrap();
        state.note_chat_mode("edit").await.unwrap();
        state.note_chat_mode("ask").await.unwrap();
        assert!(state.note_chat_mode("chat").await.is_err(), "chat is implied by the turns");
        assert!(state.note_chat_mode("sing").await.is_err());
        let held: Vec<String> = state.chat_modes.lock().await.iter().cloned().collect();
        assert_eq!(held, vec!["ask", "edit"]);
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn filing_keeps_the_modes_used_and_chat_and_the_next_one_starts_bare() {
        let (state, dir) = state("filed");
        say_something(&state).await;
        state.note_chat_mode("edit").await.unwrap();

        let filed = end_session_inner(&state, EndReason::Done, false).await.unwrap().unwrap();

        let used = state.store.lock().await.session_modes(filed.session_id).unwrap();
        assert_eq!(used, vec!["edit", "chat"]);
        assert!(state.chat_modes.lock().await.is_empty(), "the next conversation used none");

        say_something(&state).await;
        let next = end_session_inner(&state, EndReason::Done, false).await.unwrap().unwrap();
        let used = state.store.lock().await.session_modes(next.session_id).unwrap();
        assert_eq!(used, vec!["chat"]);
        let listed = state.store.lock().await.list_sessions(10, None).unwrap();
        let of = |id: i64| listed.iter().find(|s| s.id == id).unwrap().modes.clone();
        assert_eq!(of(filed.session_id), vec!["edit", "chat"]);
        assert_eq!(of(next.session_id), vec!["chat"]);
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn pressing_done_on_an_empty_conversation_forgets_the_modes_but_the_idle_timer_does_not()
    {
        let (state, dir) = state("empty");
        *state.conversation.lock().await = Some(Conversation::new("m"));
        state.note_chat_mode("ask").await.unwrap();

        assert!(end_session_inner(&state, EndReason::Idle, false).await.unwrap().is_none());
        assert_eq!(state.chat_modes.lock().await.len(), 1, "an idle tick is not starting over");

        assert!(end_session_inner(&state, EndReason::Done, false).await.unwrap().is_none());
        assert!(state.chat_modes.lock().await.is_empty());
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// Tell the window a conversation was filed.
///
/// Deliberately does **not** start reading it back. Digesting costs minutes of
/// a local model's time and produces ideas from the words; it begins only when
/// the person confirms it, from the waiting-to-be-read page. `extract_now` is
/// the one place that starts a drain.
fn announce_archived(app: &tauri::AppHandle, a: &Archived) {
    let _ = app.emit("session:archived", a.clone());
}

pub async fn is_session_idle(state: &AppState) -> bool {
    let (auto_file, timeout) = {
        let s = state.settings.lock().await;
        (s.auto_file, s.idle_timeout())
    };
    if !auto_file {
        // Filing is switched off: an unfinished conversation stays open until
        // the person says it is finished.
        return false;
    }
    state
        .session
        .lock()
        .await
        .as_ref()
        .map(|s| s.is_idle_after(chrono::Utc::now(), timeout))
        .unwrap_or(false)
}

/// Whether the current session has gone quiet long enough to be over.
#[tauri::command]
pub async fn session_idle(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(is_session_idle(&state).await)
}

/// The person's conversations. `kinds` is `"chat"` (the default), `"note"` (the
/// source sessions of notes: what waits to be read) or `"all"` (the places that
/// name where an idea came from, which may be either). A note's source session
/// is a log of what was mapped of it, never a conversation, so only a caller that
/// asks for it gets it.
#[tauri::command]
pub async fn list_sessions(
    state: State<'_, AppState>,
    folder: Option<i64>,
    kinds: Option<String>,
) -> Result<Vec<SessionSummary>, String> {
    let kinds = match kinds.as_deref() {
        None | Some("chat") => crate::store::Kinds::Chats,
        Some("note") => crate::store::Kinds::Notes,
        Some("all") => crate::store::Kinds::All,
        Some(other) => return Err(format!("{other:?} is not a kind of session")),
    };
    // Every one: a cap here hid conversations past the hundredth from the rail.
    state.store.lock().await.list_sessions_of(i64::MAX, folder, kinds).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn session_turns(
    state: State<'_, AppState>,
    session_id: i64,
) -> Result<Vec<StoredTurn>, String> {
    state.store.lock().await.turns(session_id).map_err(|e| e.to_string())
}

/// Current transcript. Milestone 2 hands this to the archiver; for now it makes
/// the chat-purity boundary inspectable from the UI.
#[tauri::command]
pub async fn transcript(state: State<'_, AppState>) -> Result<String, String> {
    Ok(state.conversation.lock().await.as_ref().map(|c| c.to_transcript()).unwrap_or_default())
}

/// Which provider is in use, if any.
#[tauri::command]
pub async fn active_provider(state: State<'_, AppState>) -> Result<Option<Selected>, String> {
    Ok(state.active.lock().await.as_ref().map(|a| Selected {
        kind: a.kind,
        label: a.kind.label().to_string(),
        model: a.model.clone(),
    }))
}

/// Extract ideas from one archived session.
///
/// Driven off the `sessions.extract_state` queue rather than fired once at
/// archive time, so a crash or a quit mid-extraction is recoverable: the session
/// stays `pending` and gets picked up next launch.
pub async fn extract_session_inner(
    app: &tauri::AppHandle,
    state: &AppState,
    session_id: i64,
) -> Result<usize, String> {
    let (extractor, provider_label, model) = {
        let guard = state.extractor.lock().await;
        let e = guard.as_ref().ok_or("no extraction model selected")?;
        (e.provider.clone(), e.label.clone(), e.model.clone())
    };

    // A conversation queued for a re-read is read whole, from the top — the
    // earlier read's results are still on disk and are not touched until this
    // read succeeds. A stopped or failed re-read therefore loses nothing.
    let (turns, partial, reread) = {
        let store = state.store.lock().await;
        let reread = store.is_reread_queued(session_id).unwrap_or(false);
        let all = store.verify_turns(session_id).map_err(|e| e.to_string())?;
        // Only the branch that was on screen is read; its forks are kept.
        let all =
            crate::journal::main_turns(all, &store.session_forks(session_id).unwrap_or_default());
        if reread {
            (all, false, true)
        } else {
            // A conversation continued after it was read is read from where the
            // last read stopped: what that read found stays, and the new turns
            // add to it.
            let read = store.digested_turns(session_id).unwrap_or(0).max(0) as usize;
            if read > 0 && read < all.len() {
                (all.into_iter().skip(read).collect::<Vec<_>>(), true, false)
            } else {
                (all, false, false)
            }
        }
    };

    let started = chrono::Utc::now();
    crate::llm::meter::reset();
    crate::llm::pulse::reset();
    state
        .store
        .lock()
        .await
        .set_extract_state(session_id, "extracting", None)
        .map_err(|e| e.to_string())?;

    set_running(
        app,
        state,
        Some(RunningExtraction {
            session_id,
            phase: crate::extract::Phase::Asking,
            started_at: started.to_rfc3339(),
            // Filled in by `set_running` from the drain's own position.
            index: 0,
            total: 0,
            // Likewise: `set_running` reads these from the running count.
            received: 0,
            quiet_ms: None,
        }),
    )
    .await;

    // Phase updates cross into a sync callback, so they go through a channel
    // rather than trying to await inside it.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let pump = {
        let app = app.clone();
        let handle = app.clone();
        tauri::async_runtime::spawn(async move {
            use tauri::Manager;
            // Phases arrive when they change, which during a long read is
            // almost never. The tick is what makes the screen move while a
            // single request is in flight: it re-reads how much has come back
            // and re-emits, so the difference between working and hung is
            // visible without waiting for the whole thing to finish.
            let mut tick = tokio::time::interval(std::time::Duration::from_millis(500));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                let phase = tokio::select! {
                    received = rx.recv() => match received {
                        Some(phase) => Some(phase),
                        None => break,
                    },
                    _ = tick.tick() => None,
                };
                let state = handle.state::<AppState>();
                let mut p = state.progress.lock().await;
                let Some(r) = p.running.as_mut() else { continue };
                if let Some(phase) = phase {
                    r.phase = phase;
                }
                (r.received, r.quiet_ms) = crate::llm::pulse::read();
                let snapshot = p.clone();
                drop(p);
                let _ = app.emit("extraction:progress", snapshot);
            }
        })
    };

    // The store lock is deliberately not held across this call — extraction can
    // take minutes on a local model, and holding it would freeze the whole app.
    // Hand the model the categories already in use so it reuses them instead of
    // coining a synonym for a subject it has seen before.
    let folder = state.store.lock().await.session_folder(session_id).ok();
    // Before the prompts are built, not after: `language_instruction()` is
    // read while each one is assembled.
    pin_language_for(state).await;
    let known = state.store.lock().await.tags_in(folder).unwrap_or_default();

    // Raced against the Stop button rather than left to run out. Waiting for
    // the read to finish made Stop mean "in a few minutes", and dropping the
    // future drops the request, which closes the connection — so the model
    // stops working too, not just this end listening.
    let on_phase = move |phase| {
        let _ = tx.send(phase);
    };
    let mut work = std::pin::pin!(crate::extract::run_with_progress(
        extractor.as_ref(),
        &turns,
        &known,
        &on_phase
    ));
    let result = loop {
        tokio::select! {
            r = &mut work => break Some(r),
            _ = tokio::time::sleep(std::time::Duration::from_millis(150)) => {
                if *state.stop_drain.lock().await {
                    break None;
                }
            }
        }
    };

    pump.abort();
    let seconds = (chrono::Utc::now() - started).num_seconds();
    let cost = crate::llm::meter::read();

    let Some(result) = result else {
        // Back to waiting, with no error: nothing went wrong, and nothing is
        // written — ideas are only saved once a read completes. A re-read goes
        // back to being a read conversation, still queued, still holding
        // everything its earlier read found; only a first read waits unread.
        if reread {
            let _ = state.store.lock().await.set_extract_state(session_id, "done", None);
            tracing::info!(
                session = session_id,
                seconds,
                "re-read stopped part way; earlier ideas kept"
            );
        } else {
            let _ = state.store.lock().await.set_extract_state(session_id, "pending", None);
            tracing::info!(session = session_id, seconds, "read stopped part way; left unread");
        }
        finish(
            app,
            state,
            LastExtraction {
                session_id,
                ideas: 0,
                dropped: 0,
                definitions: 0,
                drop_rate: 0.0,
                seconds,
                retried: false,
                cost,
                read_per_second: cost.read_per_second(),
                wrote_per_second: cost.wrote_per_second(),
                error: Some(STOPPED_READ.to_string()),
            },
        )
        .await;
        return Err(STOPPED_READ.to_string());
    };

    match result {
        Ok(extraction) => {
            let (kept, dropped) = (extraction.ideas.len(), extraction.rejected.len());
            tracing::info!(
                session = session_id,
                kept,
                dropped,
                drop_rate = extraction.drop_rate(),
                retried = extraction.retried,
                seconds,
                calls = cost.calls,
                read_tokens = cost.read_tokens,
                wrote_tokens = cost.wrote_tokens,
                read_per_second = cost.read_per_second(),
                wrote_per_second = cost.wrote_per_second(),
                "extracted"
            );
            // A re-read has now succeeded, so the new record can take over:
            // retire what the earlier read left (evidence, definitions, ideas
            // it no longer supports — archived, never deleted) just before the
            // new results are written. Doing it here rather than when the
            // re-read was queued is what makes a stop or a crash cost nothing.
            if reread {
                let _ = state.store.lock().await.clear_extraction(session_id);
            }
            reconcile_and_save(state, session_id, &extraction, &provider_label, &model)
                .await
                .map_err(|e| format!("saving ideas: {e}"))?;
            if reread {
                let _ = state.store.lock().await.set_reread_queued(session_id, false);
            }
            // What the person said their words mean, kept beside the ideas.
            // A failure here is logged, not fatal: the ideas are already saved.
            let definitions = extraction.definitions.len();
            if let Err(e) = state.store.lock().await.replace_definitions(
                session_id,
                &extraction.definitions,
                partial,
            ) {
                tracing::warn!(error = %e, "could not save definitions");
            }

            // A read of only the new turns names only them; the title the
            // whole conversation earned stays.
            if !partial && !extraction.title.is_empty() {
                let _ =
                    state.store.lock().await.set_session_title_ai(session_id, &extraction.title);
            }

            // The read's retrieval labels for what is in the conversation,
            // written whole on a full read — the newest read has seen all of
            // what the conversation now is. A failure is logged, not fatal.
            if !partial && !extraction.subtags.is_empty() {
                let subtags = normalize_subtags(&extraction.subtags);
                if let Err(e) = state.store.lock().await.set_session_subtags(session_id, &subtags) {
                    tracing::warn!(error = %e, "could not save subtags");
                }
            }

            finish(
                app,
                state,
                LastExtraction {
                    session_id,
                    ideas: kept,
                    dropped,
                    definitions,
                    drop_rate: extraction.drop_rate(),
                    seconds,
                    retried: extraction.retried,
                    cost,
                    read_per_second: cost.read_per_second(),
                    wrote_per_second: cost.wrote_per_second(),
                    error: None,
                },
            )
            .await;
            Ok(kept)
        }
        Err(e) => {
            // Which model refused, appended rather than prefixed so the error
            // kind still leads and can still be matched on. Without this the
            // stalled list says what went wrong but never who said it, which
            // is half the answer when several providers are configured.
            let msg = format!("{e} · {provider_label}/{model}");
            // Back to `pending`, not `failed` — a model that was merely unloaded
            // shouldn't cost the user their session permanently. A re-read that
            // failed stays a read conversation with its earlier ideas, still
            // queued, so a retry can pick it up.
            let state_name = if reread { "done" } else { "pending" };
            let _ = state.store.lock().await.set_extract_state(session_id, state_name, Some(&msg));
            finish(
                app,
                state,
                LastExtraction {
                    session_id,
                    ideas: 0,
                    dropped: 0,
                    definitions: 0,
                    drop_rate: 0.0,
                    seconds,
                    retried: false,
                    cost,
                    read_per_second: cost.read_per_second(),
                    wrote_per_second: cost.wrote_per_second(),
                    error: Some(msg.clone()),
                },
            )
            .await;
            Err(msg)
        }
    }
}

/// What a read ends with when Stop was pressed during it. Matched on, by the
/// drain and by the frontend, to tell a stop from a failure.
pub const STOPPED_READ: &str = "stopped before it finished";

/// How far through the queue a drain is, so progress is a fraction rather than
/// a spinner. Reset when a drain finishes.
async fn set_queue(state: &AppState, index: i64, total: i64) {
    let mut q = state.queue_progress.lock().await;
    *q = (index, total);
}

async fn set_running(app: &tauri::AppHandle, state: &AppState, running: Option<RunningExtraction>) {
    let (index, total) = *state.queue_progress.lock().await;
    // Read from the flag rather than remembered separately: it is the same
    // question, and two copies of it would eventually disagree.
    let stopping = *state.stop_drain.lock().await;
    let snapshot = {
        let mut p = state.progress.lock().await;
        let (received, quiet_ms) = crate::llm::pulse::read();
        p.running = running.map(|r| RunningExtraction { index, total, received, quiet_ms, ..r });
        p.pending = state.store.lock().await.diagnostics().map(|d| d.sessions_pending).unwrap_or(0);
        p.stopping = stopping;
        p.clone()
    };
    let _ = app.emit("extraction:progress", snapshot);
}

async fn finish(app: &tauri::AppHandle, state: &AppState, last: LastExtraction) {
    let stopping = *state.stop_drain.lock().await;
    let snapshot = {
        let mut p = state.progress.lock().await;
        p.running = None;
        p.last = Some(last);
        p.pending = state.store.lock().await.diagnostics().map(|d| d.sessions_pending).unwrap_or(0);
        p.stopping = stopping;
        p.clone()
    };
    let _ = app.emit("extraction:progress", snapshot);
}

#[tauri::command]
pub async fn extract_session(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: i64,
) -> Result<usize, String> {
    let _guard = state.drain_lock.lock().await;
    *state.stop_drain.lock().await = false;
    let n = extract_session_inner(&app, &state, session_id).await?;
    let _ = app.emit("ideas:changed", ());
    let _ = app.emit("notes:changed", ());
    Ok(n)
}

/// Run extraction now, rather than waiting for the queue.
///
/// Returns false if a run is already in flight — the common case being an
/// impatient second click, which should be a no-op rather than a second
/// concurrent decode competing for the same model.
#[tauri::command]
pub async fn extract_now(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<bool, String> {
    if state.progress.lock().await.running.is_some() {
        return Ok(false);
    }
    // Asking for it explicitly clears any waiting period, and any stop left
    // over from last time.
    state.retry_after.lock().await.clear();
    *state.stop_drain.lock().await = false;
    state.progress.lock().await.stopping = false;
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        use tauri::Manager;
        let state = handle.state::<AppState>();
        drain_pending_in(&handle, &state, folder).await;
    });
    Ok(true)
}

/// Why nothing is happening, when nothing appears to be happening.
///
/// A digest that has quietly stopped and a digest with nothing to do look the
/// same from outside. This is the difference: what failed, what it said, and
/// how long until it is tried again. The backoff in particular is invisible
/// otherwise — a conversation that failed twice is not tried for four
/// minutes, which from the button looks like the button not working.
#[tauri::command]
pub async fn extraction_trouble(
    state: State<'_, AppState>,
) -> Result<Vec<crate::store::Stalled>, String> {
    let mut stalled = state.store.lock().await.stalled().map_err(|e| e.to_string())?;
    let backoff = state.retry_after.lock().await;
    let now = chrono::Utc::now();
    for row in &mut stalled {
        if let Some((when, attempts)) = backoff.get(&row.session_id) {
            row.attempts = *attempts;
            row.retry_in_minutes = Some((*when - now).num_minutes().max(0));
        }
    }
    Ok(stalled)
}

/// What has come back over the wire lately, for the debug log in Settings.
#[tauri::command]
pub fn wire_log() -> crate::llm::wire::Snapshot {
    crate::llm::wire::snapshot()
}

/// The notes waiting to be read (each as its source session, titled by the
/// note), in the order they will be.
///
/// The queue is invisible otherwise: the count in the corner says how many are
/// waiting and nothing says *which*, so the only way to stop one being read is
/// to find it in the list and guess.
#[tauri::command]
pub async fn pending_sessions(
    state: State<'_, AppState>,
) -> Result<Vec<crate::store::SessionSummary>, String> {
    let store = state.store.lock().await;
    let ids = store.pending_extraction().map_err(|e| e.to_string())?;
    // Indexed once instead of a linear search through the whole list per pending id.
    let mut by_id: std::collections::HashMap<i64, crate::store::SessionSummary> = store
        .list_sessions_of(i64::MAX, None, crate::store::Kinds::Notes)
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|s| (s.id, s))
        .collect();
    Ok(ids.into_iter().filter_map(|id| by_id.remove(&id)).collect())
}

/// Conversations set aside before they were read.
///
/// Archiving is how a conversation is kept but not digested — the alternative
/// to deleting something whose ideas have not been made yet. They are shown
/// under Archived, and putting one back returns it to the list. Conversations
/// only: a note set aside is in the Notes list's set-aside view, and its hidden
/// source session is not a conversation to file.
#[tauri::command]
pub async fn archived_sessions(
    state: State<'_, AppState>,
) -> Result<Vec<crate::store::SessionSummary>, String> {
    let all = state.store.lock().await.list_sessions(i64::MAX, None).map_err(|e| e.to_string())?;
    Ok(all.into_iter().filter(|s| s.archived && s.extract_state != "done").collect())
}

/// Ideas a re-read left with no evidence, kept rather than deleted.
#[tauri::command]
pub async fn archived_ideas(
    state: State<'_, AppState>,
) -> Result<Vec<crate::store::ArchivedIdea>, String> {
    state.store.lock().await.archived_ideas().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn extraction_progress(state: State<'_, AppState>) -> Result<ExtractionProgress, String> {
    let mut p = state.progress.lock().await.clone();
    p.pending = state.store.lock().await.diagnostics().map(|d| d.sessions_pending).unwrap_or(0);
    Ok(p)
}

/// Work through every session awaiting extraction, oldest first.
///
/// `folder` limits it to one folder's conversations when given — the Read
/// button reads the folder it sits in, not every folder. A conversation queued
/// for a re-read is part of the queue and is read here too.
pub async fn drain_pending_in(app: &tauri::AppHandle, state: &AppState, folder: Option<i64>) {
    // Serialized: one extraction at a time, whoever asked for it.
    let _guard = state.drain_lock.lock().await;

    let pending = state.store.lock().await.pending_extraction_in(folder);
    let pending = match pending {
        Ok(p) => p,
        Err(e) => {
            tracing::error!(error = %e, "could not read extraction queue");
            return;
        }
    };
    if pending.is_empty() {
        return;
    }
    *state.stop_drain.lock().await = false;
    let total = pending.len() as i64;
    let now = chrono::Utc::now();
    for (i, id) in pending.into_iter().enumerate() {
        // A stop during a read ends that read too; see `extract_session_inner`.
        if *state.stop_drain.lock().await {
            tracing::info!("digest stopped between conversations");
            break;
        }
        set_queue(state, i as i64 + 1, total).await;
        // Skip anything still serving a backoff.
        if let Some((when, _)) = state.retry_after.lock().await.get(&id) {
            if now < *when {
                continue;
            }
        }

        match extract_session_inner(app, state, id).await {
            Ok(n) => {
                state.retry_after.lock().await.remove(&id);
                tracing::info!(session = id, ideas = n, "extraction complete");
                // Said per conversation, not once when the whole queue is done.
                // A digest that has been going for an hour showed nothing until
                // its last one landed — which from the Ideas tab looks exactly
                // like the ideas never arriving at all.
                let _ = app.emit("ideas:changed", ());
            }
            // Stopped, not failed: no backoff, and nothing after it is read.
            Err(e) if e == STOPPED_READ => break,
            Err(e) => {
                let mut backoff = state.retry_after.lock().await;
                let attempts = backoff.get(&id).map(|(_, n)| *n).unwrap_or(0) + 1;
                // 2, 4, 8 … capped at an hour. A model that is simply switched
                // off should not keep the machine busy.
                let wait = 2u32.saturating_pow(attempts.min(6)).min(60);
                backoff.insert(id, (now + chrono::TimeDelta::minutes(wait as i64), attempts));
                tracing::warn!(
                    session = id,
                    attempts,
                    retry_in_minutes = wait,
                    error = %e,
                    "extraction deferred"
                );
                // Only a provider that cannot be reached stops the queue —
                // there, every remaining conversation would fail the same way
                // and the backoff is the right place to wait.
                //
                // Anything else is about *this* conversation: a quote that
                // would not verify, output that would not parse, a length
                // limit. Stopping the whole drain for one of those meant a
                // single awkward conversation silently blocked every other
                // one behind it — which reads, from the outside, as reading
                // being broken altogether.
                if e.starts_with("provider unavailable") {
                    break;
                }
            }
        }
    }
    set_queue(state, 0, 0).await;
    *state.stop_drain.lock().await = false;
    // Emitted once more after the flags clear. `finish` had already said the
    // run was over — but with `stopping` still true, because the drain had not
    // wound down yet — and nothing else ever said it wasn't. The button reads
    // `disabled` off that snapshot, so it stayed dead until the app restarted,
    // and a queue with anything left in it sat there unread.
    {
        let mut p = state.progress.lock().await;
        p.stopping = false;
        p.pending = state.store.lock().await.diagnostics().map(|d| d.sessions_pending).unwrap_or(0);
        let snapshot = p.clone();
        drop(p);
        let _ = app.emit("extraction:progress", snapshot);
    }
    let _ = app.emit("ideas:changed", ());
    // Each note's idea count and state have moved with the read.
    let _ = app.emit("notes:changed", ());
    release_model_if_asked(state).await;

    // The drain changed what is in the pool. Re-check the ideas it touched
    // against the rest in the background, after the read itself is done.
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<AppState>();
        sweep_engine(&handle, &state, false, 30, None).await;
    });
}

/// Stop a running digest now. The conversation being read goes back to
/// waiting, unread, and nothing after it is started.
#[tauri::command]
pub async fn stop_digest(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    // Only when there is something to stop. The flags are cleared by the drain
    // as it winds down, so setting them with no drain running left them set
    // for the life of the app — and the button, which is disabled while a stop
    // is pending, never came back.
    if state.progress.lock().await.running.is_none() {
        // Nothing is running, but a stop asked for earlier may never have been
        // answered — a drain that died between setting the flag and its own
        // wind-down. Clearing it here is what lets the button come back
        // without needing a restart to do it.
        if state.progress.lock().await.stopping {
            *state.stop_drain.lock().await = false;
            let mut p = state.progress.lock().await;
            p.stopping = false;
            let snapshot = p.clone();
            drop(p);
            let _ = app.emit("extraction:progress", snapshot);
        }
        return Ok(());
    }
    *state.stop_drain.lock().await = true;
    // Cancel every model stream in flight right now. The extraction's own loop
    // also watches `stop_drain` and aborts its work future, but the reads that
    // happen after that — condensing replies, breaking paragraphs — run outside
    // that loop. They stream on tickets, so cancelling the tickets is what
    // makes Stop land immediately instead of letting the current call finish.
    crate::llm::cancel::stop_all();
    // Emitted with the flag set, so the button can say a stop is coming. It
    // used to send the snapshot back unchanged, which told the screen nothing
    // had happened — which is exactly what pressing it looked like.
    let mut snapshot = state.progress.lock().await.clone();
    snapshot.stopping = true;
    state.progress.lock().await.stopping = true;
    let _ = app.emit("extraction:progress", snapshot);
    Ok(())
}

/// Put the embedded model down once there is nothing left to read.
///
/// This is where `keep_in_memory` finally means something. It runs after the
/// queue is drained rather than when Done is pressed, because Done is
/// immediately followed by an extraction that would only load it again —
/// several gigabytes off disk to do the work we were already doing.
async fn release_model_if_asked(state: &AppState) {
    if state.settings.lock().await.runtime.keep_in_memory {
        return;
    }
    let mut embedded = state.embedded.lock().await;
    if embedded.is_running() {
        tracing::info!("releasing the embedded model — keep in memory is off");
        if let Err(e) = embedded.stop() {
            tracing::warn!(error = %e, "failed to release the embedded model");
        }
    }
}

#[tauri::command]
pub async fn ideas(
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<Vec<StoredIdea>, String> {
    state.store.lock().await.ideas(folder).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn diagnostics(state: State<'_, AppState>) -> Result<Diagnostics, String> {
    state.store.lock().await.diagnostics().map_err(|e| e.to_string())
}

/// The archived conversation, split around one quote.
///
/// Errors rather than guessing if the stored offsets no longer select the
/// stored text — see `Store::source_view`.
#[tauri::command]
pub async fn source_view(
    state: State<'_, AppState>,
    evidence_id: i64,
) -> Result<SourceView, String> {
    state.store.lock().await.source_view(evidence_id).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- dictation

#[derive(Serialize, Clone)]
pub struct SpeechModelStatus {
    pub installed: bool,
    /// Roughly what the first-run download costs, so the user can decide.
    pub download_mb: u32,
}

#[tauri::command]
pub async fn speech_model_status(state: State<'_, AppState>) -> Result<SpeechModelStatus, String> {
    Ok(SpeechModelStatus { installed: state.models.is_installed(), download_mb: 488 })
}

/// Download the speech models if they aren't already present.
///
/// Blocking work on a worker thread — half a gigabyte of download and a bzip2
/// unpack would otherwise stall the async runtime the chat is streaming on.
#[tauri::command]
pub async fn download_speech_model(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if state.models.is_installed() {
        return Ok(());
    }
    let models = Models::new(app.path().app_data_dir().map_err(|e| e.to_string())?.as_path());
    let emitter = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        models.ensure(&move |p: DownloadProgress| {
            let _ = emitter.emit("speech:download", p);
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    let _ = app.emit("speech:ready", ());
    Ok(())
}

#[tauri::command]
pub async fn start_dictation(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    if state.dictation.lock().await.is_some() {
        return Ok(());
    }
    if !state.models.is_installed() {
        return Err("speech model not downloaded yet".into());
    }
    let paths = state.models.paths();

    let emitter = app.clone();
    let handle = tauri::async_runtime::spawn_blocking(move || {
        Dictation::start(
            paths,
            Arc::new(move |event| match event {
                // Phrases land in the composer, never straight into the
                // conversation. Transcription errors would otherwise become
                // evidence errors that look authoritative — the one failure the
                // verifier cannot catch. The user stays the last check.
                SttEvent::Phrase(text) => {
                    let _ = emitter.emit("dictation:phrase", text);
                }
                SttEvent::Speaking(on) => {
                    let _ = emitter.emit("dictation:speaking", on);
                }
                SttEvent::Error(e) => {
                    let _ = emitter.emit("dictation:error", e);
                }
            }),
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;

    *state.dictation.lock().await = Some(handle);
    Ok(())
}

#[tauri::command]
pub async fn stop_dictation(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(d) = state.dictation.lock().await.take() {
        // Blocking join, but only for as long as one in-flight segment takes.
        tauri::async_runtime::spawn_blocking(move || d.stop()).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub async fn dictation_active(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(state.dictation.lock().await.is_some())
}

/// Fold one session's extracted ideas into the existing graph.
///
/// Each idea is embedded, shortlisted against what is already there, and
/// adjudicated. Most turn out to be new — the shortlist is usually empty, and
/// then no model call happens at all.
///
/// A failure here must not lose the session: on error the session stays
/// `pending` and is retried, rather than being marked done with nothing saved.
async fn reconcile_and_save(
    state: &AppState,
    session_id: i64,
    extraction: &crate::extract::Extraction,
    provider: &str,
    model: &str,
) -> Result<(), String> {
    // Every idea, including ones an edit or a model change left vectorless.
    backfill_embeddings(state).await;

    // Embed every claim in one batch, off the async runtime — ONNX inference is
    // blocking work and would otherwise stall the chat stream.
    let claims: Vec<String> = extraction.ideas.iter().map(|i| i.raw.claim.clone()).collect();
    let vectors = claim_vectors(state, &claims).await?;

    let adjudicator = {
        let guard = state.extractor.lock().await;
        guard.as_ref().ok_or("no extraction model selected")?.provider.clone()
    };

    // Held once for the whole extraction instead of being re-read and unpacked
    // for every idea. Decisions below fold new and rewritten ideas back in, so
    // later ideas in this same session still compare against them.
    let mut pool = state.store.lock().await.engine_pool(None).map_err(|e| e.to_string())?;

    for (idea, vector) in extraction.ideas.iter().zip(vectors) {
        // The same idea said again — same claim or same name — joins the one
        // already there, with no model asked. Otherwise a repeat depends on
        // the two judges both agreeing, and a second node for one thought is
        // what the map showed when they did not.
        let same = state
            .store
            .lock()
            .await
            .same_idea(&idea.raw.claim, &idea.raw.title)
            .map_err(|e| e.to_string())?;

        // The engine only runs for an idea with a vector and enough words to
        // be a claim; a fragment or a vectorless idea stays separate.
        let mut outcome = reconcile::Outcome::default();
        let decision = match (&vector, same) {
            (_, Some(idea_id)) => reconcile::Decision::Attach { idea_id, confidence: 1.0 },
            (Some(vector), None) if !reconcile::is_fragment(&idea.raw.claim) => {
                let candidates = reconcile::recall::recall(
                    &idea.raw.claim,
                    vector,
                    &pool,
                    chrono::Utc::now(),
                    // A new idea has no settled pairs yet; nothing to skip.
                    &|_| false,
                );
                let nli = {
                    let mut guard = nli_ready(state).await;
                    match guard.as_mut() {
                        Some(g) => nli_votes(g, &idea.raw.claim, &candidates),
                        None => vec![None; candidates.len()],
                    }
                };
                let judged =
                    reconcile::judge(adjudicator.as_ref(), &idea.raw.claim, &candidates, &nli)
                        .await;
                outcome = reconcile::outcome(&judged);
                outcome.primary.clone()
            }
            // No vectors, so nothing to shortlist against: kept separate, the
            // same safe direction, and merged by the desktop at sync.
            _ => reconcile::Decision::New { related: Vec::new() },
        };

        if !matches!(decision, reconcile::Decision::New { .. })
            || !outcome.contradictions.is_empty()
            || !outcome.walkbacks.is_empty()
            || !outcome.reviews.is_empty()
        {
            tracing::info!(
                claim = %idea.raw.claim,
                ?decision,
                contradictions = outcome.contradictions.len(),
                walkbacks = outcome.walkbacks.len(),
                reviews = outcome.reviews.len(),
                "reconciled"
            );
        }

        let mut store = state.store.lock().await;
        let idea_id = store
            .apply_decision(session_id, idea, &decision, provider, model)
            .map_err(|e| e.to_string())?;

        // An attach or rewrite is recorded so it can be taken apart again. The
        // exact-match shortcut landed on a node the same way, so it is recorded
        // too; only it carries no vote of its own.
        let recorded = match (same, &decision) {
            (Some(_), _) => Some(("duplicate", 1.0, "[]".to_string(), None)),
            (None, reconcile::Decision::Attach { confidence, .. }) => Some((
                "duplicate",
                *confidence,
                outcome.merge_votes.clone().unwrap_or_else(|| "[]".to_string()),
                None,
            )),
            (None, reconcile::Decision::Rewrite { confidence, .. }) => Some((
                "refines",
                *confidence,
                outcome.merge_votes.clone().unwrap_or_else(|| "[]".to_string()),
                store.last_revision_id(idea_id).map_err(|e| e.to_string())?,
            )),
            _ => None,
        };
        if let Some((verdict, confidence, votes, revision_id)) = recorded {
            let evidence = store.last_evidence_id(idea_id).map_err(|e| e.to_string())?;
            store
                .record_attach(
                    idea_id,
                    &idea.raw.claim,
                    &idea.raw.title,
                    &idea.raw.tag,
                    evidence,
                    revision_id,
                    verdict,
                    confidence,
                    &votes,
                )
                .map_err(|e| e.to_string())?;
        }

        for (other, confidence, reason) in &outcome.contradictions {
            if *other == idea_id {
                continue;
            }
            store
                .record_relation(idea_id, *other, "contradicts", *confidence, reason.as_deref())
                .map_err(|e| e.to_string())?;
        }

        for (other, confidence, reason) in &outcome.walkbacks {
            if *other == idea_id {
                continue;
            }
            let reasoning = format!(
                "{}{}",
                reconcile::WALKBACK_MARK,
                reason.as_deref().unwrap_or("softened an earlier claim")
            );
            store
                .record_relation(idea_id, *other, "related", *confidence, Some(&reasoning))
                .map_err(|e| e.to_string())?;
        }

        for (other, verdict, confidence, reason, merged_claim, votes) in &outcome.reviews {
            if *other == idea_id {
                continue;
            }
            let kind = match verdict {
                reconcile::Verdict::Duplicate => "duplicate",
                reconcile::Verdict::Refines => "refines",
                reconcile::Verdict::Contradicts => "contradicts",
                reconcile::Verdict::Walkback => continue,
                reconcile::Verdict::Distinct => continue,
            };
            store
                .queue_review(
                    idea_id,
                    *other,
                    kind,
                    *confidence,
                    reason.as_deref(),
                    merged_claim.as_deref(),
                    votes,
                )
                .map_err(|e| e.to_string())?;
        }

        // Only a brand-new idea was compared against the rest; an attach or
        // rewrite landed on an existing idea that was never itself re-checked.
        if matches!(decision, reconcile::Decision::New { .. }) {
            store
                .mark_engine_checked(idea_id, reconcile::ENGINE_VERSION)
                .map_err(|e| e.to_string())?;
        }

        // A rewritten claim needs a fresh vector; a new one needs its first.
        match &decision {
            reconcile::Decision::Attach { .. } => {}
            reconcile::Decision::Rewrite { new_claim, .. } => {
                let claim = new_claim.clone();
                drop(store);
                let mut guard = state.embedder.lock().await;
                if let Some(e) = guard.as_mut() {
                    if let Ok(v) = e.embed_one(&claim) {
                        let _ = state.store.lock().await.set_embedding(idea_id, &v);
                        pool.retain(|p| p.id != idea_id);
                        pool.push(PoolIdea {
                            id: idea_id,
                            claim,
                            title: idea.raw.title.clone(),
                            created_at: chrono::Utc::now().to_rfc3339(),
                            vec: v,
                        });
                    }
                }
            }
            _ => {
                if let Some(vector) = &vector {
                    store.set_embedding(idea_id, vector).map_err(|e| e.to_string())?;
                    pool.retain(|p| p.id != idea_id);
                    pool.push(PoolIdea {
                        id: idea_id,
                        claim: idea.raw.claim.clone(),
                        title: idea.raw.title.clone(),
                        created_at: chrono::Utc::now().to_rfc3339(),
                        vec: vector.clone(),
                    });
                }
            }
        }
    }

    // Rejected ideas are recorded separately: the drop rate is only honest if
    // the failures are kept.
    state.store.lock().await.save_rejections(session_id, extraction).map_err(|e| e.to_string())?;

    if !*state.stop_drain.lock().await {
        condense_replies(state, session_id, adjudicator.as_ref(), model).await;
    }
    if !*state.stop_drain.lock().await {
        break_paragraphs(state, session_id, adjudicator.as_ref(), model).await;
    }
    Ok(())
}

/// One vector per claim, embedded in a single batch off the async runtime —
/// ONNX inference is blocking work and would otherwise stall the chat stream.
#[cfg(not(target_os = "android"))]
async fn claim_vectors(
    state: &AppState,
    claims: &[String],
) -> Result<Vec<Option<Vec<f32>>>, String> {
    if claims.is_empty() {
        return Ok(Vec::new());
    }
    let mut guard = state.embedder.lock().await;
    if guard.is_none() {
        let cache = state.embed_cache_dir.clone();
        *guard = Some(
            tauri::async_runtime::spawn_blocking(move || Embedder::load(&cache))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?,
        );
    }
    let embedder = guard.as_mut().expect("just loaded");
    Ok(embedder.embed(claims).map_err(|e| e.to_string())?.into_iter().map(Some).collect())
}

/// None on the phone, one per claim so every idea is still saved. See
/// `embed::Embedder`.
#[cfg(target_os = "android")]
async fn claim_vectors(
    _state: &AppState,
    claims: &[String],
) -> Result<Vec<Option<Vec<f32>>>, String> {
    Ok(vec![None; claims.len()])
}

/// The NLI judge, loaded if it is not yet.
///
/// On a load failure the guard comes back still `None` and a warning is logged;
/// callers then run with only the language model, and the policy never
/// auto-applies anything. The phone's `Nli` stub always fails this way.
async fn nli_ready(
    state: &AppState,
) -> Option<tokio::sync::MutexGuard<'_, Option<crate::embed::nli::Nli>>> {
    let mut guard = state.nli.lock().await;
    if guard.is_none() {
        let cache = state.embed_cache_dir.clone();
        let loaded =
            tauri::async_runtime::spawn_blocking(move || crate::embed::nli::Nli::load(&cache))
                .await;
        match loaded {
            Ok(Ok(model)) => *guard = Some(model),
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "could not load the NLI judge; one judge only")
            }
            Err(e) => tracing::warn!(error = %e, "NLI load task failed; one judge only"),
        }
    }
    Some(guard)
}

/// One NLI vote per candidate, `None` where the local judge is absent or fails.
///
/// Both directions are scored — premise and hypothesis swapped — because NLI is
/// directional. On a scoring failure the whole batch is `None`, the same as no
/// judge at all.
fn nli_votes(
    nli: &mut Option<crate::embed::nli::Nli>,
    new_claim: &str,
    candidates: &[reconcile::Candidate],
) -> Vec<Option<reconcile::policy::Vote>> {
    let Some(model) = nli.as_mut() else {
        return vec![None; candidates.len()];
    };
    if candidates.is_empty() {
        return Vec::new();
    }
    let mut pairs: Vec<(String, String)> = Vec::with_capacity(candidates.len() * 2);
    for cand in candidates {
        pairs.push((cand.claim.clone(), new_claim.to_string()));
        pairs.push((new_claim.to_string(), cand.claim.clone()));
    }
    let scored = tokio::task::block_in_place(|| model.score(&pairs));
    match scored {
        Ok(scores) => candidates
            .iter()
            .enumerate()
            .map(|(i, _)| Some(reconcile::policy::nli_vote(scores[2 * i], scores[2 * i + 1])))
            .collect(),
        Err(e) => {
            tracing::warn!(error = %e, "NLI scoring failed; one judge only");
            vec![None; candidates.len()]
        }
    }
}

/// Every idea needs a vector to be found: edited and reverted ideas lose theirs,
/// and a new embedding model invalidates all of them.
#[cfg(not(target_os = "android"))]
async fn backfill_embeddings(state: &AppState) {
    let missing = match state.store.lock().await.ideas_needing_embedding() {
        Ok(m) => m,
        Err(e) => {
            tracing::warn!(error = %e, "could not list ideas needing embeddings");
            return;
        }
    };
    if missing.is_empty() {
        return;
    }
    let mut guard = state.embedder.lock().await;
    if guard.is_none() {
        let cache = state.embed_cache_dir.clone();
        match tauri::async_runtime::spawn_blocking(move || Embedder::load(&cache)).await {
            Ok(Ok(e)) => *guard = Some(e),
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "could not load the embedder; ideas left unembedded");
                return;
            }
            Err(e) => {
                tracing::warn!(error = %e, "embedder load task failed");
                return;
            }
        }
    }
    let embedder = guard.as_mut().expect("just loaded");
    for chunk in missing.chunks(64) {
        let claims: Vec<String> = chunk.iter().map(|(_, c)| c.clone()).collect();
        let vectors = match embedder.embed(&claims) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!(error = %e, "could not embed claims");
                break;
            }
        };
        for ((id, _), vec) in chunk.iter().zip(vectors) {
            let _ = state.store.lock().await.set_embedding(*id, &vec);
        }
    }
}

/// The phone never embeds; ideas are embedded on the desktop at sync.
#[cfg(target_os = "android")]
async fn backfill_embeddings(_state: &AppState) {}

/// Work out where the paragraphs go in a long turn, after the fact.
///
/// Best-effort, like condensing: a failure leaves the turn as one block, which
/// is exactly the state it is in now and which everything already renders.
///
/// Nothing here writes to the turn. The model returns quoted openings, they
/// are located in the text by search, and only offsets survive — so the worst
/// this can do is lay a turn out badly, never move a highlight off the words
/// it belongs to.
async fn break_paragraphs(
    state: &AppState,
    session_id: i64,
    model: &dyn IdeaExtractor,
    model_name: &str,
) {
    let long = match state
        .store
        .lock()
        .await
        .turns_needing_paragraphs(session_id, crate::extract::paragraphs::WORTH_BREAKING)
    {
        Ok(t) if !t.is_empty() => t,
        _ => return,
    };

    let input: Vec<(i64, String)> = long.iter().map(|(_, ord, t)| (*ord, t.clone())).collect();
    let found = match crate::extract::paragraphs::run(model, &input).await {
        Ok(f) => f,
        Err(e) => {
            tracing::warn!(error = %e, "could not find paragraph breaks; leaving the text as one block");
            return;
        }
    };

    let store = state.store.lock().await;
    for b in found {
        let Some((turn_id, _, text)) = long.iter().find(|(_, ord, _)| *ord == b.turn) else {
            continue;
        };
        let offsets = crate::extract::paragraphs::locate(text, &b.breaks);
        // Written even when empty, so a turn that is genuinely one thought is
        // not asked about again on every later run.
        let _ = store.set_paragraphs(*turn_id, &offsets, model_name);
    }
}

/// Settle a contradiction the map has drawn.
///
/// The person, not the model, decides these. Reconciliation is good at
/// noticing that two claims cannot both stand and has no way at all to know
/// which one the person still believes — so the honest thing is to say so and
/// let them settle it, rather than picking one quietly.
#[tauri::command]
pub async fn resolve_relation(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    relation_id: i64,
    note: Option<String>,
) -> Result<(), String> {
    let note = note.as_deref().map(str::trim).filter(|n| !n.is_empty());
    state.store.lock().await.resolve_relation(relation_id, note).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Take a settled contradiction back.
///
/// Settling was a judgement, and this undoes the judgement. The link is drawn
/// again on the map and comes back to the idea's file, where the same three
/// answers are offered once more.
#[tauri::command]
pub async fn unresolve_relation(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    relation_id: i64,
) -> Result<(), String> {
    state.store.lock().await.unresolve_relation(relation_id).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Re-check saved ideas against the rest with the current engine. Never merges
/// two saved nodes by itself: a match that both judges agree on is queued for
/// review all the same. Agreed contradictions are linked (a link is cheap to
/// settle and changes no idea).
pub async fn sweep_engine(
    app: &tauri::AppHandle,
    state: &AppState,
    all: bool,
    limit: i64,
    folder: Option<i64>,
) {
    {
        let mut busy = state.engine_busy.lock().await;
        if *busy {
            return;
        }
        *busy = true;
    }
    // Reset on every path out of the sweep, including the early returns.
    sweep_engine_inner(app, state, all, limit, folder).await;
    *state.engine_busy.lock().await = false;
}

async fn sweep_engine_inner(
    app: &tauri::AppHandle,
    state: &AppState,
    all: bool,
    limit: i64,
    folder: Option<i64>,
) {
    backfill_embeddings(state).await;

    let since = if all {
        "0000".to_string()
    } else {
        (chrono::Utc::now() - chrono::Duration::days(14)).to_rfc3339()
    };
    let ids = match state.store.lock().await.ideas_for_sweep(
        reconcile::ENGINE_VERSION,
        &since,
        limit,
        folder,
        all,
    ) {
        Ok(ids) => ids,
        Err(e) => {
            tracing::warn!(error = %e, "could not list ideas for the engine sweep");
            return;
        }
    };
    if ids.is_empty() {
        return;
    }

    let adjudicator = {
        let guard = state.extractor.lock().await;
        match guard.as_ref() {
            Some(e) => e.provider.clone(),
            None => return,
        }
    };

    let pool = match state.store.lock().await.engine_pool(folder) {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(error = %e, "could not read the engine pool for the sweep");
            return;
        }
    };

    let (mut checked, mut linked, mut queued) = (0usize, 0usize, 0usize);

    for id in ids {
        if *state.stop_drain.lock().await {
            break;
        }
        let Some(entry) = pool.iter().find(|p| p.id == id) else {
            continue;
        };
        let claim = entry.claim.clone();
        let vector = entry.vec.clone();

        if reconcile::is_fragment(&claim) {
            let _ = state.store.lock().await.mark_engine_checked(id, reconcile::ENGINE_VERSION);
            checked += 1;
            continue;
        }

        // The recall skips the idea itself; pairs a person already settled are
        // dropped afterward, under one lock.
        let candidates =
            reconcile::recall::recall(&claim, &vector, &pool, chrono::Utc::now(), &|other| {
                other == id
            });
        let candidates: Vec<reconcile::Candidate> = {
            let store = state.store.lock().await;
            candidates
                .into_iter()
                .filter(|c| !store.pair_settled(id, c.idea_id).unwrap_or(false))
                .collect()
        };
        if candidates.is_empty() {
            let _ = state.store.lock().await.mark_engine_checked(id, reconcile::ENGINE_VERSION);
            checked += 1;
            continue;
        }

        let nli = {
            let mut guard = nli_ready(state).await;
            match guard.as_mut() {
                Some(g) => nli_votes(g, &claim, &candidates),
                None => vec![None; candidates.len()],
            }
        };
        let judged = reconcile::judge(adjudicator.as_ref(), &claim, &candidates, &nli).await;
        let outcome = reconcile::outcome(&judged);

        let mut store = state.store.lock().await;
        for (other, confidence, reason) in &outcome.contradictions {
            if *other == id {
                continue;
            }
            if store
                .record_relation(id, *other, "contradicts", *confidence, reason.as_deref())
                .is_ok()
            {
                linked += 1;
            }
        }
        for (other, confidence, reason) in &outcome.walkbacks {
            if *other == id {
                continue;
            }
            let reasoning = format!(
                "{}{}",
                reconcile::WALKBACK_MARK,
                reason.as_deref().unwrap_or("softened an earlier claim")
            );
            if store.record_relation(id, *other, "related", *confidence, Some(&reasoning)).is_ok() {
                linked += 1;
            }
        }
        if let reconcile::Decision::Attach { idea_id, confidence }
        | reconcile::Decision::Rewrite { idea_id, confidence, .. } = &outcome.primary
        {
            if *idea_id != id {
                let (verdict, merged) = match &outcome.primary {
                    reconcile::Decision::Rewrite { new_claim, .. } => {
                        ("refines", Some(new_claim.as_str()))
                    }
                    _ => ("duplicate", None),
                };
                let votes = outcome.merge_votes.as_deref().unwrap_or("[]");
                if store
                    .queue_review(id, *idea_id, verdict, *confidence, None, merged, votes)
                    .is_ok()
                {
                    queued += 1;
                }
            }
        }
        for (other, verdict, confidence, reason, merged_claim, votes) in &outcome.reviews {
            if *other == id {
                continue;
            }
            let kind = match verdict {
                reconcile::Verdict::Duplicate => "duplicate",
                reconcile::Verdict::Refines => "refines",
                reconcile::Verdict::Contradicts => "contradicts",
                reconcile::Verdict::Walkback => continue,
                reconcile::Verdict::Distinct => continue,
            };
            if store
                .queue_review(
                    id,
                    *other,
                    kind,
                    *confidence,
                    reason.as_deref(),
                    merged_claim.as_deref(),
                    votes,
                )
                .is_ok()
            {
                queued += 1;
            }
        }
        let _ = store.mark_engine_checked(id, reconcile::ENGINE_VERSION);
        checked += 1;
    }

    if linked > 0 || queued > 0 {
        let _ = app.emit("ideas:changed", ());
        let _ = app.emit("review:changed", ());
    }
    tracing::info!(checked, linked, queued, "engine sweep");
}

/// Open review items, newest first, for the human queue.
#[tauri::command]
pub async fn list_review(state: State<'_, AppState>) -> Result<Vec<ReviewItem>, String> {
    state.store.lock().await.list_review().map_err(|e| e.to_string())
}

/// Settle one review: accepted pairs merge or link, rejected pairs stay apart.
#[tauri::command]
pub async fn decide_review(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: i64,
    accept: bool,
) -> Result<(), String> {
    let mut store = state.store.lock().await;
    let accepted = store.decide_review(id, accept).map_err(|e| e.to_string())?;
    if let Some((a, b, kind, merged_claim)) = accepted {
        match kind.as_str() {
            "contradicts" => {
                store.record_relation(a, b, "contradicts", 1.0, None).map_err(|e| e.to_string())?;
            }
            "duplicate" | "refines" => {
                let (kept, absorbed) = if a < b { (a, b) } else { (b, a) };
                let new_claim = if kind == "refines" { merged_claim.as_deref() } else { None };
                store
                    .merge_ideas(kept, absorbed, new_claim, &kind, 1.0, "[]")
                    .map_err(|e| e.to_string())?;
            }
            _ => {}
        }
    }
    drop(store);
    let _ = app.emit("ideas:changed", ());
    let _ = app.emit("review:changed", ());
    Ok(())
}

/// Merges that can still be undone, newest first.
#[tauri::command]
pub async fn list_merges(state: State<'_, AppState>, limit: i64) -> Result<Vec<MergeItem>, String> {
    state.store.lock().await.list_merges(limit).map_err(|e| e.to_string())
}

/// Take a merge apart and re-embed what comes back, so it can be found again.
#[tauri::command]
pub async fn undo_merge(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    id: i64,
) -> Result<i64, String> {
    let restored = {
        let mut store = state.store.lock().await;
        store.undo_merge(id).map_err(|e| e.to_string())?
    };
    // Best effort: a restored idea that cannot be embedded is still restored.
    if let Ok((claim, _)) = state.store.lock().await.idea_claim(restored) {
        if let Some(mut guard) = embedder_ready(&state).await {
            if let Some(e) = guard.as_mut() {
                if let Ok(v) = e.embed_one(&claim) {
                    let _ = state.store.lock().await.set_embedding(restored, &v);
                }
            }
        }
    }
    let _ = app.emit("ideas:changed", ());
    Ok(restored)
}

/// Re-check saved ideas with the current engine, in the background.
#[tauri::command]
pub async fn engine_sweep(
    app: tauri::AppHandle,
    _state: State<'_, AppState>,
    all: bool,
    folder: Option<i64>,
) -> Result<(), String> {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = handle.state::<AppState>();
        sweep_engine(&handle, &state, all, if all { 100000 } else { 200 }, folder).await;
    });
    Ok(())
}

/// Why two ideas cannot both stand, for the settling view.
///
/// Longer than the one-line reason reconciliation records: that one is sized
/// for a hover, and settling a pair means deciding which of your own sentences
/// survives. So the extraction model is asked once — given both claims, the
/// words each was said in, and the short reason if there is one — for a
/// paragraph naming where exactly they collide, and the answer is kept on the
/// link. The short reason is shown meanwhile, and stands if there is no model.
#[tauri::command]
pub async fn explain_contradiction(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    relation_id: i64,
) -> Result<String, String> {
    let (a, b, reasoning, said_a, said_b) = {
        let store = state.store.lock().await;
        if let Some(long) = store
            .contradiction_explanation(relation_id)
            .map_err(|e| e.to_string())?
            .filter(|t| !t.trim().is_empty())
        {
            return Ok(long);
        }
        let (a, b, reasoning) = store.contradiction_pair(relation_id).map_err(|e| e.to_string())?;
        let (ia, ib) = store.relation_ideas(relation_id).map_err(|e| e.to_string())?;
        let said_a = store.first_quote(ia).map_err(|e| e.to_string())?;
        let said_b = store.first_quote(ib).map_err(|e| e.to_string())?;
        (a, b, reasoning.filter(|r| !r.trim().is_empty()), said_a, said_b)
    };

    // Without a model the short reason is still better than nothing.
    let model = {
        let guard = state.extractor.lock().await;
        match guard.as_ref() {
            Some(m) => m.provider.clone(),
            None => return reasoning.ok_or_else(|| "no extraction model selected".into()),
        }
    };
    let side_a = crate::extract::clash::Side { claim: &a, said: said_a.as_deref() };
    let side_b = crate::extract::clash::Side { claim: &b, said: said_b.as_deref() };
    let why =
        match crate::extract::clash::run(model.as_ref(), &side_a, &side_b, reasoning.as_deref())
            .await
        {
            Ok(why) if !why.is_empty() => why,
            Ok(_) | Err(_) if reasoning.is_some() => return Ok(reasoning.unwrap_or_default()),
            Ok(_) => return Err("the model could not say what the conflict is".into()),
            Err(e) => return Err(e.to_string()),
        };

    {
        let mut store = state.store.lock().await;
        store.set_contradiction_explanation(relation_id, &why).map_err(|e| e.to_string())?;
        // The one-line reason the map's hover shows, for links drawn without.
        if reasoning.is_none() {
            let _ = store.set_relation_reasoning(relation_id, &why);
        }
    }
    let _ = app.emit("ideas:changed", ());
    Ok(why)
}

/// The contradiction's explanation, asked again and a little more fully.
///
/// The first account is sized to settle the pair; this one walks the same
/// collision through step by step for someone who read the short one and
/// still cannot see it. Plain words and no verdict — the deeper account is
/// for understanding, not for deciding. Replaces the kept explanation, so
/// reopening the window shows the fuller one.
#[tauri::command]
pub async fn deepen_contradiction(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    relation_id: i64,
) -> Result<String, String> {
    let (a, b, current, said_a, said_b) = {
        let store = state.store.lock().await;
        let current = store
            .contradiction_explanation(relation_id)
            .map_err(|e| e.to_string())?
            .filter(|t| !t.trim().is_empty())
            .or_else(|| {
                store
                    .contradiction_pair(relation_id)
                    .ok()
                    .and_then(|(_, _, r)| r.filter(|r| !r.trim().is_empty()))
            })
            .ok_or_else(|| "there is no explanation to go deeper from yet".to_string())?;
        let (a, b, _) = store.contradiction_pair(relation_id).map_err(|e| e.to_string())?;
        let (ia, ib) = store.relation_ideas(relation_id).map_err(|e| e.to_string())?;
        let said_a = store.first_quote(ia).map_err(|e| e.to_string())?;
        let said_b = store.first_quote(ib).map_err(|e| e.to_string())?;
        (a, b, current, said_a, said_b)
    };
    let model = {
        let guard = state.extractor.lock().await;
        guard
            .as_ref()
            .map(|m| m.provider.clone())
            .ok_or_else(|| "no extraction model selected".to_string())?
    };
    let side_a = crate::extract::clash::Side { claim: &a, said: said_a.as_deref() };
    let side_b = crate::extract::clash::Side { claim: &b, said: said_b.as_deref() };
    let why =
        match crate::extract::clash::run_deep(model.as_ref(), &side_a, &side_b, &current).await {
            Ok(why) if !why.is_empty() => why,
            Ok(_) => return Err("the model had nothing more to say about it".into()),
            Err(e) => return Err(e.to_string()),
        };
    {
        let mut store = state.store.lock().await;
        store.set_contradiction_explanation(relation_id, &why).map_err(|e| e.to_string())?;
    }
    let _ = app.emit("ideas:changed", ());
    Ok(why)
}

/// Add to one side of a contradiction instead of rewriting it, and settle it.
///
/// The claim stays as it was said, so its quote still matches; what the
/// person adds is kept beside it and shown in brackets wherever it is listed.
#[tauri::command]
pub async fn amend_idea(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    idea_id: i64,
    text: String,
    relation_id: Option<i64>,
) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("nothing to add".into());
    }
    {
        let mut store = state.store.lock().await;
        store.add_addendum(idea_id, text, "reword", relation_id).map_err(|e| e.to_string())?;
        if let Some(rel) = relation_id {
            store.resolve_relation(rel, None).map_err(|e| e.to_string())?;
        }
    }
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Reword an idea by hand.
#[tauri::command]
pub async fn edit_idea(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    idea_id: i64,
    claim: String,
) -> Result<(), String> {
    state.store.lock().await.set_claim(idea_id, &claim).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Shorten the answers in a session, after the fact.
///
/// Best-effort: a failure here leaves the full answers readable, which is the
/// state everything already handles. It must not fail the extraction that
/// produced the ideas.
async fn condense_replies(
    state: &AppState,
    session_id: i64,
    model: &dyn IdeaExtractor,
    model_name: &str,
) {
    let pending = match state.store.lock().await.replies_needing_digest(session_id) {
        Ok(p) if !p.is_empty() => p,
        _ => return,
    };

    let input: Vec<(i64, String)> = pending.iter().map(|(_, ord, t)| (*ord, t.clone())).collect();
    let digests = match crate::extract::replies::run(model, &input).await {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!(error = %e, "could not condense replies; leaving them in full");
            return;
        }
    };

    let store = state.store.lock().await;
    for d in digests {
        if let Some((turn_id, _, _)) = pending.iter().find(|(_, ord, _)| *ord == d.turn) {
            let _ = store.set_reply_digest(*turn_id, d.digest.trim(), model_name);
        }
    }
}

#[tauri::command]
pub async fn revert_revision(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    revision_id: i64,
) -> Result<(), String> {
    state.store.lock().await.revert_revision(revision_id).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

#[tauri::command]
pub async fn graph(state: State<'_, AppState>, folder: Option<i64>) -> Result<Graph, String> {
    state.store.lock().await.graph(folder).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn conversation_view(
    state: State<'_, AppState>,
    session_id: i64,
) -> Result<ConversationView, String> {
    state.store.lock().await.conversation_view(session_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn idea_view(state: State<'_, AppState>, idea_id: i64) -> Result<IdeaView, String> {
    state.store.lock().await.idea_view(idea_id).map_err(|e| e.to_string())
}

/// Put a conversation back in the digest for a full re-read.
///
/// Queue only: its ideas, evidence and `done` state stay exactly as they are
/// until a new read actually succeeds, so stopping or losing the read costs
/// nothing. The reading starts when the person asks for it, with the rest of
/// the queue. A conversation that has never been read is already in the queue
/// and is left alone.
#[tauri::command]
pub async fn reextract_session(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: i64,
) -> Result<(), String> {
    let store = state.store.lock().await;
    // A conversation is not read on its own, so queueing one would leave it
    // flagged for a read that never comes. Say so; the note it became is mapped.
    if store.session_kind(session_id).map_err(|e| e.to_string())?.as_deref() == Some("chat") {
        return Err(
            "Conversations are read through their notes now. Open the note and map it.".into()
        );
    }
    store.queue_reread_one(session_id).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

#[tauri::command]
pub async fn delete_session(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: i64,
) -> Result<(), String> {
    let noted = state.store.lock().await.trash_session(session_id).map_err(|e| e.to_string())?;
    // If it is the conversation being had again, the chat must not keep it:
    // filing what is on screen would extend a row that is gone, fail, and leave
    // the person stuck on a conversation they deleted.
    let live = *state.continuing.lock().await == Some(session_id);
    if live {
        let model = state.active.lock().await.as_ref().map(|a| a.model.clone()).unwrap_or_default();
        *state.conversation.lock().await = Some(Conversation::new(&model));
        state.forks.lock().await.clear();
        *state.continuing.lock().await = None;
        state.chat_notes.lock().await.clear();
        state.chat_modes.lock().await.clear();
        *state.chat_home.lock().await = None;
        *state.session.lock().await = None;
        persist_live(&state, None).await;
        // The window clears the chat on this, as for any ended conversation.
        let _ = app.emit(
            "session:archived",
            Archived { session_id, reason: EndReason::Done, turn_count: 0 },
        );
    }
    // The notes went to the bin with it; their markdown copies go too.
    let dir = notes_dir(&state);
    for id in &noted {
        crate::notes::remove_mirror(&dir, *id);
    }
    let _ = app.emit("ideas:changed", ());
    if !noted.is_empty() {
        let _ = app.emit("notes:changed", ());
    }
    Ok(())
}

/// What the person has said their words mean.
#[tauri::command]
pub async fn definitions(
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<Vec<crate::store::Definition>, String> {
    state.store.lock().await.definitions(folder).map_err(|e| e.to_string())
}

/// Move a definition to the trash bin. The row stays, so reading the
/// conversation again does not put it back.
#[tauri::command]
pub async fn remove_definition(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    definition_id: i64,
) -> Result<(), String> {
    state.store.lock().await.trash_definition(definition_id).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Set a definition aside, or put it back on the list.
#[tauri::command]
pub async fn set_definition_archived(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    definition_id: i64,
    archived: bool,
) -> Result<(), String> {
    state
        .store
        .lock()
        .await
        .set_definition_archived(definition_id, archived)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Definitions set aside, from every folder.
#[tauri::command]
pub async fn archived_definitions(
    state: State<'_, AppState>,
) -> Result<Vec<crate::store::Definition>, String> {
    state.store.lock().await.archived_definitions().map_err(|e| e.to_string())
}

/// Reword a definition, or the term it defines. Kept through a re-read.
#[tauri::command]
pub async fn edit_definition(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    definition_id: i64,
    term: String,
    definition: String,
) -> Result<(), String> {
    if term.trim().is_empty() || definition.trim().is_empty() {
        return Err("A definition needs both a term and what it means.".into());
    }
    state
        .store
        .lock()
        .await
        .edit_definition(definition_id, &term, &definition)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

// ---------------------------------------------------------------- the bin

/// What is sitting in the trash, newest first.
#[tauri::command]
pub async fn list_trash(
    state: State<'_, AppState>,
) -> Result<Vec<crate::store::TrashItem>, String> {
    state.store.lock().await.trash_list().map_err(|e| e.to_string())
}

/// Put a binned thing back where it was.
#[tauri::command]
pub async fn restore_trash_item(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    trash_id: i64,
) -> Result<(), String> {
    state
        .store
        .lock()
        .await
        .trash_restore(trash_id, Some(&state.md_dir))
        .map_err(|e| e.to_string())?;
    // A note, or a conversation with its notes, may have come back.
    let _ = app.emit("ideas:changed", ());
    let _ = app.emit("notes:changed", ());
    Ok(())
}

/// Drop a bin entry and its snapshot. The one delete that cannot be undone.
#[tauri::command]
pub async fn purge_trash_item(state: State<'_, AppState>, trash_id: i64) -> Result<(), String> {
    state.store.lock().await.trash_purge(trash_id).map_err(|e| e.to_string())?;
    Ok(())
}

/// Empty the bin.
#[tauri::command]
pub async fn empty_trash(state: State<'_, AppState>) -> Result<(), String> {
    state.store.lock().await.trash_empty().map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub async fn embedded_status(
    state: State<'_, AppState>,
) -> Result<crate::llm::embedded::EmbeddedStatus, String> {
    Ok(state.embedded.lock().await.status())
}

/// Run the installed engine of this flavour from now on. A running server is
/// stopped, so the next start picks the new one up.
#[tauri::command]
pub async fn set_engine_flavour(state: State<'_, AppState>, flavour: String) -> Result<(), String> {
    if !["cuda", "vulkan", "cpu"].contains(&flavour.as_str()) {
        return Err(format!("there is no \"{flavour}\" engine"));
    }
    let data_dir = state.data_dir.clone();
    let embedded = crate::llm::embedded::Embedded::new(&data_dir);
    if !embedded.installed_flavours().contains(&flavour) {
        return Err(format!("the {flavour} engine is not installed"));
    }
    state.embedded.lock().await.stop().map_err(|e| e.to_string())?;
    embedded.set_preferred_flavour(&flavour)
}

/// Fetch the weights, reporting progress on the same channel dictation uses.
#[tauri::command]
pub async fn download_embedded_model(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    // A few gigabytes over a blocking reader has no business on the async
    // runtime, so it goes to a blocking thread like the speech model does.
    let root = {
        let mut e = state.embedded.lock().await;
        e.status();
        e.model_path()
    };
    if root.is_file() {
        return Ok(());
    }
    let data_dir = state.data_dir.clone();
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let embedded = crate::llm::embedded::Embedded::new(&data_dir);
        embedded.download(&move |p| {
            let _ = handle.emit("model:download", p);
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    let _ = app.emit("model:download:done", ());
    Ok(())
}

/// Start the bundled model and point both roles at it.
/// Fetch a `llama-server` so the app can run a model without one installed.
/// What the model is doing right now, in numbers.
///
/// Straight from `llama-server`'s own `/slots`, not from anything this app
/// infers. A local model can spend a minute reading a long prompt before it
/// writes a word, and with nothing on screen that is indistinguishable from
/// being hung — which is what makes "it is slow" impossible to tell apart from
/// "it is broken" without this.
#[derive(Debug, Clone, Serialize, Default)]
pub struct RuntimeStatus {
    /// `reading` while the prompt is being processed, `writing` once tokens
    /// are coming out, `idle` otherwise.
    pub phase: String,
    pub prompt_done: u64,
    pub prompt_total: u64,
    /// Prompt tokens that were already cached, and so cost nothing.
    pub prompt_cached: u64,
    /// Tokens written so far in this request. Counts up while the model is
    /// writing, which is what makes a live rate possible to work out.
    pub decoded: u64,
    pub context: u64,

    /// Present only when the server is ours and answering.
    pub reachable: bool,
}

/// Put the model's own settings back where they started.
///
/// Only the runtime block. Everything else in Settings is about the app, and a
/// reset that also turned off the voice and forgot which folder you were in is
/// a reset nobody dares press.
#[tauri::command]
pub async fn reset_runtime(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Settings, String> {
    let mut settings = state.settings.lock().await.clone();
    settings.runtime = crate::settings::Runtime::default();
    settings.save(&state.data_dir).map_err(|e| e.to_string())?;
    crate::settings::pin_language(settings.language);
    crate::llm::ollama::pin_runtime(&settings.runtime);
    crate::llm::openai_compat::pin_router_routes(settings.router_routes.clone());
    *state.settings.lock().await = settings.clone();
    let _ = app.emit("settings:changed", settings.clone());
    Ok(settings)
}

#[tauri::command]
pub async fn runtime_status(state: State<'_, AppState>) -> Result<RuntimeStatus, String> {
    let host = state.embedded.lock().await.host();
    let Ok(resp) = reqwest::Client::new()
        .get(format!("{host}/slots"))
        .timeout(std::time::Duration::from_millis(700))
        .send()
        .await
    else {
        return Ok(RuntimeStatus::default());
    };
    let Ok(slots) = resp.json::<Vec<serde_json::Value>>().await else {
        return Ok(RuntimeStatus { reachable: true, ..Default::default() });
    };
    let num = |v: &serde_json::Value, k: &str| v.get(k).and_then(|n| n.as_u64()).unwrap_or(0);

    // The busy slot, if any. With several slots only one is usually working,
    // and the idle ones have nothing worth reporting.
    let busy =
        slots.iter().find(|s| s.get("is_processing").and_then(|b| b.as_bool()).unwrap_or(false));
    let Some(slot) = busy else {
        return Ok(RuntimeStatus {
            phase: "idle".into(),
            context: slots.first().map(|s| num(s, "n_ctx")).unwrap_or(0),
            reachable: true,
            ..Default::default()
        });
    };
    let total = num(slot, "n_prompt_tokens");
    let done = num(slot, "n_prompt_tokens_processed");
    // Buried one level down, in the array llama.cpp uses for speculative
    // decoding. The first entry is the real one.
    let decoded =
        slot.get("next_token").and_then(|n| n.get(0)).map(|n| num(n, "n_decoded")).unwrap_or(0);
    Ok(RuntimeStatus {
        // Reading the prompt and writing the answer are different waits, and
        // only one of them has an end you can see coming.
        phase: if total > 0 && done < total { "reading" } else { "writing" }.into(),
        prompt_done: done,
        prompt_total: total,
        prompt_cached: num(slot, "n_prompt_tokens_cache"),
        decoded,
        context: num(slot, "n_ctx"),
        reachable: true,
    })
}

#[tauri::command]
pub async fn voice_status(state: State<'_, AppState>) -> Result<crate::tts::VoiceStatus, String> {
    let id = state.settings.lock().await.voice_id.clone();
    Ok(crate::tts::Voices::new(&state.data_dir).status_of(&id))
}

/// Every voice that can be downloaded, each saying whether it is on disk yet.
#[tauri::command]
pub async fn voice_list(
    state: State<'_, AppState>,
) -> Result<Vec<crate::tts::VoiceStatus>, String> {
    Ok(crate::tts::Voices::new(&state.data_dir).list())
}

#[tauri::command]
pub async fn install_voice(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    voice_id: String,
) -> Result<(), String> {
    let voices = crate::tts::Voices::new(&state.data_dir);
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        voices.install(&voice_id, &move |p| {
            let _ = handle.emit("voice:download", p);
        })
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

/// Read a reply out in the downloaded voice.
///
/// Blocking work on a blocking thread: synthesis is a second or two of CPU and
/// playback runs for as long as the sentence takes, neither of which belongs on
/// the async runtime.
#[tauri::command]
pub async fn speak(state: State<'_, AppState>, text: String) -> Result<(), String> {
    let id = state.settings.lock().await.voice_id.clone();
    let voices = crate::tts::Voices::new(&state.data_dir);
    tauri::async_runtime::spawn_blocking(move || voices.speak(&text, 1.0, &id))
        .await
        .map_err(|e| e.to_string())?
}

/// Silence the downloaded voice mid-sentence.
#[tauri::command]
pub fn stop_speech() {
    crate::tts::stop();
}

/// Load the downloaded voice ahead of the first sentence, when a call starts.
#[tauri::command]
pub async fn warm_voice(state: State<'_, AppState>) -> Result<(), String> {
    let id = state.settings.lock().await.voice_id.clone();
    let voices = crate::tts::Voices::new(&state.data_dir);
    tauri::async_runtime::spawn_blocking(move || voices.warm(&id))
        .await
        .map_err(|e| e.to_string())?
}

/// Held for the length of an engine install. The panel's own busy flag dies
/// with the panel, so closing and reopening Settings mid-download used to
/// leave the button clickable and start a second download over the first.
static ENGINE_INSTALLING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct EngineInstall;

impl EngineInstall {
    fn begin() -> Result<Self, String> {
        use std::sync::atomic::Ordering;
        ENGINE_INSTALLING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self)
            .map_err(|_| "an engine install is already running".to_string())
    }
}

impl Drop for EngineInstall {
    fn drop(&mut self) {
        ENGINE_INSTALLING.store(false, std::sync::atomic::Ordering::Release);
    }
}

#[tauri::command]
pub async fn install_llama_server(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    flavour: Option<String>,
) -> Result<(), String> {
    let _installing = EngineInstall::begin()?;
    // Stopped first: the running server holds the file being replaced.
    if let Err(e) = state.embedded.lock().await.stop() {
        return Err(format!("could not stop the running model before installing: {e}"));
    }
    let flavour = flavour.unwrap_or_else(|| "cpu".into());
    let handle = app.clone();
    let embedded = crate::llm::embedded::Embedded::new(&state.data_dir);
    tauri::async_runtime::spawn_blocking(move || {
        embedded.install_server(&flavour, &move |p| {
            let _ = handle.emit("server:download", p);
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Install the CUDA toolkit through the package manager, then build a CUDA
/// `llama-server` with it. The whole Linux CUDA path, from one button.
#[tauri::command]
pub async fn setup_cuda(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let _installing = EngineInstall::begin()?;
    if let Err(e) = state.embedded.lock().await.stop() {
        return Err(format!("could not stop the running model before installing: {e}"));
    }
    let handle = app.clone();
    let embedded = crate::llm::embedded::Embedded::new(&state.data_dir);
    tauri::async_runtime::spawn_blocking(move || {
        let _ = handle.emit(
            "server:download",
            crate::stt::model::DownloadProgress { what: "toolkit".into(), received: 0, total: 0 },
        );
        crate::llm::embedded::install_cuda_toolkit()?;
        embedded.install_server("cuda", &move |p| {
            let _ = handle.emit("server:download", p);
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn start_embedded(
    state: State<'_, AppState>,
    file: Option<String>,
) -> Result<String, String> {
    let rt = state.settings.lock().await.runtime.clone();
    let host = {
        let mut e = state.embedded.lock().await;
        e.start(&rt, file.as_deref())?;
        e.host()
    };

    // llama-server takes a moment to map the weights before it answers. Poll
    // rather than sleeping a guessed amount — a cold 3.8 GB read off a slow
    // disk is much longer than a warm one.
    let url = format!("{host}/v1/models");
    let client = reqwest::Client::new();
    for _ in 0..120 {
        if client.get(&url).send().await.map(|r| r.status().is_success()).unwrap_or(false) {
            return Ok(host);
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    let _ = state.embedded.lock().await.stop();
    Err("llama-server did not come up in time".into())
}

/// Search Hugging Face for GGUF models.
#[tauri::command]
pub async fn search_models(
    query: String,
    sort: Option<String>,
) -> Result<Vec<crate::llm::embedded::RemoteModel>, String> {
    crate::llm::embedded::search(&query, sort.as_deref().unwrap_or("downloads")).await
}

/// The GGUF files inside one repository, with their sizes.
#[tauri::command]
pub async fn model_files(repo: String) -> Result<Vec<crate::llm::embedded::RemoteFile>, String> {
    crate::llm::embedded::files(&repo).await
}

/// Fetch a chosen GGUF rather than only the one the app suggests.
#[tauri::command]
pub async fn download_model_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    repo: String,
    file: String,
    size: u64,
) -> Result<(), String> {
    let data_dir = state.data_dir.clone();
    let handle = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let embedded = crate::llm::embedded::Embedded::new(&data_dir);
        embedded.download_file(&repo, &file, size, &move |p| {
            let _ = handle.emit("model:download", p);
        })
    })
    .await
    .map_err(|e| e.to_string())??;
    let _ = app.emit("model:download:done", ());
    Ok(())
}

/// Every download in flight, paused or failed. The same list arrives on
/// `downloads:changed` whenever it changes; this is for a window opening in
/// the middle of one.
#[tauri::command]
pub fn list_downloads() -> Vec<crate::downloads::Item> {
    crate::downloads::list()
}

/// Hold a download where it is, keeping what it has saved. An id that is no
/// longer listed (it finished while the button was being clicked) is ignored
/// by this and the two commands below, since nothing is wrong.
#[tauri::command]
pub fn pause_download(id: String) {
    crate::downloads::pause(&id);
}

/// Carry on a paused download from the bytes already on disk.
#[tauri::command]
pub fn resume_download(id: String) {
    crate::downloads::resume(&id);
}

/// Stop a download and delete what it had saved. The command that asked for
/// the file returns the error [`crate::downloads::CANCELLED`].
#[tauri::command]
pub fn cancel_download(id: String) {
    crate::downloads::cancel(&id);
}

#[tauri::command]
pub async fn stop_embedded(state: State<'_, AppState>) -> Result<(), String> {
    state.embedded.lock().await.stop()
}

/// As [`stop_embedded`], for callers that only have the state itself — the
/// exit handler runs outside any Tauri command, so it has no `State<'_, _>`
/// to extract from.
pub async fn stop_embedded_now(state: &AppState) -> Result<(), String> {
    state.embedded.lock().await.stop()
}

// ------------------------------------------------ the book writer (beta)

/// A folder's name, as its book calls it.
fn folder_label(store: &Store, folder: Option<i64>) -> String {
    match folder {
        None => "Everything".to_string(),
        Some(id) => store
            .folders()
            .ok()
            .and_then(|fs| fs.into_iter().find(|f| f.id == id).map(|f| f.name))
            .unwrap_or_else(|| "Ideas".to_string()),
    }
}

async fn book_material(
    state: &AppState,
    folder: Option<i64>,
    // Only these ideas, when the Make tab's picker narrowed the folder.
    only: Option<&[i64]>,
) -> Result<(String, Vec<crate::writer::Material>), String> {
    let store = state.store.lock().await;
    let rows = store.book_rows(folder).map_err(|e| e.to_string())?;
    let rows = match only {
        Some(ids) => rows.into_iter().filter(|r| ids.contains(&r.idea_id)).collect(),
        None => rows,
    };
    Ok((folder_label(&store, folder), crate::writer::gather(rows)))
}

/// The extraction model: planning, summaries and the check are structured
/// calls in a context of their own, which is what it is for.
async fn book_planner(state: &AppState) -> Result<std::sync::Arc<dyn IdeaExtractor>, String> {
    state
        .extractor
        .lock()
        .await
        .as_ref()
        .map(|e| e.provider.clone())
        .ok_or_else(|| "no model is loaded — pick one first".to_string())
}

/// The ideas closest in meaning to what a chapter is about, among the book's.
/// None when nothing is embedded or the embedder will not load — the chapter
/// still has the ideas its outline gave it.
async fn book_recall(
    state: &AppState,
    query: &str,
    material: &[crate::writer::Material],
) -> Option<Vec<i64>> {
    let ids: std::collections::HashSet<i64> = material.iter().map(|m| m.id).collect();
    let pool: Vec<(i64, Vec<f32>)> = state
        .store
        .lock()
        .await
        .ideas_with_embeddings()
        .ok()?
        .into_iter()
        .filter(|(id, _, _)| ids.contains(id))
        .map(|(id, _, v)| (id, v))
        .collect();
    if pool.is_empty() {
        return None;
    }
    let q = {
        let mut guard = embedder_ready(state).await?;
        guard.as_mut()?.embed_one(query).ok()?
    };
    Some(
        crate::embed::nearest(&q, &pool, RECALL_MIN_SCORE, 8)
            .into_iter()
            .map(|(id, _)| id)
            .collect(),
    )
}

#[derive(Clone, Serialize)]
struct BookToken {
    index: usize,
    text: String,
}

/// The folder's book as it was left, or an empty one.
#[tauri::command]
pub async fn book_project(
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<crate::writer::Project, String> {
    Ok(crate::writer::load(&crate::writer::path_for(&state.data_dir, folder)))
}

/// Keep the person's own edits: titles, plans, rewritten text.
#[tauri::command]
pub async fn book_save(
    state: State<'_, AppState>,
    folder: Option<i64>,
    project: crate::writer::Project,
) -> Result<(), String> {
    crate::writer::save(&crate::writer::path_for(&state.data_dir, folder), &project)
}

/// Plan the book: chapters, what each argues, and which ideas it draws on.
#[tauri::command]
pub async fn book_outline(
    state: State<'_, AppState>,
    folder: Option<i64>,
    brief: String,
    chapters: usize,
    ideas: Option<Vec<i64>>,
) -> Result<crate::writer::Project, String> {
    let (name, material) = book_material(&state, folder, ideas.as_deref()).await?;
    if material.is_empty() {
        return Err("nothing to write from — this folder has no recorded ideas yet".into());
    }
    let model = book_planner(&state).await?;
    pin_language_for(&state).await;
    let prompt = crate::writer::outline_prompt(&name, &brief, chapters.clamp(2, 24), &material);
    let raw =
        model.judge(&prompt, crate::writer::outline_schema()).await.map_err(|e| e.to_string())?;
    let reply: crate::writer::OutlineReply = crate::writer::parse_json(&raw)
        .map_err(|e| format!("the outline came back unreadable: {e}"))?;
    let path = crate::writer::path_for(&state.data_dir, folder);
    let mut project =
        crate::writer::apply_outline(crate::writer::load(&path), &brief, reply, &material);
    if project.chapters.is_empty() {
        return Err("the model returned no chapters".into());
    }
    if project.title.is_empty() {
        project.title = name;
    }
    crate::writer::save(&path, &project)?;
    Ok(project)
}

/// Write one chapter, streamed as `book:token`, then summarise it for the
/// chapters after it.
///
/// Written by the chat model — the same one Make uses, with the reasoning
/// setting it follows — because this is long prose, not a structured call.
#[tauri::command]
pub async fn book_write_chapter(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder: Option<i64>,
    index: usize,
    ideas: Option<Vec<i64>>,
) -> Result<crate::writer::Project, String> {
    let path = crate::writer::path_for(&state.data_dir, folder);
    let project = crate::writer::load(&path);
    let chapter = project.chapters.get(index).ok_or("no such chapter")?.clone();
    let (_, material) = book_material(&state, folder, ideas.as_deref()).await?;
    let recorded = state.store.lock().await.folder_turns(folder).map_err(|e| e.to_string())?;
    let voice = crate::writer::voice_samples(&recorded, 6000);

    // What the outline gave it, then what recall finds for it.
    let mut picked = chapter.ideas.clone();
    let query = format!("{}\n{}", chapter.title, chapter.plan);
    for id in book_recall(&state, &query, &material).await.unwrap_or_default() {
        if !picked.contains(&id) {
            picked.push(id);
        }
    }
    let find = |id: &i64| material.iter().find(|m| m.id == *id);
    let for_chapter: Vec<&crate::writer::Material> = picked.iter().filter_map(find).collect();
    let mut before: Vec<i64> = Vec::new();
    for id in project.chapters[..index].iter().flat_map(|c| c.used.iter()) {
        if !before.contains(id) && !picked.contains(id) {
            before.push(*id);
        }
    }
    let used_before: Vec<&crate::writer::Material> = before.iter().filter_map(find).collect();

    pin_language_for(&state).await;
    let (provider, model) = {
        let active = state.active.lock().await;
        let a = active.as_ref().ok_or("no model selected yet")?;
        (a.provider.clone(), a.model.clone())
    };
    let request = crate::llm::ChatRequest {
        model,
        messages: vec![crate::llm::types::Message {
            role: crate::llm::types::Role::User,
            content: crate::writer::chapter_prompt(&project, index, &for_chapter, &used_before),
        }],
        system: Some(crate::writer::chapter_system(&voice)),
        reasoning: state.settings.lock().await.reasoning,
    };
    let emitter = app.clone();
    let text = provider
        .chat_stream(&request, &move |kind, piece| {
            if matches!(kind, ChunkKind::Content) {
                let _ = emitter.emit("book:token", BookToken { index, text: piece.to_string() });
            }
        })
        .await
        .map_err(|e| e.to_string())?;
    let text = text.trim().to_string();
    if text.is_empty() {
        return Err("the model wrote nothing for this chapter".into());
    }

    // The summary is what the next chapter is given of this one. A failed
    // summary is not a failed chapter: its opening stands in.
    let (summary, used) = match book_planner(&state).await {
        Ok(m) => match m
            .judge(
                &crate::writer::summary_prompt(&chapter.title, &text, &for_chapter),
                crate::writer::summary_schema(),
            )
            .await
            .map_err(|e| e.to_string())
            .and_then(|raw| crate::writer::parse_json::<crate::writer::SummaryReply>(&raw))
        {
            Ok(r) if !r.summary.trim().is_empty() => {
                (r.summary.trim().to_string(), crate::writer::used_ids(&r.used, &picked))
            }
            _ => (crate::writer::rough_summary(&text), picked.clone()),
        },
        Err(_) => (crate::writer::rough_summary(&text), picked.clone()),
    };

    // Re-read before writing back: the rest of the book is whatever is saved
    // now, not what it was when this chapter started minutes ago.
    let mut project = crate::writer::load(&path);
    let c =
        project.chapters.get_mut(index).ok_or("the chapter was removed while it was written")?;
    c.text = text;
    c.summary = summary;
    c.used = used;
    crate::writer::save(&path, &project)?;
    Ok(project)
}

/// Read the book against its outline and say where it drifted.
#[tauri::command]
pub async fn book_check(
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<Vec<crate::writer::Note>, String> {
    let project = crate::writer::load(&crate::writer::path_for(&state.data_dir, folder));
    if project.chapters.iter().all(|c| c.text.is_empty()) {
        return Err("nothing written yet to check".into());
    }
    let model = book_planner(&state).await?;
    pin_language_for(&state).await;
    let raw = model
        .judge(&crate::writer::check_prompt(&project), crate::writer::check_schema())
        .await
        .map_err(|e| e.to_string())?;
    let reply: crate::writer::CheckReply = crate::writer::parse_json(&raw)
        .map_err(|e| format!("the check came back unreadable: {e}"))?;
    Ok(reply.notes)
}

/// The written chapters, as one markdown file or typeset as a printed book.
///
/// `format` is `pdf` or `markdown`, markdown when absent.
#[tauri::command]
pub async fn book_export(
    state: State<'_, AppState>,
    folder: Option<i64>,
    path: String,
    format: Option<String>,
) -> Result<(), String> {
    let project = crate::writer::load(&crate::writer::path_for(&state.data_dir, folder));
    let bytes = match format.as_deref() {
        Some("pdf") => crate::writer::typeset::render(&project)?,
        _ => crate::writer::markdown(&project).into_bytes(),
    };
    std::fs::write(&path, bytes).map_err(|e| format!("{path}: {e}"))
}

/// Set a folder's ideas as a book and write it to `path`.
///
/// The whole document is built in memory and written once. A PDF is not
/// meaningfully streamable, and a half-written one at a path the person chose
/// — very possibly over something — is worse than no file at all.
///
/// `format` is `pdf` or `markdown`. The book is the same either way; only the
/// setting of it differs.
#[tauri::command]
pub async fn export_book(
    state: State<'_, AppState>,
    folder: Option<i64>,
    path: String,
    format: String,
) -> Result<BookWritten, String> {
    let (rows, name) = {
        let store = state.store.lock().await;
        let rows = store.book_rows(folder).map_err(|e| e.to_string())?;
        let name = match folder {
            None => "Everything".to_string(),
            Some(id) => store
                .folders()
                .ok()
                .and_then(|fs| fs.into_iter().find(|f| f.id == id).map(|f| f.name))
                .unwrap_or_else(|| "Ideas".to_string()),
        };
        (rows, name)
    };

    pin_language_for(&state).await;
    let mut book = crate::book::assemble(&name, rows);
    if book.chapters.is_empty() {
        return Err("nothing to make a book from — this folder has no recorded ideas yet".into());
    }

    // The opening and the conclusion need a model. Not having one is a book
    // without them, not a failure: everything that makes the book *this
    // person's* is already on the page, and the two written sections are the
    // only part that isn't.
    let extractor = state.extractor.lock().await.as_ref().map(|e| e.provider.clone());
    let mut note = None;
    match extractor {
        None => note = Some("No model is loaded, so the opening and conclusion were left out."),
        Some(model) => {
            match crate::extract::closing::run(model.as_ref(), &book.title, &book.outline()).await {
                Ok(closing) => {
                    book.opening = Some(closing.opening).filter(|o| !o.trim().is_empty());
                    book.conclusion = Some(closing.conclusion).filter(|c| !c.trim().is_empty());
                }
                Err(e) => {
                    tracing::warn!(error = %e, "no closing written; the book goes without one");
                    note = Some("The model could not write the opening and conclusion.");
                }
            }
        }
    }

    let bytes = match format.as_str() {
        "markdown" => crate::book::markdown(&book).into_bytes(),
        _ => crate::book::render(&book).map_err(|e| e.to_string())?,
    };
    std::fs::write(&path, bytes).map_err(|e| format!("could not write {path}: {e}"))?;
    tracing::info!(path, ideas = book.ideas, format, "wrote a book");

    Ok(BookWritten { path, ideas: book.ideas, chapters: book.chapters.len(), note })
}

// ------------------------------------------------------------ making things

/// Load a folder's conversations as context, ready to be asked for something.
///
/// Reloaded whenever the folder changes, and cheap enough to call on every
/// visit to the tab: it is one query and some string building, no model.
#[tauri::command]
pub async fn compose_load(
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<crate::compose::Packed, String> {
    {
        // Already loaded for this folder, with an exchange in it worth keeping.
        let held = state.compose.lock().await;
        if let Some(c) = held.as_ref() {
            if c.folder == folder && !c.messages.is_empty() {
                return Ok(c.packed.clone());
            }
        }
    }

    let (conversations, name) = {
        let store = state.store.lock().await;
        let conversations = store.folder_turns(folder).map_err(|e| e.to_string())?;
        let name = match folder {
            None => "Everything".to_string(),
            Some(id) => store
                .folders()
                .ok()
                .and_then(|fs| fs.into_iter().find(|f| f.id == id).map(|f| f.name))
                .unwrap_or_else(|| "this folder".to_string()),
        };
        (conversations, name)
    };

    pin_language_for(&state).await;
    let packed = crate::compose::pack(&conversations);
    let system = crate::compose::system_prompt(&name, &packed);
    let out = packed.clone();
    *state.compose.lock().await = Some(Composing { folder, system, messages: Vec::new(), packed });
    Ok(out)
}

/// What there is to choose from, for the Make tab's selector.
#[tauri::command]
pub async fn compose_selectable(
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<Vec<crate::store::Selectable>, String> {
    state.store.lock().await.selectable(folder).map_err(|e| e.to_string())
}

/// Lines of thought that keep coming back in a folder, strongest first —
/// suggested as what a book could be about. See `Store::idea_threads`.
#[tauri::command]
pub async fn idea_threads(
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<Vec<crate::store::IdeaThread>, String> {
    state.store.lock().await.idea_threads(folder).map_err(|e| e.to_string())
}

/// Narrow the context to the conversations and ideas actually ticked.
///
/// Empty lists mean the whole folder — the state the tab opens in, and the
/// one to fall back to rather than handing the model nothing at all.
#[tauri::command]
pub async fn compose_select(
    state: State<'_, AppState>,
    folder: Option<i64>,
    sessions: Vec<i64>,
    ideas: Vec<i64>,
) -> Result<crate::compose::Packed, String> {
    let (mut conversations, name, loose) = {
        let store = state.store.lock().await;
        let mut conversations = store.folder_turns(folder).map_err(|e| e.to_string())?;
        if !sessions.is_empty() || !ideas.is_empty() {
            conversations.retain(|c| sessions.contains(&c.session_id));
        }
        let name = match folder {
            None => "Everything".to_string(),
            Some(id) => store
                .folders()
                .ok()
                .and_then(|fs| fs.into_iter().find(|f| f.id == id).map(|f| f.name))
                .unwrap_or_else(|| "this folder".to_string()),
        };
        // Only ideas whose conversation is not already going in whole — its
        // transcript already carries them, and saying it twice spends the
        // budget on a repeat. The comment said so before the code did: with
        // every idea under a ticked conversation now ticked as well (which is
        // what was true all along, and what the screen finally admits), the
        // repeat would have been every idea in the folder, twice over.
        let whole: std::collections::HashSet<i64> =
            conversations.iter().map(|c| c.session_id).collect();
        // Batched: the loop used to run three queries per ticked idea.
        let idea_sessions = store.idea_sessions(&ideas).map_err(|e| e.to_string())?;
        let materials = store.idea_materials(&ideas).map_err(|e| e.to_string())?;
        let mut loose = Vec::new();
        for id in &ideas {
            if let Some(session) = idea_sessions.get(id) {
                if whole.contains(session) {
                    continue;
                }
            }
            if let Some(m) = materials.get(id) {
                loose.push(m.clone());
            }
        }
        (conversations, name, loose)
    };
    conversations.sort_by(|a, b| a.started_at.cmp(&b.started_at));
    pin_language_for(&state).await;

    let mut packed = crate::compose::pack(&conversations);
    let extra = crate::compose::pack_ideas(&loose);
    if !extra.is_empty() {
        packed.text.push_str(&extra);
        packed.characters = packed.text.len();
    }

    let system = crate::compose::system_prompt(&name, &packed);
    let out = packed.clone();
    let mut held = state.compose.lock().await;
    match held.as_mut() {
        // Keep the exchange: narrowing the material mid-conversation is a
        // refinement of the same question, not a new one.
        Some(c) => {
            c.folder = folder;
            c.system = system;
            c.packed = packed;
        }
        None => *held = Some(Composing { folder, system, messages: Vec::new(), packed }),
    }
    Ok(out)
}

/// Point the prompts at the language that has been chosen.
async fn pin_language_for(state: &AppState) {
    let language = state.settings.lock().await.language;
    crate::settings::pin_language(language);
}

/// Stop whatever the model is writing, wherever it is writing it.
///
/// Everything in flight, not one named stream: from the outside there is one
/// model and it is either working or it is not, and a Stop that had to be
/// told which request to end would be asking the wrong question.
#[tauri::command]
pub async fn stop_generation() -> Result<(), String> {
    crate::llm::cancel::stop_all();
    Ok(())
}

/// Throw away the exchange, keeping the loaded folder.
#[tauri::command]
pub async fn compose_clear(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(c) = state.compose.lock().await.as_mut() {
        c.messages.clear();
    }
    Ok(())
}

/// The Make tab's answer, with whatever files its export command wrote.
#[derive(Serialize)]
pub struct ComposeReply {
    pub reply: String,
    /// Files the model asked to be written out, where each one went.
    pub exports: Vec<ExportedFile>,
    /// Why an export the model asked for did not land, if it did not. The
    /// document still comes back — losing a finished document to a failed
    /// file write would be the wrong trade.
    pub export_error: Option<String>,
}

/// A revision, likewise, with the files it exported.
#[derive(Serialize)]
pub struct ReviseResult {
    pub output: crate::store::MakeOutputRow,
    pub exports: Vec<ExportedFile>,
    pub export_error: Option<String>,
}

/// Ask for something, with the folder in front of the model.
///
/// Streams on `compose:token`, separately from `chat:token`, so the two
/// conversations cannot end up writing into each other's window.
#[tauri::command]
pub async fn compose_send(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    instruction: String,
) -> Result<ComposeReply, String> {
    let instruction = instruction.trim().to_string();
    if instruction.is_empty() {
        return Err("nothing asked".into());
    }

    // The model *name*, not `model_id()` — that one is label-prefixed for
    // logging ("openrouter/anthropic/claude-sonnet-4.5") and a server asked
    // for it replies that no such model exists. The chat path reads the same
    // field for the same reason.
    let (provider, model) = {
        let active = state.active.lock().await;
        let a = active.as_ref().ok_or("no model selected yet")?;
        (a.provider.clone(), a.model.clone())
    };

    let request = {
        let mut held = state.compose.lock().await;
        let c = held.as_mut().ok_or("no folder loaded yet")?;
        c.messages.push(crate::llm::types::Message {
            role: crate::llm::types::Role::User,
            content: instruction.clone(),
        });
        crate::llm::ChatRequest {
            model,
            messages: c.messages.clone(),
            system: Some(c.system.clone()),
            // Left alone: making something long out of a folder is exactly the
            // kind of work reasoning helps with, so this follows the setting
            // rather than forcing it off the way extraction does.
            reasoning: state.settings.lock().await.reasoning,
        }
    };

    let emitter = app.clone();
    let streamed = provider
        .chat_stream(&request, &move |kind, text| {
            let event = match kind {
                ChunkKind::Content => "compose:token",
                ChunkKind::Reasoning => "compose:reasoning",
            };
            let _ = emitter.emit(event, Token { text: text.to_string() });
        })
        .await;

    match streamed {
        Ok(reply) => {
            // The Make tab's one command. The model may end the reply with
            // `::export pdf a-book`; the line comes off, the document stays,
            // and the file it names is written here with the app's own
            // exporters — nothing the model says is ever executed.
            let (document, directive) = crate::compose::split_export(&reply);
            let mut exports = Vec::new();
            let mut export_error = None;
            if let Some(d) = directive {
                match export_composed_file(&state, document, &d.format, &d.name).await {
                    Ok(f) => exports.push(f),
                    // A file that will not write is not a lost answer. It is
                    // reported; the document goes on to be filed as an output,
                    // and can be written out again from there.
                    Err(e) => {
                        tracing::warn!(error = %e, "export directive failed");
                        export_error = Some(e);
                    }
                }
            }
            if let Some(c) = state.compose.lock().await.as_mut() {
                c.messages.push(crate::llm::types::Message {
                    role: crate::llm::types::Role::Assistant,
                    content: reply.clone(),
                });
            }
            Ok(ComposeReply { reply: document.to_string(), exports, export_error })
        }
        Err(e) => {
            // The question goes back with it, so asking again does not stack a
            // second copy of it on the first.
            if let Some(c) = state.compose.lock().await.as_mut() {
                c.messages.pop();
            }
            Err(e.to_string())
        }
    }
}

// ------------------------------------------------------------ asking things

fn folder_name(store: &Store, folder: Option<i64>) -> String {
    match folder {
        None => "Everything".to_string(),
        Some(id) => store
            .folders()
            .ok()
            .and_then(|fs| fs.into_iter().find(|f| f.id == id).map(|f| f.name))
            .unwrap_or_else(|| "this folder".to_string()),
    }
}

/// Load a folder's conversations for the Ask tab. Kept when it is already
/// loaded for this folder with questions asked, like `compose_load`.
#[tauri::command]
pub async fn ask_load(
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<crate::compose::Packed, String> {
    if let Some(c) = state.ask.lock().await.as_ref() {
        if c.folder == folder && !c.messages.is_empty() {
            return Ok(c.packed.clone());
        }
    }
    let (conversations, name) = {
        let store = state.store.lock().await;
        (store.folder_turns(folder).map_err(|e| e.to_string())?, folder_name(&store, folder))
    };
    pin_language_for(&state).await;
    let packed = crate::compose::pack(&conversations);
    let system = crate::compose::ask_system_prompt(&name, &packed);
    let out = packed.clone();
    *state.ask.lock().await = Some(Composing { folder, system, messages: Vec::new(), packed });
    Ok(out)
}

/// Forget the Ask tab's questions, keeping the folder loaded.
#[tauri::command]
pub async fn ask_clear(state: State<'_, AppState>) -> Result<(), String> {
    if let Some(c) = state.ask.lock().await.as_mut() {
        c.messages.clear();
    }
    Ok(())
}

/// Ask a question of the loaded folder. Streams on `ask:token`.
#[tauri::command]
pub async fn ask_send(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    question: String,
) -> Result<String, String> {
    let question = question.trim().to_string();
    if question.is_empty() {
        return Err("nothing asked".into());
    }
    // The local model shares one GPU, so an ask during a digest starves it; wait for the digest to finish.
    loop {
        if state.progress.lock().await.running.is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    let (provider, model) = {
        let active = state.active.lock().await;
        let a = active.as_ref().ok_or("no model selected yet")?;
        (a.provider.clone(), a.model.clone())
    };
    let request = {
        let mut held = state.ask.lock().await;
        let c = held.as_mut().ok_or("no folder loaded yet")?;
        c.messages.push(crate::llm::types::Message {
            role: crate::llm::types::Role::User,
            content: question,
        });
        crate::llm::ChatRequest {
            model,
            messages: c.messages.clone(),
            system: Some(c.system.clone()),
            reasoning: state.settings.lock().await.reasoning,
        }
    };

    let emitter = app.clone();
    let streamed = provider
        .chat_stream(&request, &move |kind, text| {
            let event = match kind {
                ChunkKind::Content => "ask:token",
                ChunkKind::Reasoning => "ask:reasoning",
            };
            let _ = emitter.emit(event, Token { text: text.to_string() });
        })
        .await;

    let mut held = state.ask.lock().await;
    match streamed {
        Ok(reply) => {
            if let Some(c) = held.as_mut() {
                c.messages.push(crate::llm::types::Message {
                    role: crate::llm::types::Role::Assistant,
                    content: reply.clone(),
                });
            }
            Ok(reply)
        }
        Err(e) => {
            if let Some(c) = held.as_mut() {
                c.messages.pop();
            }
            Err(e.to_string())
        }
    }
}

/// What the OpenRouter key has spent, in US dollars, and what it may spend.
#[derive(Serialize, Default)]
pub struct RouterCredits {
    pub used: f64,
    /// Credit bought, or the key's own limit. None where neither is set.
    pub total: Option<f64>,
    /// This key's spending today, this week and this month (UTC).
    pub daily: Option<f64>,
    pub weekly: Option<f64>,
    pub monthly: Option<f64>,
    /// The key's own limit and what is left of it, where it has one.
    pub limit: Option<f64>,
    pub limit_remaining: Option<f64>,
    /// What this app spent per model since it started.
    pub by_model: Vec<crate::llm::wire::ModelSpend>,
}

/// The account's credit, from OpenRouter. None when no key is saved.
#[tauri::command]
pub async fn openrouter_credits() -> Result<Option<RouterCredits>, String> {
    let Some(key) = crate::secrets::get(crate::secrets::OPENROUTER) else {
        return Ok(None);
    };
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| e.to_string())?;
    let get = |path: &'static str| {
        client.get(format!("{}{path}", detect::OPENROUTER_HOST)).bearer_auth(&key).send()
    };
    let read = |path: &'static str| {
        let req = get(path);
        async move {
            let v =
                req.await.ok()?.error_for_status().ok()?.json::<serde_json::Value>().await.ok()?;
            Some(v["data"].clone())
        }
    };
    // Both at once. `/credits` is the account's balance, which some keys may
    // not read; `/key` is this key's own spending, by period and against its
    // own limit, which every key can.
    let (account, key_info) = tokio::join!(read("/credits"), read("/key"));
    if account.is_none() && key_info.is_none() {
        return Err("OpenRouter would not say what was spent".into());
    }
    let k = key_info.unwrap_or_default();
    let mut c = RouterCredits {
        used: k["usage"].as_f64().unwrap_or(0.0),
        total: k["limit"].as_f64(),
        daily: k["usage_daily"].as_f64(),
        weekly: k["usage_weekly"].as_f64(),
        monthly: k["usage_monthly"].as_f64(),
        limit: k["limit"].as_f64(),
        limit_remaining: k["limit_remaining"].as_f64(),
        by_model: crate::llm::wire::spending(),
    };
    if let Some(used) = account.as_ref().and_then(|a| a["total_usage"].as_f64()) {
        c.used = used;
        c.total = account.as_ref().and_then(|a| a["total_credits"].as_f64());
    }
    Ok(Some(c))
}

/// Write one answer out. Whatever it is, it is text.
#[tauri::command]
pub async fn save_text(path: String, text: String) -> Result<String, String> {
    std::fs::write(&path, text).map_err(|e| format!("could not write {path}: {e}"))?;
    Ok(path)
}

/// Write one answer out in the shape its instruction asked for.
///
/// The model wrote markdown whichever format was chosen — that is the one
/// shape every model writes well — and the difference is what the markdown is
/// *of*: a deck is headings and short lines, a document is headings and
/// prose. Turning that into a PDF, a Word file or a deck happens here rather
/// than being asked of a language model.
#[tauri::command]
pub async fn save_document(
    path: String,
    text: String,
    format: crate::settings::OutputFormat,
    title: String,
) -> Result<String, String> {
    let bytes = crate::export::render(&text, format, &title).map_err(|e| e.to_string())?;
    std::fs::write(&path, bytes).map_err(|e| format!("could not write {path}: {e}"))?;
    Ok(path)
}

// ------------------------------------------------- keeping what was made

/// Keep what the model just made, as something with a page of its own.
///
/// The title and the summary are cut from the text rather than asked for: a
/// second model call to describe what the first one wrote doubles the cost
/// and can disagree with its own document. The first heading and the first
/// paragraph are the honest answer.
#[tauri::command]
pub async fn compose_save_output(
    state: State<'_, AppState>,
    content: String,
    format: String,
    prompt: String,
    folder: Option<i64>,
    sessions: Vec<i64>,
) -> Result<crate::store::MakeOutputRow, String> {
    let folder_id = match folder {
        Some(id) => id,
        None => *state.current_folder.lock().await,
    };
    let (title, summary) = crate::store::summarize_output(&content);
    let id = state
        .store
        .lock()
        .await
        .save_make_output(folder_id, &title, &summary, &content, &format, prompt.trim(), &sessions)
        .map_err(|e| e.to_string())?;
    state
        .store
        .lock()
        .await
        .get_make_output(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "the output did not survive being saved".to_string())
}

/// Everything a folder has been made into, newest first. Null folder is all.
#[tauri::command]
pub async fn make_outputs(
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<Vec<crate::store::MakeOutputRow>, String> {
    state.store.lock().await.list_make_outputs(folder).map_err(|e| e.to_string())
}

/// One output, by id.
#[tauri::command]
pub async fn make_output(
    state: State<'_, AppState>,
    id: i64,
) -> Result<crate::store::MakeOutputRow, String> {
    state
        .store
        .lock()
        .await
        .get_make_output(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no output {id}"))
}

/// Write an output's text back — typed by hand on the outputs page.
///
/// The revision thread is dropped along with it: the model's copy of the
/// document is now wrong, and "make it shorter" pointing at words that are
/// no longer there is worse than starting the chat over.
#[tauri::command]
pub async fn update_make_output(
    state: State<'_, AppState>,
    id: i64,
    content: String,
    title: Option<String>,
) -> Result<(), String> {
    state
        .store
        .lock()
        .await
        .update_make_output(id, &content, title.as_deref())
        .map_err(|e| e.to_string())?;
    state.output_threads.lock().await.remove(&id);
    Ok(())
}

#[tauri::command]
pub async fn delete_make_output(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state.store.lock().await.trash_make_output(id).map_err(|e| e.to_string())?;
    state.output_threads.lock().await.remove(&id);
    Ok(())
}

/// Put an output out of the way, or bring it back.
#[tauri::command]
pub async fn set_make_output_archived(
    state: State<'_, AppState>,
    id: i64,
    archived: bool,
) -> Result<(), String> {
    state.store.lock().await.set_make_output_archived(id, archived).map_err(|e| e.to_string())
}

/// Ask for a revision to something that was made, and keep the result.
///
/// The thread is per output and seeded with the document itself, so each
/// instruction arrives as a refinement of the one before rather than as a
/// fresh reading of a text the model has to be handed again. The model
/// returns the whole revised document — partial edits from here would have
/// to be merged somewhere, and nowhere merges prose well.
#[tauri::command]
pub async fn compose_revise_output(
    state: State<'_, AppState>,
    id: i64,
    instruction: String,
) -> Result<ReviseResult, String> {
    let instruction = instruction.trim().to_string();
    if instruction.is_empty() {
        return Err("nothing asked".into());
    }

    let (provider, model) = {
        let active = state.active.lock().await;
        let a = active.as_ref().ok_or("no model selected yet")?;
        (a.provider.clone(), a.model.clone())
    };
    let current = state
        .store
        .lock()
        .await
        .get_make_output(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no output {id}"))?;

    let mut threads = state.output_threads.lock().await;
    let thread = threads.entry(id).or_insert_with(|| {
        vec![crate::llm::types::Message {
            role: crate::llm::types::Role::Assistant,
            content: current.content.clone(),
        }]
    });

    let request = crate::llm::ChatRequest {
        model,
        messages: {
            let mut m = thread.clone();
            m.push(crate::llm::types::Message {
                role: crate::llm::types::Role::User,
                content: instruction.clone(),
            });
            m
        },
        system: Some(
            "You are revising a document with the person who made it. The document \
             is the first message in this conversation; each later message is an \
             instruction for changing it.\n\n\
             - Answer with the complete revised document and nothing else — no \
             preamble, no summary of what you changed.\n\
             - Keep its shape: if it was headings and prose, it stays headings \
             and prose; if it was slides, it stays slides.\n\
             - Change only what the instruction asks for.\n\
             - The thinking the document was made from is theirs. Do not add \
             positions that are not in it.\n\
             - When the instruction asks for a file to be written out, end the \
             reply with one export line, as the Make tab documents it: \
             `::export <format> <file name>` with format one of pdf, docx, \
             pptx, md — and nothing after it."
                .to_string(),
        ),
        reasoning: state.settings.lock().await.reasoning,
    };

    match provider.chat_stream(&request, &|_, _| {}).await {
        Ok(reply) => {
            // The same one command the main Make thread has: a revision may end
            // in `::export …`, and the file it names gets written here, from
            // the revised document, so the chat's answer is a file too.
            let (document, directive) = crate::compose::split_export(&reply);
            let mut exports = Vec::new();
            let mut export_error = None;
            if let Some(d) = directive {
                match export_composed_file(&state, document, &d.format, &d.name).await {
                    Ok(f) => exports.push(f),
                    Err(e) => {
                        tracing::warn!(error = %e, "export directive failed");
                        export_error = Some(e);
                    }
                }
            }
            thread.push(crate::llm::types::Message {
                role: crate::llm::types::Role::User,
                content: instruction,
            });
            thread.push(crate::llm::types::Message {
                role: crate::llm::types::Role::Assistant,
                content: reply.clone(),
            });
            state
                .store
                .lock()
                .await
                .update_make_output(id, document, None)
                .map_err(|e| e.to_string())?;
            let output = state
                .store
                .lock()
                .await
                .get_make_output(id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "the revision did not survive being saved".to_string())?;
            Ok(ReviseResult { output, exports, export_error })
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Throw away one output's revision thread, keeping the document.
#[tauri::command]
pub async fn clear_output_thread(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state.output_threads.lock().await.remove(&id);
    Ok(())
}

/// Put the Make tab's instructions back to what they shipped as.
#[tauri::command]
pub async fn reset_presets(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<Settings, String> {
    let mut settings = state.settings.lock().await.clone();
    settings.presets = crate::settings::restore_default_presets(&settings.presets);
    settings.save(&state.data_dir).map_err(|e| e.to_string())?;
    *state.settings.lock().await = settings.clone();
    let _ = app.emit("settings:changed", settings.clone());
    Ok(settings)
}

/// Write a Make instruction from a sample of the wanted result and a list of
/// things it must not do. Returns the wording only; saving it is the page's.
#[tauri::command]
pub async fn write_preset_prompt(
    state: State<'_, AppState>,
    sample: String,
    avoid: Vec<String>,
) -> Result<String, String> {
    if sample.trim().is_empty() {
        return Err("Paste an example of what you want first.".into());
    }
    let (provider, model) = {
        let active = state.active.lock().await;
        let a = active.as_ref().ok_or("No model is loaded. Pick one first.")?;
        (a.provider.clone(), a.model.clone())
    };
    let request = crate::llm::ChatRequest {
        model,
        messages: vec![crate::llm::types::Message {
            role: crate::llm::types::Role::User,
            content: crate::compose::helper::build(&sample, &avoid),
        }],
        system: Some(crate::compose::helper::system()),
        reasoning: state.settings.lock().await.reasoning,
    };
    let written = provider.chat_stream(&request, &|_, _| {}).await.map_err(|e| e.to_string())?;
    let written = written.trim().to_string();
    if written.is_empty() {
        return Err("The model came back with nothing. Try again.".into());
    }
    Ok(written)
}

/// One turn of the in-app helper's conversation.
///
/// Close the app.
///
/// Bubik's, and only Bubik's: he is allowed to walk out when he has had
/// enough of being insulted. Safe to do at any moment because nothing here is
/// held only in memory — the draft and the live conversation are written to
/// disk as they are typed (`persist_live`, `save_draft`), so quitting loses a
/// scroll position and nothing else.
#[tauri::command]
pub async fn close_app(app: tauri::AppHandle) -> Result<(), String> {
    tracing::info!("the helper closed the app");
    app.exit(0);
    Ok(())
}

/// The frontend builds the whole request — the app's documentation, a
/// snapshot of folders and settings, the conversation so far — so nothing
/// here is kept, and nothing reaches the chat or is read for ideas.
#[derive(Deserialize)]
pub struct HelperMessage {
    pub role: String,
    pub content: String,
}

#[tauri::command]
pub async fn helper_send(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    system: String,
    messages: Vec<HelperMessage>,
) -> Result<String, String> {
    let (provider, model) = {
        let active = state.active.lock().await;
        let a = active.as_ref().ok_or("No model is loaded. Pick one with the model pill first.")?;
        (a.provider.clone(), a.model.clone())
    };
    let request = crate::llm::ChatRequest {
        model,
        messages: messages
            .into_iter()
            .map(|m| crate::llm::types::Message {
                role: if m.role == "assistant" {
                    crate::llm::types::Role::Assistant
                } else {
                    crate::llm::types::Role::User
                },
                content: m.content,
            })
            .collect(),
        system: Some(system),
        reasoning: false,
    };
    let emitter = app.clone();
    let reply = provider
        .chat_stream(&request, &move |kind, text| {
            if kind == ChunkKind::Content {
                let _ = emitter.emit("helper:token", Token { text: text.to_string() });
            }
        })
        .await
        .map_err(|e| e.to_string())?;
    Ok(reply)
}

/// Guess what the person will type next to the helper. Quiet: no token events.
#[tauri::command]
pub async fn helper_suggest(
    state: State<'_, AppState>,
    system: String,
    messages: Vec<HelperMessage>,
) -> Result<String, String> {
    let (provider, model) = {
        let active = state.active.lock().await;
        let Some(a) = active.as_ref() else { return Ok(String::new()) };
        (a.provider.clone(), a.model.clone())
    };
    let transcript = messages
        .iter()
        .rev()
        .take(6)
        .rev()
        .map(|m| {
            format!("{}: {}", if m.role == "assistant" { "Helper" } else { "User" }, m.content)
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let request = crate::llm::ChatRequest {
        model,
        messages: vec![crate::llm::types::Message {
            role: crate::llm::types::Role::User,
            content: format!(
                "{transcript}\n\nWrite the single short message the user is most likely to send next, \
                 in their voice, under 12 words. Reply with that message only: no quotes, no preamble."
            ),
        }],
        system: Some(system),
        reasoning: false,
    };
    let reply = provider.chat_stream(&request, &|_, _| {}).await.map_err(|e| e.to_string())?;
    let line = reply.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    Ok(line.trim_matches(|c| c == '"' || c == '\'' || c == '`').to_string())
}

/// Read the helper's system prompt into a local model ahead of the question.
///
/// Local servers keep the processed prompt, so the first real question only
/// pays for what comes after it. Stops at the first token: nothing is kept.
/// Cloud models are left alone — this would be a paid request.
#[tauri::command]
pub async fn helper_warm(state: State<'_, AppState>, system: String) -> Result<(), String> {
    let (provider, model, kind) = {
        let active = state.active.lock().await;
        let Some(a) = active.as_ref() else { return Ok(()) };
        (a.provider.clone(), a.model.clone(), a.kind)
    };
    if !matches!(kind, LocalKind::Ollama | LocalKind::LmStudio | LocalKind::Embedded) {
        return Ok(());
    }
    let request = crate::llm::ChatRequest {
        model,
        messages: vec![crate::llm::types::Message {
            role: crate::llm::types::Role::User,
            content: "Hi".to_string(),
        }],
        system: Some(system),
        reasoning: false,
    };
    let first = std::sync::Arc::new(tokio::sync::Notify::new());
    let seen = first.clone();
    let on = move |_: ChunkKind, _: &str| seen.notify_one();
    tokio::select! {
        _ = provider.chat_stream(&request, &on) => {}
        _ = first.notified() => {}
        _ = tokio::time::sleep(std::time::Duration::from_secs(120)) => {}
    }
    Ok(())
}

/// Give an idea a new short title. The claim and its quotes are untouched.
#[tauri::command]
pub async fn rename_idea(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    idea_id: i64,
    title: String,
) -> Result<(), String> {
    let title = title.trim();
    if title.is_empty() {
        return Err("a title cannot be empty".into());
    }
    state.store.lock().await.rename_idea(idea_id, title).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Rename a tag on every idea that carries it. An empty `to` removes it.
#[tauri::command]
pub async fn rename_tag(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    from: String,
    to: String,
) -> Result<usize, String> {
    let n = state.store.lock().await.rename_tag(&from, to.trim()).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(n)
}

/// Give a conversation its category by hand, from the rail's picker. A category
/// is one word, and once given it is locked as the person's own. An empty string
/// clears it.
#[tauri::command]
pub async fn set_session_category(
    state: State<'_, AppState>,
    session_id: i64,
    category: String,
) -> Result<(), String> {
    let clean = category.split_whitespace().next().unwrap_or_default().to_lowercase();
    state.store.lock().await.set_session_category(session_id, &clean).map_err(|e| e.to_string())?;
    Ok(())
}

/// The kinds a category can sit under, and the categories the person added
/// with theirs — what the picker needs to add one.
#[derive(Serialize)]
pub struct CategoryKinds {
    pub kinds: Vec<(String, String)>,
    pub custom: Vec<CategoryMeta>,
    /// The defaults, each with its fixed kind and line.
    pub defaults: Vec<CategoryMeta>,
    /// Defaults the person hid.
    pub hidden: Vec<String>,
    /// How many conversations wear each category.
    pub usage: Vec<(String, i64)>,
}

#[tauri::command]
pub async fn category_kinds(state: State<'_, AppState>) -> Result<CategoryKinds, String> {
    let store = state.store.lock().await;
    let custom = store.category_meta().map_err(|e| e.to_string())?;
    let hidden = store.hidden_categories().map_err(|e| e.to_string())?;
    let usage = store.category_usage().map_err(|e| e.to_string())?;
    let kinds =
        crate::store::CATEGORY_KINDS.iter().map(|(k, h)| (k.to_string(), h.to_string())).collect();
    let defaults = crate::store::DEFAULT_CATEGORIES
        .iter()
        .map(|(n, k, h)| CategoryMeta {
            name: n.to_string(),
            kind: k.to_string(),
            hint: h.to_string(),
        })
        .collect();
    Ok(CategoryKinds { kinds, custom, defaults, hidden, usage })
}

/// Rename a category the person added, on every conversation wearing it.
#[tauri::command]
pub async fn rename_category(
    state: State<'_, AppState>,
    from: String,
    to: String,
) -> Result<usize, String> {
    let one = |w: &str| w.split_whitespace().next().unwrap_or_default().to_lowercase();
    state.store.lock().await.rename_category(&one(&from), &one(&to)).map_err(|e| e.to_string())
}

/// Delete a category from every conversation; a default is hidden instead.
#[tauri::command]
pub async fn delete_category(state: State<'_, AppState>, name: String) -> Result<usize, String> {
    let name = name.split_whitespace().next().unwrap_or_default().to_lowercase();
    state.store.lock().await.delete_category(&name).map_err(|e| e.to_string())
}

/// Bring every hidden default back.
#[tauri::command]
pub async fn reset_default_categories(state: State<'_, AppState>) -> Result<(), String> {
    state.store.lock().await.reset_hidden_categories().map_err(|e| e.to_string())
}

/// Say which kind a category the person added sits under, and what it holds,
/// as a default has.
#[tauri::command]
pub async fn set_category_meta(
    state: State<'_, AppState>,
    name: String,
    kind: String,
    hint: String,
) -> Result<(), String> {
    let name = name.split_whitespace().next().unwrap_or_default().to_lowercase();
    let kind = kind.trim().to_lowercase();
    if name.is_empty() || !crate::store::CATEGORY_KINDS.iter().any(|(k, _)| *k == kind) {
        return Err("a category needs a name and one of the kinds".into());
    }
    state.store.lock().await.set_category_meta(&name, &kind, &hint).map_err(|e| e.to_string())
}

/// What the model makes of a category the person is about to add.
#[derive(Debug, Default, Serialize, PartialEq)]
pub struct CategorySuggestion {
    pub kind: Option<String>,
    pub hint: Option<String>,
    /// The name is a subject, not something a person does in a conversation.
    pub topic: bool,
    /// A category already there that covers the same talks.
    pub close: Option<String>,
}

/// Ask the model which kind a new category sits under, a line for what it
/// holds, and whether it is really a subject or a near-copy of one already
/// there. Only advice for the picker: with no model, nothing is suggested.
#[tauri::command]
pub async fn suggest_category_meta(
    state: State<'_, AppState>,
    name: String,
) -> Result<CategorySuggestion, String> {
    let (provider, model) = {
        let active = state.active.lock().await;
        let Some(a) = active.as_ref() else { return Ok(CategorySuggestion::default()) };
        (a.provider.clone(), a.model.clone())
    };
    let name = name.split_whitespace().next().unwrap_or_default().to_lowercase();
    if name.is_empty() {
        return Ok(CategorySuggestion::default());
    }
    let folder = *state.current_folder.lock().await;
    let (allowed, custom) = {
        let store = state.store.lock().await;
        (guessable_categories(&store, Some(folder)), store.category_meta().unwrap_or_default())
    };
    let menu = category_menu(&allowed, &custom);
    let request = crate::llm::ChatRequest {
        model,
        messages: vec![Message { role: Role::User, content: format!("New category: {name}") }],
        system: Some(format!(
            "The person is adding a category for sorting their conversations. A category \
             names what the person is DOING in a conversation, never its subject. \
             Return JSON only, on one line: \
             {{\"kind\":\"...\",\"hint\":\"...\",\"topic\":\"yes|no\",\"close\":\"...\"}}. \
             kind: the ONE kind below it belongs under. hint: under 10 words saying which \
             conversations go in it. topic: yes if the name is a subject (like health, \
             money, politics) rather than an activity. close: the one existing category \
             below that already holds the same conversations, or empty.\n{menu}"
        )),
        reasoning: false,
    };
    let reply = provider.chat_stream(&request, &|_, _| {}).await.map_err(|e| e.to_string())?;
    Ok(parse_category_suggestion(&reply, &name, &allowed))
}

fn parse_category_suggestion(reply: &str, name: &str, allowed: &[String]) -> CategorySuggestion {
    let field = |key: &str| json_field(reply, key);
    CategorySuggestion {
        kind: field("kind")
            .map(|k| k.to_lowercase())
            .filter(|k| crate::store::CATEGORY_KINDS.iter().any(|(n, _)| n == k)),
        hint: field("hint"),
        topic: field("topic").is_some_and(|t| t.eq_ignore_ascii_case("yes")),
        close: field("close").and_then(|c| sanitize_category(c, allowed)).filter(|c| c != name),
    }
}

/// Run one export command the Make tab's model wrote, by hand.
///
/// The directive loop runs inside `compose_send`, but a failed run should not
/// mean asking the model all over again to get the same bytes — so the same
/// file writer is reachable on its own.
#[tauri::command]
pub async fn export_composed(
    state: State<'_, AppState>,
    content: String,
    format: String,
    name: String,
) -> Result<ExportedFile, String> {
    export_composed_file(&state, &content, &format, &name).await
}

/// What came of an export, so the page can say more than "done".
#[derive(Serialize)]
pub struct BookWritten {
    pub path: String,
    pub ideas: usize,
    pub chapters: usize,
    /// Set when the book came out missing something worth mentioning.
    pub note: Option<&'static str>,
}

#[tauri::command]
pub async fn folders(state: State<'_, AppState>) -> Result<Vec<crate::store::Folder>, String> {
    state.store.lock().await.folders().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn create_folder(state: State<'_, AppState>, name: String) -> Result<i64, String> {
    if name.trim().is_empty() {
        return Err("a folder needs a name".into());
    }
    state.store.lock().await.create_folder(&name).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn rename_folder(
    state: State<'_, AppState>,
    folder_id: i64,
    name: String,
) -> Result<(), String> {
    if name.trim().is_empty() {
        return Err("a folder needs a name".into());
    }
    state.store.lock().await.rename_folder(folder_id, &name).map_err(|e| e.to_string())
}

/// Remove a folder. Whatever was filed in it goes back to Root.
#[tauri::command]
pub async fn delete_folder(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder_id: i64,
) -> Result<(), String> {
    state.store.lock().await.delete_folder(folder_id).map_err(|e| e.to_string())?;
    // Deleted the folder the app was standing in: go back to Root, and say so
    // in the settings, or the next start would open where the folder used to be.
    if *state.current_folder.lock().await == folder_id {
        let mut settings = state.settings.lock().await.clone();
        settings.current_folder = crate::store::ROOT_FOLDER;
        settings.save(&state.data_dir).map_err(|e| e.to_string())?;
        *state.settings.lock().await = settings.clone();
        let _ = app.emit("settings:changed", settings);
        *state.current_folder.lock().await = crate::store::ROOT_FOLDER;
    }
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Every folder merge ever made, newest first.
#[tauri::command]
pub async fn folder_merges(
    state: State<'_, AppState>,
) -> Result<Vec<crate::store::FolderMerge>, String> {
    state.store.lock().await.folder_merges().map_err(|e| e.to_string())
}

/// Take a merge apart again; returns the restored folder's id.
#[tauri::command]
pub async fn unmerge_folders(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    merge_id: i64,
) -> Result<i64, String> {
    let id = state.store.lock().await.unmerge_folders(merge_id).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(id)
}

/// Fold one folder into another, moving everything it holds across.
#[tauri::command]
pub async fn merge_folders(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    from: i64,
    into: i64,
) -> Result<(), String> {
    state.store.lock().await.merge_folders(from, into).map_err(|e| e.to_string())?;
    // Standing in the folder that just went away: follow its contents.
    if *state.current_folder.lock().await == from {
        let target = if into == 0 { crate::store::ROOT_FOLDER } else { into };
        let mut settings = state.settings.lock().await.clone();
        settings.current_folder = target;
        settings.save(&state.data_dir).map_err(|e| e.to_string())?;
        *state.settings.lock().await = settings.clone();
        let _ = app.emit("settings:changed", settings);
        *state.current_folder.lock().await = target;
    }
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Which folder the conversation being had now will be filed into.
#[tauri::command]
pub async fn current_folder(state: State<'_, AppState>) -> Result<i64, String> {
    Ok(*state.current_folder.lock().await)
}

/// File into this folder from here on — and remember it.
///
/// It used to live only in memory, so a restart opened Root again: everything
/// on screen is scoped to one folder, and the folder's conversations, ideas,
/// map and digest queue all looked gone until the folder was picked again.
#[tauri::command]
pub async fn set_current_folder(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder_id: i64,
) -> Result<(), String> {
    let mut settings = state.settings.lock().await.clone();
    settings.current_folder = folder_id;
    settings.save(&state.data_dir).map_err(|e| e.to_string())?;
    *state.settings.lock().await = settings.clone();
    let _ = app.emit("settings:changed", settings);
    *state.current_folder.lock().await = folder_id;
    Ok(())
}

/// A folder holding ideas the live conversation recalled that the folder it
/// would be filed into does not. `count` is how many distinct ideas.
#[derive(Debug, Serialize)]
pub struct ForeignReference {
    pub folder_id: i64,
    pub name: String,
    pub count: i64,
}

/// Folders whose ideas the live conversation recalled but the one it is about
/// to be filed into does not hold.
///
/// Checked before filing: a conversation begun in one folder and carried on in
/// another still points back at the first, and filing it in the second would
/// leave those connections behind. The window asks whether to switch instead.
#[tauri::command]
pub async fn foreign_recall_folders(
    state: State<'_, AppState>,
    folder: i64,
) -> Result<Vec<ForeignReference>, String> {
    let (uid, since) = {
        let session = state.session.lock().await;
        match session.as_ref() {
            Some(s) => (s.uid.clone(), s.started_at.to_rfc3339()),
            None => return Ok(Vec::new()),
        }
    };
    let rows = state
        .store
        .lock()
        .await
        .recalls_elsewhere(&uid, &since, folder)
        .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(folder_id, name, count)| ForeignReference { folder_id, name, count })
        .collect())
}

/// Move a conversation, the ideas it produced and the notes it became to
/// another folder.
#[tauri::command]
pub async fn move_session(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: i64,
    folder_id: i64,
) -> Result<(), String> {
    state
        .store
        .lock()
        .await
        .set_session_folder(session_id, folder_id)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    let _ = app.emit("notes:changed", ());
    Ok(())
}

#[tauri::command]
pub async fn rename_session(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: i64,
    title: String,
) -> Result<(), String> {
    state.store.lock().await.rename_session(session_id, &title).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

#[tauri::command]
pub async fn set_session_archived(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: i64,
    archived: bool,
) -> Result<(), String> {
    state
        .store
        .lock()
        .await
        .set_session_archived(session_id, archived)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    let _ = app.emit("notes:changed", ());
    Ok(())
}

#[tauri::command]
pub async fn mark_session_opened(
    state: State<'_, AppState>,
    session_id: i64,
) -> Result<(), String> {
    state.store.lock().await.touch_session_opened(session_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_idea(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    idea_id: i64,
) -> Result<(), String> {
    state.store.lock().await.trash_idea(idea_id).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

// ------------------------------------------------------------ settings

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    Ok(state.settings.lock().await.clone())
}

/// Save settings and apply the ones that take effect immediately.
#[tauri::command]
pub async fn save_settings(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<Settings, String> {
    // What was saved before, so a save can tell what this one actually changed.
    let previous = state.settings.lock().await.clone();
    settings.save(&state.data_dir).map_err(|e| e.to_string())?;
    crate::settings::pin_language(settings.language);
    crate::llm::openai_compat::pin_router_routes(settings.router_routes.clone());
    *state.settings.lock().await = settings.clone();

    // Only when *this* save changed the choice.
    //
    // It used to compare the saved choice against the live provider and switch
    // whenever they differed — which meant every unrelated save, a voice
    // toggle, a slider, dismissing a dialog, dragged the model back to
    // whatever the file said. With a stale entry naming a server that is no
    // longer running, that silently replaced a working model with a dead one
    // and the next message failed against a host nobody had chosen.
    if settings.chat != previous.chat {
        if let Some(choice) = &settings.chat {
            set_active(&state, choice.kind, &choice.host, &choice.model).await;
        }
    }

    if settings.extraction != previous.extraction {
        if let Some(choice) = &settings.extraction {
            *state.extractor.lock().await = Some(Extractor {
                provider: detect::extractor(choice.kind, &choice.host, &choice.model),
                label: choice.kind.label().to_string(),
                model: choice.model.clone(),
            });
        }
    }

    let _ = app.emit("settings:changed", settings.clone());
    Ok(settings)
}

/// Which models are in use right now.
#[derive(Serialize, Clone)]
pub struct ActiveModels {
    pub chat: Option<Selected>,
    pub extraction: Option<Selected>,
}

#[tauri::command]
pub async fn active_models(state: State<'_, AppState>) -> Result<ActiveModels, String> {
    let chat = state.active.lock().await.as_ref().map(|a| Selected {
        kind: a.kind,
        label: a.kind.label().to_string(),
        model: a.model.clone(),
    });
    let extraction = state.extractor.lock().await.as_ref().map(|e| Selected {
        // `kind` is informational here; the label is what the UI shows.
        kind: LocalKind::LmStudio,
        label: e.label.clone(),
        model: e.model.clone(),
    });
    Ok(ActiveModels { chat, extraction })
}

/// Choose the model for one role.
#[tauri::command]
pub async fn choose_model(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    role: String,
    kind: LocalKind,
    host: String,
    model: String,
) -> Result<(), String> {
    let choice = ModelChoice { kind, host: host.clone(), model: model.clone() };
    let mut settings = state.settings.lock().await.clone();
    match role.as_str() {
        "chat" => settings.chat = Some(choice),
        "extraction" => settings.extraction = Some(choice),
        other => return Err(format!("unknown role {other}")),
    }
    drop(settings.save(&state.data_dir));
    *state.settings.lock().await = settings.clone();

    let before = state.active.lock().await.as_ref().map(|a| a.model.clone());
    match role.as_str() {
        "chat" => {
            set_active(&state, kind, &host, &model).await;
        }
        _ => {
            *state.extractor.lock().await = Some(Extractor {
                provider: detect::extractor(kind, &host, &model),
                label: kind.label().to_string(),
                model: model.clone(),
            });
        }
    }

    let _ = app.emit("settings:changed", settings);
    if role == "chat" && before.as_deref() != Some(model.as_str()) {
        drop_auto_reasoning(&app, &state).await;
    }
    Ok(())
}

/// Where transcripts are written, so Settings can show it.
#[tauri::command]
pub async fn transcripts_dir(state: State<'_, AppState>) -> Result<String, String> {
    Ok(state.settings.lock().await.transcripts_path(&state.md_dir).to_string_lossy().to_string())
}

/// Move where transcripts are written from here on.
///
/// Only new ones. Transcripts already on disk stay where they were written —
/// moving a folder of files behind someone's back is not a settings change,
/// and the app is not the only thing that may be pointing at them.
///
/// An empty path means "back to the default", which is how the setting starts.
#[tauri::command]
pub async fn set_transcripts_dir(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<String, String> {
    let trimmed = path.trim().to_string();
    if !trimmed.is_empty() {
        let dir = std::path::Path::new(&trimmed);
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot use {trimmed}: {e}"))?;
        // Being able to name a folder is not the same as being able to write
        // in it, and finding that out at the moment a session is archived is
        // finding it out too late.
        let probe = dir.join(".aigraph-write-test");
        std::fs::write(&probe, b"").map_err(|e| format!("cannot write in {trimmed}: {e}"))?;
        let _ = std::fs::remove_file(&probe);
    }
    let mut settings = state.settings.lock().await.clone();
    settings.transcripts_dir = trimmed;
    settings.save(&state.data_dir).map_err(|e| e.to_string())?;
    *state.settings.lock().await = settings.clone();
    let _ = app.emit("settings:changed", settings.clone());
    Ok(settings.transcripts_path(&state.md_dir).to_string_lossy().to_string())
}

/// Re-extract every archived session.
///
/// The prompts change as this develops, and old sessions otherwise keep whatever
/// the prompt of the day produced.
#[tauri::command]
pub async fn reextract_all(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<usize, String> {
    // Queue only. Nothing is cleared and nothing starts: the conversations go
    // into the digest with the ideas they already have, and the reading begins
    // when the person asks for it. A never-read conversation is left to be read
    // normally; a conversation already reading is left alone. Archived
    // conversations are skipped — they were deliberately set aside.
    let queued = state.store.lock().await.queue_reread(folder).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(queued)
}

// ------------------------------------------------------------ API keys

#[derive(Serialize, Clone)]
pub struct KeyStatus {
    /// Whether a key is stored. The key itself is never sent to the frontend.
    pub anthropic: bool,
    /// Whether the `claude` CLI is on PATH.
    pub claude_cli: bool,
    pub openrouter: bool,
}

#[tauri::command]
pub async fn key_status() -> Result<KeyStatus, String> {
    Ok(KeyStatus {
        anthropic: crate::secrets::get(crate::secrets::ANTHROPIC).is_some(),
        claude_cli: crate::llm::claude_cli::ClaudeCli::is_available(),
        openrouter: crate::secrets::get(crate::secrets::OPENROUTER).is_some(),
    })
}

/// Store an Anthropic API key in the OS keychain.
///
/// Checked against the API before saving, so a typo is caught here rather than
/// surfacing later as a failed extraction.
#[tauri::command]
pub async fn set_anthropic_key(key: String, remember: Option<bool>) -> Result<Vec<String>, String> {
    let key = key.trim().to_string();
    if key.is_empty() {
        return Err("no key given".into());
    }
    let models = crate::llm::anthropic::Anthropic::new(key.clone(), "")
        .list_models()
        .await
        .map_err(|e| e.to_string())?;
    crate::secrets::set(crate::secrets::ANTHROPIC, &key, remember.unwrap_or(false))
        .map_err(|e| e.to_string())?;
    Ok(models)
}

#[tauri::command]
pub async fn clear_anthropic_key() -> Result<(), String> {
    crate::secrets::delete(crate::secrets::ANTHROPIC).map_err(|e| e.to_string())
}

/// Store an OpenRouter key, after asking it what it can reach.
///
/// Same contract as the Anthropic one: the listing is the check, so a typo
/// fails here rather than three screens later as a chat that will not send.
#[tauri::command]
pub async fn set_openrouter_key(
    key: String,
    remember: Option<bool>,
) -> Result<Vec<String>, String> {
    let key = key.trim().to_string();
    if key.is_empty() {
        return Err("no key given".into());
    }
    let models = crate::llm::openai_compat::OpenAiCompat::new(
        crate::llm::detect::OPENROUTER_HOST,
        "",
        Some(key.clone()),
        "openrouter",
    )
    .list_models()
    .await
    .map_err(|e| format!("OpenRouter would not answer with that key: {e}"))?;

    // So the picker has the list even if the very next probe times out.
    crate::llm::detect::remember_router_models(&models);
    crate::secrets::set(crate::secrets::OPENROUTER, &key, remember.unwrap_or(false))
        .map_err(|e| e.to_string())?;
    Ok(models)
}

#[tauri::command]
pub async fn clear_openrouter_key() -> Result<(), String> {
    crate::secrets::delete(crate::secrets::OPENROUTER).map_err(|e| e.to_string())
}

// ------------------------------------------------- checking a model answers

/// What one model-versus-provider check came to.
#[derive(Serialize)]
pub struct ModelTest {
    pub ok: bool,
    /// The round trip, in milliseconds — "works" is worth a number, and a
    /// working but minutes-slow model is worth knowing before the work starts.
    pub ms: u64,
    pub reply: String,
    pub error: Option<String>,
}

/// Ask the chosen model, through its own provider, to say something.
///
/// The lists the pickers show come from the *server*, and they say nothing
/// about whether a particular model answers: an OpenRouter id that key cannot
/// route, a model on LM Studio that lists but is not loaded, a name the CLI
/// does not recognise. The only honest check is a tiny real request.
#[tauri::command]
pub async fn test_model(kind: LocalKind, host: String, model: String) -> Result<ModelTest, String> {
    let provider = detect::chat_provider(kind, &host, &model);
    let request = crate::llm::ChatRequest {
        model,
        messages: vec![crate::llm::types::Message {
            role: crate::llm::types::Role::User,
            content: "This is a connection test. Reply with the single word OK.".to_string(),
        }],
        system: None,
        reasoning: false,
    };
    let started = std::time::Instant::now();
    let noop = |_: crate::llm::ChunkKind, _: &str| {};
    // Generous on purpose: an embedded model loading its weights into memory is
    // part of the cost the person is being asked to sit through, and a test
    // that dies at 5s would report the best local setup as broken.
    let waited = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        provider.chat_stream(&request, &noop).await
    })
    .await;
    let ms = started.elapsed().as_millis() as u64;
    Ok(match waited {
        Ok(Ok(reply)) => {
            ModelTest { ok: true, ms, reply: reply.trim().chars().take(120).collect(), error: None }
        }
        Ok(Err(e)) => ModelTest { ok: false, ms, reply: String::new(), error: Some(e.to_string()) },
        Err(_) => ModelTest {
            ok: false,
            ms,
            reply: String::new(),
            error: Some("no answer within 60s".to_string()),
        },
    })
}

/// One real task put to a model, for the helper comparing models on a use
/// case: the answer (cut short) and how long it took.
#[tauri::command]
pub async fn trial_model(
    kind: LocalKind,
    host: String,
    model: String,
    prompt: String,
) -> Result<ModelTest, String> {
    let provider = detect::chat_provider(kind, &host, &model);
    let request = crate::llm::ChatRequest {
        model,
        messages: vec![crate::llm::types::Message {
            role: crate::llm::types::Role::User,
            content: prompt,
        }],
        system: None,
        reasoning: false,
    };
    let started = std::time::Instant::now();
    let noop = |_: crate::llm::ChunkKind, _: &str| {};
    let waited = tokio::time::timeout(std::time::Duration::from_secs(120), async {
        provider.chat_stream(&request, &noop).await
    })
    .await;
    let ms = started.elapsed().as_millis() as u64;
    Ok(match waited {
        Ok(Ok(reply)) => {
            ModelTest { ok: true, ms, reply: reply.trim().chars().take(700).collect(), error: None }
        }
        Ok(Err(e)) => ModelTest { ok: false, ms, reply: String::new(), error: Some(e.to_string()) },
        Err(_) => ModelTest {
            ok: false,
            ms,
            reply: String::new(),
            error: Some("no answer within 120s".to_string()),
        },
    })
}

// ------------------------------------------------- the OpenRouter catalogue

/// One model from OpenRouter's public listing, with the fields worth filtering
/// by. Prices are per *million* tokens — the API quotes per single token, and
/// the extra three zeroes every row would need to say so.
#[derive(Clone, Serialize)]
pub struct OpenRouterModel {
    pub id: String,
    pub name: String,
    pub context: i64,
    pub prompt_price: f64,
    pub completion_price: f64,
    /// Unix seconds; newest first is the order OpenRouter itself ships in.
    pub created: i64,
    /// Input kinds the model takes — "text" alone, or "text" plus "image".
    pub modalities: Vec<String>,
    pub tools: bool,
    pub reasoning: bool,
    /// Reasoning cannot be turned off, so every answer waits on the thinking.
    pub reasoning_mandatory: bool,
    /// Takes a JSON schema and holds its answer to it. Reads depend on this:
    /// without it the ideas come back as prose the parser has to dig out of.
    pub structured: bool,
    /// No endpoint of this model is on OpenRouter's zero-data-retention list,
    /// so whichever provider serves it may keep the prompts, or train on them.
    /// False when the list could not be fetched: unknown is not a warning.
    pub keeps_data: bool,
}

const OPENROUTER_CATALOG_URL: &str = "https://openrouter.ai/api/v1/models";
/// Every endpoint that keeps nothing of a request. Public, like the listing.
const OPENROUTER_ZDR_URL: &str = "https://openrouter.ai/api/v1/endpoints/zdr";

/// The catalogue, fresh from OpenRouter. No key is needed — the listing is
/// public — and it is remembered for a few minutes so flipping filters is not
/// a download each time.
#[tauri::command]
pub async fn openrouter_catalog(
    state: State<'_, AppState>,
) -> Result<Vec<OpenRouterModel>, String> {
    const TTL: std::time::Duration = std::time::Duration::from_secs(600);
    {
        let cache = state.router_catalog.lock().await;
        if let Some((at, models)) = cache.as_ref() {
            if at.elapsed() < TTL {
                return Ok(models.clone());
            }
        }
    }

    #[derive(Deserialize)]
    struct Listing {
        data: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        id: String,
        #[serde(default)]
        name: String,
        #[serde(default)]
        context_length: i64,
        #[serde(default)]
        created: i64,
        #[serde(default)]
        pricing: Pricing,
        #[serde(default)]
        architecture: Architecture,
        #[serde(default)]
        supported_parameters: Vec<String>,
        /// `{"mandatory": true, "default_effort": "max", …}` where the model
        /// cannot be asked not to think.
        #[serde(default)]
        reasoning: Option<ReasoningMeta>,
    }
    #[derive(Deserialize, Default)]
    struct ReasoningMeta {
        #[serde(default)]
        mandatory: bool,
    }
    #[derive(Deserialize, Default)]
    struct Pricing {
        #[serde(default)]
        prompt: String,
        #[serde(default)]
        completion: String,
    }
    #[derive(Deserialize, Default)]
    struct Architecture {
        #[serde(default)]
        input_modalities: Vec<String>,
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let listing: Listing = client
        .get(OPENROUTER_CATALOG_URL)
        .send()
        .await
        .map_err(|e| format!("OpenRouter did not answer: {e}"))?
        .error_for_status()
        .map_err(|e| format!("OpenRouter refused the listing: {e}"))?
        .json()
        .await
        .map_err(|e| format!("OpenRouter's listing did not parse: {e}"))?;

    #[derive(Deserialize)]
    struct ZdrListing {
        data: Vec<ZdrEndpoint>,
    }
    #[derive(Deserialize)]
    struct ZdrEndpoint {
        model_id: String,
    }
    let zdr: Option<std::collections::HashSet<String>> = async {
        let l: ZdrListing = client
            .get(OPENROUTER_ZDR_URL)
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .json()
            .await
            .ok()?;
        Some(l.data.into_iter().map(|e| e.model_id).collect())
    }
    .await;

    let per_million = |s: &str| s.parse::<f64>().unwrap_or(0.0) * 1_000_000.0;
    let models: Vec<OpenRouterModel> = listing
        .data
        .into_iter()
        .map(|m| OpenRouterModel {
            reasoning_mandatory: m.reasoning.as_ref().is_some_and(|r| r.mandatory),
            keeps_data: zdr.as_ref().is_some_and(|z| !z.contains(&m.id)),
            tools: m.supported_parameters.iter().any(|p| p == "tools"),
            structured: m.supported_parameters.iter().any(|p| p == "structured_outputs"),
            reasoning: m
                .supported_parameters
                .iter()
                .any(|p| p == "reasoning" || p == "include_reasoning"),
            modalities: if m.architecture.input_modalities.is_empty() {
                vec!["text".to_string()]
            } else {
                m.architecture.input_modalities
            },
            prompt_price: per_million(&m.pricing.prompt),
            completion_price: per_million(&m.pricing.completion),
            context: m.context_length,
            created: m.created,
            name: m.name,
            id: m.id,
        })
        .collect();

    // Known up front, so a reasoning-only model is asked at low effort from
    // its first request instead of being refused once to find out.
    for m in models.iter().filter(|m| m.reasoning_mandatory) {
        crate::llm::openai_compat::know_reasoning_mandatory(&m.id);
    }

    *state.router_catalog.lock().await = Some((std::time::Instant::now(), models.clone()));
    Ok(models)
}

/// One provider serving a model through OpenRouter. Prices per million tokens.
#[derive(Serialize)]
pub struct RouterEndpoint {
    /// What a request names to be sent here — "novita/bf16".
    pub tag: String,
    pub provider: String,
    pub quantization: String,
    pub context: i64,
    pub max_output: Option<i64>,
    pub prompt_price: f64,
    pub completion_price: f64,
    /// Share of requests answered over the last 30 minutes, 0–100.
    pub uptime: Option<f64>,
    /// OpenRouter's own figures, where it publishes them — mostly it does not,
    /// which is what `openrouter_measure` is for.
    pub latency_ms: Option<f64>,
    pub throughput: Option<f64>,
    pub tools: bool,
    pub structured: bool,
}

/// Every provider OpenRouter can send this model to. Public; no key needed.
#[tauri::command]
pub async fn openrouter_endpoints(model: String) -> Result<Vec<RouterEndpoint>, String> {
    #[derive(Deserialize)]
    struct Listing {
        data: Data,
    }
    #[derive(Deserialize)]
    struct Data {
        #[serde(default)]
        endpoints: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        #[serde(default)]
        tag: String,
        #[serde(default)]
        provider_name: String,
        #[serde(default)]
        quantization: Option<String>,
        #[serde(default)]
        context_length: i64,
        #[serde(default)]
        max_completion_tokens: Option<i64>,
        #[serde(default)]
        pricing: Pricing,
        #[serde(default)]
        uptime_last_30m: Option<f64>,
        #[serde(default)]
        latency_last_30m: serde_json::Value,
        #[serde(default)]
        throughput_last_30m: serde_json::Value,
        #[serde(default)]
        supported_parameters: Vec<String>,
    }
    #[derive(Deserialize, Default)]
    struct Pricing {
        #[serde(default)]
        prompt: String,
        #[serde(default)]
        completion: String,
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let listing: Listing = client
        .get(format!("{OPENROUTER_CATALOG_URL}/{model}/endpoints"))
        .send()
        .await
        .map_err(|e| format!("OpenRouter did not answer: {e}"))?
        .error_for_status()
        .map_err(|e| format!("OpenRouter refused the provider list: {e}"))?
        .json()
        .await
        .map_err(|e| format!("OpenRouter's provider list did not parse: {e}"))?;

    let per_million = |s: &str| s.parse::<f64>().unwrap_or(0.0) * 1_000_000.0;
    // A bare number, or percentiles of which the median is the honest one.
    let stat = |v: &serde_json::Value| v.as_f64().or_else(|| v.get("p50").and_then(|x| x.as_f64()));
    let mut endpoints: Vec<RouterEndpoint> = listing
        .data
        .endpoints
        .into_iter()
        .map(|e| RouterEndpoint {
            tools: e.supported_parameters.iter().any(|p| p == "tools"),
            structured: e
                .supported_parameters
                .iter()
                .any(|p| p == "structured_outputs" || p == "response_format"),
            latency_ms: stat(&e.latency_last_30m),
            throughput: stat(&e.throughput_last_30m),
            uptime: e.uptime_last_30m,
            prompt_price: per_million(&e.pricing.prompt),
            completion_price: per_million(&e.pricing.completion),
            max_output: e.max_completion_tokens,
            context: e.context_length,
            quantization: e.quantization.unwrap_or_default(),
            provider: e.provider_name,
            tag: e.tag,
        })
        .collect();
    endpoints.sort_by(|a, b| a.prompt_price.total_cmp(&b.prompt_price));
    Ok(endpoints)
}

/// How one provider did on a short request, timed from here.
#[derive(Serialize)]
pub struct RouteMeasure {
    pub ok: bool,
    /// From sending to the first token back.
    pub first_token_ms: Option<u64>,
    /// Roughly four characters a token, over the stream after the first token.
    pub tokens_per_s: Option<f64>,
    pub error: Option<String>,
}

/// Time one OpenRouter provider on one model: a short real request sent there
/// and nowhere else. OpenRouter does not publish latency or throughput for
/// most providers, and a figure measured from this machine is the one that
/// matters to it anyway.
#[tauri::command]
pub async fn openrouter_measure(model: String, tag: String) -> Result<RouteMeasure, String> {
    use std::time::{Duration, Instant};
    let provider = crate::llm::openai_compat::OpenAiCompat::new(
        detect::OPENROUTER_HOST,
        model.clone(),
        crate::secrets::get(crate::secrets::OPENROUTER),
        "openrouter",
    )
    .only_through(tag);
    let request = crate::llm::ChatRequest {
        model,
        messages: vec![crate::llm::types::Message {
            role: crate::llm::types::Role::User,
            // Long enough to time a stream, short enough to cost nothing.
            content: "Count from one to sixty in words, separated by commas. Nothing else."
                .to_string(),
        }],
        system: None,
        reasoning: false,
    };
    // First chunk, last chunk, and characters after the first.
    let seen: std::sync::Mutex<(Option<Instant>, Option<Instant>, usize)> =
        std::sync::Mutex::new((None, None, 0));
    let on_chunk = |_: ChunkKind, text: &str| {
        let now = Instant::now();
        let mut s = seen.lock().unwrap_or_else(|p| p.into_inner());
        if s.0.is_none() {
            s.0 = Some(now);
        } else {
            s.2 += text.len();
        }
        s.1 = Some(now);
    };
    let started = Instant::now();
    let waited =
        tokio::time::timeout(Duration::from_secs(60), provider.chat_stream(&request, &on_chunk))
            .await;
    let (first, last, chars) = *seen.lock().unwrap_or_else(|p| p.into_inner());
    let first_token_ms = first.map(|f| (f - started).as_millis() as u64);
    let tokens_per_s = match (first, last) {
        (Some(f), Some(l)) if l > f && chars > 0 => {
            Some(chars as f64 / 4.0 / (l - f).as_secs_f64())
        }
        _ => None,
    };
    let failed = |error: String| RouteMeasure {
        ok: false,
        first_token_ms: None,
        tokens_per_s: None,
        error: Some(error),
    };
    Ok(match waited {
        Ok(Ok(_)) => RouteMeasure { ok: true, first_token_ms, tokens_per_s, error: None },
        Ok(Err(e)) => failed(e.to_string()),
        Err(_) => failed("no answer within 60s".to_string()),
    })
}

// ------------------------------------------------- the Make tab's exports

/// One file the Make tab's model asked to have written.
#[derive(Serialize)]
pub struct ExportedFile {
    pub path: String,
    pub format: String,
    pub name: String,
}

/// A safe, tiny command surface for the Make tab: turn the document the model
/// wrote into a real file, here, without a save dialog.
///
/// The model never runs anything and names nothing outside this folder. The
/// format is one of the four the app can write itself — the exporters are the
/// same ones `save_document` uses for the button, so what lands on disk is
/// exactly what the preview showed. Only the Make tab's commands can reach
/// this, which is why it parses directives there and nowhere else.
pub async fn export_composed_file(
    state: &AppState,
    content: &str,
    format: &str,
    name: &str,
) -> Result<ExportedFile, String> {
    let fmt = crate::settings::OutputFormat::from_name(format)
        .ok_or_else(|| format!("unknown format {format}"))?;
    let title = crate::store::summarize_output(content).0;
    let bytes = crate::export::render(content, fmt, &title).map_err(|e| e.to_string())?;

    let dir = state.data_dir.join("made");
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not prepare {dir:?}: {e}"))?;

    let ext = fmt.ext();
    let base: String = name
        .trim()
        // Never valid in a filename, whatever the OS.
        .replace(['/', '\\', '?', '%', '*', ':', '|', '"', '<', '>', '\x00'], "-")
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string();
    let base = if base.is_empty() { title.trim().to_string() } else { base };
    let base = if base.is_empty() { "made".to_string() } else { base };
    let base: String = base.chars().take(80).collect();

    let mut path = dir.join(format!("{base}.{ext}"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base} ({n}).{ext}"));
        n += 1;
    }
    std::fs::write(&path, &bytes).map_err(|e| format!("could not write {path:?}: {e}"))?;
    Ok(ExportedFile {
        path: path.to_string_lossy().to_string(),
        format: format.to_string(),
        name: path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
    })
}

// ------------------------------------------------------------ import

/// Read a pasted conversation without committing to it.
///
/// Preview first, always: getting the roles the wrong way round would file the
/// assistant's words as the person's own, which is the one mistake the rest of
/// the design exists to prevent.
#[tauri::command]
pub async fn preview_import(text: String) -> Result<crate::session::import::Import, String> {
    Ok(crate::session::import::parse(&text))
}

/// One conversation Claude has already had on this machine, as an import.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ClaudeImport {
    pub path: String,
    /// The working folder the conversation happened in — Claude groups its
    /// history by it, and it is the only name these files have.
    pub project: String,
    pub modified: String,
    pub turns: usize,
    /// How it opened, so a list of files is recognisable as conversations.
    pub first: String,
    /// Claude's own one-line summary of the conversation, when it wrote one.
    pub title: Option<String>,
}

/// Pull the human-readable turns out of one Claude JSONL line.
///
/// The files are the desktop app's and CLI's session logs: one JSON object per
/// line, the interesting ones carrying `type` of "user" or "assistant" and a
/// message whose content is either a string or a list of blocks. Everything
/// else — tool calls and their results, thinking blocks, queued interruptions,
/// metadata — is machinery, not something anyone said.
pub(crate) fn claude_line_to_text(kind: &str, value: &serde_json::Value) -> Option<String> {
    if kind != "user" && kind != "assistant" {
        return None;
    }
    if value.get("isMeta").and_then(|m| m.as_bool()).unwrap_or(false) {
        return None;
    }
    if value.get("isSidechain").and_then(|m| m.as_bool()).unwrap_or(false) {
        return None;
    }
    let message = value.get("message")?;
    let content = message.get("content")?;
    let text = match content {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(blocks) => {
            let mut out = String::new();
            for block in blocks {
                if block.get("type")?.as_str()? == "text" {
                    if let Some(t) = block.get("text").and_then(|t| t.as_str()) {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(t);
                    }
                }
            }
            out
        }
        _ => return None,
    };
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    // Interrupted requests and tool plumbing leave stubs, not statements.
    if text.starts_with("[Request interrupted")
        || text.starts_with("<scheduled-task")
        || text.starts_with("<local-command")
        || text.starts_with("@")
    {
        return None;
    }
    Some(text.to_string())
}

#[tauri::command]
pub async fn list_claude_imports() -> Result<Vec<ClaudeImport>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let home = std::env::var("HOME").map_err(|_| "no home directory".to_string())?;
        let projects = std::path::Path::new(&home).join(".claude").join("projects");
        let mut out: Vec<ClaudeImport> = Vec::new();
        let Ok(entries) = std::fs::read_dir(&projects) else {
            return Ok(out);
        };
        for project in entries.flatten() {
            let project_path = project.path();
            if !project_path.is_dir() {
                continue;
            }
            let project_name = project_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let Ok(files) = std::fs::read_dir(&project_path) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                    continue;
                }
                let Ok(body) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let mut turns = 0usize;
                let mut first = String::new();
                let mut title: Option<String> = None;
                for line in body.lines() {
                    let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
                        continue;
                    };
                    if title.is_none() {
                        if let Some(sum) = value.get("summary").and_then(|s| s.as_str()) {
                            title = Some(sum.to_string());
                            continue;
                        }
                    }
                    let kind = match value.get("type").and_then(|t| t.as_str()) {
                        Some(k) => k.to_string(),
                        None => continue,
                    };
                    if let Some(text) = claude_line_to_text(&kind, &value) {
                        turns += 1;
                        if first.is_empty() {
                            first = text.chars().take(120).collect();
                        }
                    }
                }
                if turns == 0 {
                    continue;
                }
                let modified = file
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .map(|t| {
                        let dt: chrono::DateTime<chrono::Local> = t.into();
                        dt.to_rfc3339()
                    })
                    .unwrap_or_default();
                out.push(ClaudeImport {
                    path: path.to_string_lossy().to_string(),
                    project: project_name.clone(),
                    modified,
                    turns,
                    first,
                    title,
                });
            }
        }
        out.sort_by(|a, b| b.modified.cmp(&a.modified));
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// File an import into the folder the import happened in.
///
/// Ending a live conversation files it where you are standing; an import is
/// the same kind of arrival and belongs to the same folder. Imports that went
/// anywhere else used to land in Root, wherever you were — a document about
/// one folder's subjects filed among another folder's noise.
async fn file_import_into_current_folder(state: &AppState, session_id: i64) {
    let folder = *state.current_folder.lock().await;
    let mut store = state.store.lock().await;
    let _ = store.set_session_folder(session_id, folder);
}

/// A document brought in is something to read as a page, so it gets its note at
/// once. A conversation brought in gets one only when it is asked for (Make
/// note). Called after the filing above, so the note lands in the same folder.
async fn page_for_document(app: &tauri::AppHandle, state: &AppState, session_id: i64) {
    let dir = notes_dir(state);
    match state.store.lock().await.file_session_page(session_id, true, Some(&dir)) {
        Ok(_) => notes_after_filing(app),
        Err(e) => tracing::warn!(error = %e, "imported, but without a note"),
    }
}

/// Import one of those conversations, through the same preview-then-keep
/// pipeline the paste box runs. The text is laid out with labels the parser
/// knows, so the roles arrive recognised rather than guessed.
#[tauri::command]
pub async fn import_claude_conversation(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
    source: String,
) -> Result<i64, String> {
    let body = std::fs::read_to_string(&path).map_err(|e| format!("could not read {path}: {e}"))?;
    let mut text = String::new();
    for line in body.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let Some(kind) = value.get("type").and_then(|t| t.as_str()) else {
            continue;
        };
        let Some(said) = claude_line_to_text(kind, &value) else {
            continue;
        };
        if !text.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(if kind == "assistant" { "Claude: " } else { "User: " });
        text.push_str(&said);
    }

    let parsed = crate::session::import::parse(&text);
    if parsed.turns.is_empty() {
        return Err("nothing to import".into());
    }

    let messages = crate::session::import::to_messages(&parsed.turns);
    let rendered = crate::session::transcript::render(&messages);
    let label = if source.trim().is_empty() {
        "imported/claude".to_string()
    } else {
        format!("imported/claude/{}", source.trim())
    };

    let session_id = {
        let mut store = state.store.lock().await;
        store
            .archive_session(&rendered, &label, chrono::Utc::now(), Some(&state.md_dir))
            .map_err(|e| e.to_string())?
    };
    file_import_into_current_folder(&state, session_id).await;

    // Only filed, not read: imports wait in the queue with everything else
    // until the person confirms they should be digested.
    let _ = app.emit(
        "session:archived",
        Archived { session_id, reason: EndReason::Done, turn_count: parsed.turns.len() },
    );

    Ok(session_id)
}

#[tauri::command]
pub async fn import_conversation(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    text: String,
    swap_roles: bool,
    source: String,
) -> Result<i64, String> {
    let mut parsed = crate::session::import::parse(&text);
    if swap_roles {
        parsed = crate::session::import::swap(&parsed);
    }
    if parsed.turns.is_empty() {
        return Err("nothing to import".into());
    }

    let messages = crate::session::import::to_messages(&parsed.turns);
    let rendered = crate::session::transcript::render(&messages);
    let label = if source.trim().is_empty() {
        "imported".to_string()
    } else {
        format!("imported/{}", source.trim())
    };

    let session_id = {
        let mut store = state.store.lock().await;
        store
            .archive_session(&rendered, &label, chrono::Utc::now(), Some(&state.md_dir))
            .map_err(|e| e.to_string())?
    };
    file_import_into_current_folder(&state, session_id).await;

    // Only filed, not read: imports wait in the queue with everything else
    // until the person confirms they should be digested.
    let _ = app.emit(
        "session:archived",
        Archived { session_id, reason: EndReason::Done, turn_count: parsed.turns.len() },
    );

    Ok(session_id)
}

// ------------------------------------------------------------- learning mode

/// Split a document into turns the extractor can quote from.
///
/// A whole essay as one turn gives the model a wall it cannot cite a sentence
/// out of cleanly, and on a local model it overruns the context. Paragraph
/// boundaries are where meaning already breaks, so they are where the turns
/// break, regrouped up to a readable size.
pub(crate) fn chunk_document(text: &str) -> Vec<String> {
    const TARGET: usize = 1800;
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    for para in text.split("\n\n") {
        let para = para.trim();
        if para.is_empty() {
            continue;
        }
        if !current.is_empty() && current.len() + para.len() + 2 > TARGET {
            chunks.push(std::mem::take(&mut current));
        }
        // A single paragraph longer than the target is split on its own lines,
        // so one enormous block cannot defeat the limit.
        if para.len() > TARGET {
            if !current.is_empty() {
                chunks.push(std::mem::take(&mut current));
            }
            let mut line_buf = String::new();
            for line in para.lines() {
                if !line_buf.is_empty() && line_buf.len() + line.len() + 1 > TARGET {
                    chunks.push(std::mem::take(&mut line_buf));
                }
                if !line_buf.is_empty() {
                    line_buf.push('\n');
                }
                line_buf.push_str(line);
            }
            if !line_buf.is_empty() {
                chunks.push(line_buf);
            }
            continue;
        }
        if !current.is_empty() {
            current.push_str("\n\n");
        }
        current.push_str(para);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

/// Take a document meant to be an output and read it back into a map.
///
/// The inverse of the Make tab. There, thinking is turned into a document;
/// here a document is turned into the thinking under it — imported as a
/// conversation whose one speaker is the document, then filed like any other
/// import: waiting in the queue until the reading is asked for, not read the
/// moment it lands.
#[tauri::command]
pub async fn learn_document(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<i64, String> {
    let name = std::path::Path::new(&path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "document".into());
    // A PDF is binary: its bytes cannot be read as text, and no quote could be
    // verified against them. If the chosen model accepts documents, it is
    // asked to lay the text out; if it does not, `document_text` says so in
    // words rather than this failing as an unreadable file.
    let looks_like_pdf = std::path::Path::new(&path)
        .extension()
        .map(|e| e.eq_ignore_ascii_case("pdf"))
        .unwrap_or(false);
    let read_path = path.clone();
    let bytes = tauri::async_runtime::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let p = std::path::Path::new(&read_path);
        if !p.is_file() {
            return Err("that is not a file".into());
        }
        std::fs::read(p).map_err(|e| format!("could not read that document: {e}"))
    })
    .await
    .map_err(|e| e.to_string())??;

    let text = if looks_like_pdf || bytes.starts_with(b"%PDF") {
        let provider = {
            let guard = state.extractor.lock().await;
            guard.as_ref().ok_or("choose a model before adding a document")?.provider.clone()
        };
        provider.document_text(&name, "application/pdf", &bytes).await.map_err(|e| e.to_string())?
    } else {
        String::from_utf8(bytes).map_err(|_| {
            "that file is not text — add Markdown, plain text, or a PDF a model can read"
                .to_string()
        })?
    };

    let chunks = chunk_document(&text);
    if chunks.is_empty() {
        return Err("that document was empty".into());
    }
    let messages: Vec<crate::llm::types::Message> = chunks
        .into_iter()
        .map(|content| crate::llm::types::Message { role: crate::llm::types::Role::User, content })
        .collect();
    let rendered = crate::session::transcript::render(&messages);

    let session_id = {
        let mut store = state.store.lock().await;
        store
            .archive_session(
                &rendered,
                &format!("learned/{name}"),
                chrono::Utc::now(),
                Some(&state.md_dir),
            )
            .map_err(|e| e.to_string())?
    };
    let _ = app.emit(
        "session:archived",
        Archived { session_id, reason: EndReason::Done, turn_count: rendered.spans.len() },
    );

    file_import_into_current_folder(&state, session_id).await;
    page_for_document(&app, &state, session_id).await;
    Ok(session_id)
}

// ------------------------------------------------------- from an Obsidian vault

/// One markdown note in a vault, as an import.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ObsidianNote {
    pub path: String,
    /// The file's name, which in a vault is the note's name.
    pub title: String,
    pub modified: String,
    /// Rough size, so a wall of ten thousand words can be told from a stub.
    pub chars: usize,
}

const OBSIDIAN_NOTE_CAP: usize = 800;

/// List the markdown notes in a folder, as things that could be imported.
///
/// A vault is just a folder of markdown, so the walk is plain — but a vault
/// also carries `.obsidian` (settings), `.trash` and plugin folders, which are
/// the program's own plumbing and are skipped, as is everything else that
/// starts with a dot.
#[tauri::command]
pub async fn list_obsidian_notes(path: String) -> Result<Vec<ObsidianNote>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = std::path::PathBuf::from(path.trim());
        if !root.is_dir() {
            return Err("that is not a folder".to_string());
        }
        let mut out: Vec<ObsidianNote> = Vec::new();
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    let hidden = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with('.'))
                        .unwrap_or(false);
                    if !hidden {
                        stack.push(p);
                    }
                    continue;
                }
                if p.extension().and_then(|e| e.to_str()) != Some("md") {
                    continue;
                }
                if out.len() >= OBSIDIAN_NOTE_CAP {
                    continue;
                }
                let title =
                    p.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let (modified, chars) = match entry.metadata() {
                    Ok(m) => (
                        m.modified()
                            .ok()
                            .map(|t| {
                                let dt: chrono::DateTime<chrono::Local> = t.into();
                                dt.to_rfc3339()
                            })
                            .unwrap_or_default(),
                        m.len() as usize,
                    ),
                    Err(_) => (String::new(), 0),
                };
                out.push(ObsidianNote {
                    path: p.to_string_lossy().to_string(),
                    title,
                    modified,
                    chars,
                });
            }
        }
        out.sort_by(|a, b| b.modified.cmp(&a.modified));
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Import one note from a vault.
///
/// The note goes through the same preview parser the paste box uses, so a
/// transcript pasted into Obsidian with `You:` / `Claude:` labels still lands
/// with its roles known; a plain note arrives as one person's thinking, which
/// is what it is.
#[tauri::command]
pub async fn import_obsidian_note(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
    source: String,
) -> Result<i64, String> {
    let raw = std::fs::read_to_string(&path).map_err(|e| format!("could not read {path}: {e}"))?;
    let text = crate::session::import::strip_frontmatter(&raw).trim().to_string();
    if text.is_empty() {
        return Err("that note is empty once its frontmatter is off".into());
    }
    let parsed = crate::session::import::parse(&text);
    if parsed.turns.is_empty() {
        return Err("nothing to import".into());
    }

    let messages = crate::session::import::to_messages(&parsed.turns);
    let rendered = crate::session::transcript::render(&messages);
    let stem = std::path::Path::new(&path)
        .file_stem()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let label = if source.trim().is_empty() {
        format!("imported/obsidian/{}", stem)
    } else {
        format!("imported/obsidian/{}/{}", source.trim(), stem)
    };

    let session_id = {
        let mut store = state.store.lock().await;
        store
            .archive_session(&rendered, &label, chrono::Utc::now(), Some(&state.md_dir))
            .map_err(|e| e.to_string())?
    };
    file_import_into_current_folder(&state, session_id).await;
    page_for_document(&app, &state, session_id).await;

    // Only filed, not read: imports wait in the queue with everything else
    // until the person confirms they should be digested.
    let _ = app.emit(
        "session:archived",
        Archived { session_id, reason: EndReason::Done, turn_count: parsed.turns.len() },
    );

    Ok(session_id)
}

// ------------------------------------------------------------ drop anything

/// What a dropped set of paths holds, before anything is kept.
#[tauri::command]
pub async fn scan_import(paths: Vec<String>) -> Result<crate::intake::Summary, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (found, skipped) = crate::intake::scan(&paths);
        crate::intake::summarize(&found, skipped)
    })
    .await
    .map_err(|e| e.to_string())
}

#[derive(Serialize, Clone)]
pub struct IntakeProgress {
    pub done: usize,
    pub total: usize,
}

#[derive(Serialize)]
pub struct IntakeReport {
    pub imported: usize,
    /// Already here, byte for byte — dropping the same export twice is harmless.
    pub duplicates: usize,
    pub failed: usize,
    pub skipped: usize,
    pub origins: Vec<(String, usize)>,
    /// Every conversation this import filed, so it can be moved as one batch.
    pub session_ids: Vec<i64>,
}

/// Import everything under these paths, whatever it turns out to be.
///
/// Files, folders, vaults and export zips are all sniffed by `intake`; each
/// thing found is filed into the current folder and waits to be read, like
/// any other import.
#[tauri::command]
pub async fn import_paths(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    paths: Vec<String>,
) -> Result<IntakeReport, String> {
    let (found, skipped) =
        tauri::async_runtime::spawn_blocking(move || crate::intake::scan(&paths))
            .await
            .map_err(|e| e.to_string())?;
    let summary = crate::intake::summarize(&found, skipped);
    let total = found.len();
    let mut report = IntakeReport {
        imported: 0,
        duplicates: 0,
        failed: 0,
        skipped,
        origins: summary.origins,
        session_ids: Vec::new(),
    };
    let _ = app.emit("intake:progress", IntakeProgress { done: 0, total });
    for (i, item) in found.into_iter().enumerate() {
        use crate::llm::types::{Message, Role};
        // A PDF takes its own way in below, and is given its note there.
        let document = matches!(item.body, crate::intake::Body::Document(_));
        let messages: Vec<Message> = match item.body {
            crate::intake::Body::Pdf(path) => {
                match learn_document(app.clone(), state.clone(), path.to_string_lossy().to_string())
                    .await
                {
                    Ok(id) => {
                        report.imported += 1;
                        report.session_ids.push(id);
                    }
                    Err(_) => report.failed += 1,
                }
                let _ = app.emit("intake:progress", IntakeProgress { done: i + 1, total });
                continue;
            }
            crate::intake::Body::Conversation(turns) => turns
                .into_iter()
                .map(|(user, content)| Message {
                    role: if user { Role::User } else { Role::Assistant },
                    content,
                })
                .collect(),
            crate::intake::Body::Document(text) => chunk_document(&text)
                .into_iter()
                .map(|content| Message { role: Role::User, content })
                .collect(),
        };
        if messages.is_empty() {
            report.failed += 1;
            continue;
        }
        let rendered = crate::session::transcript::render(&messages);
        let label = format!("imported/{}/{}", item.origin.label(), item.title.replace('/', "-"));
        let filed = {
            let mut store = state.store.lock().await;
            if store.has_transcript(&rendered.text).unwrap_or(false) {
                None
            } else {
                let id = store
                    .archive_session(&rendered, &label, chrono::Utc::now(), Some(&state.md_dir))
                    .map_err(|e| e.to_string());
                if let Ok(id) = id {
                    let _ = store.set_session_title_ai(id, item.title.trim());
                }
                Some(id)
            }
        };
        match filed {
            None => report.duplicates += 1,
            Some(Err(_)) => report.failed += 1,
            Some(Ok(session_id)) => {
                file_import_into_current_folder(&state, session_id).await;
                if document {
                    page_for_document(&app, &state, session_id).await;
                }
                report.imported += 1;
                report.session_ids.push(session_id);
                let _ = app.emit(
                    "session:archived",
                    Archived {
                        session_id,
                        reason: EndReason::Done,
                        turn_count: rendered.spans.len(),
                    },
                );
            }
        }
        let _ = app.emit("intake:progress", IntakeProgress { done: i + 1, total });
    }
    Ok(report)
}

/// Everything, in one zip laid out as a notes vault (see `export::vault`):
/// every conversation and every idea as its own markdown note, plus the ideas
/// as JSON. What an import of this app's own export
/// would need to put it back, and what anyone else would need to read it.
#[tauri::command]
pub async fn export_everything(state: State<'_, AppState>, path: String) -> Result<usize, String> {
    use std::io::Write;
    let (sessions, ideas, transcripts) = {
        let store = state.store.lock().await;
        let sessions = store.list_sessions(i64::MAX, None).map_err(|e| e.to_string())?;
        let ideas = store.ideas(None).map_err(|e| e.to_string())?;
        let transcripts: Vec<Option<String>> =
            sessions.iter().map(|s| store.transcript(s.id).ok().flatten()).collect();
        (sessions, ideas, transcripts)
    };
    tauri::async_runtime::spawn_blocking(move || -> Result<usize, String> {
        let file = std::fs::File::create(&path).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for note in crate::export::vault::build(&sessions, &transcripts, &ideas) {
            zip.start_file(note.path, opts).map_err(|e| e.to_string())?;
            zip.write_all(note.body.as_bytes()).map_err(|e| e.to_string())?;
        }
        zip.start_file("ideas.json", opts).map_err(|e| e.to_string())?;
        let json = serde_json::to_vec_pretty(&ideas).map_err(|e| e.to_string())?;
        zip.write_all(&json).map_err(|e| e.to_string())?;
        zip.finish().map_err(|e| e.to_string())?;
        Ok(sessions.len())
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// Notes
//
// The notebook: pages of rich text, some of it written by the model. The rules
// for what a page may hold, and the prompts, are in `crate::notes`; the rows are
// in `store::notes`. These stay thin because they need `AppState`, whose
// `md_dir` is private to this module.
// ---------------------------------------------------------------------------

/// Where the markdown copies of notes go: `notes`, beside the transcripts and
/// anchored on the same `md_dir` the conversation copies are written to.
fn notes_dir(state: &AppState) -> PathBuf {
    crate::notes::mirror_dir(&state.md_dir)
}

/// Tell the window about a conversation just filed: the notes list shows it,
/// with a note or without one.
pub fn notes_after_filing(app: &tauri::AppHandle) {
    let _ = app.emit("notes:changed", ());
}

/// Move a conversation under `note_id`, or out from under every note when there
/// is none: what dragging it in the rail does.
#[tauri::command]
pub async fn file_conversation(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: i64,
    note_id: Option<i64>,
) -> Result<(), String> {
    state.store.lock().await.file_conversation(session_id, note_id).map_err(|e| e.to_string())?;
    let _ = app.emit("notes:changed", ());
    Ok(())
}

/// List the page made of a conversation, making it first if there is none, and
/// say which note it is so the window can open it.
#[tauri::command]
pub async fn show_conversation_page(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    session_id: i64,
) -> Result<i64, String> {
    let dir = notes_dir(&state);
    let note = state
        .store
        .lock()
        .await
        .file_session_page(session_id, true, Some(&dir))
        .map_err(|e| e.to_string())?
        .ok_or("That conversation has nothing to make a note of.")?;
    let _ = app.emit("notes:changed", ());
    Ok(note)
}

/// One request to whichever model is loaded, with nothing else around it: not
/// the chat, not the digest, and nothing said here is kept. `reasoning` is the
/// setting's unless the caller wants it off.
async fn note_model(
    state: &AppState,
    system: String,
    user: String,
    reasoning: Option<bool>,
) -> Result<String, String> {
    let (provider, model) = {
        let active = state.active.lock().await;
        let a = active.as_ref().ok_or("No model is loaded. Pick one first.")?;
        (a.provider.clone(), a.model.clone())
    };
    let reasoning = match reasoning {
        Some(r) => r,
        None => state.settings.lock().await.reasoning,
    };
    let request = ChatRequest {
        model,
        messages: vec![Message { role: Role::User, content: user }],
        system: Some(system),
        reasoning,
    };
    provider.chat_stream(&request, &|_, _| {}).await.map_err(|e| e.to_string())
}

/// [`note_model`] with reasoning off, and the reply read by `read`. A reply that
/// cannot be used (not the paragraph, or far off its length) is asked for once
/// more, with what was wrong with it said: a small model often gets the second
/// try right. A request that failed is not tried again, and neither is a second
/// bad reply, which is the error.
async fn note_model_read<T>(
    state: &AppState,
    system: String,
    user: String,
    read: impl Fn(&str) -> Result<T, String>,
) -> Result<T, String> {
    let reply = note_model(state, system.clone(), user.clone(), Some(false)).await?;
    let why = match read(&reply) {
        Ok(read) => return Ok(read),
        Err(why) => why,
    };
    let again = format!(
        "{user}\n\nYour last reply could not be used: {why} Give the line again, in the form \
         asked for, with the paragraph to work on only."
    );
    let reply = note_model(state, system, again, Some(false)).await?;
    read(&reply)
}

/// Notes, newest edit first. `folder` of `None` means every folder.
#[tauri::command]
pub async fn list_notes(
    state: State<'_, AppState>,
    folder: Option<i64>,
    archived: bool,
) -> Result<Vec<crate::store::NoteSummary>, String> {
    state.store.lock().await.list_notes(folder, archived).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_note(
    state: State<'_, AppState>,
    note_id: i64,
) -> Result<crate::store::Note, String> {
    state.store.lock().await.get_note(note_id).map_err(|e| e.to_string())
}

/// An empty note, in Root unless a folder is given.
#[tauri::command]
pub async fn create_note(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<crate::store::Note, String> {
    let note = state.store.lock().await.create_note(folder).map_err(|e| e.to_string())?;
    let _ = app.emit("notes:changed", ());
    Ok(note)
}

/// Store what the editor holds. The body is sanitised on the way in, and the
/// markdown copy is rewritten.
#[tauri::command]
pub async fn save_note(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    note_id: i64,
    title: String,
    body: String,
) -> Result<crate::store::NoteSummary, String> {
    let dir = notes_dir(&state);
    let summary = state
        .store
        .lock()
        .await
        .save_note(note_id, &title, &body, Some(&dir))
        .map_err(|e| e.to_string())?;
    let _ = app.emit("notes:changed", ());
    Ok(summary)
}

/// Give a note a new title. Returns its list row.
#[tauri::command]
pub async fn rename_note(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    note_id: i64,
    title: String,
) -> Result<crate::store::NoteSummary, String> {
    let dir = notes_dir(&state);
    let summary = state
        .store
        .lock()
        .await
        .rename_note(note_id, &title, Some(&dir))
        .map_err(|e| e.to_string())?;
    let _ = app.emit("notes:changed", ());
    Ok(summary)
}

/// Have the model name an unnamed note. Returns the title it wrote, or `None`
/// when it was not asked or had nothing to say: the setting (`auto_title`) is
/// off, the note is named (the writer typed its title), the writer's own words
/// are fewer than six or are the ones it was last named from, or the reply could
/// not be read as a title. One request with reasoning off; the store is not held
/// while the model reads, and the write checks the note is still unnamed, so a
/// title typed in the meantime stands. Announces `notes:changed` when it writes.
#[tauri::command]
pub async fn note_auto_title(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    note_id: i64,
) -> Result<Option<String>, String> {
    use crate::notes::title;
    if !state.settings.lock().await.auto_title {
        return Ok(None);
    }
    let candidate = state.store.lock().await.title_candidate(note_id).map_err(|e| e.to_string())?;
    let Some(job) = candidate else { return Ok(None) };
    let reply =
        note_model(&state, title::system(), title::request(&job.words), Some(false)).await?;
    let Some(named) = title::clean(&reply) else { return Ok(None) };
    let dir = notes_dir(&state);
    let written = state
        .store
        .lock()
        .await
        .set_auto_title(note_id, &named, job.hash, Some(&dir))
        .map_err(|e| e.to_string())?;
    if !written {
        return Ok(None);
    }
    let _ = app.emit("notes:changed", ());
    Ok(Some(named))
}

/// File a note in another folder. One that began as a conversation takes the
/// conversation with it, so `ideas:changed` goes out as well.
#[tauri::command]
pub async fn move_note(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    note_id: i64,
    folder: i64,
) -> Result<(), String> {
    state.store.lock().await.move_note(note_id, folder).map_err(|e| e.to_string())?;
    let _ = app.emit("notes:changed", ());
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Set a note aside, or bring it back. One that began as a conversation sets
/// the conversation aside with it, so `ideas:changed` goes out as well.
#[tauri::command]
pub async fn archive_note(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    note_id: i64,
    archived: bool,
) -> Result<(), String> {
    state.store.lock().await.archive_note(note_id, archived).map_err(|e| e.to_string())?;
    let _ = app.emit("notes:changed", ());
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Move a note to the bin. Only for a note with no conversation behind it: a
/// note that has one is deleted by deleting the conversation (`delete_session`).
#[tauri::command]
pub async fn delete_note(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    note_id: i64,
) -> Result<(), String> {
    let dir = notes_dir(&state);
    state.store.lock().await.trash_note(note_id, Some(&dir)).map_err(|e| e.to_string())?;
    let _ = app.emit("notes:changed", ());
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Put the words of every note in a folder (every folder for none) that are not
/// yet on the map on the list to be read, and say how many notes now wait.
///
/// The map is made from notes, not from conversations. Mapping appends each
/// note's unmapped paragraphs to the note's hidden source session and leaves it
/// `pending`; it calls no model, and nothing is read until the person starts the
/// read (`extract_now`, which the Map ideas button does next). A note set aside
/// is left out.
#[tauri::command]
pub async fn map_notes(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<usize, String> {
    let waiting = state.store.lock().await.map_notes(folder).map_err(|e| e.to_string())?;
    // Each note's wording ("mapped out") has moved, and the queue has grown.
    let _ = app.emit("notes:changed", ());
    let _ = app.emit("ideas:changed", ());
    Ok(waiting)
}

/// [`map_notes`] for one note: how many of its paragraphs were put on the list.
#[tauri::command]
pub async fn map_note(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    note_id: i64,
) -> Result<usize, String> {
    let appended = state.store.lock().await.map_note(note_id).map_err(|e| e.to_string())?;
    let _ = app.emit("notes:changed", ());
    let _ = app.emit("ideas:changed", ());
    Ok(appended)
}

/// Keep a note at the top of the list, or let it back to its place.
#[tauri::command]
pub async fn pin_note(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    note_id: i64,
    pinned: bool,
) -> Result<(), String> {
    state.store.lock().await.set_note_pinned(note_id, pinned).map_err(|e| e.to_string())?;
    let _ = app.emit("notes:changed", ());
    Ok(())
}

/// Tag a note with one word, or take its tag off with an empty string.
#[tauri::command]
pub async fn tag_note(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    note_id: i64,
    tag: String,
) -> Result<(), String> {
    state.store.lock().await.set_note_tag(note_id, &tag).map_err(|e| e.to_string())?;
    let _ = app.emit("notes:changed", ());
    Ok(())
}

/// Every conversation that was had about a note (the note was attached to the
/// chat when it was filed), the longest first within a note. A note's own
/// conversation is not among them. The window takes the first few for the Notes
/// list and all of a note's for the chat.
#[tauri::command]
pub async fn note_conversations(
    state: State<'_, AppState>,
) -> Result<Vec<crate::store::NoteConversation>, String> {
    state.store.lock().await.note_conversations().map_err(|e| e.to_string())
}

/// Ask the model for words to put in a note.
///
/// `action` is `continue` (what comes next after `before`), or `ask`,
/// `reorganise` or `custom`, which work on `selection` with `before` and
/// `after` as the page around it. Returns plain text for the editor to insert
/// as the model's own.
#[tauri::command]
pub async fn note_ai(
    state: State<'_, AppState>,
    action: String,
    before: String,
    selection: Option<String>,
    after: Option<String>,
    prompt: Option<String>,
) -> Result<crate::notes::NoteAiReply, String> {
    use crate::notes;
    let action = notes::Action::parse(&action)?;
    notes::check(action, &before, selection.as_deref(), prompt.as_deref())?;
    let system = notes::system(action);
    let user =
        notes::request(action, &before, selection.as_deref(), after.as_deref(), prompt.as_deref());
    let text = notes::clean_reply(&note_model(&state, system, user, None).await?);
    if text.is_empty() {
        return Err("The model came back with nothing. Try again.".into());
    }
    Ok(notes::NoteAiReply { text })
}

/// A few things the writer might ask for, given what they have selected.
///
/// Never fails: with no model, or one that errs or says nothing usable, the
/// standing three are returned instead. Reasoning is off whatever the setting
/// says — this is a menu that appears under the cursor, not an essay.
#[tauri::command]
pub async fn note_suggest_prompts(
    state: State<'_, AppState>,
    selection: String,
    context: String,
) -> Result<Vec<String>, String> {
    use crate::notes;
    if selection.trim().is_empty() {
        return Ok(notes::fallback_prompts());
    }
    let reply = note_model(
        &state,
        notes::suggest_system(),
        notes::suggest_request(&selection, &context),
        Some(false),
    )
    .await;
    Ok(match reply {
        Ok(text) => notes::finish_prompts(&text),
        Err(e) => {
            tracing::debug!(error = %e, "no suggested prompts from the model; using the standing ones");
            notes::fallback_prompts()
        }
    })
}

/// What a few notes seem to be about, where they seem to be heading, and what
/// to ask the writer. One to twelve notes; blank ones are skipped. Not stored.
#[tauri::command]
pub async fn note_probe(
    state: State<'_, AppState>,
    note_ids: Vec<i64>,
) -> Result<crate::notes::reading::Probe, String> {
    use crate::notes::reading;
    reading::check_count(note_ids.len())?;
    let found = state.store.lock().await.note_texts(&note_ids).map_err(|e| e.to_string())?;
    let fragments = reading::fragments(found.into_iter().map(|n| (n.title, n.text)))?;
    let reply = note_model(&state, reading::system(), reading::request(&fragments), None).await?;
    reading::parse(&reply)
}

/// A proposed look for a page. `paragraphs` are the plain text of its blocks in
/// order, sent by the editor: the database is not consulted, so what is styled
/// is what is on screen. Nothing is applied here. Reasoning is off.
#[tauri::command]
pub async fn note_styles(
    state: State<'_, AppState>,
    paragraphs: Vec<String>,
) -> Result<Vec<crate::notes::styles::StyleHint>, String> {
    use crate::notes::styles;
    if !styles::has_text(&paragraphs) {
        return Ok(Vec::new());
    }
    let reply =
        note_model(&state, styles::system(), styles::request(&paragraphs), Some(false)).await?;
    Ok(styles::parse(&reply, &paragraphs))
}

/// Proposed changes to a page's words, to make it fit to publish: phrases to
/// replace, each of a kind, every one checked to be in the page word for word.
/// `paragraphs` are sent by the editor, as for `note_styles`. Nothing is applied
/// or stored here; the writer ticks what they want and the page takes it as a
/// tracked change. Reasoning is off.
#[tauri::command]
pub async fn note_edits(
    state: State<'_, AppState>,
    paragraphs: Vec<String>,
) -> Result<Vec<crate::notes::edits::EditHint>, String> {
    use crate::notes::edits;
    if !edits::has_text(&paragraphs) {
        return Ok(Vec::new());
    }
    let reply =
        note_model(&state, edits::system(), edits::request(&paragraphs), Some(false)).await?;
    Ok(edits::parse(&reply, &paragraphs))
}

/// Plainer wording for one paragraph of a page, as `tighten` changes. The model
/// is shown this paragraph and no other: the editor sends one call per paragraph,
/// so that none can bleed into the next. `para` is the paragraph's place in the
/// page and comes back on every hint; `paragraph` is its plain text. A paragraph
/// too short to simplify is not sent to the model. Nothing is applied or stored.
/// Reasoning is off.
#[tauri::command]
pub async fn note_simplify(
    state: State<'_, AppState>,
    para: usize,
    paragraph: String,
) -> Result<Vec<crate::notes::edits::EditHint>, String> {
    use crate::notes::edits;
    if !edits::worth_simplifying(&paragraph) {
        return Ok(Vec::new());
    }
    let reply = note_model(
        &state,
        edits::simplify_system(),
        edits::simplify_request(&paragraph),
        Some(false),
    )
    .await?;
    Ok(edits::parse_simplified(&reply, &paragraph, para))
}

/// Changes to a page as the writer asked for them, from the chat's edit mode.
/// `paragraphs` are the plain texts of the page's blocks that have words in
/// them, sent by the editor as for `note_edits`, and `instruction` is the
/// writer's own words. Every hint is a `polish` change whose phrase is in its
/// paragraph word for word. Nothing is applied or stored here: the UI puts the
/// changes into the page as tracked changes, which the writer can accept or
/// revert. Reasoning is off.
#[tauri::command]
pub async fn note_instruct(
    state: State<'_, AppState>,
    paragraphs: Vec<String>,
    instruction: String,
) -> Result<Vec<crate::notes::edits::EditHint>, String> {
    use crate::notes::edits;
    edits::check_instruction(&instruction)?;
    if !edits::has_text(&paragraphs) {
        return Ok(Vec::new());
    }
    let reply = note_model(
        &state,
        edits::instruct_system(),
        edits::instruct_request(&instruction, &paragraphs),
        Some(false),
    )
    .await?;
    Ok(edits::parse_instructed(&reply, &paragraphs))
}

/// One paragraph as the writer asked it changed, from the chat's edit mode: the
/// paragraph as it should now read, or an empty string to leave it as it is.
/// `place` is the paragraph's number in the page from 0 and `total` how many
/// paragraphs the page has (the model is told "paragraph 3 of 12", which is how
/// an instruction such as "the last line" finds its paragraph); `before` and
/// `after` are the ones beside it, cut short here, as context. A long paragraph
/// is read in parts, one request each. Nothing is applied or stored here: the
/// page keeps the writer's original (`add_note_version`) and writes the reply as
/// the model's yellow ink, as for the Editor menu's `note_polish`. A reply that
/// is not the paragraph is an error, which the page counts as a paragraph left
/// as it was. Reasoning is off, and the store lock is not held while the model
/// reads.
#[tauri::command]
pub async fn note_instruct_para(
    state: State<'_, AppState>,
    paragraph: String,
    place: usize,
    total: usize,
    before: String,
    after: String,
    instruction: String,
) -> Result<String, String> {
    use crate::notes::edits;
    edits::check_instruction(&instruction)?;
    let parts = edits::instruct_parts(&paragraph);
    let mut now = Vec::with_capacity(parts.len());
    let mut changed = false;
    for (n, part) in parts.iter().enumerate() {
        let text = note_model_read(
            &state,
            edits::instruct_para_system(),
            edits::instruct_para_request(
                &instruction,
                part,
                (place, total.max(place + 1)),
                (n, parts.len()),
                &before,
                &after,
            ),
            |reply| edits::parse_instructed_para_with_context(reply, part, &before, &after),
        )
        .await?;
        changed |= !text.is_empty();
        now.push(if text.is_empty() { part.clone() } else { text });
    }
    Ok(if changed { now.join(" ") } else { String::new() })
}

/// Another replacement for the phrase of a tracked change, when the writer does
/// not like the one proposed. `before` and `after` are the page around it. The
/// reply is one new replacement, never the original and never the one already
/// shown. Reasoning is off.
#[tauri::command]
pub async fn note_edit_other(
    state: State<'_, AppState>,
    kind: String,
    was: String,
    now: String,
    before: String,
    after: String,
) -> Result<String, String> {
    use crate::notes::edits;
    let kind = edits::Kind::parse(&kind).ok_or("That kind of change is not one I know.")?;
    edits::check_other(&was)?;
    let reply = note_model(
        &state,
        edits::other_system(),
        edits::other_request(kind, &was, &now, &before, &after),
        Some(false),
    )
    .await?;
    edits::clean_other(&reply, &was, &now)
        .ok_or_else(|| "The model had nothing else to suggest. Try again.".to_string())
}

/// The Editor menu's request for ONE paragraph: rewritten under the ticked
/// `tasks` (`punctuation`, `simplify`, `repetition`), or given an editor's note
/// (`notes`), or both. The model sees `paragraph` and, as context it must not
/// touch, the `before` and `after` paragraphs (cut short here). The reply is
/// checked against the paragraph (`notes::polish`); one that fails is an error,
/// which the page counts as a skipped paragraph, and nothing is ever applied
/// here: the page keeps the writer's original (`add_note_version`) and then
/// writes the rewrite as the model's yellow ink. An empty `text` is "leave it as
/// it is", an empty `comment` is "no note". Reasoning is off. The store lock is
/// not held while the model reads.
#[tauri::command]
pub async fn note_polish(
    state: State<'_, AppState>,
    tasks: Vec<String>,
    paragraph: String,
    before: String,
    after: String,
) -> Result<crate::notes::polish::Polished, String> {
    use crate::notes::polish;
    let tasks = polish::parse_tasks(&tasks)?;
    polish::check_paragraph(&paragraph)?;
    note_model_read(
        &state,
        polish::system(&tasks),
        polish::request(&paragraph, &before, &after),
        |reply| polish::parse_with_context(reply, &tasks, &paragraph, &before, &after),
    )
    .await
}

/// Keep what a paragraph said (`kind` is `original`, `ai` or `edited`) under its
/// id, before the model's words go over it. Returns the version's id. Not an
/// edit of the note.
#[tauri::command]
pub async fn add_note_version(
    state: State<'_, AppState>,
    note_id: i64,
    pid: String,
    kind: String,
    html: String,
) -> Result<i64, String> {
    state
        .store
        .lock()
        .await
        .add_note_version(note_id, &pid, &kind, &html)
        .map_err(|e| e.to_string())
}

/// Every version kept for a note's paragraphs, oldest first.
#[tauri::command]
pub async fn list_note_versions(
    state: State<'_, AppState>,
    note_id: i64,
) -> Result<Vec<crate::store::NoteVersion>, String> {
    state.store.lock().await.list_note_versions(note_id).map_err(|e| e.to_string())
}

/// Put an editor's note on a paragraph. Returns the comment's id. Not an edit
/// of the note.
#[tauri::command]
pub async fn add_note_comment(
    state: State<'_, AppState>,
    note_id: i64,
    pid: String,
    text: String,
) -> Result<i64, String> {
    state.store.lock().await.add_note_comment(note_id, &pid, &text).map_err(|e| e.to_string())
}

/// Every editor's note on a note's paragraphs, oldest first.
#[tauri::command]
pub async fn list_note_comments(
    state: State<'_, AppState>,
    note_id: i64,
) -> Result<Vec<crate::store::NoteComment>, String> {
    state.store.lock().await.list_note_comments(note_id).map_err(|e| e.to_string())
}

/// Dismiss an editor's note.
#[tauri::command]
pub async fn delete_note_comment(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    state.store.lock().await.delete_note_comment(id).map_err(|e| e.to_string())
}

/// The model's rating of one note, even a short or already-rated one. The
/// store is not held while the model reads it.
#[tauri::command]
pub async fn rate_note(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    note_id: i64,
) -> Result<crate::store::NoteSummary, String> {
    use crate::notes::rating;
    let note = state
        .store
        .lock()
        .await
        .note_texts(&[note_id])
        .map_err(|e| e.to_string())?
        .into_iter()
        .next()
        .ok_or("That note does not exist any more.")?;
    if note.text.trim().is_empty() {
        return Err("That note is empty. Write something in it first.".into());
    }
    let asked =
        [rating::Rateable { id: note.id, title: note.title.clone(), text: note.text.clone() }];
    let reply = note_model(&state, rating::system(), rating::request(&asked), Some(false)).await?;
    let given = rating::parse(&reply, &[note.id])
        .into_iter()
        .next()
        .ok_or("The model did not give a rating. Try again.")?;
    let summary = state
        .store
        .lock()
        .await
        .set_note_quality(note.id, given.score, &given.why, &note.updated_at)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("notes:changed", ());
    Ok(summary)
}

/// Rate the notes that need it: not set aside, long enough to judge, and never
/// rated or edited since. At most 40 a call, six to a request. Returns how many
/// were rated; one the model did not answer for is left unrated.
#[tauri::command]
pub async fn rate_notes(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<usize, String> {
    use crate::notes::rating;
    let candidates = state
        .store
        .lock()
        .await
        .rate_candidates(folder, rating::PER_CALL)
        .map_err(|e| e.to_string())?;
    let mut rated = 0;
    for batch in candidates.chunks(rating::BATCH) {
        let asked: Vec<rating::Rateable> = batch
            .iter()
            .map(|n| rating::Rateable { id: n.id, title: n.title.clone(), text: n.text.clone() })
            .collect();
        let ids: Vec<i64> = asked.iter().map(|n| n.id).collect();
        let reply = match note_model(&state, rating::system(), rating::request(&asked), Some(false))
            .await
        {
            Ok(reply) => reply,
            // What was rated stays rated, and the rest waits for next time.
            Err(e) if rated > 0 => {
                tracing::warn!(error = %e, "stopped rating notes part way");
                break;
            }
            Err(e) => return Err(e),
        };
        let mut store = state.store.lock().await;
        for given in rating::parse(&reply, &ids) {
            let Some(note) = batch.iter().find(|n| n.id == given.id) else { continue };
            // A note deleted while the model was reading it is not a failure.
            if store.set_note_quality(note.id, given.score, &given.why, &note.updated_at).is_ok() {
                rated += 1;
            }
        }
    }
    if rated > 0 {
        let _ = app.emit("notes:changed", ());
    }
    Ok(rated)
}

/// Names for ideas that recur across several of the newest notes. Not stored:
/// the person accepts the ones they want with `accept_term`.
#[tauri::command]
pub async fn coin_terms(
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<Vec<crate::notes::terms::TermProposal>, String> {
    use crate::notes::terms;
    let (found, existing) = {
        let store = state.store.lock().await;
        let found = store.recent_note_texts(folder, terms::MAX_NOTES).map_err(|e| e.to_string())?;
        let existing: Vec<String> = store
            .definitions(None)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|d| d.term)
            .collect();
        (found, existing)
    };
    let notes = terms::prepare(found.into_iter().map(|n| (n.id, n.title, n.text)));
    terms::check(&notes)?;
    let reply = note_model(&state, terms::system(), terms::request(&notes), Some(false)).await?;
    Ok(terms::parse(&reply, &notes, &existing))
}

/// Keep a coined term as one of the person's own. `quote` is the first of the
/// words that supported it. Listed with the other definitions, so the window
/// that shows them is told by `ideas:changed`.
#[tauri::command]
pub async fn accept_term(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    term: String,
    definition: String,
    note_ids: Vec<i64>,
    quote: Option<String>,
) -> Result<(), String> {
    state
        .store
        .lock()
        .await
        .accept_term(&term, &definition, &note_ids, quote.as_deref())
        .map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Most notes that can be attached to the chat at once.
const MAX_CHAT_NOTES: usize = 12;

impl AppState {
    /// Attach these notes to the conversation being had, replacing what was
    /// attached. Empty detaches all. An id with no note is ignored, and one
    /// given twice counts once.
    async fn attach_chat_notes(&self, note_ids: Vec<i64>) -> Result<(), String> {
        let mut wanted: Vec<i64> = Vec::new();
        for id in note_ids {
            if !wanted.contains(&id) {
                wanted.push(id);
            }
        }
        if wanted.len() > MAX_CHAT_NOTES {
            return Err(format!("At most {MAX_CHAT_NOTES} notes can be attached to the chat."));
        }
        let known: Vec<i64> = self
            .store
            .lock()
            .await
            .note_summaries(&wanted)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|n| n.id)
            .collect();
        *self.chat_notes.lock().await = known;
        Ok(())
    }

    /// The notes attached to the chat now, in the order attached. One deleted
    /// since it was attached is dropped from the list as well as from the answer.
    async fn attached_chat_notes(&self) -> Result<Vec<crate::store::NoteSummary>, String> {
        let ids = self.chat_notes.lock().await.clone();
        let found = self.store.lock().await.note_summaries(&ids).map_err(|e| e.to_string())?;
        if found.len() != ids.len() {
            self.chat_notes.lock().await.retain(|id| found.iter().any(|n| n.id == *id));
        }
        Ok(found)
    }
}

/// Attach these notes to the chat, replacing what was attached. Empty detaches
/// all; more than twelve is refused; an id with no note is ignored. They ride on
/// each message from now on (read again every time) until the conversation is
/// filed or another is picked up.
#[tauri::command]
pub async fn set_chat_notes(state: State<'_, AppState>, note_ids: Vec<i64>) -> Result<(), String> {
    state.attach_chat_notes(note_ids).await
}

/// The notes attached to the chat now, in the order attached.
#[tauri::command]
pub async fn chat_notes(
    state: State<'_, AppState>,
) -> Result<Vec<crate::store::NoteSummary>, String> {
    state.attached_chat_notes().await
}

// ---------------------------------------------------------------------------
// Idea hierarchy
//
// Main ideas: syntheses held over the ideas that sparked them. The rules (what
// a link may be, which queries must skip a main idea) are in `store::hierarchy`
// and beside each query; the prompts and their parsers are in `crate::hierarchy`.
// These stay thin. The model only ever proposes (`suggest_main_ideas`): nothing
// it says is stored until the person accepts it with `create_main_idea`.
// ---------------------------------------------------------------------------

/// Make a main idea out of the ideas that sparked it. `made_by` is `person`
/// when they wrote it and `model` when the model proposed it and they accepted.
/// Returns the new idea's id.
#[tauri::command]
pub async fn create_main_idea(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    title: String,
    claim: String,
    child_ids: Vec<i64>,
    folder: i64,
    made_by: String,
) -> Result<i64, String> {
    let id = state
        .store
        .lock()
        .await
        .create_main_idea(&title, &claim, &child_ids, folder, &made_by)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(id)
}

/// Hold `child_id` under the main idea `parent_id`. Refused when it would make
/// a loop; linking twice is a no-op.
#[tauri::command]
pub async fn link_ideas(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    parent_id: i64,
    child_id: i64,
) -> Result<(), String> {
    state
        .store
        .lock()
        .await
        .link_ideas(parent_id, child_id, "person")
        .map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Take `child_id` out from under `parent_id`. A link that is not there is not
/// an error.
#[tauri::command]
pub async fn unlink_ideas(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    parent_id: i64,
    child_id: i64,
) -> Result<(), String> {
    state.store.lock().await.unlink_ideas(parent_id, child_id).map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Groupings the model proposes. Nothing is stored. `among` names the ideas to
/// group; without it, the roots of `folder`: ideas under no main idea, so a
/// first call groups sparks into main ideas and a later one groups main ideas
/// into higher ones. Reasoning is off. The store is not held while the model
/// reads.
#[tauri::command]
pub async fn suggest_main_ideas(
    state: State<'_, AppState>,
    folder: Option<i64>,
    hint: Option<String>,
    among: Option<Vec<i64>>,
) -> Result<Vec<crate::hierarchy::MainProposal>, String> {
    use crate::hierarchy;
    let ideas = state
        .store
        .lock()
        .await
        .groupable(folder, among.as_deref(), hierarchy::MAX_IDEAS)
        .map_err(|e| e.to_string())?;
    if ideas.len() < 2 {
        return Err("There are not enough ideas to group yet.".into());
    }
    let sent: Vec<i64> = ideas.iter().map(|i| i.id).collect();
    let reply = note_model(
        &state,
        hierarchy::suggest_system(),
        hierarchy::suggest_request(&ideas, hint.as_deref()),
        Some(false),
    )
    .await?;
    Ok(hierarchy::parse_proposals(&reply, &sent))
}

/// The model's rating of one idea, even one rated before. The store is not
/// held while the model reads it.
#[tauri::command]
pub async fn rate_idea(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    idea_id: i64,
) -> Result<(), String> {
    use crate::hierarchy;
    let idea = state
        .store
        .lock()
        .await
        .idea_to_rate(idea_id)
        .map_err(|e| e.to_string())?
        .ok_or("That idea does not exist any more.")?;
    let reply = note_model(
        &state,
        hierarchy::rate_system(),
        hierarchy::rate_request(std::slice::from_ref(&idea)),
        Some(false),
    )
    .await?;
    let given = hierarchy::parse_ratings(&reply, &[idea.id])
        .into_iter()
        .next()
        .ok_or("The model did not give a rating. Try again.")?;
    state
        .store
        .lock()
        .await
        .set_idea_quality(idea.id, given.score, &given.why, &idea.updated_at)
        .map_err(|e| e.to_string())?;
    let _ = app.emit("ideas:changed", ());
    Ok(())
}

/// Rate the ideas that need it: standing in `folder`, never rated or changed
/// since. At most 60 a call, eight to a request. Returns how many were rated;
/// one the model did not answer for is left unrated.
#[tauri::command]
pub async fn rate_ideas(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    folder: Option<i64>,
) -> Result<usize, String> {
    use crate::hierarchy;
    let candidates = state
        .store
        .lock()
        .await
        .ideas_to_rate(folder, hierarchy::RATE_PER_CALL)
        .map_err(|e| e.to_string())?;
    let mut rated = 0;
    for batch in candidates.chunks(hierarchy::RATE_BATCH) {
        let ids: Vec<i64> = batch.iter().map(|i| i.id).collect();
        let reply = match note_model(
            &state,
            hierarchy::rate_system(),
            hierarchy::rate_request(batch),
            Some(false),
        )
        .await
        {
            Ok(reply) => reply,
            // What was rated stays rated, and the rest waits for next time.
            Err(e) if rated > 0 => {
                tracing::warn!(error = %e, "stopped rating ideas part way");
                break;
            }
            Err(e) => return Err(e),
        };
        let mut store = state.store.lock().await;
        for given in hierarchy::parse_ratings(&reply, &ids) {
            let Some(idea) = batch.iter().find(|i| i.id == given.id) else { continue };
            // An idea deleted while the model was reading it is not a failure.
            if store.set_idea_quality(idea.id, given.score, &given.why, &idea.updated_at).is_ok() {
                rated += 1;
            }
        }
    }
    if rated > 0 {
        let _ = app.emit("ideas:changed", ());
    }
    Ok(rated)
}

#[cfg(test)]
mod annotation_tests {
    use super::*;

    #[test]
    fn a_clean_json_is_read() {
        let title = parse_title("{\"title\":\"Debt Binds the Future\"}");
        assert_eq!(title.as_deref(), Some("Debt Binds the Future"));
    }

    #[test]
    fn fenced_or_chatty_replies_are_tolerated() {
        let title = parse_title(
            "Here you go:\n```json\n{\"title\": \"Debt Binds the Future\"}\n```\nLet me know.",
        );
        assert_eq!(title.as_deref(), Some("Debt Binds the Future"));
    }

    #[test]
    fn an_empty_or_missing_field_is_none() {
        assert_eq!(parse_title("{\"title\":\"\"}"), None);
        assert_eq!(parse_title("{}"), None);
    }

    fn allowed() -> Vec<String> {
        crate::store::default_category_names().collect()
    }

    /// A default the person hid is never guessed, until the defaults are reset.
    #[test]
    fn a_hidden_default_is_not_guessed() {
        let mut store = Store::open_in_memory().unwrap();
        store.delete_category("dream").unwrap();
        assert!(!guessable_categories(&store, None).contains(&"dream".to_string()));
        store.reset_hidden_categories().unwrap();
        assert!(guessable_categories(&store, None).contains(&"dream".to_string()));
    }

    /// A category a model names is only ever one the person could have given: a
    /// default, or one already in use. Never an invention.
    #[test]
    fn a_drifted_category_is_refused() {
        let known = allowed();
        assert_eq!(
            sanitize_category("Things I want to remember about my health".into(), &known),
            None,
            "an invented category is never accepted"
        );
        assert_eq!(
            sanitize_category("Personal Finance".into(), &known),
            Some("personal".to_string()),
            "a default is taken by its first word"
        );
        assert_eq!(sanitize_category("  Work .".into(), &known), Some("work".to_string()));
        assert_eq!(
            sanitize_category("money".into(), &known),
            None,
            "a word that is neither a default nor in use is refused"
        );
        let mut with_money = known.clone();
        with_money.push("money".to_string());
        assert_eq!(
            sanitize_category("Money".into(), &with_money),
            Some("money".to_string()),
            "a category already in use passes through"
        );
    }

    /// A category the person added is shown to the model under the kind they
    /// gave it, with its hint.
    #[test]
    fn a_custom_category_sits_under_its_kind() {
        let mut known = allowed();
        known.push("journal".into());
        let custom = vec![CategoryMeta {
            name: "journal".into(),
            kind: "life".into(),
            hint: "a daily log".into(),
        }];
        let menu = category_menu(&known, &custom);
        let life = menu.find("life:").unwrap();
        assert!(menu[life..].contains("journal — a daily log"));
        assert!(!menu.contains("any kind"), "nothing left without a kind");
    }

    #[test]
    fn a_category_suggestion_is_read_and_checked() {
        let known = allowed();
        let s = parse_category_suggestion(
            "{\"kind\":\"Life\",\"hint\":\"Body and doctor visits\",\"topic\":\"yes\",\"close\":\"personal\"}",
            "health",
            &known,
        );
        assert_eq!(s.kind.as_deref(), Some("life"));
        assert_eq!(s.hint.as_deref(), Some("Body and doctor visits"));
        assert!(s.topic);
        assert_eq!(s.close.as_deref(), Some("personal"));
        let s = parse_category_suggestion("{\"kind\":\"vibes\",\"close\":\"nope\"}", "x", &known);
        assert_eq!(s, CategorySuggestion::default());
    }
}

#[cfg(test)]
mod chat_notes_tests {
    use super::*;

    /// A state on a database of its own, in a directory of its own.
    fn state(name: &str) -> (AppState, PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("aigraph-chat-notes-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let state = AppState::new(&dir.join("aigraph.db"), dir.join("transcripts")).unwrap();
        (state, dir)
    }

    async fn note(state: &AppState, title: &str, body: &str) -> i64 {
        let mut store = state.store.lock().await;
        let n = store.create_note(None).unwrap();
        store.save_note(n.id, title, body, None).unwrap();
        n.id
    }

    async fn attached(state: &AppState) -> Vec<i64> {
        state.attached_chat_notes().await.unwrap().into_iter().map(|n| n.id).collect()
    }

    #[tokio::test]
    async fn known_notes_are_attached_in_the_order_given_and_the_rest_ignored() {
        let (state, dir) = state("order");
        let a = note(&state, "Kings", "<p>A king.</p>").await;
        let b = note(&state, "Bread", "<p>Bread.</p>").await;

        state.attach_chat_notes(vec![b, 9_999, a, b]).await.unwrap();

        assert_eq!(attached(&state).await, vec![b, a]);
        assert_eq!(*state.chat_notes.lock().await, vec![b, a]);
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn an_empty_list_detaches_everything_and_more_than_twelve_is_refused() {
        let (state, dir) = state("limit");
        let mut ids = Vec::new();
        for i in 0..13 {
            ids.push(note(&state, &format!("Note {i}"), "<p>x</p>").await);
        }
        state.attach_chat_notes(ids[..2].to_vec()).await.unwrap();

        let refused = state.attach_chat_notes(ids.clone()).await.unwrap_err();
        assert!(refused.contains("12"), "{refused}");
        assert_eq!(attached(&state).await, ids[..2].to_vec(), "a refusal changes nothing");

        state.attach_chat_notes(ids[..12].to_vec()).await.unwrap();
        assert_eq!(attached(&state).await.len(), 12);

        state.attach_chat_notes(Vec::new()).await.unwrap();
        assert!(attached(&state).await.is_empty());
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_note_deleted_after_it_was_attached_is_no_longer_attached() {
        let (state, dir) = state("deleted");
        let a = note(&state, "Kings", "<p>A king.</p>").await;
        let b = note(&state, "Bread", "<p>Bread.</p>").await;
        state.attach_chat_notes(vec![a, b]).await.unwrap();

        state.store.lock().await.trash_note(a, None).unwrap();

        assert_eq!(attached(&state).await, vec![b]);
        assert_eq!(*state.chat_notes.lock().await, vec![b], "and it is forgotten, not just hidden");
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn the_notebook_is_read_again_for_every_message() {
        let (state, dir) = state("reread");
        let a = note(&state, "Kings", "<p>The old wording.</p>").await;
        let blank = state.store.lock().await.create_note(None).unwrap().id;
        state.attach_chat_notes(vec![a, blank]).await.unwrap();

        let first = read_chat_notes(&state).await;
        assert_eq!(first.len(), 1, "a page with nothing on it is not sent");
        assert_eq!(first[0].title, "Kings");
        assert_eq!(first[0].text, "The old wording.", "plain text, not the stored HTML");

        state.store.lock().await.save_note(a, "Kings", "<p>The new wording.</p>", None).unwrap();
        assert_eq!(read_chat_notes(&state).await[0].text, "The new wording.");
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn nothing_is_read_when_nothing_is_attached() {
        let (state, dir) = state("none");
        note(&state, "Kings", "<p>A king.</p>").await;
        assert!(read_chat_notes(&state).await.is_empty());
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn filing_the_conversation_clears_what_was_attached() {
        let (state, dir) = state("filed");
        let a = note(&state, "Kings", "<p>A king.</p>").await;
        {
            let mut convo = Conversation::new("m");
            convo.push_user("what are these about?");
            convo.push_assistant("Authority, I think.");
            *state.conversation.lock().await = Some(convo);
        }
        state.attach_chat_notes(vec![a]).await.unwrap();

        let filed = end_session_inner(&state, EndReason::Done, false).await.unwrap();

        assert!(filed.is_some(), "the conversation was filed");
        assert!(attached(&state).await.is_empty(), "and the next one starts bare");
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A conversation with one exchange, whose first message was sent with
    /// `open` in the editor.
    async fn talk(state: &AppState, open: Option<i64>) {
        *state.conversation.lock().await = Some(Conversation::new("m"));
        state.record_home(open).await;
        let mut guard = state.conversation.lock().await;
        let convo = guard.as_mut().unwrap();
        convo.push_user("what are these about?");
        convo.push_assistant("Authority, I think.");
    }

    async fn links(state: &AppState) -> Vec<(i64, i64)> {
        let rows = state.store.lock().await.note_conversations().unwrap();
        rows.iter().map(|c| (c.note_id, c.session_id)).collect()
    }

    /// The conversation's page, if it has one. Asking makes none.
    async fn page_of(state: &AppState, session_id: i64) -> Option<crate::store::NoteSummary> {
        let store = state.store.lock().await;
        let all = store.list_notes(None, false).unwrap();
        all.into_iter().find(|n| n.source_session_id == Some(session_id))
    }

    #[tokio::test]
    async fn filing_links_the_home_note_alone_and_none_of_what_it_said() {
        let (state, dir) = state("linked");
        let home = note(&state, "Kings", "<p>A king.</p>").await;
        let attached_too = note(&state, "Bread", "<p>Bread.</p>").await;
        talk(&state, Some(home)).await;
        state.attach_chat_notes(vec![attached_too]).await.unwrap();
        // A later message is not the first: the home does not move with the editor.
        state.record_home(Some(attached_too)).await;

        let filed =
            end_session_inner(&state, EndReason::Done, false).await.unwrap().unwrap().session_id;

        assert_eq!(links(&state).await, vec![(home, filed)]);
        let about = state.store.lock().await.note_conversations().unwrap();
        assert!(!serde_json::to_string(&about).unwrap().contains("A king"), "a link, not the page");

        // The next conversation takes its own home, here none.
        talk(&state, None).await;
        end_session_inner(&state, EndReason::Done, false).await.unwrap().unwrap();
        assert_eq!(links(&state).await, vec![(home, filed)]);
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_home_note_that_is_gone_is_skipped() {
        let (state, dir) = state("gone");
        let home = note(&state, "Kings", "<p>A king.</p>").await;
        talk(&state, Some(home)).await;
        state.store.lock().await.trash_note(home, None).unwrap();

        let filed = end_session_inner(&state, EndReason::Done, false).await.unwrap();

        assert!(filed.is_some());
        assert!(links(&state).await.is_empty());
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_conversation_becomes_a_note_only_when_asked() {
        let (state, dir) = state("pages");
        let filed = |keep| {
            let state = &state;
            async move {
                talk(state, None).await;
                end_session_inner(state, EndReason::Done, keep).await.unwrap().unwrap().session_id
            }
        };
        let quiet = filed(false).await;
        let kept = filed(true).await;
        talk(&state, None).await;
        let idle =
            end_session_inner(&state, EndReason::Idle, false).await.unwrap().unwrap().session_id;

        assert!(page_of(&state, quiet).await.is_none());
        assert!(!page_of(&state, kept).await.unwrap().hidden);
        assert!(page_of(&state, idle).await.is_none());
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_continued_conversation_keeps_its_links_and_its_listed_page() {
        let (state, dir) = state("continued");
        let home = note(&state, "Kings", "<p>A king.</p>").await;
        let other = note(&state, "Bread", "<p>Bread.</p>").await;
        talk(&state, Some(home)).await;
        let first =
            end_session_inner(&state, EndReason::Done, true).await.unwrap().unwrap().session_id;

        // Picked back up with another note in the editor.
        let mut convo = Conversation::new("m");
        convo.push_user("what are these about?");
        convo.push_assistant("Authority, I think.");
        *state.conversation.lock().await = Some(convo);
        *state.continuing.lock().await = Some(first);
        state.record_home(Some(other)).await;
        state.conversation.lock().await.as_mut().unwrap().push_user("and one thing more");
        let again =
            end_session_inner(&state, EndReason::Done, false).await.unwrap().unwrap().session_id;

        assert_eq!(again, first);
        assert_eq!(links(&state).await, vec![(home, first)]);
        assert!(!page_of(&state, first).await.unwrap().hidden, "a listed page is not taken away");
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn a_recovered_conversation_goes_under_its_home_without_a_page() {
        let (state, dir) = state("recovered");
        let home = note(&state, "Kings", "<p>A king.</p>").await;
        talk(&state, Some(home)).await;
        persist_live(&state, None).await;

        recover_live(&state).await;

        let filed = state.recovered.lock().await.unwrap();
        assert_eq!(links(&state).await, vec![(home, filed)]);
        assert!(page_of(&state, filed).await.is_none());
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn pressing_done_on_an_empty_conversation_starts_over_but_the_idle_timer_does_not() {
        let (state, dir) = state("empty");
        let a = note(&state, "Kings", "<p>A king.</p>").await;
        *state.conversation.lock().await = Some(Conversation::new("m"));
        state.attach_chat_notes(vec![a]).await.unwrap();

        assert!(end_session_inner(&state, EndReason::Idle, false).await.unwrap().is_none());
        assert_eq!(attached(&state).await, vec![a], "an idle tick is not the person starting over");

        assert!(end_session_inner(&state, EndReason::Done, false).await.unwrap().is_none());
        assert!(attached(&state).await.is_empty());
        drop(state);
        let _ = std::fs::remove_dir_all(dir);
    }
}
