//! Bubik, the helper: the app's icon at the top left. Was `Helper.tsx`.
//!
//! Click him and he talks in a speech bubble; he also pops out by himself after
//! big moments. He cannot touch anything without a card being pressed, so the
//! whole surface is about showing what he proposes, what came of it, and how he
//! is taking it.
//!
//! The data layer — what he knows, what an action does, how a reply is read —
//! lives in `shared::helper`; this file is only what a person sees and the
//! moment-to-moment bookkeeping around it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use leptos::ev;
use leptos::html;
use leptos::portal::Portal;
use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::JsCast;

use crate::components::lists::{ContextMenu, MenuItem};
use crate::components::markdown::Markdown;
use crate::components::mic::Mic;
use crate::format::copy_text;
use crate::local::{listen_capture, listen_dom, now_ms, on_cleanup, store, stored};
use crate::on_bus;
use crate::shared::categories::category_of;
use crate::shared::chat::list_sessions;
use crate::shared::compose::{stop_generation, Token};
use crate::shared::escape::use_escape_layer;
use crate::shared::folders::current_folder;
use crate::shared::helper::{
    cancel_leave, clear_provocation, describe_action, drop_noops, find_pointable, has_personal_memories,
    helper_send, helper_system, helper_warm, is_bulk, is_dangerous, is_silent, note_provocation,
    nudge, parse_reply, run_action, stop_bulk, CardInput, HelperAction, HelperMessage, Nudge, Peep,
    HELPER_TOKEN, LEAVE, MOOD, NUDGE, PEEP, POINT, STORM_OFF_MS,
};
use crate::shared::hooks::{interval_scoped, timeout_scoped};
use crate::shared::ideas::{extraction_progress, ExtractionProgress, EXTRACTION_PROGRESS};
use crate::shared::settings::live_settings;
use crate::shared::talks::{keep_talk, migrate_talks, transcript_of, unweighed, weigh_talk, Talk};
use crate::tauri::{listen, listen_scoped};

/// What his face does, apart from what he is doing with it right now.
///
/// The brows are the whole trick: the eyes and mouth carry a little, but two
/// short strokes above them are what separate hurt from furious from curious.
struct Face {
    brows: &'static [&'static str],
    mouth: &'static str,
    eye_r: f64,
}

/// One face per mood. Kept as paths rather than as separate components so the
/// whole face is one thing to read in one place.
fn face(feeling: &str) -> Face {
    match feeling {
        "happy" => Face {
            brows: &["M14 22.6 Q16 21.4 18 22.4", "M22 22.4 Q24 21.4 26 22.6"],
            mouth: "M16.6 30.4 Q20 34.6 23.4 30.4",
            eye_r: 1.7,
        },
        // Brows up and uneven, and the mouth a small open O: listening, not
        // knowing.
        "curious" => Face {
            brows: &["M14 22.8 Q16 21.2 18 22.2", "M22 22.8 Q24 22.4 26 23"],
            mouth: "M18.4 31.4 Q20 33.6 21.6 31.4 Q20 32.6 18.4 31.4",
            eye_r: 1.9,
        },
        // Outer ends of the brows down; the mouth turned over. Not angry —
        // stung.
        "hurt" => Face {
            brows: &["M14 21.8 Q16 23 18 23.4", "M22 23.4 Q24 23 26 21.8"],
            mouth: "M17.5 32.8 Q20 30.4 22.5 32.8",
            eye_r: 1.9,
        },
        // Inner ends down, one lower than the other, and a flat line for a
        // mouth.
        "annoyed" => Face {
            brows: &["M14 22 Q16 23 18 23.6", "M22 22.6 Q24 22 26 21.6"],
            mouth: "M17.4 31.8 H22.6",
            eye_r: 1.5,
        },
        "furious" => Face {
            brows: &["M13.6 21.4 L18.4 24.2", "M26.4 21.4 L21.6 24.2"],
            mouth: "M16.8 33 Q20 29.8 23.2 33",
            eye_r: 1.4,
        },
        _ => Face { brows: &[], mouth: "M17.5 31 Q20 33.4 22.5 31", eye_r: 1.7 },
    }
}

/// The app's own fir, with a face. Eyes shut in concentration while it thinks.
#[component]
pub fn Tree(
    /// "idle" | "thinking" | "talking".
    #[prop(into)]
    mood: Signal<String>,
    #[prop(optional, into)]
    feeling: Signal<String>,
) -> impl IntoView {
    view! {
        <svg
            class=move || format!("helper-tree-svg feeling-{}", feeling.get())
            viewBox="0 0 40 52"
            aria-hidden="true"
        >
            <rect x="18" y="40" width="4" height="10" rx="1.2" fill="#b98a5e"></rect>
            <path d="M20 2 L33 20 H26 L36 33 H27 L38 43 H2 L13 33 H4 L14 20 H7 Z" fill="#7ead6f"></path>
            <path d="M20 2 L33 20 H26 L36 33 H27 L38 43 H20 Z" fill="#000" opacity="0.08"></path>
            {move || {
                if mood.get() == "thinking" {
                    view! {
                        <g
                            class="helper-focus"
                            stroke="#1d1d1b"
                            stroke-width="1.3"
                            fill="none"
                            stroke-linecap="round"
                        >
                            <path d="M14.2 25.6 Q16 27.4 17.8 25.6"></path>
                            <path d="M22.2 25.6 Q24 27.4 25.8 25.6"></path>
                            <path d="M14.4 22.6 L17.6 23.6"></path>
                            <path d="M25.6 22.6 L22.4 23.6"></path>
                            <path d="M18.6 31.6 H21.4"></path>
                        </g>
                    }
                        .into_any()
                } else {
                    let face = face(&feeling.get());
                    let talking = mood.get() == "talking";
                    view! {
                        {(!face.brows.is_empty())
                            .then(|| {
                                view! {
                                    <g
                                        stroke="#1d1d1b"
                                        stroke-width="1.2"
                                        fill="none"
                                        stroke-linecap="round"
                                    >
                                        {face
                                            .brows
                                            .iter()
                                            .map(|d| view! { <path d=*d></path> })
                                            .collect::<Vec<_>>()}
                                    </g>
                                }
                            })}
                        <g class="helper-eyes">
                            <circle cx="16" cy="26" r=face.eye_r fill="#1d1d1b"></circle>
                            <circle cx="24" cy="26" r=face.eye_r fill="#1d1d1b"></circle>
                        </g>
                        <path
                            class=if talking { "helper-mouth talking" } else { "helper-mouth" }
                            d=face.mouth
                            stroke="#1d1d1b"
                            stroke-width="1.3"
                            fill="none"
                            stroke-linecap="round"
                        ></path>
                    }
                        .into_any()
                }
            }}
        </svg>
    }
}

/// How a card got on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    Idle,
    Running,
    Done,
    Failed,
    Undone,
}

impl Seen {
    fn class(self) -> &'static str {
        match self {
            Seen::Idle => "idle",
            Seen::Running => "running",
            Seen::Done => "done",
            Seen::Failed => "failed",
            Seen::Undone => "undone",
        }
    }
}

/// One proposed action, as its card stands.
#[derive(Clone, PartialEq)]
struct Card {
    action: HelperAction,
    state: Seen,
    note: Option<String>,
    undo_id: Option<String>,
}

/// Messages the person did not type: results fed back, shown as nothing.
fn hidden(m: &HelperMessage) -> bool {
    m.role == "user" && m.content.starts_with('(')
}

/// How long a built system prompt is worth reusing.
const FRESH_MS: f64 = 45_000.0;

/// A talk left standing this long is filed where it is.
const STILL_MS: u64 = 60_000;

/// Nothing touched for this long and the app counts as free.
const QUIET_MS: f64 = 90_000.0;

/// How often he may offer to tidy up names and categories at most.
const TIDY_EVERY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;
const TIDY_KEY: &str = "bubik.tidyAt";

/// Shown to him as the person's message when he pops out to offer a tidy.
const TIDY_ASK: &str = "(The person is away and the app has been quiet. Look at the conversations in the state: some have no category, and some titles may not say what the conversation is about. If a handful would be helped by it, offer to sort them out — one short line saying what you propose, with a rename_conversations or retag_conversations card (or both) naming the actual conversations from the state. If nothing is worth changing, say one short warm line and no cards.)";

/// Said for him when he is opened knowing nothing personal yet: he starts.
const OPENER: &str = "(The person just opened you and has not said anything. You know nothing personal about them yet. Start the conversation yourself: pick one of their own ideas from the state and ask them one plain, curious question about it — what they meant, why it matters to them, where it came from. One or two short sentences, no preamble, no actions.)";

/// Keeps the guess in the person's mouth, not Bubik's.
const SUGGEST_FRAME: &str = "\n\nRight now you are not Bubik. You are guessing the person's next message to Bubik: a plain request or a direct answer to his last question. Never praise, thank or flatter Bubik, never speak as him, never comment on the chat.";

/// Added to his instructions for the reply to the answer of his opening
/// question.
const AFTER_OPENER: &str = "# Right now\n\nThe person just answered the one question you opened with. Do not ask about their ideas again — no follow-up questions about it. Take in what they said (remember it if it is personal), react in a sentence, then ask what they came to you for in the first place.";

/// Where the flying tree stands and which way its tip aims.
#[derive(Clone)]
struct Aim {
    x: f64,
    y: f64,
    angle: f64,
    hole: web_sys::DomRect,
}

impl Aim {
    /// Whether a fresh reading says the same thing, so a wave that has stopped
    /// moving does not re-render sixty times a second.
    fn same_as(&self, other: &Aim) -> bool {
        self.x == other.x
            && self.y == other.y
            && self.angle == other.angle
            && self.hole.left() == other.hole.left()
            && self.hole.top() == other.hole.top()
            && self.hole.width() == other.hole.width()
            && self.hole.height() == other.hole.height()
    }
}

const TREE_W: f64 = 46.0;
const TREE_H: f64 = 60.0;
/// The tip of the fir, as a fraction of the drawing's height.
const TIP: f64 = 2.0 / 52.0;

fn viewport() -> (f64, f64) {
    (
        window().inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
        window().inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
    )
}

fn aim_at(el: &web_sys::HtmlElement) -> Aim {
    let r = el.get_bounding_client_rect();
    let cx = r.left() + r.width() / 2.0;
    let cy = r.top() + r.height() / 2.0;
    let (width, height) = viewport();
    // Come from the middle of the window, so he never stands off the edge.
    let mut dx = width / 2.0 - cx;
    let mut dy = height / 2.0 - cy;
    if (dx * dx + dy * dy).sqrt() < 1.0 {
        dy = 1.0;
    }
    // Prefer coming from below or above: the tree is taller than wide.
    if dy.abs() < 40.0 {
        dy = if cy < height / 2.0 { 40.0 } else { -40.0 };
    }
    let len = (dx * dx + dy * dy).sqrt();
    dx /= len;
    dy /= len;
    let across = if dx != 0.0 { r.width() / 2.0 / dx.abs() } else { f64::INFINITY };
    let down = if dy != 0.0 { r.height() / 2.0 / dy.abs() } else { f64::INFINITY };
    let t = across.min(down);
    let gap = 14.0;
    let x = (cx + dx * (t + gap)).min(width - 8.0).max(8.0);
    let y = (cy + dy * (t + gap)).min(height - 8.0).max(8.0);
    // The tip points up undrawn; turn it to face the control.
    let angle = (-dx).atan2(dy) * 180.0 / std::f64::consts::PI;
    Aim { x, y, angle, hole: r }
}

/// How long a small bubble stays when nobody looks at it.
const PEEP_MS: u64 = 15_000;

fn action_block(a: &HelperAction) -> String {
    format!("```action\n{}\n```", serde_json::to_string(a).unwrap_or_default())
}

/// What he is pointing at, out of his corner.
#[derive(Clone)]
struct Pointing {
    control: String,
    say: String,
}

/// The right-click menu on one of his messages.
#[derive(Clone)]
struct SayMenu {
    x: f64,
    y: f64,
    above: f64,
    text: String,
}

/// His opening question, thought up ahead of being opened.
#[derive(Clone, PartialEq)]
enum Opener {
    Idle,
    Pending,
    Ready(String),
    Failed,
}

// The built system prompt, and when it was built. One bubble exists, so one
// cache is enough; it is thrown away after every send, because the state the
// prompt was written from may have changed by then.
thread_local! {
    static SYSTEM: RefCell<Option<(f64, String)>> = const { RefCell::new(None) };
}

fn forget_system() {
    SYSTEM.with(|c| *c.borrow_mut() = None);
}

/// Build the system prompt ahead of time, and let a local model read it.
async fn prepare(warm: bool) -> String {
    let now = now_ms();
    if let Some((at, text)) = SYSTEM.with(|c| c.borrow().clone()) {
        if now - at < FRESH_MS {
            return text;
        }
    }
    let text = helper_system().await;
    SYSTEM.with(|c| *c.borrow_mut() = Some((now, text.clone())));
    if warm {
        let text = text.clone();
        leptos::task::spawn_local(async move {
            let _ = helper_warm(&text).await;
        });
    }
    text
}

/// Every piece of the bubble that the paths below reach into. Signals are
/// `Copy`, so the whole thing is, and the methods can hand themselves to a
/// spawned task without ceremony.
#[derive(Clone, Copy)]
struct Bubble {
    enabled: RwSignal<bool>,
    asks_first: RwSignal<bool>,
    /// Set when the person stops his opening question, so its end is dropped
    /// quietly.
    stopped: StoredValue<bool>,
    /// Seconds of silence before dictation stops itself; kept with the chat's.
    mic_timeout: RwSignal<f64>,
    open: RwSignal<bool>,
    messages: RwSignal<Vec<HelperMessage>>,
    cards: RwSignal<HashMap<usize, Vec<Card>>>,
    /// What a card's own field holds — an API key. Kept apart from the cards so
    /// typing into one does not rebuild the log under the caret.
    inputs: RwSignal<HashMap<(usize, usize), String>>,
    live: RwSignal<Option<String>>,
    draft: RwSignal<String>,
    /// Ghost text for the next message; Tab takes it.
    suggestion: RwSignal<String>,
    /// His face. Set by a mood action, cleared when the bubble closes.
    feeling: RwSignal<String>,
    /// His parting line, while the window is on its way out.
    leaving: RwSignal<Option<String>>,
    error: RwSignal<Option<String>>,
    /// A line he said by himself in a small bubble, not yet opened.
    peeped: RwSignal<Option<Peep>>,
    pointing: RwSignal<Option<Pointing>>,
    aim: RwSignal<Option<Aim>>,
    /// Collecting tokens right now — the last one still under a second ago.
    talking: RwSignal<bool>,
    say_menu: RwSignal<Option<SayMenu>>,
    opener: RwSignal<Opener>,
    /// Opened while his opening question was still being thought up.
    waiting_opener: RwSignal<bool>,
    /// Whether the log was at the bottom before the last change — only then
    /// follow.
    stuck: StoredValue<bool>,
    /// Whether he already spoke first this session.
    opened: StoredValue<bool>,
    /// The talk as it was last filed, so carrying it on replaces that copy.
    kept: StoredValue<Option<Talk>>,
    quiet_stall: StoredValue<Option<leptos::prelude::TimeoutHandle>>,
    scroll: NodeRef<html::Div>,
    /// The ghost line, so a guess too long for the box can rock into view.
    ghost_box: NodeRef<html::Span>,
    anchor: NodeRef<html::Span>,
}

impl Bubble {
    fn new() -> Self {
        Self {
            enabled: RwSignal::new(true),
            asks_first: RwSignal::new(true),
            stopped: StoredValue::new(false),
            mic_timeout: RwSignal::new(30.0),
            open: RwSignal::new(false),
            messages: RwSignal::new(Vec::new()),
            cards: RwSignal::new(HashMap::new()),
            inputs: RwSignal::new(HashMap::new()),
            live: RwSignal::new(None),
            draft: RwSignal::new(String::new()),
            suggestion: RwSignal::new(String::new()),
            feeling: RwSignal::new("flat".to_string()),
            leaving: RwSignal::new(None),
            error: RwSignal::new(None),
            peeped: RwSignal::new(None),
            pointing: RwSignal::new(None),
            aim: RwSignal::new(None),
            talking: RwSignal::new(false),
            say_menu: RwSignal::new(None),
            opener: RwSignal::new(Opener::Idle),
            waiting_opener: RwSignal::new(false),
            stuck: StoredValue::new(true),
            opened: StoredValue::new(false),
            kept: StoredValue::new(None),
            quiet_stall: StoredValue::new(None),
            scroll: NodeRef::new(),
            ghost_box: NodeRef::new(),
            anchor: NodeRef::new(),
        }
    }

    /// Writing means tokens are on their way; nothing is filed mid-reply.
    fn writing(self) -> bool {
        // A bubble that is gone counts as busy, so callers stand down.
        self.live.try_with_untracked(|l| l.is_some()).unwrap_or(true)
    }

    fn patch(self, at: usize, i: usize, p: impl FnOnce(&mut Card)) {
        let _ = self.cards.try_update(|cards| {
            if let Some(list) = cards.get_mut(&at) {
                if let Some(card) = list.get_mut(i) {
                    p(card);
                }
            }
        });
    }

    fn show_cards(self, at: usize, actions: Vec<HelperAction>) {
        let _ = self.cards.try_update(|cards| {
            cards.insert(
                at,
                actions
                    .into_iter()
                    .map(|action| Card { action, state: Seen::Idle, note: None, undo_id: None })
                    .collect(),
            );
        });
    }

    /// File the talk as it stands, quietly.
    ///
    /// Called from the bubble closing, the window going, and a talk standing
    /// still for a minute — none of which may lose a word, and none of which
    /// may do it while tokens are still arriving.
    fn file(self, force: bool) {
        if self.writing() || self.messages.try_with_untracked(Vec::is_empty).unwrap_or(true) {
            return;
        }
        let Some(messages) = self.messages.try_get_untracked() else { return };
        let Some(was) = self.kept.try_get_value() else { return };
        let kept = keep_talk(&messages, was, force);
        if kept.is_some() {
            let _ = self.kept.try_set_value(kept);
        }
    }

    /// Wipe the bubble for a fresh talk. The one being left is filed first —
    /// the same as closing — so clearing the screen never loses a word of it.
    fn clear(self) {
        if self.writing() {
            return;
        }
        self.file(true);
        self.kept.set_value(None);
        self.messages.set(Vec::new());
        self.cards.set(HashMap::new());
        self.inputs.set(HashMap::new());
        self.live.set(None);
        self.draft.set(String::new());
        self.suggestion.set(String::new());
        self.error.set(None);
        clear_provocation();
        self.feeling.set("flat".to_string());
    }

    /// Stop the question he is thinking up by himself; the plain greeting
    /// comes back.
    fn stop_opener(self) {
        self.stopped.set_value(true);
        leptos::task::spawn_local(async {
            let _ = stop_generation().await;
        });
        // Gone at once, not when the model gets round to stopping.
        self.live.set(None);
        self.messages.set(Vec::new());
        self.talking.set(false);
        self.waiting_opener.set(false);
    }

    /// Open on what he said in the small bubble, with the answer already
    /// guessed.
    fn open_peep(self, p: Peep) {
        self.peeped.set(None);
        self.stuck.set_value(true);
        self.opened.set_value(true);
        let at = self.messages.with_untracked(Vec::len);
        if !p.actions.is_empty() {
            self.show_cards(at, p.actions.clone());
        }
        let content = std::iter::once(p.text.clone())
            .chain(p.actions.iter().map(action_block))
            .collect::<Vec<_>>()
            .join("\n\n");
        self.messages.update(|m| m.push(HelperMessage { role: "assistant".into(), content }));
        self.draft.set(String::new());
        self.suggestion.set(p.reply.clone());
        leptos::task::spawn_local(async {
            prepare(true).await;
        });
        self.open.set(true);
    }

    /// His opening question answered itself: show it, then guess the answer.
    fn opener_answered(self, asked: Vec<HelperMessage>, question: String) {
        let mut next = asked;
        next.push(HelperMessage { role: "assistant".into(), content: question });
        self.messages.set(next.clone());
        leptos::task::spawn_local(async move {
            self.suggest(next).await;
        });
    }

    async fn suggest(self, history: Vec<HelperMessage>) {
        let _ = self.suggestion.try_set(String::new());
        let text = prepare(false).await;
        if let Ok(s) = helper_send_suggested(&text, &history).await {
            let s = s.trim().to_string();
            if s.chars().count() <= 120 {
                let _ = self.suggestion.try_set(s);
            }
        }
    }

    /// Ask him, and let the answer land where the person is looking.
    async fn ask(self, text: String) {
        let q = text.trim().to_string();
        if q.is_empty() || self.writing() {
            return;
        }
        let _ = self.draft.try_set(String::new());
        let _ = self.suggestion.try_set(String::new());
        let Some(history) = self.messages.try_get_untracked() else { return };
        // His opening question gets one answer, then he asks what they need.
        let answering_opener = history.first().is_some_and(|m| m.content == OPENER)
            && !history.iter().any(|m| m.role == "user" && !hidden(m));
        // Read how he is being treated before he can pull a face about it.
        let mut said = history.clone();
        said.push(HelperMessage::user(q.clone()));
        note_provocation(&said);
        let note = answering_opener.then(|| AFTER_OPENER.to_string());
        let ok = self.reply(said, false, note, 0).await;
        if !ok {
            let _ = self.messages.try_set(history);
            let _ = self.draft.try_set(q);
        }
    }

    /// One turn, then any follow-ups it asked for.
    async fn reply(
        self,
        history: Vec<HelperMessage>,
        quiet: bool,
        note: Option<String>,
        depth: usize,
    ) -> bool {
        let mut history = history;
        let mut quiet = quiet;
        let mut note = note;
        let mut depth = depth;
        loop {
            let _ = self.error.try_set(None);
            let _ = self.messages.try_set(history.clone());
            let _ = self.live.try_set(Some(String::new()));
            let _ = self.stuck.try_set_value(true);

            let stall = self.quiet_stall;
            // The same `{ text }` payload every streamed answer carries.
            let tokens = listen::<Token>(HELPER_TOKEN, move |t: Token| {
                // A token can land after the bubble is gone.
                if self.stopped.try_get_value().unwrap_or(true) {
                    return;
                }
                let _ = self.live.try_update(|live| {
                    let next = format!("{}{}", live.clone().unwrap_or_default(), t.text);
                    *live = Some(next);
                });
                let _ = self.talking.try_set(true);
                if let Some(handle) = stall.try_get_value().flatten() {
                    handle.clear();
                }
                let _ = stall.try_set_value(
                    set_timeout_with_handle(
                        move || {
                            let _ = self.talking.try_set(false);
                        },
                        Duration::from_millis(1000),
                    )
                    .ok(),
                );
            })
            .await
            .ok();

            let mut next = history.clone();
            let mut more: Option<String> = None;
            let mut failed = false;
            let text = prepare(false).await;
            // Whatever happens next may change the state.
            forget_system();
            let system = match &note {
                Some(note) => format!("{text}\n\n{note}"),
                None => text,
            };
            match helper_send(&system, &history).await {
                Ok(answer) => {
                    if self.stopped.try_get_value().unwrap_or(true) {
                        let _ = self.stopped.try_set_value(false);
                        let _ = self.messages.try_set(Vec::new());
                        drop(tokens);
                        let _ = self.live.try_set(None);
                        let _ = self.talking.try_set(false);
                        return false;
                    }
                    next.push(HelperMessage { role: "assistant".into(), content: answer.clone() });
                    let parsed = parse_reply(&answer);
                    let at = next.len() - 1;
                    let spoken: Vec<HelperAction> =
                        parsed.actions.iter().filter(|a| !is_silent(a)).cloned().collect();
                    let shown = drop_noops(spoken).await;
                    if !shown.is_empty() {
                        self.show_cards(at, shown);
                    }
                    let _ = self.messages.try_set(next.clone());
                    let mut found: Vec<String> = Vec::new();
                    for action in parsed.actions.iter().filter(|a| is_silent(a)) {
                        match run_action(action, CardInput::default()).await {
                            Ok(r) => {
                                if let Some(follow) = r.follow_up {
                                    found.push(follow);
                                }
                            }
                            Err(e) => {
                                if crate::shared::helper::act(action) == "point_at" {
                                    found.push(format!(
                                        "(Could not point: {e}. Tell them where it is in words instead.)"
                                    ));
                                }
                            }
                        }
                    }
                    if !found.is_empty() && depth < 2 {
                        more = Some(found.join("\n\n"));
                    } else {
                        let for_guess = next.clone();
                        leptos::task::spawn_local(async move {
                            self.suggest(for_guess).await;
                        });
                    }
                }
                Err(e) => {
                    if self.stopped.try_get_value().unwrap_or(true) {
                        let _ = self.stopped.try_set_value(false);
                        let _ = self.messages.try_set(Vec::new());
                        drop(tokens);
                        let _ = self.live.try_set(None);
                        let _ = self.talking.try_set(false);
                        return false;
                    }
                    if quiet {
                        let _ = self.messages.try_set(Vec::new());
                    } else {
                        let _ = self.error.try_set(Some(e));
                    }
                    failed = true;
                }
            }

            drop(tokens);
            let _ = self.live.try_set(None);
            let _ = self.talking.try_set(false);
            if let Some(handle) = self.quiet_stall.try_get_value().flatten() {
                handle.clear();
            }
            let _ = self.quiet_stall.try_set_value(None);

            if failed {
                return false;
            }
            match more {
                Some(more) => {
                    history = next;
                    history.push(HelperMessage::user(more));
                    note = None;
                    quiet = false;
                    depth += 1;
                }
                None => return true,
            }
        }
    }

    fn press(self, at: usize, i: usize) {
        let Some(card) = self.cards.get_untracked().get(&at).and_then(|v| v.get(i)).cloned() else {
            return;
        };
        if matches!(card.state, Seen::Running | Seen::Done) {
            return;
        }
        self.patch(at, i, |c| c.state = Seen::Running);
        leptos::task::spawn_local(async move {
            // `keep_this` saves what was said in this bubble, and only this
            // component knows what that was — the model is never asked to
            // write the conversation back out to itself.
            let transcript = (crate::shared::helper::act(&card.action) == "keep_this")
                .then(|| transcript_of(&self.messages.try_get_untracked().unwrap_or_default()));
            let key = self.inputs.try_with_untracked(|inputs| inputs.get(&(at, i)).cloned()).flatten();
            let ran = run_action(&card.action, CardInput { key, transcript }).await;
            match ran {
                Ok(r) => {
                    // The key is gone from the screen once used.
                    let note = r.note.clone();
                    let undo_id = r.undo_id.clone();
                    self.patch(at, i, |c| {
                        c.state = Seen::Done;
                        c.note = Some(note);
                        c.undo_id = undo_id;
                    });
                    let _ = self.inputs.try_update(|inputs| {
                        inputs.remove(&(at, i));
                    });
                    forget_system();
                    let said = format!("(Done: {} — {})", describe_action(&card.action), r.note);
                    let Some(mut history) = self.messages.try_get_untracked() else { return };
                    history.push(HelperMessage::user(said.clone()));
                    match r.follow_up {
                        Some(follow) => {
                            let mut asked = history.clone();
                            asked.pop();
                            asked.push(HelperMessage::user(format!("{said}\n{follow}")));
                            self.reply(asked, false, None, 0).await;
                        }
                        None => {
                            let _ = self.messages.try_set(history);
                        }
                    }
                }
                Err(e) => {
                    self.patch(at, i, |c| {
                        c.state = Seen::Failed;
                        c.note = Some(e);
                    });
                }
            }
        });
    }

    fn undo(self, at: usize, i: usize) {
        let Some(card) = self.cards.get_untracked().get(&at).and_then(|v| v.get(i)).cloned() else {
            return;
        };
        let Some(undo_id) = card.undo_id.clone() else {
            // Never a silent nothing: a card that cannot be taken back says so.
            self.patch(at, i, |c| c.note = Some("Nothing recorded to undo on this card.".into()));
            return;
        };
        leptos::task::spawn_local(async move {
            let undo = json!({ "do": "undo", "undo_id": undo_id });
            match run_action(&undo, CardInput::default()).await {
                Ok(r) => {
                    self.patch(at, i, |c| {
                        c.state = Seen::Undone;
                        c.note = Some(r.note);
                    });
                    forget_system();
                    let said = format!("(Undone: {})", describe_action(&card.action));
                    let _ = self.messages.try_update(|m| m.push(HelperMessage::user(said)));
                }
                Err(e) => {
                    // The card stays undoable — the note carries what went
                    // wrong, in full.
                    self.patch(at, i, |c| c.note = Some(format!("Undo failed: {e}")));
                }
            }
        });
    }

    /// A big read finishing is worth a word.
    fn nudge_read(self, n: i64) {
        nudge(
            &format!("All {n} conversations are read. Want to see what came out of them?"),
            vec![json!({ "do": "open_tab", "tab": "ideas" }), json!({ "do": "open_tab", "tab": "map" })],
            None,
        );
    }

    /// Every once in a while, quietly, offer to name and categorise the pile.
    async fn maybe_offer_tidy(self) {
        let last: f64 = stored(TIDY_KEY).and_then(|s| s.parse().ok()).unwrap_or(0.0);
        if now_ms() - last < TIDY_EVERY_MS {
            return;
        }
        let here = current_folder().await.unwrap_or(1);
        let sessions = list_sessions(Some(here)).await.unwrap_or_default();
        if sessions.len() < 8 {
            return;
        }
        if sessions.iter().filter(|s| category_of(Some(s.id)).is_empty()).count() < 5 {
            return;
        }
        store(TIDY_KEY, &now_ms().to_string());
        nudge("", Vec::new(), Some(TIDY_ASK.to_string()));
    }
}

/// The guess at the person's next line, framed so it stays in their mouth.
async fn helper_send_suggested(system: &str, history: &[HelperMessage]) -> Result<String, String> {
    crate::shared::helper::helper_suggest(&format!("{system}{SUGGEST_FRAME}"), history).await
}

/// One card, with whatever stage it is at.
fn card_view(b: Bubble, at: usize, i: usize, card: Card) -> AnyView {
    let state = card.state;
    let action = card.action.clone();
    let note = card.note.clone().unwrap_or_default();
    let undo_id = card.undo_id.clone();
    let ended = matches!(state, Seen::Done | Seen::Failed | Seen::Undone);
    view! {
        <div class=format!("helper-card {}", state.class())>
            // While the card is running, a spinner rides beside what it is
            // doing — the action is happening right now.
            {(state == Seen::Running)
                .then(|| view! { <span class="spinner" aria-label="Working"></span> })}
            <span>{describe_action(&action)}</span>
            {if ended {
                let failed = state == Seen::Failed;
                view! {
                    <span class="helper-card-end">
                        <span class=if failed { "error" } else { "muted" }>{note.clone()}</span>
                        {(state == Seen::Done && undo_id.is_some())
                            .then(|| {
                                view! {
                                    <button class="btn" on:click=move |_| b.undo(at, i)>
                                        "Undo"
                                    </button>
                                }
                            })}
                    </span>
                }
                    .into_any()
            } else {
                view! {
                    <span class="helper-card-end">
                        {(crate::shared::helper::act(&action) == "set_api_key")
                            .then(|| {
                                view! {
                                    <input
                                        class="field"
                                        type="password"
                                        autocomplete="off"
                                        placeholder="Paste the key here"
                                        prop:value=move || {
                                            b.inputs
                                                .with(|inputs| {
                                                    inputs.get(&(at, i)).cloned().unwrap_or_default()
                                                })
                                        }
                                        on:input=move |ev| {
                                            let value = event_target_value(&ev);
                                            b.inputs
                                                .update(|inputs| {
                                                    inputs.insert((at, i), value);
                                                });
                                        }
                                    />
                                }
                            })}
                        {if state == Seen::Running && is_bulk(&action) {
                            view! {
                                <button class="btn" on:click=move |_| stop_bulk()>
                                    "Stop"
                                </button>
                            }
                                .into_any()
                        } else {
                            let class = if is_dangerous(&action) { "btn danger" } else { "btn btn-send" };
                            view! {
                                <button
                                    class=class
                                    disabled=state == Seen::Running
                                    on:click=move |_| b.press(at, i)
                                >
                                    {if state == Seen::Running { "Doing it…" } else { "Do it" }}
                                </button>
                            }
                                .into_any()
                        }}
                    </span>
                }
                    .into_any()
            }}
        </div>
    }
        .into_any()
}

#[component]
pub fn Helper() -> impl IntoView {
    let b = Bubble::new();

    // His face, his last word, and where he is pointing all arrive on the
    // buses `shared::helper` emits.
    on_bus!(MOOD, move |mood: String| {
        let _ = b.feeling.try_set(if mood.is_empty() { "flat".to_string() } else { mood });
    });
    on_bus!(LEAVE, move |say: String| {
        let _ = b.feeling.try_set("furious".to_string());
        let _ = b.leaving.try_set(Some(if say.is_empty() { "Right. I'm done.".to_string() } else { say }));
    });
    on_bus!(POINT, move |control: String| {
        let say = b
            .messages
            .try_with_untracked(|m| {
                m.iter().rev().find(|x| x.role == "assistant").map(|m| parse_reply(&m.content).prose)
            })
            .flatten()
            .unwrap_or_default();
        let _ = b.pointing.try_set(Some(Pointing { control, say }));
    });
    on_bus!(PEEP, move |p: Peep| {
        let _ = b.peeped.try_set(Some(p));
    });
    on_bus!(NUDGE, move |n: Nudge| {
        let _ = b.open.try_set(true);
        let _ = b.stuck.try_set_value(true);
        // A nudge that asked him to write it himself: the ask is shown as the
        // person's message — hidden, as all fed-back ones are — and his reply
        // is what pops out, with the cards it came with.
        if n.text.is_empty() {
            if let Some(ask) = n.ask.clone() {
                let history = vec![HelperMessage::user(ask)];
                let actions = n.actions.clone();
                leptos::task::spawn_local(async move {
                    b.reply(history, true, None, 0).await;
                    let len = b.messages.try_with_untracked(Vec::len).unwrap_or(0);
                    if !actions.is_empty() && len > 0 {
                        let at = len - 1;
                        let _ = b.cards.try_update(|cards| {
                            cards
                                .entry(at)
                                .or_default()
                                .extend(actions.iter().cloned().map(|action| Card {
                                    action,
                                    state: Seen::Idle,
                                    note: None,
                                    undo_id: None,
                                }));
                        });
                    }
                });
                return;
            }
        }
        let content = std::iter::once(n.text.clone())
            .chain(n.actions.iter().map(action_block))
            .collect::<Vec<_>>()
            .join("\n\n");
        let at = b.messages.try_with_untracked(Vec::len).unwrap_or(0);
        if !n.actions.is_empty() {
            b.show_cards(at, n.actions.clone());
        }
        let _ = b.messages.try_update(|m| m.push(HelperMessage { role: "assistant".into(), content }));
    });

    // Settings follow the app's own live copy, so a change made anywhere is
    // felt here without asking again.
    let live = live_settings();
    Effect::new(move |_| {
        if let Some(s) = live.get() {
            b.enabled.set(s.helper);
            b.asks_first.set(s.helper_asks_first);
            b.mic_timeout.set(s.mic_timeout_seconds);
        }
    });

    // Closing the bubble ends the talk: it is filed, his face goes back to
    // neutral, and nothing is held against anyone next time he is opened.
    Effect::new(move |_| {
        if b.open.get() {
            return;
        }
        b.file(false);
        b.feeling.set("flat".to_string());
        clear_provocation();
    });

    // A talk that has stood still for a while is filed where it is, so closing
    // the window or losing power does not take it with them.
    Effect::new(move |_| {
        let empty = b.messages.get().is_empty();
        let writing = b.live.get().is_some();
        if empty || writing {
            return;
        }
        timeout_scoped(STILL_MS, move || b.file(false));
    });

    // The window going, by any route.
    {
        let win: web_sys::EventTarget = window().into();
        listen_dom(&win, "pagehide", None, move |_| b.file(false));
        on_cleanup(move || b.file(false));
    }

    {
        // Going back over the kept talks when nothing else wants the model.
        //
        // His tokens arrive on the same event the bubble reads, so this only
        // runs with the bubble shut; and it waits for the extraction queue to
        // be idle and for the app itself to have been still, because one talk
        // weighed a minute later costs nobody anything and a stuttering app
        // costs plenty.
        let touched = StoredValue::new(now_ms());
        let busy = StoredValue::new(false);
        let win: web_sys::EventTarget = window().into();
        listen_capture(&win, "pointerdown", move |_| {
            let _ = touched.try_set_value(now_ms());
        });
        listen_capture(&win, "keydown", move |_| {
            let _ = touched.try_set_value(now_ms());
        });
        interval_scoped(20_000, move || {
            let (Some(enabled), Some(working), Some(open), Some(at)) = (
                b.enabled.try_get_untracked(),
                busy.try_get_value(),
                b.open.try_get_untracked(),
                touched.try_get_value(),
            ) else {
                return;
            };
            if !enabled || working || open || b.writing() || now_ms() - at < QUIET_MS {
                return;
            }
            let _ = busy.try_set_value(true);
            leptos::task::spawn_local(async move {
                let progress = extraction_progress().await.ok();
                if progress.as_ref().is_some_and(|p| p.running.is_some()) {
                    let _ = busy.try_set_value(false);
                    return;
                }
                match unweighed().into_iter().next() {
                    // Nothing to weigh: every once in a while he offers to tidy
                    // up.
                    None => b.maybe_offer_tidy().await,
                    Some(next) => {
                        let _ = weigh_talk(next.id).await;
                    }
                }
                let _ = busy.try_set_value(false);
            });
        });
    }

    // Talks that were filed as archived conversations move in here, once.
    leptos::task::spawn_local(async {
        migrate_talks().await;
    });

    // Closing the bubble on Escape, unless he is out pointing at something.
    Effect::new(move |_| {
        if b.open.get() && b.pointing.get().is_none() {
            use_escape_layer(move || b.open.set(false));
        }
    });

    // Pointing: close the bubble, fly to the control, dim everything else.
    Effect::new(move |_| {
        let Some(pointing) = b.pointing.get() else {
            b.aim.set(None);
            return;
        };
        let Some(el) = find_pointable(&pointing.control) else {
            b.pointing.set(None);
            return;
        };
        let options = web_sys::ScrollIntoViewOptions::new();
        options.set_block(web_sys::ScrollLogicalPosition::Nearest);
        options.set_inline(web_sys::ScrollLogicalPosition::Nearest);
        el.scroll_into_view_with_scroll_into_view_options(&options);

        // Start from his corner, then fly on the next frame.
        if let Some(anchor) = b.anchor.get_untracked() {
            let home = anchor.get_bounding_client_rect();
            b.aim.set(Some(Aim {
                x: home.left() + home.width() / 2.0,
                y: home.top() + 4.0,
                angle: 0.0,
                hole: el.get_bounding_client_rect(),
            }));
        }
        let follow = |el: &web_sys::HtmlElement, b: Bubble| {
            if !el.is_connected() {
                return;
            }
            let next = aim_at(el);
            let _ = b.aim.try_update(|aim| {
                if !aim.as_ref().is_some_and(|cur| cur.same_as(&next)) {
                    *aim = Some(next.clone());
                }
            });
        };
        // A beat at home, then off; kept on target while the layout moves.
        {
            let el = el.clone();
            timeout_scoped(40, move || follow(&el, b));
        }
        {
            let el = el.clone();
            interval_scoped(120, move || follow(&el, b));
        }

        // Any click ends it, and still reaches what was clicked. A press in the
        // first moments is the one that opened this, so it does not count.
        let armed = StoredValue::new(false);
        let done = StoredValue::new(false);
        timeout_scoped(50, move || {
            let _ = armed.try_set_value(true);
        });
        let stop = move || {
            let _ = b.pointing.try_set(None);
            let _ = b.open.try_set(true);
        };
        let win: web_sys::EventTarget = window().into();
        listen_capture(&win, "pointerdown", move |_| {
            if armed.try_get_value().unwrap_or(false) && !done.try_get_value().unwrap_or(true) {
                let _ = done.try_set_value(true);
                stop();
            }
        });
        use_escape_layer(stop);
    });

    // Think up the opening question in the background, once, after start-up
    // settles.
    //
    // One hidden request per app run; its tokens could bleed into a reply asked
    // while it is still running.
    Effect::new(move |_| {
        if !b.enabled.get() || !b.asks_first.get() {
            return;
        }
        timeout_scoped(20_000, move || {
            let (Some(opener), Some(opened)) = (b.opener.try_get_untracked(), b.opened.try_get_value()) else {
                return;
            };
            if opener != Opener::Idle || opened || has_personal_memories() {
                return;
            }
            let _ = b.opener.try_set(Opener::Pending);
            leptos::task::spawn_local(async move {
                let system = prepare(false).await;
                let asked = vec![HelperMessage::user(OPENER)];
                match helper_send(&system, &asked).await {
                    Ok(question) => {
                        let _ = b.opener.try_set(Opener::Ready(question));
                    }
                    Err(_) => {
                        let _ = b.opener.try_set(Opener::Failed);
                    }
                }
            });
        });
    });

    // Opened knowing nothing about the person: he asks first.
    Effect::new(move |_| {
        if !b.open.get()
            || b.opened.get_value()
            || !b.asks_first.get_untracked()
            || !b.messages.with_untracked(Vec::is_empty)
            || b.writing()
            || has_personal_memories()
        {
            return;
        }
        b.opened.set_value(true);
        // Only half the time, so it stays a surprise and not a routine.
        if js_sys::Math::random() < 0.5 {
            return;
        }
        match b.opener.get_untracked() {
            Opener::Ready(question) => {
                b.opener.set(Opener::Idle);
                let asked = vec![HelperMessage::user(OPENER)];
                b.messages.set(asked.clone());
                b.live.set(Some(String::new()));
                b.opener_answered(asked, question);
                b.live.set(None);
            }
            Opener::Pending => {
                // Show that he is thinking it up; the answer lands on the
                // resolution effect below.
                b.messages.set(vec![HelperMessage::user(OPENER)]);
                b.live.set(Some(String::new()));
                b.waiting_opener.set(true);
            }
            _ => {
                let asked = vec![HelperMessage::user(OPENER)];
                leptos::task::spawn_local(async move {
                    b.reply(asked, true, None, 0).await;
                });
            }
        }
    });

    // The opening question was still being thought up when he was opened.
    Effect::new(move |_| {
        if !b.waiting_opener.get() {
            return;
        }
        let question = b.opener.get();
        match question {
            Opener::Ready(question) => {
                b.opener.set(Opener::Idle);
                b.waiting_opener.set(false);
                if b.stopped.get_value() {
                    b.stopped.set_value(false);
                    b.messages.set(Vec::new());
                    b.live.set(None);
                    return;
                }
                b.opener_answered(vec![HelperMessage::user(OPENER)], question);
                b.live.set(None);
            }
            Opener::Failed => {
                b.opener.set(Opener::Idle);
                b.waiting_opener.set(false);
                b.stopped.set_value(false);
                b.messages.set(Vec::new());
                b.live.set(None);
            }
            _ => {}
        }
    });

    // A big read finishing is worth a word.
    {
        let most = StoredValue::new(0_i64);
        let was_running = StoredValue::new(false);
        listen_scoped(EXTRACTION_PROGRESS, move |p: ExtractionProgress| {
            let (Some(seen), Some(running)) = (most.try_get_value(), was_running.try_get_value()) else {
                return;
            };
            if p.running.is_some() {
                let _ = was_running.try_set_value(true);
                let _ = most.try_set_value(seen.max(p.pending + 1));
            } else if running && p.pending == 0 {
                if seen >= 5 {
                    b.nudge_read(seen);
                }
                let _ = was_running.try_set_value(false);
                let _ = most.try_set_value(0);
            }
        });
    }

    // A word on the side: a small bubble, gone after a while if ignored.
    Effect::new(move |_| {
        if b.peeped.get().is_none() {
            return;
        }
        timeout_scoped(PEEP_MS, move || {
            let _ = b.peeped.try_set(None);
        });
    });

    // Follow the log down, but only when it was already at the bottom.
    Effect::new(move |_| {
        let _ = b.messages.get();
        let _ = b.live.get();
        let _ = b.cards.get();
        let _ = b.open.get();
        if !b.stuck.get_value() {
            return;
        }
        if let Some(el) = b.scroll.get_untracked() {
            let options = web_sys::ScrollToOptions::new();
            options.set_top(f64::from(el.scroll_height()));
            el.scroll_to_with_scroll_to_options(&options);
        }
    });

    // What he is doing with his face: idle, thinking up a reply, or talking.
    // Thinking until the first word arrives; only then does he bounce, and only
    // while words are still arriving — a stale talk reads as playback, not
    // life. The mouth also waits for words, not tokens: a reply that streams
    // only an action block has tokens arriving but nothing said, and a tree
    // mouthing silently at a card is a bug.
    let mood = Memo::new(move |_| match b.live.get() {
        None => "idle".to_string(),
        Some(live) => {
            if parse_reply(&live).prose.is_empty() || !b.talking.get() {
                "thinking".to_string()
            } else {
                "talking".to_string()
            }
        }
    });
    let spoke_first = Memo::new(move |_| {
        b.messages.with(|m| m.first().is_some_and(|m| m.content == OPENER))
    });
    let opener_live = Memo::new(move |_| {
        spoke_first.get()
            && b.messages.with(Vec::len) == 1
            && b.live.with(|l| l.as_ref().is_some_and(|t| parse_reply(t).prose.is_empty()))
    });

    // The rest of the guess, while what is typed still agrees with it.
    let ghost = Memo::new(move |_| {
        let draft = b.draft.get();
        let suggestion = b.suggestion.get();
        if b.live.get().is_some() || suggestion.is_empty() {
            return String::new();
        }
        let typed = draft.chars().count();
        if typed >= suggestion.chars().count() {
            return String::new();
        }
        if !suggestion.to_lowercase().starts_with(&draft.to_lowercase()) {
            return String::new();
        }
        suggestion.chars().skip(typed).collect()
    });

    // A guess wider than the box rocks slowly from end to end, so all of it is
    // read.
    Effect::new(move |_| {
        let ghost = ghost.get();
        let _ = b.draft.get();
        let Some(box_el) = b.ghost_box.get() else {
            return;
        };
        let Some(run) = box_el.first_element_child() else {
            return;
        };
        let over = (run.scroll_width() - box_el.client_width()).max(0) as f64;
        let _ = web_sys::HtmlElement::style(&box_el).set_property("--ghost-over", &format!("{over}px"));
        let _ = box_el.class_list().toggle_with_force("roving", over > 2.0);
        let _ = ghost;
    });

    let anchor_class = move || {
        let open = b.open.get() && b.pointing.get().is_none();
        let mood = mood.get();
        format!(
            "helper-anchor top{}{}{}",
            if open { " open" } else { "" },
            if mood != "idle" { format!(" {mood}") } else { String::new() },
            if b.pointing.get().is_some() { " away" } else { "" },
        )
    };

    let body = move || {
        view! {
        <span node_ref=b.anchor class=anchor_class>
            // He has had enough and is on his way out, taking the app with him.
            // Over everything, because in a few seconds there is no everything
            // — and unmissable, so it never looks like the app fell over on its
            // own. Nothing is lost: the draft and the conversation are already
            // on disk.
            {move || {
                b.leaving
                    .get()
                    .map(|say| {
                        view! {
                            <Portal>
                                <div
                                    class="bubik-leaving"
                                    role="alertdialog"
                                    aria-live="assertive"
                                    style=format!("--leave-ms: {STORM_OFF_MS}ms")
                                >
                                    <div class="bubik-leaving-tree">
                                        <Tree mood="idle" feeling="furious"></Tree>
                                    </div>
                                    <p class="bubik-leaving-say">{say.clone()}</p>
                                    <p class="bubik-leaving-note">
                                        "Closing. Nothing you wrote is lost."
                                    </p>
                                    <button
                                        type="button"
                                        class="btn bubik-leaving-stay"
                                        on:click=move |_| {
                                            cancel_leave();
                                            b.leaving.set(None);
                                        }
                                    >
                                        "Keep it open"
                                    </button>
                                    <span class="bubik-leaving-bar" aria-hidden="true"></span>
                                </div>
                            </Portal>
                        }
                    })
            }}

            {move || {
                let Some(pointing) = b.pointing.get() else {
                    return ().into_any();
                };
                let Some(aim) = b.aim.get() else {
                    return ().into_any();
                };
                let (width, height) = viewport();
                let hole = format!(
                    "left: {}px; top: {}px; width: {}px; height: {}px",
                    aim.hole.left() - 6.0,
                    aim.hole.top() - 6.0,
                    aim.hole.width() + 12.0,
                    aim.hole.height() + 12.0,
                );
                let flyer = format!(
                    "left: {}px; top: {}px; width: {}px; height: {}px; transform-origin: 50% {}%; transform: rotate({}deg)",
                    aim.x - TREE_W / 2.0,
                    aim.y - TREE_H * TIP,
                    TREE_W,
                    TREE_H,
                    TIP * 100.0,
                    aim.angle,
                );
                let say_at = format!(
                    "left: {}px; top: {}px",
                    (aim.x - 140.0).max(12.0).min(width - 292.0),
                    if aim.y > height / 2.0 {
                        (aim.y - TREE_H - 90.0).max(12.0)
                    } else {
                        (aim.y + TREE_H + 12.0).min(height - 90.0)
                    },
                );
                view! {
                    <Portal>
                        <div class="bubik-point" aria-live="polite">
                            <div class="bubik-hole" style=hole.clone()></div>
                            <div class="bubik-flyer" style=flyer.clone()>
                                <Tree mood="idle"></Tree>
                            </div>
                            {(!pointing.say.is_empty())
                                .then(|| {
                                    view! {
                                        <div class="bubik-point-say" style=say_at.clone()>
                                            {pointing.say.clone()}
                                            <span class="muted">
                                                " — click anywhere to go on"
                                            </span>
                                        </div>
                                    }
                                })}
                        </div>
                    </Portal>
                }
                    .into_any()
            }}

            <button
                type="button"
                class="helper-tree"
                data-tip=move || (!b.open.get()).then_some("Need a hand? Ask Bubik")
                aria-label="Open Bubik"
                on:pointerenter=move |_| {
                    leptos::task::spawn_local(async {
                        prepare(false).await;
                    });
                }
                on:click=move |_| {
                    if !b.open.get() {
                        if let Some(p) = b.peeped.get() {
                            b.open_peep(p);
                            return;
                        }
                    }
                    if !b.open.get_untracked() {
                        leptos::task::spawn_local(async {
                            prepare(true).await;
                        });
                    }
                    b.open.update(|open| *open = !*open);
                }
            >
                <Tree mood=mood feeling=b.feeling></Tree>
            </button>

            {move || {
                (!b.open.get() && b.pointing.get().is_none())
                    .then(|| b.peeped.get())
                    .flatten()
                    .map(|p| {
                        let text = p.text.clone();
                        view! {
                            <button
                                type="button"
                                class="helper-peep"
                                aria-live="polite"
                                on:click=move |_| {
                                    if let Some(p) = b.peeped.get_untracked() {
                                        b.open_peep(p);
                                    }
                                }
                            >
                                {text}
                            </button>
                        }
                    })
            }}

            {move || {
                b.say_menu
                    .get()
                    .map(|menu| {
                        view! {
                            <ContextMenu
                                x=menu.x
                                y=menu.y
                                above=menu.above
                                items=vec![
                                    MenuItem::new("Copy", Callback::new({
                                        let text = menu.text.clone();
                                        move |()| copy_text(&text)
                                    })),
                                ]
                                on_close=Callback::new(move |()| b.say_menu.set(None))
                            />
                        }
                    })
            }}

            {move || {
                (b.open.get() && b.pointing.get().is_none())
                    .then(|| {
                        view! {
                            <div class="helper-bubble" role="dialog" aria-label="Bubik">
                                <div class="helper-name">
                                    "Bubik"
                                    {(b.messages.with(Vec::len) > 0)
                                        .then(|| {
                                            view! {
                                                <button
                                                    type="button"
                                                    class="helper-clear"
                                                    on:click=move |_| b.clear()
                                                    disabled=move || b.live.get().is_some()
                                                    title="Clear this talk"
                                                >
                                                    "Clear"
                                                </button>
                                            }
                                        })}
                                </div>
                                <div
                                    class="helper-log"
                                    node_ref=b.scroll
                                    on:scroll=move |ev: ev::Event| {
                                        if let Some(el) = ev
                                            .current_target()
                                            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                                        {
                                            b.stuck
                                                .set_value(
                                                    el.scroll_height() - el.scroll_top()
                                                        - el.client_height() < 24,
                                                );
                                        }
                                    }
                                >
                                    {move || {
                                        (!spoke_first.get())
                                            .then(|| {
                                                view! {
                                                    <p class="helper-say">
                                                        "Hi, I'm Bubik. What do you need?"
                                                    </p>
                                                }
                                            })
                                    }}
                                    {move || {
                                        b.messages
                                            .get()
                                            .into_iter()
                                            .enumerate()
                                            .map(|(at, m)| {
                                                if m.role == "user" {
                                                    if hidden(&m) {
                                                        return ().into_any();
                                                    }
                                                    return view! {
                                                        <p class="helper-you">{m.content}</p>
                                                    }
                                                        .into_any();
                                                }
                                                let prose = parse_reply(&m.content).prose;
                                                let cards = move || {
                                                    b.cards
                                                        .get()
                                                        .get(&at)
                                                        .cloned()
                                                        .unwrap_or_default()
                                                        .into_iter()
                                                        .enumerate()
                                                        .map(|(i, card)| card_view(b, at, i, card))
                                                        .collect::<Vec<_>>()
                                                };
                                                view! {
                                                    <div
                                                        class="helper-say"
                                                        on:contextmenu=move |ev: ev::MouseEvent| {
                                                            ev.prevent_default();
                                                            if let Some(el) = ev
                                                                .current_target()
                                                                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                                                            {
                                                                let bounds = el.get_bounding_client_rect();
                                                                b.say_menu
                                                                    .set(
                                                                        Some(SayMenu {
                                                                            x: bounds.left(),
                                                                            y: bounds.bottom() + 4.0,
                                                                            above: bounds.top(),
                                                                            text: prose.clone(),
                                                                        }),
                                                                    );
                                                            }
                                                        }
                                                    >
                                                        {(!prose.is_empty())
                                                            .then(|| view! { <Markdown text=prose.clone()></Markdown> })}
                                                        {cards}
                                                    </div>
                                                }
                                                    .into_any()
                                            })
                                            .collect::<Vec<_>>()
                                    }}
                                    {move || {
                                        if opener_live.get() {
                                            view! {
                                                <div class="helper-say helper-opener">
                                                    <p>
                                                        "Hold on — I want to ask you something first… "
                                                        <span class="helper-dots" aria-label="Thinking">
                                                            <i></i>
                                                            <i></i>
                                                            <i></i>
                                                        </span>
                                                    </p>
                                                    <span class="helper-opener-do">
                                                        <button
                                                            type="button"
                                                            class="btn"
                                                            on:click=move |_| b.stop_opener()
                                                            title="Skip his question and ask your own"
                                                        >
                                                            "Stop — I'll ask"
                                                        </button>
                                                    </span>
                                                </div>
                                            }
                                                .into_any()
                                        } else if b.live.get().is_some() {
                                            let prose = b
                                                .live
                                                .with(|l| l.as_ref().map(|t| parse_reply(t).prose).unwrap_or_default());
                                            view! {
                                                <div class="helper-say">
                                                    {if prose.is_empty() {
                                                        view! {
                                                            <span class="helper-dots" aria-label="Thinking">
                                                                <i></i>
                                                                <i></i>
                                                                <i></i>
                                                            </span>
                                                        }
                                                            .into_any()
                                                    } else {
                                                        view! { <Markdown text=prose.clone()></Markdown> }.into_any()
                                                    }}
                                                </div>
                                            }
                                                .into_any()
                                        } else {
                                            ().into_any()
                                        }
                                    }}
                                    {move || b.error.get().map(|e| view! { <p class="error">{e}</p> })}
                                </div>
                                <div class="helper-big" aria-hidden="true">
                                    <Tree mood=mood feeling=b.feeling></Tree>
                                </div>
                                <form
                                    class="helper-input"
                                    on:submit=move |ev: ev::SubmitEvent| {
                                        ev.prevent_default();
                                        let draft = b.draft.get_untracked();
                                        leptos::task::spawn_local(async move {
                                            b.ask(draft).await;
                                        });
                                    }
                                >
                                    <span class="helper-field">
                                        {move || {
                                            let rest = ghost.get();
                                            (!rest.is_empty())
                                                .then(|| {
                                                    view! {
                                                        <span
                                                            class="helper-ghost"
                                                            node_ref=b.ghost_box
                                                            aria-hidden="true"
                                                        >
                                                            <span class="helper-ghost-run">
                                                                <span class="helper-ghost-typed">
                                                                    {b.draft.get()}
                                                                </span>
                                                                {rest}
                                                                <kbd>"Tab"</kbd>
                                                            </span>
                                                        </span>
                                                    }
                                                })
                                        }}
                                        <input
                                            class="field"
                                            autofocus=true
                                            placeholder=move || {
                                                if ghost.get().is_empty() {
                                                    "Tidy my folders, pick a model, undo that import…"
                                                } else {
                                                    ""
                                                }
                                            }
                                            prop:value=move || b.draft.get()
                                            on:input=move |ev| {
                                                b.draft.set(event_target_value(&ev));
                                            }
                                            on:keydown=move |ev: ev::KeyboardEvent| {
                                                if ev.key() == "Tab"
                                                    && !ghost.get_untracked().is_empty()
                                                    && !ev.shift_key()
                                                {
                                                    ev.prevent_default();
                                                    b.draft.set(b.suggestion.get_untracked());
                                                }
                                            }
                                        />
                                        <span class="helper-mic">
                                            <Mic
                                                compact=true
                                                on_phrase=Callback::new(move |text: String| {
                                                    b.draft
                                                        .update(|d| {
                                                            *d = if d.trim().is_empty() {
                                                                text.clone()
                                                            } else {
                                                                format!("{} {text}", d.trim_end())
                                                            };
                                                        });
                                                })
                                                timeout_seconds=Signal::derive(move || b.mic_timeout.get())
                                                on_timeout_change=Callback::new(|_| {})
                                            />
                                        </span>
                                    </span>
                                    <button
                                        class="btn btn-send"
                                        type="submit"
                                        disabled=move || {
                                            b.draft.get().trim().is_empty() || b.live.get().is_some()
                                        }
                                    >
                                        "Ask"
                                    </button>
                                </form>
                            </div>
                        }
                    })
            }}
        </span>
        }
    };

    view! { <Show when=move || b.enabled.get()>{body}</Show> }
}
