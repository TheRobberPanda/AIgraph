//! What the window holds, and what the window does.
//!
//! Was the top of `App.tsx`: the conversation being had, where you are, what is
//! open over it, and the loops that keep them in step with the backend. All of
//! it lives here rather than in `App` so that the panes — which are components
//! in their own files — can be handed one handle instead of seventy props.
//!
//! Three kinds of state, deliberately kept apart:
//!
//! * signals, for anything the screen draws;
//! * `StoredValue`s for the handful of things only a loop or a timer reads —
//!   the reply as it arrives, which exchange is in flight, what was heard and
//!   not yet sent. React kept these in refs for the same reason: reading them
//!   must not redraw the window, and a captured copy would be stale;
//! * module state, in `shared`, for anything that outlives a surface.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::folders::Anchor;
use crate::components::resume as left_off;
use crate::components::models::picks_pending;
use crate::credits::RouterCredits;
use crate::format::{auto_name, model_name};
use crate::local::{self, now_ms, on_cleanup};
use crate::on_bus;
use crate::shared::categories::{
    prune_categories, sync_catalog, Catalog, OPEN_CATEGORY_MANAGER,
};
use crate::shared::chat::{
    self, answer_turn, category_kinds, continue_session, delete_turn, end_session, list_sessions,
    load_draft, mark_session_opened, recovered_session, rewind_conversation,
    save_draft, send_message, startup, startup_crash, timing_line, wants_reasoning, Selected,
    SessionSummary, Turn, REASONING_REFUSED,
};
use crate::shared::chat_context::{follow, Context, Why};
use crate::shared::chat_mode::ChatMode;
use crate::shared::compose::stop_generation;
use crate::shared::folders::{
    current_folder, foreign_recall_folders, list_folders, set_current_folder, ForeignReference,
    ROOT_FOLDER,
};
use crate::shared::forks::{
    collect_forks, graft_forks, live_forks, path_messages, set_forks, switch_variant, Variant,
};
use crate::shared::helper::{chat_suggest, HelperMessage, HelperUi, HELPER_UI};
use crate::shared::i18n::{init_language, t};
use crate::shared::downloads::{list_downloads, DownloadItem, DOWNLOADS_CHANGED};
use crate::shared::ideas::{
    extraction_progress, extraction_trouble, keep_progress, on_ideas_changed, ExtractionProgress,
    EXTRACTION_PROGRESS,
};
use crate::shared::imports::{import_conversation, is_import_conversation};
use crate::shared::notes::{chat_notes, map_notes, set_chat_notes, CHAT_NOTES_CHANGED};
use crate::shared::notice::{
    enable_reasoning_for, notify, warn, CONTENT_REFUSED, REASONING_TURNED_ON,
};
use crate::shared::settings::{
    active_models, apply_accent, apply_ai_tint, apply_markers, apply_theme, apply_ui_scale, fit_topbar,
    get_settings, install_voice, live_settings, openrouter_credits, runtime_status, save_settings,
    voice_status, Download, Settings, VOICE_DOWNLOAD,
};
use crate::shared::small::{
    get_making, mark_read, start_dictation, stop_dictation, Making, MAKING_CHANGED,
};
use crate::shared::views::{list_review, REVIEW_CHANGED};
use crate::shared::voice::{
    asked_to_open, downloaded_voice_ready, drop_opening_line, is_echo, parse_reply, speak,
    speak_next, stop_speaking, take_sentences, visible_reply, SPEAKING,
};
use crate::tauri::listen_scoped;

use super::places::{Place, BINS, PLACES};

pub(super) const DRAFT_KEY: &str = "aigraph-draft";
pub(super) const QUEUED_KEY: &str = "aigraph-queued";

/// Where the advanced layout's two side panels are remembered.
const SIDES_KEY: &str = "aigraph.advanced-sides";

/// What a read ends with when Stop was pressed; `STOPPED_READ` in commands.rs.
pub(super) const STOPPED_READ: &str = "stopped before it finished";

/// Where you can be.
///
/// There is no separate Conversations tab. A conversation and the ideas taken
/// from it are the same thing seen from two ends, and keeping them apart meant
/// the same list twice — once with the ideas hidden and once with the
/// conversations reduced to headings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    Notes,
    Chat,
    Map,
    Ideas,
    Definitions,
    /// What the folder has been made into, and the way to make more. Was Make.
    Outputs,
    Settings,
}

pub(super) const TABS: [Tab; 7] = [
    Tab::Notes,
    Tab::Chat,
    Tab::Map,
    Tab::Ideas,
    Tab::Definitions,
    Tab::Outputs,
    Tab::Settings,
];

/// Settings only.
///
/// Models had a tab of its own until the model became a chip on the
/// conversation — two doors to one room, one of them next to the window
/// controls where nothing else about the conversation lives.
pub(super) const SETUP: [Tab; 1] = [Tab::Settings];

impl Tab {
    pub(super) fn slug(self) -> &'static str {
        match self {
            Tab::Notes => "notes",
            Tab::Chat => "chat",
            Tab::Map => "map",
            Tab::Ideas => "ideas",
            Tab::Definitions => "definitions",
            Tab::Outputs => "outputs",
            Tab::Settings => "settings",
        }
    }

    pub(super) fn from_slug(slug: &str) -> Option<Self> {
        match slug {
            // An address, a saved link or one of Bubik's actions may still name
            // what these were called: Make is Outputs now, and asking the notes
            // moved into the chat's box.
            "make" => Some(Tab::Outputs),
            "ask" => Some(Tab::Chat),
            _ => TABS.into_iter().find(|tab| tab.slug() == slug),
        }
    }

    /// What this place is called, in the app's own language.
    pub(super) fn name(self) -> String {
        t(&format!("tab_{}", self.slug()))
    }
}

/// The three ways the window arranges itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    Simple,
    Advanced,
    Classic,
}

impl Layout {
    fn from_slug(slug: &str) -> Layout {
        match slug {
            "simple" => Layout::Simple,
            "advanced" => Layout::Advanced,
            _ => Layout::Classic,
        }
    }

    fn slug(self) -> &'static str {
        match self {
            Layout::Simple => "simple",
            Layout::Advanced => "advanced",
            Layout::Classic => "classic",
        }
    }

    /// The status bar's switch steps through the layouts in this order.
    pub(super) fn next(self) -> Layout {
        match self {
            Layout::Simple => Layout::Advanced,
            Layout::Advanced => Layout::Classic,
            Layout::Classic => Layout::Simple,
        }
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Layout::Simple => "Simple",
            Layout::Advanced => "Tryptich",
            Layout::Classic => "Classic",
        }
    }
}

/// A half of the workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Right,
    Center,
}

/// Where a file opens over whatever tab you were on.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Deep {
    Idea(i64),
    /// `flash` is set when this was reached by clicking an idea's quote: the
    /// transcript goes to those words and pulses them, rather than opening at
    /// the top and leaving them to be found.
    Conversation {
        id: i64,
        flash: Option<i64>,
        quote: Option<String>,
    },
}

impl Deep {
    fn kind(&self) -> &'static str {
        match self {
            Deep::Idea(_) => "idea",
            Deep::Conversation { .. } => "conversation",
        }
    }

    fn id(&self) -> i64 {
        match self {
            Deep::Idea(id) | Deep::Conversation { id, .. } => *id,
        }
    }
}

/// What each advanced side panel holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Sides {
    pub left: Place,
    pub right: Place,
}

impl Default for Sides {
    fn default() -> Self {
        Self { left: Place::Outputs, right: Place::NoteList }
    }
}

/// Which message's delete or rewind is waiting on a confirmation — losing a
/// message is not something a stray click should be able to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TurnActionKind {
    Delete,
    Rewind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TurnAction {
    pub index: usize,
    pub kind: TurnActionKind,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct TurnMenu {
    pub x: f64,
    pub y: f64,
    /// The message's top edge, to flip the menu above it near the bottom.
    pub above: Option<f64>,
    pub index: usize,
    pub text: String,
    /// Mid-answer, or not sent yet: copying is the only thing that makes sense.
    pub copy_only: bool,
    /// Text highlighted inside the message when it was right-clicked.
    pub selected: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct HeadMenu {
    pub x: f64,
    pub y: f64,
    pub above: Option<f64>,
}

/// Filing was asked for, but the conversation points back at ideas in a folder
/// other than the one it would go into: what to do once the person has chosen.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FileWarning {
    pub folders: Vec<ForeignReference>,
    pub then: Filing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Filing {
    Done,
    New,
}

/// An answer being asked for again, or a message being said differently.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Remake {
    pub at: usize,
    pub variants: Vec<Variant>,
    pub before: Vec<Turn>,
    pub user: bool,
}

/// The exchange currently in flight or being read aloud, so a barge-in can find
/// its way back to before it happened.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Exchange {
    pub index: usize,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct VoicePrompt {
    pub turn: usize,
    pub mb: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum VoiceKind {
    System,
    Neural,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Annotation {
    pub title: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ReadTrouble {
    pub session: i64,
    pub error: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PanelDrag {
    pub kind: Place,
    pub x: f64,
    pub y: f64,
    pub over: Option<Side>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DragStart {
    kind: Place,
    x: f64,
    y: f64,
    moved: bool,
}

/// The window as it was before the last swap, so swapping it back is one click.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SwapBack {
    sides: Sides,
    center: Option<Place>,
}

fn tab_from_hash() -> Tab {
    let raw = hash_parts();
    let raw: Vec<&str> = raw.iter().map(String::as_str).collect();
    match raw.first().copied().unwrap_or("") {
        "idea" => Tab::Ideas,
        // Conversations folded into Think — old links land there.
        "conversation" | "said" => Tab::Chat,
        // The book moved into Make, which is Outputs now.
        "book" => Tab::Outputs,
        // The window opens on the notes: nothing in the address says otherwise.
        other => Tab::from_slug(other).unwrap_or(Tab::Notes),
    }
}

fn deep_from_hash() -> Option<Deep> {
    let parts = hash_parts();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    if parts.len() != 2 {
        return None;
    }
    let id: i64 = parts[1].parse().ok()?;
    match parts[0] {
        "idea" => Some(Deep::Idea(id)),
        "conversation" => Some(Deep::Conversation { id, flash: None, quote: None }),
        _ => None,
    }
}

/// The hash without its `#` and leading slash, split into parts.
fn hash_parts() -> Vec<String> {
    let raw = window()
        .location()
        .hash()
        .unwrap_or_default()
        .trim_start_matches('#')
        .trim_start_matches('/')
        .to_string();
    raw.split('/').filter(|p| !p.is_empty()).map(str::to_string).collect()
}

fn load_sides() -> Sides {
    let all = PLACES.into_iter().chain(BINS).collect::<Vec<_>>();
    let survived = local::stored(SIDES_KEY).and_then(|raw| {
        let json: serde_json::Value = serde_json::from_str(&raw).ok()?;
        let left = Place::from_slug(json.get("left")?.as_str()?)?;
        let right = Place::from_slug(json.get("right")?.as_str()?)?;
        Some(Sides { left, right })
    });
    // Chat can be docked within a session, but is not restored across a reload:
    // a docked chat implies a non-null centre, which is not remembered, and
    // reloading would otherwise draw the conversation twice.
    match survived {
        Some(s)
            if all.contains(&s.left)
                && all.contains(&s.right)
                && s.left != s.right
                && s.left != Place::Chat
                && s.right != Place::Chat
                && s.left != Place::Notes
                && s.right != Place::Notes =>
        {
            s
        }
        _ => Sides::default(),
    }
}

fn save_sides(sides: Sides) {
    let json = serde_json::json!({ "left": sides.left.slug(), "right": sides.right.slug() });
    local::store(SIDES_KEY, &json.to_string());
}

/// Everything the window holds.
///
/// Copy, because every field is a handle: a closure that needs the window can
/// take one without any question of who owns it, which is most of what makes
/// this file readable.
#[derive(Clone, Copy)]
pub(super) struct Shell {
    // ── the conversation ────────────────────────────────────────────────────
    pub turns: RwSignal<Vec<Turn>>,
    pub draft: RwSignal<String>,
    pub suggestion: RwSignal<String>,
    pub streaming: RwSignal<bool>,
    pub answering: RwSignal<Option<usize>>,
    pub thinking: RwSignal<bool>,
    pub thought_chars: RwSignal<usize>,
    pub receiving: RwSignal<bool>,
    pub provider: RwSignal<Option<Selected>>,
    pub waiting_mcp: RwSignal<bool>,
    pub model_checked: RwSignal<bool>,
    pub error: RwSignal<Option<String>>,
    pub ending: RwSignal<bool>,
    pub show_timing: RwSignal<bool>,
    pub chat_no: RwSignal<i64>,
    /// The conversation this launch filed from the journal, for "Resume".
    pub recovered: StoredValue<Option<i64>>,
    /// Where the last run left the window, read before this one writes over it.
    pub left_behind: StoredValue<left_off::Left>,
    pub resumed: RwSignal<Option<SessionSummary>>,
    pub annotation: RwSignal<Option<Annotation>>,
    pub opening: RwSignal<Option<i64>>,
    pub rail_version: RwSignal<usize>,
    pub wait_tick: RwSignal<usize>,
    /// What the composer's box does with what is sent: say it in the
    /// conversation, ask about the open note, or change that note. Kept while the
    /// person moves between conversations; never remembered, so every start is a
    /// chat.
    pub mode: RwSignal<ChatMode>,
    /// The model is changing the note; another instruction waits.
    pub editing_note: RwSignal<bool>,
    /// The note attached to the chat for the person because it is open in Ask,
    /// if there is one: the chip above the box marks it. See
    /// `shared::chat_context`.
    pub auto_note: RwSignal<Option<i64>>,

    // ── where you are ───────────────────────────────────────────────────────
    pub view: RwSignal<Tab>,
    pub deep: RwSignal<Option<Deep>>,
    pub layout: RwSignal<Layout>,
    pub advanced_swap: RwSignal<bool>,
    pub expanded: RwSignal<Option<Side>>,
    pub popup: RwSignal<Option<Place>>,
    pub center_place: RwSignal<Option<Place>>,
    /// The note the editor shows. Anything that lists notes sets it; the editor
    /// follows, and sets it back to `None` when the note has gone.
    pub open_note: RwSignal<Option<i64>>,
    pub sides: RwSignal<Sides>,
    pub panel_drag: RwSignal<Option<PanelDrag>>,

    // ── filing and folders ──────────────────────────────────────────────────
    pub folder_id: RwSignal<i64>,
    pub folder_name: RwSignal<String>,
    pub picking_folder: RwSignal<bool>,
    pub folder_anchor: RwSignal<Option<Anchor>>,
    pub file_warning: RwSignal<Option<FileWarning>>,

    // ── reading the queue ───────────────────────────────────────────────────
    pub digesting: RwSignal<Option<ExtractionProgress>>,
    pub digest_busy: RwSignal<bool>,
    pub show_queue: RwSignal<bool>,
    pub show_archive: RwSignal<bool>,
    pub show_trash: RwSignal<bool>,
    pub show_review: RwSignal<bool>,
    pub review_count: RwSignal<usize>,
    /// Everything being downloaded, paused or failed, as the backend lists it.
    /// Held here so the top bar can show a badge with the sheet closed.
    pub downloads: RwSignal<Vec<DownloadItem>>,
    pub show_downloads: RwSignal<bool>,
    pub read_trouble: RwSignal<Option<ReadTrouble>>,
    pub wire_flash: RwSignal<bool>,
    pub show_wire: RwSignal<bool>,

    /// What the Outputs place is making, so its progress follows you around.
    pub making: RwSignal<Option<Making>>,

    // ── sheets and overlays ─────────────────────────────────────────────────
    pub show_models: RwSignal<bool>,
    pub models_source: RwSignal<Option<Source>>,
    pub first_run: RwSignal<bool>,
    /// The reminder that the work was saved is up.
    pub crash_notice: RwSignal<bool>,
    pub show_credits: RwSignal<bool>,
    pub credits: RwSignal<Option<RouterCredits>>,
    pub turn_action: RwSignal<Option<TurnAction>>,
    pub turn_menu: RwSignal<Option<TurnMenu>>,
    pub head_menu: RwSignal<Option<HeadMenu>>,
    pub head_rename: RwSignal<Option<String>>,
    pub head_moving: RwSignal<Option<i64>>,
    pub forking: RwSignal<Option<usize>>,

    // ── voice ───────────────────────────────────────────────────────────────
    pub voice_setting: RwSignal<bool>,
    pub voice_kind: RwSignal<VoiceKind>,
    pub call_mode: RwSignal<bool>,
    pub neural_ready: RwSignal<bool>,
    pub hearing: RwSignal<bool>,
    pub heard_text: RwSignal<String>,
    pub sending_in: RwSignal<Option<f64>>,
    pub held: RwSignal<bool>,
    pub call_silence: RwSignal<f64>,
    pub read_progress: RwSignal<Option<f64>>,
    pub talking: RwSignal<bool>,
    pub mic_timeout: RwSignal<f64>,
    pub reasoning_on: RwSignal<bool>,
    pub reasoning_auto: RwSignal<bool>,
    pub reading_turn: RwSignal<Option<usize>>,
    pub read_loading: RwSignal<bool>,
    pub voice_prompt: RwSignal<Option<VoicePrompt>>,
    pub voice_fetch: RwSignal<Option<f64>>,

    // ── what the loops read, rather than what the screen draws ──────────────
    pub failed: StoredValue<Option<String>>,
    pub heard: StoredValue<String>,
    pub quiet: StoredValue<Option<i32>>,
    pub pending_speech: StoredValue<String>,
    pub raw_reply: StoredValue<String>,
    pub streaming_ref: StoredValue<bool>,
    pub queued_ref: StoredValue<bool>,
    pub active_exchange: StoredValue<Option<Exchange>>,
    pub interrupted: StoredValue<bool>,
    pub exchange: StoredValue<u32>,
    pub remake: StoredValue<Option<Remake>>,
    pub sent_forks: StoredValue<String>,
    pub last_chunk: StoredValue<f64>,
    pub first_chunk: StoredValue<bool>,
    pub voice_on: StoredValue<bool>,
    pub drag_start: StoredValue<Option<DragStart>>,
    pub swap_back: StoredValue<Option<SwapBack>>,
    pub queued_loaded: StoredValue<bool>,
    pub draft_loaded: StoredValue<bool>,
    pub credits_read: StoredValue<f64>,
    pub opening_ref: StoredValue<bool>,
    /// What the open-note-as-context logic remembers between two looks.
    pub context: StoredValue<Context>,
    /// Set while this window is changing what is attached, so the event that
    /// raises is not taken for the person's own doing.
    pub context_own: StoredValue<bool>,
    /// Looks waiting their turn, and whether one is under way.
    pub context_queue: StoredValue<Vec<Why>>,
    pub context_busy: StoredValue<bool>,

    pub input: NodeRef<html::Textarea>,
    pub end: NodeRef<html::Div>,

    // ── the shapes the ported components want ───────────────────────────────
    pub folder_sig: Memo<Option<i64>>,
    pub resumed_id: Memo<Option<i64>>,
    pub open_id: Memo<Option<i64>>,
    pub opening_now: Signal<bool>,
    pub local_model: Memo<bool>,
    pub pending_read: Memo<i64>,
    pub digest_running: Memo<bool>,
    pub open_queue: Callback<()>,
    pub open_conversation: Callback<(i64, String)>,
    pub undo: StoredValue<Arc<dyn Fn(&web_sys::KeyboardEvent) -> bool + Send + Sync>>,
}

impl Shell {
    pub(super) fn new() -> Self {
        init_language();
        let turns = RwSignal::new(Vec::<Turn>::new());
        let draft = crate::shared::hooks::use_remembered_text(Signal::stored(
            "draft.chat".to_string(),
        ));
        let undo: Arc<dyn Fn(&web_sys::KeyboardEvent) -> bool + Send + Sync> =
            Arc::new(crate::shared::hooks::use_undoable(draft));
        let folder_id = RwSignal::new(ROOT_FOLDER);
        let resumed = RwSignal::new(None::<SessionSummary>);
        let opening = RwSignal::new(None::<i64>);
        let provider = RwSignal::new(None::<Selected>);
        let digesting = RwSignal::new(None::<ExtractionProgress>);
        let show_queue = RwSignal::new(false);
        let deep = RwSignal::new(deep_from_hash());
        let folder_sig = Memo::new(move |_| Some(folder_id.get()));
        let resumed_id = Memo::new(move |_| resumed.get().map(|s| s.id));
        let local_model = Memo::new(move |_| {
            provider
                .get()
                .map(|p| matches!(p.kind.as_str(), "ollama" | "lmstudio" | "embedded"))
                .unwrap_or(false)
        });
        let pending_read = Memo::new(move |_| digesting.get().map(|d| d.pending).unwrap_or(0));
        let digest_running =
            Memo::new(move |_| digesting.get().map(|d| d.running.is_some()).unwrap_or(false));
        let open_id = Memo::new(move |_| {
            if let Some(open) = opening.get() {
                return Some(open);
            }
            if turns.with(|t| t.is_empty()) {
                return None;
            }
            resumed.get().map(|s| s.id)
        });

        let sh = Self {
            turns,
            draft,
            suggestion: RwSignal::new(String::new()),
            streaming: RwSignal::new(false),
            answering: RwSignal::new(None),
            thinking: RwSignal::new(false),
            thought_chars: RwSignal::new(0),
            receiving: RwSignal::new(false),
            provider,
            waiting_mcp: RwSignal::new(false),
            model_checked: RwSignal::new(false),
            error: RwSignal::new(None),
            ending: RwSignal::new(false),
            show_timing: RwSignal::new(false),
            chat_no: RwSignal::new(crate::components::quick_tune::next_chat_number()),
            recovered: StoredValue::new(None),
            left_behind: StoredValue::new(left_off::left_behind()),
            resumed,
            annotation: RwSignal::new(None),
            opening,
            rail_version: RwSignal::new(0),
            wait_tick: RwSignal::new(0),
            mode: RwSignal::new(ChatMode::default()),
            editing_note: RwSignal::new(false),
            auto_note: RwSignal::new(None),

            view: RwSignal::new(tab_from_hash()),
            deep,
            layout: RwSignal::new(Layout::Classic),
            advanced_swap: RwSignal::new(false),
            expanded: RwSignal::new(None),
            popup: RwSignal::new(None),
            // Notes is home: the middle starts on it, and the chat is one click away.
            center_place: RwSignal::new(Some(Place::Notes)),
            open_note: RwSignal::new(None),
            sides: RwSignal::new(load_sides()),
            panel_drag: RwSignal::new(None),

            folder_id,
            folder_name: RwSignal::new("Root".to_string()),
            picking_folder: RwSignal::new(false),
            folder_anchor: RwSignal::new(None),
            file_warning: RwSignal::new(None),

            digesting,
            digest_busy: RwSignal::new(false),
            show_queue,
            show_archive: RwSignal::new(false),
            show_trash: RwSignal::new(false),
            show_review: RwSignal::new(false),
            review_count: RwSignal::new(0),
            downloads: RwSignal::new(Vec::new()),
            show_downloads: RwSignal::new(false),
            read_trouble: RwSignal::new(None),
            wire_flash: RwSignal::new(false),
            show_wire: RwSignal::new(false),

            making: RwSignal::new(get_making()),

            show_models: RwSignal::new(false),
            models_source: RwSignal::new(None),
            first_run: RwSignal::new(false),
            crash_notice: RwSignal::new(false),
            show_credits: RwSignal::new(false),
            credits: RwSignal::new(None),
            turn_action: RwSignal::new(None),
            turn_menu: RwSignal::new(None),
            head_menu: RwSignal::new(None),
            head_rename: RwSignal::new(None),
            head_moving: RwSignal::new(None),
            forking: RwSignal::new(None),

            voice_setting: RwSignal::new(false),
            voice_kind: RwSignal::new(VoiceKind::System),
            call_mode: RwSignal::new(false),
            neural_ready: RwSignal::new(false),
            hearing: RwSignal::new(false),
            heard_text: RwSignal::new(String::new()),
            sending_in: RwSignal::new(None),
            held: RwSignal::new(false),
            call_silence: RwSignal::new(5.0),
            read_progress: RwSignal::new(None),
            talking: RwSignal::new(false),
            mic_timeout: RwSignal::new(0.0),
            reasoning_on: RwSignal::new(false),
            reasoning_auto: RwSignal::new(false),
            reading_turn: RwSignal::new(None),
            read_loading: RwSignal::new(false),
            voice_prompt: RwSignal::new(None),
            voice_fetch: RwSignal::new(None),

            failed: StoredValue::new(None),
            heard: StoredValue::new(String::new()),
            quiet: StoredValue::new(None),
            pending_speech: StoredValue::new(String::new()),
            raw_reply: StoredValue::new(String::new()),
            streaming_ref: StoredValue::new(false),
            queued_ref: StoredValue::new(false),
            active_exchange: StoredValue::new(None),
            interrupted: StoredValue::new(false),
            exchange: StoredValue::new(0),
            remake: StoredValue::new(None),
            sent_forks: StoredValue::new("[]".to_string()),
            last_chunk: StoredValue::new(0.0),
            first_chunk: StoredValue::new(false),
            voice_on: StoredValue::new(false),
            drag_start: StoredValue::new(None),
            swap_back: StoredValue::new(None),
            queued_loaded: StoredValue::new(false),
            draft_loaded: StoredValue::new(false),
            credits_read: StoredValue::new(0.0),
            opening_ref: StoredValue::new(false),
            context: StoredValue::new(Context::default()),
            context_own: StoredValue::new(false),
            context_queue: StoredValue::new(Vec::new()),
            context_busy: StoredValue::new(false),

            input: NodeRef::new(),
            end: NodeRef::new(),

            folder_sig,
            resumed_id,
            open_id,
            opening_now: Signal::derive(move || opening.get().is_some()),
            local_model,
            pending_read,
            digest_running,
            // The map is made from notes, so what waits to be read is the notes'
            // words not yet mapped. Opening the page is the person asking to map
            // and read, so the folder's notes are mapped first (no model is
            // called: that is the read this page then confirms) and the page
            // lists what that put on the list.
            open_queue: Callback::new(move |()| {
                let folder = folder_id.get_untracked();
                leptos::task::spawn_local(async move {
                    let _ = map_notes(Some(folder)).await;
                    let _ = show_queue.try_set(true);
                });
            }),
            // The recall hover card, deep inside a reply, links to the
            // conversation its quote came from.
            open_conversation: Callback::new(move |(id, quote): (i64, String)| {
                deep.set(Some(Deep::Conversation {
                    id,
                    flash: None,
                    quote: (!quote.is_empty()).then_some(quote),
                }));
            }),
            undo: StoredValue::new(undo),
        };
        sh.load_once();
        sh.install_effects();
        sh
    }

    // ── what happens once, on the way in ────────────────────────────────────

    fn load_once(self) {
        self.load_queued();
        self.load_draft();
        self.keep_window();
        self.follow_settings();
        self.follow_categories();
        self.follow_progress();
        self.follow_messages();
        self.follow_helper();
        self.follow_document();
        self.follow_open_note();
        self.read_credits();
        let sh = self.clone();
        leptos::task::spawn_local(async move {
            if let Ok(id) = current_folder().await {
                sh.folder_id.set(id);
            }
        });
        let sh = self.clone();
        leptos::task::spawn_local(async move {
            sh.recheck().await;
            if let Ok(s) = get_settings().await {
                sh.call_silence.set(s.call_silence_seconds);
            }
        });
    }

    /// Messages written with no model to answer them. Kept in local storage so
    /// a restart before a model turns up does not lose them.
    fn load_queued(self) {
        let saved: Vec<String> = local::stored(QUEUED_KEY)
            .and_then(|raw| serde_json::from_str::<Vec<serde_json::Value>>(&raw).ok())
            .map(|v| {
                v.into_iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect::<Vec<String>>()
            })
            .unwrap_or_default()
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect();
        if !saved.is_empty() {
            // Only into a window that has none on screen. This runs again on a
            // remount, and appending each time doubled the queue — then saved
            // the doubled one, to be doubled again.
            self.turns.update(|t| {
                if t.iter().any(|x| x.queued) {
                    return;
                }
                for content in saved {
                    t.push(Turn { role: "user".into(), content, queued: true, ..Default::default() });
                }
            });
        }
        self.queued_loaded.set_value(true);
    }

    /// What is typed and not yet sent is kept as it is typed: in the browser's
    /// storage on every keystroke, and on disk a moment after typing stops. A
    /// crash, a kill or a power cut then costs nothing that was written down.
    fn load_draft(self) {
        let sh = self.clone();
        leptos::task::spawn_local(async move {
            let saved = load_draft().await.unwrap_or_default();
            let recovered = recovered_session().await.unwrap_or(None);
            let local_copy = local::stored(DRAFT_KEY).unwrap_or_default();
            let text = if saved.is_empty() { local_copy } else { saved };
            if !text.is_empty() {
                sh.draft.update(|d| {
                    if d.is_empty() {
                        *d = text;
                    }
                });
            }
            sh.recovered.set_value(recovered);
            sh.draft_loaded.set_value(true);
            // A closure nobody asked for leaves its mark, a conversation still
            // open, or both. The setting can ask to stay quiet about it.
            let crashed = startup_crash().await.unwrap_or(None).is_some();
            if (crashed || recovered.is_some())
                && get_settings().await.map_or(true, |s| s.show_crash_notice)
            {
                sh.crash_notice.set(true);
            }
        });
    }

    /// The saved theme, the layout, the voice, and every change after it.
    fn follow_settings(self) {
        // Apply the saved theme before anything is looked at.
        leptos::task::spawn_local(async {
            if let Ok(s) = get_settings().await {
                apply_theme(&s.theme);
                apply_accent(&s.accent);
                apply_ai_tint(s.ai_tint_kept);
                apply_markers(s.show_markers);
                apply_ui_scale(s.ui_scale);
            }
        });
        // One live copy for the whole window: the same question asked by a
        // hundred screens is a hundred copies of one answer.
        let live = live_settings();
        let sh2 = self.clone();
        Effect::new(move |_| {
            let Some(s) = live.get() else { return };
            apply_ai_tint(s.ai_tint_kept);
            apply_markers(s.show_markers);
            sh2.show_timing.set(s.show_timing);
            sh2.reasoning_on.set(s.reasoning);
            sh2.reasoning_auto.set(s.reasoning_auto);
            sh2.call_silence.set(s.call_silence_seconds);
            sh2.mic_timeout.set(s.mic_timeout_seconds);
            sh2.voice_setting.set(s.voice != "off");
            sh2.voice_kind.set(if s.voice == "neural" { VoiceKind::Neural } else { VoiceKind::System });
            sh2.layout.set(Layout::from_slug(&s.layout));
            sh2.advanced_swap.set(s.advanced_swap);
            // Deliberately not restored. A call is something you start, not a
            // preference — and restoring it opened the microphone and covered
            // the screen with the call view before anyone had asked for either.
            if !picks_pending() {
                let sh3 = sh2.clone();
                leptos::task::spawn_local(async move {
                    if let Ok(a) = active_models().await {
                        if !picks_pending() {
                            sh3.provider.set(a.chat);
                        }
                    }
                });
            }
        });
        // A model chosen on the Models page arrives as an event before the
        // backend has confirmed it.
        let sh3 = self.clone();
        Effect::new(move |_| {
            if sh3.provider.get().is_some() {
                sh3.waiting_mcp.set(false);
            }
        });
    }

    fn follow_categories(self) {
        // Categories are cached by conversation, and a deleted one used to
        // leave its category behind. Clear what earlier deletes stranded.
        leptos::task::spawn_local(async move {
            if let Ok(all) = list_sessions(None).await {
                prune_categories(&all.iter().map(|s| s.id).collect());
            }
        });
        leptos::task::spawn_local(async move {
            if let Ok(k) = category_kinds().await {
                sync_catalog(Catalog {
                    hidden: k.hidden,
                    custom: k.custom.into_iter().map(|m| m.name).collect(),
                });
            }
        });
        // The category picker's New and Edit go to the categories table in
        // Settings.
        let view = self.view;
        let deep = self.deep;
        on_bus!(OPEN_CATEGORY_MANAGER, move |_: bool| {
            deep.set(None);
            view.set(Tab::Settings);
        });
    }

    /// Extraction runs in the background after Done, so the notice has to live
    /// outside the Ideas tab — otherwise the work is invisible from where you
    /// are.
    fn follow_progress(self) {
        let seen = StoredValue::new(String::new());
        let sh = self.clone();
        leptos::task::spawn_local(async move {
            if let Ok(p) = extraction_progress().await {
                // What was already broken when the window opened is not news:
                // remember it so only a failure that lands while you are here
                // raises a flag.
                seen.set_value(trouble_signature(&p));
                sh.digesting.set(Some(p));
            }
        });
        let warned: Rc<std::cell::RefCell<std::collections::HashSet<i64>>> =
            Rc::new(std::cell::RefCell::new(std::collections::HashSet::new()));
        let at = Cell::new(None::<i64>);
        let sh = self.clone();
        listen_scoped(EXTRACTION_PROGRESS, move |p: ExtractionProgress| {
            keep_progress(sh.digesting, p.clone());
            let sig = trouble_signature(&p);
            if seen.get_value() != sig {
                seen.set_value(sig.clone());
                if !sig.is_empty() {
                    if let Some(last) = &p.last {
                        if let Some(error) = &last.error {
                            sh.read_trouble.set(Some(ReadTrouble {
                                session: last.session_id,
                                error: error.clone(),
                            }));
                            sh.wire_flash.set(true);
                        }
                    }
                }
            }
            let on = p.running.as_ref().map(|r| r.session_id);
            if at.get() == on {
                return;
            }
            at.set(on);
            // A read the provider refused for what the conversation says fails
            // the same way every retry, so it is said once, loudly, rather than
            // left as a line in the Queue nobody has open.
            let warned = warned.clone();
            leptos::task::spawn_local(async move {
                if let Ok(trouble) = extraction_trouble().await {
                    for t in trouble {
                        if warned.borrow().contains(&t.session_id)
                            || !t.error.contains(CONTENT_REFUSED)
                        {
                            continue;
                        }
                        warned.borrow_mut().insert(t.session_id);
                        let name = if t.title.is_empty() {
                            format!("Conversation {}", t.session_id)
                        } else {
                            t.title.clone()
                        };
                        warn(format!(
                            "The model refused to read \"{name}\". Its provider filters some \
                             content — read this one with a different model."
                        ));
                    }
                }
            });
        });
        let sh = self.clone();
        on_ideas_changed(move || {
            let sh = sh.clone();
            leptos::task::spawn_local(async move {
                if let Ok(p) = extraction_progress().await {
                    sh.digesting.set(Some(p));
                }
            });
        });
        // Deliberately not auto-dismissed. It used to vanish after six seconds,
        // which is roughly when extraction is still running and the result the
        // person is waiting for has not arrived yet. It clears when they start
        // talking again instead.
    }

    /// The messages the backend sends, and the ones the window sends itself.
    fn follow_messages(self) {
        // A conversation was archived — by Done, by the rail, or by the idle
        // timer: nothing from it is carried over.
        let sh = self.clone();
        listen_scoped::<chat::Archived>(chat::SESSION_ARCHIVED, move |_| {
            sh.turns.update(|t| t.retain(|x| x.queued));
            sh.reading_turn.set(None);
            sh.turn_menu.set(None);
            sh.error.set(None);
            sh.resumed.set(None);
            sh.head_rename.set(None);
            sh.annotation.set(None);
            sh.chat_no.set(crate::components::quick_tune::next_chat_number());
            let sh = sh.clone();
            leptos::task::spawn_local(async move {
                if let Ok(p) = extraction_progress().await {
                    sh.digesting.set(Some(p));
                }
            });
        });
        // The backend names a fresh conversation as it is being had; here so
        // the window shows the working title before it is filed.
        let sh = self.clone();
        listen_scoped::<chat::SessionAnnotation>(chat::SESSION_ANNOTATION, move |a| {
            if a.title.is_some() {
                sh.annotation.set(Some(Annotation { title: a.title.clone() }));
            }
        });
        // Sessions can also end without the user doing anything.
        let talking = self.talking;
        on_bus!(SPEAKING, move |on: bool| talking.set(on));
        // What the Outputs place is making, wherever you are.
        let making = self.making;
        on_bus!(MAKING_CHANGED, move |m: Option<Making>| making.set(m));
        // The Review badge follows the engine without the sheet being open.
        let sh = self.clone();
        refresh_review(sh.clone());
        listen_scoped::<serde_json::Value>(REVIEW_CHANGED, move |_| refresh_review(sh.clone()));
        // A model picked on the Models page, shown before the backend has
        // confirmed it.
        let sh = self.clone();
        local::listen_dom(&window(), crate::components::models::MODEL_PICKED, None, move |ev| {
            let ev: web_sys::CustomEvent = ev.unchecked_into();
            let detail = js_sys::Reflect::get(ev.as_ref(), &"detail".into()).unwrap_or(JsValue::NULL);
            if detail.is_null() || detail.is_undefined() {
                return;
            }
            if js_sys::Reflect::has(&detail, &"waiting".into()).unwrap_or(false) {
                sh.provider.set(None);
                sh.waiting_mcp.set(true);
                return;
            }
            let kind = js_sys::Reflect::get(&detail, &"kind".into()).ok().and_then(|v| v.as_string());
            let label = js_sys::Reflect::get(&detail, &"label".into()).ok().and_then(|v| v.as_string());
            let model = js_sys::Reflect::get(&detail, &"model".into()).ok().and_then(|v| v.as_string());
            if let (Some(kind), Some(label), Some(model)) = (kind, label, model) {
                sh.provider.set(Some(Selected { kind, label, model }));
                sh.waiting_mcp.set(false);
            }
        });
        // The downloaded voice: how far the download has got, while it runs.
        let voice_fetch = self.voice_fetch;
        listen_scoped::<Download>(VOICE_DOWNLOAD, move |p| {
            let share = p.received / if p.total == 0.0 { 1.0 } else { p.total };
            voice_fetch.set(Some((share * 100.0).round()));
        });
        // Every download, for the top bar's badge and the downloads sheet. The
        // list is asked for once, for one already running when the window
        // opened; the event carries it from then on.
        let downloads = self.downloads;
        let heard = StoredValue::new(false);
        listen_scoped::<Vec<DownloadItem>>(DOWNLOADS_CHANGED, move |list| {
            heard.set_value(true);
            let _ = downloads.try_set(list);
        });
        leptos::task::spawn_local(async move {
            if let Ok(list) = list_downloads().await {
                if !heard.try_get_value().unwrap_or(true) {
                    let _ = downloads.try_set(list);
                }
            }
        });
        // On arrival and every few minutes: the credit figure is read ahead so
        // the dollar button opens at once.
        let sh = self.clone();
        Effect::new(move |_| {
            if sh.provider.get().map(|p| p.kind != "openrouter").unwrap_or(true) {
                return;
            }
            sh.clone().read_credits();
            let sh = sh.clone();
            let id = every(5 * 60 * 1000, move || sh.clone().read_credits());
            on_cleanup(move || stop_interval(id));
        });
        // The model arriving (an agent took the job, say) ends the wait, and a
        // call reads with the downloaded voice whenever it is there.
        let sh = self.clone();
        Effect::new(move |_| {
            if sh.call_mode.get() {
                let sh = sh.clone();
                leptos::task::spawn_local(async move {
                    sh.neural_ready.set(downloaded_voice_ready().await);
                });
            }
        });
    }

    /// Bubik drives the parts of the window only the shell holds.
    fn follow_helper(self) {
        let sh = self.clone();
        on_bus!(HELPER_UI, move |d: HelperUi| {
            let sh = sh.clone();
            leptos::task::spawn_local(async move { sh.helper_ui(d).await });
        });
    }

    /// In Ask, the open note is the chat's context: what is attached to the chat
    /// follows the page. The rules are `shared::chat_context`; this is what
    /// makes the things that can change the answer look again, and one at a
    /// time.
    fn follow_open_note(self) {
        // The page changed or closed, or the mode did.
        let sh = self.clone();
        Effect::new(move |was: Option<ChatMode>| {
            let _ = sh.open_note.get();
            let mode = sh.mode.get();
            // Picking Ask is asking for the page, even one taken off before.
            if mode == ChatMode::Ask && was.is_some_and(|w| w != mode) {
                sh.context.update_value(|c| c.off = None);
            }
            leptos::task::spawn_local(async move { sh.sync_context(Why::Opened).await });
            mode
        });
        // A conversation was filed, which starts the next with nothing attached.
        let sh = self.clone();
        Effect::new(move |_| {
            let _ = sh.rail_version.get();
            let sh = sh.clone();
            leptos::task::spawn_local(async move { sh.sync_context(Why::Filed).await });
        });
        // Something else changed what is attached: the chip's cross, or a
        // reading's "Answer in chat". What this window did itself is not that.
        let sh = self.clone();
        on_bus!(CHAT_NOTES_CHANGED, move |()| {
            if sh.context_own.get_value() {
                return;
            }
            let sh = sh.clone();
            leptos::task::spawn_local(async move { sh.sync_context(Why::Foreign).await });
        });
    }

    /// Look at what is attached to the chat and bring it in line with the open
    /// note. Looks are taken in turn: two at once would each read what the
    /// backend held before the other had changed it.
    pub(super) async fn sync_context(self, why: Why) {
        self.context_queue.update_value(|q| {
            if q.last() != Some(&why) {
                q.push(why);
            }
        });
        if self.context_busy.get_value() {
            return;
        }
        self.context_busy.set_value(true);
        loop {
            let next = self.context_queue.try_update_value(|q| {
                (!q.is_empty()).then(|| q.remove(0))
            });
            let Some(Some(why)) = next else { break };
            self.clone().look_at_context(why).await;
        }
        self.context_busy.set_value(false);
    }

    async fn look_at_context(self, why: Why) {
        let Ok(list) = chat_notes().await else { return };
        let attached: Vec<i64> = list.into_iter().map(|n| n.id).collect();
        // Only Ask hands the model the page: to Chat and Edit none is open.
        let open = (self.mode.get_untracked() == ChatMode::Ask)
            .then(|| self.open_note.get_untracked())
            .flatten();
        let plan = follow(self.context.get_value(), why, open, &attached);
        self.context.set_value(plan.context);
        self.auto_note.set(plan.context.auto);
        match plan.attach {
            Some(ids) => {
                self.context_own.set_value(true);
                let done = set_chat_notes(&ids).await;
                self.context_own.set_value(false);
                if done.is_err() {
                    // Nothing was attached, so nothing is ours.
                    self.context.update_value(|c| c.auto = None);
                    self.auto_note.set(None);
                }
            }
            // The backend lost its notes with the conversation that held them;
            // the chip is told, since nothing else will.
            None if why == Why::Filed => {
                self.context_own.set_value(true);
                CHAT_NOTES_CHANGED.with(|b| b.emit(()));
                self.context_own.set_value(false);
            }
            None => {}
        }
    }

    /// The window's own edges: no native context menu, the address bar in
    /// step, and the deferral of a drag, which needs the document.
    fn follow_document(self) {
        // No native context menu anywhere in the app by default — only the
        // places that build their own (a message, a conversation, an idea) show
        // one, and those already call preventDefault themselves before this
        // ever runs.
        local::listen_dom(&document(), "contextmenu", None, |ev| ev.prevent_default());
        // Keep the hash in step, and follow it when the user goes back.
        let sh = self.clone();
        Effect::new(move |_| {
            let want = match sh.deep.get() {
                Some(deep) => format!("{}/{}", deep.kind(), deep.id()),
                None => sh.view.get().slug().to_string(),
            };
            let now = hash_parts().join("/");
            if now != want {
                let _ = window().location().set_hash(&want);
            }
        });
        let view = self.view;
        let deep = self.deep;
        local::listen_dom(&window(), "hashchange", None, move |_| {
            let d = deep_from_hash();
            deep.set(d.clone());
            // A file's address says nothing about the tab under it — a
            // conversation opened from the map is still over the map.
            if d.is_none() {
                view.set(tab_from_hash());
            }
        });
        // The recall hover card links to the conversation its quote came from.
        let deep = self.deep;
        on_bus!(crate::components::markdown::OPEN_CONVERSATION, move |(id, flash): (i64, Option<i64>)| {
            deep.set(Some(Deep::Conversation { id, flash, quote: None }));
        });
        // The log of what was mapped of a note says "Open the note".
        let sh = self.clone();
        on_bus!(crate::shared::notes::OPEN_NOTE, move |id: i64| sh.show_note(id));
        let layout = self.layout;
        Effect::new(move |_| {
            if let Some(root) = document().document_element() {
                // Classic's palette keys off the root, where the themes' does.
                let _ = root.set_attribute("data-layout", layout.get().slug());
            }
        });
    }

    // ── the effects that follow the screen ──────────────────────────────────

    fn install_effects(self) {
        // Read live inside the streaming loop. Stopping the automatic reading
        // from the sound button turns the setting off, and that has to take
        // effect on the next chunk — a captured copy would keep the loop
        // reading out sentences the moment after the stop.
        let sh = self.clone();
        Effect::new(move |_| {
            sh.voice_on.set_value(sh.voice_setting.get() || sh.call_mode.get());
        });

        // The tabs change with the layout, and a window resize is not the only
        // thing that can crowd them under the model chip.
        Effect::new(move |_| {
            let _ = self.layout.get();
            let _ = self.view.get();
            fit_topbar();
        });

        // Another folder is another set of notes: the one that was open is not
        // in it, and the editor opens that folder's newest instead.
        Effect::new(move |before: Option<i64>| {
            let now = self.folder_id.get();
            if before.is_some_and(|b| b != now) {
                self.open_note.set(None);
            }
            now
        });

        // The folder scopes the map and the ideas as much as the conversation.
        let sh = self.clone();
        Effect::new(move |_| {
            let id = sh.folder_id.get();
            let _ = sh.picking_folder.get();
            let sh = sh.clone();
            leptos::task::spawn_local(async move {
                if let Ok(fs) = list_folders().await {
                    let name = fs.iter().find(|f| f.id == id).map(|f| f.name.clone());
                    sh.folder_name.set(name.unwrap_or_else(|| "Root".to_string()));
                }
            });
        });

        // The newest thing said is what the eye wants.
        let sh = self.clone();
        Effect::new(move |_| {
            let _ = sh.turns.get();
            let _ = sh.streaming.get();
            let Some(el) = sh.end.get() else { return };
            let to = web_sys::ScrollIntoViewOptions::new();
            to.set_behavior(web_sys::ScrollBehavior::Smooth);
            el.scroll_into_view_with_scroll_into_view_options(&to);
        });

        // The waiting message rotates, and a model that has gone silent is
        // let go of. A local model that has not managed a first word yet may
        // still be loading, so it gets the long bound.
        let sh = self.clone();
        Effect::new(move |_| {
            if !sh.streaming.get() {
                return;
            }
            let _ = sh.provider.get();
            let tick = sh.wait_tick;
            let a = every(3500, move || tick.update(|n| *n += 1));
            let sh2 = sh.clone();
            let b = every(1000, move || {
                let quiet = now_ms() - sh2.last_chunk.get_value();
                if quiet > crate::shared::small::QUIET_MS {
                    sh2.receiving.set(false);
                }
                let local = sh2
                    .provider
                    .get_untracked()
                    .map(|p| matches!(p.kind.as_str(), "ollama" | "lmstudio" | "embedded"))
                    .unwrap_or(false);
                let bound = if local && !sh2.first_chunk.get_value() {
                    crate::shared::small::LOADING_STALL_MS
                } else {
                    crate::shared::small::STALL_MS
                };
                if quiet > bound {
                    sh2.clone().give_up_waiting();
                }
            });
            on_cleanup(move || {
                stop_interval(a);
                stop_interval(b);
            });
        });

        // Deletes, rewinds and answers slotted in move the tree's turns; the
        // backend's copy of the branches follows once nothing is being written.
        let sh = self.clone();
        Effect::new(move |_| {
            if sh.streaming.get() || sh.answering.get().is_some() || sh.forking.get().is_some() {
                return;
            }
            let forks = collect_forks(&sh.turns.get().into_iter().filter(|t| !t.queued).collect::<Vec<_>>());
            let json = serde_json::to_string(&forks).unwrap_or_else(|_| "[]".into());
            if json == sh.sent_forks.get_value() {
                return;
            }
            sh.sent_forks.set_value(json);
            leptos::task::spawn_local(async move {
                let _ = set_forks(&forks, None).await;
            });
        });

        // Starting to talk again takes the countdown back: the pause was a
        // pause, not the end.
        let sh = self.clone();
        Effect::new(move |_| {
            if !sh.hearing.get() {
                return;
            }
            sh.clear_quiet();
            sh.sending_in.set(None);
            sh.held.set(false);
        });

        // Stopped again, with something waiting: start the countdown over. Not
        // done when the phrase arrives, because a phrase can land while still
        // talking.
        let sh = self.clone();
        Effect::new(move |_| {
            let _ = sh.call_silence.get();
            if sh.hearing.get() || !sh.call_mode.get() || sh.streaming.get() {
                return;
            }
            if sh.heard.get_value().trim().is_empty() || sh.held.get() {
                return;
            }
            sh.clone().arm_send();
        });

        // The countdown on screen. Its own timer rather than a value derived
        // from the send timeout, because the send has to stay exact whatever
        // the display is doing.
        let sh = self.clone();
        let ticking = Memo::new(move |_| sh.sending_in.get().is_some());
        Effect::new(move |_| {
            if !ticking.get() {
                return;
            }
            let sending_in = self.sending_in;
            let id = every(100, move || {
                sending_in.update(|s| {
                    if let Some(left) = s {
                        *left = (*left - 0.1).max(0.0);
                    }
                });
            });
            on_cleanup(move || stop_interval(id));
        });

        // How far the model has got reading, while a call waits on it.
        let sh = self.clone();
        Effect::new(move |_| {
            if !sh.call_mode.get() || !sh.streaming.get() {
                sh.read_progress.set(None);
                return;
            }
            let tick = move || {
                leptos::task::spawn_local(async move {
                    if let Ok(r) = runtime_status().await {
                        let progress = if r.phase == "reading" && r.prompt_total > 0.0 {
                            Some(r.prompt_done / r.prompt_total)
                        } else if r.phase == "writing" {
                            Some(1.0)
                        } else {
                            None
                        };
                        sh.read_progress.set(progress);
                    }
                });
            };
            tick();
            let id = every(600, tick);
            on_cleanup(move || stop_interval(id));
        });

        self.effect_suggestion();

        // What is typed and not yet sent, saved as it is typed.
        let sh = self.clone();
        Effect::new(move |_| {
            let unsaved = [sh.draft.get(), sh.heard_text.get()]
                .into_iter()
                .filter(|t| !t.trim().is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            if !sh.draft_loaded.get_value() {
                return;
            }
            local::store(DRAFT_KEY, &unsaved);
            let id = once(300, move || {
                let unsaved = unsaved.clone();
                leptos::task::spawn_local(async move {
                    let _ = save_draft(&unsaved).await;
                });
            });
            on_cleanup(move || cancel_timeout(id));
        });

        // The queue is kept in storage so a restart does not lose it.
        let sh = self.clone();
        Effect::new(move |_| {
            let texts: Vec<String> = sh
                .turns
                .get()
                .into_iter()
                .filter(|t| t.queued)
                .map(|t| t.content)
                .collect();
            if !sh.queued_loaded.get_value() {
                return;
            }
            if texts.is_empty() {
                local::unstore(QUEUED_KEY);
            } else {
                local::store(QUEUED_KEY, &serde_json::to_string(&texts).unwrap_or_default());
            }
        });

        // A model is here now: send what was written while there wasn't one.
        // All of it goes as one message, so it gets one answer rather than a
        // reply to each half-thought in turn.
        let sh = self.clone();
        Effect::new(move |_| {
            if sh.provider.get().is_none() || sh.streaming.get() {
                return;
            }
            let turns = sh.turns.get();
            let queued: Vec<String> =
                turns.iter().filter(|t| t.queued).map(|t| t.content.clone()).collect();
            if queued.is_empty() {
                return;
            }
            let from = turns.iter().position(|t| t.queued).unwrap_or(0);
            let sh = sh.clone();
            leptos::task::spawn_local(async move {
                sh.send_text(queued.join("\n\n"), false, Some(from), false, true).await;
            });
        });
    }

    /// A guess at the next thing to say, offered in the box as Tab-to-accept.
    fn effect_suggestion(self) {
        let sh = self.clone();
        Effect::new(move |_| {
            let turns = sh.turns.get();
            let streaming = sh.streaming.get();
            let provider = sh.provider.get();
            let call_mode = sh.call_mode.get();
            let answering = sh.answering.get();
            let resumed = sh.resumed.get();
            // A guess belongs to the reply it was made for. Anything that takes
            // that reply away — a new chat, a resumed one, an imported note
            // with no reply of its own — drops it.
            sh.suggestion.set(String::new());
            if provider.is_none() || streaming || call_mode || answering.is_some() {
                return;
            }
            // A talk with Bubik left behind as a conversation is his, not the
            // chat's: guessing the next line there puts what was said to him
            // back in the chat box.
            if resumed.as_ref().map(|r| r.title.starts_with("Bubik:")).unwrap_or(false) {
                return;
            }
            let Some(last) = turns.last() else { return };
            if last.role != "assistant" || last.content.trim().is_empty() {
                return;
            }
            let dropped = Rc::new(Cell::new(false));
            let history: Vec<HelperMessage> = turns
                .iter()
                .rev()
                .take(6)
                .rev()
                .filter(|t| !t.queued && !t.content.trim().is_empty())
                .map(|t| HelperMessage {
                    role: if t.role == "assistant" { "assistant".into() } else { "user".into() },
                    content: t.content.clone(),
                })
                .collect();
            // Everything they have said in this conversation, so the guess
            // sounds like them and follows their thread.
            let said: Vec<String> = turns
                .iter()
                .filter(|t| t.role == "user" && !t.queued && !t.content.trim().is_empty())
                .map(|t| t.content.trim().chars().take(400).collect())
                .collect();
            let said = said[said.len().saturating_sub(20)..].to_vec();
            // A beat after the reply settles. Asking the moment the last token
            // lands put a second request on the model's heels while the person
            // was still reading the first answer.
            let sh2 = sh.clone();
            let dropped2 = dropped.clone();
            let id = once(1200, move || {
                let sh3 = sh2.clone();
                leptos::task::spawn_local(async move {
                    if let Ok(g) = chat_suggest(&history, &said).await {
                        let line = g.trim().to_string();
                        // Long guesses are worse than none: they overrun the
                        // box, and a whole paragraph put in someone's mouth is
                        // not a suggestion.
                        if !dropped2.get() && !line.is_empty() && line.chars().count() <= 120 {
                            sh3.suggestion.set(line);
                        }
                    }
                });
            });
            on_cleanup(move || {
                dropped.set(true);
                cancel_timeout(id);
            });
        });
    }

    // ── the small things ────────────────────────────────────────────────────

    pub(super) fn set_error(&self, e: impl Into<String>) {
        self.error.set(Some(e.into()));
    }

    pub(super) fn focus_input(&self) {
        if let Some(el) = self.input.get() {
            let _ = el.focus();
        }
    }

    pub(super) fn clear_quiet(&self) {
        if let Some(id) = self.quiet.get_value() {
            cancel_timeout(id);
        }
        self.quiet.set_value(None);
    }

    pub(super) fn open_wire(&self) {
        self.show_wire.set(true);
        self.wire_flash.set(false);
        self.read_trouble.set(None);
    }

    /// The OpenRouter credit, read ahead so the dollar button opens at once.
    pub(super) fn read_credits(self) {
        self.credits_read.set_value(now_ms());
        leptos::task::spawn_local(async move {
            if let Ok(Some(c)) = openrouter_credits().await {
                self.credits.set(Some(c));
            }
        });
    }

    /// Ask the backend to look for models again, so nothing needs restarting.
    pub(super) async fn recheck(self) -> Option<Selected> {
        self.error.set(None);
        let out = match startup().await {
            Ok(s) => {
                self.provider.set(s.selected.clone());
                // Only with nothing to talk to. Someone who already has a model
                // set up has answered both of these questions by getting this
                // far.
                if s.selected.is_none() && crate::components::first_run::first_run_pending() {
                    self.first_run.set(true);
                }
                s.selected
            }
            Err(e) => {
                self.set_error(e);
                None
            }
        };
        // The first look for a model has finished, found one or not — the box
        // says "connecting" until it has.
        self.model_checked.set(true);
        out
    }

    // ── where you are ───────────────────────────────────────────────────────

    /// Somewhere else to come back from: in the all-at-once layout the tabs are
    /// gone, so the app's own name is the one thing always on screen.
    pub(super) fn away_from_main(&self) -> bool {
        self.deep.get().is_some()
            || self.expanded.get().is_some()
            || self.view.get() == Tab::Settings
            || (self.layout.get() != Layout::Simple
                && self.center_place.get() != Some(Place::Notes))
    }

    pub(super) fn back_to_main(&self) {
        if self.deep.get().is_some() {
            self.deep.set(None);
        } else if self.expanded.get().is_some() {
            self.expanded.set(None);
        } else if self.layout.get() != Layout::Simple
            && self.center_place.get() != Some(Place::Notes)
        {
            self.center_place.set(Some(Place::Notes));
        } else {
            self.view.set(Tab::Notes);
        }
    }

    /// Bring the notes page up, in whichever layout is showing: its own tab in
    /// the simple one, the middle in the others (unless the editor is already
    /// docked somewhere and visible).
    pub(super) fn show_notes(&self) {
        self.deep.set(None);
        self.expanded.set(None);
        if self.layout.get_untracked() == Layout::Simple {
            self.view.set(Tab::Notes);
        } else if !self.is_place_shown(Place::Notes) {
            self.center_place.set(Some(Place::Notes));
        }
    }

    /// Bring the chat up: its own tab in the simple layout, the middle in the
    /// others (unless it is already docked somewhere and visible, where a
    /// second copy in the middle would fight it for the composer).
    pub(super) fn show_chat(&self) {
        self.deep.set(None);
        self.expanded.set(None);
        if self.layout.get_untracked() == Layout::Simple {
            self.view.set(Tab::Chat);
        } else if !self.is_place_shown(Place::Chat) {
            self.center_place.set(None);
        }
    }

    /// Bring up the chat a conversation was just picked up into, without taking
    /// the note off the screen: where the notes have the middle, the chat gets
    /// the side panel that does not hold their list.
    pub(super) fn show_resumed_chat(&self) {
        // Only what differs is set: setting a place, even to what it was,
        // draws it all again.
        if self.view.get_untracked() != Tab::Chat {
            self.view.set(Tab::Chat);
        }
        if self.layout.get_untracked() == Layout::Simple {
            return;
        }
        if !self.is_place_shown(Place::Chat) {
            if self.center_place.get_untracked() == Some(Place::Notes) {
                let sides = self.sides.get_untracked();
                let side = if sides.right == Place::NoteList { Side::Left } else { Side::Right };
                self.put_on_side(side, Place::Chat);
            } else if self.center_place.get_untracked().is_some() {
                self.center_place.set(None);
            }
        }
        // A side given the whole width would hide the chat just brought up.
        if self.expanded.get_untracked().is_some() {
            self.expanded.set(None);
        }
    }

    /// Open a note in the editor and bring the editor on screen.
    pub(super) fn show_note(&self, id: i64) {
        self.open_note.set(Some(id));
        self.show_notes();
    }

    pub(super) fn toggle_expand(&self, which: Side) {
        self.expanded.update(|e| *e = if *e == Some(which) { None } else { Some(which) });
    }

    /// Trade the main area with a side panel.
    ///
    /// `kind` goes to the middle; whatever the middle held — the chat usually,
    /// or another place — takes the panel's slot. Clicking a place that is
    /// already docked does this rather than filling the pane with it.
    fn swap_with_side(&self, side: Side, kind: Place) {
        let leaving = self.center_place.get_untracked();
        // Remember how the window looked, so clicking the swapped place again
        // puts it back rather than stranding the displaced panel in the wings.
        self.swap_back.set_value(Some(SwapBack {
            sides: self.sides.get_untracked(),
            center: leaving,
        }));
        let now = self.sides.get_untracked();
        let other = if side == Side::Left { Side::Right } else { Side::Left };
        let mut next = now;
        let slot = if side == Side::Left { &mut next.left } else { &mut next.right };
        *slot = leaving.unwrap_or(Place::Chat);
        // What left the middle was already docked on the other side: that slot
        // takes the incoming place rather than showing either one twice.
        if let Some(leaving) = leaving {
            let other_slot = if other == Side::Left { &mut next.left } else { &mut next.right };
            if *other_slot == leaving {
                *other_slot = kind;
            }
        }
        self.sides.set(next);
        self.expanded.set(None);
        self.center_place.set(if kind == Place::Chat { None } else { Some(kind) });
    }

    /// Advanced and classic modes: a bin keeps its window, a docked place swaps
    /// with the main area, and anything else is rendered where the chat is —
    /// not in a window over it.
    pub(super) fn open_place(&self, kind: Place) {
        if kind == Place::Archive || kind == Place::Trash {
            self.popup.set(Some(kind));
            return;
        }
        let sides = self.sides.get_untracked();
        // Already in a side panel: the main area and that panel trade places.
        if sides.left == kind {
            self.swap_with_side(Side::Left, kind);
            return;
        }
        if sides.right == kind {
            self.swap_with_side(Side::Right, kind);
            return;
        }
        // The chat, docked after a swap: bring it back to the middle.
        if kind == Place::Chat {
            if sides.left == Place::Chat {
                self.swap_with_side(Side::Left, Place::Chat);
            } else if sides.right == Place::Chat {
                self.swap_with_side(Side::Right, Place::Chat);
            } else {
                self.center_place.set(None);
            }
            return;
        }
        // The place centred by a swap: clicking it again undoes the swap,
        // putting it back in its panel and the displaced panel back in the
        // middle. Without this it would drop straight to the chat and leave the
        // swapped panel docked — shown twice and gone from where it was asked
        // for.
        if self.center_place.get_untracked() == Some(kind) {
            if let Some(snap) = self.swap_back.get_value() {
                if snap.center == Some(kind) {
                    self.swap_back.set_value(None);
                    self.sides.set(snap.sides);
                    self.center_place.set(snap.center);
                    return;
                }
            }
        }
        // The same place again is the way back to the chat.
        let now = self.center_place.get_untracked();
        self.center_place.set(if now == Some(kind) { None } else { Some(kind) });
    }

    fn put_on_side(&self, side: Side, kind: Place) {
        // Any direct dock wipes the memory of a swap: the arrangement is no
        // longer the one a click should put back.
        self.swap_back.set_value(None);
        let now = self.sides.get_untracked();
        let other = if side == Side::Left { Side::Right } else { Side::Left };
        let mut next = now;
        let displaced = if side == Side::Left { now.left } else { now.right };
        if kind == Place::Chat {
            let on_this_side = displaced == Place::Chat;
            let on_other_side = (if other == Side::Left { now.left } else { now.right }) == Place::Chat;
            // Already docked here: nothing to move.
            if on_this_side {
                return;
            }
            // The chat is in the middle only while `center_place` is `None`; a
            // docked chat always has a place in the middle that is not it.
            let leaves_middle = self.center_place.get_untracked().is_none();
            if side == Side::Left {
                next.left = Place::Chat;
            } else {
                next.right = Place::Chat;
            }
            // Docked on the other side: the two panels trade places and the
            // middle stays as it is.
            if on_other_side {
                if other == Side::Left {
                    next.left = displaced;
                } else {
                    next.right = displaced;
                }
            }
            self.sides.set(next);
            save_sides(next);
            // Only a chat that was in the middle leaves it empty-handed: the
            // place that lived in this panel moves there, so nothing is hidden
            // behind the conversation being redrawn where the panel was. A chat
            // that came from a panel, or from a button, leaves the middle alone;
            // sending the displaced panel there put the Map where the Notes were.
            if leaves_middle {
                self.center_place.set(Some(displaced));
            }
            self.expanded.set(None);
            self.popup.set(None);
            return;
        }
        let here = if side == Side::Left { now.left } else { now.right };
        if self.center_place.get_untracked() == Some(kind) {
            self.center_place.set(if here == Place::Chat { None } else { Some(here) });
        }
        if side == Side::Left {
            next.left = kind;
        } else {
            next.right = kind;
        }
        // Already on the other side: the two trade places.
        let other_is_kind = if other == Side::Left { now.left } else { now.right } == kind;
        if other_is_kind {
            if other == Side::Left {
                next.left = here;
            } else {
                next.right = here;
            }
        }
        self.sides.set(next);
        save_sides(next);
        self.expanded.set(None);
        self.popup.set(None);
    }

    /// Pointer-driven rather than HTML5 drag-and-drop: the window takes native
    /// drops for importing files, which on some webviews swallows HTML5 drags.
    pub(super) fn panel_button_down(self, kind: Place, ev: web_sys::PointerEvent) {
        if ev.button() != 0 {
            return;
        }
        // Chat is normally the way back to the conversation, but it can also be
        // dragged onto a side panel (which swaps the panel's place into the
        // middle), so it is draggable like everywhere else.
        self.drag_start.set_value(Some(DragStart {
            kind,
            x: ev.client_x() as f64,
            y: ev.client_y() as f64,
            moved: false,
        }));
        let move_f: Rc<std::cell::RefCell<Option<js_sys::Function>>> =
            Rc::new(std::cell::RefCell::new(None));
        let up_f: Rc<std::cell::RefCell<Option<js_sys::Function>>> =
            Rc::new(std::cell::RefCell::new(None));

        let sh = self.clone();
        let mf = listen_window("pointermove", move |ev: web_sys::Event| {
            let ev: web_sys::PointerEvent = ev.unchecked_into();
            let Some(mut d) = sh.drag_start.get_value() else { return };
            let (x, y) = (ev.client_x() as f64, ev.client_y() as f64);
            if !d.moved && ((x - d.x).powi(2) + (y - d.y).powi(2)).sqrt() < 6.0 {
                return;
            }
            d.moved = true;
            sh.drag_start.set_value(Some(d));
            let over = side_under(x, y);
            sh.panel_drag.set(Some(PanelDrag { kind: d.kind, x, y, over }));
        });
        *move_f.borrow_mut() = Some(mf);

        let sh = self.clone();
        let mf_hold = move_f.clone();
        let uf_hold = up_f.clone();
        let cancel_hold = uf_hold.clone();
        let uf = listen_window("pointerup", move |ev: web_sys::Event| {
            let ev: web_sys::PointerEvent = ev.unchecked_into();
            if let Some(f) = mf_hold.borrow().as_ref() {
                off_window("pointermove", f);
            }
            if let Some(f) = uf_hold.borrow().as_ref() {
                off_window("pointerup", f);
                off_window("pointercancel", f);
            }
            let Some(d) = sh.drag_start.get_value() else {
                sh.panel_drag.set(None);
                return;
            };
            sh.panel_drag.set(None);
            if !d.moved {
                sh.drag_start.set_value(None);
                return;
            }
            let side = side_under(ev.client_x() as f64, ev.client_y() as f64);
            match side {
                Some(Side::Left) | Some(Side::Right) => {
                    let side = side.expect("a side");
                    sh.put_on_side(side, d.kind);
                }
                Some(Side::Center) => {
                    // Dropped on the main area: bring the place into the
                    // middle. `open_place` also trades it out of a panel it came
                    // from, so nothing is shown twice.
                    sh.swap_back.set_value(None);
                    sh.expanded.set(None);
                    sh.popup.set(None);
                    sh.open_place(d.kind);
                }
                None => {}
            }
            // Left set until the click that follows the drag has been swallowed.
            let sh2 = sh.clone();
            once(0, move || sh2.drag_start.set_value(None));
        });
        if let Some(f) = cancel_hold.borrow().as_ref() {
            let _ = window().add_event_listener_with_callback("pointercancel", f);
        }
        *up_f.borrow_mut() = Some(uf);    }

    pub(super) fn panel_button_click(&self, kind: Place) {
        if self.drag_start.get_value().map(|d| d.moved).unwrap_or(false) {
            return;
        }
        // Away from the main screen, the first click only brings you back to
        // it. Ahead of the "already shown" check below: on Settings, or with a
        // file or an expanded panel open, the chat button is drawn as already
        // up — so a click fell straight through and left you where you were.
        if self.deep.get().is_some() || self.expanded.get().is_some() || self.view.get() == Tab::Settings
        {
            self.deep.set(None);
            self.expanded.set(None);
            self.view.set(Tab::Notes);
            return;
        }
        // Already present and selected — the button is doing its job already,
        // so leave it alone. A re-click used to yank the place back to the chat.
        if self.is_place_shown(kind) {
            return;
        }
        self.open_place(kind);
    }

    /// Is a place already up — in the middle or on a side — in the triptych and
    /// classic layouts? Matches the "on" state each place button renders.
    pub(super) fn is_place_shown(&self, kind: Place) -> bool {
        let sides = self.sides.get();
        let deep = self.deep.get().is_some();
        if kind == Place::Chat {
            return (self.center_place.get().is_none()
                || sides.left == Place::Chat
                || sides.right == Place::Chat)
                && !deep;
        }
        self.center_place.get() == Some(kind) || sides.left == kind || sides.right == kind
    }

    /// Is a bin already docked in a side panel?
    pub(super) fn bin_docked(&self, kind: Place) -> bool {
        let sides = self.sides.get();
        sides.left == kind || sides.right == kind
    }

    /// Switch reasoning on and ask again, from the error that asked for it.
    ///
    /// Some models will not answer with it off, and the refusal used to be all
    /// there was — a raw error, and a trip to Settings to find the one switch.
    pub(super) async fn retry_with_reasoning(self) {
        let text = self.failed.get_value();
        self.clone().patch(|s| {
            s.reasoning = true;
            s.reasoning_auto = false;
        })
        .await;
        self.error.set(None);
        if let Some(text) = text {
            self.send_text(text, true, None, false, true).await;
        }
    }

    pub(super) async fn set_layout_mode(self, next: Layout) {
        self.layout.set(next);
        self.expanded.set(None);
        self.popup.set(None);
        self.clone().patch(move |s| s.layout = next.slug().to_string()).await;
    }

    /// Flip one setting from the composer, without leaving the conversation.
    pub(super) async fn patch(self, change: impl FnOnce(&mut Settings) + 'static) {
        match get_settings().await {
            Ok(mut current) => {
                change(&mut current);
                if let Err(e) = save_settings(&current).await {
                    self.set_error(e);
                }
            }
            Err(e) => self.set_error(e),
        }
    }

    // ── the conversation ────────────────────────────────────────────────────

    /// Pick an archived conversation back up.
    ///
    /// The backend files whatever is being said now and loads the old turns
    /// into the live conversation; the front has to catch up by showing them
    /// and getting out of whatever it was looking at.
    pub(super) async fn resume(self, id: i64) {
        // One switch at a time: overlapping ones raced in the backend and left
        // the chat empty or stuck.
        if self.opening_ref.get_value() {
            return;
        }
        self.opening_ref.set_value(true);
        self.clone().resume_once(id).await;
        self.opening_ref.set_value(false);
    }

    async fn resume_once(self, id: i64) {
        let turns = self.turns.get_untracked();
        let same = self.resumed.get_untracked().map(|r| r.id) == Some(id);
        // Clicking the conversation already open closes it, like New.
        if !turns.is_empty() && same {
            self.clone().start_new().await;
            return;
        }
        // The rail marks it at once; the chat follows when the backend has it.
        self.opening.set(Some(id));
        mark_read(id);
        // Recency both ways: the local list the rail reads by default, and the
        // conversation's own last-opened time in the store.
        let marked = leptos::task::spawn_local(async move {
            let _ = mark_session_opened(id).await;
        });
        match continue_session(id).await {
            Ok(main) => {
                // Continuing follows the conversation's own folder on the
                // backend. The banner has to say the same, or a conversation
                // picked up from another folder would file by what was on
                // screen instead of where it lives.
                if let Ok(home) = current_folder().await {
                    self.folder_id.set(home);
                }
                let stored = crate::shared::small::session_turns(id).await.unwrap_or_default();
                let forks = live_forks().await.unwrap_or_default();
                // Turns past `main` are its filed branches, which come back as
                // branches.
                let head: Vec<Turn> = stored
                    .iter()
                    .take(main.max(0) as usize)
                    .map(|t| Turn::new(&t.role, t.text.clone()))
                    .collect();
                let tree = graft_forks(&head, &forks);
                self.sent_forks
                    .set_value(serde_json::to_string(&collect_forks(&tree)).unwrap_or_else(|_| "[]".into()));
                // Anything still waiting for a model follows onto the resumed
                // one.
                let waiting: Vec<Turn> =
                    self.turns.get_untracked().into_iter().filter(|t| t.queued).collect();
                let mut next = tree;
                next.extend(waiting);
                self.turns.set(next);
                self.deep.set(None);
                self.popup.set(None);
                self.show_resumed_chat();
                // The backend let go of what was attached to the last chat; in
                // Ask, the open note, if there is one, is this chat's context
                // again.
                let sh = self.clone();
                leptos::task::spawn_local(async move { sh.sync_context(Why::Filed).await });
                // The rail knows the title; the chat does not, and there is no
                // command for one conversation, so it is picked out of the list.
                let _ = marked;
                if let Ok(listed) = list_sessions(None).await {
                    self.resumed.set(listed.into_iter().find(|s| s.id == id));
                }
            }
            Err(e) => self.set_error(e),
        }
        self.opening.update(|o| {
            if *o == Some(id) {
                *o = None;
            }
        });
    }

    /// The rail deleted or archived a conversation; if it is the open one, the
    /// chat moves on to a new one instead of staying on something gone.
    pub(super) fn let_go(&self, session_id: i64) {
        let open = self.resumed.get_untracked().map(|r| r.id) == Some(session_id);
        if !self.turns.with(|t| t.is_empty()) && open {
            let sh = self.clone();
            leptos::task::spawn_local(async move { sh.start_new().await });
        }
    }

    pub(super) fn set_folder(&self, id: i64) {
        self.folder_id.set(id);
        leptos::task::spawn_local(async move {
            let _ = set_current_folder(id).await;
        });
    }

    pub(super) async fn send(self) {
        let text = self.draft.get_untracked().trim().to_string();
        self.send_text(text, false, None, false, true).await;
    }

    /// `from`, when given, is where this exchange goes — the turns from there
    /// on are replaced. `follow` lets a reply's `[[open:…]]` take you
    /// somewhere; off for anything the person did not just ask in words.
    pub(super) async fn send_text(
        self,
        text: String,
        resend: bool,
        from: Option<usize>,
        retried: bool,
        follow: bool,
    ) {
        // Not while a reply is being slotted in above: it would land at an
        // index this exchange had already moved.
        if text.is_empty() || self.streaming.get_untracked() || self.answering.get_untracked().is_some()
        {
            return;
        }
        // No model yet: kept on screen as written, and sent once there is one.
        if self.provider.get_untracked().is_none() {
            self.draft.set(String::new());
            self.error.set(None);
            self.turns.update(|t| {
                t.push(Turn { role: "user".into(), content: text, queued: true, ..Default::default() })
            });
            return;
        }
        let mut retried = retried;
        let mut from = from;
        loop {
            // A retry is a fresh attempt at the same message, so what the last
            // one collected is cleared before it starts.
            self.draft.set(String::new());
            self.suggestion.set(String::new());
            self.error.set(None);
            self.failed.set_value(None);
            self.pending_speech.set_value(String::new());
            self.raw_reply.set_value(String::new());
            self.streaming_ref.set_value(true);
            self.interrupted.set_value(false);
            self.last_chunk.set_value(now_ms());
            self.first_chunk.set_value(false);
            self.streaming.set(true);
            self.thinking.set(false);
            self.receiving.set(false);
            self.thought_chars.set(0);
            match self.clone().send_once(text.clone(), resend, from, retried, follow).await {
                None => return,
                Some(retry) => {
                    // A model that will not answer with reasoning off gets it
                    // switched on and is asked again, once.
                    let enabled = enable_reasoning_for(&retry.error).await;
                    if enabled {
                        retried = true;
                        from = Some(retry.base);
                        continue;
                    }
                    self.restore_remade();
                    self.failed.set_value(Some(text.clone()));
                    self.set_error(retry.error);
                    return;
                }
            }
        }
    }

    /// One attempt. `Some` says the model refused without reasoning, and where
    /// the exchange was placed so it can be asked again in the same spot.
    async fn send_once(
        self,
        text: String,
        resend: bool,
        from: Option<usize>,
        retried: bool,
        follow: bool,
    ) -> Option<Retry> {
        let turns_now = self.turns.get_untracked();
        // A resend takes the place of the message that failed rather than
        // repeating it: the backend already took that one back, and a second
        // copy on screen would put every later index one out from the
        // conversation.
        let ghost = resend
            && turns_now
                .last()
                .map(|t| t.role == "user" && t.content == text)
                .unwrap_or(false);
        let base = from.unwrap_or(if ghost {
            turns_now.len().saturating_sub(1)
        } else {
            turns_now.len()
        });
        let mine = self.exchange.get_value() + 1;
        self.exchange.set_value(mine);
        self.active_exchange.set_value(Some(Exchange { index: base, text: text.clone() }));

        // An answer asked for again keeps the ones it had; see `remake`. A
        // message sent at a fork point keeps the one it replaces; see
        // `fork_here`.
        let r = self.remake.get_value();
        let remade = r.as_ref().filter(|r| !r.user && r.at == base + 1).cloned();
        let forked = r.as_ref().filter(|r| r.user && r.at == base).cloned();
        if remade.is_none() && forked.is_none() {
            self.remake.set_value(None);
            self.forking.set(None);
        }
        let mut next: Vec<Turn> = turns_now.iter().take(base).cloned().collect();
        match forked {
            Some(f) => {
                let mut variants = f.variants.clone();
                variants.push(Variant { content: text.clone(), ..Default::default() });
                next.push(Turn {
                    role: "user".into(),
                    content: text.clone(),
                    variants: Some(variants),
                    variant: Some(f.variants.len()),
                    ..Default::default()
                });
            }
            None => next.push(Turn::new("user", text.clone())),
        }
        match remade {
            Some(r) => {
                let mut variants = r.variants.clone();
                variants.push(Variant::default());
                next.push(Turn {
                    role: "assistant".into(),
                    content: String::new(),
                    variants: Some(variants),
                    variant: Some(r.variants.len()),
                    ..Default::default()
                });
            }
            None => next.push(Turn::new("assistant", "")),
        }
        self.turns.set(next);

        // Chunks are painted once a frame, not once each: every write here
        // redrew the whole window, and a fast model sends far more chunks than
        // a screen can show.
        let painter = Painter {
            live: Rc::new(Cell::new(true)),
            pending: Rc::new(Cell::new(false)),
            thought: Rc::new(Cell::new(0)),
            turns: self.turns,
            thought_chars: self.thought_chars,
            raw: self.raw_reply,
            interrupted: self.interrupted,
            exchange: self.exchange,
            mine,
        };

        let neural = self.voice_kind.get_untracked() == VoiceKind::Neural
            || (self.call_mode.get_untracked() && self.neural_ready.get_untracked());

        let content_painter = painter.clone();
        let sh = self.clone();
        let on_content = move |chunk: String| {
            // Talked over: the model is still writing, but nothing more of it
            // reaches the screen or the speakers from here.
            if sh.interrupted.get_value() || sh.exchange.get_value() != mine {
                return;
            }
            sh.last_chunk.set_value(now_ms());
            sh.first_chunk.set_value(true);
            sh.receiving.set(true);
            sh.thinking.set(false);
            // Raw for the accumulation, stripped for the screen: the marker
            // sits on the front of the first chunk, and rendering it meant the
            // app's own plumbing typed itself out in front of somebody who had
            // just asked to see their map. Added up out here, not inside the
            // paint: a paint can be asked for twice before it runs.
            sh.raw_reply.update_value(|r| r.push_str(&chunk));
            content_painter.soon();
            // Spoken a sentence at a time as it arrives, rather than after the
            // whole answer.
            if !sh.voice_on.get_value() {
                return;
            }
            sh.pending_speech.update_value(|s| s.push_str(&chunk));
            let (spoken, rest) = take_sentences(&sh.pending_speech.get_value());
            sh.pending_speech.set_value(rest);
            // The navigation marker is on the front of the first sentence and
            // must not be read out.
            for piece in spoken {
                speak_next(&piece, neural);
            }
        };
        let reasoning_painter = painter.clone();
        let sh = self.clone();
        let on_reasoning = move |chunk: String| {
            if sh.interrupted.get_value() || sh.exchange.get_value() != mine {
                return;
            }
            sh.last_chunk.set_value(now_ms());
            sh.first_chunk.set_value(true);
            sh.receiving.set(true);
            sh.thinking.set(true);
            // The scratchpad itself is never rendered — putting the model's
            // thinking in front of the user's own is exactly backwards for
            // this app. Only the fact that it is thinking, and roughly how
            // long, is surfaced.
            reasoning_painter.thought.set(reasoning_painter.thought.get() + chunk.chars().count());
            reasoning_painter.soon();
        };

        let open = self.open_note.get_untracked();
        let sent = send_message(&text, open, on_content, on_reasoning).await;
        painter.stop();

        let mut refusal = None;
        match sent {
            Ok(sent) => {
                // Given up on while it was quiet; the chat has already moved on.
                if self.exchange.get_value() == mine {
                    if sent.reasoning_on {
                        notify(REASONING_TURNED_ON);
                    }
                    if !self.interrupted.get_value() {
                        // The marker is the app's own plumbing, not something
                        // that was said — strip it before it is shown or
                        // archived, then act on it. The returned text is
                        // authoritative either way.
                        let parsed = parse_reply(&sent.reply);
                        // A small model sometimes answers an ordinary message
                        // with a marker and "Opening ideas." — only a message
                        // that asks to see the place counts.
                        let open = parsed
                            .open
                            .clone()
                            .filter(|target| asked_to_open(&text, target));
                        let clean = if parsed.open.is_some() && open.is_none() {
                            drop_opening_line(&parsed.text)
                        } else {
                            parsed.text.clone()
                        };
                        let timing = sent.timing.clone();
                        self.turns.update(|t| {
                            if let Some(last) = t.last_mut() {
                                last.role = "assistant".into();
                                last.content = clean.clone();
                                last.timing = Some(timing.clone());
                            }
                        });
                        self.remake.set_value(None);
                        self.forking.set(None);
                        // A working name may have been settled alongside the
                        // reply.
                        if sent.title.is_some() {
                            self.annotation.set(Some(Annotation { title: sent.title.clone() }));
                        }
                        if let Some(open) = open {
                            if follow {
                                self.follow_place(&open);
                            }
                        }
                        // Whatever did not end in a full stop — the last clause
                        // of the answer.
                        if self.voice_on.get_value() {
                            let tail = self.pending_speech.get_value().trim().to_string();
                            self.pending_speech.set_value(String::new());
                            if !tail.is_empty() {
                                speak_next(&tail, neural);
                            }
                        }
                    }
                }
            }
            Err(e) => {
                if !self.interrupted.get_value() && self.exchange.get_value() == mine {
                    if !retried && wants_reasoning(&e) {
                        refusal = Some(Retry { error: e, base });
                    } else {
                        self.failed.set_value(Some(text.clone()));
                        self.set_error(e);
                    }
                    // Retried below with the answers it had, or put back as it
                    // was.
                    if refusal.is_none() && self.restore_remade() {
                        // The old answer is back.
                    } else if refusal.is_none() {
                        self.turns.update(|t| {
                            t.pop();
                        });
                    }
                }
            }
        }

        // Given up on already, and everything below done then — doing it again
        // now would end whatever exchange has started since.
        if self.exchange.get_value() == mine {
            self.streaming_ref.set_value(false);
            self.streaming.set(false);
            if self.interrupted.get_value() {
                self.interrupted.set_value(false);
                if let Some(ex) = self.active_exchange.get_value() {
                    self.active_exchange.set_value(None);
                    self.unwind_interrupted(ex);
                }
            } else {
                self.active_exchange.set_value(None);
                // Whatever was said while it was answering goes now.
                if self.queued_ref.get_value() {
                    self.queued_ref.set_value(false);
                    if !self.heard.get_value().trim().is_empty() {
                        self.clone().flush_call();
                    }
                }
            }
            self.thinking.set(false);
            self.receiving.set(false);
            self.focus_input();
        }
        refusal
    }

    /// Take the window to a place a reply asked for.
    fn follow_place(&self, open: &str) {
        if self.layout.get_untracked() == Layout::Simple {
            // In simple mode there is nothing to expand — it is a different
            // page.
            self.view.set(match open {
                "map" => Tab::Map,
                "ideas" => Tab::Ideas,
                _ => Tab::Chat,
            });
            return;
        }
        // In advanced, the map and the ideas are popups; a request for the
        // conversations opens the panel that now holds them.
        if let Some(place) = Place::from_slug(open) {
            self.open_place(place);
        }
    }

    /// Stop, as pressed. The backend ends the stream and the send settles as
    /// usual; if it has not within a moment — stuck in a request that will not
    /// close — the chat is let go of anyway, keeping what was already shown.
    pub(super) fn stop_answering(self) {
        let mine = self.exchange.get_value();
        leptos::task::spawn_local(async {
            let _ = stop_generation().await;
        });
        let sh = self.clone();
        once(2000, move || {
            if sh.exchange.get_value() != mine || !sh.streaming_ref.get_value() {
                return;
            }
            sh.abandon_exchange();
            sh.turns.update(|t| {
                if t.last().map(|l| l.role == "assistant" && l.content.is_empty()).unwrap_or(false) {
                    t.pop();
                }
            });
        });
    }

    /// A model that has gone silent for too long — a local server that died, a
    /// request lost on the way — would otherwise leave the chat "answering"
    /// forever with Send locked.
    fn give_up_waiting(self) {
        let ex = self.active_exchange.get_value();
        leptos::task::spawn_local(async {
            let _ = stop_generation().await;
        });
        self.abandon_exchange();
        if !self.restore_remade() {
            self.turns.update(|t| {
                if t.last().map(|l| l.role == "assistant" && l.content.is_empty()).unwrap_or(false) {
                    t.pop();
                }
            });
        }
        if let Some(ex) = ex {
            self.failed.set_value(Some(ex.text));
        }
        self.set_error("The model stopped answering, so the wait was called off. Send it again to retry.");
    }

    /// Let go of the exchange that is running, wherever it has got to.
    fn abandon_exchange(&self) {
        self.exchange.update_value(|n| *n += 1);
        self.streaming_ref.set_value(false);
        self.active_exchange.set_value(None);
        self.interrupted.set_value(false);
        self.streaming.set(false);
        self.thinking.set(false);
        self.receiving.set(false);
    }

    pub(super) async fn confirm_turn_action(self) {
        let Some(action) = self.turn_action.get_untracked() else { return };
        self.turn_action.set(None);
        match action.kind {
            TurnActionKind::Delete => match delete_turn(action.index).await {
                Ok(()) => self.turns.update(|t| {
                    t.remove(action.index);
                }),
                Err(e) => self.set_error(e),
            },
            TurnActionKind::Rewind => match rewind_conversation(action.index).await {
                Ok(()) => self.turns.update(|t| {
                    t.truncate(action.index);
                }),
                Err(e) => self.set_error(e),
            },
        }
    }

    /// Ask a question again, keeping the answer it got.
    ///
    /// `at` is the question. The old answer, and everything said after it, stay
    /// as a variant of that turn — a fork — and the new answer starts a branch
    /// of its own. The backend is put back to just before the question first,
    /// so the conversation it holds never has both answers in it.
    pub(super) async fn remake(self, at: usize) {
        let turns = self.turns.get_untracked();
        let asked = turns.get(at).cloned();
        let old = turns.get(at + 1).cloned();
        if self.streaming.get_untracked() || self.answering.get_untracked().is_some() {
            return;
        }
        let (Some(asked), Some(old)) = (asked, old) else { return };
        if asked.role != "user" || old.role != "assistant" {
            return;
        }
        if self.provider.get_untracked().is_none() {
            self.set_error("No model is loaded. Pick one and try again.");
            self.show_models.set(true);
            return;
        }
        stop_speaking();
        let mut variants: Vec<Variant> = old.variants.clone().unwrap_or_default();
        let slot = old.variant.unwrap_or(0);
        while variants.len() <= slot {
            variants.push(Variant::default());
        }
        variants[slot] = Variant {
            content: old.content.clone(),
            timing: old.timing.clone(),
            tail: turns.iter().skip(at + 2).cloned().collect(),
        };
        let mut pending: Vec<Turn> = turns.iter().take(at + 1).cloned().collect();
        let mut next_variants = variants.clone();
        next_variants.push(Variant::default());
        pending.push(Turn {
            role: "assistant".into(),
            content: String::new(),
            variants: Some(next_variants),
            variant: Some(variants.len()),
            ..Default::default()
        });
        let forks = collect_forks(&pending);
        let before: Vec<Turn> = turns.iter().take(at).cloned().collect();
        if let Err(e) = set_forks(&forks, Some(&path_messages(&before))).await {
            self.set_error(e);
            return;
        }
        self.sent_forks
            .set_value(serde_json::to_string(&forks).unwrap_or_else(|_| "[]".into()));
        self.remake.set_value(Some(Remake {
            at: at + 1,
            variants,
            before: turns.clone(),
            user: false,
        }));
        self.send_text(asked.content.clone(), false, Some(at), false, false).await;
    }

    /// An answer asked for again did not come: the turns go back to how they
    /// were, old answer on screen, and so does the backend.
    pub(super) fn restore_remade(&self) -> bool {
        let Some(r) = self.remake.get_value() else { return false };
        self.remake.set_value(None);
        self.forking.set(None);
        self.turns.set(r.before.clone());
        let forks = collect_forks(&r.before);
        self.sent_forks
            .set_value(serde_json::to_string(&forks).unwrap_or_else(|_| "[]".into()));
        let messages = path_messages(&r.before);
        leptos::task::spawn_local(async move {
            let _ = set_forks(&forks, Some(&messages)).await;
        });
        true
    }

    /// Take the conversation somewhere else after turn `at`, an answer: the
    /// chat is cut back to it, and the next message sent is a variant of the
    /// one that followed — which is kept, with everything after it, as a fork.
    pub(super) async fn fork_here(self, at: usize) {
        let turns = self.turns.get_untracked();
        let old = turns.get(at + 1).cloned();
        if self.streaming.get_untracked() || self.answering.get_untracked().is_some() {
            return;
        }
        let Some(old) = old else { return };
        if turns.get(at).map(|t| t.role.as_str()) != Some("assistant") || old.role != "user" {
            return;
        }
        stop_speaking();
        self.reading_turn.set(None);
        let mut variants: Vec<Variant> = old.variants.clone().unwrap_or_default();
        let slot = old.variant.unwrap_or(0);
        while variants.len() <= slot {
            variants.push(Variant::default());
        }
        variants[slot] = Variant {
            content: old.content.clone(),
            timing: old.timing.clone(),
            tail: turns.iter().skip(at + 2).cloned().collect(),
        };
        // The backend keeps the branch being left from now on, so nothing is
        // lost if the window closes before the new message is sent.
        let mut pending: Vec<Turn> = turns.iter().take(at + 1).cloned().collect();
        let mut next_variants = variants.clone();
        next_variants.push(Variant::default());
        pending.push(Turn {
            role: "user".into(),
            content: String::new(),
            variants: Some(next_variants),
            variant: Some(variants.len()),
            ..Default::default()
        });
        let forks = collect_forks(&pending);
        let path: Vec<Turn> = turns.iter().take(at + 1).cloned().collect();
        if let Err(e) = set_forks(&forks, Some(&path_messages(&path))).await {
            self.set_error(e);
            return;
        }
        self.sent_forks
            .set_value(serde_json::to_string(&forks).unwrap_or_else(|_| "[]".into()));
        self.remake.set_value(Some(Remake {
            at: at + 1,
            variants,
            before: turns.clone(),
            user: true,
        }));
        self.forking.set(Some(at));
        let waiting: Vec<Turn> = turns.iter().filter(|t| t.queued).cloned().collect();
        let mut next: Vec<Turn> = turns.iter().take(at + 1).cloned().collect();
        next.extend(waiting);
        self.turns.set(next);
        self.focus_input();
    }

    /// Show another of a turn's answers, and everything that followed it.
    pub(super) async fn pick_variant(self, at: usize, pick: usize) {
        if self.streaming.get_untracked() || self.answering.get_untracked().is_some() {
            return;
        }
        stop_speaking();
        self.reading_turn.set(None);
        let next = switch_variant(&self.turns.get_untracked(), at, pick);
        self.show_branch(next).await;
    }

    /// Put a different branch on screen and in the backend.
    pub(super) async fn show_branch(self, next: Vec<Turn>) {
        let queued: Vec<Turn> =
            self.turns.get_untracked().into_iter().filter(|t| t.queued).collect();
        let mut tree: Vec<Turn> = next.into_iter().filter(|t| !t.queued).collect();
        tree.extend(queued);
        let forks = collect_forks(&tree);
        match set_forks(&forks, Some(&path_messages(&tree))).await {
            Ok(()) => {
                self.sent_forks
                    .set_value(serde_json::to_string(&forks).unwrap_or_else(|_| "[]".into()));
                self.turns.set(tree);
            }
            Err(e) => self.set_error(e),
        }
    }

    /// Answer a message that never got one — a reply that failed, came back
    /// empty, or was never saved with the session. Anything said after it
    /// stays: the answer is slotted in between.
    pub(super) async fn generate_missing(self, at: usize) {
        let turns = self.turns.get_untracked();
        let asked = turns.get(at).cloned();
        if self.streaming.get_untracked() || self.answering.get_untracked().is_some() {
            return;
        }
        let Some(asked) = asked else { return };
        if asked.role != "user" {
            return;
        }
        if self.provider.get_untracked().is_none() {
            self.set_error("No model is loaded. Pick one and try again.");
            self.show_models.set(true);
            return;
        }
        stop_speaking();
        if turns.iter().skip(at + 1).any(|x| !x.content.is_empty()) {
            self.error.set(None);
            self.answering.set(Some(at));
            match answer_turn(at, &asked.content).await {
                Ok(sent) => {
                    let answer = Turn {
                        role: "assistant".into(),
                        content: parse_reply(&sent.reply).text,
                        timing: Some(sent.timing),
                        ..Default::default()
                    };
                    self.turns.update(|t| {
                        if t.get(at).map(|x| x.content.clone()) != Some(asked.content.clone()) {
                            return;
                        }
                        let empty_after = t
                            .get(at + 1)
                            .map(|x| x.role == "assistant" && x.content.is_empty())
                            .unwrap_or(false);
                        if empty_after {
                            t[at + 1] = answer.clone();
                        } else {
                            t.insert(at + 1, answer.clone());
                        }
                    });
                }
                Err(e) => self.set_error(e),
            }
            self.answering.set(None);
            return;
        }
        // No live conversation yet (a freshly opened one) is fine: nothing to
        // drop.
        let _ = rewind_conversation(at).await;
        self.send_text(asked.content.clone(), false, Some(at), false, false).await;
    }

    pub(super) async fn done(self) {
        stop_speaking();
        if self.streaming.get_untracked() || self.ending.get_untracked() {
            return;
        }
        if self.warn_foreign_references(Filing::Done).await {
            return;
        }
        self.finish_done().await;
    }

    async fn finish_done(self) {
        if self.streaming.get_untracked() || self.ending.get_untracked() {
            return;
        }
        self.error.set(None);
        // Visible before the await: archiving writes to disk and can stall
        // briefly.
        self.ending.set(true);
        let queued: Vec<String> =
            self.turns.get_untracked().into_iter().filter(|x| x.queued).map(|x| x.content).collect();
        if self.provider.get_untracked().is_none() && !queued.is_empty() {
            let text = queued.iter().map(|q| format!("User: {q}")).collect::<Vec<_>>().join("\n\n");
            let _ = import_conversation(&text, false, "nomodel").await;
            self.turns.set(Vec::new());
            self.rail_version.update(|v| *v += 1);
            self.ending.set(false);
            return;
        }
        // Make note: the page is asked for, so it is listed.
        match end_session("done", true).await {
            Ok(archived) => {
                // A null result means nothing was said — no empty sessions in
                // the archive.
                if archived.is_some() {
                    self.turns.update(|t| t.retain(|x| x.queued));
                }
                self.rail_version.update(|v| *v += 1);
            }
            Err(e) => {
                // The backend clears the stream only after a successful write,
                // so on failure the conversation is still here and still
                // recoverable.
                self.set_error(format!("Could not archive this session: {e}"));
            }
        }
        self.ending.set(false);
        self.focus_input();
    }

    /// Start over, keeping what was said.
    ///
    /// This used to only clear the stream. The backend still held the
    /// conversation, so it never reached the rail, and the next message was
    /// appended to it — out of sight. Filing it first is what "stays in the
    /// rail" actually needs.
    pub(super) async fn start_new(self) {
        stop_speaking();
        if self.streaming.get_untracked() || self.ending.get_untracked() {
            return;
        }
        if self.warn_foreign_references(Filing::New).await {
            return;
        }
        self.finish_start_new().await;
    }

    async fn finish_start_new(self) {
        if self.streaming.get_untracked() || self.ending.get_untracked() {
            return;
        }
        self.error.set(None);
        self.ending.set(true);
        let queued: Vec<String> =
            self.turns.get_untracked().into_iter().filter(|x| x.queued).map(|x| x.content).collect();
        if self.provider.get_untracked().is_none() && !queued.is_empty() {
            let text = queued.iter().map(|q| format!("User: {q}")).collect::<Vec<_>>().join("\n\n");
            let _ = import_conversation(&text, false, "nomodel").await;
            self.turns.set(Vec::new());
            self.rail_version.update(|v| *v += 1);
            self.ending.set(false);
            return;
        }
        match end_session("done", false).await {
            Ok(_) => {
                self.turns.update(|t| t.retain(|x| x.queued));
                self.reading_turn.set(None);
                self.rail_version.update(|v| *v += 1);
            }
            Err(e) => self.set_error(format!("Could not make a note of this conversation: {e}")),
        }
        self.ending.set(false);
        self.focus_input();
    }

    /// Whether filing should pause on a question first.
    ///
    /// A conversation begun in one folder and carried on in another still
    /// points back at the ideas it was shown, and those live in the first
    /// folder. Filing it where it stands would drop those connections.
    async fn warn_foreign_references(&self, then: Filing) -> bool {
        if self.turns.with(|t| t.is_empty()) {
            return false;
        }
        let folder = self.folder_id.get_untracked();
        match foreign_recall_folders(folder).await {
            Ok(found) => {
                let elsewhere: Vec<ForeignReference> =
                    found.into_iter().filter(|f| f.folder_id != folder).collect();
                if elsewhere.is_empty() {
                    return false;
                }
                self.file_warning.set(Some(FileWarning { folders: elsewhere, then }));
                true
            }
            // A check that fails must never stop a conversation being filed.
            Err(_) => false,
        }
    }

    /// File where it was going, warning and all.
    pub(super) fn file_here_anyway(self) {
        let then = self.file_warning.get_untracked().map(|w| w.then);
        self.file_warning.set(None);
        match then {
            Some(Filing::Done) => leptos::task::spawn_local(async move { self.finish_done().await }),
            Some(Filing::New) => {
                leptos::task::spawn_local(async move { self.finish_start_new().await })
            }
            None => {}
        }
    }

    /// Switch to the folder the conversation's ideas live in, then file there.
    pub(super) fn file_into(self, folder: i64) {
        let then = self.file_warning.get_untracked().map(|w| w.then);
        self.file_warning.set(None);
        self.folder_id.set(folder);
        leptos::task::spawn_local(async move {
            let _ = set_current_folder(folder).await;
            match then {
                Some(Filing::Done) => self.finish_done().await,
                Some(Filing::New) => self.finish_start_new().await,
                None => {}
            }
        });
    }

    // ── voice ───────────────────────────────────────────────────────────────

    /// Turn call mode on, and everything it needs with it.
    ///
    /// One press rather than three. Call mode without the microphone open is a
    /// setting nobody asked for, and a microphone open without a voice reading
    /// the answer back is half a phone call.
    pub(super) async fn toggle_call(self, on: bool) {
        self.call_mode.set(on);
        self.clone().patch(move |s| s.call_mode = on).await;
        let mut failed = false;
        let dictation = if on { start_dictation().await } else { stop_dictation().await };
        if let Err(e) = dictation {
            self.set_error(e);
            failed = true;
            if on {
                self.call_mode.set(false);
            }
        }
        if !on || failed {
            self.clear_quiet();
            self.heard.set_value(String::new());
            self.heard_text.set(String::new());
            self.sending_in.set(None);
            self.held.set(false);
            self.queued_ref.set_value(false);
            self.hearing.set(false);
            stop_speaking();
        }
    }

    /// In a call, finishing a sentence sends it.
    ///
    /// There is no keyboard in a call, so waiting for one would be waiting
    /// forever. Held for a few seconds after the last phrase rather than sent
    /// on it: a pause mid-thought is not the end of a thought.
    pub(super) fn heard_phrase(self, text: String) {
        if !self.call_mode.get_untracked() {
            self.draft.update(|d| {
                if d.trim().is_empty() {
                    *d = text;
                } else {
                    *d = format!("{} {text}", d.trim_end());
                }
            });
            return;
        }
        // The speakers, heard back through the microphone. Kept, it would be
        // sent to the model as the next question — the reply answering itself.
        if is_echo(&text) {
            return;
        }
        self.clone().interrupt();
        let joined = {
            let now = self.heard.get_value();
            if now.is_empty() { text } else { format!("{now} {text}") }
        };
        self.heard.set_value(joined.clone());
        self.heard_text.set(joined);
        self.held.set(false);
        self.arm_send();
    }

    /// Start (or restart) the countdown to sending what has been heard.
    pub(super) fn arm_send(self) {
        self.clear_quiet();
        let silence = self.call_silence.get_untracked();
        // A wait of zero is not a fast wait, it is no wait at all: nothing
        // sends itself, and what was heard goes when Send is pressed.
        if silence <= 0.0 {
            self.sending_in.set(None);
            return;
        }
        self.sending_in.set(Some(silence));
        let sh = self.clone();
        let id = once((silence * 1000.0) as i32, move || sh.flush_call());
        self.quiet.set_value(Some(id));
    }

    pub(super) fn flush_call(self) {
        self.clear_quiet();
        self.sending_in.set(None);
        // Interrupting the model with a second question is not the same as
        // asking two — the first answer is still coming. Held until it lands.
        if self.streaming_ref.get_value() {
            self.queued_ref.set_value(true);
            return;
        }
        let said = self.heard.get_value().trim().to_string();
        self.heard.set_value(String::new());
        self.heard_text.set(String::new());
        if !said.is_empty() {
            leptos::task::spawn_local(async move {
                self.send_text(said, false, None, false, true).await;
            });
        }
    }

    /// Talking over the model: interrupt it.
    ///
    /// Fired by a transcribed phrase that is not the app's own voice, rather
    /// than by the voice detector: the detector cannot tell a person from the
    /// speakers, and every reply that started being read out was heard, taken
    /// for an interruption, and thrown away a word in.
    pub(super) fn interrupt(self) {
        if self.active_exchange.get_value().is_none() || self.interrupted.get_value() {
            return;
        }
        if !self.streaming_ref.get_value() && !self.talking.get_untracked() {
            return;
        }
        self.interrupted.set_value(true);
        stop_speaking();
        // And stop the model, rather than letting it finish an answer nobody
        // will see.
        leptos::task::spawn_local(async {
            let _ = stop_generation().await;
        });
        if !self.streaming_ref.get_value() {
            let ex = self.active_exchange.get_value();
            self.active_exchange.set_value(None);
            self.interrupted.set_value(false);
            if let Some(ex) = ex {
                self.unwind_interrupted(ex);
            }
        }
    }

    /// Undo a call-mode exchange that was talked over, so the continuation can
    /// join the message that triggered it instead of arriving as a second one.
    ///
    /// `rewind_conversation` truncates the live conversation to before `index`
    /// — dropping both the user turn and, once it landed, the assistant reply
    /// the backend already recorded — while the visible turns are sliced off
    /// the same way here, so the two never disagree about what was said.
    fn unwind_interrupted(&self, ex: Exchange) {
        self.remake.set_value(None);
        self.forking.set(None);
        self.turns.update(|t| t.truncate(ex.index));
        leptos::task::spawn_local(async move {
            let _ = rewind_conversation(ex.index).await;
        });
        let joined = [ex.text, self.heard.get_value()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let joined = joined.trim().to_string();
        self.heard.set_value(joined.clone());
        self.heard_text.set(joined);
    }

    /// Read a reply out, and offer the download when there is no voice for it.
    pub(super) fn read_turn(self, i: usize, text: String) {
        self.voice_prompt.set(None);
        self.reading_turn.set(Some(i));
        self.read_loading.set(true);
        let neural = self.voice_kind.get_untracked() == VoiceKind::Neural;
        leptos::task::spawn_local(async move {
            let started = speak(&text, neural).await;
            self.read_loading.set(false);
            if started {
                return;
            }
            if let Ok(s) = voice_status().await {
                if !s.installed {
                    self.voice_prompt.set(Some(VoicePrompt { turn: i, mb: s.download_mb }));
                }
            }
        });
    }

    /// Stop the automatic reading from the sound button on the reply it is
    /// reading.
    ///
    /// Automatic reading is the voice setting in Settings, so this is that same
    /// switch: it silences what is being said and turns the setting off, so the
    /// next chunk does not start it again.
    pub(super) fn stop_auto_read(self) {
        stop_speaking();
        // Immediately, so the very next streamed sentence is not spoken even
        // before the re-render that carries the setting change lands.
        self.voice_on.set_value(false);
        self.voice_setting.set(false);
        leptos::task::spawn_local(async move {
            self.clone().patch(|s| s.voice = "off".to_string()).await;
        });
    }

    pub(super) fn download_voice(self, i: usize, text: String) {
        self.voice_fetch.set(Some(0.0));
        leptos::task::spawn_local(async move {
            let voice_id = get_settings().await.map(|s| s.voice_id).unwrap_or_default();
            let _ = install_voice(&voice_id).await;
            self.voice_prompt.set(None);
            self.voice_fetch.set(None);
            self.read_turn(i, text);
        });
    }

    // ── Bubik, asking for things only the shell can do ──────────────────────

    async fn helper_ui(self, d: HelperUi) {
        match d.what {
            "tab" => {
                self.deep.set(None);
                if let Some(tab) = d.tab.as_deref().and_then(Tab::from_slug) {
                    self.view.set(tab);
                }
            }
            "open_conversation" => {
                if let Some(id) = d.id {
                    self.deep.set(Some(Deep::Conversation { id, flash: None, quote: None }));
                }
            }
            "open_idea" => {
                if let Some(id) = d.id {
                    self.deep.set(Some(Deep::Idea(id)));
                }
            }
            "folder" => {
                if let Some(id) = d.id {
                    self.folder_id.set(id);
                }
                self.rail_version.update(|v| *v += 1);
            }
            "archive" => self.show_archive.set(true),
            "trash" => self.show_trash.set(true),
            "folders" => self.picking_folder.set(true),
            "done" => self.done().await,
            "new" => self.start_new().await,
            "draft" => {
                self.view.set(Tab::Chat);
                self.draft.set(d.text.unwrap_or_default());
            }
            "continue" => {
                if let Some(id) = d.id {
                    self.resume(id).await;
                }
            }
            "refresh" => self.rail_version.update(|v| *v += 1),
            _ => {}
        }
    }

    // ── what the panes read ─────────────────────────────────────────────────

    pub(super) fn provider_name(&self) -> String {
        self.provider
            .get()
            .map(|p| model_name(&p.model))
            .unwrap_or_else(|| "No model — pick one".to_string())
    }

    /// What the box says when nothing has been typed.
    pub(super) fn placeholder(&self) -> String {
        match self.mode.get() {
            ChatMode::Edit => return t("chat_edit_placeholder"),
            // With no model yet, Ask says what Chat says: why it waits.
            ChatMode::Ask if self.provider.get().is_some() => return t("chat_ask_placeholder"),
            ChatMode::Ask | ChatMode::Chat => {}
        }
        if self.provider.get().is_some() {
            return t("chat_placeholder_ready");
        }
        if self.model_checked.get() {
            t("chat_placeholder_offline")
        } else {
            t("chat_placeholder_connecting")
        }
    }

    /// The grey suggestion ahead of the cursor: the part of the guess that has
    /// not been typed yet, and only while the guess is still a prefix of what
    /// is being written.
    pub(super) fn ghost(&self) -> String {
        let draft = self.draft.get();
        let suggestion = self.suggestion.get();
        // Only plain Chat gets a guess: in Ask the next words are a question
        // about the note, and in Edit an instruction for it.
        if self.streaming.get()
            || self.mode.get() != ChatMode::Chat
            || suggestion.is_empty()
            || !suggestion.to_lowercase().starts_with(&draft.to_lowercase())
            || draft.len() >= suggestion.len()
        {
            return String::new();
        }
        suggestion.chars().skip(draft.chars().count()).collect()
    }

    /// One line for the status bar: what a conversation's read did wrong.
    pub(super) fn trouble_line(trouble: &ReadTrouble) -> String {
        if trouble.error == STOPPED_READ {
            format!("Read of conversation {} stopped before it finished", trouble.session)
        } else {
            format!("Read of conversation {} failed: {}", trouble.session, trouble.error)
        }
    }
}

/// The machine asked for again, and where it stood.
pub(super) struct Retry {
    pub error: String,
    pub base: usize,
}

/// Paints a streamed reply once a frame, and stops when the exchange it belongs
/// to is let go of.
#[derive(Clone)]
struct Painter {
    live: Rc<Cell<bool>>,
    pending: Rc<Cell<bool>>,
    thought: Rc<Cell<usize>>,
    turns: RwSignal<Vec<Turn>>,
    thought_chars: RwSignal<usize>,
    raw: StoredValue<String>,
    interrupted: StoredValue<bool>,
    exchange: StoredValue<u32>,
    mine: u32,
}

impl Painter {
    fn soon(&self) {
        if self.pending.replace(true) {
            return;
        }
        let me = self.clone();
        let _ = leptos::prelude::request_animation_frame(move || me.paint());
    }

    fn paint(&self) {
        self.pending.set(false);
        // A frame can land after the window has let go of the exchange's state.
        let (Some(interrupted), Some(exchange)) =
            (self.interrupted.try_get_value(), self.exchange.try_get_value())
        else {
            return;
        };
        if !self.live.get() || interrupted || exchange != self.mine {
            return;
        }
        let Some(raw) = self.raw.try_get_value() else { return };
        let shown = visible_reply(&raw);
        let _ = self.turns.try_update(|t| {
            let Some(last) = t.last_mut() else { return };
            if last.role == "assistant" && last.content == shown {
                return;
            }
            last.role = "assistant".into();
            last.content = shown.clone();
        });
        let n = self.thought.replace(0);
        if n > 0 {
            let _ = self.thought_chars.try_update(|c| *c += n);
        }
    }

    fn stop(&self) {
        self.live.set(false);
    }
}

fn trouble_signature(p: &ExtractionProgress) -> String {
    match (&p.running, &p.last) {
        (None, Some(last)) => match &last.error {
            Some(error) => format!("{}:{}", last.session_id, error),
            None => String::new(),
        },
        _ => String::new(),
    }
}

fn refresh_review(sh: Shell) {
    leptos::task::spawn_local(async move {
        if let Ok(items) = list_review().await {
            sh.review_count.set(items.len());
        }
    });
}

/// The side a pointer is over, from the nearest `data-side` above it.
fn side_under(x: f64, y: f64) -> Option<Side> {
    let under = document().element_from_point(x as f32, y as f32)?;
    let side = under.closest("[data-side]").ok().flatten()?;
    match side.get_attribute("data-side")?.as_str() {
        "left" => Some(Side::Left),
        "right" => Some(Side::Right),
        "center" => Some(Side::Center),
        _ => None,
    }
}

// ── timers and listeners ───────────────────────────────────────────────────

fn once(ms: i32, f: impl FnOnce() + 'static) -> i32 {
    let func: js_sys::Function = Closure::once_into_js(f).unchecked_into();
    window().set_timeout_with_callback_and_timeout_and_arguments_0(&func, ms).unwrap_or(-1)
}

fn cancel_timeout(id: i32) {
    if id >= 0 {
        window().clear_timeout_with_handle(id);
    }
}

fn every(ms: i32, f: impl FnMut() + 'static) -> i32 {
    let func: js_sys::Function = Closure::<dyn FnMut()>::new(f).into_js_value().unchecked_into();
    window().set_interval_with_callback_and_timeout_and_arguments_0(&func, ms).unwrap_or(-1)
}

fn stop_interval(id: i32) {
    if id >= 0 {
        window().clear_interval_with_handle(id);
    }
}

fn listen_window(event: &'static str, f: impl FnMut(web_sys::Event) + 'static) -> js_sys::Function {
    let func: js_sys::Function = Closure::<dyn FnMut(web_sys::Event)>::new(f).into_js_value().unchecked_into();
    let _ = window().add_event_listener_with_callback(event, &func);
    func
}

fn off_window(event: &'static str, f: &js_sys::Function) {
    let _ = window().remove_event_listener_with_callback(event, f);
}

// The parts of `App.tsx` that read as names rather than as state.
pub(super) use crate::components::models::Source;

impl Shell {
    /// Whether a reply is being read out because the setting says so, or
    /// because this is a call.
    pub(super) fn voice_live(&self) -> bool {
        self.voice_setting.get() || self.call_mode.get()
    }

    /// The last read's cost line, for the status bar.
    pub(super) fn read_cost_line(&self) -> Option<String> {
        let digesting = self.digesting.get()?;
        if digesting.running.is_some() {
            return None;
        }
        super::read_button::read_cost(digesting.last.as_ref()?)
    }

    /// The conversation's own name: what the model settled, or its first words.
    pub(super) fn live_title(&self) -> String {
        let first = self.turns.with(|t| {
            t.iter()
                .find(|x| x.role == "user" && !x.content.trim().is_empty())
                .map(|x| x.content.clone())
        });
        match first {
            Some(text) => auto_name(&text, 6),
            None => String::new(),
        }
    }

    pub(super) fn is_import(&self, model: &str) -> bool {
        is_import_conversation(model)
    }

    /// What the status bar says about a reply, when the timing line is on.
    pub(super) fn timing(&self, turn: &Turn) -> Option<String> {
        turn.timing.as_ref().map(timing_line)
    }
}

/// The line under the status bar's error, and the button that fixes it.
pub(super) fn reasoning_refusal(error: &str) -> bool {
    wants_reasoning(error)
}

/// The sentence a reasoning refusal is shown as.
pub(super) fn reasoning_refused() -> &'static str {
    REASONING_REFUSED
}
