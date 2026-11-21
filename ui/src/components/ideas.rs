//! The ideas panel: every idea, grouped under the conversation that first
//! said it, with the subject filter, the repeat nudges and the two files that
//! open over the list. Was `Ideas.tsx`.
//!
//! A plain list where the graph will go, but a useful one: it shows the claim,
//! the exact words it came from and the nudges, which is everything the graph
//! will need to be trustworthy. Getting this right first made the graph a
//! rendering problem rather than a correctness one.
//!
//! A switch in the head swaps this list for the hierarchy (`idea_tree.rs`):
//! main ideas with the ideas that sparked them nested beneath. This list only
//! ever shows what was read out of a conversation, so it skips main ideas.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::deep::{ConversationFile, IdeaFile};
use crate::components::definitions::{Addenda, ConvTag, ConvTagKind};
use crate::components::folders::MoveTo;
use crate::components::idea_tree::{IdeaTree, IdeasView, ViewSwitch};
use crate::components::import_chat::ImportChat;
use crate::components::kit::{ArmedButton, Confirm, Sheet};
use crate::components::lists::{Bounds, ContextMenu, MenuItem};
use crate::format::{grouped, long_date, parse_ms};
use crate::icons::{IconArchive, IconPlus, IconRewind, IconTrash};
use crate::local::now_ms;
use crate::on_bus;
use crate::shared::chat::{
    delete_session, list_sessions, rename_session, set_session_archived, SessionSummary,
};
use crate::shared::folders::{Folder, ROOT_FOLDER};
use crate::shared::ideas::{
    extraction_progress, keep_progress, list_ideas, on_ideas_changed, reextract_session, Evidence,
    ExtractionProgress, Idea, EXTRACTION_PROGRESS,
};
use crate::shared::imports::{is_import_conversation, is_no_model_conversation, is_short};
use crate::shared::labels::label_color;
use crate::shared::similarity::{
    dismissed_repeats, later_repeats, repeated_among, REPEATS_CHANGED,
};
use crate::tauri::listen_scoped;

/// How many subjects the filter shows before it collapses the rest.
const TAGS_SHOWN: usize = 8;

/// Where a claim is cut for a glance; the whole of it is still in the file.
const SHORT: usize = 56;

/// A glanceable label; the full text is still there on hover.
fn short_title(text: &str, max: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max {
        return trimmed.to_string();
    }
    // Cut between characters rather than inside one: the TypeScript cut UTF-16
    // units, which could split a letter in half outside plain Latin.
    let head: String = trimmed.chars().take(max).collect();
    format!("{}…", head.trim_end())
}

/// What a read in flight is doing, in words.
fn phase_label(phase: &str) -> &'static str {
    match phase {
        "asking" => "reading the conversation",
        "verifying" => "checking quotes against what was said",
        "retrying" => "some quotes didn’t match — asking again",
        _ => "saving",
    }
}

/// A duration, in the units it is actually worth reading in.
fn duration(secs: f64) -> String {
    if secs < 60.0 {
        format!("{secs}s")
    } else {
        format!("{}m {}s", (secs / 60.0).floor(), secs % 60.0)
    }
}

/// How long a read has been going, counted from when it started.
fn elapsed(since: &str) -> String {
    let started = parse_ms(since).unwrap_or_else(now_ms);
    duration(((now_ms() - started) / 1000.0).round().max(0.0))
}

/// How many separate conversations support this idea.
fn sessions_for(idea: &Idea) -> usize {
    idea.evidence.iter().map(|e| e.session_id).collect::<HashSet<_>>().len()
}

/// The conversation an idea was first said in: its earliest quote's.
fn earliest_session<'a>(evidence: impl Iterator<Item = &'a Evidence>) -> Option<i64> {
    evidence.min_by_key(|e| e.id).map(|e| e.session_id)
}

/// The name a conversation is listed under.
fn label_of(session: &SessionSummary) -> String {
    if !session.title.is_empty() {
        session.title.clone()
    } else if !session.opening.is_empty() {
        session.opening.clone()
    } else {
        format!("Conversation {}", session.id)
    }
}

/// The date, the turn count and how many ideas: what the head says on hover.
fn head_tip(session: &SessionSummary, ideas: usize) -> String {
    let when = if session.started_at.is_empty() {
        String::new()
    } else {
        format!("{} · ", long_date(&session.started_at))
    };
    format!(
        "{when}{} turns · {ideas} idea{}",
        session.turn_count,
        if ideas == 1 { "" } else { "s" },
    )
}

/// The subject swatches on a conversation's row.
fn tag_swatches(tags: Vec<String>) -> impl IntoView {
    view! {
        <span class="chat-tags">
            {tags
                .into_iter()
                .map(|tag| {
                    let color = label_color(&tag);
                    view! {
                        <i
                            class="tag-swatch"
                            style=format!("--tag-color: {color}")
                            data-tip=tag.clone()
                        ></i>
                    }
                })
                .collect::<Vec<_>>()}
        </span>
    }
}

/// Reading the conversation again, for ideas.
fn reread(id: i64, reload: Callback<()>) {
    leptos::task::spawn_local(async move {
        if reextract_session(id).await.is_ok() {
            reload.run(());
        }
    });
}

/// One group: a conversation and the ideas filed under it.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    session: SessionSummary,
    ideas: Vec<Idea>,
}

/// What the grouping produced, ready to draw.
#[derive(Clone, Debug, Default, PartialEq)]
struct Groups {
    rows: Vec<Row>,
    /// Ideas whose quotes no longer name a conversation that exists.
    orphaned: Vec<Idea>,
    /// Conversations that were read and yielded nothing.
    empty: Vec<SessionSummary>,
}

/// Which of the four things the list is showing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Listing {
    NoIdeas,
    NoSubject,
    Empty,
    Tree,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum PanelKind {
    Idea,
    Conversation,
}

/// The file open over the list.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Panel {
    kind: PanelKind,
    id: i64,
    /// For a conversation opened from a citation: which idea's words to flash.
    flash: Option<i64>,
}

/// Opened as a panel over the list rather than a page of its own — the same
/// idea again closes it, another one swaps the panel's content.
fn open_idea(panel: RwSignal<Option<Panel>>, id: i64) {
    panel.update(|p| {
        *p = match *p {
            Some(Panel { kind: PanelKind::Idea, id: cur, .. }) if cur == id => None,
            _ => Some(Panel { kind: PanelKind::Idea, id, flash: None }),
        };
    });
}

/// `flash` is the idea whose words to go to and pulse, when this was reached
/// by clicking that idea's quote.
fn open_conversation(panel: RwSignal<Option<Panel>>, id: i64, flash: Option<i64>) {
    panel.update(|p| {
        *p = match *p {
            Some(Panel { kind: PanelKind::Conversation, id: cur, .. })
                if cur == id && flash.is_none() =>
            {
                None
            }
            _ => Some(Panel { kind: PanelKind::Conversation, id, flash }),
        };
    });
}

fn toggle_opened(opened: RwSignal<HashSet<i64>>, id: i64) {
    opened.update(|s| {
        if !s.remove(&id) {
            s.insert(id);
        }
    });
}

/// One idea under a conversation: the dot carrying its subject colour and how
/// often it was said, the claim, and what settling a contradiction added.
#[component]
fn IdeaLine(
    idea: Idea,
    panel: RwSignal<Option<Panel>>,
    repeats: Memo<BTreeMap<i64, i64>>,
) -> impl IntoView {
    let id = idea.id;
    let returned = sessions_for(&idea) > 1;
    let quotes = idea.evidence.len();
    let label = if !idea.title.is_empty() && idea.title != idea.claim {
        idea.title.clone()
    } else {
        short_title(&idea.claim, SHORT)
    };
    // Coloured by subject, as on the map. A gold ring means the same thing
    // there too: returned to.
    let mut dot = String::from("dot");
    if returned {
        dot.push_str(" returned");
    }
    if quotes > 1 {
        dot.push_str(" count");
    }
    let dot_style = format!("--dot-color: {}", label_color(&idea.tag));
    let meta = if returned {
        Some(format!("also in {} more", sessions_for(&idea) - 1))
    } else if quotes > 1 {
        Some(format!("{quotes} quotes"))
    } else {
        None
    };
    let addenda = idea.addenda.clone();
    let is_open = Signal::derive(move || {
        matches!(panel.get(), Some(Panel { kind: PanelKind::Idea, id: cur, .. }) if cur == id)
    });
    let repeat = Signal::derive(move || repeats.with(|r| r.get(&id).copied()));

    view! {
        <li class=move || if is_open.get() { "idea open" } else { "idea" }>
            <button
                class="row-btn"
                aria-expanded=move || is_open.get().to_string()
                on:click=move |_| open_idea(panel, id)
            >
                // How many times it was said, once more than once.
                <span class=dot style=dot_style aria-hidden="true">
                    {(quotes > 1).then(|| quotes.to_string())}
                </span>
                <span class="row-main">
                    {label}
                    <Addenda addenda=addenda />
                </span>
                {meta.map(|m| view! { <span class="row-meta">{m}</span> })}
            </button>
            {move || {
                repeat
                    .get()
                    .map(|to| {
                        view! {
                            <button
                                type="button"
                                class="repeat-mark"
                                data-tip="You likely repeated this idea somewhere — click to go there"
                                aria-label="Likely repeated elsewhere"
                                on:click=move |_| open_idea(panel, to)
                            >
                                "!"
                            </button>
                        }
                    })
            }}
        </li>
    }
}

/// The conversation open in the chat, at the top of the list: set apart, marked
/// selected, and never collapsed — it is the one being talked to.
#[component]
fn CurrentGroup(
    row: Row,
    panel: RwSignal<Option<Panel>>,
    repeats: Memo<BTreeMap<i64, i64>>,
    session_repeats: Memo<BTreeMap<i64, i64>>,
    menu: RwSignal<Option<(Bounds, SessionSummary)>>,
    reload: Callback<()>,
) -> impl IntoView {
    let session = row.session;
    // Held, not owned: the list is read inside a closure that outlives this
    // row being built.
    let session_ideas = StoredValue::new(row.ideas);
    let count = session_ideas.with_value(Vec::len);
    let sid = session.id;
    let label = label_of(&session);
    let tip = head_tip(&session, count);
    let imported = is_import_conversation(&session.model);
    let no_model = is_no_model_conversation(&session.model);
    let short = !session.started_at.is_empty() && is_short(&session);
    let tags = session.tags.clone();
    let needs_digest =
        session.digested_turns < session.turn_count || session.extract_state != "done";
    // Held rather than captured: the right-click handler owns it for longer
    // than the row is being built.
    let for_menu = StoredValue::new(session.clone());

    view! {
        <div class="tree-group current">
            <div
                class="tree-head selected"
                on:contextmenu=move |e: ev::MouseEvent| {
                    e.prevent_default();
                    let Some(el) = e
                        .current_target()
                        .and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else {
                        return;
                    };
                    menu.set(Some((Bounds::of(&el), for_menu.get_value())));
                }
            >
                <span class="selected-mark" aria-hidden="true">"Selected"</span>
                <button class="tree-title" on:click=move |_| open_conversation(panel, sid, None)>
                    {imported.then(|| view! { <ConvTag kind=ConvTagKind::Import /> })}
                    {no_model.then(|| view! { <ConvTag kind=ConvTagKind::NoModel /> })}
                    {short.then(|| view! { <ConvTag kind=ConvTagKind::Short /> })}
                    {label.clone()}
                    {(!tags.is_empty()).then(|| tag_swatches(tags.clone()))}
                </button>
                <span class="tree-meta" data-tip=tip.clone()>{count}</span>
                {move || {
                    session_repeats
                        .with(|m| m.get(&sid).copied())
                        .map(|to| {
                            view! {
                                <button
                                    type="button"
                                    class="repeat-mark"
                                    data-tip="You likely repeated this conversation somewhere — click to go there"
                                    aria-label="Likely repeated elsewhere"
                                    on:click=move |_| open_conversation(panel, to, None)
                                >
                                    "!"
                                </button>
                            }
                        })
                }}
            </div>
            {(count == 0)
                .then(|| {
                    view! {
                        <div class="tree-undigested">
                            {if needs_digest {
                                view! {
                                    "Not digested yet."
                                    <button class="btn" on:click=move |_| reread(sid, reload)>
                                        "Digest now"
                                    </button>
                                }
                                    .into_any()
                            } else {
                                "No ideas came out of it.".into_any()
                            }}
                        </div>
                    }
                })}
            {(count > 0)
                .then(|| {
                    view! {
                        <ul class="list tree-children">
                            <For each=move || session_ideas.get_value() key=|i| i.id let:idea>
                                <IdeaLine idea=idea panel=panel repeats=repeats />
                            </For>
                        </ul>
                    }
                })}
        </div>
    }
}

/// One conversation and its ideas. The caret opens the ideas under it; the
/// title opens the conversation itself. One row, two questions — "what came
/// out of this" and "what was said" — and giving the whole row to one of them
/// meant the other had nowhere to go.
#[component]
fn GroupRow(
    row: Row,
    panel: RwSignal<Option<Panel>>,
    repeats: Memo<BTreeMap<i64, i64>>,
    session_repeats: Memo<BTreeMap<i64, i64>>,
    menu: RwSignal<Option<(Bounds, SessionSummary)>>,
    opened: RwSignal<HashSet<i64>>,
    renaming: RwSignal<Option<(i64, String)>>,
    #[prop(into)] current: Signal<Option<i64>>,
    reload: Callback<()>,
) -> impl IntoView {
    let session = row.session;
    let session_ideas = StoredValue::new(row.ideas);
    let sid = session.id;
    let count = session_ideas.with_value(Vec::len);
    let label = label_of(&session);
    let tip = head_tip(&session, count);
    let imported = is_import_conversation(&session.model);
    let no_model = is_no_model_conversation(&session.model);
    let short = !session.started_at.is_empty() && is_short(&session);
    let tags = session.tags.clone();
    let needs_digest =
        session.digested_turns < session.turn_count || session.extract_state != "done";
    let for_menu = StoredValue::new(session.clone());
    let collapsed = Signal::derive(move || !opened.with(|o| o.contains(&sid)));
    let is_renaming =
        Signal::derive(move || renaming.with(|r| r.as_ref().is_some_and(|(rid, _)| *rid == sid)));
    let field = NodeRef::<html::Input>::new();

    view! {
        <div class=move || {
            if current.get() == Some(sid) { "tree-group current" } else { "tree-group" }
        }>
            // Renaming replaces the head in place, with the name in a box.
            <Show when=move || is_renaming.get()>
                {
                    // The box arrives in edit, so the first keystroke should
                    // land in it without a click.
                    Effect::new(move |_| {
                        if let Some(input) = field.get() {
                            let _ = input.focus();
                        }
                    });
                    let head_sid = sid;
                    let head_field = field;
                    view! {
                        <form
                            class="tree-head"
                            on:submit=move |e: ev::SubmitEvent| {
                                e.prevent_default();
                                let title = renaming
                                    .with(|r| {
                                        r.as_ref().map(|(_, v)| v.trim().to_string()).unwrap_or_default()
                                    });
                                renaming.set(None);
                                if title.is_empty() {
                                    return;
                                }
                                leptos::task::spawn_local(async move {
                                    if rename_session(head_sid, &title).await.is_ok() {
                                        reload.run(());
                                    }
                                });
                            }
                        >
                            <input
                                node_ref=head_field
                                class="field"
                                prop:value=move || {
                                    renaming
                                        .with(|r| r.as_ref().map(|(_, v)| v.clone()).unwrap_or_default())
                                }
                                on:input=move |e| {
                                    renaming.set(Some((head_sid, event_target_value(&e))))
                                }
                                on:blur=move |_| renaming.set(None)
                                on:keydown=move |e: ev::KeyboardEvent| {
                                    if e.key() == "Escape" {
                                        renaming.set(None);
                                    }
                                }
                            />
                        </form>
                    }
                }
            </Show>

            <Show when=move || !is_renaming.get()>
                <div
                    class="tree-head"
                    on:contextmenu=move |e: ev::MouseEvent| {
                        e.prevent_default();
                        let Some(el) = e
                            .current_target()
                            .and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else {
                            return;
                        };
                        menu.set(Some((Bounds::of(&el), for_menu.get_value())));
                    }
                >
                    <button
                        class="tree-toggle"
                        aria-expanded=move || (!collapsed.get()).to_string()
                        data-tip=move || {
                            if collapsed.get() { "Show the ideas" } else { "Hide the ideas" }
                        }
                        on:click=move |_| toggle_opened(opened, sid)
                    >
                        <span
                            class=move || {
                                if collapsed.get() { "tree-caret closed" } else { "tree-caret" }
                            }
                            aria-hidden="true"
                        ></span>
                    </button>
                    <button
                        class="tree-title"
                        on:click=move |_| open_conversation(panel, sid, None)
                    >
                        {imported.then(|| view! { <ConvTag kind=ConvTagKind::Import /> })}
                        {no_model.then(|| view! { <ConvTag kind=ConvTagKind::NoModel /> })}
                        {short.then(|| view! { <ConvTag kind=ConvTagKind::Short /> })}
                        {label.clone()}
                        {(!tags.is_empty()).then(|| tag_swatches(tags.clone()))}
                    </button>
                    // Date and count on hover rather than in the row: they are
                    // the same length as the title and were taking half of it.
                    <span class="tree-meta" data-tip=tip.clone()>{count}</span>
                    {move || {
                        session_repeats
                            .with(|m| m.get(&sid).copied())
                            .map(|to| {
                                view! {
                                    <button
                                        type="button"
                                        class="repeat-mark"
                                        data-tip="You likely repeated this conversation somewhere — click to go there"
                                        aria-label="Likely repeated elsewhere"
                                        on:click=move |_| open_conversation(panel, to, None)
                                    >
                                        "!"
                                    </button>
                                }
                            })
                    }}
                </div>
            </Show>

            <Show when=move || !collapsed.get() && count == 0>
                <div class="tree-undigested">
                    {if needs_digest {
                        view! {
                            "Not digested yet."
                            <button class="btn" on:click=move |_| reread(sid, reload)>
                                "Digest now"
                            </button>
                        }
                            .into_any()
                    } else {
                        "No ideas came out of it.".into_any()
                    }}
                </div>
            </Show>
            <Show when=move || !collapsed.get()>
                <ul class="list tree-children">
                    <For each=move || session_ideas.get_value() key=|i| i.id let:idea>
                        <IdeaLine idea=idea panel=panel repeats=repeats />
                    </For>
                </ul>
            </Show>
        </div>
    }
}

/// The ideas panel.
#[component]
pub fn Ideas(
    #[prop(into)] folder: Signal<Option<i64>>,
    /// The conversation open in the chat: listed first.
    #[prop(optional, into)]
    current: MaybeProp<i64>,
) -> impl IntoView {
    let ideas = RwSignal::new(Vec::<Idea>::new());
    // Which of the two listings is showing, remembered between visits. Main
    // ideas have no conversation to hang under, so only the hierarchy shows them.
    let mode = RwSignal::new(IdeasView::remembered());
    // The pane that scrolls, which the hierarchy's windowed list measures against.
    let scroller = NodeRef::<html::Div>::new();
    let sessions = RwSignal::new(Vec::<SessionSummary>::new());
    // Which conversations are open. Was the inverse — a set of closed ones —
    // which meant anything newly extracted arrived expanded and the list grew
    // unreadable on its own.
    let opened = RwSignal::new(HashSet::<i64>::new());
    let panel = RwSignal::new(None::<Panel>);
    let progress = RwSignal::new(None::<ExtractionProgress>);
    let menu = RwSignal::new(None::<(Bounds, SessionSummary)>);
    let moving = RwSignal::new(None::<i64>);
    let renaming = RwSignal::new(None::<(i64, String)>);
    // Subjects being shown. Empty means all of them — the same toggle the map's
    // legend uses, so a subject is picked out the same way in both places.
    let subjects = RwSignal::new(HashSet::<String>::new());
    let all_tags = RwSignal::new(false);
    // Carried over from the conversations list, which this replaced.
    let query = RwSignal::new(String::new());
    let show_archived = RwSignal::new(false);
    let adding = RwSignal::new(false);
    // Conversations that were read and yielded nothing are kept out of the way
    // rather than gone — this is the drawer they wait in.
    let show_empty = RwSignal::new(false);
    // A conversation with no ideas, asked about before it is deleted.
    let dropping = RwSignal::new(None::<SessionSummary>);
    // Re-renders once a second purely so the elapsed counter advances between
    // phase events — which can be minutes apart on a local model.
    let tick = RwSignal::new(0u64);

    let refresh = move || {
        // Also fired from the ideas-changed bus, which can outlive this screen.
        let Some(at) = folder.try_get_untracked() else { return };
        leptos::task::spawn_local(async move {
            if let Ok(list) = list_ideas(at).await {
                let _ = ideas.try_set(list);
            }
            if let Ok(list) = list_sessions(at).await {
                let _ = sessions.try_set(list);
            }
        });
    };
    let reload = Callback::new(move |()| refresh());
    // One folder is shown at a time, so both lists reload when the tab does.
    Effect::new(move |_| {
        folder.track();
        refresh();
    });
    // Only what this screen shows. A read that hangs still re-emits twice a
    // second, and every one of those rebuilt the whole tree of ideas.
    on_ideas_changed(refresh);

    leptos::task::spawn_local(async move {
        if let Ok(p) = extraction_progress().await {
            let _ = progress.try_set(Some(p));
        }
    });
    listen_scoped(EXTRACTION_PROGRESS, move |p: ExtractionProgress| keep_progress(progress, p));

    let running = Memo::new(move |_| progress.with(|p| p.as_ref().and_then(|p| p.running.clone())));

    let ticking = StoredValue::new(None::<IntervalHandle>);
    Effect::new(move |_| {
        if running.get().is_some() {
            if ticking.get_value().is_none() {
                ticking.set_value(
                    set_interval_with_handle(move || { let _ = tick.try_update(|n| *n += 1); }, Duration::from_secs(1))
                        .ok(),
                );
            }
        } else {
            // The counter only has to move while there is something to count.
            if let Some(handle) = ticking.try_update_value(Option::take).flatten() {
                handle.clear();
            }
        }
    });
    on_cleanup(move || {
        if let Some(handle) = ticking.try_get_value().flatten() {
            handle.clear();
        }
    });

    // Every subject in view, commonest first, so the filter is ordered by how
    // much of the list each one accounts for.
    let tags = Memo::new(move |_| {
        let mut counts: HashMap<String, usize> = HashMap::new();
        ideas.with(|all| {
            for idea in all {
                if idea.tag.is_empty() || idea.kind == "main" {
                    continue;
                }
                *counts.entry(idea.tag.clone()).or_default() += 1;
            }
        });
        let mut out: Vec<(String, usize)> = counts.into_iter().collect();
        out.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out
    });

    // Collapsed, the filter keeps a row or two; the rest wait behind "+N more".
    // A subject that is currently filtering on always stays visible, so
    // collapsing never hides why the list is short.
    let shown_tags = Memo::new(move |_| {
        let all = tags.get();
        if all_tags.get() || all.len() <= TAGS_SHOWN {
            return all;
        }
        let mut out: Vec<(String, usize)> = all.iter().take(TAGS_SHOWN).cloned().collect();
        out.extend(
            all.iter()
                .skip(TAGS_SHOWN)
                .filter(|tag| subjects.with(|s| s.contains(&tag.0)))
                .cloned(),
        );
        out
    });

    // Only what was read out of conversations: a main idea has none to sit
    // under, and is listed by the hierarchy instead.
    let shown = Memo::new(move |_| {
        let all = ideas.get();
        let any_subject = subjects.with(|s| !s.is_empty());
        all.into_iter()
            .filter(|i| i.kind != "main" && (!any_subject || subjects.with(|s| s.contains(&i.tag))))
            .collect::<Vec<_>>()
    });

    // Where a thought is likely the same one said twice. Ideas are matched on
    // their claim and title; conversations on their title and opening. The map
    // is id -> the id of its closest match, when there is one worth pointing
    // at.
    let idea_repeats = Memo::new(move |_| {
        let imported: HashSet<i64> = sessions.with(|all| {
            all.iter().filter(|s| is_import_conversation(&s.model)).map(|s| s.id).collect()
        });
        // Ideas read out of imports repeat their export's framing, not the
        // person.
        let pool: Vec<Idea> = shown
            .get()
            .into_iter()
            .filter(|i| !i.evidence.iter().any(|e| imported.contains(&e.session_id)))
            .collect();
        let group = |i: &Idea| i.evidence.first().map(|e| e.session_id);
        repeated_among(
            &pool,
            |i| i.id,
            |i| format!("{} {}", i.title, i.claim),
            0.62,
            Some(&group),
            None,
        )
    });

    let dismissed = RwSignal::new(dismissed_repeats());
    on_bus!(REPEATS_CHANGED, move |()| {
        let _ = dismissed.try_set(dismissed_repeats());
    });
    let session_repeats = Memo::new(move |_| later_repeats(&sessions.get(), &dismissed.get()));

    // Group ideas under the conversation that first produced them.
    //
    // An idea returned to in a later conversation still lives under the one
    // where it was first said — that conversation is where the thought
    // started, and repeating it under every conversation that touched it would
    // turn one idea into several list entries.
    let groups = Memo::new(move |_| {
        let shown = shown.get();
        let all = sessions.get();
        let q = query.with(|q| q.trim().to_lowercase());
        let archived_view = show_archived.get();
        let current = current.get();

        let mut by_session: BTreeMap<i64, Vec<Idea>> = BTreeMap::new();
        let mut orphaned: Vec<Idea> = Vec::new();
        // Which conversations are archived, so the grouping can tell the one an
        // idea was first said in from the one still keeping it.
        let archived: HashSet<i64> = all.iter().filter(|s| s.archived).map(|s| s.id).collect();
        for idea in shown {
            // In the archive view an idea hangs under the conversation that
            // first said it, archived or not. In the current view one whose
            // first saying was archived hangs under the first conversation
            // still keeping it — the archive is out of the way, and an idea
            // alive through a current conversation is that conversation's.
            let first = if archived_view {
                earliest_session(idea.evidence.iter())
            } else {
                earliest_session(idea.evidence.iter().filter(|e| !archived.contains(&e.session_id)))
                    .or_else(|| earliest_session(idea.evidence.iter()))
            };
            match first {
                None => orphaned.push(idea),
                Some(id) => by_session.entry(id).or_default().push(idea),
            }
        }

        let visible: Vec<SessionSummary> = all
            .iter()
            .filter(|s| {
                s.archived == archived_view
                    && (q.is_empty()
                        || s.title.to_lowercase().contains(&q)
                        || s.opening.to_lowercase().contains(&q)
                        || s.tags.iter().any(|t| t.to_lowercase().contains(&q)))
            })
            .cloned()
            .collect();
        let known: HashSet<i64> = visible.iter().map(|s| s.id).collect();
        let mut rows: Vec<Row> = visible
            .iter()
            // The current view hangs ideas under the conversations they came
            // from, so a conversation with nothing filed under it is not on it.
            // The archive view is the conversations themselves — out of the
            // way, not gone — so every archived one is listed, with what the
            // list still carries under the ones that carry any.
            .filter(|s| archived_view || by_session.contains_key(&s.id))
            .map(|s| Row {
                session: s.clone(),
                ideas: by_session.get(&s.id).cloned().unwrap_or_default(),
            })
            .collect();

        // A session not yet in the list (still extracting) still gets a home,
        // rather than losing its ideas until the list catches up. The current
        // view only, and never for an archived conversation: the fallback row
        // is a current conversation by definition, and without that guard the
        // archive filled with the current ones — deleting from the archive then
        // deleted conversations that were never archived.
        if !archived_view {
            for (id, list) in &by_session {
                if known.contains(id) || archived.contains(id) {
                    continue;
                }
                rows.push(Row {
                    session: SessionSummary {
                        id: *id,
                        idea_count: list.len() as i64,
                        model: String::new(),
                        extract_state: "done".to_string(),
                        uid: format!("local-{}", list.len()),
                        folder_id: ROOT_FOLDER,
                        ..Default::default()
                    },
                    ideas: list.clone(),
                });
            }
        }
        // Conversations that came out with nothing filed under them. In the
        // current view only — the archive is the conversations themselves, so
        // there they are already listed — and only ones the filter keeps, so
        // the drawer narrows with the list above it.
        let mut empty: Vec<SessionSummary> =
            visible.iter().filter(|s| !by_session.contains_key(&s.id)).cloned().collect();

        // The conversation in the chat goes first, listed even before anything
        // has been read out of it.
        if !archived_view {
            if let Some(cur) = current {
                match rows.iter().position(|r| r.session.id == cur) {
                    Some(at) if at > 0 => {
                        let row = rows.remove(at);
                        rows.insert(0, row);
                    }
                    Some(_) => {}
                    None => {
                        if let Some(s) = all.iter().find(|x| x.id == cur && !x.archived) {
                            rows.insert(0, Row { session: s.clone(), ideas: Vec::new() });
                            empty.retain(|x| x.id != cur);
                        }
                    }
                }
            }
        }

        Groups { rows, orphaned, empty }
    });

    let listing = Memo::new(move |_| {
        let archived_view = show_archived.get();
        let no_ideas = ideas.with(|all| all.iter().all(|i| i.kind == "main"));
        let nothing_shown = shown.with(Vec::is_empty);
        let grouped = groups.get();
        if no_ideas && !archived_view {
            Listing::NoIdeas
        } else if nothing_shown {
            Listing::NoSubject
        } else if grouped.rows.is_empty() && grouped.orphaned.is_empty() {
            Listing::Empty
        } else {
            Listing::Tree
        }
    });

    // What the last read cost, kept on screen after it finishes.
    let last_read = Memo::new(move |_| progress.with(|p| p.as_ref().and_then(|p| p.last.clone())));
    let drop_title = Signal::derive(move || {
        dropping.with(|d| {
            d.as_ref().map_or_else(String::new, |s| {
                format!(
                    "Delete \"{}\"? The conversation goes, and nothing came of it to keep.",
                    short_title(&label_of(s), SHORT),
                )
            })
        })
    });

    let current_sig = Signal::derive(move || current.get());

    view! {
        <div class="split">
            <div class="split-main">
                <div class="pane-inner" node_ref=scroller>
                    // A read that failed is said once, on the status bar, with
                    // the debug button flashing until it is looked at — not
                    // here, where it sat under the list long after it mattered.
                    {move || {
                        running
                            .get()
                            .map(|r| {
                                let since = r.started_at.clone();
                                view! {
                                    <div class="diag">
                                        <div class="row">
                                            <span class="spinner" aria-hidden="true"></span>
                                            <span>{phase_label(&r.phase)}</span>
                                            <span class="muted">
                                                {move || {
                                                    tick.get();
                                                    elapsed(&since)
                                                }}
                                            </span>
                                        </div>
                                    </div>
                                }
                            })
                    }}

                    // A digest that took four minutes is a complaint; 6,200
                    // tokens read at 41/s and 900 written at 3/s is something
                    // that can be acted on.
                    {move || {
                        if running.get().is_some() {
                            return None;
                        }
                        last_read
                            .get()
                            .map(|l| {
                                let read = match l.read_per_second {
                                    Some(rate) => {
                                        format!(
                                            "{} in · {} tok/s",
                                            grouped(l.cost.read_tokens),
                                            rate.round(),
                                        )
                                    }
                                    None => format!("{} in", grouped(l.cost.read_tokens)),
                                };
                                let wrote = match l.wrote_per_second {
                                    Some(rate) => {
                                        format!(
                                            "{} out · {} tok/s",
                                            grouped(l.cost.wrote_tokens),
                                            rate.round(),
                                        )
                                    }
                                    None => format!("{} out", grouped(l.cost.wrote_tokens)),
                                };
                                view! {
                                    <div class="diag">
                                        <span class="muted">"last read"</span>
                                        <span>
                                            <strong>{duration(l.seconds)}</strong>
                                        </span>
                                        {l.retried.then(|| view! { <span class="muted">"read twice"</span> })}
                                        {(l.cost.calls > 0)
                                            .then(|| {
                                                view! {
                                                    <span>{read}</span>
                                                    <span>{wrote}</span>
                                                }
                                            })}
                                    </div>
                                }
                            })
                    }}

                    <Show when=move || mode.get() == IdeasView::Hierarchy>
                        <IdeaTree
                            mode=mode
                            ideas=ideas
                            folder=folder
                            scroller=scroller
                            on_open=Callback::new(move |id: i64| open_idea(panel, id))
                            reload=reload
                        />
                    </Show>

                    <Show when=move || mode.get() == IdeasView::ByConversation>
                    <div class="hy-head">
                        <ViewSwitch mode=mode />
                    </div>

                    <div class="row filters">
                        <input
                            class="field filter-input"
                            placeholder="Filter conversations"
                            prop:value=move || query.get()
                            on:input=move |e| query.set(event_target_value(&e))
                        />
                        <button
                            class=move || if adding.get() { "icon-btn on" } else { "icon-btn" }
                            data-tip=move || if adding.get() { "Cancel" } else { "Add a conversation" }
                            on:click=move |_| adding.update(|a| *a = !*a)
                        >
                            <IconPlus />
                        </button>
                        <button
                            class=move || if show_archived.get() { "icon-btn on" } else { "icon-btn" }
                            data-tip=move || {
                                if show_archived.get() { "Showing archived" } else { "Show archived" }
                            }
                            on:click=move |_| show_archived.update(|a| *a = !*a)
                        >
                            <IconArchive />
                        </button>
                    </div>

                    {move || {
                        adding
                            .get()
                            .then(|| {
                                view! {
                                    <ImportChat on_done=Callback::new(move |()| {
                                        adding.set(false);
                                        reload.run(());
                                    }) />
                                }
                            })
                    }}

                    <Show when=move || tags.with(|t| t.len() > 1)>
                        <div class="tag-filter">
                            {move || {
                                shown_tags
                                    .get()
                                    .into_iter()
                                    .map(|(name, n)| {
                                        let mine = StoredValue::new(name.clone());
                                        let style = format!("background: {}", label_color(&name));
                                        let picked = name.clone();
                                        view! {
                                            <button
                                                type="button"
                                                class=move || {
                                                    subjects.with(|s| s.contains(&mine.get_value())).then_some("on")
                                                }
                                                aria-pressed=move || {
                                                    subjects.with(|s| s.contains(&mine.get_value())).to_string()
                                                }
                                                on:click=move |_| {
                                                    subjects
                                                        .update(|s| {
                                                            if !s.remove(&picked) {
                                                                s.insert(picked.clone());
                                                            }
                                                        })
                                                }
                                            >
                                                <i style=style></i>
                                                " " {name}
                                                <span class="row-meta">{n}</span>
                                            </button>
                                        }
                                    })
                                    .collect::<Vec<_>>()
                            }}
                            <Show when=move || tags.with(|t| t.len() > TAGS_SHOWN)>
                                <button
                                    type="button"
                                    class="tag-filter-more"
                                    on:click=move |_| all_tags.update(|v| *v = !*v)
                                >
                                    {move || {
                                        if all_tags.get() {
                                            "Fewer subjects".to_string()
                                        } else {
                                            format!("+{} more", tags.with(|t| t.len()) - TAGS_SHOWN)
                                        }
                                    }}
                                </button>
                            </Show>
                            <Show when=move || subjects.with(|s| !s.is_empty())>
                                <button
                                    type="button"
                                    class="tag-filter-clear"
                                    on:click=move |_| subjects.set(HashSet::new())
                                >
                                    "Show all"
                                </button>
                            </Show>
                        </div>
                    </Show>

                    <Show when=move || listing.get() == Listing::NoIdeas>
                        <p class="empty">"No ideas yet."</p>
                    </Show>
                    <Show when=move || listing.get() == Listing::NoSubject>
                        <p class="empty">"Nothing filed under that subject."</p>
                    </Show>
                    <Show when=move || listing.get() == Listing::Empty>
                        <p class="empty">
                            {move || {
                                if show_archived.get() {
                                    "Nothing archived here."
                                } else {
                                    "Nothing here yet."
                                }
                            }}
                        </p>
                    </Show>

                    <Show when=move || listing.get() == Listing::Tree>
                        <div class="tree">
                            {move || {
                                if show_archived.get() {
                                    return None;
                                }
                                let cur = current.get()?;
                                let grouped = groups.get();
                                let row = grouped.rows.iter().find(|r| r.session.id == cur)?.clone();
                                Some(
                                    view! {
                                        <CurrentGroup
                                            row=row
                                            panel=panel
                                            repeats=idea_repeats
                                            session_repeats=session_repeats
                                            menu=menu
                                            reload=reload
                                        />
                                    },
                                )
                            }}

                            // Drawn from the grouping as a whole rather than
                            // kept for a key: a row's ideas, its name and its
                            // count all change under a conversation that stays,
                            // and a keyed row is not rebuilt for a key it
                            // already holds.
                            {move || {
                                let cur = current.get();
                                let archived_view = show_archived.get();
                                groups
                                    .with(|g| {
                                        g.rows
                                            .iter()
                                            .filter(|r| {
                                                archived_view || cur != Some(r.session.id)
                                            })
                                            .cloned()
                                            .collect::<Vec<_>>()
                                    })
                                    .into_iter()
                                    .map(|row| {
                                        view! {
                                            <GroupRow
                                                row=row
                                                panel=panel
                                                repeats=idea_repeats
                                                session_repeats=session_repeats
                                                menu=menu
                                                opened=opened
                                                renaming=renaming
                                                current=current_sig
                                                reload=reload
                                            />
                                        }
                                    })
                                    .collect::<Vec<_>>()
                            }}

                            // Read, and nothing came out. Same list, folded away:
                            // a conversation that yielded nothing is still a
                            // conversation, and hiding it entirely made it look
                            // deleted.
                            <Show when=move || {
                                !show_archived.get() && groups.with(|g| !g.empty.is_empty())
                            }>
                                <div class="tree-group empty-convos">
                                    <button
                                        class="tree-head empty-head"
                                        aria-expanded=move || show_empty.get().to_string()
                                        on:click=move |_| show_empty.update(|v| *v = !*v)
                                    >
                                        <span
                                            class=move || {
                                                if show_empty.get() { "tree-caret" } else { "tree-caret closed" }
                                            }
                                            aria-hidden="true"
                                        ></span>
                                        <span class="tree-title muted">
                                            {move || groups.with(|g| g.empty.len())}
                                            " conversation"
                                            {move || {
                                                if groups.with(|g| g.empty.len()) == 1 { "" } else { "s" }
                                            }}
                                            " with no ideas"
                                        </span>
                                    </button>
                                    <Show when=move || show_empty.get()>
                                        <ul class="list tree-children">
                                            {move || {
                                                groups
                                                    .with(|g| g.empty.clone())
                                                    .into_iter()
                                                    .map(|session| {
                                                        let sid = session.id;
                                                        let label = short_title(&label_of(&session), SHORT);
                                                        let imported = is_import_conversation(&session.model);
                                                        let no_model = is_no_model_conversation(&session.model);
                                                        let short = !session.started_at.is_empty() && is_short(&session);
                                                        let turns = session.turn_count;
                                                        let archived = session.archived;
                                                        let to_drop = session.clone();
                                                        view! {
                                                            <li class="chat-line">
                                                                <button
                                                                    class="row-btn"
                                                                    on:click=move |_| {
                                                                        // Opening one closes the drawer
                                                                        // first, so the panel is not drawn
                                                                        // over by the list it came from.
                                                                        show_empty.set(false);
                                                                        open_conversation(panel, sid, None);
                                                                    }
                                                                >
                                                                    <span class="dot" aria-hidden="true"></span>
                                                                    <span class="row-main">
                                                                        {imported.then(|| view! { <ConvTag kind=ConvTagKind::Import /> })}
                                                                        {no_model.then(|| view! { <ConvTag kind=ConvTagKind::NoModel /> })}
                                                                        {short.then(|| view! { <ConvTag kind=ConvTagKind::Short /> })}
                                                                        {label}
                                                                    </span>
                                                                    <span class="row-meta">
                                                                        {format!("{turns} turns")}
                                                                    </span>
                                                                </button>
                                                                <span class="chat-actions">
                                                                    <button
                                                                        class="icon-btn"
                                                                        data-tip="Re-read this conversation for ideas"
                                                                        on:click=move |_| reread(sid, reload)
                                                                    >
                                                                        <IconRewind />
                                                                    </button>
                                                                    <ArmedButton
                                                                        tip=if archived { "Unarchive" } else { "Archive" }
                                                                        once=archived
                                                                        on_fire=Callback::new(move |()| {
                                                                            leptos::task::spawn_local(async move {
                                                                                if set_session_archived(sid, !archived)
                                                                                    .await
                                                                                    .is_ok()
                                                                                {
                                                                                    reload.run(());
                                                                                }
                                                                            });
                                                                        })
                                                                    >
                                                                        <IconArchive />
                                                                    </ArmedButton>
                                                                    // Asked in a window, not armed in
                                                                    // place: these rows are the easiest
                                                                    // place in the app to delete something
                                                                    // you meant only to glance at.
                                                                    <button
                                                                        class="icon-btn danger"
                                                                        data-tip="Delete"
                                                                        on:click=move |_| {
                                                                            dropping.set(Some(to_drop.clone()))
                                                                        }
                                                                    >
                                                                        <IconTrash />
                                                                    </button>
                                                                </span>
                                                            </li>
                                                        }
                                                    })
                                                    .collect::<Vec<_>>()
                                            }}
                                        </ul>
                                    </Show>
                                </div>
                            </Show>

                            <Show when=move || groups.with(|g| !g.orphaned.is_empty())>
                                <div class="tree-group">
                                    <div class="tree-head">
                                        <span class="tree-title muted">"Not yet placed"</span>
                                    </div>
                                    <ul class="list tree-children">
                                        {move || {
                                            groups
                                                .with(|g| g.orphaned.clone())
                                                .into_iter()
                                                .map(|idea| {
                                                    let label = if !idea.title.is_empty()
                                                        && idea.title != idea.claim
                                                    {
                                                        idea.title.clone()
                                                    } else {
                                                        short_title(&idea.claim, SHORT)
                                                    };
                                                    let dot_style = format!(
                                                        "--dot-color: {}",
                                                        label_color(&idea.tag),
                                                    );
                                                    let addenda = idea.addenda.clone();
                                                    view! {
                                                        <li class="idea">
                                                            <span class="row-btn">
                                                                <span
                                                                    class="dot"
                                                                    style=dot_style
                                                                    aria-hidden="true"
                                                                ></span>
                                                                <span class="row-main">
                                                                    {label}
                                                                    <Addenda addenda=addenda />
                                                                </span>
                                                            </span>
                                                        </li>
                                                    }
                                                })
                                                .collect::<Vec<_>>()
                                        }}
                                    </ul>
                                </div>
                            </Show>
                        </div>
                    </Show>

                    {move || {
                        menu.get()
                            .map(|(box_, session)| {
                                let sid = session.id;
                                let archived = session.archived;
                                let known_title = session.title.clone();
                                let known_opening = session.opening.clone();
                                let items = vec![
                                    MenuItem::new(
                                        "Rename",
                                        Callback::new(move |()| {
                                            let value = if known_title.is_empty() {
                                                known_opening.clone()
                                            } else {
                                                known_title.clone()
                                            };
                                            renaming.set(Some((sid, value)));
                                        }),
                                    ),
                                    {
                                        let mut item = MenuItem::new(
                                            if archived { "Unarchive" } else { "Archive" },
                                            Callback::new(move |()| {
                                                leptos::task::spawn_local(async move {
                                                    if set_session_archived(sid, !archived).await.is_ok() {
                                                        reload.run(());
                                                    }
                                                });
                                            }),
                                        );
                                        if !archived {
                                            item = item.confirm("Yes, archive it");
                                        }
                                        item
                                    },
                                    // One entry rather than one per folder: with
                                    // fifty folders the menu was taller than the
                                    // window.
                                    MenuItem::new(
                                        "Move to folder…",
                                        Callback::new(move |()| moving.set(Some(sid))),
                                    ),
                                    MenuItem::new(
                                        "Re-read for ideas",
                                        Callback::new(move |()| reread(sid, reload)),
                                    )
                                        .icon(|| view! { <IconRewind /> }),
                                    MenuItem::new(
                                        "Delete",
                                        Callback::new(move |()| {
                                            leptos::task::spawn_local(async move {
                                                if delete_session(sid).await.is_ok() {
                                                    reload.run(());
                                                }
                                            });
                                        }),
                                    )
                                        .danger()
                                        .confirm("Yes, delete it"),
                                ];
                                view! {
                                    <ContextMenu
                                        over=box_
                                        x=box_.left
                                        y=box_.top
                                        items=items
                                        on_close=Callback::new(move |()| menu.set(None))
                                    />
                                }
                            })
                    }}

                    <Show when=move || dropping.get().is_some()>
                        <Confirm
                            title=drop_title
                            danger=true
                            on_cancel=Callback::new(move |()| dropping.set(None))
                            on_confirm=Callback::new(move |()| {
                                let id = dropping.with_untracked(|d| d.as_ref().map(|s| s.id));
                                dropping.set(None);
                                if let Some(id) = id {
                                    leptos::task::spawn_local(async move {
                                        if delete_session(id).await.is_ok() {
                                            reload.run(());
                                        }
                                    });
                                }
                            })
                        />
                    </Show>

                    {move || {
                        moving
                            .get()
                            .map(|id| {
                                view! {
                                    <MoveTo
                                        session_ids=vec![id]
                                        on_done=Callback::new(move |_: Folder| reload.run(()))
                                        on_close=Callback::new(move |()| moving.set(None))
                                    />
                                }
                            })
                    }}
                    </Show>
                </div>
            </div>

            // Over the list rather than beside it. The list is what you were
            // reading; opening something from it should not shrink it to a
            // column.
            {move || {
                panel
                    .get()
                    .map(|p| {
                        view! {
                            <Sheet on_close=Callback::new(move |()| panel.set(None))>
                                {match p.kind {
                                    PanelKind::Idea => {
                                        view! {
                                            <IdeaFile
                                                idea_id=p.id
                                                on_open_conversation=Callback::new(
                                                    move |(id, flash): (i64, Option<i64>)| {
                                                        open_conversation(panel, id, flash)
                                                    },
                                                )
                                                on_close=Callback::new(move |()| panel.set(None))
                                            />
                                        }
                                            .into_any()
                                    }
                                    PanelKind::Conversation => {
                                        let session_id = p.id;
                                        let close = Callback::new(move |()| panel.set(None));
                                        // Built apart rather than with an
                                        // optional prop, which cannot carry an
                                        // `Option` through an `into` prop.
                                        match p.flash {
                                            Some(flash) => {
                                                view! {
                                                    <ConversationFile
                                                        session_id=session_id
                                                        highlight_idea=flash
                                                        on_close=close
                                                    />
                                                }
                                                    .into_any()
                                            }
                                            None => {
                                                view! {
                                                    <ConversationFile session_id=session_id on_close=close />
                                                }
                                                    .into_any()
                                            }
                                        }
                                    }
                                }}
                            </Sheet>
                        }
                    })
            }}
        </div>
    }
}
