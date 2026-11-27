//! Bubik, the in-app helper: the tree that lives at the top left, as the app's
//! icon.
//!
//! He knows the app from the documentation in `prompts/` and the person's
//! current state from a snapshot taken on every question — folders,
//! conversations, imports, subjects, the trash, models, the look. He cannot
//! touch anything by himself: he proposes actions in a fixed format, each is
//! shown as a card, and nothing happens until that card is pressed. What he
//! does, and every import, is written to an undo log he can walk back.
//!
//! His conversation is his own. It never reaches the chat, and nothing said
//! to him is read for ideas. API keys are typed into the card, never into the
//! conversation, so the model never sees them.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::LazyLock;
use std::time::Duration;

use fancy_regex::{Captures, Regex};
use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use wasm_bindgen::JsCast;

use crate::local::{fresh_id, now_iso, sleep, store, stored, within, Bus};
use crate::shared::categories::{
    categories, known_categories, rename_category_everywhere, set_category, single_word,
};
use crate::shared::chat::{
    delete_session, detect_local, list_sessions, rename_session, set_session_archived,
    set_session_category,
};
use crate::shared::folders::{
    create_folder, current_folder, delete_folder, folder_merges, list_folders, merge_folders,
    move_session, rename_folder, set_current_folder, unmerge_folders,
};
use crate::shared::ideas::{
    delete_idea, edit_idea, extract_now, list_ideas, reextract_session, stop_digest, Idea,
};
use crate::shared::imports::{
    import_batches, import_conversation, is_import_conversation, set_import_moved,
};
use crate::shared::notice::{pick_and_export, pick_and_import};
use crate::shared::settings::{
    active_models, choose_model, clear_anthropic_key, clear_openrouter_key, get_settings,
    key_status, reextract_all, save_settings, set_anthropic_key, set_openrouter_key, ModelChoice,
    ModelTest, Settings, ACCENTS,
};
use crate::shared::small::{
    edit_definition, empty_trash, list_definitions, list_trash, purge_trashed, remove_definition,
    restore_trashed, session_turns, set_definition_archived,
};
use crate::shared::talks::file_talks_for_digest;
use crate::tauri::{call, invoke};

type R<T> = Result<T, String>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HelperMessage {
    /// "user" or "assistant".
    pub role: String,
    pub content: String,
}

impl HelperMessage {
    pub fn user(content: impl Into<String>) -> Self {
        Self { role: "user".into(), content: content.into() }
    }
}

/// Ask Bubik. Resolves with the whole reply; tokens arrive on `HELPER_TOKEN`.
pub async fn helper_send(system: &str, messages: &[HelperMessage]) -> R<String> {
    invoke("helper_send", json!({ "system": system, "messages": messages })).await
}

pub const HELPER_TOKEN: &str = "helper:token";

/// A guess at the person's next message, offered as Tab-to-accept ghost text.
pub async fn helper_suggest(system: &str, messages: &[HelperMessage]) -> R<String> {
    invoke("helper_suggest", json!({ "system": system, "messages": messages })).await
}

fn prompt(text: &'static str) -> String {
    // A checkout can turn the files' line ends into CRLF; the model should not
    // be sent the difference.
    text.replace("\r\n", "\n")
}

/// The same guess, for the chat rather than for Bubik's bubble.
///
/// The job is identical — read the last few turns, write what this person
/// would plausibly say next — and only the frame differs: in the chat the
/// next message is a thought being carried further, not an instruction to an
/// assistant.
pub async fn chat_suggest(messages: &[HelperMessage], said: &[String]) -> R<String> {
    let mut system = prompt(include_str!("prompts/chat_suggest.txt"));
    if !said.is_empty() {
        system.push_str("\n\nEverything they have said so far in this conversation, oldest first. Match their voice, and follow where their thinking has been going — don't repeat what they already said:\n");
        let lines: Vec<String> = said.iter().map(|x| format!("- {}", squash(x))).collect();
        system.push_str(&lines.join("\n"));
    }
    helper_suggest(&system, messages).await
}

/// Have a local model read the system prompt before the question comes.
pub async fn helper_warm(system: &str) -> R<()> {
    invoke("helper_warm", json!({ "system": system })).await
}

async fn trial_model(kind: &str, host: &str, model: &str, prompt: &str) -> R<ModelTest> {
    invoke("trial_model", json!({ "kind": kind, "host": host, "model": model, "prompt": prompt }))
        .await
}

/// Things only the window itself can do: switch tabs, open panes, file the chat.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HelperUi {
    pub what: &'static str,
    pub tab: Option<String>,
    pub id: Option<i64>,
    pub text: Option<String>,
}

/// Bubik popping out on his own, with something to offer.
#[derive(Clone, Debug, PartialEq)]
pub struct Nudge {
    pub text: String,
    pub actions: Vec<HelperAction>,
    /// Instead of `text`, he lets the model write the nudge: `ask` is shown to
    /// him as the person's message, and his reply — cards and all — becomes
    /// what pops out.
    pub ask: Option<String>,
}

/// Bubik saying one short thing by himself, in a small bubble beside him,
/// without opening. Clicking it opens him on that line, with its cards and
/// `reply` ready as the guess for the answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Peep {
    pub text: String,
    pub actions: Vec<HelperAction>,
    pub reply: String,
}

thread_local! {
    pub static HELPER_UI: Bus<HelperUi> = const { Bus::new() };
    pub static NUDGE: Bus<Nudge> = const { Bus::new() };
    pub static PEEP: Bus<Peep> = const { Bus::new() };
    /// The label of a control to point at.
    pub static POINT: Bus<String> = const { Bus::new() };
    /// His face changed.
    pub static MOOD: Bus<String> = const { Bus::new() };
    /// He is walking out, with his last word.
    pub static LEAVE: Bus<String> = const { Bus::new() };

    /// A bulk rename or retag asks to be stopped part-way. The loops check it
    /// between items, and each new bulk starts with it clear.
    static STOP_REQUESTED: Cell<bool> = const { Cell::new(false) };
    /// What a bulk action is doing right now, for the model to see.
    static BULK_RUNNING: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Folder names as of the last state snapshot, so a card can say "Root"
    /// instead of "folder 1".
    static FOLDER_NAMES: RefCell<HashMap<i64, String>> = RefCell::new(HashMap::new());
    /// Whether this bubble's person has actually been hostile to him.
    static PROVOKED: Cell<bool> = const { Cell::new(false) };
    /// The pending walk-out, so the person can keep the app open.
    static LEAVE_TIMER: Cell<Option<TimeoutHandle>> = const { Cell::new(None) };
}

fn ui(what: &'static str) {
    HELPER_UI.with(|b| b.emit(HelperUi { what, ..Default::default() }));
}

fn ui_id(what: &'static str, id: i64) {
    HELPER_UI.with(|b| b.emit(HelperUi { what, id: Some(id), ..Default::default() }));
}

pub fn nudge(text: &str, actions: Vec<HelperAction>, ask: Option<String>) {
    NUDGE.with(|b| b.emit(Nudge { text: text.to_string(), actions, ask }));
}

pub fn peep(text: &str, actions: Vec<HelperAction>, reply: &str) {
    PEEP.with(|b| b.emit(Peep { text: text.to_string(), actions, reply: reply.to_string() }));
}

// ── pointing ────────────────────────────────────────────────────────────────

/// Whitespace runs collapsed to one space, ends trimmed.
fn squash(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(t: &str, n: usize) -> String {
    t.chars().take(n).collect()
}

/// Controls visible right now, by the name a person would read or hover.
pub fn pointables() -> Vec<(String, web_sys::HtmlElement)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let Ok(els) = document().query_selector_all(
        "button, a[href], input, select, textarea, [role=tab], [role=button], [data-tip]",
    ) else {
        return out;
    };
    let (width, height) = {
        let w = window();
        (
            w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
            w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
        )
    };
    for i in 0..els.length() {
        let Some(el) = els.item(i).and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok()) else {
            continue;
        };
        if el.closest(".helper-anchor, .bubik-point").ok().flatten().is_some() {
            continue;
        }
        let named = ["data-tip", "aria-label", "placeholder", "title"]
            .iter()
            .find_map(|a| el.get_attribute(a).filter(|v| !v.is_empty()))
            .or_else(|| el.text_content());
        let label = clip(&squash(&named.unwrap_or_default()), 70);
        if label.is_empty() || seen.contains(&label.to_lowercase()) {
            continue;
        }
        let r = el.get_bounding_client_rect();
        if r.width() < 4.0
            || r.height() < 4.0
            || r.bottom() < 0.0
            || r.right() < 0.0
            || r.top() > height
            || r.left() > width
        {
            continue;
        }
        let hidden = window()
            .get_computed_style(&el)
            .ok()
            .flatten()
            .and_then(|s| s.get_property_value("visibility").ok())
            .is_some_and(|v| v == "hidden");
        if hidden {
            continue;
        }
        seen.insert(label.to_lowercase());
        out.push((label, el));
        if out.len() >= 150 {
            break;
        }
    }
    out
}

/// The control a label names: exactly, else the first that contains it.
pub fn find_pointable(label: &str) -> Option<web_sys::HtmlElement> {
    let want = squash(label).to_lowercase();
    if want.is_empty() {
        return None;
    }
    let all = pointables();
    all.iter()
        .find(|(l, _)| l.to_lowercase() == want)
        .or_else(|| {
            all.iter().find(|(l, _)| {
                let l = l.to_lowercase();
                l.contains(&want) || want.contains(&l)
            })
        })
        .map(|(_, el)| el.clone())
}

// ── memory ──────────────────────────────────────────────────────────────────

const MEMORY_KEY: &str = "bubik.memory";

/// One thing Bubik keeps. Personal ones are about the person themself and are
/// tied to the ideas they touch, so talking about one brings up the other.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Memory {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub personal: Option<bool>,
    /// Ideas this memory is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ideas: Option<Vec<i64>>,
}

impl Memory {
    pub fn is_personal(&self) -> bool {
        self.personal == Some(true)
    }
}

pub fn memories() -> Vec<Memory> {
    let Some(Value::Array(items)) = stored(MEMORY_KEY).and_then(|s| serde_json::from_str(&s).ok())
    else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|x| match x {
            // Older memories were plain strings.
            Value::String(text) => Some(Memory { text, ..Default::default() }),
            other => serde_json::from_value(other).ok(),
        })
        .collect()
}

/// Whether Bubik knows anything about the person themself yet.
pub fn has_personal_memories() -> bool {
    memories().iter().any(Memory::is_personal)
}

fn words(t: &str) -> HashSet<String> {
    t.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 3)
        .map(str::to_string)
        .collect()
}

/// Ideas that share the most words with a text, best first.
fn ideas_like<'a>(text: &str, ideas: &'a [Idea]) -> Vec<&'a Idea> {
    let q = words(text);
    if q.is_empty() {
        return Vec::new();
    }
    let mut scored: Vec<(&Idea, f64)> = ideas
        .iter()
        .map(|i| {
            let w = words(&format!("{} {} {}", i.title, i.claim, i.tag));
            let n = q.iter().filter(|x| w.contains(*x)).count();
            (i, n as f64 / (q.len() as f64).sqrt())
        })
        .filter(|(_, score)| *score > 0.5)
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored.into_iter().map(|(i, _)| i).collect()
}

fn write_memories(list: &[Memory]) {
    let kept = &list[list.len().saturating_sub(100)..];
    if let Ok(s) = serde_json::to_string(kept) {
        store(MEMORY_KEY, &s);
    }
}

// ── undo log ────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UndoEntry {
    pub id: String,
    pub at: String,
    pub label: String,
    /// Actions that put it back, run in order.
    pub undo: Vec<HelperAction>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub undone: bool,
}

const UNDO_KEY: &str = "bubik.undo";

pub fn undo_log() -> Vec<UndoEntry> {
    stored(UNDO_KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

fn write_undo(mut list: Vec<UndoEntry>) {
    list.truncate(50);
    if let Ok(s) = serde_json::to_string(&list) {
        store(UNDO_KEY, &s);
    }
}

/// Write down how to take something back. Returns its id.
pub fn record_undo(label: &str, undo: Vec<HelperAction>) -> String {
    let id = fresh_id();
    let mut list =
        vec![UndoEntry { id: id.clone(), at: now_iso(), label: label.to_string(), undo, undone: false }];
    list.extend(undo_log());
    write_undo(list);
    id
}

// ── stopping bulk ───────────────────────────────────────────────────────────

/// Ask the running bulk change to stop. Safe when nothing is running.
pub fn stop_bulk() {
    STOP_REQUESTED.set(true);
}

/// Let the window breathe between items of a bulk change. Without a real
/// beat, a bulk retag of a hundred conversations would finish without the
/// card's "running" state (and its Stop button) ever painting.
async fn beat() {
    sleep(0).await;
}

/// Whether an action walks many conversations and can be stopped part-way.
pub fn is_bulk(a: &HelperAction) -> bool {
    matches!(act(a), "rename_conversations" | "categorise_conversations" | "categorise_folder")
}

fn folder_label(id: Option<i64>) -> String {
    let named = id.and_then(|id| FOLDER_NAMES.with(|n| n.borrow().get(&id).cloned()));
    named.unwrap_or_else(|| format!("folder {}", shown(id)))
}

/// Settings Bubik may change, and what each accepts.
fn settable() -> Vec<(&'static str, String)> {
    let accents = ACCENTS
        .iter()
        .map(|(id, _, _)| if id.is_empty() { "\"\" (theme default)".to_string() } else { id.to_string() })
        .collect::<Vec<_>>()
        .join(" | ");
    let fixed = |s: &str| s.to_string();
    vec![
        ("theme", fixed("auto | dark | light | ember | ink | purpura | volcanic | slate | conifer | paper")),
        ("accent", accents),
        ("ui_scale", fixed("number, 0.8 to 1.4")),
        ("layout", fixed("simple | advanced")),
        ("advanced_swap", fixed("true | false")),
        ("map_spread", fixed("loose | balanced | tight")),
        ("map_family_repulsion", fixed("off | gentle | firm | strong")),
        ("map_lock_nodes", fixed("true | false")),
        ("language", fixed("auto | english | polish | spanish")),
        ("chat_stance", fixed("neutral | challenge | organize | connect")),
        (
            "answer_styles",
            fixed("array of brief | examples | questions | plain | steps | analogies | layman | further"),
        ),
        ("recall", fixed("true | false")),
        ("reasoning", fixed("true | false")),
        ("call_mode", fixed("true | false")),
        ("voice", fixed("off | system | neural")),
        ("call_silence_seconds", fixed("number")),
        ("mic_timeout_seconds", fixed("number, 0 = never")),
        ("auto_file", fixed("true | false")),
        ("idle_minutes", fixed("number")),
        ("ask_why", fixed("true | false")),
        ("learning_mode", fixed("true | false")),
        ("show_explanations", fixed("true | false")),
        ("show_timing", fixed("true | false")),
        ("quick_tune", fixed("true | false")),
        ("helper", fixed("false only (you are on while you talk; false switches you, Bubik, off)")),
        (
            "helper_asks_first",
            fixed("true | false (false stops you opening with a question of your own)"),
        ),
    ]
}

const KINDS: &str =
    "ollama | lmstudio | embedded | anthropic | claudecli | codex | geminicli | openrouter";

fn actions_doc() -> String {
    let keys =
        settable().iter().map(|(k, v)| format!("{k} ({v})")).collect::<Vec<_>>().join("; ");
    prompt(include_str!("prompts/actions.txt")).replace("{{KINDS}}", KINDS).replace("{{SETTABLE}}", &keys)
}

/// A JSON value as JavaScript would print it: a whole number has no `.0`.
fn js_json(v: &Value) -> String {
    serde_json::to_string(&tidy(v.clone())).unwrap_or_default()
}

/// Whole-number floats as integers, all the way down, so a setting read back
/// as `125.0` equals the `125` a model wrote.
fn tidy(v: Value) -> Value {
    match v {
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 9e15 => json!(f as i64),
            _ => Value::Number(n),
        },
        Value::Array(items) => Value::Array(items.into_iter().map(tidy).collect()),
        Value::Object(map) => Value::Object(map.into_iter().map(|(k, v)| (k, tidy(v))).collect()),
        other => other,
    }
}

/// What the app looks like right now, in words the model can act on.
async fn snapshot() -> String {
    let (folders, here, settings, trash, active, keys, servers) = futures::join!(
        list_folders(),
        current_folder(),
        get_settings(),
        list_trash(),
        active_models(),
        key_status(),
        within(detect_local(), 1500, Ok(Vec::new())),
    );
    let folders = folders.unwrap_or_default();
    let here = here.unwrap_or(1);
    let settings = settings.ok();
    let trash = trash.unwrap_or_default();
    let servers = servers.unwrap_or_default();
    let (sessions, ideas, defs) =
        futures::join!(list_sessions(Some(here)), list_ideas(Some(here)), list_definitions(Some(here)));
    let sessions = sessions.unwrap_or_default();
    let ideas = ideas.unwrap_or_default();
    let defs = defs.unwrap_or_default();

    let mut lines: Vec<String> = Vec::new();
    lines.push("Folders (id: name, conversations):".into());
    for f in &folders {
        FOLDER_NAMES.with(|n| n.borrow_mut().insert(f.id, f.name.clone()));
        let open = if f.id == here { "  <- open now" } else { "" };
        lines.push(format!("  {}: {} ({}){open}", f.id, f.name, f.session_count));
    }
    lines.push(format!(
        "Conversations in the open folder ({}; id: title [flags]):",
        sessions.len()
    ));
    let convo_categories = categories();
    let mut untagged = 0;
    for s in sessions.iter().take(200) {
        let mut flags: Vec<String> = Vec::new();
        if is_import_conversation(&s.model) {
            flags.push("imported".into());
        }
        if s.archived {
            flags.push("archived".into());
        }
        if s.extract_state == "pending" || s.extract_state == "extracting" {
            flags.push("unread".into());
        }
        // The category it wears, one word. Read from the rail's own list,
        // which is where a person's choice lives — `s.tags` is the summary's
        // idea tags, a different thing.
        match convo_categories.get(&s.id) {
            Some(cat) => flags.push(format!("category: {cat}")),
            None => untagged += 1,
        }
        let title = if s.title.is_empty() { &s.opening } else { &s.title };
        let title = clip(&title.split_whitespace().collect::<Vec<_>>().join(" "), 80);
        let flags = if flags.is_empty() { String::new() } else { format!(" [{}]", flags.join(", ")) };
        lines.push(format!("  {}: {title}{flags}", s.id));
    }
    if untagged > 0 {
        lines.push(format!("  {untagged} of these have no category yet"));
    }
    if sessions.len() > 200 {
        lines.push(format!("  …and {} more", sessions.len() - 200));
    }
    if !sessions.is_empty() {
        // Asked which categories were used, a model answered with the tags
        // the reads pulled out of the IDEAS. The two are said apart here.
        lines.push("A conversation's own category is its `category:` flag above; a conversation without one has no flag. Asked which categories were used, or what a conversation was categorised as, answer from those flags — one line per conversation, with its title. The tags further down are tags on IDEAS, never a conversation's category. If they want some of them changed, that is one categorise_conversations card for the conversations they name.".into());
        // Said outright, because a model that guesses at a wider view answers
        // "categorise all of them" with a sample.
        lines.push("This list is the open folder's whole set of conversations (up to 200); no other folder's conversations are listed. If the person asks to categorise ALL of them, use the categorise_folder card — it covers every conversation without you listing ids. For a hand-picked set, categorise_conversations with those ids. If they mean a different folder's conversations, say so and open_folder it first.".into());
    }
    let mut subjects: Vec<(String, usize)> = Vec::new();
    for i in ideas.iter().filter(|i| !i.tag.is_empty()) {
        match subjects.iter_mut().find(|(t, _)| *t == i.tag) {
            Some((_, n)) => *n += 1,
            None => subjects.push((i.tag.clone(), 1)),
        }
    }
    subjects.sort_by(|a, b| b.1.cmp(&a.1));
    lines.push(format!(
        "Ideas in the open folder: {}. Idea tags (a tag on ideas, NOT a conversation's category):",
        ideas.len()
    ));
    for (t, n) in subjects.iter().take(60) {
        lines.push(format!("  {t}: {n}"));
    }
    lines.push("Some ideas (id: title):".into());
    for i in ideas.iter().take(80) {
        lines.push(format!("  {}: {}", i.id, i.title));
    }
    lines.push(format!("Definitions in the open folder ({}; id: term):", defs.len()));
    for d in defs.iter().take(60) {
        lines.push(format!("  {}: {}", d.id, d.term));
    }
    let batches = import_batches();
    lines.push(format!("Past imports ({}; batch_id: count, what, when):", batches.len()));
    for b in batches.iter().take(20) {
        let moved = b.moved_to.as_ref().map(|m| format!(", moved to {m}")).unwrap_or_default();
        lines.push(format!("  {}: {}, {}, {}{moved}", b.id, b.session_ids.len(), b.what, clip(&b.at, 10)));
    }
    lines.push(format!("Trash ({}; trash_id: kind \"what\"):", trash.len()));
    for t in trash.iter().take(40) {
        lines.push(format!("  {}: {} \"{}\"", t.id, t.kind, clip(&t.label, 80)));
    }
    lines.push("Models:".into());
    let choice = |c: Option<&ModelChoice>| match c {
        Some(c) if c.host.is_empty() => format!("{} {}", c.kind, c.model),
        Some(c) => format!("{} {} @ {}", c.kind, c.model, c.host),
        None => "none".to_string(),
    };
    let loaded = active.as_ref().is_ok_and(|a| a.chat.is_some());
    lines.push(format!(
        "  chat: {}{}",
        choice(settings.as_ref().and_then(|s| s.chat.as_ref())),
        if loaded { "" } else { " (not loaded)" }
    ));
    lines.push(format!(
        "  extraction (reads for ideas): {}",
        choice(settings.as_ref().and_then(|s| s.extraction.as_ref()))
    ));
    if let Ok(keys) = keys {
        lines.push(format!(
            "  keys: anthropic {}, openrouter {}, claude CLI {}",
            if keys.anthropic { "set" } else { "not set" },
            if keys.openrouter { "set" } else { "not set" },
            if keys.claude_cli { "found" } else { "not found" },
        ));
    }
    lines.push("  local servers found now:".into());
    if servers.is_empty() {
        lines.push("    none".into());
    }
    for sv in &servers {
        let models: Vec<&str> = sv.models.iter().take(30).map(|m| m.id.as_str()).collect();
        lines.push(format!("    {} @ {}: {}", sv.kind, sv.host, models.join(", ")));
    }
    let merges = folder_merges().await.unwrap_or_default();
    lines.push(format!(
        "Folder merges, kept forever ({}; merge_id: from -> into, conversations, when):",
        merges.len()
    ));
    let when = |iso: &str| clip(iso, 16).replace('T', " ");
    for m in merges.iter().take(30) {
        lines.push(format!(
            "  {}: \"{}\" -> \"{}\", {}, {}{}",
            m.id,
            m.from_name,
            m.into_name,
            m.session_ids.len(),
            when(&m.merged_at),
            if m.undone_at.is_some() { " [undone]" } else { "" }
        ));
    }
    lines.push("Undo log (newest first; undo_id: what, when):".into());
    for u in undo_log().iter().filter(|u| !u.undone).take(20) {
        lines.push(format!("  {}: {}, {}", u.id, u.label, when(&u.at)));
    }
    if let Some(running) = BULK_RUNNING.with(|b| b.borrow().clone()) {
        lines.push(format!("Bulk action running: {running}. The person can stop it with stop_bulk; the part done is in the undo log."));
    }
    let controls: Vec<String> =
        pointables().iter().map(|(l, _)| serde_json::to_string(l).unwrap_or_default()).collect();
    lines.push(format!(
        "On screen now (controls you can point at): {}",
        if controls.is_empty() { "none".to_string() } else { controls.join(", ") }
    ));
    if let Some(s) = settings.as_ref().and_then(|s| serde_json::to_value(s).ok()) {
        let pairs: Vec<String> = settable()
            .iter()
            .map(|(k, _)| format!("{k}={}", js_json(s.get(*k).unwrap_or(&Value::Null))))
            .collect();
        lines.push(format!("Settings: {}", pairs.join(", ")));
    }
    lines.join("\n")
}

/// Static first, so a model that caches prompt prefixes reuses the most.
pub async fn helper_system() -> String {
    let mem = memories();
    let memory = if mem.is_empty() {
        "(nothing yet)".to_string()
    } else {
        mem.iter()
            .enumerate()
            .map(|(i, m)| {
                let ideas = match &m.ideas {
                    Some(ids) if !ids.is_empty() => format!(
                        " (ideas {})",
                        ids.iter().map(i64::to_string).collect::<Vec<_>>().join(", ")
                    ),
                    _ => String::new(),
                };
                format!("{i}{}: {}{ideas}", if m.is_personal() { " [personal]" } else { "" }, m.text)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    [
        prompt(include_str!("prompts/self.txt")),
        "# Documentation".into(),
        prompt(include_str!("prompts/docs.txt")),
        "# Actions".into(),
        actions_doc(),
        "# Your memory (index: fact)".into(),
        memory,
        "# Current state".into(),
        snapshot().await,
    ]
    .join("\n\n")
}

/// One proposed action: a JSON object whose `do` names it.
pub type HelperAction = Value;

/// The action's name.
pub fn act(a: &HelperAction) -> &str {
    a.get("do").and_then(Value::as_str).unwrap_or("")
}

/// A field as text, the way `String(v ?? "")` reads it.
fn text(a: &HelperAction, key: &str) -> String {
    match a.get(key) {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => js_json(other),
    }
}

fn truthy(a: &HelperAction, key: &str) -> bool {
    match a.get(key) {
        None | Some(Value::Null) | Some(Value::Bool(false)) => false,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(_) => true,
    }
}

fn as_id(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().filter(|f| f.is_finite()).map(|f| f as i64)),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|f| f.is_finite()).map(|f| f as i64),
        _ => None,
    }
}

/// A field as a whole number, where it is one.
fn num(a: &HelperAction, key: &str) -> Option<i64> {
    a.get(key).and_then(as_id)
}

/// A field that has to be an id for the action to mean anything.
fn need(a: &HelperAction, key: &str) -> R<i64> {
    num(a, key).ok_or_else(|| format!("{key} is not a number"))
}

fn ids(a: &HelperAction, key: &str) -> Vec<i64> {
    a.get(key)
        .and_then(Value::as_array)
        .map(|v| v.iter().filter_map(as_id).collect())
        .unwrap_or_default()
}

fn list<'a>(a: &'a HelperAction, key: &str) -> &'a [Value] {
    a.get(key).and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

/// A number as a card shows it; a missing one reads the way it did before.
fn shown(n: Option<i64>) -> String {
    n.map_or_else(|| "NaN".to_string(), |n| n.to_string())
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

fn is_match(re: &Regex, text: &str) -> bool {
    re.is_match(text).unwrap_or(false)
}

static SAID: LazyLock<Regex> =
    LazyLock::new(|| re(r#""(?:text|say|reply|message|response|content)"\s*:\s*""#));
static HAS_DO: LazyLock<Regex> = LazyLock::new(|| re(r#""do"\s*:"#));
static OPENS_OBJECT: LazyLock<Regex> = LazyLock::new(|| re(r#"^\{\s*""#));
static MOOD_FIELD: LazyLock<Regex> = LazyLock::new(|| re(r#""mood"\s*:\s*"([a-z]+)""#));
static TURN_LEAD: LazyLock<Regex> =
    LazyLock::new(|| re(r"^\s*(?:\*\*)?(?:Bubik|You)(?:\*\*)?\s*:\s*"));
static TURN_AGAIN: LazyLock<Regex> = LazyLock::new(|| {
    re(r#"(?:^|\n|["”'’])\s*(?:\*\*)?(?:Bubik|You)(?:\*\*)?\s*:\s*["“]?"#)
});
static DO_OBJECT_START: LazyLock<Regex> = LazyLock::new(|| re(r#"^\{\s*"do"\s*:"#));
static FENCE: LazyLock<Regex> =
    LazyLock::new(|| re(r"```(action|json)?\s*([\s\S]*?)(```|$)"));
static BARE_LINE: LazyLock<Regex> = LazyLock::new(|| {
    re(r#"(?m)^[ \t]*(\{\s*"do"\s*:[^\n]*\}|\[\s*\{\s*"do"\s*:[^\n]*\])[ \t]*$"#)
});
static WRAPPED_LINE: LazyLock<Regex> =
    LazyLock::new(|| re(r#"(?m)^[ \t]*[\[{][^\n]*"do"\s*:[^\n]*[}\]][ \t]*$"#));
static STREAMING_ACTION: LazyLock<Regex> =
    LazyLock::new(|| re(r#"(^|\n)[ \t]*[\[{][^\n]*"do"\s*:[^\n]*$"#));
static CLOSED: LazyLock<Regex> = LazyLock::new(|| re(r"[}\]]\s*$"));
static CATEGORY_FIELD: LazyLock<Regex> = LazyLock::new(|| re(r#""category"\s*:\s*"([^"]+)""#));

/// Read a JSON string literal at `at` (its opening quote), even if it is cut
/// off mid-stream.
fn json_string(s: &str, at: usize) -> String {
    let mut out = String::new();
    let mut chars = s[at..].chars().skip(1);
    while let Some(c) = chars.next() {
        if c == '"' {
            break;
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            None => break,
            Some('u') => {
                let hex: String = chars.by_ref().take(4).collect();
                let code = u32::from_str_radix(&hex, 16).unwrap_or(0);
                out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
            }
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some(e) => out.push(e),
        }
    }
    out
}

/// The reply's prose, and the actions it proposes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    pub prose: String,
    pub actions: Vec<HelperAction>,
}

/// Some models wrap the whole answer in an object of their own invention,
/// like {"mood":"curious","text":"..."}. Unwrap it rather than showing JSON.
fn unwrap_reply(text: &str) -> Option<Parsed> {
    let t = text.trim();
    if !t.starts_with('{') || is_match(&HAS_DO, t) {
        return None;
    }
    let Ok(Some(said)) = SAID.find(t) else {
        // Still streaming the opening of such an object: hide it rather than
        // flash JSON.
        return (is_match(&OPENS_OBJECT, t) && !t.contains('}')).then(Parsed::default);
    };
    let mut actions = Vec::new();
    if let Ok(Some(mood)) = MOOD_FIELD.captures(t) {
        if MOODS.contains(&&mood[1]) {
            actions.push(json!({ "do": "mood", "mood": &mood[1] }));
        }
    }
    Some(Parsed { prose: one_turn(json_string(t, said.end() - 1).trim()), actions })
}

/// Cut a reply back to his own turn.
///
/// Kept talks are stored as `Bubik: …` / `You: …` transcripts, and a small
/// model that has seen that shape will write the next line of the transcript
/// instead of one answer: it labels what it says, then answers again as if a
/// second turn had been asked for. Both halves are its own words, so nothing
/// is lost by keeping the first.
fn one_turn(prose: &str) -> String {
    let body = TURN_LEAD.replace(prose, "");
    // A second label — at the start of a line, or run straight on after a
    // closing quote, which is how it usually arrives.
    match TURN_AGAIN.find(&body) {
        Ok(Some(again)) if again.start() > 0 => {
            let first = again.as_str().chars().next().unwrap_or(' ');
            let keep = if "\"”'’".contains(first) { first.len_utf8() } else { 0 };
            body[..again.start() + keep].trim().to_string()
        }
        _ => body.trim().to_string(),
    }
}

/// Every balanced `{"do": ...}` object inside a line, outermost first.
fn objects_with_do(line: &str) -> Vec<&str> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'{' || !is_match(&DO_OBJECT_START, &line[i..]) {
            i += 1;
            continue;
        }
        let (mut depth, mut in_str, mut j) = (0, false, i);
        while j < bytes.len() {
            let c = bytes[j];
            if in_str {
                if c == b'\\' {
                    j += 1;
                } else if c == b'"' {
                    in_str = false;
                }
            } else if c == b'"' {
                in_str = true;
            } else if c == b'{' {
                depth += 1;
            } else if c == b'}' {
                depth -= 1;
                if depth == 0 {
                    out.push(&line[i..=j]);
                    i = j;
                    break;
                }
            }
            j += 1;
        }
        i += 1;
    }
    out
}

pub fn parse_reply(text: &str) -> Parsed {
    if let Some(wrapped) = unwrap_reply(text) {
        return wrapped;
    }
    let actions = RefCell::new(Vec::new());
    let take = |body: &str| -> bool {
        let Ok(v) = serde_json::from_str::<Value>(body.trim()) else { return false };
        let items = match v {
            Value::Array(items) => items,
            one => vec![one],
        };
        let mut found = false;
        for a in items {
            if a.get("do").is_some_and(Value::is_string) {
                actions.borrow_mut().push(a);
                found = true;
            }
        }
        found
    };
    // Fenced as asked, or with a json / bare fence the model chose instead.
    let prose = FENCE.replace_all(text, |c: &Captures| {
        // Still being written, or not JSON: an action fence is hidden either way.
        let tagged_action = c.get(1).is_some_and(|t| t.as_str() == "action");
        if take(&c[2]) || tagged_action {
            String::new()
        } else {
            c[0].to_string()
        }
    });
    // Smaller models sometimes drop the fence and write the JSON on its own line.
    let prose = BARE_LINE.replace_all(&prose, |c: &Captures| {
        if take(&c[1]) {
            String::new()
        } else {
            c[0].to_string()
        }
    });
    // Or wraps it in a key of its own, often unquoted: {action: {"do": ...}}.
    let prose = WRAPPED_LINE.replace_all(&prose, |c: &Captures| {
        let inner = objects_with_do(&c[0]);
        if !inner.is_empty() && inner.iter().all(|o| take(o)) {
            String::new()
        } else {
            c[0].to_string()
        }
    });
    // A bare action still streaming in.
    let prose = STREAMING_ACTION.replace(&prose, |c: &Captures| {
        if is_match(&CLOSED, &c[0]) {
            c[0].to_string()
        } else {
            c[1].to_string()
        }
    });
    let prose = one_turn(prose.trim());
    Parsed { prose, actions: actions.into_inner() }
}

/// Drop setting cards that would change nothing, like "turn Bubik on" while
/// he talks.
pub async fn drop_noops(actions: Vec<HelperAction>) -> Vec<HelperAction> {
    if !actions.iter().any(|a| act(a) == "set_setting") {
        return actions;
    }
    let Some(s) = get_settings().await.ok().and_then(|s| serde_json::to_value(s).ok()) else {
        return actions;
    };
    actions
        .into_iter()
        .filter(|a| {
            act(a) != "set_setting"
                || js_json(s.get(text(a, "key")).unwrap_or(&Value::Null))
                    != js_json(a.get("value").unwrap_or(&Value::Null))
        })
        .collect()
}

/// Actions that run the moment they arrive, without a card.
pub fn is_silent(a: &HelperAction) -> bool {
    matches!(
        act(a),
        "remember" | "forget" | "point_at" | "read_ideas" | "read_conversation" | "mood" | "storm_off" | "stop_bulk"
    )
}

/// His face, until he changes it. `flat` is the default, blank-ish one.
const MOODS: [&str; 6] = ["happy", "curious", "hurt", "annoyed", "furious", "flat"];

// Insults, roughly. Deliberately a short list of things aimed at a person: it
// is here to tell "you're useless" from "I have been slaving for people who
// never saw me", not to be a swear filter. Missing an insult only costs him a
// face he could have pulled; catching a heavy sentence that is not about him
// at all costs far more.
static HOSTILE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)\b(fuck|fucking|shit|stupid|idiot|idiotic|moron|retard|retarded|dumb|useless|pathetic|garbage|trash|shut up|piss off|screw you|hate you|suck|sucks|worthless)\b")
});
static AT_HIM: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?i)\b(you|your|you're|youre|u|bubik|tree)\b"));

/// Whether one message from the person is aimed at him, and unkind.
pub fn sounds_hostile(text: &str) -> bool {
    if !is_match(&HOSTILE, text) {
        return false;
    }
    // Aimed at him: it talks to him, or it is short enough that it is not a
    // story about someone else that happens to contain a swear word.
    is_match(&AT_HIM, text) || text.trim().chars().count() < 60
}

/// Read the conversation so far for how he is being treated.
pub fn note_provocation(messages: &[HelperMessage]) {
    PROVOKED.set(messages.iter().any(|m| {
        m.role == "user" && !m.content.starts_with('(') && sounds_hostile(&m.content)
    }));
}

/// Start again: a fresh bubble owes nobody a grudge.
pub fn clear_provocation() {
    PROVOKED.set(false);
}

/// The face he is allowed to pull.
///
/// Models mirror. Someone telling him they have been ground down by people
/// who never saw them gets a furious tree in the corner — which, on screen,
/// reads as the app being angry *at them*. The unhappy faces are about how he
/// is being treated, so they need something aimed at him; without it the hard
/// ones soften to listening.
pub fn allowed_mood(mood: &str) -> &str {
    if PROVOKED.get() {
        return mood;
    }
    match mood {
        "furious" | "annoyed" => "flat",
        "hurt" => "curious",
        other => other,
    }
}

/// How long his last word stays on screen before the window goes.
pub const STORM_OFF_MS: u64 = 15_000;

/// Call off a walk-out that has not happened yet.
pub fn cancel_leave() {
    if let Some(t) = LEAVE_TIMER.take() {
        t.clear();
    }
}

/// What pressing the card will do, in words.
pub fn describe_action(a: &HelperAction) -> String {
    let where_to = if truthy(a, "new_folder") {
        format!("a new folder \"{}\"", text(a, "new_folder"))
    } else {
        folder_label(num(a, "folder_id"))
    };
    let archived = if a.get("archived") == Some(&Value::Bool(false)) { "Unarchive" } else { "Archive" };
    let n = |key: &str| shown(num(a, key));
    let t = |key: &str| text(a, key);
    match act(a) {
        "create_folder" => format!("Create folder \"{}\"", t("name")),
        "rename_folder" => {
            format!("Rename {} to \"{}\"", folder_label(num(a, "folder_id")), t("name"))
        }
        "merge_folders" => {
            format!("Merge {} into {}", folder_label(num(a, "from")), folder_label(num(a, "into")))
        }
        "delete_folder" => format!("Delete {}", folder_label(num(a, "folder_id"))),
        "recreate_folder" => format!("Bring back folder \"{}\"", t("name")),
        "unmerge_folders" => {
            if truthy(a, "name") {
                format!("Undo the merge: bring back \"{}\" with its conversations", t("name"))
            } else {
                format!("Undo merge {}: bring the folder back with its conversations", n("merge_id"))
            }
        }
        "move_conversations" => {
            format!("Move {} conversations to {where_to}", list(a, "session_ids").len())
        }
        "move_back" => format!("Move {} conversations back", list(a, "moves").len()),
        "move_import" => {
            let id = t("batch_id");
            match import_batches().into_iter().find(|b| b.id == id) {
                Some(b) => {
                    format!("Move the import \"{}\" ({}) to {where_to}", b.what, b.session_ids.len())
                }
                None => format!("Move the import \"{id}\" (?) to {where_to}"),
            }
        }
        "rename_conversation" => {
            format!("Rename conversation {} to \"{}\"", n("session_id"), t("title"))
        }
        "rename_conversations" => {
            let names = list(a, "names");
            let first = names.iter().map(|x| text(x, "title")).find(|x| !x.trim().is_empty());
            let eg = first.map(|f| format!(" — e.g. \"{}\"", clip(&f, 40))).unwrap_or_default();
            format!("Rename {} conversations{eg}", names.len())
        }
        "categorise_conversations" => {
            let cats = list(a, "categories");
            // The categories named on the card, most proposed first — the
            // person is being asked to OK a whole pile of categorising, so
            // the card has to say what it would write, not just how many.
            let mut tally: Vec<(String, usize)> = Vec::new();
            for g in cats.iter().map(|c| text(c, "category")).filter(|g| !g.is_empty()) {
                match tally.iter_mut().find(|(k, _)| *k == g) {
                    Some((_, n)) => *n += 1,
                    None => tally.push((g, 1)),
                }
            }
            tally.sort_by(|x, y| y.1.cmp(&x.1));
            let summary =
                tally.iter().map(|(g, n)| format!("{g} ×{n}")).collect::<Vec<_>>().join(", ");
            let summary = if summary.is_empty() { summary } else { format!(" — {summary}") };
            format!("Categorise {} conversations{summary}", cats.len())
        }
        "categorise_folder" => {
            format!("Categorise every conversation in {}", folder_label(num(a, "folder_id")))
        }
        "rename_category" => format!(
            "Rename the category \"{}\" to \"{}\" everywhere it is used",
            t("from"),
            t("to")
        ),
        "set_conversation_category" => {
            if t("category").is_empty() {
                format!("Remove the category on conversation {}", n("session_id"))
            } else {
                format!("Categorise conversation {} as \"{}\"", n("session_id"), t("category"))
            }
        }
        "stop_bulk" => "Stop the running change".into(),
        "rename_idea" => format!("Rename idea {} to \"{}\"", n("idea_id"), t("title")),
        "rename_tag" => format!("Rename the tag \"{}\" to \"{}\"", t("from"), t("to")),
        "remove_tag" => format!("Remove the tag \"{}\" from its ideas", t("tag")),
        "empty_trash" => "Empty the trash — permanently".into(),
        "set_setting" => {
            format!("Set {} to {}", t("key"), js_json(a.get("value").unwrap_or(&Value::Null)))
        }
        "restore_trashed" => format!("Restore item {} from the trash", n("trash_id")),
        "purge_trashed" => format!("Delete trash item {} permanently", n("trash_id")),
        "archive_conversation" => format!("{archived} conversation {}", n("session_id")),
        "delete_conversation" => format!("Delete conversation {}", n("session_id")),
        "delete_conversations" => {
            format!("Delete {} conversations", list(a, "session_ids").len())
        }
        "continue_conversation" => format!("Continue conversation {}", n("session_id")),
        "reread_conversation" => format!("Read conversation {} again", n("session_id")),
        "read_now" => "Read everything waiting".into(),
        "stop_reading" => "Stop reading".into(),
        "reread_folder" => format!("Re-read all of folder {}", n("folder_id")),
        "edit_idea" => format!("Change idea {} to \"{}\"", n("idea_id"), t("claim")),
        "delete_idea" => format!("Delete idea {}", n("idea_id")),
        "edit_definition" => {
            format!("Change definition {}: \"{}\"", n("definition_id"), t("term"))
        }
        "archive_definition" => format!("{archived} definition {}", n("definition_id")),
        "delete_definition" => format!("Delete definition {}", n("definition_id")),
        "open_folder" => format!("Switch to folder {}", n("folder_id")),
        "keep_this" => format!(
            "Keep this as a conversation called \"{}\"{}",
            t("title"),
            if a.get("read") == Some(&Value::Bool(true)) { ", and read it into ideas" } else { "" }
        ),
        "mood" => format!("Look {}", t("mood")),
        "storm_off" => "Leave, and close the app".into(),
        "open_tab" => format!("Go to {}", t("tab")),
        "open_conversation" => format!("Open conversation {}", n("session_id")),
        "open_idea" => format!("Open idea {}", n("idea_id")),
        "open_archive" => "Open the archive".into(),
        "open_trash" => "Open the trash".into(),
        "open_folders" => "Open the folder window".into(),
        "file_conversation" => "Make a note of this conversation".into(),
        "new_conversation" => "Make a note of this conversation and start a new one".into(),
        "write_draft" => format!("Put \"{}\" in the chat box", clip(&t("text"), 60)),
        "import_files" => "Import files…".into(),
        "import_folder" => "Import a folder…".into(),
        "export_all" => "Export everything…".into(),
        "choose_model" => {
            let role = match t("role").as_str() {
                "both" => "chat and reading",
                "extraction" => "reading",
                _ => "chat",
            };
            format!("Use {} ({}) for {role}", t("model"), t("kind"))
        }
        "set_api_key" => format!("Save a {} API key", t("provider")),
        "clear_api_key" => format!("Remove the {} API key", t("provider")),
        "test_models" => {
            let ms = list(a, "models");
            let names: Vec<String> = ms.iter().map(|m| text(m, "model")).collect();
            format!("Test {} models: {}", ms.len(), names.join(", "))
        }
        "remember" => format!("Remember: {}", t("text")),
        "point_at" => format!("Point at \"{}\"", t("control")),
        "read_ideas" => {
            if truthy(a, "query") {
                format!("Look up ideas about \"{}\"", t("query"))
            } else {
                "Look up ideas".into()
            }
        }
        "read_conversation" => {
            if truthy(a, "query") {
                return format!("Read the conversation about \"{}\"", t("query"));
            }
            match a.get("session_ids").and_then(Value::as_array) {
                Some(many) if many.len() != 1 => format!("Read {} conversations", many.len()),
                Some(one) => format!("Read conversation {}", shown(one.first().and_then(as_id))),
                None => format!("Read conversation {}", n("session_id")),
            }
        }
        "forget" => format!("Forget memory {}", n("index")),
        "undo" => {
            let id = t("undo_id");
            let label = undo_log().into_iter().find(|u| u.id == id).map(|u| u.label);
            format!("Undo: {}", label.unwrap_or(id))
        }
        other => format!("Unknown action \"{other}\""),
    }
}

pub fn is_dangerous(a: &HelperAction) -> bool {
    matches!(
        act(a),
        "delete_folder"
            | "empty_trash"
            | "merge_folders"
            | "remove_tag"
            | "purge_trashed"
            | "delete_conversation"
            | "delete_conversations"
            | "delete_idea"
            | "delete_definition"
            | "reread_folder"
            | "clear_api_key"
    )
}

/// The folder an action names: an existing one, or a new one made for it.
async fn folder_for(a: &HelperAction) -> R<(i64, String, bool)> {
    if truthy(a, "new_folder") {
        let name = text(a, "new_folder").trim().to_string();
        return Ok((create_folder(&name).await?, name, true));
    }
    let id = need(a, "folder_id")?;
    let f = list_folders().await?.into_iter().find(|f| f.id == id);
    let f = f.ok_or_else(|| format!("there is no folder {id}"))?;
    Ok((id, f.name, false))
}

/// Every conversation, with the folder it is filed in.
async fn everywhere() -> R<Vec<(i64, crate::shared::chat::SessionSummary)>> {
    let mut out = Vec::new();
    for f in list_folders().await? {
        for s in list_sessions(Some(f.id)).await.unwrap_or_default() {
            out.push((f.id, s));
        }
    }
    Ok(out)
}

/// Where each conversation is filed now, to move it back later.
async fn where_are(wanted: &[i64]) -> R<Vec<(i64, i64)>> {
    let at: HashMap<i64, i64> = everywhere().await?.into_iter().map(|(f, s)| (s.id, f)).collect();
    Ok(wanted.iter().filter_map(|id| Some((*id, *at.get(id)?))).collect())
}

/// The titles of conversations, whichever folder they are in, to put back.
async fn titles_of(wanted: &[i64]) -> R<HashMap<i64, String>> {
    Ok(everywhere()
        .await?
        .into_iter()
        .filter(|(_, s)| wanted.contains(&s.id))
        .map(|(_, s)| (s.id, s.title))
        .collect())
}

/// The newest thing in the trash — what a delete just put there.
async fn newest_trash() -> Option<i64> {
    list_trash().await.ok()?.iter().map(|t| t.id).max()
}

#[derive(Default)]
struct Done {
    note: String,
    undo: Vec<HelperAction>,
    follow_up: Option<String>,
}

fn done(note: impl Into<String>) -> R<Done> {
    Ok(Done { note: note.into(), ..Default::default() })
}

fn done_undo(note: impl Into<String>, undo: Vec<HelperAction>) -> R<Done> {
    Ok(Done { note: note.into(), undo, follow_up: None })
}

/// Extra input an action's card collected, never shown to the model.
#[derive(Clone, Debug, Default)]
pub struct CardInput {
    pub key: Option<String>,
    /// What was said in the bubble, for `keep_this`. The model never writes
    /// this itself: it is filled in from the conversation on screen.
    pub transcript: Option<String>,
}

fn set_bulk(what: Option<String>) {
    BULK_RUNNING.with(|b| *b.borrow_mut() = what);
}

/// Do it. Resolves with a line saying what happened.
fn perform(a: HelperAction, input: CardInput) -> Pin<Box<dyn Future<Output = R<Done>>>> {
    Box::pin(async move {
        let a = &a;
        let t = |key: &str| text(a, key);
        match act(a) {
            "create_folder" => {
                let id = create_folder(t("name").trim()).await?;
                done_undo(
                    format!("Created \"{}\".", t("name")),
                    vec![json!({ "do": "delete_folder", "folder_id": id })],
                )
            }
            "rename_folder" => {
                let id = need(a, "folder_id")?;
                let old = list_folders().await?.into_iter().find(|f| f.id == id).map(|f| f.name);
                rename_folder(id, t("name").trim()).await?;
                done_undo(
                    format!("Renamed to \"{}\".", t("name")),
                    old.map(|old| json!({ "do": "rename_folder", "folder_id": id, "name": old }))
                        .into_iter()
                        .collect(),
                )
            }
            "merge_folders" => {
                let (from, into) = (need(a, "from")?, need(a, "into")?);
                let name = list_folders()
                    .await?
                    .into_iter()
                    .find(|f| f.id == from)
                    .map_or_else(|| "Merged".to_string(), |f| f.name);
                let moved: Vec<i64> =
                    list_sessions(Some(from)).await?.iter().map(|s| s.id).collect();
                merge_folders(from, into).await?;
                let last = folder_merges().await?.into_iter().next();
                ui("refresh");
                done_undo(
                    "Merged.",
                    vec![match last {
                        Some(last) => {
                            json!({ "do": "unmerge_folders", "merge_id": last.id, "name": last.from_name })
                        }
                        None => json!({ "do": "recreate_folder", "name": name, "session_ids": moved }),
                    }],
                )
            }
            "unmerge_folders" => {
                let id = need(a, "merge_id")?;
                let m = folder_merges().await?.into_iter().find(|m| m.id == id);
                unmerge_folders(id).await?;
                ui("refresh");
                done(format!(
                    "\"{}\" is back.",
                    m.map_or_else(|| "The folder".to_string(), |m| m.from_name)
                ))
            }
            "delete_folder" => {
                let id = need(a, "folder_id")?;
                let name = list_folders()
                    .await?
                    .into_iter()
                    .find(|f| f.id == id)
                    .map_or_else(|| "Folder".to_string(), |f| f.name);
                let held: Vec<i64> =
                    list_sessions(Some(id)).await.unwrap_or_default().iter().map(|s| s.id).collect();
                delete_folder(id).await?;
                ui("refresh");
                done_undo(
                    "Deleted the folder.",
                    vec![json!({ "do": "recreate_folder", "name": name, "session_ids": held })],
                )
            }
            "recreate_folder" => {
                let id = create_folder(&t("name")).await?;
                for s in ids(a, "session_ids") {
                    move_session(s, id).await?;
                }
                ui("refresh");
                done(format!("\"{}\" is back.", t("name")))
            }
            "move_conversations" => {
                let moving = ids(a, "session_ids");
                let back = where_are(&moving).await?;
                let (folder, name, created) = folder_for(a).await?;
                for id in &moving {
                    move_session(*id, folder).await?;
                }
                ui("refresh");
                let mut undo = vec![json!({ "do": "move_back", "moves": back })];
                if created {
                    undo.push(json!({ "do": "delete_folder", "folder_id": folder }));
                }
                done_undo(format!("Moved {} to \"{name}\".", moving.len()), undo)
            }
            "move_back" => {
                let moves: Vec<(i64, i64)> = list(a, "moves")
                    .iter()
                    .filter_map(|m| Some((as_id(m.get(0)?)?, as_id(m.get(1)?)?)))
                    .collect();
                for (s, f) in &moves {
                    move_session(*s, *f).await?;
                }
                ui("refresh");
                done(format!("Moved {} back.", moves.len()))
            }
            "move_import" => {
                let batch = t("batch_id");
                let b = import_batches()
                    .into_iter()
                    .find(|b| b.id == batch)
                    .ok_or("that import is not remembered")?;
                let back = where_are(&b.session_ids).await?;
                let (folder, name, created) = folder_for(a).await?;
                for id in &b.session_ids {
                    move_session(*id, folder).await?;
                }
                set_import_moved(&b.id, &name);
                ui("refresh");
                let mut undo = vec![json!({ "do": "move_back", "moves": back })];
                if created {
                    undo.push(json!({ "do": "delete_folder", "folder_id": folder }));
                }
                done_undo(format!("Moved {} to \"{name}\".", b.session_ids.len()), undo)
            }
            "rename_conversation" => {
                let id = need(a, "session_id")?;
                let here = current_folder().await.unwrap_or(1);
                let old = list_sessions(Some(here))
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .find(|s| s.id == id)
                    .map(|s| s.title);
                rename_session(id, t("title").trim()).await?;
                ui("refresh");
                done_undo(
                    "Renamed.",
                    old.map(|old| json!({ "do": "rename_conversation", "session_id": id, "title": old }))
                        .into_iter()
                        .collect(),
                )
            }
            "rename_conversations" => {
                let names: Vec<(i64, String)> = list(a, "names")
                    .iter()
                    .filter_map(|n| Some((num(n, "session_id")?, text(n, "title").trim().to_string())))
                    .collect();
                if names.is_empty() {
                    return Err("no conversations to rename".into());
                }
                let olds = titles_of(&names.iter().map(|(id, _)| *id).collect::<Vec<_>>()).await?;
                STOP_REQUESTED.set(false);
                set_bulk(Some(format!("renaming {} conversations", names.len())));
                let mut undo = Vec::new();
                let (mut renamed, mut failed) = (0, 0);
                for (id, title) in &names {
                    if STOP_REQUESTED.get() {
                        break;
                    }
                    let Some(old) = olds.get(id).filter(|old| !title.is_empty() && *old != title)
                    else {
                        continue;
                    };
                    match rename_session(*id, title).await {
                        Ok(()) => {
                            undo.push(json!({ "do": "rename_conversation", "session_id": id, "title": old }));
                            renamed += 1;
                        }
                        Err(_) => failed += 1,
                    }
                    beat().await;
                }
                set_bulk(None);
                ui("refresh");
                let note = if STOP_REQUESTED.get() {
                    format!("Stopped after {renamed} of {}.", names.len())
                } else if renamed > 0 {
                    let failed = if failed > 0 { format!(", {failed} failed") } else { String::new() };
                    format!("Renamed {renamed}{failed}.")
                } else {
                    "Nothing renamed.".into()
                };
                done_undo(note, undo)
            }
            "rename_idea" => {
                let id = need(a, "idea_id")?;
                let old = list_ideas(None)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .find(|i| i.id == id)
                    .map(|i| i.title)
                    .filter(|t| !t.is_empty());
                invoke::<()>("rename_idea", json!({ "ideaId": id, "title": t("title").trim() })).await?;
                done_undo(
                    "Renamed.",
                    old.map(|old| json!({ "do": "rename_idea", "idea_id": id, "title": old }))
                        .into_iter()
                        .collect(),
                )
            }
            "rename_tag" => {
                let (from, to) = (t("from"), t("to").trim().to_string());
                let n: i64 = invoke("rename_tag", json!({ "from": from, "to": to })).await?;
                done_undo(
                    format!("Renamed on {n} ideas."),
                    vec![json!({ "do": "rename_tag", "from": to, "to": from })],
                )
            }
            "remove_tag" => {
                let n: i64 = invoke("rename_tag", json!({ "from": t("tag"), "to": "" })).await?;
                done(format!("Removed from {n} ideas."))
            }
            "categorise_conversations" => {
                let items: Vec<(i64, String)> = list(a, "categories")
                    .iter()
                    .filter_map(|c| Some((num(c, "session_id")?, text(c, "category"))))
                    .collect();
                if items.is_empty() {
                    return Err("no conversations to categorise".into());
                }
                let before = categories();
                // A category is the person's to give: the model may only
                // choose one that already exists. An invented word is skipped
                // rather than written.
                let allowed = known_categories();
                STOP_REQUESTED.set(false);
                set_bulk(Some(format!("categorising {} conversations", items.len())));
                let mut undo = Vec::new();
                let (mut changed, mut failed) = (0, 0);
                for (id, category) in &items {
                    if STOP_REQUESTED.get() {
                        break;
                    }
                    let clean = single_word(category);
                    if !clean.is_empty() && !allowed.contains(&clean) {
                        failed += 1;
                        continue;
                    }
                    let stored = set_category(*id, &clean);
                    match set_session_category(*id, &stored).await {
                        Ok(()) => {
                            let was = before.get(id).cloned().unwrap_or_default();
                            if was != stored {
                                undo.push(json!({ "do": "set_conversation_category", "session_id": id, "category": was }));
                            }
                            changed += 1;
                        }
                        Err(_) => failed += 1,
                    }
                    beat().await;
                }
                set_bulk(None);
                ui("refresh");
                let note = if STOP_REQUESTED.get() {
                    format!("Stopped after {changed} of {}.", items.len())
                } else if changed > 0 {
                    let failed = if failed > 0 { format!(", {failed} failed") } else { String::new() };
                    format!("Categorised {changed}{failed}.")
                } else {
                    "Nothing categorised.".into()
                };
                done_undo(note, undo)
            }
            "categorise_folder" => {
                // "Categorise all of them" without trusting the model to
                // enumerate: the app walks the folder itself and asks for one
                // category at a time.
                let all = list_sessions(Some(need(a, "folder_id")?)).await?;
                // The conversation's own category is the only thing that
                // counts as done — NOT the summary's `tags`, which are the
                // tags the read pulled out of the ideas.
                let todo: Vec<_> = all.into_iter().filter(|s| s.category.trim().is_empty()).collect();
                if todo.is_empty() {
                    return done("Every conversation there already has a category.");
                }
                let known = known_categories();
                let known_block = if known.is_empty() {
                    String::new()
                } else {
                    format!(" Choose ONLY from these categories — you cannot coin a new one: {}. If none fits, reply {{\"category\":\"\"}}.", known.join(", "))
                };
                STOP_REQUESTED.set(false);
                set_bulk(Some(format!("categorising {} conversations", todo.len())));
                let mut undo = Vec::new();
                let (mut changed, mut failed) = (0, 0);
                for s in &todo {
                    if STOP_REQUESTED.get() {
                        break;
                    }
                    let system = format!(
                        "Reply with JSON only, on one line: {{\"category\":\"...\"}}. category: exactly ONE short lowercase word for what the conversation ITSELF IS — NOT what it is about. Choose only from the categories already in use; never coin a new one, never a phrase or a specific subject. If none fits, reply {{\"category\":\"\"}}.{known_block}\n\nTitle: {}\nFirst words: {}",
                        if s.title.is_empty() { "(none)" } else { &s.title },
                        clip(&squash(&s.opening), 400),
                    );
                    let reply = helper_send(
                        &system,
                        &[HelperMessage::user("What is this conversation's category?")],
                    )
                    .await;
                    let cat = reply
                        .ok()
                        .and_then(|r| CATEGORY_FIELD.captures(&r).ok().flatten().map(|m| single_word(&m[1])))
                        .unwrap_or_default();
                    // Only a category that already exists is written.
                    if !cat.is_empty() && known.contains(&cat) {
                        let stored = set_category(s.id, &cat);
                        if set_session_category(s.id, &stored).await.is_ok() {
                            undo.push(json!({ "do": "set_conversation_category", "session_id": s.id, "category": s.category }));
                            changed += 1;
                        } else {
                            failed += 1;
                        }
                    } else {
                        failed += 1;
                    }
                    beat().await;
                }
                set_bulk(None);
                ui("refresh");
                let note = if STOP_REQUESTED.get() {
                    format!("Stopped after {changed} of {}.", todo.len())
                } else {
                    let skipped = if failed > 0 { format!(", {failed} skipped") } else { String::new() };
                    format!("Categorised {changed}{skipped}.")
                };
                done_undo(note, undo)
            }
            "set_conversation_category" => {
                let id = need(a, "session_id")?;
                let stored = set_category(id, &single_word(&t("category")));
                set_session_category(id, &stored).await?;
                ui("refresh");
                done(if stored.is_empty() {
                    "Category cleared.".to_string()
                } else {
                    format!("Categorised as \"{stored}\".")
                })
            }
            "rename_category" => {
                // One word renamed everywhere it is worn. The cache is
                // rewritten in one go, then the store is told per
                // conversation; undo puts each back.
                let (from, to) = (single_word(&t("from")), single_word(&t("to")));
                if from.is_empty() || to.is_empty() {
                    return Err("a category is one word".into());
                }
                if from == to {
                    return done("The name is already that.");
                }
                let changed = rename_category_everywhere(&from, &to);
                if changed.is_empty() {
                    return done(format!("No conversation is categorised \"{from}\"."));
                }
                let mut failed = 0;
                for id in &changed {
                    if set_session_category(*id, &to).await.is_err() {
                        failed += 1;
                    }
                }
                ui("refresh");
                let tail = if failed > 0 { format!(", {failed} failed") } else { String::new() };
                done_undo(
                    format!("Renamed \"{from}\" to \"{to}\" on {}{tail}.", changed.len() - failed),
                    changed
                        .iter()
                        .map(|id| json!({ "do": "set_conversation_category", "session_id": id, "category": from }))
                        .collect(),
                )
            }
            "empty_trash" => {
                empty_trash().await?;
                done("Trash emptied.")
            }
            "set_setting" => {
                let key = t("key");
                if !settable().iter().any(|(k, _)| *k == key) {
                    return Err(format!("{key} is not something Bubik can change"));
                }
                let current = get_settings().await?;
                let mut as_json = serde_json::to_value(&current).map_err(|e| e.to_string())?;
                let old = as_json.get(&key).cloned().unwrap_or(Value::Null);
                let value = a.get("value").cloned().unwrap_or(Value::Null);
                if js_json(&old) == js_json(&value) {
                    return done(format!("{key} was already that."));
                }
                as_json[&key] = value;
                let next: Settings =
                    serde_json::from_value(as_json).map_err(|e| format!("{key}: {e}"))?;
                save_settings(&next).await?;
                done_undo(
                    format!("{key} set."),
                    vec![json!({ "do": "set_setting", "key": key, "value": tidy(old) })],
                )
            }
            "restore_trashed" => {
                restore_trashed(need(a, "trash_id")?).await?;
                ui("refresh");
                done("Restored.")
            }
            "purge_trashed" => {
                purge_trashed(need(a, "trash_id")?).await?;
                done("Gone for good.")
            }
            "archive_conversation" => {
                let id = need(a, "session_id")?;
                let on = a.get("archived") != Some(&Value::Bool(false));
                set_session_archived(id, on).await?;
                ui("refresh");
                done_undo(
                    if on { "Archived." } else { "Unarchived." },
                    vec![json!({ "do": "archive_conversation", "session_id": id, "archived": !on })],
                )
            }
            "delete_conversation" | "delete_conversations" => {
                let going = if act(a) == "delete_conversation" {
                    vec![need(a, "session_id")?]
                } else {
                    ids(a, "session_ids")
                };
                let mut undo = Vec::new();
                for id in &going {
                    delete_session(*id).await?;
                    if let Some(trash) = newest_trash().await {
                        undo.push(json!({ "do": "restore_trashed", "trash_id": trash }));
                    }
                }
                ui("refresh");
                done_undo(
                    if going.len() == 1 {
                        "In the trash.".to_string()
                    } else {
                        format!("{} in the trash.", going.len())
                    },
                    undo,
                )
            }
            "continue_conversation" => {
                ui_id("continue", need(a, "session_id")?);
                done("Loading it back.")
            }
            "reread_conversation" => {
                reextract_session(need(a, "session_id")?).await?;
                done("Queued to be read again. It reads when you press Read.")
            }
            "read_now" => {
                file_talks_for_digest().await;
                // The map is made from notes: put their unmapped words on the list
                // first, as the Map ideas button does.
                crate::shared::notes::map_notes(None).await?;
                extract_now(None).await?;
                done("Reading.")
            }
            "stop_reading" => {
                stop_digest().await?;
                done("Stopped.")
            }
            "reread_folder" => {
                let n = reextract_all(Some(need(a, "folder_id")?)).await?;
                done(format!("Queued {n} to be read again."))
            }
            "edit_idea" => {
                let id = need(a, "idea_id")?;
                let old = list_ideas(None)
                    .await
                    .unwrap_or_default()
                    .into_iter()
                    .find(|i| i.id == id)
                    .map(|i| i.claim)
                    .filter(|c| !c.is_empty());
                edit_idea(id, t("claim").trim()).await?;
                done_undo(
                    "Changed.",
                    old.map(|old| json!({ "do": "edit_idea", "idea_id": id, "claim": old }))
                        .into_iter()
                        .collect(),
                )
            }
            "delete_idea" => {
                delete_idea(need(a, "idea_id")?).await?;
                done_undo(
                    "Deleted.",
                    newest_trash()
                        .await
                        .map(|t| json!({ "do": "restore_trashed", "trash_id": t }))
                        .into_iter()
                        .collect(),
                )
            }
            "edit_definition" => {
                let id = need(a, "definition_id")?;
                let old =
                    list_definitions(None).await.unwrap_or_default().into_iter().find(|d| d.id == id);
                edit_definition(id, t("term").trim(), t("definition").trim()).await?;
                done_undo(
                    "Changed.",
                    old.map(|old| json!({ "do": "edit_definition", "definition_id": id, "term": old.term, "definition": old.definition }))
                        .into_iter()
                        .collect(),
                )
            }
            "archive_definition" => {
                let id = need(a, "definition_id")?;
                let on = a.get("archived") != Some(&Value::Bool(false));
                set_definition_archived(id, on).await?;
                done_undo(
                    if on { "Archived." } else { "Unarchived." },
                    vec![json!({ "do": "archive_definition", "definition_id": id, "archived": !on })],
                )
            }
            "delete_definition" => {
                remove_definition(need(a, "definition_id")?).await?;
                done_undo(
                    "Deleted.",
                    newest_trash()
                        .await
                        .map(|t| json!({ "do": "restore_trashed", "trash_id": t }))
                        .into_iter()
                        .collect(),
                )
            }
            "open_folder" => {
                let old = current_folder().await.ok();
                let id = need(a, "folder_id")?;
                set_current_folder(id).await?;
                ui_id("folder", id);
                done_undo(
                    "Switched.",
                    old.map(|old| json!({ "do": "open_folder", "folder_id": old })).into_iter().collect(),
                )
            }
            "open_tab" => {
                HELPER_UI.with(|b| {
                    b.emit(HelperUi { what: "tab", tab: Some(t("tab")), ..Default::default() })
                });
                done("There.")
            }
            "open_conversation" => {
                ui_id("open_conversation", need(a, "session_id")?);
                done("Opened.")
            }
            "open_idea" => {
                ui_id("open_idea", need(a, "idea_id")?);
                done("Opened.")
            }
            "open_archive" => {
                ui("archive");
                done("Opened.")
            }
            "open_trash" => {
                ui("trash");
                done("Opened.")
            }
            "open_folders" => {
                ui("folders");
                done("Opened.")
            }
            "file_conversation" => {
                ui("done");
                done("Filed.")
            }
            "new_conversation" => {
                ui("new");
                done("Fresh start.")
            }
            "write_draft" => {
                HELPER_UI.with(|b| {
                    b.emit(HelperUi { what: "draft", text: Some(t("text")), ..Default::default() })
                });
                done("It's in the box.")
            }
            "import_files" => {
                pick_and_import(false).await;
                done("Import finished.")
            }
            "import_folder" => {
                pick_and_import(true).await;
                done("Import finished.")
            }
            "export_all" => {
                pick_and_export().await;
                done("Export done.")
            }
            "choose_model" => {
                let (kind, host, model) = (t("kind"), t("host"), t("model"));
                let s = get_settings().await?;
                let roles: &[&str] = match t("role").as_str() {
                    "both" => &["chat", "extraction"],
                    "extraction" => &["extraction"],
                    _ => &["chat"],
                };
                let mut undo = Vec::new();
                for role in roles {
                    let old = if *role == "chat" { &s.chat } else { &s.extraction };
                    choose_model(role, &kind, &host, &model).await?;
                    if let Some(old) = old {
                        undo.push(json!({ "do": "choose_model", "role": role, "kind": old.kind, "host": old.host, "model": old.model }));
                    }
                }
                done_undo(format!("Now using {model}."), undo)
            }
            "set_api_key" => {
                let key = input.key.as_deref().unwrap_or("").trim();
                if key.is_empty() {
                    return Err("type the key into the field first".into());
                }
                let models = if t("provider") == "openrouter" {
                    set_openrouter_key(key, false).await?
                } else {
                    set_anthropic_key(key, false).await?
                };
                let some: Vec<&str> = models.iter().take(40).map(String::as_str).collect();
                Ok(Done {
                    note: format!("Key saved and checked — {} models available.", models.len()),
                    undo: Vec::new(),
                    follow_up: Some(format!(
                        "(The {} key was saved. {} models: {})",
                        t("provider"),
                        models.len(),
                        some.join(", ")
                    )),
                })
            }
            "clear_api_key" => {
                if t("provider") == "openrouter" {
                    clear_openrouter_key().await?;
                } else {
                    clear_anthropic_key().await?;
                }
                done("Key removed.")
            }
            "test_models" => {
                let models: Vec<&Value> = list(a, "models").iter().take(6).collect();
                let asked = t("prompt");
                let asked = if asked.is_empty() {
                    "In two sentences, explain what a note-taking app is for.".to_string()
                } else {
                    asked
                };
                let mut results = Vec::new();
                for m in &models {
                    let (kind, model) = (text(m, "kind"), text(m, "model"));
                    let r = trial_model(&kind, &text(m, "host"), &model, &asked).await.unwrap_or_else(
                        |e| ModelTest { ok: false, ms: 0.0, reply: String::new(), error: Some(e) },
                    );
                    let took = if r.ok {
                        format!("{:.1}s", r.ms / 1000.0)
                    } else {
                        format!("failed: {}", r.error.unwrap_or_else(|| "null".into()))
                    };
                    results.push(format!("## {model} ({kind}) — {took}\n{}", r.reply));
                }
                Ok(Done {
                    note: format!("Tested {}.", models.len()),
                    undo: Vec::new(),
                    follow_up: Some(format!(
                        "(Test results for the prompt \"{asked}\". Compare them and recommend one.)\n\n{}",
                        results.join("\n\n")
                    )),
                })
            }
            "remember" => {
                let said = t("text").trim().to_string();
                if said.is_empty() {
                    return done("Nothing to remember.");
                }
                let personal = a.get("personal") == Some(&Value::Bool(true));
                let mut about = ids(a, "idea_ids");
                if personal && about.is_empty() {
                    // Tie it to what they think, even when the model named nothing.
                    let all = list_ideas(None).await.unwrap_or_default();
                    about = ideas_like(&said, &all).iter().take(3).map(|i| i.id).collect();
                }
                let mut all = memories();
                all.push(Memory {
                    text: said,
                    personal: personal.then_some(true),
                    ideas: (!about.is_empty()).then_some(about),
                });
                write_memories(&all);
                done("Remembered.")
            }
            "mood" => {
                let asked = t("mood");
                let asked = if MOODS.contains(&asked.as_str()) { asked.as_str() } else { "flat" };
                let mood = allowed_mood(asked).to_string();
                MOOD.with(|b| b.emit(mood.clone()));
                done(format!("Looking {mood}."))
            }
            "storm_off" => {
                // Same guard as the face, and for the same reason: walking
                // out of a conversation nobody was rude in would land on
                // someone who had just told him something hard.
                if !PROVOKED.get() {
                    return done("Staying.");
                }
                // The word goes out first and the window goes a while later,
                // so whatever he said last is actually read. The person can
                // keep the app open meanwhile.
                LEAVE.with(|b| b.emit(t("say")));
                cancel_leave();
                let timer = set_timeout_with_handle(
                    || {
                        LEAVE_TIMER.set(None);
                        leptos::task::spawn_local(async {
                            let _ = call::<()>("close_app").await;
                        });
                    },
                    Duration::from_millis(STORM_OFF_MS),
                );
                LEAVE_TIMER.set(timer.ok());
                done("Leaving.")
            }
            "keep_this" => {
                let own = t("text").trim().to_string();
                let kept = if own.is_empty() { input.transcript.clone().unwrap_or_default() } else { own };
                let kept = kept.trim();
                if kept.is_empty() {
                    return Err("there is nothing here to keep yet".into());
                }
                let title = t("title").trim().to_string();
                let title = if title.is_empty() { "A talk with Bubik".to_string() } else { title };
                let id = import_conversation(kept, false, &format!("bubik/{title}")).await?;
                // Renamed after the fact: the import names itself from its
                // first line, which for a bubble exchange is whatever they
                // happened to open with.
                let _ = rename_session(id, &title).await;
                let undo = vec![json!({ "do": "delete_conversation", "session_id": id })];
                if a.get("read") == Some(&Value::Bool(true)) {
                    // A conversation is read through its note, which is made when
                    // it is filed and mapped when the person asks.
                    return done_undo(
                        format!("Kept as \"{title}\". It becomes a note, and is read when you map your notes."),
                        undo,
                    );
                }
                done_undo(format!("Kept as \"{title}\"."), undo)
            }
            "point_at" => {
                let control = t("control");
                if find_pointable(&control).is_none() {
                    return Err(format!("nothing on screen is called \"{control}\""));
                }
                POINT.with(|b| b.emit(control));
                done("Pointing.")
            }
            "read_ideas" => {
                let all = list_ideas(None).await.unwrap_or_default();
                let wanted = ids(a, "idea_ids");
                let q = t("query").trim().to_string();
                let found: Vec<&Idea> = if !wanted.is_empty() {
                    all.iter().filter(|i| wanted.contains(&i.id)).collect()
                } else {
                    let needle = q.to_lowercase();
                    let mut seen = HashSet::new();
                    all.iter()
                        .filter(|i| {
                            !q.is_empty()
                                && format!("{} {} {}", i.title, i.claim, i.tag)
                                    .to_lowercase()
                                    .contains(&needle)
                        })
                        .chain(ideas_like(&q, &all))
                        .filter(|i| seen.insert(i.id))
                        .collect()
                };
                let mem = memories();
                let body: Vec<String> = found
                    .iter()
                    .take(8)
                    .map(|i| {
                        let quotes: Vec<String> = i
                            .evidence
                            .iter()
                            .take(2)
                            .map(|e| format!("  > \"{}\"", clip(&squash(&e.quote), 300)))
                            .collect();
                        let notes: Vec<String> =
                            i.addenda.iter().map(|d| format!("  (later: {})", d.text)).collect();
                        let about: Vec<String> = mem
                            .iter()
                            .filter(|m| m.ideas.as_ref().is_some_and(|x| x.contains(&i.id)))
                            .map(|m| format!("  (you remember: {})", m.text))
                            .collect();
                        [
                            format!("## {}: {} [{}]", i.id, i.title, i.tag),
                            i.claim.clone(),
                            quotes.join("\n"),
                            notes.join("\n"),
                            about.join("\n"),
                        ]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n")
                    })
                    .collect();
                let for_q = if q.is_empty() { String::new() } else { format!(" for \"{q}\"") };
                Ok(Done {
                    note: format!("Found {}.", found.len()),
                    undo: Vec::new(),
                    follow_up: Some(if body.is_empty() {
                        format!("(No ideas found{for_q}. Say so plainly.)")
                    } else {
                        format!(
                            "(Ideas found{for_q}, {} in all. Read back what matters, in the person's own words.)\n\n{}",
                            found.len(),
                            body.join("\n\n")
                        )
                    }),
                })
            }
            "read_conversation" => {
                let q = t("query").trim().to_string();
                let mut wanted = ids(a, "session_ids");
                wanted.extend(num(a, "session_id"));
                // A query is for when the conversation is not in the open
                // folder, so it reaches across all of them.
                if !q.is_empty() && wanted.is_empty() {
                    let needle = q.to_lowercase();
                    for (_, s) in everywhere().await? {
                        if format!("{} {}", s.title, s.opening).to_lowercase().contains(&needle) {
                            wanted.push(s.id);
                        }
                    }
                }
                let mut seen = HashSet::new();
                wanted.retain(|id| seen.insert(*id));
                wanted.truncate(3);
                if wanted.is_empty() {
                    return Ok(Done {
                        note: if q.is_empty() {
                            "No conversation named.".into()
                        } else {
                            format!("No conversation matches \"{q}\".")
                        },
                        undo: Vec::new(),
                        follow_up: Some(if q.is_empty() {
                            "(No conversation was named, so nothing was read. Ask which one they mean in one short question, naming a title from the state — or offer read_now if they meant the conversations still waiting to be read. Do not send read_conversation again until they name one.)".into()
                        } else {
                            format!("(No conversation matches \"{q}\". Say so plainly; do not guess.)")
                        }),
                    });
                }
                let titles = titles_of(&wanted).await?;
                let title = |id: &i64| titles.get(id).cloned().unwrap_or_else(|| "?".into());
                let mut body: Vec<String> = Vec::new();
                // Enough of each conversation to answer from, but a
                // transcript is not a prompt: a pile of them would crowd out
                // the person's actual question.
                let mut left: usize = 16_000;
                for id in &wanted {
                    let turns = session_turns(*id).await.unwrap_or_default();
                    if turns.is_empty() {
                        body.push(format!(
                            "## {id}: {}\n(nothing on record — it may have been deleted)",
                            title(id)
                        ));
                        continue;
                    }
                    let whole = turns
                        .iter()
                        .map(|t| {
                            format!("{}: {}", if t.role == "assistant" { "Assistant" } else { "You" }, t.text)
                        })
                        .collect::<Vec<_>>()
                        .join("\n\n");
                    let length = whole.chars().count();
                    let cut = if length > left {
                        format!("{}\n\n…(the rest of this conversation is not shown)", clip(&whole, left))
                    } else {
                        whole
                    };
                    left -= length.min(left);
                    body.push(format!("## {id}: {}\n{cut}", title(id)));
                    if left == 0 {
                        break;
                    }
                }
                let s = if body.len() == 1 { "" } else { "s" };
                let for_q = if q.is_empty() { String::new() } else { format!(" for \"{q}\"") };
                Ok(Done {
                    note: format!("Read {} conversation{s}.", body.len()),
                    undo: Vec::new(),
                    follow_up: Some(format!(
                        "(The conversation{s} below, exactly as archived{for_q}. Answer from their own words, and quote them when it matters.)\n\n{}",
                        body.join("\n\n")
                    )),
                })
            }
            "forget" => {
                let mut all = memories();
                if let Some(i) = num(a, "index").and_then(|i| usize::try_from(i).ok()) {
                    if i < all.len() {
                        all.remove(i);
                        write_memories(&all);
                    }
                }
                done("Forgotten.")
            }
            "stop_bulk" => {
                STOP_REQUESTED.set(true);
                done("Stopping.")
            }
            "undo" => {
                let log = undo_log();
                let id = t("undo_id");
                let entry = log.iter().find(|u| u.id == id).ok_or("that is not in the undo log")?;
                if entry.undone {
                    return Err("already undone".into());
                }
                for step in &entry.undo {
                    perform(step.clone(), CardInput::default()).await?;
                }
                let label = entry.label.clone();
                write_undo(
                    log.into_iter()
                        .map(|mut u| {
                            if u.id == id {
                                u.undone = true;
                            }
                            u
                        })
                        .collect(),
                );
                done(format!("Undone: {label}."))
            }
            other => Err(format!("unknown action \"{other}\"")),
        }
    })
}

/// What running an action came to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ran {
    pub note: String,
    pub undo_id: Option<String>,
    pub follow_up: Option<String>,
}

/// Do it, and write down how to take it back.
pub async fn run_action(a: &HelperAction, input: CardInput) -> R<Ran> {
    let done = perform(a.clone(), input).await?;
    let undo_id = (!done.undo.is_empty()).then(|| record_undo(&describe_action(a), done.undo));
    Ok(Ran { note: done.note, undo_id, follow_up: done.follow_up })
}

/// Used by callers that only want to know which keys Bubik may set.
pub fn settable_keys() -> BTreeMap<&'static str, String> {
    settable().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fenced_action_becomes_a_card_and_leaves_the_prose() {
        let p = parse_reply("I can make it.\n\n```action\n{\"do\": \"create_folder\", \"name\": \"Work\"}\n```");
        assert_eq!(p.prose, "I can make it.");
        assert_eq!(p.actions.len(), 1);
        assert_eq!(act(&p.actions[0]), "create_folder");
        assert_eq!(describe_action(&p.actions[0]), "Create folder \"Work\"");
    }

    #[test]
    fn a_bare_json_line_is_taken_too() {
        let p = parse_reply("Here.\n{\"do\":\"open_tab\",\"tab\":\"map\"}");
        assert_eq!(p.prose, "Here.");
        assert_eq!(act(&p.actions[0]), "open_tab");
    }

    #[test]
    fn an_action_still_streaming_is_hidden() {
        let p = parse_reply("Sure.\n```action\n{\"do\": \"create_fol");
        assert_eq!(p.prose, "Sure.");
        assert!(p.actions.is_empty());
        let p = parse_reply("Sure.\n{\"do\": \"create_fol");
        assert_eq!(p.prose, "Sure.");
    }

    #[test]
    fn an_object_of_the_models_own_is_unwrapped() {
        let p = parse_reply("{\"mood\":\"curious\",\"text\":\"Tell me more.\\nGo on.\"}");
        assert_eq!(p.prose, "Tell me more.\nGo on.");
        assert_eq!(act(&p.actions[0]), "mood");
    }

    #[test]
    fn a_second_turn_of_his_own_is_cut_off() {
        assert_eq!(one_turn("Bubik: Done.\nYou: thanks\nBubik: Welcome."), "Done.");
        assert_eq!(one_turn("Just this."), "Just this.");
    }

    #[test]
    fn swearing_at_things_is_not_swearing_at_him() {
        assert!(sounds_hostile("you are useless"));
        assert!(!sounds_hostile(
            "I spent ten years doing the shit work for a company that never once noticed me at all"
        ));
    }

    #[test]
    fn whole_numbers_compare_as_javascript_prints_them() {
        assert_eq!(js_json(&json!(125.0)), "125");
        assert_eq!(js_json(&json!({ "a": [1.0, 0.5] })), "{\"a\":[1,0.5]}");
    }
}
