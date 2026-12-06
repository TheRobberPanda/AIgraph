//! Where the model comes from: on this computer, from a cloud provider's API,
//! or an agent's own CLI. Was `Models.tsx`.
//!
//! Flat, and named after the thing rather than the category. It was two levels
//! — Local, then "in the app" or "my own server" — which meant two clicks and a
//! taxonomy lesson to reach the four answers that actually exist.

use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet, VecDeque};
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use futures::future::LocalBoxFuture;
use leptos::ev;
use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use wasm_bindgen::JsValue;

use crate::components::agents::Agents;
use crate::components::kit::{Select, SelectOption};
use crate::components::route_picker::RoutePicker;
use crate::components::runtime::RuntimePanel;
use crate::format::model_name;
use crate::icons::{
    IconCheck, IconCloud, IconComputer, IconDownload, IconPlay, IconPlug, IconRemake, IconServer, IconStop,
};
use crate::local::{store, stored};
use crate::shared::chat::{detect_local, startup, Detected, ModelInfo};
use crate::shared::downloads::is_cancelled;
use crate::shared::ideas::stop_digest;
use crate::shared::settings::{
    active_models, choose_model, clear_anthropic_key, clear_openrouter_key, download_embedded_model,
    download_model_file, embedded_status, key_status, model_files, openrouter_catalog,
    search_models, set_anthropic_key, set_openrouter_key, start_embedded, stop_embedded, test_model,
    ActiveModels, Download, EmbeddedStatus, KeyStatus, ModelTest, OpenRouterModel, RemoteFile,
    RemoteModel, MODEL_DOWNLOAD,
};
use crate::tauri::{invoke, listen_scoped};

/// Where a model comes from. One tab each, because the setup is different.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The model the app runs itself.
    Local,
    /// LM Studio or Ollama, running on this computer.
    Server,
    Cloud,
    /// Agents' own CLIs: the MCP side, not the cloud one.
    Mcp,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Source::Local => "local",
            Source::Server => "server",
            Source::Cloud => "cloud",
            Source::Mcp => "mcp",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "local" => Some(Source::Local),
            "server" => Some(Source::Server),
            "cloud" => Some(Source::Cloud),
            "mcp" => Some(Source::Mcp),
            _ => None,
        }
    }
}

/// Whether using this sends transcripts off the machine.
fn is_remote(kind: &str) -> bool {
    matches!(kind, "anthropic" | "claudecli" | "codex" | "geminicli" | "openrouter")
}

fn is_agent(kind: &str) -> bool {
    matches!(kind, "claudecli" | "codex" | "geminicli")
}

/// Which side of the machine's edge a provider sits on.
pub fn side_of(kind: &str) -> Source {
    if is_agent(kind) {
        Source::Mcp
    } else if is_remote(kind) {
        Source::Cloud
    } else if matches!(kind, "lmstudio" | "ollama") {
        Source::Server
    } else {
        Source::Local
    }
}

const SOURCE_KEY: &str = "models.source";

/// The model last chosen on each side, so switching tabs switches back to it.
fn last_key(side: Source) -> String {
    format!("models.last.{}", side.name())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct LastModel {
    kind: String,
    host: String,
    model: String,
}

fn read_last(side: Source) -> Option<LastModel> {
    stored(&last_key(side)).and_then(|raw| serde_json::from_str(&raw).ok())
}

fn write_last(m: &LastModel) {
    if let Ok(raw) = serde_json::to_string(m) {
        store(&last_key(side_of(&m.kind)), &raw);
    }
}

/// Where OpenRouter lives, for a picker drawn before any key could name it.
const OPENROUTER_HOST: &str = "https://openrouter.ai/api/v1";

/// Tell the top bar which model was just picked, ahead of the backend.
pub const MODEL_PICKED: &str = "aigraph:model-picked";

#[derive(Clone, Debug, PartialEq)]
struct Picked {
    kind: String,
    label: String,
    model: String,
}

thread_local! {
    /// The last pick shown, so rapid tab clicks judge against it, not against a
    /// backend answer that has not come back yet. `None` until the first; the
    /// inner `None` is "no model".
    static SHOWN: RefCell<Option<Option<Picked>>> = const { RefCell::new(None) };
    /// With no model: which side is being waited on, for the top bar to say.
    static WAITING_SIDE: Cell<Option<Source>> = const { Cell::new(None) };
    /// Backend switches run one at a time, in click order.
    static QUEUE: RefCell<VecDeque<(Job, Box<dyn FnOnce()>)>> =
        const { RefCell::new(VecDeque::new()) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static PENDING: Cell<u32> = const { Cell::new(0) };
}

type Job = Box<dyn FnOnce() -> LocalBoxFuture<'static, ()>>;

fn picked_object(p: &Picked) -> JsValue {
    let obj = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&obj, &"kind".into(), &JsValue::from_str(&p.kind));
    let _ = js_sys::Reflect::set(&obj, &"label".into(), &JsValue::from_str(&p.label));
    let _ = js_sys::Reflect::set(&obj, &"model".into(), &JsValue::from_str(&p.model));
    obj.into()
}

fn announce(picked: Option<Picked>, waiting: Option<Source>, side: Option<Source>) {
    SHOWN.with(|s| *s.borrow_mut() = Some(picked.clone()));
    let waiting = if picked.is_some() {
        None
    } else {
        Some(waiting.or(side).unwrap_or(Source::Local))
    };
    WAITING_SIDE.with(|w| w.set(waiting));
    let detail = match (&picked, waiting) {
        (Some(p), _) => picked_object(p),
        (None, Some(w)) => {
            let obj = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&obj, &"waiting".into(), &JsValue::from_str(w.name()));
            obj.into()
        }
        (None, None) => JsValue::NULL,
    };
    let Ok(event) = web_sys::CustomEvent::new(MODEL_PICKED) else { return };
    // An own property shadows the read-only `detail` the constructor would
    // carry, which is all the top bar reads.
    let _ = js_sys::Reflect::set(event.as_ref(), &"detail".into(), &detail);
    let _ = window().dispatch_event(event.as_ref());
}

/// Whether a switch is still on its way back. While any are queued the top bar
/// trusts the clicks, not the events the earlier switches send back on the way.
pub fn picks_pending() -> bool {
    PENDING.with(Cell::get) > 0
}

/// Run one backend switch after another, in click order, so the last click
/// wins. `settled` runs once the queue has drained.
fn serial(work: impl FnOnce() -> LocalBoxFuture<'static, ()> + 'static, settled: impl FnOnce() + 'static) {
    PENDING.with(|p| p.set(p.get() + 1));
    QUEUE.with(|q| q.borrow_mut().push_back((Box::new(work), Box::new(settled))));
    if RUNNING.with(|r| r.replace(true)) {
        return;
    }
    leptos::task::spawn_local(async {
        loop {
            let Some((work, settled)) = QUEUE.with(|q| q.borrow_mut().pop_front()) else { break };
            work().await;
            let left = PENDING.with(|p| {
                let n = p.get().saturating_sub(1);
                p.set(n);
                n
            });
            if left == 0 {
                settled();
            }
        }
        RUNNING.with(|r| r.set(false));
    });
}

/// How long a test waits for an answer before giving up.
const TEST_TIMEOUT_MS: i32 = 5000;

/// The hover on a model that cannot answer without reasoning first.
const REASONING_ONLY_TIP: &str =
    "Reasoning-only: this model always thinks before it answers and cannot be told not to. \
     It is asked to think as little as it allows, but replies and reads are still slow — \
     often minutes each. Pick one without this mark if speed matters.";

/// Why the tick matters, said once where the tick is.
const STRUCTURED_TIP: &str =
    "Structured output: the model is handed the exact JSON shape a read needs and held to it. \
     Without it the ideas come back as prose the app has to dig out, and more reads fail.";

/// The hover on the second mark: no schema, so reads are more fragile.
const NO_JSON_TIP: &str =
    "No structured output: this model cannot be held to the JSON shape a read needs. \
     It is asked for JSON and usually gives it, but more reads fail or come back thin.";

const KEEPS_DATA_TIP: &str =
    "May keep your data: none of this model's providers promise zero data retention, \
     so what you send may be logged or used for training.";

/// Which cloud providers take a schema. OpenRouter says per model.
fn provider_structured(kind: &str) -> Option<bool> {
    match kind {
        "anthropic" => Some(true),
        "claudecli" | "codex" | "geminicli" => Some(false),
        _ => None,
    }
}

fn server_name(kind: &str) -> String {
    match kind {
        "lmstudio" => "LM Studio",
        "ollama" => "Ollama",
        "anthropic" => "Anthropic",
        "openrouter" => "OpenRouter",
        "claudecli" => "Claude CLI (subscription)",
        "codex" => "Codex CLI (subscription)",
        "geminicli" => "Gemini CLI",
        other => other,
    }
    .to_string()
}

/// What a provider offers that can hold a conversation.
fn chat_models(s: &Detected) -> Vec<ModelInfo> {
    s.models.iter().filter(|m| m.kind == "chat").cloned().collect()
}

fn gb(bytes: f64) -> String {
    if bytes >= 1e9 {
        format!("{:.1} GB", bytes / 1e9)
    } else {
        format!("{} MB", (bytes / 1e6).round())
    }
}

/// 32768 is "32k" to everyone who has typed it; 200000 is "200k".
fn window_label(tokens: f64) -> String {
    if tokens >= 1_000_000.0 {
        format!("{}M", (tokens / 10_000.0).round() / 100.0)
    } else {
        let unit = if (tokens as i64) % 1024 == 0 { 1024.0 } else { 1000.0 };
        format!("{}k", (tokens / unit).round())
    }
}

/// 12834876 is "12.8M"; 1016 is "1k".
fn count_label(n: f64) -> String {
    if n >= 1e6 {
        format!("{:.1}M", n / 1e6)
    } else if n >= 1e3 {
        format!("{}k", (n / 1e3).round())
    } else {
        format!("{}", n as i64)
    }
}

/// How long ago, in the one unit that matters at that distance.
fn ago_label(iso: Option<&str>) -> String {
    let Some(then) = iso.and_then(crate::format::parse_ms) else { return String::new() };
    let days = (js_sys::Date::now() - then) / 864e5;
    if days < 1.0 {
        "today".to_string()
    } else if days < 30.0 {
        format!("{}d", days.round())
    } else if days < 365.0 {
        format!("{}mo", (days / 30.0).round())
    } else {
        format!("{:.1}y", days / 365.0)
    }
}

/// What a GGUF file name gives away: its size class and quantisation.
fn file_facts(name: &str) -> (Option<String>, Option<String>) {
    (params_of(name), quant_of(name))
}

/// Written by hand rather than by regex: a lookahead is what keeps "4bit" from
/// reading as a four-billion model, and the file names arrive a hundred at a
/// time.
fn params_of(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    for i in (1..bytes.len()).rev() {
        if bytes[i] != b'b' && bytes[i] != b'B' {
            continue;
        }
        let mut start = i;
        while start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.') {
            start -= 1;
        }
        if start == i {
            continue;
        }
        let before_ok = start == 0 || matches!(bytes[start - 1], b'-' | b'_' | b'.');
        let after_ok = i + 1 == bytes.len() || matches!(bytes[i + 1], b'-' | b'_' | b'.');
        if before_ok && after_ok {
            return Some(name[start..=i].to_uppercase());
        }
    }
    None
}

fn quant_of(name: &str) -> Option<String> {
    let bytes = name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let at_boundary = i == 0 || matches!(bytes[i - 1], b'-' | b'_' | b'.');
        if !at_boundary {
            i += 1;
            continue;
        }
        let mut end = i;
        while end < bytes.len()
            && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
        {
            end += 1;
        }
        let after_ok = end == bytes.len() || matches!(bytes[end], b'-' | b'_' | b'.');
        if after_ok {
            let token = &name[i..end];
            if is_quant(token) {
                return Some(token.to_uppercase());
            }
        }
        i = end.max(i + 1);
    }
    None
}

fn is_quant(token: &str) -> bool {
    let up = token.to_uppercase();
    if matches!(up.as_str(), "BF16" | "F16" | "F32") {
        return true;
    }
    let rest = up.strip_prefix('I').unwrap_or(&up);
    let Some(rest) = rest.strip_prefix('Q') else { return false };
    let mut chars = rest.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_digit() || c == '_' || c.is_ascii_uppercase())
}

/// A repository's size in billions: the GGUF header's count, else its name.
fn billions_of(m: &RemoteModel) -> Option<f64> {
    if let Some(params) = m.params {
        return Some(params / 1e9);
    }
    file_facts(&m.id).0.and_then(|p| p.trim_end_matches('B').parse::<f64>().ok())
}

fn billions_label(b: Option<f64>) -> String {
    let Some(b) = b else { return String::new() };
    if b >= 10.0 {
        format!("{}B", b.round())
    } else {
        format!("{:.1}B", b).replace(".0B", "B")
    }
}

/// The stem of a split file: "…-00001-of-00003.gguf" → "…".
fn split_stem(path: &str) -> Option<&str> {
    let stem = path.strip_suffix(".gguf").or_else(|| path.strip_suffix(".GGUF"))?;
    let (before, of) = stem.rsplit_once("-of-")?;
    let five = |s: &str| s.len() == 5 && s.bytes().all(|b| b.is_ascii_digit());
    if !five(of) {
        return None;
    }
    let (base, part) = before.rsplit_once('-')?;
    five(part).then_some(base)
}

/// The real bytes of a repository's Q4_K_M (else its smallest) quantisation,
/// with the parts of a split file added up.
fn weight_of(files: &[RemoteFile]) -> Option<(f64, Option<String>)> {
    let whole: Vec<&RemoteFile> = files.iter().filter(|f| f.size > 0.0).collect();
    let pick = whole
        .iter()
        .find(|f| file_facts(&f.path).1.as_deref() == Some("Q4_K_M"))
        .copied()
        .or_else(|| whole.first().copied())?;
    let bytes = match split_stem(&pick.path) {
        None => pick.size,
        Some(stem) => whole
            .iter()
            .filter(|f| f.path.starts_with(stem) && f.path.len() > stem.len() && f.path.as_bytes()[stem.len()] == b'-')
            .map(|f| f.size)
            .sum(),
    };
    Some((bytes, file_facts(&pick.path).1))
}

fn price_label(n: f64) -> String {
    if n == 0.0 {
        "free".to_string()
    } else if n < 1.0 {
        format!("${n:.2}/M")
    } else if n < 10.0 {
        format!("${n:.2}/M")
    } else {
        format!("${n:.0}/M")
    }
}

// ── the pieces every picker shares ──────────────────────────────────────────

/// How many rows the list left out, said under it.
fn priced_title(rows: usize, shown: usize) -> String {
    format!("{} more — narrow it with the filters above.", rows - shown)
}

/// The facts column shared by every local row.
#[component]
fn LocalFacts(
    #[prop(optional, into)] params: String,
    #[prop(optional, into)] quant: String,
    #[prop(default = 0.0)] size: f64,
    #[prop(default = 0.0)] context: f64,
    #[prop(optional, into)] extra: String,
) -> impl IntoView {
    view! {
        <span class="model-facts">
            {(!extra.is_empty()).then(|| view! { <span class="model-kind">{extra.clone()}</span> })}
            <span class="model-params" data-tip="Parameters">{params}</span>
            <span class="model-quant" data-tip="Quantisation — lower bits, smaller and rougher">
                {quant}
            </span>
            <span class="model-size" data-tip="On disk">
                {if size > 0.0 { gb(size) } else { String::new() }}
            </span>
            <span class="model-window" data-tip="Longest context it supports">
                {if context > 0.0 { window_label(context) } else { String::new() }}
            </span>
            // llama.cpp, LM Studio and Ollama all hold a reply to a schema.
            {structured_mark(Some(true))}
        </span>
    }
}

/// Whether a model can be held to a JSON schema. A tick where it can, a quiet
/// dash where it cannot, nothing where nobody said.
fn structured_mark(on: Option<bool>) -> AnyView {
    match on {
        None => view! { <span class="model-json"></span> }.into_any(),
        Some(true) => {
            view! {
                <span class="model-json yes" data-tip=STRUCTURED_TIP>
                    <IconCheck />
                </span>
            }
                .into_any()
        }
        Some(false) => {
            view! {
                <span
                    class="model-json no"
                    data-tip="No structured output — reads rely on the model writing JSON unprompted."
                >
                    "–"
                </span>
            }
                .into_any()
        }
    }
}

/// Column names over a facts column, so the numbers say what they are.
#[component]
fn FactsHead(cols: &'static [&'static str]) -> impl IntoView {
    view! {
        <div class="model-facts-head" aria-hidden="true">
            <span class="model-name"></span>
            <span class="model-facts">
                {cols
                    .iter()
                    .map(|c| {
                        let label = match *c {
                            "json" => "JSON",
                            "window" => "ctx",
                            "dl" => "downloads",
                            other => other,
                        };
                        view! { <span class=format!("model-{c}")>{label}</span> }
                    })
                    .collect_view()}
            </span>
        </div>
    }
}

/// The picker's shared state, handed to the pieces that draw rows so each can
/// offer, test and mark a model without a dozen props apiece.
#[derive(Clone, Copy)]
struct Picker {
    active: RwSignal<Option<ActiveModels>>,
    busy: RwSignal<Option<String>>,
    /// Which model is being asked, so its own button can say so.
    testing: RwSignal<Option<String>>,
    tested: RwSignal<HashMap<String, ModelTest>>,
    /// Which test is current: one given up on must not report in later.
    test_seq: RwSignal<u32>,
    error: RwSignal<Option<String>>,
    /// Choose this model for every role.
    on_pick: Callback<(Detected, ModelInfo)>,
}

/// Ask the chosen model, through its own provider, for one word.
///
/// Given up on after five seconds, so a model that hangs does not hold the
/// button hostage — it can be asked again straight away.
fn run_test(picker: Picker, kind: String, host: String, model: String) {
    if model.is_empty() {
        return;
    }
    let key = format!("{kind}/{model}");
    let seq = picker.test_seq.get_untracked() + 1;
    picker.test_seq.set(seq);
    picker.testing.set(Some(key.clone()));
    picker.error.set(None);
    leptos::task::spawn_local(async move {
        let late = ModelTest {
            ok: false,
            ms: 0.0,
            reply: String::new(),
            error: Some("no answer within 5s — try again".into()),
        };
        let answered = crate::local::within(
            test_model(&kind, &host, &model),
            TEST_TIMEOUT_MS,
            Ok::<ModelTest, String>(late),
        )
        .await
        .unwrap_or_else(|e| ModelTest { ok: false, ms: 0.0, reply: String::new(), error: Some(e) });
        if picker.test_seq.try_get_untracked() != Some(seq) {
            return;
        }
        let _ = picker.tested.try_update(|all| {
            all.insert(key, answered);
        });
        let _ = picker.testing.try_set(None);
    });
}

/// The one control that answers "does this actually work".
#[component]
fn TestRow(kind: String, host: String, model: String, picker: Picker) -> impl IntoView {
    let key = StoredValue::new(format!("{kind}/{model}"));
    let kind_sv = StoredValue::new(kind);
    let host_sv = StoredValue::new(host);
    let model_sv = StoredValue::new(model);
    let running = Signal::derive(move || picker.testing.get() == Some(key.get_value()));
    let result = Memo::new(move |_| {
        let key = key.get_value();
        picker.tested.with(|all| all.get(&key).cloned())
    });
    view! {
        <div class="model-test">
            <button
                class="btn subtle"
                disabled=move || picker.testing.get().is_some()
                data-tip="One tiny request to this model, through this provider"
                on:click=move |_| {
                    run_test(
                        picker,
                        kind_sv.get_value(),
                        host_sv.get_value(),
                        model_sv.get_value(),
                    )
                }
            >
                {move || {
                    if running.get() {
                        view! { <span class="spinner" aria-hidden="true"></span> }.into_any()
                    } else {
                        view! { "Test it" }.into_any()
                    }
                }}
            </button>
            {move || result.get().map(|t| answered(t))}
        </div>
    }
}

/// What one test came to, said under its button.
fn answered(t: ModelTest) -> AnyView {
    if t.ok {
        let reply = t.reply.clone();
        let said = (!reply.is_empty() && reply.to_lowercase() != "ok").then(|| reply);
        view! {
            <span class="model-test-out ok">
                <IconCheck />
                "Answers — " {format!("{:.1}s", t.ms / 1000.0)}
                {said.map(|r| view! { <span class="muted">" · said “" {r} "”"</span> })}
            </span>
        }
        .into_any()
    } else {
        view! {
            <span class="model-test-out failed">
                "Will not answer · " {t.error.unwrap_or_default()}
            </span>
        }
        .into_any()
    }
}

// ── OpenRouter's catalogue list ─────────────────────────────────────────────

/// One row of OpenRouter's list: the catalogue's full entry when it could be
/// read, or only an id from the provider probe.
#[derive(Clone, Debug, PartialEq)]
struct RouterRow {
    id: String,
    catalog: Option<OpenRouterModel>,
}

impl RouterRow {
    fn name(&self) -> String {
        self.catalog.as_ref().map_or_else(String::new, |c| c.name.clone())
    }

    fn prompt_price(&self) -> Option<f64> {
        self.catalog.as_ref().map(|c| c.prompt_price)
    }

    fn completion_price(&self) -> Option<f64> {
        self.catalog.as_ref().map(|c| c.completion_price)
    }

    fn context(&self) -> Option<f64> {
        self.catalog.as_ref().map(|c| c.context)
    }

    fn structured(&self) -> bool {
        self.catalog.as_ref().is_some_and(|c| c.structured)
    }

    fn is_free(&self) -> bool {
        self.catalog
            .as_ref()
            .is_some_and(|c| c.prompt_price == 0.0 && c.completion_price == 0.0)
    }
}

#[component]
fn RouterRowView(
    row: RouterRow,
    /// The provider's kind and host, for the request a click sends.
    kind: String,
    host: String,
    picker: Picker,
) -> impl IntoView {
    let id = StoredValue::new(row.id.clone());
    let kind_sv = StoredValue::new(kind);
    let host_sv = StoredValue::new(host);
    let chosen = Signal::derive(move || {
        let id = id.get_value();
        picker.active.with(|a| {
            a.as_ref()
                .and_then(|a| a.chat.as_ref())
                .is_some_and(|c| c.kind == "openrouter" && c.model == id)
        })
    });
    let slow = row.catalog.as_ref().is_some_and(|c| c.reasoning_mandatory);
    let keeps = row.catalog.as_ref().is_some_and(|c| c.keeps_data);
    let no_json = row.catalog.as_ref().is_some_and(|c| !c.structured);
    let structured = row.catalog.as_ref().map(|c| c.structured);
    let price = row.prompt_price().zip(row.completion_price());
    let price_tip = price
        .map(|(p, c)| format!("${p:.2} per million in · ${c:.2} per million out"));
    let price_text = price.map(|(p, _)| price_label(p));
    let window = row.context();
    view! {
        <li>
            <button
                class=move || if chosen.get() { "model chosen" } else { "model" }
                disabled=move || picker.busy.get().is_some()
                on:click=move |_| {
                    picker
                        .on_pick
                        .run((
                            Detected {
                                kind: kind_sv.get_value(),
                                host: host_sv.get_value(),
                                models: Vec::new(),
                            },
                            ModelInfo {
                                id: id.get_value(),
                                loaded: None,
                                kind: "chat".to_string(),
                                details: None,
                            },
                        ))
                }
            >
                <span class="model-name">{id.get_value()}</span>
                <span class="model-facts">
                    {slow
                        .then(|| {
                            view! {
                                <span class="model-slow" data-tip=REASONING_ONLY_TIP>
                                    "!"
                                </span>
                            }
                        })}
                    {keeps
                        .then(|| {
                            view! {
                                <span class="model-keeps" data-tip=KEEPS_DATA_TIP>
                                    "!"
                                </span>
                            }
                        })}
                    {no_json
                        .then(|| {
                            view! {
                                <span class="model-nojson" data-tip=NO_JSON_TIP>
                                    "!"
                                </span>
                            }
                        })}
                    {price_tip
                        .map(|tip| view! { <span class="model-price" data-tip=tip>{price_text}</span> })}
                    {window
                        .map(|tokens| {
                            view! {
                                <span class="model-window">
                                    {if tokens > 0.0 { window_label(tokens) } else { String::new() }}
                                </span>
                            }
                        })}
                    {structured_mark(structured)}
                    {move || chosen.get().then(|| view! { <span class="tag ready">"in use"</span> })}
                </span>
            </button>
        </li>
    }
}

/// The picker is offered whether or not the probe listed the provider: its
/// listing is public, so the catalogue can fill the whole list. Gating it on
/// one short probe answer dropped the catalogue fetch from a timeout, and the
/// filters then had nothing to filter.
#[component]
fn RouterSection(
    server: Detected,
    cloud_query: RwSignal<String>,
    router_provider: RwSignal<String>,
    router_sort: RwSignal<String>,
    router_free: RwSignal<bool>,
    router_max_price: RwSignal<Option<f64>>,
    router_min_context: RwSignal<Option<f64>>,
    router_structured: RwSignal<bool>,
    catalog: RwSignal<Option<Vec<OpenRouterModel>>>,
    catalog_busy: RwSignal<bool>,
    picker: Picker,
) -> impl IntoView {
    let kind = server.kind.clone();
    let host = server.host.clone();
    let ids: Vec<String> = {
        let mut ids: Vec<String> = Vec::new();
        for m in chat_models(&server) {
            if !ids.contains(&m.id) {
                ids.push(m.id);
            }
        }
        ids
    };

    let all: Memo<Vec<RouterRow>> = Memo::new(move |_| match catalog.get().filter(|c| !c.is_empty()) {
        Some(list) => list
            .into_iter()
            .map(|m| RouterRow { id: m.id.clone(), catalog: Some(m) })
            .collect::<Vec<_>>(),
        None => ids
            .iter()
            .map(|id| RouterRow { id: id.clone(), catalog: None })
            .collect::<Vec<_>>(),
    });

    let pinned = Memo::new(move |_| {
        let chosen = picker.active.with(|a| a.as_ref().and_then(|a| a.chat.clone()))?;
        if chosen.kind != "openrouter" {
            return None;
        }
        let found = all.with(|all| all.iter().find(|m| m.id == chosen.model).cloned());
        Some(found.unwrap_or(RouterRow { id: chosen.model, catalog: None }))
    });

    let rows = Memo::new(move |_| {
        let q = cloud_query.get().trim().to_lowercase();
        let provider = router_provider.get();
        let free = router_free.get();
        let max_price = router_max_price.get();
        let min_context = router_min_context.get();
        let structured = router_structured.get();
        let sort = router_sort.get();
        let pinned_id = pinned.get().map(|p| p.id);
        let mut rows: Vec<RouterRow> = all
            .with(|all| all.clone())
            .into_iter()
            .filter(|m| {
                if !q.is_empty()
                    && !m.id.to_lowercase().contains(&q)
                    && !m.name().to_lowercase().contains(&q)
                {
                    return false;
                }
                if provider != "all" && m.id.split('/').next() != Some(provider.as_str()) {
                    return false;
                }
                if free && !m.is_free() {
                    return false;
                }
                if let Some(max) = max_price {
                    if m.prompt_price().map_or(true, |p| p > max) {
                        return false;
                    }
                }
                if let Some(min) = min_context {
                    if m.context().map_or(true, |c| c < min) {
                        return false;
                    }
                }
                if structured && !m.structured() {
                    return false;
                }
                Some(&m.id) != pinned_id.as_ref()
            })
            .collect();
        rows.sort_by(|a, b| match sort.as_str() {
            "price" => a
                .prompt_price()
                .unwrap_or(f64::MAX)
                .partial_cmp(&b.prompt_price().unwrap_or(f64::MAX))
                .unwrap_or(Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id)),
            "context" => b
                .context()
                .unwrap_or(0.0)
                .partial_cmp(&a.context().unwrap_or(0.0))
                .unwrap_or(Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id)),
            "name" => a.id.cmp(&b.id),
            _ => {
                let created = |r: &RouterRow| r.catalog.as_ref().map_or(0.0, |c| c.created);
                created(b)
                    .partial_cmp(&created(a))
                    .unwrap_or(Ordering::Equal)
                    .then_with(|| a.id.cmp(&b.id))
            }
        });
        rows
    });

    let shown = Memo::new(move |_| rows.with(|rows| rows.iter().take(60).cloned().collect::<Vec<_>>()));
    let prefixes = Memo::new(move |_| {
        let Some(list) = catalog.get() else { return Vec::new() };
        let mut prefixes: Vec<String> =
            list.into_iter().map(|m| m.id.split('/').next().unwrap_or_default().to_string()).collect();
        prefixes.sort();
        prefixes.dedup();
        prefixes
    });
    let host_sv = StoredValue::new(host);

    view! {
        <section class="model-role cloud">
            <div class="cloud-head">
                <h3 class="section">{server_name(&kind)}</h3>
                {move || {
                    pinned
                        .get()
                        .is_none()
                        .then(|| view! { <p class="current">"Nothing chosen yet"</p> })
                }}
            </div>
            {move || {
                pinned
                    .get()
                    .map(|row| {
                        let id = row.id.clone();
                        view! {
                            <div class="model-pinned">
                                <ul class="model-list compact">
                                    <RouterRowView
                                        row=row
                                        kind="openrouter".to_string()
                                        host=host_sv.get_value()
                                        picker=picker
                                    />
                                </ul>
                                <div class="model-pinned-actions">
                                    <TestRow
                                        kind="openrouter".to_string()
                                        host=host_sv.get_value()
                                        model=id.clone()
                                        picker=picker
                                    />
                                    <RoutePicker model=id />
                                </div>
                            </div>
                        }
                    })
            }}
            <input
                class="field filter-input router-search"
                placeholder="Filter models — claude, gpt, llama…"
                prop:value=move || cloud_query.get()
                on:input=move |e| cloud_query.set(event_target_value(&e))
            />
            <div class="router-filters">
                <Select
                    value=router_provider
                    label="Provider"
                    tip="Which of OpenRouter's providers to list"
                    options=Signal::derive(move || {
                        let mut options = vec![SelectOption::new("all", "All providers")];
                        options.extend(prefixes.get().into_iter().map(|p| SelectOption::new(p.clone(), p)));
                        options
                    })
                    on_change=Callback::new(move |v| router_provider.set(v))
                />
                <Select
                    value=router_sort
                    label="Sort"
                    options=Signal::derive(|| {
                        vec![
                            SelectOption::new("newest", "Newest first"),
                            SelectOption::new("price", "Cheapest first"),
                            SelectOption::new("context", "Biggest window"),
                            SelectOption::new("name", "Name A–Z"),
                        ]
                    })
                    on_change=Callback::new(move |v| router_sort.set(v))
                />
                <Select
                    value=Signal::derive(move || {
                        router_max_price.get().map(|p| format!("{p}")).unwrap_or_default()
                    })
                    label="Highest price"
                    tip="Keep only models up to this price per million prompt tokens"
                    options=Signal::derive(|| {
                        vec![
                            SelectOption::new("", "Any price"),
                            SelectOption::new("0.25", "≤ $0.25/M"),
                            SelectOption::new("1", "≤ $1/M"),
                            SelectOption::new("3", "≤ $3/M"),
                            SelectOption::new("10", "≤ $10/M"),
                        ]
                    })
                    on_change=Callback::new(move |v: String| {
                        router_max_price.set(if v.is_empty() { None } else { v.parse::<f64>().ok() })
                    })
                />
                <Select
                    value=Signal::derive(move || {
                        router_min_context.get().map(|c| format!("{c}")).unwrap_or_default()
                    })
                    label="Smallest window"
                    tip="Keep only models that can hold this much"
                    options=Signal::derive(|| {
                        vec![
                            SelectOption::new("", "Any window"),
                            SelectOption::new("32768", "≥ 32k"),
                            SelectOption::new("131072", "≥ 128k"),
                            SelectOption::new("1000000", "≥ 1M"),
                        ]
                    })
                    on_change=Callback::new(move |v: String| {
                        router_min_context.set(if v.is_empty() { None } else { v.parse::<f64>().ok() })
                    })
                />
                <button
                    style="margin-left: auto"
                    class=move || if router_free.get() { "btn on" } else { "btn" }
                    data-tip="Only models that cost nothing per token"
                    on:click=move |_| router_free.update(|v| *v = !*v)
                >
                    "Free"
                </button>
                <button
                    class=move || if router_structured.get() { "btn on" } else { "btn" }
                    data-tip=STRUCTURED_TIP
                    on:click=move |_| router_structured.update(|v| *v = !*v)
                >
                    <IconCheck />
                    " Structured"
                </button>
            </div>
            {move || {
                catalog
                    .with(|c| c.as_ref().is_some_and(|c| !c.is_empty()))
                    .then(|| view! { <FactsHead cols=&["price", "window", "json"] /> })
            }}
            <ul class="model-list compact">
                // Keyed by what the row shows, not only by its id: the list opens on
                // bare ids and turns into the catalogue when that arrives.
                <For each=move || shown.get() key=|row| (row.id.clone(), row.catalog.is_some()) let:row>
                    <RouterRowView
                        row=row
                        kind="openrouter".to_string()
                        host=host_sv.get_value()
                        picker=picker
                    />
                </For>
            </ul>
            // Empty is two different things, and saying which is the only way
            // to tell a filter from a fetch that never arrived.
            {move || {
                (shown.with(Vec::is_empty) && !catalog_busy.get())
                    .then(|| {
                        let read = catalog.with(|c| c.as_ref().map_or(0, Vec::len));
                        if read > 0 {
                            view! {
                                <p class="empty">
                                    <strong>"Nothing matches these filters."</strong>
                                    <span class="empty-hint">
                                        "The catalogue holds " {read}
                                        " models — Free, Structured, price and window each narrow it."
                                    </span>
                                </p>
                            }
                                .into_any()
                        } else {
                            view! {
                                <p class="empty">
                                    <strong>"OpenRouter's catalogue could not be read."</strong>
                                    <span class="empty-hint">
                                        "Its listing is public and needs no key — reopen this tab to try again."
                                    </span>
                                </p>
                            }
                                .into_any()
                        }
                    })
            }}
            {move || {
                let total = rows.with(Vec::len);
                let showing = shown.with(Vec::len);
                (total > showing).then(|| view! { <p class="blurb">{priced_title(total, showing)}</p> })
            }}
            {move || catalog_busy.get().then(|| view! { <p class="blurb">"Reading the catalogue…"</p> })}
        </section>
    }
}

// ── a cloud provider offering only its own list ─────────────────────────────

#[component]
fn CloudRow(kind: String, host: String, m: ModelInfo, picker: Picker) -> impl IntoView {
    let id = StoredValue::new(m.id.clone());
    let kind_sv = StoredValue::new(kind);
    let host_sv = StoredValue::new(host);
    let chosen = Signal::derive(move || {
        let id = id.get_value();
        picker.active.with(|a| {
            a.as_ref()
                .and_then(|a| a.chat.as_ref())
                .is_some_and(|c| c.kind == kind_sv.get_value() && c.model == id)
        })
    });
    let structured = provider_structured(&kind_sv.get_value());
    let no_json = structured == Some(false);
    view! {
        <li>
            <button
                class=move || if chosen.get() { "model chosen" } else { "model" }
                disabled=move || picker.busy.get().is_some()
                on:click=move |_| {
                    picker
                        .on_pick
                        .run((
                            Detected {
                                kind: kind_sv.get_value(),
                                host: host_sv.get_value(),
                                models: Vec::new(),
                            },
                            ModelInfo {
                                id: id.get_value(),
                                loaded: None,
                                kind: "chat".to_string(),
                                details: None,
                            },
                        ))
                }
            >
                <span class="model-name">{id.get_value()}</span>
                <span class="model-facts">
                    {no_json
                        .then(|| {
                            view! {
                                <span class="model-nojson" data-tip=NO_JSON_TIP>
                                    "!"
                                </span>
                            }
                        })}
                    {structured_mark(structured)}
                    {move || chosen.get().then(|| view! { <span class="tag ready">"in use"</span> })}
                </span>
            </button>
        </li>
    }
}

/// Any other cloud provider: the plain list, which is all its API offers.
#[component]
fn CloudSection(server: Detected, cloud_query: RwSignal<String>, picker: Picker) -> impl IntoView {
    let kind = StoredValue::new(server.kind.clone());
    let host = StoredValue::new(server.host.clone());
    let all = Memo::new(move |_| {
        let mut list = chat_models(&server);
        let mut seen = HashSet::new();
        list.retain(|m| seen.insert(m.id.clone()));
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list
    });
    let pinned = Memo::new(move |_| {
        let chosen = picker.active.with(|a| a.as_ref().and_then(|a| a.chat.clone()))?;
        if chosen.kind != kind.get_value() {
            return None;
        }
        Some(
            all.with(|all| all.iter().find(|m| m.id == chosen.model).cloned())
                .unwrap_or(ModelInfo {
                    id: chosen.model,
                    loaded: None,
                    kind: "chat".to_string(),
                    details: None,
                }),
        )
    });
    let rows = Memo::new(move |_| {
        let q = cloud_query.get().trim().to_lowercase();
        let pinned_id = pinned.get().map(|p| p.id);
        all.with(|all| {
            all.iter()
                .filter(|m| q.is_empty() || m.id.to_lowercase().contains(&q))
                .filter(|m| Some(&m.id) != pinned_id.as_ref())
                .take(40)
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let leaves = kind.get_value() != "anthropic";
    view! {
        <section class="model-role cloud">
            <div class="cloud-head">
                <h3 class="section">
                    {server_name(&kind.get_value())}
                    {leaves.then(|| view! { <span class="tag remote">"leaves this machine"</span> })}
                </h3>
                {move || {
                    pinned
                        .get()
                        .is_none()
                        .then(|| view! { <p class="current">"Nothing chosen yet"</p> })
                }}
            </div>
            {move || {
                pinned
                    .get()
                    .map(|m| {
                        let id = m.id.clone();
                        view! {
                            <div class="model-pinned">
                                <ul class="model-list compact">
                                    <CloudRow
                                        kind=kind.get_value()
                                        host=host.get_value()
                                        m=m
                                        picker=picker
                                    />
                                </ul>
                                <div class="model-pinned-actions">
                                    <TestRow
                                        kind=kind.get_value()
                                        host=host.get_value()
                                        model=id
                                        picker=picker
                                    />
                                </div>
                            </div>
                        }
                    })
            }}
            <input
                class="field filter-input router-search"
                placeholder="Filter models"
                prop:value=move || cloud_query.get()
                on:input=move |e| cloud_query.set(event_target_value(&e))
            />
            <ul class="model-list compact">
                <For each=move || rows.get() key=|m| (m.id.clone(), m.loaded) let:m>
                    <CloudRow kind=kind.get_value() host=host.get_value() m=m picker=picker />
                </For>
            </ul>
            {move || {
                let total = all.with(Vec::len);
                let showing = rows.with(Vec::len);
                (total > showing)
                    .then(|| {
                        view! {
                            <p class="blurb">
                                {total - showing} " more — narrow the filter above."
                            </p>
                        }
                    })
            }}
        </section>
    }
}

// ── LM Studio and Ollama ───────────────────────────────────────────────────

/// LM Studio or Ollama, as one part of the Local tab. They run on this machine
/// like the bundled model, so they sit beside it rather than behind tabs of
/// their own.
#[component]
fn ServerSection(
    kind: &'static str,
    servers: RwSignal<Vec<Detected>>,
    show_all: RwSignal<bool>,
    picker: Picker,
    on_refresh: Callback<()>,
) -> impl IntoView {
    let here = Memo::new(move |_| {
        servers
            .get()
            .into_iter()
            .filter(|s| s.kind == kind)
            .collect::<Vec<_>>()
    });
    let loaded_count = Memo::new(move |_| {
        here.with(|all| {
            all.iter()
                .map(|s| chat_models(s).iter().filter(|m| m.loaded == Some(true)).count())
                .sum::<usize>()
        })
    });
    let usable = Memo::new(move |_| {
        here.with(|all| all.iter().filter(|s| !chat_models(s).is_empty()).cloned().collect::<Vec<_>>())
    });
    view! {
        <div class="local-server">
            <h3 class="section">{server_name(kind)}</h3>
            {move || {
                (loaded_count.get() > 0)
                    .then(|| {
                        view! {
                            <div class="row">
                                <button
                                    class=move || if show_all.get() { "btn on" } else { "btn" }
                                    on:click=move |_| show_all.update(|v| *v = !*v)
                                >
                                    {move || {
                                        if show_all.get() {
                                            "Showing every model"
                                        } else {
                                            "Show models that aren't loaded"
                                        }
                                    }}
                                </button>
                                <button class="btn" on:click=move |_| on_refresh.run(())>
                                    "Look again"
                                </button>
                            </div>
                        }
                    })
            }}

            <Show
                when=move || !usable.with(Vec::is_empty)
                fallback=move || {
                    view! {
                        <div class="model-server">
                            <p class="blurb">
                                "Not running. "
                                {if kind == "lmstudio" {
                                    view! { "Start it and load a model." }.into_any()
                                } else {
                                    view! { "Run " <code>"ollama serve"</code> " after pulling one." }.into_any()
                                }}
                                " This page finds it automatically."
                            </p>
                        </div>
                    }
                }
            >
                <section class="model-role">
                    {move || {
                        let chosen = picker.active.with(|a| a.as_ref().and_then(|a| a.chat.clone()));
                        let Some(chosen) = chosen.filter(|c| c.kind == kind) else { return ().into_any() };
                        let only = loaded_count.get() == 1;
                        let host = usable
                            .with(|all| all.iter().find(|s| s.kind == kind).map(|s| s.host.clone()))
                            .unwrap_or_default();
                        let label = chosen.label.clone();
                        let model = StoredValue::new(chosen.model);
                        view! {
                            <p class="current">
                                "Using " <b>{model.get_value()}</b> " on " {label}
                                {only.then(|| " — the only one loaded, so it was picked for you")}
                            </p>
                            // The same check the cloud pickers get: a list is what
                            // the server *has*, and only an answer says the model works.
                            <TestRow
                                kind=kind.to_string()
                                host=host
                                model=model.get_value()
                                picker=picker
                            />
                        }
                            .into_any()
                    }}

                    {move || {
                        usable
                            .get()
                            .into_iter()
                            .map(|s| view! { <ServerBlock server=s show_all=show_all picker=picker /> })
                            .collect_view()
                    }}
                </section>
            </Show>
        </div>
    }
}

/// One server's models, loaded first.
#[component]
fn ServerBlock(server: Detected, show_all: RwSignal<bool>, picker: Picker) -> impl IntoView {
    let kind = StoredValue::new(server.kind.clone());
    let host = StoredValue::new(server.host.clone());
    let rows = Memo::new(move |_| {
        let chat = chat_models(&server);
        let loaded: Vec<ModelInfo> =
            chat.iter().filter(|m| m.loaded == Some(true)).cloned().collect();
        let mut list = if show_all.get() || loaded.is_empty() { chat } else { loaded };
        // What is loaded comes first, and when only one thing is loaded
        // anywhere it has already been adopted — there is nothing to choose.
        list.sort_by(|a, b| {
            b.loaded
                .unwrap_or(true)
                .cmp(&a.loaded.unwrap_or(true))
                .then_with(|| a.id.cmp(&b.id))
        });
        list
    });
    view! {
        <div class="model-server">
            <FactsHead cols=&["params", "quant", "size", "window", "json"] />
            <ul class="model-list compact">
                <For each=move || rows.get() key=|m| (m.id.clone(), m.loaded) let:m>
                    {
                        let id = StoredValue::new(m.id.clone());
                        let chosen = Signal::derive(move || {
                            let id = id.get_value();
                            picker.active.with(|a| {
                                a.as_ref()
                                    .and_then(|a| a.chat.as_ref())
                                    .is_some_and(|c| c.model == id)
                            })
                        });
                        let details = m.details.clone();
                        let facts = file_facts(&m.id);
                        let params = details
                            .as_ref()
                            .and_then(|d| d.params.clone())
                            .or_else(|| facts.0.clone())
                            .unwrap_or_default();
                        let quant = details
                            .as_ref()
                            .and_then(|d| d.quant.clone())
                            .or_else(|| facts.1.clone())
                            .unwrap_or_default();
                        let vision = details.as_ref().is_some_and(|d| d.vision);
                        let size = details.as_ref().and_then(|d| d.size).unwrap_or(0.0);
                        let context = details.as_ref().and_then(|d| d.context).unwrap_or(0.0);
                        let extra = details
                            .as_ref()
                            .and_then(|d| d.family.clone().or_else(|| d.format.clone()))
                            .unwrap_or_default();
                        let shown_name = model_name(&m.id);
                        view! {
                            <li>
                                <button
                                    class=move || if chosen.get() { "model chosen" } else { "model" }
                                    disabled=move || picker.busy.get().is_some()
                                    on:click=move |_| {
                                        picker
                                            .on_pick
                                            .run((
                                                Detected {
                                                    kind: kind.get_value(),
                                                    host: host.get_value(),
                                                    models: Vec::new(),
                                                },
                                                m.clone(),
                                            ))
                                    }
                                >
                                    <span class="model-name">{shown_name}</span>
                                    {m.loaded
                                        .filter(|l| *l)
                                        .map(|_| view! { <span class="tag ready">"loaded"</span> })}
                                    {m.loaded
                                        .filter(|l| !*l)
                                        .map(|_| view! { <span class="tag">"needs loading"</span> })}
                                    {vision.then(|| view! { <span class="tag">"sees images"</span> })}
                                    {move || {
                                        chosen.get().then(|| view! { <span class="tag ready">"in use"</span> })
                                    }}
                                    <LocalFacts
                                        params=params
                                        quant=quant
                                        size=size
                                        context=context
                                        extra=extra
                                    />
                                </button>
                            </li>
                        }
                    }
                </For>
            </ul>
        </div>
    }
}

// ── browsing Hugging Face ──────────────────────────────────────────────────

/// Searched live rather than a list baked into the app: a hardcoded catalogue
/// is stale the week after it ships. The same shape as the cloud picker —
/// filter as you type, sort, narrow, and the facts that decide a pick in
/// columns.
#[component]
fn HfBrowser(
    query: RwSignal<String>,
    hf_sort: RwSignal<String>,
    hf_max_params: RwSignal<Option<f64>>,
    found: RwSignal<Option<Vec<RemoteModel>>>,
    searching: RwSignal<bool>,
    repo_weights: RwSignal<HashMap<String, Option<Vec<RemoteFile>>>>,
    open_repo: RwSignal<Option<String>>,
    repo_files: RwSignal<Option<Vec<RemoteFile>>>,
    on_open: Callback<String>,
    on_pull: Callback<(String, RemoteFile)>,
) -> impl IntoView {
    let rows = Memo::new(move |_| {
        let max = hf_max_params.get();
        found.with(|f| {
            f.clone()
                .unwrap_or_default()
                .into_iter()
                .filter(|m| max.map_or(true, |max| billions_of(m).is_some_and(|b| b <= max)))
                .collect::<Vec<_>>()
        })
    });
    view! {
        <div class="hf">
            <div class="router-filters">
                <input
                    class="field filter-input"
                    placeholder="Search GGUF models — qwen, gemma, phi…"
                    prop:value=move || query.get()
                    on:input=move |e| query.set(event_target_value(&e))
                />
                <Select
                    value=hf_sort
                    label="Sort"
                    options=Signal::derive(|| {
                        vec![
                            SelectOption::new("downloads", "Most downloaded"),
                            SelectOption::new("trending", "Trending"),
                            SelectOption::new("likes", "Most liked"),
                            SelectOption::new("updated", "Recently updated"),
                        ]
                    })
                    on_change=Callback::new(move |v| hf_sort.set(v))
                />
                <Select
                    value=Signal::derive(move || {
                        hf_max_params.get().map(|p| format!("{p}")).unwrap_or_default()
                    })
                    label="Largest model"
                    options=Signal::derive(|| {
                        vec![
                            SelectOption::new("", "Any size"),
                            SelectOption::new("4", "≤ 4B"),
                            SelectOption::new("9", "≤ 9B"),
                            SelectOption::new("14", "≤ 14B"),
                            SelectOption::new("32", "≤ 32B"),
                        ]
                    })
                    on_change=Callback::new(move |v: String| {
                        hf_max_params.set(if v.is_empty() { None } else { v.parse::<f64>().ok() })
                    })
                />
            </div>

            {move || {
                (found.with(Option::is_some) && rows.with(Vec::is_empty) && !searching.get())
                    .then(|| view! { <p class="blurb">"Nothing matched that."</p> })
            }}

            {move || {
                (!rows.with(Vec::is_empty))
                    .then(|| {
                        view! { <FactsHead cols=&["params", "size", "window", "dl", "likes", "updated"] /> }
                    })
            }}
            <ul class="model-list compact hf-list">
                <For each=move || rows.get() key=|m| m.id.clone() let:m>
                    {
                        let id = StoredValue::new(m.id.clone());
                        let size = Signal::derive(move || {
                            let id = id.get_value();
                            repo_weights.with(|all| match all.get(&id) {
                                None => "…".to_string(),
                                Some(None) => "—".to_string(),
                                Some(Some(files)) => weight_of(files)
                                    .map(|(bytes, _)| gb(bytes))
                                    .unwrap_or_else(|| "—".to_string()),
                            })
                        });
                        let open = Signal::derive(move || open_repo.get() == Some(id.get_value()));
                        let params = billions_label(billions_of(&m));
                        let downloads = count_label(m.downloads);
                        let likes = count_label(m.likes);
                        let updated = ago_label(m.last_modified.as_deref());
                        let window = m.context.map(window_label).unwrap_or_default();
                        let name = m.id.clone();
                        view! {
                            <li>
                                <button
                                    class=move || if open.get() { "model chosen" } else { "model" }
                                    on:click=move |_| on_open.run(name.clone())
                                >
                                    <span class="model-name">{id.get_value()}</span>
                                    <span class="model-facts">
                                        <span class="model-params">{params}</span>
                                        <span class="model-size">{move || size.get()}</span>
                                        <span class="model-window">{window}</span>
                                        <span class="model-dl">{downloads}</span>
                                        <span class="model-likes">{likes}</span>
                                        <span class="model-updated">{updated}</span>
                                    </span>
                                </button>

                                <Show when=move || open_repo.get() == Some(id.get_value())>
                                    <div class="hf-files">
                                        {move || match repo_files.get() {
                                            None => {
                                                view! { <p class="blurb">"Reading the files…"</p> }.into_any()
                                            }
                                            Some(files) if files.is_empty() => {
                                                view! { <p class="blurb">"No GGUF files in that one."</p> }
                                                    .into_any()
                                            }
                                            Some(files) => {
                                                files
                                                    .into_iter()
                                                    .map(|f| {
                                                        view! {
                                                            <HfFile repo=id.get_value() file=f on_pull=on_pull />
                                                        }
                                                    })
                                                    .collect_view()
                                                    .into_any()
                                            }
                                        }}
                                    </div>
                                </Show>
                            </li>
                        }
                    }
                </For>
            </ul>
        </div>
    }
}

/// One file in a repository, downloadable on its own.
#[component]
fn HfFile(repo: String, file: RemoteFile, on_pull: Callback<(String, RemoteFile)>) -> impl IntoView {
    let repo_sv = StoredValue::new(repo);
    let path = StoredValue::new(file.path.clone());
    let size = file.size;
    let bytes = if size > 0.0 { format!("{:.2} GB", size / 1e9) } else { "—".to_string() };
    let good = file_facts(&file.path).1.as_deref() == Some("Q4_K_M");
    view! {
        <button
            class="hf-file"
            on:click=move |_| {
                on_pull.run((
                    repo_sv.get_value(),
                    RemoteFile { path: path.get_value(), size },
                ))
            }
        >
            <span class="hf-quant">{path.get_value()}</span>
            {good.then(|| view! { <span class="tag ready">"good default"</span> })}
            <span class="row-meta">{bytes}</span>
        </button>
    }
}

// ── the page ───────────────────────────────────────────────────────────────

/// In the order the grid takes them: the two halves of the first row, then the
/// second row, MCP under the local one and the local server under the cloud one.
const SOURCES: [(Source, &str, &str); 4] = [
    (Source::Local, "Local", "Runs on this computer — the bundled model"),
    (Source::Cloud, "Cloud API", "Runs on a provider's servers, with an API key"),
    (Source::Mcp, "MCP (Claude, Codex, etc)", "Let agents read your ideas, add notes, or be the model"),
    (Source::Server, "Local server", "LM Studio or Ollama, running on this computer"),
];

/// The cloud provider a pasted key belongs to, from its prefix.
#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyProvider {
    Anthropic,
    OpenRouter,
}

impl KeyProvider {
    fn kind(self) -> &'static str {
        match self {
            KeyProvider::Anthropic => "anthropic",
            KeyProvider::OpenRouter => "openrouter",
        }
    }

    fn host(self) -> &'static str {
        match self {
            KeyProvider::Anthropic => "https://api.anthropic.com",
            KeyProvider::OpenRouter => OPENROUTER_HOST,
        }
    }

    fn label(self) -> &'static str {
        match self {
            KeyProvider::Anthropic => "Anthropic",
            KeyProvider::OpenRouter => "OpenRouter",
        }
    }

    fn blurb(self) -> &'static str {
        match self {
            KeyProvider::Anthropic => {
                "Anthropic key — checked against their API, then stored in the system keychain."
            }
            KeyProvider::OpenRouter => {
                "OpenRouter key — one key for Claude, GPT, Gemini, Llama and the rest. Checked, then stored in the system keychain."
            }
        }
    }
}

fn detected_provider(key: &str) -> Option<KeyProvider> {
    let k = key.trim();
    if k.starts_with("sk-ant-") {
        Some(KeyProvider::Anthropic)
    } else if k.starts_with("sk-or-") {
        Some(KeyProvider::OpenRouter)
    } else {
        None
    }
}

/// A fingerprint of what the local servers offer, so a look that finds nothing
/// new does not re-run the whole refresh.
fn servers_key(list: &[Detected]) -> String {
    let rows: Vec<(String, Vec<(String, Option<bool>)>)> = list
        .iter()
        .filter(|s| s.kind == "lmstudio" || s.kind == "ollama")
        .map(|s| (s.kind.clone(), s.models.iter().map(|m| (m.id.clone(), m.loaded)).collect()))
        .collect();
    serde_json::to_string(&rows).unwrap_or_default()
}

/// What the settings say, and what the machine answers, read again.
async fn read_all(
    servers: RwSignal<Vec<Detected>>,
    known: RwSignal<String>,
    looked: RwSignal<bool>,
    active: RwSignal<Option<ActiveModels>>,
    keys: RwSignal<Option<KeyStatus>>,
    embedded: RwSignal<Option<EmbeddedStatus>>,
    error: RwSignal<Option<String>>,
) {
    let outcome: Result<(), String> = async {
        // Sequential, not concurrent: startup() is what selects a model when
        // the choice is unambiguous, so asking what is active before it
        // finishes reports nothing chosen.
        let s = startup().await?;
        let found = s.servers;
        let _ = known.try_set(servers_key(&found));
        let _ = servers.try_set(found.clone());
        // Shown as soon as the servers are known; the rest fills in after.
        let _ = looked.try_set(true);
        let now = active_models().await?;
        // A model chosen before sides were remembered still counts as that
        // side's.
        if let Some(chosen) = &now.chat {
            let host = found
                .iter()
                .find(|x| x.kind == chosen.kind && x.models.iter().any(|m| m.id == chosen.model))
                .map(|x| x.host.clone());
            if let Some(host) = host {
                if read_last(side_of(&chosen.kind)).is_none() {
                    write_last(&LastModel {
                        kind: chosen.kind.clone(),
                        host,
                        model: chosen.model.clone(),
                    });
                }
            }
        }
        let _ = active.try_set(Some(now));
        let _ = keys.try_set(Some(key_status().await?));
        let _ = embedded.try_set(Some(embedded_status().await?));
        Ok(())
    }
    .await;
    if let Err(e) = outcome {
        let _ = error.try_set(Some(e));
    }
    let _ = looked.try_set(true);
}

/// Stop a running digest when the model is about to move to the other side.
/// Idempotent, and free when nothing is running.
async fn stop_if_crossing(active: RwSignal<Option<ActiveModels>>, kind: &str) -> Result<(), String> {
    let current = active
        .try_with_untracked(|a| a.as_ref().and_then(|a| a.extraction.clone().or_else(|| a.chat.clone())))
        .flatten();
    let Some(current) = current else { return Ok(()) };
    if is_remote(&current.kind) == is_remote(kind) {
        return Ok(());
    }
    stop_digest().await
}

#[component]
pub fn Models(#[prop(optional)] initial_source: Option<Source>) -> impl IntoView {
    let servers = RwSignal::new(Vec::<Detected>::new());
    // False until the first look has come back, so an empty list is not shown
    // as "nothing found" while it is still being asked for.
    let known = RwSignal::new(String::new());
    let looked = RwSignal::new(false);
    let active = RwSignal::new(None::<ActiveModels>);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(None::<String>);
    let keys = RwSignal::new(None::<KeyStatus>);
    let key_input = RwSignal::new(String::new());
    // Keep the key past this run. Off each time the app starts, by design.
    let remember_key = RwSignal::new(false);
    let key_busy = RwSignal::new(false);
    let source = RwSignal::new(match initial_source {
        Some(side) => {
            store(SOURCE_KEY, side.name());
            side
        }
        None => stored(SOURCE_KEY)
            .and_then(|name| Source::from_name(&name))
            .filter(|side| *side != Source::Local)
            .unwrap_or(Source::Local),
    });
    // Narrowing the cloud lists — OpenRouter alone exposes hundreds.
    let cloud_query = RwSignal::new(String::new());
    // The connection test: which model is being asked, and what it said.
    let testing = RwSignal::new(None::<String>);
    let tested = RwSignal::new(HashMap::<String, ModelTest>::new());
    // Which test is current: one given up on must not report in later.
    let test_seq = RwSignal::new(0u32);
    // OpenRouter's catalogue with prices and windows, when it answers.
    let catalog = RwSignal::new(None::<Vec<OpenRouterModel>>);
    let catalog_busy = RwSignal::new(false);
    let router_provider = RwSignal::new("all".to_string());
    let router_sort = RwSignal::new("newest".to_string());
    let router_free = RwSignal::new(false);
    let router_max_price = RwSignal::new(None::<f64>);
    let router_min_context = RwSignal::new(None::<f64>);
    // Only models that can be held to a schema — what reads work best with.
    let router_structured = RwSignal::new(false);
    let show_all = RwSignal::new(false);
    let embedded = RwSignal::new(None::<EmbeddedStatus>);
    let pulling = RwSignal::new(None::<(f64, f64)>);
    let starting = RwSignal::new(false);
    let browse = RwSignal::new(false);
    let query = RwSignal::new(String::new());
    let found = RwSignal::new(None::<Vec<RemoteModel>>);
    let searching = RwSignal::new(false);
    // How the Hugging Face results are ordered, and how big a model may be.
    let hf_sort = RwSignal::new("downloads".to_string());
    let hf_max_params = RwSignal::new(None::<f64>);
    // Only the newest search may land: typing fires one per pause.
    let search_seq = RwSignal::new(0u32);
    // A key is saved, but another one is being pasted anyway.
    let adding_key = RwSignal::new(false);
    let open_repo = RwSignal::new(None::<String>);
    let repo_files = RwSignal::new(None::<Vec<RemoteFile>>);
    // Each search result's file list, fetched in the background for its size.
    // Absent means not asked yet, `Some(None)` that the answer failed.
    let repo_weights = RwSignal::new(HashMap::<String, Option<Vec<RemoteFile>>>::new());
    let weight_asked = RwSignal::new(HashSet::<String>::new());
    let chosen_file = RwSignal::new(None::<String>);
    let detecting = RwSignal::new(false);

    let refresh = move || {
        leptos::task::spawn_local(read_all(servers, known, looked, active, keys, embedded, error));
    };
    let refresh_cb = Callback::new(move |()| refresh());

    // Read once on opening; a failure lands in the error line.
    refresh();

    let detect_now = move || {
        let _ = detecting.try_set(true);
        leptos::task::spawn_local(async move {
            if let Ok(list) = detect_local().await {
                if known.try_get_untracked().is_some_and(|was| servers_key(&list) != was) {
                    read_all(servers, known, looked, active, keys, embedded, error).await;
                }
            }
            let _ = detecting.try_set(false);
        });
    };
    // Autodetect: while the Local server tab is open, LM Studio and Ollama are asked
    // every few seconds whether they are there, so starting one — or loading a
    // model in it — shows up without pressing anything. Only a change runs the
    // full refresh, which is the part that may pick a model.
    let poll = StoredValue::new(None::<IntervalHandle>);
    Effect::new(move |_| {
        let local = source.get() == Source::Server;
        if let Some(handle) = poll.get_value() {
            handle.clear();
            poll.set_value(None);
        }
        if local {
            if let Ok(handle) =
                set_interval_with_handle(move || detect_now(), Duration::from_millis(4000))
            {
                poll.set_value(Some(handle));
            }
        }
    });
    crate::local::on_cleanup(move || {
        if let Some(handle) = poll.try_get_value().flatten() {
            handle.clear();
        }
    });
    listen_scoped::<Download>(MODEL_DOWNLOAD, move |x| {
        let _ = pulling.try_set(Some((x.received, x.total)));
    });

    // The name at the top changes on the click, not after the backend and a
    // stopped digest have been waited on.
    let announce_pick = move |s: &Detected, model: &str| {
        announce(
            Some(Picked { kind: s.kind.clone(), label: server_name(&s.kind), model: model.to_string() }),
            None,
            None,
        );
    };
    let settle = move || {
        leptos::task::spawn_local(async move {
            if let Ok(a) = active_models().await {
                let chosen = a.chat.clone();
                let _ = active.try_set(Some(a));
                let waiting = if chosen.is_none()
                    && WAITING_SIDE.with(|w| w.get()) == Some(Source::Mcp)
                {
                    Some(Source::Mcp)
                } else {
                    None
                };
                announce(
                    chosen.map(|c| Picked { kind: c.kind, label: c.label, model: c.model }),
                    waiting,
                    None,
                );
            }
        });
    };

    // Choose the model, for everything.
    //
    // There were two pickers: one for the conversation, one for reading it
    // back afterwards. They are still separate objects underneath —
    // extraction must never borrow the chat's context — but choosing them
    // apart was a question almost nobody wanted asked.
    let pick = move |s: Detected, m: ModelInfo| {
        error.set(None);
        announce_pick(&s, &m.id);
        let ready = s.clone();
        serial(
            move || {
                Box::pin(async move {
                    let _ = busy.try_set(Some(m.id.clone()));
                    let outcome: Result<(), String> = async {
                        // Crossing the machine's edge stops whatever is reading
                        // conversations right now. A digest that started on the
                        // cloud must not finish on the local model, or the other
                        // way round: the run would be half one model's reading
                        // and half another's.
                        stop_if_crossing(active, &ready.kind).await?;
                        choose_model("chat", &ready.kind, &ready.host, &m.id).await?;
                        choose_model("extraction", &ready.kind, &ready.host, &m.id).await?;
                        write_last(&LastModel {
                            kind: ready.kind.clone(),
                            host: ready.host.clone(),
                            model: m.id.clone(),
                        });
                        read_all(servers, known, looked, active, keys, embedded, error).await;
                        Ok(())
                    }
                    .await;
                    if let Err(e) = outcome {
                        let _ = error.try_set(Some(e));
                    }
                    let _ = busy.try_set(None);
                }) as LocalBoxFuture<'static, ()>
            },
            move || settle(),
        );
    };
    let picker = Picker {
        active,
        busy,
        testing,
        tested,
        test_seq,
        error,
        on_pick: Callback::new(move |(s, m): (Detected, ModelInfo)| pick(s, m)),
    };

    // A tab click is also a choice of provider: the side clicked gets back the
    // model last chosen there, if that side isn't already the one in use and
    // the model is still offered.
    let switch_to = move |side: Source| {
        let current: Option<Picked> = match SHOWN.with(|s| s.borrow().clone()) {
            Some(shown) => shown,
            None => active.with(|a| {
                a.as_ref().and_then(|a| a.chat.clone()).map(|c| Picked {
                    kind: c.kind,
                    label: c.label,
                    model: c.model,
                })
            }),
        };
        if let Some(c) = &current {
            if side_of(&c.kind) == side {
                return;
            }
        }
        let nothing_shown = SHOWN.with(|s| s.borrow().is_some());
        if current.is_none() && nothing_shown && WAITING_SIDE.with(|w| w.get()) == Some(side) {
            return;
        }
        // (One remembered under "local" may be a server's, from before the two
        // were told apart.)
        let last = read_last(side).filter(|l| side_of(&l.kind) == side);
        let server = last.as_ref().and_then(|l| {
            servers.with(|all| {
                all.iter().find(|x| x.kind == l.kind && x.host == l.host).cloned()
            })
        });
        let model = server.as_ref().and_then(|srv| {
            let wanted = last.as_ref()?.model.clone();
            chat_models(srv).into_iter().find(|x| x.id == wanted)
        });
        if let (Some(server), Some(model)) = (server, model) {
            pick(server, model);
            return;
        }
        // Nothing remembered for that side, or it is gone: take what that side
        // has ready — the bundled model first, then anything loaded, then
        // anything at all — rather than leave the other side in use.
        let ordered = servers.with(|all| {
            let mut side_only: Vec<Detected> =
                all.iter().filter(|x| side_of(&x.kind) == side).cloned().collect();
            side_only.sort_by_key(|x| std::cmp::Reverse(x.kind == "embedded"));
            side_only
        });
        for loaded_only in [true, false] {
            for srv in &ordered {
                let found = chat_models(srv)
                    .into_iter()
                    .find(|m| !loaded_only || m.loaded == Some(true));
                if let Some(m) = found {
                    pick(srv.clone(), m);
                    return;
                }
            }
        }
        // Whatever that side already has ready is taken; nothing is started on
        // a tab click. The bundled model is only listed while it runs, so a
        // Local click with it idle simply shows the tab and its Run row.
        if current.is_some() || WAITING_SIDE.with(|w| w.get()) != Some(side) {
            announce(None, (side == Source::Mcp).then_some(Source::Mcp), Some(side));
            serial(
                move || {
                    Box::pin(async move {
                        let _ = stop_digest().await;
                        if let Err(e) = invoke::<()>("use_no_model", serde_json::json!({})).await {
                            let _ = error.try_set(Some(e));
                        }
                    }) as LocalBoxFuture<'static, ()>
                },
                move || settle(),
            );
            return;
        }
        // Nothing on that side to move to, so the model stays where it is — but
        // the click still means "not that side", and a digest running on the
        // other one should not carry on behind it.
        leptos::task::spawn_local(async move {
            let _ = stop_digest().await;
        });
    };
    // The side last clicked is the side the page opens on next time.
    let choose_source = move |side: Source| {
        source.set(side);
        store(SOURCE_KEY, side.name());
        switch_to(side);
    };

    let save_detected_key = move || {
        let Some(provider) = detected_provider(&key_input.get_untracked()) else { return };
        key_busy.set(true);
        error.set(None);
        let key = key_input.get_untracked();
        let remember = remember_key.get_untracked();
        leptos::task::spawn_local(async move {
            let saved = match provider {
                KeyProvider::Anthropic => set_anthropic_key(&key, remember).await,
                KeyProvider::OpenRouter => set_openrouter_key(&key, remember).await,
            };
            match saved {
                Ok(models) => {
                    let _ = key_input.try_set(String::new());
                    let _ = adding_key.try_set(false);
                    // Seed the picker with what the save just fetched, so the
                    // list is up the moment the key is saved. The later
                    // re-probe is a fallback, not the only way in: it can time
                    // out to an empty list, which used to drop the whole
                    // provider behind "No cloud model connected".
                    let host = servers
                        .try_with_untracked(|all| all.iter().find(|s| s.kind == provider.kind()).map(|s| s.host.clone()))
                        .flatten()
                        .unwrap_or_else(|| provider.host().to_string());
                    let entry = Detected {
                        kind: provider.kind().to_string(),
                        host,
                        models: models
                            .into_iter()
                            .map(|id| ModelInfo {
                                id,
                                loaded: None,
                                kind: "chat".to_string(),
                                details: None,
                            })
                            .collect(),
                    };
                    if !chat_models(&entry).is_empty() {
                        let kind = provider.kind().to_string();
                        let _ = servers.try_update(|all| {
                            all.retain(|s| s.kind != kind);
                            all.push(entry);
                        });
                    }
                    read_all(servers, known, looked, active, keys, embedded, error).await;
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = key_busy.try_set(false);
        });
    };

    let run_search = move |q: String, sort: String| {
        // Run from a timer, so the browser may be gone by now.
        let Some(last) = search_seq.try_get_untracked() else { return };
        let seq = last + 1;
        let _ = search_seq.try_set(seq);
        let _ = searching.try_set(true);
        let _ = error.try_set(None);
        leptos::task::spawn_local(async move {
            match search_models(q.trim(), &sort).await {
                Ok(got) => {
                    if search_seq.try_get_untracked() == Some(seq) {
                        let _ = found.try_set(Some(got));
                    }
                }
                Err(e) => {
                    if search_seq.try_get_untracked() == Some(seq) {
                        let _ = error.try_set(Some(e));
                    }
                }
            }
            if search_seq.try_get_untracked() == Some(seq) {
                let _ = searching.try_set(false);
            }
        });
    };
    // Searched as it is typed, the way the cloud list filters — and with
    // nothing typed, the most wanted GGUFs, so the browser never opens on an
    // empty box waiting for a word someone may not know yet.
    let search_timer = StoredValue::new(None::<TimeoutHandle>);
    Effect::new(move |_| {
        // A search waiting on a pause is dropped when the browser closes, and
        // replaced when another key lands.
        if let Some(handle) = search_timer.get_value() {
            handle.clear();
            search_timer.set_value(None);
        }
        if !browse.get() {
            return;
        }
        let q = query.get();
        let sort = hf_sort.get();
        let delay = if q.trim().is_empty() { 0 } else { 350 };
        if let Ok(handle) =
            set_timeout_with_handle(move || run_search(q, sort), Duration::from_millis(delay))
        {
            search_timer.set_value(Some(handle));
        }
    });
    crate::local::on_cleanup(move || {
        if let Some(handle) = search_timer.try_get_value().flatten() {
            handle.clear();
        }
    });

    // The search gives no file sizes, so each repository's file list is read
    // in turn, a few at a time — the list fills in as the answers come back.
    Effect::new(move |_| {
        let todo: Vec<String> = found.with(|f| {
            f.clone()
                .unwrap_or_default()
                .into_iter()
                .map(|m| m.id)
                .filter(|id| !weight_asked.with_untracked(|asked| asked.contains(id)))
                .collect()
        });
        if todo.is_empty() {
            return;
        }
        weight_asked.update(|asked| asked.extend(todo.iter().cloned()));
        let todo = Rc::new(todo);
        let next = Rc::new(Cell::new(0usize));
        for _ in 0..4 {
            let todo = todo.clone();
            let next = next.clone();
            leptos::task::spawn_local(async move {
                loop {
                    let i = next.get();
                    if i >= todo.len() {
                        break;
                    }
                    next.set(i + 1);
                    let id = todo[i].clone();
                    let files = model_files(&id).await.ok();
                    let _ = repo_weights.try_update(|all| {
                        all.insert(id, files);
                    });
                }
            });
        }
    });

    // The catalogue is fetched once the OpenRouter picker is actually on
    // screen. OpenRouter is always in the cloud list, so that is the Cloud tab.
    Effect::new(move |_| {
        let wants = source.get() == Source::Cloud;
        if !wants || catalog.with(Option::is_some) || catalog_busy.get() {
            return;
        }
        catalog_busy.set(true);
        leptos::task::spawn_local(async move {
            match openrouter_catalog().await {
                Ok(list) => {
                    let _ = catalog.try_set(Some(list));
                }
                Err(_) => {
                    let _ = catalog.try_set(Some(Vec::new()));
                }
            }
            let _ = catalog_busy.try_set(false);
        });
    });

    let open_files = move |repo: String| {
        if open_repo.get_untracked().as_deref() == Some(repo.as_str()) {
            open_repo.set(None);
            return;
        }
        open_repo.set(Some(repo.clone()));
        repo_files.set(None);
        leptos::task::spawn_local(async move {
            match model_files(&repo).await {
                Ok(files) => {
                    let _ = repo_files.try_set(Some(files));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    let pull_file = move |repo: String, f: RemoteFile| {
        error.set(None);
        pulling.set(Some((0.0, f.size)));
        let path = f.path.clone();
        let size = f.size;
        leptos::task::spawn_local(async move {
            let outcome: Result<(), String> = async {
                download_model_file(&repo, &path, size).await?;
                let _ = embedded.try_set(Some(embedded_status().await?));
                let _ = browse.try_set(false);
                Ok(())
            }
            .await;
            if let Err(e) = outcome {
                if !is_cancelled(&e) {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = pulling.try_set(None);
        });
    };
    let pull_model = move || {
        error.set(None);
        // Set before awaiting: the first progress event is a long way off on a
        // 3.8 GB file, and until now the button simply sat there looking
        // ignored.
        pulling.set(Some((0.0, 0.0)));
        leptos::task::spawn_local(async move {
            let outcome: Result<(), String> = async {
                download_embedded_model().await?;
                let _ = embedded.try_set(Some(embedded_status().await?));
                Ok(())
            }
            .await;
            if let Err(e) = outcome {
                if !is_cancelled(&e) {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = pulling.try_set(None);
        });
    };
    let run_embedded = move |file: Option<String>| {
        starting.set(true);
        error.set(None);
        let stopping = embedded.with(|e| e.as_ref().is_some_and(|e| e.running));
        // The model is on its way the moment this is clicked, not once the
        // engine has finished loading it. Otherwise the top bar sits on the
        // old provider — or "no model" — while the weights come up.
        if !stopping {
            if let Some(f) = file.clone().or_else(|| chosen_file.get_untracked()) {
                announce(
                    Some(Picked {
                        kind: "embedded".to_string(),
                        label: server_name("embedded"),
                        model: f,
                    }),
                    None,
                    None,
                );
            }
        }
        let target = file.or_else(|| chosen_file.get_untracked());
        leptos::task::spawn_local(async move {
            let outcome: Result<(), String> = async {
                if stopping {
                    stop_embedded().await?;
                } else {
                    start_embedded(target.as_deref()).await?;
                }
                let _ = embedded.try_set(Some(embedded_status().await?));
                read_all(servers, known, looked, active, keys, embedded, error).await;
                Ok(())
            }
            .await;
            if let Err(e) = outcome {
                let _ = error.try_set(Some(e));
            }
            let _ = starting.try_set(false);
        });
    };

    let remote_sections = move || -> Vec<Detected> {
        let all = servers.get();
        let mut out: Vec<Detected> = all
            .iter()
            .filter(|s| is_remote(&s.kind) && !is_agent(&s.kind) && !chat_models(s).is_empty())
            .cloned()
            .collect();
        if !out.iter().any(|s| s.kind == "openrouter") {
            let found = all.iter().find(|s| s.kind == "openrouter");
            out.push(Detected {
                kind: "openrouter".to_string(),
                host: found.map_or_else(|| OPENROUTER_HOST.to_string(), |f| f.host.clone()),
                models: found.map(|f| f.models.clone()).unwrap_or_default(),
            });
        }
        out
    };
    let agent_sections = move || -> Vec<Detected> {
        servers.get().into_iter().filter(|s| is_agent(&s.kind) && !chat_models(s).is_empty()).collect()
    };
    let keys_any = move || keys.with(|k| k.as_ref().is_some_and(|k| k.anthropic || k.openrouter));

    view! {
        <div class="pane-inner">
            {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

            // Two halves of one switch, each with its own colour, so which side
            // of the machine's edge you are on reads at a glance.
            <div class="source-switch" role="tablist">
                <For each=|| SOURCES key=|s| s.0.name() let:entry>
                    {
                        let (side, label, hint) = entry;
                        let on = Signal::derive(move || source.get() == side);
                        view! {
                            <button
                                role="tab"
                                aria-selected=move || on.get().to_string()
                                class=move || {
                                    format!(
                                        "source-tab source-{}{}",
                                        side.name(),
                                        if on.get() { " on" } else { "" },
                                    )
                                }
                                on:click=move |_| choose_source(side)
                            >
                                {match side {
                                    Source::Cloud => view! { <IconCloud /> }.into_any(),
                                    Source::Server => view! { <IconServer /> }.into_any(),
                                    Source::Mcp => view! { <IconPlug /> }.into_any(),
                                    _ => view! { <IconComputer /> }.into_any(),
                                }}
                                <span class="source-tab-copy">
                                    <span class="source-tab-label">{label}</span>
                                    <span class="source-tab-hint">{hint}</span>
                                </span>
                            </button>
                        }
                    }
                </For>
            </div>

            <Show when=move || source.get() == Source::Mcp>
                {move || {
                    view! {
                        <Agents claude_cli=keys.with(|k| k.as_ref().is_some_and(|k| k.claude_cli)) />
                    }
                }}
                {move || {
                    agent_sections()
                        .into_iter()
                        .map(|s| view! { <CloudSection server=s cloud_query=cloud_query picker=picker /> })
                        .collect_view()
                }}
            </Show>

            <Show when=move || source.get() != Source::Mcp>
                <Show when=move || !looked.get()>
                    <p class="muted models-looking">
                        <span class="spinner" aria-hidden="true"></span>
                        " Looking for models…"
                    </p>
                </Show>

                <Show when=move || looked.get() && source.get() == Source::Cloud>
                    <section class="model-role cloud-keys">
                        // Once a key is in, the paste box is only in the way; it
                        // comes back on request, for a second provider.
                        <Show when=move || !keys_any() || adding_key.get()>
                            <div class="row key-row">
                                <input
                                    type="password"
                                    class="field"
                                    placeholder="Paste an API key — sk-ant-… or sk-or-…"
                                    prop:value=move || key_input.get()
                                    on:input=move |e| key_input.set(event_target_value(&e))
                                    on:keydown=move |e: ev::KeyboardEvent| {
                                        if e.key() == "Enter" {
                                            save_detected_key();
                                        }
                                    }
                                />
                                <button
                                    class="btn"
                                    disabled=move || {
                                        key_busy.get() || key_input.with(|k| k.trim().is_empty())
                                    }
                                    on:click=move |_| save_detected_key()
                                >
                                    {move || {
                                        if key_busy.get() {
                                            "Checking…".to_string()
                                        } else {
                                            match detected_provider(&key_input.get()) {
                                                Some(p) => format!("Save — {}", p.label()),
                                                None => "Save".to_string(),
                                            }
                                        }
                                    }}
                                </button>
                                <button
                                    type="button"
                                    class=move || {
                                        format!(
                                            "key-remember{}",
                                            if remember_key.get() { " on" } else { "" },
                                        )
                                    }
                                    role="switch"
                                    aria-checked=move || remember_key.get().to_string()
                                    data-tip=move || {
                                        if remember_key.get() {
                                            "Saved in the system keychain, kept after the app closes"
                                        } else {
                                            "Kept only until the app closes"
                                        }
                                    }
                                    on:click=move |_| remember_key.update(|r| *r = !*r)
                                >
                                    <span class="quick-tune-track" aria-hidden="true">
                                        <span class="quick-tune-knob"></span>
                                    </span>
                                    "Remember"
                                </button>
                                <Show when=move || adding_key.get()>
                                    <button
                                        class="btn subtle"
                                        on:click=move |_| {
                                            adding_key.set(false);
                                            key_input.set(String::new());
                                        }
                                    >
                                        "Cancel"
                                    </button>
                                </Show>
                            </div>
                        </Show>
                        <div class="key-status">
                            {move || {
                                keys
                                    .with(|k| k.as_ref().is_some_and(|k| k.anthropic))
                                    .then(|| {
                                        view! {
                                            <div class="key-saved">
                                                <span class="tag ready">"Anthropic key saved"</span>
                                                <span class="tag remote">"leaves this machine"</span>
                                            </div>
                                        }
                                    })
                            }}
                            {move || {
                                keys
                                    .with(|k| k.as_ref().is_some_and(|k| k.openrouter))
                                    .then(|| {
                                        view! {
                                            <div class="key-saved">
                                                <span class="tag ready">"OpenRouter key saved"</span>
                                                <span class="tag remote">"leaves this machine"</span>
                                            </div>
                                        }
                                    })
                            }}
                            {move || {
                                keys_any()
                                    .then(|| {
                                        let anthropic =
                                            keys.with(|k| k.as_ref().is_some_and(|k| k.anthropic));
                                        let openrouter =
                                            keys.with(|k| k.as_ref().is_some_and(|k| k.openrouter));
                                        view! {
                                            <div class="key-actions">
                                                {anthropic
                                                    .then(|| {
                                                        view! {
                                                            <button
                                                                class="btn key-minor"
                                                                on:click=move |_| {
                                                                    leptos::task::spawn_local(async move {
                                                                        if let Err(e) = clear_anthropic_key().await {
                                                                            let _ = error.try_set(Some(e));
                                                                        }
                                                                        refresh();
                                                                    });
                                                                }
                                                            >
                                                                {if openrouter { "Remove Anthropic" } else { "Remove" }}
                                                            </button>
                                                        }
                                                    })}
                                                {openrouter
                                                    .then(|| {
                                                        view! {
                                                            <button
                                                                class="btn key-minor"
                                                                on:click=move |_| {
                                                                    leptos::task::spawn_local(async move {
                                                                        if let Err(e) = clear_openrouter_key().await {
                                                                            let _ = error.try_set(Some(e));
                                                                        }
                                                                        refresh();
                                                                    });
                                                                }
                                                            >
                                                                {if anthropic { "Remove OpenRouter" } else { "Remove" }}
                                                            </button>
                                                        }
                                                    })}
                                                {move || {
                                                    (!adding_key.get())
                                                        .then(|| {
                                                            view! {
                                                                <button
                                                                    class="btn key-minor"
                                                                    on:click=move |_| adding_key.set(true)
                                                                >
                                                                    "Add another key"
                                                                </button>
                                                            }
                                                        })
                                                }}
                                            </div>
                                        }
                                    })
                            }}
                        </div>
                        {move || {
                            let k = key_input.get();
                            (!k.trim().is_empty() && detected_provider(&k).is_none())
                                .then(|| {
                                    view! {
                                        <p class="blurb warn">
                                            "Not a key this app recognises — it should start with "
                                            <code>"sk-ant-"</code>
                                            " (Anthropic) or "
                                            <code>"sk-or-"</code>
                                            " (OpenRouter)."
                                        </p>
                                    }
                                })
                        }}
                        {move || {
                            detected_provider(&key_input.get())
                                .map(|p| view! { <p class="blurb">{p.blurb()}</p> })
                        }}
                    </section>

                    // The lists arrive from startup() the same way the local
                    // ones do. OpenRouter's is drawn from its public catalogue,
                    // so it is here whether or not a key reached the probe.
                    {move || {
                        remote_sections()
                            .into_iter()
                            .map(|s| {
                                if s.kind == "openrouter" {
                                    view! {
                                        <RouterSection
                                            server=s
                                            cloud_query=cloud_query
                                            router_provider=router_provider
                                            router_sort=router_sort
                                            router_free=router_free
                                            router_max_price=router_max_price
                                            router_min_context=router_min_context
                                            router_structured=router_structured
                                            catalog=catalog
                                            catalog_busy=catalog_busy
                                            picker=picker
                                        />
                                    }
                                        .into_any()
                                } else {
                                    view! {
                                        <CloudSection
                                            server=s
                                            cloud_query=cloud_query
                                            picker=picker
                                        />
                                    }
                                        .into_any()
                                }
                            })
                            .collect_view()
                    }}

                    {move || {
                        (looked.get() && !keys_any())
                            .then(|| {
                                view! {
                                    <p class="empty">
                                        <strong>"No key saved yet."</strong>
                                        <span class="empty-hint">
                                            "The list below is OpenRouter's public catalogue — save a key above to use it."
                                        </span>
                                    </p>
                                }
                            })
                    }}
                </Show>

                <Show when=move || looked.get() && source.get() == Source::Server>
                    // LM Studio and Ollama: servers found on this machine
                    // rather than models the app runs itself.
                    <section class="local-servers">
                        <div class="local-servers-head">
                            <h3 class="section">"Local servers"</h3>
                            <span class="local-servers-status">
                                <For each=|| ["lmstudio", "ollama"] key=|k| *k let:kind>
                                    {
                                        let name = server_name(kind);
                                        let up = Signal::derive(move || {
                                            servers.with(|all| all.iter().any(|s| s.kind == kind))
                                        });
                                        view! {
                                            <span class=move || if up.get() { "tag ready" } else { "tag" }>
                                                {name}
                                                {move || if up.get() { " found" } else { " not found" }}
                                            </span>
                                        }
                                    }
                                </For>
                            </span>
                            <button
                                type="button"
                                class=move || if detecting.get() { "icon-btn spinning" } else { "icon-btn" }
                                data-tip="Look now"
                                aria-label="Look for local servers now"
                                on:click=move |_| detect_now()
                            >
                                <IconRemake />
                            </button>
                        </div>
                        <ServerSection
                            kind="lmstudio"
                            servers=servers
                            show_all=show_all
                            picker=picker
                            on_refresh=refresh_cb
                        />
                        <ServerSection
                            kind="ollama"
                            servers=servers
                            show_all=show_all
                            picker=picker
                            on_refresh=refresh_cb
                        />
                    </section>
                </Show>

                <Show when=move || looked.get() && source.get() == Source::Local>
                    <section class="model-role">
                        // No heading: the only thing under it is a download
                        // button that appears when there is nothing downloaded,
                        // and a heading over an empty space is a heading over
                        // nothing.
                        {move || match pulling.get() {
                            Some((received, total)) => {
                                view! {
                                    <div class="pulling">
                                        <div class="pulling-head">
                                            <span class="spinner" aria-hidden="true"></span>
                                            {if received == 0.0 {
                                                "Starting the download…".to_string()
                                            } else if total > 0.0 {
                                                format!(
                                                    "{:.2} GB of {:.2} GB",
                                                    received / 1e9,
                                                    total / 1e9,
                                                )
                                            } else {
                                                format!("{:.2} GB", received / 1e9)
                                            }}
                                        </div>
                                        {if total > 0.0 {
                                            let width = (received / total * 100.0).min(100.0);
                                            view! {
                                                <div class="pulling-bar">
                                                    <div
                                                        class="pulling-fill"
                                                        style=format!("width: {width}%")
                                                    ></div>
                                                </div>
                                            }
                                                .into_any()
                                        } else {
                                            ().into_any()
                                        }}
                                        <p class="blurb">
                                            "Keep the app open. It carries on if you go elsewhere in it."
                                        </p>
                                    </div>
                                }
                                    .into_any()
                            }
                            None => {
                                let ready = embedded
                                    .with(|e| e.as_ref().is_some_and(|e| e.model_ready));
                                let size = embedded
                                    .with(|e| e.as_ref().map(|e| e.download_gb))
                                    .unwrap_or(3.8);
                                view! {
                                    <div class="row">
                                        {(!ready)
                                            .then(|| {
                                                view! {
                                                    <button class="btn on" on:click=move |_| pull_model()>
                                                        "Download Bonsai (" {format!("{size:.1}")} " GB)"
                                                    </button>
                                                }
                                            })}
                                    </div>
                                }
                                    .into_any()
                            }
                        }}

                        <Show when=move || browse.get()>
                            <HfBrowser
                                query=query
                                hf_sort=hf_sort
                                hf_max_params=hf_max_params
                                found=found
                                searching=searching
                                repo_weights=repo_weights
                                open_repo=open_repo
                                repo_files=repo_files
                                on_open=Callback::new(open_files)
                                on_pull=Callback::new(move |(repo, file): (String, RemoteFile)| {
                                    pull_file(repo, file)
                                })
                            />
                        </Show>

                        // One control per model: which one, and whether it is
                        // running. They were two sections and two buttons, which
                        // made "start" look like a separate thing you had to know
                        // to do rather than what picking a model means.
                        {move || {
                            let Some(bundled) = embedded.get().filter(|e| !e.downloaded.is_empty())
                            else {
                                return ().into_any();
                            };
                            let running = bundled.running;
                            let server_ready = bundled.server_ready;
                            let host = bundled.host.clone();
                            let running_file = bundled.running_file.clone();
                            let files: Vec<(usize, String)> =
                                bundled.downloaded.iter().cloned().enumerate().collect();
                            let count = bundled.downloaded.len();
                            let bytes = bundled.downloaded_bytes.clone();
                            view! {
                                <div class="downloaded">
                                    <FactsHead cols=&["params", "quant", "size", "json"] />
                                    <ul class="list model-list">
                                        <For each=move || files.clone() key=|(_, f)| f.clone() let:item>
                                            {
                                                let (index, file) = item;
                                                let name = StoredValue::new(file);
                                                let is_running = Signal::derive({
                                                    let running_file = running_file.clone();
                                                    move || {
                                                        running
                                                            && match running_file.clone() {
                                                                Some(active) => active == name.get_value(),
                                                                None => chosen_file
                                                                    .get()
                                                                    .map_or(count == 1, |c| c == name.get_value()),
                                                            }
                                                    }
                                                });
                                                let facts = file_facts(&name.get_value());
                                                let size = bytes.get(index).copied().unwrap_or(0.0);
                                                view! {
                                                    <li>
                                                        <button
                                                            class=move || {
                                                                if is_running.get() {
                                                                    "model-run on"
                                                                } else {
                                                                    "model-run"
                                                                }
                                                            }
                                                            disabled=starting.get() || !server_ready
                                                            data-tip=move || {
                                                                if !server_ready {
                                                                    "No engine yet — install one in Settings"
                                                                } else if is_running.get() {
                                                                    "Stop it and free the memory"
                                                                } else {
                                                                    "Start it"
                                                                }
                                                            }
                                                            on:click=move |_| {
                                                                let f = name.get_value();
                                                                chosen_file.set(Some(f.clone()));
                                                                run_embedded(Some(f));
                                                            }
                                                        >
                                                            <span class="model-run-icon" aria-hidden="true">
                                                                {if starting.get() && chosen_file.get() == Some(name.get_value()) {
                                                                    view! { <span class="spinner"></span> }.into_any()
                                                                } else if is_running.get() {
                                                                    view! { <IconStop /> }.into_any()
                                                                } else {
                                                                    view! { <IconPlay /> }.into_any()
                                                                }}
                                                            </span>
                                                            <span class="row-main">{model_name(&name.get_value())}</span>
                                                            <span class="row-meta">
                                                                {if starting.get() && chosen_file.get() == Some(name.get_value()) {
                                                                    "starting…"
                                                                } else if is_running.get() {
                                                                    "running"
                                                                } else {
                                                                    "stopped"
                                                                }}
                                                            </span>
                                                            <span class="model-facts">
                                                                <span class="model-params">
                                                                    {facts.0.unwrap_or_default()}
                                                                </span>
                                                                <span class="model-quant">
                                                                    {facts.1.unwrap_or_default()}
                                                                </span>
                                                                <span class="model-size">
                                                                    {if size > 0.0 { gb(size) } else { String::new() }}
                                                                </span>
                                                                {structured_mark(Some(true))}
                                                            </span>
                                                        </button>
                                                    </li>
                                                }
                                            }
                                        </For>
                                        // On the end of the list, at the same
                                        // size as the models in it: another model
                                        // is another row here, not an errand.
                                        <li>
                                            <button
                                                class=move || {
                                                    if browse.get() {
                                                        "model-run add on"
                                                    } else {
                                                        "model-run add"
                                                    }
                                                }
                                                data-tip=move || {
                                                    if browse.get() {
                                                        "Close the browser"
                                                    } else {
                                                        "Find another model on Hugging Face"
                                                    }
                                                }
                                                on:click=move |_| browse.update(|b| *b = !*b)
                                            >
                                                <span class="model-run-icon" aria-hidden="true">
                                                    <IconDownload />
                                                </span>
                                                <span class="row-main">
                                                    {move || {
                                                        if browse.get() {
                                                            "Close the browser"
                                                        } else {
                                                            "Another model…"
                                                        }
                                                    }}
                                                </span>
                                            </button>
                                        </li>
                                    </ul>
                                    {running.then(|| view! { <p class="blurb">{host.clone()}</p> })}
                                </div>
                            }
                                .into_any()
                        }}

                        {move || {
                            let ready = embedded.with(|e| e.as_ref().is_some_and(|e| e.model_ready));
                            let runs = embedded.with(|e| e.as_ref().is_some_and(|e| e.server_ready));
                            (ready && !runs)
                                .then(|| {
                                    view! {
                                        <p class="blurb warn">
                                            <span class="tag ready">"weights ready"</span>
                                            " Nothing to run them with yet — install an engine in "
                                            <b>"Settings → Engine"</b> "."
                                        </p>
                                    }
                                })
                        }}
                    </section>

                    <RuntimePanel
                        running=Signal::derive(move || {
                            embedded.with(|e| e.as_ref().is_some_and(|e| e.running))
                        })
                        // The model that is running, else the one picked, else
                        // the roomiest of those on disk: whichever it turns out
                        // to be, the server is held to its own limit anyway.
                        max_context=Signal::derive(move || {
                            embedded.with(|e| {
                                let Some(e) = e else { return 0.0 };
                                let of = |name: &str| {
                                    let i = e.downloaded.iter().position(|f| f == name)?;
                                    e.downloaded_contexts.get(i).copied()
                                };
                                let named = e
                                    .running
                                    .then(|| e.running_file.clone())
                                    .flatten()
                                    .or_else(|| chosen_file.get())
                                    .and_then(|f| of(&f));
                                named
                                    .unwrap_or_else(|| {
                                        e.downloaded_contexts.iter().copied().fold(0.0, f64::max)
                                    })
                            })
                        })
                        on_reload=Callback::new(move |()| {
                            Box::pin(async move {
                                stop_embedded().await?;
                                start_embedded(chosen_file.get_untracked().as_deref()).await?;
                                embedded.set(Some(embedded_status().await?));
                                read_all(servers, known, looked, active, keys, embedded, error).await;
                                Ok(())
                            }) as Pin<Box<dyn std::future::Future<Output = Result<(), String>>>>
                        })
                    />
                </Show>
            </Show>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote(id: &str, params: Option<f64>) -> RemoteModel {
        RemoteModel {
            id: id.to_string(),
            downloads: 0.0,
            likes: 0.0,
            last_modified: None,
            params,
            context: None,
            architecture: None,
        }
    }

    #[test]
    fn a_file_name_gives_up_its_size_and_quantisation() {
        assert_eq!(
            file_facts("gemma-2-9b-it-Q4_K_M.gguf"),
            (Some("9B".into()), Some("Q4_K_M".into()))
        );
        assert_eq!(file_facts("Meta-Llama-3.1-70.6B-BF16.gguf").0, Some("70.6B".into()));
        assert_eq!(
            file_facts("qwen2.5-coder-7b-instruct-q8_0.gguf"),
            (Some("7B".into()), Some("Q8_0".into()))
        );
        // "4bit" is a quantisation, not four billion parameters.
        assert_eq!(file_facts("qwen-4bit").0, None);
    }

    #[test]
    fn a_split_file_is_measured_whole() {
        let files = vec![
            RemoteFile { path: "m-00001-of-00002.gguf".into(), size: 2e9 },
            RemoteFile { path: "m-00002-of-00002.gguf".into(), size: 1e9 },
        ];
        let (bytes, quant) = weight_of(&files).expect("a weight");
        assert_eq!(bytes, 3e9);
        assert_eq!(quant, None);
    }

    #[test]
    fn windows_are_said_the_way_people_type_them() {
        assert_eq!(window_label(32768.0), "32k");
        assert_eq!(window_label(1_000_000.0), "1M");
        assert_eq!(window_label(200_000.0), "200k");
    }

    #[test]
    fn counts_are_said_shortly() {
        assert_eq!(count_label(12_834_876.0), "12.8M");
        assert_eq!(count_label(1016.0), "1k");
        assert_eq!(count_label(9.0), "9");
    }

    #[test]
    fn billions_keep_one_place_under_ten() {
        assert_eq!(billions_label(Some(8.0)), "8B");
        assert_eq!(billions_label(Some(7.6)), "7.6B");
        // Ten and over is rounded whole, the way the button has always said it.
        assert_eq!(billions_label(Some(70.6)), "71B");
        assert_eq!(billions_label(None), "");
        assert_eq!(billions_of(&remote("x-9B", None)), Some(9.0));
    }

    #[test]
    fn prices_read_as_offers() {
        assert_eq!(price_label(0.0), "free");
        assert_eq!(price_label(0.25), "$0.25/M");
        assert_eq!(price_label(12.0), "$12/M");
    }
}
