//! Asking a folder anything, and reading the answer back. Was `Ask.tsx`.
//!
//! The map and the ideas are what was taken out of the conversations; Make
//! turns them into a document. This is the plainer thing in between: a
//! question, answered from what was actually said, read here and not filed.
//! The folder is chosen on the page rather than taken from the one being
//! worked in, because the question is often about somewhere else.
//!
//! A question still being answered outlives the page it was asked from.
//! Leaving for another tab unmounts this, and coming back shows the answer
//! where it has got to rather than an empty page — which is why the state
//! below lives outside the component.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use serde::{Deserialize, Serialize};

use crate::components::kit::{Select, SelectOption};
use crate::components::markdown::Markdown;
use crate::format::long_date;
use crate::icons::{
    IconCheck, IconClose, IconFolder, IconPencil, IconPlus, IconRepeat, IconSend, IconStop,
};
use crate::local::{fresh_id, now_iso, now_ms, store, stored};
use crate::shared::chat::{wants_reasoning, REASONING_REFUSED};
use crate::shared::compose::{
    ask_clear, ask_load, ask_send, stop_generation, Packed, Token, ASK_REASONING, ASK_TOKEN,
};
use crate::shared::folders::{list_folders, Folder, ROOT_FOLDER};
use crate::shared::hooks::{use_remembered_text, use_undoable};
use crate::shared::notice::enable_reasoning_for;
use crate::shared::settings::{get_settings, save_settings, Preset, Settings, SETTINGS_CHANGED};
use crate::shared::small::STALL_MS;
use crate::tauri::{listen, listen_scoped};

/// One question and the answer it has so far.
#[derive(Clone, Debug)]
struct Turn {
    asked: String,
    answer: String,
}

/// A question that was answered, kept for the rail.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Asked {
    id: String,
    asked: String,
    answer: String,
    /// Which folder it was asked of; `None` is every folder.
    #[serde(default)]
    folder: Option<i64>,
    at: String,
}

/// Where past questions are kept. The backend's ask conversation is cleared
/// whenever the folder changes, so this is the only record of what was asked.
const ASKED_KEY: &str = "aigraph-asked";
const ASKED_MAX: usize = 200;

/// The folder picker's value for "every folder at once".
const ALL: &str = "all";

fn load_asked() -> Vec<Asked> {
    stored(ASKED_KEY).and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default()
}

fn store_asked(list: &[Asked]) {
    // Full or blocked: the rail just forgets on restart.
    if let Ok(raw) = serde_json::to_string(&list[..list.len().min(ASKED_MAX)]) {
        store(ASKED_KEY, &raw);
    }
}

/// What the page is in the middle of, kept outside it.
///
/// These are `Arc` signals rather than plain ones for one reason: a signal
/// belongs to the component that made it and is dropped with it, and a reply
/// still arriving after the page has been left would then be written into
/// nothing. `Arc` signals live as long as the window.
#[derive(Clone)]
struct Kept {
    folder: ArcRwSignal<Option<i64>>,
    packed: ArcRwSignal<Option<Packed>>,
    thread: ArcRwSignal<Vec<Turn>>,
    busy: ArcRwSignal<bool>,
    error: ArcRwSignal<Option<String>>,
    /// Every question answered here, newest first. Kept with the rest because
    /// a reply landing after the page was left still belongs in the rail, and
    /// every change is written through to storage anyway.
    asked: ArcRwSignal<Vec<Asked>>,
}

thread_local! {
    static KEPT: RefCell<Option<Kept>> = const { RefCell::new(None) };
    /// When anything last came back, for noticing a model that has gone quiet.
    static LAST_CHUNK: Cell<f64> = const { Cell::new(0.0) };
    /// Whether this question has had anything back yet. A local model reading
    /// a long folder sends nothing for minutes while it prefills, and is not
    /// stalled.
    static FIRST_CHUNK: Cell<bool> = const { Cell::new(false) };
    /// Bumped per question, and on giving up — a request let go of can still
    /// settle later, and must not touch the page when it does.
    static EXCHANGE: Cell<u64> = const { Cell::new(0) };
    /// Which folder the kept thread and material belong to; the outer `None`
    /// is the TypeScript's `undefined`, meaning nothing has been loaded yet.
    static LOADED_FOR: Cell<Option<Option<i64>>> = const { Cell::new(None) };
    /// A past question clicked in the rail of another folder, put back into
    /// the chat once that folder has loaded.
    static RESTORING: RefCell<Option<Asked>> = const { RefCell::new(None) };
    /// The question a reasoning refusal was had on, so it can be asked again.
    static FAILED: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Streamed text lands in the kept thread whether or not the page is
    /// shown, so the listener is started once and never let go.
    static LISTENING: Cell<bool> = const { Cell::new(false) };
}

fn kept(initial_folder: i64) -> Kept {
    KEPT.with(|slot| {
        slot.borrow_mut()
            .get_or_insert_with(|| Kept {
                folder: ArcRwSignal::new(Some(initial_folder)),
                packed: ArcRwSignal::new(None),
                thread: ArcRwSignal::new(Vec::new()),
                busy: ArcRwSignal::new(false),
                error: ArcRwSignal::new(None),
                asked: ArcRwSignal::new(load_asked()),
            })
            .clone()
    })
}

/// The kept state. Its readers are all on the page, which mounts it first;
/// the root folder is only a floor for the impossible case.
fn kept_now() -> Kept {
    let existing = KEPT.with(|slot| slot.borrow().clone());
    existing.unwrap_or_else(|| kept(ROOT_FOLDER))
}

// One signal by name, so a view closure can read it without having to hold a
// copy of everything the page keeps.
fn kept_folder() -> ArcRwSignal<Option<i64>> {
    kept_now().folder
}

fn kept_packed() -> ArcRwSignal<Option<Packed>> {
    kept_now().packed
}

fn kept_thread() -> ArcRwSignal<Vec<Turn>> {
    kept_now().thread
}

fn kept_busy() -> ArcRwSignal<bool> {
    kept_now().busy
}

fn kept_error() -> ArcRwSignal<Option<String>> {
    kept_now().error
}

fn kept_asked() -> ArcRwSignal<Vec<Asked>> {
    kept_now().asked
}

fn last_chunk() -> f64 {
    LAST_CHUNK.with(Cell::get)
}

fn stamp_chunk() {
    LAST_CHUNK.with(|c| c.set(now_ms()));
    FIRST_CHUNK.with(|c| c.set(true));
}

/// Bump the exchange count and return the question it now belongs to.
fn next_exchange() -> u64 {
    EXCHANGE.with(|c| {
        let n = c.get() + 1;
        c.set(n);
        n
    })
}

fn exchange() -> u64 {
    EXCHANGE.with(Cell::get)
}

fn listen_for_tokens() {
    if LISTENING.replace(true) {
        return;
    }
    let sub = listen::<Token>(ASK_TOKEN, |t| {
        stamp_chunk();
        kept_thread().update(|thread| {
            if let Some(last) = thread.last_mut() {
                last.answer.push_str(&t.text);
            }
        });
    });
    leptos::task::spawn_local(async move {
        if let Ok(sub) = sub.await {
            // Never let go: text arriving while another tab is open is still
            // this page's answer.
            std::mem::forget(sub);
        }
    });
    let sub = listen::<Token>(ASK_REASONING, |_| stamp_chunk());
    leptos::task::spawn_local(async move {
        if let Ok(sub) = sub.await {
            std::mem::forget(sub);
        }
    });
}

/// A first guess at what to call a kept question, from the question itself:
/// one line, no trailing punctuation, short enough to read on a button.
fn suggest_preset_name(question: &str) -> String {
    let one_line = question.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = one_line.trim_end_matches(['?', '.', '!']);
    let short = if clean.chars().count() > 48 {
        let cut: String = clean.chars().take(45).collect();
        format!("{}…", cut.trim_end())
    } else {
        clean.to_string()
    };
    let mut rest = short.chars();
    match rest.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), rest.as_str()),
        None => String::new(),
    }
}

/// Ask one question, keeping what streams back in the thread.
///
/// The draft is cleared here rather than by the caller because a retry — the
/// model refusing to answer with reasoning off — comes back through here.
fn ask(question: String, draft: RwSignal<String>) {
    let text = question.trim().to_string();
    if text.is_empty() {
        return;
    }
    let mine = next_exchange();
    LAST_CHUNK.with(|c| c.set(now_ms()));
    FIRST_CHUNK.with(|c| c.set(false));
    kept_error().set(None);
    kept_busy().set(true);
    // A retry comes back here after the page may have gone.
    let _ = draft.try_set(String::new());
    kept_thread().update(|t| t.push(Turn { asked: text.clone(), answer: String::new() }));

    leptos::task::spawn_local(async move {
        let mut retry = false;
        match ask_send(&text).await {
            Ok(reply) => {
                if exchange() != mine {
                    return;
                }
                // The whole reply, in place of what streamed: a stop keeps what
                // had arrived, and this is that, exactly.
                kept_thread().update(|t| {
                    if let Some(last) = t.last_mut() {
                        last.answer = reply.clone();
                    }
                });
                if !reply.trim().is_empty() {
                    let entry = Asked {
                        // The time, and a little noise, so two kept in the same
                        // millisecond are still told apart.
                        id: fresh_id(),
                        asked: text.clone(),
                        answer: reply,
                        folder: kept_folder().get_untracked(),
                        at: now_iso(),
                    };
                    kept_asked().update(|list| {
                        list.insert(0, entry.clone());
                        store_asked(list.as_slice());
                    });
                }
            }
            Err(e) => {
                if exchange() != mine {
                    return;
                }
                retry = enable_reasoning_for(&e).await;
                if !retry {
                    FAILED.with(|f| *f.borrow_mut() = Some(text.clone()));
                    kept_error().set(Some(e));
                }
                // The turn goes back: it was never answered.
                kept_thread().update(|t| {
                    t.pop();
                });
            }
        }
        if exchange() == mine {
            kept_busy().set(false);
        }
        if retry {
            ask(text, draft);
        }
    });
}

#[component]
pub fn Ask(initial_folder: i64, local: bool) -> impl IntoView {
    // The kept state is made on the first mount and reused after that.
    kept(initial_folder);

    let folders = RwSignal::new(Vec::<Folder>::new());
    let presets = RwSignal::new(Vec::<Preset>::new());
    let draft = use_remembered_text(Signal::stored("draft.ask".to_string()));
    let undo = use_undoable(draft);
    // Writing a new question to keep as a button, or removing old ones.
    let adding = RwSignal::new(false);
    // The preset being edited (its name and prompt), when one is.
    let editing = RwSignal::new(None::<Preset>);
    let edit_name = RwSignal::new(String::new());
    let edit_prompt = RwSignal::new(String::new());
    // The side panel of questions asked before, closed until wanted.
    let side_open = RwSignal::new(false);
    let new_name = RwSignal::new(String::new());
    let new_prompt = use_remembered_text(Signal::stored("draft.ask.newPrompt".to_string()));
    let end = NodeRef::<html::Div>::new();

    leptos::task::spawn_local(async move {
        if let Ok(all) = list_folders().await {
            let _ = folders.try_set(all);
        }
    });
    leptos::task::spawn_local(async move {
        if let Ok(s) = get_settings().await {
            let _ = presets.try_set(s.ask_presets);
        }
    });
    // Presets are edited in Settings too, so they are followed rather than
    // read once.
    listen_scoped::<Settings>(SETTINGS_CHANGED, move |s| {
        let _ = presets.try_set(s.ask_presets);
    });


    // A different folder is different material, so the answers about the last
    // one go with it.
    Effect::new(move |_| {
        let folder = kept_folder().get();
        // Back from another tab: the same folder, so what was there stays.
        if LOADED_FOR.with(Cell::get) == Some(folder) {
            return;
        }
        LOADED_FOR.with(|c| c.set(Some(folder)));
        kept_packed().set(None);
        let back = RESTORING.with(RefCell::take);
        kept_thread().set(
            back.map_or_else(Vec::new, |a| vec![Turn { asked: a.asked, answer: a.answer }]),
        );
        kept_error().set(None);
        leptos::task::spawn_local(async move {
            match ask_load(folder).await {
                Ok(p) => {
                    let _ = kept_packed().try_set(Some(p));
                }
                Err(e) => {
                    let _ = kept_error().try_set(Some(e));
                }
            }
        });
    });

    listen_for_tokens();

    // A model that has gone silent — a local server that died, a request lost
    // on the way — would otherwise leave the page waiting with the box locked.
    let ticker = StoredValue::new(None::<IntervalHandle>);
    // Leaving the page puts the watchdog down with the rest of it; coming back
    // starts it again, and the clock it reads has not been reset, so a wait
    // that went quiet while away is called off the moment it is looked at.
    crate::local::on_cleanup(move || {
        if let Some(handle) = ticker.try_get_value().flatten() {
            handle.clear();
        }
    });
    Effect::new(move |_| {
        // One ticker at a time. An effect that re-ran without clearing its
        // last one would leave two calling the same wait off, and the exchange
        // count would be bumped twice for one silence.
        if let Some(previous) = ticker.get_value() {
            previous.clear();
            ticker.set_value(None);
        }
        if !kept_busy().get() {
            return;
        }
        let handle = set_interval_with_handle(
            move || {
                if now_ms() - last_chunk() < STALL_MS {
                    return;
                }
                if local && !FIRST_CHUNK.with(Cell::get) {
                    return;
                }
                next_exchange();
                let _ = kept_busy().try_set(false);
                kept_thread().update(|t| {
                    if t.last().is_some_and(|x| x.answer.is_empty()) {
                        t.pop();
                    }
                });
                let _ = kept_error().try_set(Some(
                    "The model stopped answering, so the wait was called off. Ask again to retry."
                        .to_string(),
                ));
                leptos::task::spawn_local(async move {
                    let _ = stop_generation().await;
                });
            },
            Duration::from_millis(1000),
        )
        .ok();
        ticker.set_value(handle);
    });

    // The newest answer is what the eye wants, so the thread follows it.
    Effect::new(move |_| {
        kept_thread().track();
        let Some(el) = end.get() else { return };
        let to = web_sys::ScrollIntoViewOptions::new();
        to.set_behavior(web_sys::ScrollBehavior::Smooth);
        el.scroll_into_view_with_scroll_into_view_options(&to);
    });

    let ask_question = Callback::new(move |question: String| ask(question, draft));

    let save_presets = Callback::new(move |next: Vec<Preset>| {
        leptos::task::spawn_local(async move {
            let mut next_settings = match get_settings().await {
                Ok(c) => c,
                Err(e) => {
                    let _ = kept_error().try_set(Some(e));
                    return;
                }
            };
            next_settings.ask_presets = next.clone();
            match save_settings(&next_settings).await {
                Ok(_) => {
                    let _ = presets.try_set(next);
                }
                Err(e) => {
                    let _ = kept_error().try_set(Some(e));
                }
            }
        });
    });

    let add_preset = move || {
        let name = new_name.get_untracked().trim().to_string();
        let prompt = new_prompt.get_untracked().trim().to_string();
        if name.is_empty() || prompt.is_empty() {
            return;
        }
        let mut next = presets.get_untracked();
        next.push(Preset {
            id: format!("ask-own-{}", fresh_id()),
            name,
            prompt,
            format: "markdown".to_string(),
        });
        save_presets.run(next);
        adding.set(false);
        new_name.set(String::new());
        new_prompt.set(String::new());
    };

    let save_edit_preset = move || {
        let Some(being_edited) = editing.get_untracked() else { return };
        let name = edit_name.get_untracked().trim().to_string();
        let prompt = edit_prompt.get_untracked().trim().to_string();
        if name.is_empty() || prompt.is_empty() {
            return;
        }
        let next: Vec<Preset> = presets.with_untracked(|all| {
            all.iter()
                .map(|p| {
                    if p.id == being_edited.id {
                        Preset { name: name.clone(), prompt: prompt.clone(), ..p.clone() }
                    } else {
                        p.clone()
                    }
                })
                .collect()
        });
        save_presets.run(next);
        editing.set(None);
    };

    // Whether a question is already kept as a preset button. Compared on the
    // wording itself, which is what a preset is.
    let kept_as_preset =
        move |question: &str| presets.with(|all| all.iter().any(|p| p.prompt.trim() == question.trim()));

    // Open the "keep a new question" form with this question in it, so it can
    // be named before it is saved.
    let keep_question = move |question: String| {
        editing.set(None);
        adding.set(true);
        new_name.set(suggest_preset_name(&question));
        new_prompt.set(question);
    };

    let has_packed = move || kept_packed().with(Option::is_some);
    let empty_folder = move || kept_packed().with(|p| p.as_ref().is_some_and(|p| p.conversations == 0));

    let where_now = move || match kept_folder().get() {
        None => "every folder".to_string(),
        Some(id) => folders
            .with(|all| all.iter().find(|f| f.id == id).map(|f| f.name.clone()))
            .unwrap_or_else(|| "this folder".to_string()),
    };
    // The same, named as the rail names a folder.
    let folder_name = move |id: Option<i64>| match id {
        None => "Every folder".to_string(),
        Some(id) => folders
            .with(|all| all.iter().find(|f| f.id == id).map(|f| f.name.clone()))
            .unwrap_or_else(|| "A folder".to_string()),
    };

    let pick_value = Signal::derive(move || {
        kept_folder().get().map_or_else(|| ALL.to_string(), |id| id.to_string())
    });
    let pick_options = Signal::derive(move || {
        let mut out = vec![SelectOption::new(ALL, "Every folder")];
        out.extend(folders.get().into_iter().map(|f| SelectOption {
            meta: Some(f.session_count.to_string()),
            ..SelectOption::new(f.id.to_string(), f.name)
        }));
        out
    });
    // The thread is keyed by position, the way the page always keyed it: a
    // turn has no id of its own, and one being answered changes on every
    // token.
    let turns = move || (0..kept_thread().with(Vec::len)).collect::<Vec<usize>>();

    // A kept question asked from a chip or a suggestion card alike.
    let chip_ask = Callback::new(move |prompt: String| {
        adding.set(false);
        ask_question.run(prompt);
    });
    let ask_disabled = move || kept_busy().get() || !has_packed() || empty_folder();

    view! {
        <div class="wb-shell">
            <div class=move || if side_open.get() { "wb-grid side-open" } else { "wb-grid" }>
                <section class="wb-main">
                    <header class="wb-head">
                        <div class="wb-scope">
                            <Select
                                value=pick_value
                                options=pick_options
                                icon=|| view! { <IconFolder /> }
                                tip="Which conversations the question is asked of"
                                on_change=Callback::new(move |v: String| {
                                    kept_folder().set(if v == ALL { None } else { v.parse::<i64>().ok() });
                                })
                            />
                            {move || {
                                kept_packed()
                                    .get()
                                    .map(|p| {
                                        let word = if p.conversations == 1 { "conversation" } else { "conversations" };
                                        let old = if p.dropped > 0 {
                                            format!(" · {} too old to fit", p.dropped)
                                        } else {
                                            String::new()
                                        };
                                        view! {
                                            <span class="row-meta">
                                                {p.conversations} " " {word} {old}
                                            </span>
                                        }
                                    })
                            }}
                        </div>
                        <div class="wb-head-end">
                            <button
                                class="wb-sidebtn"
                                aria-expanded=move || side_open.get().to_string()
                                aria-label="Questions asked before"
                                data-tip="Questions asked before"
                                on:click=move |_| side_open.update(|o| *o = !*o)
                            >
                                <svg
                                    class="wb-sidebtn-icon"
                                    width="12"
                                    height="12"
                                    viewBox="0 0 24 24"
                                    fill="none"
                                    stroke="currentColor"
                                    stroke-width="1.6"
                                    stroke-linecap="round"
                                    stroke-linejoin="round"
                                >
                                    <path d="M5 8.5 10 13.5 15 8.5" />
                                </svg>
                                {move || kept_asked().with(Vec::len)} " asked"
                            </button>
                        </div>
                    </header>

                    // The kept questions, one click each. Hovering one shows edit
                    // and remove.
                    <div class="wb-chips">
                        <For each=move || presets.get() key=|p| p.id.clone() let:p>
                            {
                                let (pid, pname, pprompt) = (p.id.clone(), p.name.clone(), p.prompt.clone());
                                let ask_prompt = p.prompt.clone();
                                let edit_me = p.clone();
                                view! {
                                    <span class="wb-chip">
                                        <button
                                            class="wb-chip-main"
                                            disabled=ask_disabled
                                            data-tip=pprompt
                                            on:click=move |_| chip_ask.run(ask_prompt.clone())
                                        >
                                            <span class="wb-chip-label">{pname.clone()}</span>
                                        </button>
                                        <span class="wb-chip-actions">
                                            <button
                                                class="icon-btn"
                                                data-tip="Edit this question"
                                                aria-label=format!("Edit {pname}")
                                                on:click=move |e: ev::MouseEvent| {
                                                    e.stop_propagation();
                                                    adding.set(false);
                                                    editing.set(Some(edit_me.clone()));
                                                    edit_name.set(edit_me.name.clone());
                                                    edit_prompt.set(edit_me.prompt.clone());
                                                }
                                            >
                                                <IconPencil />
                                            </button>
                                            <button
                                                class="icon-btn"
                                                data-tip="Remove this question"
                                                aria-label=format!("Remove {}", p.name)
                                                on:click=move |e: ev::MouseEvent| {
                                                    e.stop_propagation();
                                                    let next: Vec<Preset> = presets
                                                        .with_untracked(|all| {
                                                            all.iter()
                                                                .filter(|x| x.id != pid)
                                                                .cloned()
                                                                .collect()
                                                        });
                                                    save_presets.run(next);
                                                }
                                            >
                                                <IconClose />
                                            </button>
                                        </span>
                                    </span>
                                }
                            }
                        </For>
                        <span class=move || if adding.get() { "wb-chip new on" } else { "wb-chip new" }>
                            <button
                                class="wb-chip-main"
                                title=move || presets.with(Vec::is_empty).then_some("No saved questions yet.")
                                aria-description=move || {
                                    presets.with(Vec::is_empty).then_some("No saved questions yet.")
                                }
                                on:click=move |_| {
                                    editing.set(None);
                                    adding.update(|v| *v = !*v);
                                }
                            >
                                <IconPlus />
                                <span class="wb-chip-label">"Keep a new question"</span>
                            </button>
                        </span>
                    </div>

                    <div class="wb-column wb-top">
                        <Show when=move || adding.get()>
                            <div class="wb-form">
                                <input
                                    class="field"
                                    autofocus=true
                                    placeholder="What the button says — “Who do I keep mentioning?”"
                                    prop:value=move || new_name.get()
                                    on:input=move |e| new_name.set(event_target_value(&e))
                                />
                                <textarea
                                    class="field preset-prompt"
                                    rows="3"
                                    placeholder="The question itself, in full."
                                    prop:value=move || new_prompt.get()
                                    on:input=move |e| new_prompt.set(event_target_value(&e))
                                ></textarea>
                                <div class="wb-form-row">
                                    <button
                                        class="btn"
                                        disabled=move || {
                                            new_name.with(|n| n.trim().is_empty())
                                                || new_prompt.with(|p| p.trim().is_empty())
                                        }
                                        on:click=move |_| add_preset()
                                    >
                                        "Keep it"
                                    </button>
                                </div>
                            </div>
                        </Show>

                        <Show when=move || editing.get().is_some()>
                            <div class="wb-form">
                                <input
                                    class="field"
                                    placeholder="What the button says — “Who do I keep mentioning?”"
                                    prop:value=move || edit_name.get()
                                    on:input=move |e| edit_name.set(event_target_value(&e))
                                />
                                <textarea
                                    class="field preset-prompt"
                                    rows="3"
                                    placeholder="The question itself, in full."
                                    prop:value=move || edit_prompt.get()
                                    on:input=move |e| edit_prompt.set(event_target_value(&e))
                                ></textarea>
                                <div class="wb-form-row">
                                    <button
                                        class="btn"
                                        disabled=move || {
                                            edit_name.with(|n| n.trim().is_empty())
                                                || edit_prompt.with(|p| p.trim().is_empty())
                                        }
                                        on:click=move |_| save_edit_preset()
                                    >
                                        "Save"
                                    </button>
                                    <button class="btn subtle" on:click=move |_| editing.set(None)>
                                        "Cancel"
                                    </button>
                                </div>
                            </div>
                        </Show>

                        {move || {
                            kept_error()
                                .get()
                                .map(|e| {
                                    let refuses = wants_reasoning(&e);
                                    let words = if refuses { REASONING_REFUSED.to_string() } else { e };
                                    view! {
                                        <p class="error">
                                            {words}
                                            {refuses
                                                .then(|| {
                                                    view! {
                                                        <button
                                                            class="btn error-action"
                                                            on:click=move |_| {
                                                                let again = FAILED.with(RefCell::take);
                                                                leptos::task::spawn_local(async move {
                                                                    let mut next = match get_settings().await {
                                                                        Ok(c) => c,
                                                                        Err(e) => {
                                                                            let _ = kept_error().try_set(Some(e));
                                                                            return;
                                                                        }
                                                                    };
                                                                    next.reasoning = true;
                                                                    if let Err(e) = save_settings(&next).await {
                                                                        let _ = kept_error().try_set(Some(e));
                                                                        return;
                                                                    }
                                                                    let _ = kept_error().try_set(None);
                                                                    if let Some(again) = again {
                                                                        ask(again, draft);
                                                                    }
                                                                });
                                                            }
                                                        >
                                                            "Turn reasoning on and ask again"
                                                        </button>
                                                    }
                                                })}
                                        </p>
                                    }
                                })
                        }}
                    </div>

                    <div class="wb-scroll">
                        <div class="wb-column">
                            {move || {
                                if !kept_thread().with(Vec::is_empty) || !has_packed() {
                                    return None;
                                }
                                let where_ = where_now();
                                if empty_folder() {
                                    Some(
                                        view! {
                                            <div class="wb-empty">
                                                <strong class="wb-empty-title">
                                                    "Nothing has been said in " {where_} " yet."
                                                </strong>
                                            </div>
                                        }
                                            .into_any(),
                                    )
                                } else {
                                    Some(
                                        view! {
                                            <div class="wb-empty">
                                                <strong class="wb-empty-title">"Ask anything."</strong>
                                                <span class="wb-empty-sub">
                                                    "Everything said in " {where_} " is in front of the model."
                                                </span>
                                                <Show when=move || presets.with(|p| !p.is_empty())>
                                                    <div class="wb-suggest">
                                                        <For
                                                            each=move || {
                                                                presets.with(|p| p.iter().take(4).cloned().collect::<Vec<_>>())
                                                            }
                                                            key=|p| p.id.clone()
                                                            let:p
                                                        >
                                                            {
                                                                let ask_prompt = p.prompt.clone();
                                                                view! {
                                                                    <button
                                                                        class="wb-suggest-card"
                                                                        disabled=ask_disabled
                                                                        data-tip=p.prompt.clone()
                                                                        on:click=move |_| chip_ask.run(ask_prompt.clone())
                                                                    >
                                                                        {p.name.clone()}
                                                                    </button>
                                                                }
                                                            }
                                                        </For>
                                                    </div>
                                                </Show>
                                            </div>
                                        }
                                            .into_any(),
                                    )
                                }
                            }}
                            <For
                                each=turns
                                key=|i| *i
                                let:item
                            >
                                {
                                    let i = item;
                                    let answer = Memo::new(move |_| {
                                        kept_thread().with(|t| t.get(i).map_or_else(String::new, |x| x.answer.clone()))
                                    });
                                    let asked_now = move || {
                                        kept_thread().with(|t| t.get(i).map_or_else(String::new, |x| x.asked.clone()))
                                    };
                                    view! {
                                        <div class="wb-turn">
                                            <p class="wb-asked">{move || asked_now()}</p>
                                            <div class="wb-answer">
                                                <Show
                                                    when=move || !answer.get().is_empty()
                                                    fallback=move || {
                                                        view! { <span class="spinner" aria-hidden="true"></span> }
                                                    }
                                                >
                                                    <Markdown
                                                        plain=true
                                                        text=Signal::derive(move || answer.get())
                                                    />
                                                </Show>
                                            </div>
                                            // Only under an answer: a turn still arriving has
                                            // nothing to repeat or keep yet.
                                            <Show when=move || !answer.get().is_empty()>
                                                <div class="wb-actions">
                                                    <button
                                                        class="btn subtle"
                                                        disabled=ask_disabled
                                                        data-tip="Ask this question again"
                                                        on:click=move |_| ask_question.run(asked_now())
                                                    >
                                                        <IconRepeat />
                                                        <span class="btn-label">"Ask again"</span>
                                                    </button>
                                                    {move || {
                                                        if kept_as_preset(&asked_now()) {
                                                            view! {
                                                                <button
                                                                    class="btn subtle"
                                                                    disabled=true
                                                                    data-tip="This question is already one of your presets"
                                                                >
                                                                    <IconCheck />
                                                                    <span class="btn-label">"Already a preset"</span>
                                                                </button>
                                                            }
                                                                .into_any()
                                                        } else {
                                                            view! {
                                                                <button
                                                                    class="btn subtle"
                                                                    data-tip="Keep this question as a one-click preset"
                                                                    on:click=move |_| keep_question(asked_now())
                                                                >
                                                                    <IconPlus />
                                                                    <span class="btn-label">"Add to preset"</span>
                                                                </button>
                                                            }
                                                                .into_any()
                                                        }
                                                    }}
                                                </div>
                                            </Show>
                                        </div>
                                    }
                                }
                            </For>
                            <div node_ref=end></div>
                        </div>
                    </div>

                    <div class="wb-dock">
                        <div class="wb-column">
                            <div class="wb-composer">
                                <textarea
                                    prop:value=move || draft.get()
                                    placeholder=move || {
                                        if has_packed() {
                                            format!("Ask {} something", where_now())
                                        } else {
                                            "Loading the folder…".to_string()
                                        }
                                    }
                                    disabled=move || !has_packed() || kept_busy().get() || empty_folder()
                                    rows="2"
                                    on:input=move |e| draft.set(event_target_value(&e))
                                    on:keydown=move |e: ev::KeyboardEvent| {
                                        if undo(&e) {
                                            return;
                                        }
                                        if e.key() == "Enter" && !e.shift_key() {
                                            e.prevent_default();
                                            ask_question.run(draft.get_untracked());
                                        }
                                    }
                                ></textarea>
                                <div class="wb-composer-bar">
                                    {move || {
                                        (!kept_thread().with(Vec::is_empty))
                                            .then(|| {
                                                view! {
                                                    <button
                                                        class="btn"
                                                        disabled=move || kept_busy().get()
                                                        data-tip="Forget these questions and start again with the same folder"
                                                        on:click=move |_| {
                                                            leptos::task::spawn_local(async move {
                                                                let _ = ask_clear().await;
                                                            });
                                                            kept_thread().set(Vec::new());
                                                        }
                                                    >
                                                        "Start again"
                                                    </button>
                                                }
                                            })
                                    }}
                                    {move || {
                                        if kept_busy().get() {
                                            view! {
                                                <button
                                                    class="btn grow wb-send"
                                                    data-tip="Stop and keep what has arrived"
                                                    on:click=move |_| {
                                                        leptos::task::spawn_local(async move {
                                                            let _ = stop_generation().await;
                                                        });
                                                    }
                                                >
                                                    <IconStop />
                                                    <span class="btn-label">"Stop"</span>
                                                </button>
                                            }
                                                .into_any()
                                        } else {
                                            view! {
                                                <button
                                                    class="btn btn-send grow wb-send"
                                                    disabled=move || {
                                                        draft.with(|d| d.trim().is_empty()) || !has_packed()
                                                            || empty_folder()
                                                    }
                                                    on:click=move |_| ask_question.run(draft.get_untracked())
                                                >
                                                    <IconSend />
                                                    <span class="btn-label">"Ask"</span>
                                                </button>
                                            }
                                                .into_any()
                                        }
                                    }}
                                </div>
                            </div>
                        </div>
                    </div>
                </section>

                // What has been asked, so an answer is not lost with the thread.
                <aside class="wb-side">
                    <div class="wb-side-head">
                        <span class="wb-side-title">"Asked before"</span>
                    </div>
                    <div class="wb-side-scroll">
                        {move || {
                            if kept_asked().with(Vec::is_empty) {
                                view! {
                                    <p class="muted wb-side-empty">"Questions you ask appear here."</p>
                                }
                                    .into_any()
                            } else {
                                view! {
                                    <ul class="wb-rows">
                                        <For each=move || kept_asked().get() key=|a| a.id.clone() let:a>
                                            {
                                                let row = a.clone();
                                                let row_folder = a.folder;
                                                let when = long_date(&a.at);
                                                view! {
                                                    <li>
                                                        <button
                                                            class="wb-row"
                                                            disabled=move || kept_busy().get()
                                                            data-tip="Bring this question back into the chat"
                                                            on:click=move |_| {
                                                                if row.folder != kept_folder().get_untracked() {
                                                                    // Another folder's question: the
                                                                    // folder is switched, and the
                                                                    // answer put back once it loads.
                                                                    RESTORING.with(|r| *r.borrow_mut() = Some(row.clone()));
                                                                    kept_folder().set(row.folder);
                                                                } else {
                                                                    kept_thread()
                                                                        .update(|t| {
                                                                            t.push(Turn {
                                                                                asked: row.asked.clone(),
                                                                                answer: row.answer.clone(),
                                                                            });
                                                                        });
                                                                }
                                                            }
                                                        >
                                                            <span class="wb-row-main">{a.asked.clone()}</span>
                                                            <span class="wb-row-meta">
                                                                {move || folder_name(row_folder)} " · " {when.clone()}
                                                            </span>
                                                        </button>
                                                    </li>
                                                }
                                            }
                                        </For>
                                    </ul>
                                }
                                    .into_any()
                            }
                        }}
                    </div>
                </aside>
            </div>
        </div>
    }
}
