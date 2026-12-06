//! Settings, the model runtime, providers and voices: everything the backend
//! knows about how the app is set up.

use std::cell::Cell;
use std::collections::BTreeMap;

use leptos::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::json;
use wasm_bindgen::prelude::*;

use crate::shared::chat::Selected;
use crate::tauri::{call, invoke};

type R<T> = Result<T, String>;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ModelChoice {
    pub kind: String,
    pub host: String,
    pub model: String,
}

/// Accent colours on offer, one swatch each: (id, label, hex).
pub const ACCENTS: [(&str, &str, &str); 7] = [
    ("", "Theme default", ""),
    ("coral", "Coral", "#e08659"),
    ("gold", "Gold", "#dba53f"),
    ("verdant", "Verdant", "#7ead6f"),
    ("haze", "Haze", "#9fb8d4"),
    ("rose", "Rose", "#c9899f"),
    ("iris", "Iris", "#a396c4"),
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// "auto" | "dark" | "light" | "ember" | "ink" | "purpura" | "volcanic" |
    /// "slate" | "conifer" | "paper".
    pub theme: String,
    pub ui_scale: f64,
    /// File a conversation by itself once it has gone quiet. Off.
    pub auto_file: bool,
    /// Minutes of quiet before that happens, when it is switched on.
    pub idle_minutes: f64,
    pub transcripts_dir: String,
    pub chat: Option<ModelChoice>,
    pub extraction: Option<ModelChoice>,
    /// Short answers, read aloud — for talking rather than reading.
    pub call_mode: bool,
    /// "off" | "system" | "neural".
    pub voice: String,
    /// Which downloaded voice reads replies aloud, by id.
    pub voice_id: String,
    /// Hand the chat the titles of ideas already recorded.
    pub recall: bool,
    /// Let the model think out loud before answering.
    pub reasoning: bool,
    /// Reasoning was switched on by the app for a model that needed it, not by
    /// the person. Picking another model switches it back off.
    #[serde(default)]
    pub reasoning_auto: bool,
    /// "auto" | "english" | "polish" | "spanish". "auto" follows the text.
    pub language: String,
    /// "neutral" | "challenge" | "organize" | "connect".
    pub chat_stance: String,
    /// Seconds of quiet in a call before what you said is sent.
    pub call_silence_seconds: f64,
    /// Seconds of open microphone with nothing said before dictation stops
    /// itself outside a call. 0 means never.
    pub mic_timeout_seconds: f64,
    pub runtime: Runtime,
    /// "simple" | "advanced" | "classic".
    pub layout: String,
    /// Say so on the next launch if the last one closed unexpectedly.
    pub show_crash_notice: bool,
    /// The folder the app opens in — the last one used.
    pub current_folder: i64,
    /// Whether explanations sit on the page or wait under a hint.
    pub show_explanations: bool,
    /// Whether an idea's notes are followed by a question about them.
    pub ask_why: bool,
    /// The inverse workflow: read a document back into ideas and a map.
    pub learning_mode: bool,
    /// "loose" | "balanced" | "tight".
    pub map_spread: String,
    /// "off" | "gentle" | "firm" | "strong".
    pub map_family_repulsion: String,
    /// Whether the map's nodes can be dragged out of place.
    pub map_lock_nodes: bool,
    /// Advanced layout order: conversations left, Outputs right.
    pub advanced_swap: bool,
    /// Show how long each reply took, and where the time went.
    pub show_timing: bool,
    /// Offer one quick change to how the AI behaves on some new chats.
    pub quick_tune: bool,
    /// Bubik, the helper tree. On.
    pub helper: bool,
    /// Bubik sometimes opens with a question of his own. On.
    pub helper_asks_first: bool,
    /// The digest reads the talks with Bubik too. Off.
    pub digest_talks: bool,
    /// The model names an unnamed note once its writer has stopped for a minute.
    /// On. The backend's default; this one only exists to be read and saved back.
    pub auto_title: bool,
    /// How many conversations the rail's "Recently opened" section holds.
    pub rail_recent_count: f64,
    /// How many of a note's conversations the rail shows under it before "more".
    /// 0 shows none; "All" is a number no note will reach.
    pub rail_convs_per_note: f64,
    /// Extra ways of answering, on top of how it responds.
    pub answer_styles: Vec<String>,
    /// The accent colour id. Empty means the theme's own.
    pub accent: String,
    /// The model's words keep a dimmed tint of the accent after they are
    /// accepted. Off. Only the drawing: the backend keeps the mark either way.
    pub ai_tint_kept: bool,
    /// The markers beside a note (made from a conversation, how much is on the
    /// map) are drawn. On.
    pub show_markers: bool,
    /// The one-click instructions on the Outputs place's Create new page, yours to edit.
    pub presets: Vec<Preset>,
    /// Which OpenRouter provider each model goes through, by model id.
    pub router_routes: BTreeMap<String, String>,
    /// The one-click questions the Ask tab had. The tab is a mode of the chat now and
    /// nothing reads them, but they stay so saved settings round-trip. `format` is ignored.
    pub ask_presets: Vec<Preset>,
    /// Anything a newer backend sends that this build does not know by name,
    /// carried through so saving does not drop it.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

/// A named instruction, one button on the Outputs place's Create new page.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    /// Stable across renames, so editing the label does not orphan the entry.
    pub id: String,
    pub name: String,
    pub prompt: String,
    /// "markdown" | "pdf" | "docx" | "pptx": what pressing it is meant to
    /// produce. The format has to reach the model, not just the file writer —
    /// a deck and an essay are not the same text in two wrappers.
    pub format: String,
}

pub struct OutputFormat {
    pub value: &'static str,
    pub label: &'static str,
    /// What the file ends in, and what the save dialog offers.
    pub ext: &'static str,
    pub blurb: &'static str,
}

pub const OUTPUT_FORMATS: [OutputFormat; 4] = [
    OutputFormat {
        value: "markdown",
        label: "Markdown",
        ext: "md",
        blurb: "Plain text with headings. Opens anywhere, and stays readable in fifty years.",
    },
    OutputFormat {
        value: "pdf",
        label: "PDF",
        ext: "pdf",
        blurb: "Typeset for reading and printing. Nobody can edit it, which is sometimes the point.",
    },
    OutputFormat {
        value: "docx",
        label: "Word",
        ext: "docx",
        blurb: "A document to be edited by somebody else, in Word or anything that reads it.",
    },
    OutputFormat {
        value: "pptx",
        label: "Slides",
        ext: "pptx",
        blurb: "A deck. The model writes in slides — a title and a few lines each — rather than prose.",
    },
];

pub fn format_label(f: &str) -> &'static str {
    OUTPUT_FORMATS.iter().find(|x| x.value == f).map_or("Markdown", |x| x.label)
}

pub fn format_ext(f: &str) -> &'static str {
    OUTPUT_FORMATS.iter().find(|x| x.value == f).map_or("md", |x| x.ext)
}

/// How widely the map's ideas appear spaced: (value, label, blurb). A zoom on
/// the drawn map rather than a re-layout.
pub const MAP_SPREADS: [(&str, &str, &str); 3] = [
    ("loose", "Roomy", "Wide spacing between ideas. The map gets large."),
    ("balanced", "Balanced", "The default spacing."),
    ("tight", "Close", "Ideas sit close together; the shape stays compact."),
];

pub struct FamilyRepulsion {
    pub value: &'static str,
    pub label: &'static str,
    pub blurb: &'static str,
    pub charge: f64,
    pub link: f64,
}

pub const MAP_FAMILY_REPULSIONS: [FamilyRepulsion; 4] = [
    FamilyRepulsion { value: "off", label: "Off", blurb: "Groups mingle freely.", charge: 1.0, link: 1.0 },
    FamilyRepulsion {
        value: "gentle",
        label: "Gentle",
        blurb: "A slight push between notes.",
        charge: 2.0,
        link: 0.6,
    },
    FamilyRepulsion {
        value: "firm",
        label: "Firm",
        blurb: "Groups hold together as separate piles.",
        charge: 4.0,
        link: 0.3,
    },
    FamilyRepulsion {
        value: "strong",
        label: "Strong",
        blurb: "Other notes stay well apart.",
        charge: 8.0,
        link: 0.15,
    },
];

/// Extra ways of answering: (id, label, hint). Each adds one fixed line to
/// what the model is told.
pub const ANSWER_STYLES: [(&str, &str, &str); 8] = [
    ("brief", "Brief", "A few sentences unless more is asked for"),
    ("plain", "Plain words", "Everyday language, no jargon"),
    ("layman", "Layman", "Plain, everyday words and shorter answers"),
    ("examples", "With examples", "A concrete example for anything abstract"),
    ("analogies", "Analogies", "Explain through a comparison"),
    ("steps", "Step by step", "Lay out reasoning as numbered steps"),
    ("further", "One step further", "Push your thought to its next step"),
    ("questions", "End with a question", "Close with one question that moves the thought on"),
];

/// The languages on offer, and what to call them on screen.
pub const LANGUAGES: [(&str, &str); 4] = [
    ("auto", "Follow what I write"),
    ("english", "English"),
    ("polish", "Polski"),
    ("spanish", "Español"),
];

/// How the model that runs inside the app is run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Runtime {
    /// Layers handed to the GPU. 0 keeps everything on the CPU.
    pub gpu_layers: f64,
    pub context_length: f64,
    pub kv_cache_on_gpu: bool,
    pub keep_in_memory: bool,
    /// 0 lets llama.cpp decide from the machine.
    pub threads: f64,
    pub parallel: f64,
    pub batch_size: f64,
    pub ubatch_size: f64,
    pub kv_unified: bool,
    pub flash_attention: bool,
    pub mlock: bool,
    pub temperature: f64,
    pub top_p: f64,
    pub top_k: f64,
    pub repeat_penalty: f64,
    /// "f16" | "q8_0" | "q4_0". Quantised needs flash attention.
    pub kv_cache_type: String,
    /// Tokens of shared prefix worth shifting into place instead of rereading.
    pub cache_reuse: f64,
    /// GGUF file name of a small same-family model for speculative decoding.
    pub draft_model: String,
    pub draft_max: f64,
    /// Context Ollama allocates, the same on every request.
    pub ollama_context: f64,
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct ActiveModels {
    pub chat: Option<Selected>,
    pub extraction: Option<Selected>,
}

pub async fn get_settings() -> R<Settings> {
    call("get_settings").await
}

pub async fn save_settings(settings: &Settings) -> R<Settings> {
    invoke("save_settings", json!({ "settings": settings })).await
}

/// Put the Make tab's instructions back to what they shipped as.
pub async fn reset_presets() -> R<Settings> {
    call("reset_presets").await
}

/// A full Make instruction, written by the model from an example and a list
/// of don'ts.
pub async fn write_preset_prompt(sample: &str, avoid: &[String]) -> R<String> {
    invoke("write_preset_prompt", json!({ "sample": sample, "avoid": avoid })).await
}

pub async fn active_models() -> R<ActiveModels> {
    call("active_models").await
}

/// `role` is "chat" or "extraction".
pub async fn choose_model(role: &str, kind: &str, host: &str, model: &str) -> R<()> {
    invoke("choose_model", json!({ "role": role, "kind": kind, "host": host, "model": model })).await
}

pub async fn transcripts_dir() -> R<String> {
    call("transcripts_dir").await
}

/// Move where transcripts are written from here on. "" means the default.
pub async fn set_transcripts_dir(path: &str) -> R<String> {
    invoke("set_transcripts_dir", json!({ "path": path })).await
}

/// Re-read every conversation, or only those in one folder.
pub async fn reextract_all(folder: Option<i64>) -> R<i64> {
    invoke("reextract_all", json!({ "folder": folder })).await
}

pub const SETTINGS_CHANGED: &str = "settings:changed";

thread_local! {
    static LIVE: ArcRwSignal<Option<Settings>> = ArcRwSignal::new(None);
    static LIVE_STARTED: Cell<bool> = const { Cell::new(false) };
}

/// The settings as they stand, kept current for the life of the window.
///
/// One subscription for the whole app: a screen full of hints each asking
/// for the settings and each listening for changes was a hundred copies of
/// the same question. `None` until the first answer is in.
pub fn live_settings() -> ArcRwSignal<Option<Settings>> {
    let live = LIVE.with(Clone::clone);
    if !LIVE_STARTED.replace(true) {
        let live = live.clone();
        leptos::task::spawn_local(async move {
            if let Ok(s) = get_settings().await {
                live.set(Some(s));
            }
            let follow = live.clone();
            if let Ok(sub) =
                crate::tauri::listen(SETTINGS_CHANGED, move |s: Settings| follow.set(Some(s))).await
            {
                std::mem::forget(sub);
            }
        });
    }
    live
}

/// One field of the live settings, tracked; `None` until they are known.
pub fn setting<T: Clone + PartialEq + Send + Sync + 'static>(
    pick: impl Fn(&Settings) -> T + Send + Sync + 'static,
) -> Memo<Option<T>> {
    let live = live_settings();
    Memo::new(move |_| live.with(|s| s.as_ref().map(&pick)))
}

fn root() -> web_sys::HtmlElement {
    document().document_element().expect("a document").unchecked_into()
}

/// Apply the theme to the document. "auto" removes the attribute so the CSS
/// falls back to the system preference.
pub fn apply_theme(theme: &str) {
    let root = root();
    if theme == "auto" {
        let _ = root.remove_attribute("data-theme");
    } else {
        let _ = root.set_attribute("data-theme", theme);
    }
}

/// Say on the document whether accepted words of the model's are tinted; the
/// stylesheet does the rest, in whatever the accent then is.
pub fn apply_ai_tint(on: bool) {
    let root = root();
    if on {
        let _ = root.set_attribute("data-ai-tint", "");
    } else {
        let _ = root.remove_attribute("data-ai-tint");
    }
}

/// Say on the document when the markers beside notes are switched off; the
/// stylesheet hides them.
pub fn apply_markers(show: bool) {
    let root = root();
    if show {
        let _ = root.remove_attribute("data-markers");
    } else {
        let _ = root.set_attribute("data-markers", "off");
    }
}

/// Apply the accent choice. Empty clears the attribute so the theme's own
/// accent shows through.
pub fn apply_accent(accent: &str) {
    let root = root();
    if accent.is_empty() {
        let _ = root.remove_attribute("data-accent");
    } else {
        let _ = root.set_attribute("data-accent", accent);
    }
}

// The topbar degrades with the *effective* width — the window's width at the
// reference scale — because how much room its contents take scales with the
// interface while the window does not.
const TOPBAR_ROOMY: f64 = 1048.0;
const TOPBAR_ICONS: f64 = 952.0;
/// 100% used to be 15px, and nearly everyone turned it up. What was 125% is
/// now the default.
const REFERENCE_FONT: f64 = 18.75;

thread_local! {
    static TOPBAR_RESIZE_INSTALLED: Cell<bool> = const { Cell::new(false) };
}

/// Whether the tabs run under the model chip. Edges, not scroll widths: the
/// left group is sized to its content, so it never scrolls — it just grows
/// past its grid column and under the chip.
fn topbar_overflows() -> bool {
    let doc = document();
    let (Some(left), Some(center)) = (
        doc.query_selector(".topbar-left").ok().flatten(),
        doc.query_selector(".topbar-center").ok().flatten(),
    ) else {
        return false;
    };
    left.get_bounding_client_rect().right() > center.get_bounding_client_rect().left() - 6.0
}

fn apply_topbar_classes() {
    let root = root();
    let font: f64 = root
        .style()
        .get_property_value("font-size")
        .ok()
        .and_then(|s| s.trim_end_matches("px").parse().ok())
        .unwrap_or(REFERENCE_FONT);
    let scale = font / REFERENCE_FONT;
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let width = window().inner_width().ok().and_then(|w| w.as_f64()).unwrap_or(1400.0);
    let effective = width / scale;
    let icons = effective < TOPBAR_ICONS;
    let classes = root.class_list();
    let _ = classes.toggle_with_force("topbar-icons", icons);
    let _ = classes.toggle_with_force("topbar-tight", !icons && effective < TOPBAR_ROOMY);
    // The breakpoints are a first guess; what is on screen decides.
    if !icons && topbar_overflows() {
        let _ = classes.add_1("topbar-tight");
        if topbar_overflows() {
            let _ = classes.remove_1("topbar-tight");
            let _ = classes.add_1("topbar-icons");
        }
    }
}

/// Re-fit the top bar after its contents change: layout, tabs, language.
pub fn fit_topbar() {
    request_animation_frame(apply_topbar_classes);
}

/// Scale the whole interface, not just its text: every dimension in the
/// stylesheet is in rem.
pub fn apply_ui_scale(percent: f64) {
    let _ = root().style().set_property("font-size", &format!("{}px", percent / 100.0 * REFERENCE_FONT));
    apply_topbar_classes();
    if !TOPBAR_RESIZE_INSTALLED.replace(true) {
        let cb = Closure::<dyn FnMut()>::new(apply_topbar_classes);
        let _ = window().add_event_listener_with_callback("resize", cb.as_ref().unchecked_ref());
        cb.forget();
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct KeyStatus {
    pub anthropic: bool,
    pub claude_cli: bool,
    pub openrouter: bool,
}

pub async fn key_status() -> R<KeyStatus> {
    call("key_status").await
}

/// Store an Anthropic key. Validated against the API before it is saved.
/// Without `remember` it lasts until the app quits.
pub async fn set_anthropic_key(key: &str, remember: bool) -> R<Vec<String>> {
    invoke("set_anthropic_key", json!({ "key": key, "remember": remember })).await
}

pub async fn clear_anthropic_key() -> R<()> {
    call("clear_anthropic_key").await
}

/// Checked against OpenRouter before it is saved, so a typo fails here.
pub async fn set_openrouter_key(key: &str, remember: bool) -> R<Vec<String>> {
    invoke("set_openrouter_key", json!({ "key": key, "remember": remember })).await
}

pub async fn clear_openrouter_key() -> R<()> {
    call("clear_openrouter_key").await
}

/// What one model-versus-provider check came to.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ModelTest {
    pub ok: bool,
    /// The round trip, in milliseconds.
    pub ms: f64,
    pub reply: String,
    pub error: Option<String>,
}

/// A tiny real request to the named model, through its own provider. A list
/// says what a server has; only an answer says the model works.
pub async fn test_model(kind: &str, host: &str, model: &str) -> R<ModelTest> {
    invoke("test_model", json!({ "kind": kind, "host": host, "model": model })).await
}

/// One model from OpenRouter's public listing, with what filters need.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct OpenRouterModel {
    pub id: String,
    pub name: String,
    /// Context window, in tokens.
    pub context: f64,
    /// USD per million prompt tokens.
    pub prompt_price: f64,
    /// USD per million completion tokens.
    pub completion_price: f64,
    /// Unix seconds — the order OpenRouter itself ships newest-first in.
    pub created: f64,
    /// Input kinds the model takes: "text", and "image" where it sees.
    pub modalities: Vec<String>,
    pub tools: bool,
    pub reasoning: bool,
    /// Reasoning cannot be switched off: every answer waits on the thinking.
    #[serde(default)]
    pub reasoning_mandatory: bool,
    /// Takes a JSON schema and holds its answer to it.
    #[serde(default)]
    pub structured: bool,
    /// No zero-data-retention endpoint: the provider may keep or train on prompts.
    #[serde(default)]
    pub keeps_data: bool,
}

/// OpenRouter's catalogue, with prices and windows.
pub async fn openrouter_catalog() -> R<Vec<OpenRouterModel>> {
    call("openrouter_catalog").await
}

/// One provider serving a model through OpenRouter. Prices per million tokens.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RouterEndpoint {
    /// What a request names to be sent here — "novita/bf16".
    pub tag: String,
    pub provider: String,
    pub quantization: String,
    pub context: f64,
    pub max_output: Option<f64>,
    pub prompt_price: f64,
    pub completion_price: f64,
    /// Share of requests answered over the last 30 minutes, 0–100.
    pub uptime: Option<f64>,
    /// OpenRouter's own figures, where it publishes them — mostly it does not.
    pub latency_ms: Option<f64>,
    pub throughput: Option<f64>,
    pub tools: bool,
    pub structured: bool,
}

/// Every provider OpenRouter can send this model to.
pub async fn openrouter_endpoints(model: &str) -> R<Vec<RouterEndpoint>> {
    invoke("openrouter_endpoints", json!({ "model": model })).await
}

/// How one provider did on a short request, timed from here.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RouteMeasure {
    pub ok: bool,
    pub first_token_ms: Option<f64>,
    pub tokens_per_s: Option<f64>,
    pub error: Option<String>,
}

/// One short real request, sent to that provider and no other.
pub async fn measure_route(model: &str, tag: &str) -> R<RouteMeasure> {
    invoke("openrouter_measure", json!({ "model": model, "tag": tag })).await
}

pub use crate::credits::RouterCredits;

/// The account's credit. `None` when no OpenRouter key is saved.
pub async fn openrouter_credits() -> R<Option<RouterCredits>> {
    call("openrouter_credits").await
}

/// The model the app runs itself.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct EmbeddedStatus {
    /// Which build we installed, if we installed it.
    #[serde(default)]
    pub server_build: Option<String>,
    /// The engine flavours with a working install, and the one that would run.
    #[serde(default)]
    pub flavours: Vec<String>,
    #[serde(default)]
    pub flavour: Option<String>,
    /// Whether a vendor-neutral GPU build exists for this platform.
    #[serde(default)]
    pub vulkan_available: bool,
    /// Whether a CUDA llama-server can be installed.
    #[serde(default)]
    pub cuda_available: bool,
    /// Linux with an Nvidia card and no toolkit: one button installs and builds.
    #[serde(default)]
    pub cuda_setup_available: bool,
    pub model_ready: bool,
    pub server_ready: bool,
    pub server_path: Option<String>,
    pub running: bool,
    /// The GGUF the running server was started with, when the app started it.
    #[serde(default)]
    pub running_file: Option<String>,
    /// Every GGUF already on disk.
    pub downloaded: Vec<String>,
    /// Bytes on disk for each of `downloaded`, in the same order.
    #[serde(default)]
    pub downloaded_bytes: Vec<f64>,
    /// The longest context each of `downloaded` was trained for, in the same
    /// order; 0 where its header does not say.
    #[serde(default)]
    pub downloaded_contexts: Vec<f64>,
    pub download_gb: f64,
    pub host: String,
}

pub async fn embedded_status() -> R<EmbeddedStatus> {
    call("embedded_status").await
}

/// Run the installed engine of this flavour from now on. A running server is
/// stopped, so the next start picks the new one up.
pub async fn set_engine_flavour(flavour: &str) -> R<()> {
    invoke("set_engine_flavour", json!({ "flavour": flavour })).await
}

pub async fn download_embedded_model() -> R<()> {
    call("download_embedded_model").await
}

/// Start it and wait until it answers. Returns the host it is on.
pub async fn start_embedded(file: Option<&str>) -> R<String> {
    invoke("start_embedded", json!({ "file": file })).await
}

pub async fn stop_embedded() -> R<()> {
    call("stop_embedded").await
}

/// Progress of a download: the bundled model, a llama-server or a voice each
/// report on their own channel, since they can overlap.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Download {
    pub what: String,
    pub received: f64,
    pub total: f64,
}

pub const MODEL_DOWNLOAD: &str = "model:download";
pub const SERVER_DOWNLOAD: &str = "server:download";
pub const VOICE_DOWNLOAD: &str = "voice:download";

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RemoteModel {
    pub id: String,
    pub downloads: f64,
    pub likes: f64,
    /// ISO time of the repository's last change.
    #[serde(default)]
    pub last_modified: Option<String>,
    /// Parameter count, as the GGUF header gives it.
    #[serde(default)]
    pub params: Option<f64>,
    /// Longest context the weights were trained for.
    #[serde(default)]
    pub context: Option<f64>,
    #[serde(default)]
    pub architecture: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RemoteFile {
    pub path: String,
    pub size: f64,
}

/// Search Hugging Face for GGUF models. `sort` is "downloads" | "trending" |
/// "likes" | "updated".
pub async fn search_models(query: &str, sort: &str) -> R<Vec<RemoteModel>> {
    invoke("search_models", json!({ "query": query, "sort": sort })).await
}

pub async fn model_files(repo: &str) -> R<Vec<RemoteFile>> {
    invoke("model_files", json!({ "repo": repo })).await
}

pub async fn download_model_file(repo: &str, file: &str, size: f64) -> R<()> {
    invoke("download_model_file", json!({ "repo": repo, "file": file, "size": size })).await
}

/// Fetch a llama-server, so a model can run without one installed. `flavour`
/// is "cpu", "vulkan" or a CUDA build's name.
pub async fn install_llama_server(flavour: &str) -> R<()> {
    invoke("install_llama_server", json!({ "flavour": flavour })).await
}

/// Install the CUDA toolkit with the system package manager, then build CUDA
/// llama.cpp.
pub async fn setup_cuda() -> R<()> {
    call("setup_cuda").await
}

pub async fn voice_status() -> R<crate::shared::small::SpeechModelStatus> {
    call("voice_status").await
}

/// One downloadable voice, as the voices list offers it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct VoiceEntry {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub download_mb: f64,
}

/// Every voice that can be downloaded, each saying whether it is here yet.
pub async fn voice_list() -> R<Vec<VoiceEntry>> {
    call("voice_list").await
}

pub async fn install_voice(voice_id: &str) -> R<()> {
    invoke("install_voice", json!({ "voiceId": voice_id })).await
}

/// Read a reply out in the downloaded voice.
pub async fn speak_neural(text: &str) -> R<()> {
    invoke("speak", json!({ "text": text })).await
}

/// Silence the downloaded voice mid-sentence.
pub async fn stop_neural() -> R<()> {
    call("stop_speech").await
}

/// Load the downloaded voice before it is needed.
pub async fn warm_voice() -> R<()> {
    call("warm_voice").await
}

/// What the embedded model is doing right now, from llama-server's own /slots.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct RuntimeStatus {
    /// "idle" | "reading" | "writing" | "".
    pub phase: String,
    pub prompt_done: f64,
    pub prompt_total: f64,
    pub prompt_cached: f64,
    /// Tokens written so far in this request.
    pub decoded: f64,
    pub context: f64,
    pub reachable: bool,
}

pub async fn runtime_status() -> R<RuntimeStatus> {
    call("runtime_status").await
}

/// Put the model's own settings back where they started.
pub async fn reset_runtime() -> R<Settings> {
    call("reset_runtime").await
}
