//! What the reconciliation engine would not settle alone. Was `Review.tsx`.
//!
//! Possible repeats, refinements and contradictions wait here until a person
//! says what to do with them, one pair at a time. Merges the engine made on
//! its own are listed under History, each one still takeable-back, so an
//! over-eager fold is a click to undo rather than something lost.
//!
//! Decisions are optimistic: the pair leaves the queue at once and the call
//! runs behind it. `inflight` remembers which pairs are still being decided,
//! so a refresh that lands first cannot bring one back for a second.

use std::collections::HashSet;

use futures::channel::oneshot;
use futures::future::Shared;
use futures::FutureExt;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;

use crate::components::folders::{Anchor, FolderPicker};
use crate::components::kit::Sheet;
use crate::components::lists::FolderMark;
use crate::format::long_date;
use crate::local::{listen_dom, on_cleanup};
use crate::shared::ideas::on_ideas_changed;
use crate::shared::folders::{current_folder, folder_color, list_folders, ROOT_FOLDER};
use crate::shared::views::{
    decide_review, list_merges, list_review, parse_votes, sweep_engine, undo_merge, MergeItem,
    ReviewItem, REVIEW_CHANGED,
};
use crate::tauri::listen_scoped;

/// What each kind of pair is really asking.
fn kind_label(kind: &str) -> &'static str {
    match kind {
        "duplicate" => "Said twice?",
        "refines" => "Said more precisely?",
        _ => "Can't both be true?",
    }
}

/// What a judge is, in words rather than its id. A swapped read is named
/// apart so its agreement with the first one is not read as two judges.
fn judge_label(judge: &str) -> String {
    match judge {
        "llm" => "language model",
        "llm_swapped" => "language model, sides swapped",
        "nli" => "local check",
        other => other,
    }
    .to_string()
}

/// The filter chips, in the order the number keys select them.
const FILTERS: [(&str, &str); 4] = [
    ("all", "All"),
    ("duplicate", "Repeats"),
    ("refines", "Refinements"),
    ("contradicts", "Contradictions"),
];

fn accept_label(kind: &str) -> &'static str {
    if kind == "contradicts" {
        "Mark as contradiction"
    } else {
        "Merge"
    }
}

fn reject_label(kind: &str) -> &'static str {
    if kind == "contradicts" {
        "Not a contradiction"
    } else {
        "Keep apart"
    }
}

fn pct(n: f64) -> String {
    format!("{}%", (n * 100.0).round())
}

/// A word with case and edge punctuation stripped, for comparing claims.
fn norm(w: &str) -> String {
    w.to_lowercase().trim_matches(|c: char| !c.is_alphanumeric()).to_string()
}

#[derive(Clone, Debug, PartialEq)]
struct Part {
    text: String,
    diff: bool,
}

/// Cut a claim into alternating runs of words and whitespace.
fn runs(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut space = None;
    for ch in s.chars() {
        let w = ch.is_whitespace();
        if space != Some(w) && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        space = Some(w);
        cur.push(ch);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Split two claims into runs, marking words found in only one of them. When
/// more than 60% of either side differs the sentences are unrelated and
/// highlighting everything would be noise, so neither side is marked.
fn diff_claims(a: &str, b: &str) -> (Vec<Part>, Vec<Part>) {
    let (ta, tb) = (runs(a), runs(b));
    let words = |ts: &[String]| -> HashSet<String> {
        ts.iter().map(|t| norm(t)).filter(|w| !w.is_empty()).collect()
    };
    let (set_a, set_b) = (words(&ta), words(&tb));
    let mark = |ts: Vec<String>, other: &HashSet<String>| -> Vec<Part> {
        ts.into_iter()
            .map(|t| {
                let n = norm(&t);
                Part { diff: !n.is_empty() && !other.contains(&n), text: t }
            })
            .collect()
    };
    let (pa, pb) = (mark(ta, &set_b), mark(tb, &set_a));
    let ratio = |ps: &[Part]| -> f64 {
        let w: Vec<&Part> = ps.iter().filter(|p| !norm(&p.text).is_empty()).collect();
        if w.is_empty() {
            0.0
        } else {
            w.iter().filter(|p| p.diff).count() as f64 / w.len() as f64
        }
    };
    if ratio(&pa) > 0.6 || ratio(&pb) > 0.6 {
        let whole = |s: &str| vec![Part { text: s.to_string(), diff: false }];
        return (whole(a), whole(b));
    }
    (pa, pb)
}

fn marked(parts: Vec<Part>) -> impl IntoView {
    parts
        .into_iter()
        .map(|p| {
            if p.diff {
                view! { <mark class="rv-diff">{p.text}</mark> }.into_any()
            } else {
                view! { <span>{p.text}</span> }.into_any()
            }
        })
        .collect_view()
}

/// One claim, with the name above it when that name adds anything.
fn side(label: &'static str, title: &str, claim: &str, parts: Vec<Part>) -> impl IntoView {
    let named = !title.trim().is_empty() && title.trim() != claim.trim();
    view! {
        <section class="rv-card" aria-label=format!("Idea {label}")>
            <span class="rv-card-label">{label}</span>
            {named.then(|| view! { <strong class="rv-card-title">{title.to_string()}</strong> })}
            <p class="rv-card-claim">{marked(parts)}</p>
        </section>
    }
}

/// Newest merge touching this pair, or None when none can be told apart.
fn find_merge(merges: &[MergeItem], item: &ReviewItem) -> Option<MergeItem> {
    let ids = [item.idea_a, item.idea_b];
    merges
        .iter()
        .filter(|m| ids.contains(&m.kept_id) && m.absorbed_id.is_some_and(|a| ids.contains(&a)))
        .max_by(|a, b| (&a.created_at, a.id).cmp(&(&b.created_at, b.id)))
        .cloned()
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Waiting,
    History,
}

/// The undo offer after an accepted merge.
#[derive(Clone)]
struct Toast {
    key: u64,
    item: ReviewItem,
    /// Settles when the decide call has, so an undo never races it.
    done: Shared<oneshot::Receiver<bool>>,
}

#[component]
pub fn Review(on_close: Callback<()>) -> impl IntoView {
    let items = RwSignal::new(None::<Vec<ReviewItem>>);
    let merges = RwSignal::new(None::<Vec<MergeItem>>);
    let error = RwSignal::new(None::<String>);
    let tab = RwSignal::new(Tab::Waiting);
    let filter = RwSignal::new("all");
    let sel_id = RwSignal::new(None::<i64>);
    let skipped = RwSignal::new(HashSet::<i64>::new());
    let toast = RwSignal::new_local(None::<Toast>);
    let busy_merge = RwSignal::new(None::<i64>);
    let sweeping = RwSignal::new(false);
    // Which folder the re-check runs on.
    let folder_id = RwSignal::new(ROOT_FOLDER);
    let folder_name = RwSignal::new("Root".to_string());
    let picking = RwSignal::new(false);
    let anchor = RwSignal::new(None::<Anchor>);

    // Pairs whose decide call has not come back; a refresh must not bring them back.
    let inflight = StoredValue::new(HashSet::<i64>::new());
    let toast_key = StoredValue::new(0_u64);
    let list_ref = NodeRef::<html::Div>::new();

    // Run from event callbacks too, so it may outlive the sheet.
    let refresh = move || {
        let _ = sweeping.try_set(false);
        spawn_local(async move {
            match list_review().await {
                Ok(list) => {
                    let list: Vec<ReviewItem> = list
                        .into_iter()
                        .filter(|i| !inflight.try_with_value(|s| s.contains(&i.id)).unwrap_or(false))
                        .collect();
                    let _ = items.try_set(Some(list));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
        spawn_local(async move {
            match list_merges(20).await {
                Ok(m) => {
                    let _ = merges.try_set(Some(m));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    refresh();
    listen_scoped::<serde_json::Value>(REVIEW_CHANGED, move |_| refresh());
    // Ideas moving can bring pairs with them, so both are watched.
    on_ideas_changed(refresh);

    spawn_local(async move {
        if let Ok(id) = current_folder().await {
            let _ = folder_id.try_set(id);
        }
    });
    Effect::new(move |_| {
        let id = folder_id.get();
        picking.track();
        spawn_local(async move {
            if let Ok(all) = list_folders().await {
                let name = all.into_iter().find(|f| f.id == id).map_or_else(|| "Root".to_string(), |f| f.name);
                let _ = folder_name.try_set(name);
            }
        });
    });

    let counts = Memo::new(move |_| {
        let mut c = [0_usize; 4];
        items.with(|list| {
            for i in list.iter().flatten() {
                c[0] += 1;
                if let Some(p) = FILTERS.iter().skip(1).position(|f| f.0 == i.kind) {
                    c[p + 1] += 1;
                }
            }
        });
        c
    });

    // What the queue shows: filtered, most confident first, skipped last.
    let ordered = Memo::new(move |_| {
        let f = filter.get();
        let skip = skipped.get();
        let mut list: Vec<ReviewItem> = items
            .get()
            .unwrap_or_default()
            .into_iter()
            .filter(|i| f == "all" || i.kind == f)
            .collect();
        list.sort_by(|a, b| {
            let (sa, sb) = (skip.contains(&a.id), skip.contains(&b.id));
            sa.cmp(&sb)
                .then(b.confidence.partial_cmp(&a.confidence).unwrap_or(std::cmp::Ordering::Equal))
                .then(a.id.cmp(&b.id))
        });
        list
    });
    let sel_idx = Memo::new(move |_| {
        let id = sel_id.get();
        ordered.with(|o| o.iter().position(|i| Some(i.id) == id).unwrap_or(0))
    });
    let sel = Memo::new(move |_| ordered.with(|o| o.get(sel_idx.get()).cloned()));
    let sel_now = Memo::new(move |_| sel.with(|s| s.as_ref().map(|i| i.id)));

    // Keep the selected row in view as the selection moves.
    Effect::new(move |_| {
        tab.track();
        let (Some(list), Some(id)) = (list_ref.get(), sel_now.get()) else { return };
        if let Ok(Some(row)) = list.query_selector(&format!("[data-id=\"{id}\"]")) {
            let opts = web_sys::ScrollIntoViewOptions::new();
            opts.set_block(web_sys::ScrollLogicalPosition::Nearest);
            opts.set_inline(web_sys::ScrollLogicalPosition::Nearest);
            row.scroll_into_view_with_scroll_into_view_options(&opts);
        }
    });

    // The undo offer lapses after six seconds.
    Effect::new(move |_| {
        let Some(t) = toast.get() else { return };
        let key = t.key;
        let lapse = move || {
            toast.try_update(|cur| {
                if cur.as_ref().is_some_and(|c| c.key == key) {
                    *cur = None;
                }
            });
        };
        if let Ok(handle) = set_timeout_with_handle(lapse, std::time::Duration::from_secs(6)) {
            on_cleanup(move || handle.clear());
        }
    });

    // Settle the pair now and call the backend in the background.
    let decide = move |item: ReviewItem, accept: bool| {
        let id = item.id;
        let ord = ordered.get_untracked();
        let next = match ord.iter().position(|i| i.id == id) {
            Some(ix) => ord.get(ix + 1).or_else(|| ix.checked_sub(1).and_then(|p| ord.get(p))),
            None => ord.first(),
        }
        .map(|i| i.id);
        inflight.update_value(|s| {
            s.insert(id);
        });
        items.update(|list| {
            if let Some(l) = list {
                l.retain(|i| i.id != id);
            }
        });
        sel_id.set(next);
        error.set(None);

        let (tx, rx) = oneshot::channel::<bool>();
        let back = item.clone();
        spawn_local(async move {
            let result = decide_review(id, accept).await;
            let _ = inflight.try_update_value(|s| {
                s.remove(&id);
            });
            match result {
                Ok(()) => {
                    refresh();
                    let _ = tx.send(true);
                }
                Err(e) => {
                    // Put it back and say why.
                    let _ = items.try_update(|list| {
                        let l = list.get_or_insert_with(Vec::new);
                        if !l.iter().any(|i| i.id == back.id) {
                            l.push(back);
                        }
                    });
                    let _ = tab.try_set(Tab::Waiting);
                    let _ = filter.try_set("all");
                    let _ = sel_id.try_set(Some(id));
                    let _ = toast.try_set(None);
                    let _ = error.try_set(Some(e));
                    let _ = tx.send(false);
                }
            }
        });

        if accept && item.kind != "contradicts" {
            let key = toast_key.try_update_value(|k| {
                *k += 1;
                *k
            });
            toast.set(key.map(|key| Toast { key, item, done: rx.shared() }));
        }
    };

    let skip = move |item: ReviewItem| {
        let ord = ordered.get_untracked();
        let next = match ord.iter().position(|i| i.id == item.id) {
            Some(ix) => ord.get(ix + 1).or_else(|| ord.first()),
            None => ord.first(),
        }
        .map(|i| i.id);
        skipped.update(|s| {
            s.insert(item.id);
        });
        sel_id.set(next);
    };

    let step = move |delta: isize| {
        let ord = ordered.get_untracked();
        if ord.is_empty() {
            return;
        }
        let i = (sel_idx.get_untracked() as isize + delta).clamp(0, ord.len() as isize - 1) as usize;
        sel_id.set(Some(ord[i].id));
    };

    let undo_toast = move || {
        let Some(t) = toast.get_untracked() else { return };
        toast.set(None);
        spawn_local(async move {
            if t.done.await != Ok(true) {
                return;
            }
            match list_merges(20).await {
                Ok(all) => match find_merge(&all, &t.item) {
                    None => {
                        let _ = error.try_set(Some(
                            "Couldn't tell which merge that was. Use the History tab to undo it.".to_string(),
                        ));
                        return;
                    }
                    Some(hit) => {
                        if let Err(e) = undo_merge(hit.id).await {
                            let _ = error.try_set(Some(e));
                        }
                    }
                },
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            refresh();
        });
    };

    let undo_row = move |id: i64| {
        busy_merge.set(Some(id));
        spawn_local(async move {
            if let Err(e) = undo_merge(id).await {
                let _ = error.try_set(Some(e));
            }
            let _ = busy_merge.try_set(None);
            refresh();
        });
    };

    let sweep_timer = StoredValue::new(None::<TimeoutHandle>);
    on_cleanup(move || {
        if let Some(Some(h)) = sweep_timer.try_get_value() {
            h.clear();
        }
    });
    let start_sweep = move || {
        sweeping.set(true);
        let folder = folder_id.get_untracked();
        spawn_local(async move {
            if let Err(e) = sweep_engine(true, Some(folder)).await {
                let _ = error.try_set(Some(e));
            }
        });
        if let Some(Some(h)) = sweep_timer.try_get_value() {
            h.clear();
        }
        let timer = set_timeout_with_handle(
            move || {
                let _ = sweeping.try_set(false);
            },
            std::time::Duration::from_secs(60),
        )
        .ok();
        sweep_timer.set_value(timer);
    };

    // Keys: one window listener for the life of the panel.
    let win = window();
    listen_dom(win.as_ref(), "keydown", None, move |e| {
        let Ok(e) = e.dyn_into::<web_sys::KeyboardEvent>() else { return };
        if picking.get_untracked() || e.default_prevented() || e.ctrl_key() || e.meta_key() || e.alt_key() {
            return;
        }
        let target = e.target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok());
        if let Some(t) = &target {
            if t.is_content_editable() || matches!(t.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT") {
                return;
            }
        }
        let on_button = target.as_ref().is_some_and(|t| t.tag_name() == "BUTTON");
        let key = e.key();
        let k = if key.chars().count() == 1 { key.to_lowercase() } else { key };
        let k = k.as_str();
        let selected = sel.get_untracked();

        if k == "h" {
            e.prevent_default();
            tab.update(|t| *t = if *t == Tab::Waiting { Tab::History } else { Tab::Waiting });
            return;
        }
        if k == "u" && toast.with_untracked(Option::is_some) {
            e.prevent_default();
            undo_toast();
            return;
        }
        if tab.get_untracked() != Tab::Waiting {
            return;
        }
        match (k, selected) {
            ("j" | "ArrowDown", _) => {
                e.prevent_default();
                step(1);
            }
            ("k" | "ArrowUp", _) => {
                e.prevent_default();
                step(-1);
            }
            ("a", Some(s)) => {
                e.prevent_default();
                decide(s, true);
            }
            ("Enter", Some(s)) if !on_button => {
                e.prevent_default();
                decide(s, true);
            }
            ("x", Some(s)) => {
                e.prevent_default();
                decide(s, false);
            }
            ("s", Some(s)) => {
                e.prevent_default();
                skip(s);
            }
            ("1" | "2" | "3" | "4", _) => {
                let n = k.parse::<usize>().unwrap_or(1) - 1;
                if counts.get_untracked()[n] > 0 {
                    e.prevent_default();
                    filter.set(FILTERS[n].0);
                }
            }
            _ => {}
        }
    });

    let loading = move || items.with(Option::is_none);

    let recheck = move || {
        if sweeping.get() {
            view! { <span class="muted">"Checking " {move || folder_name.get()} " in the background…"</span> }.into_any()
        } else {
            view! {
                <button
                    class="folder-banner compact"
                    style=move || format!("--folder-color: {}", folder_color(&folder_name.get()))
                    on:click=move |e: leptos::ev::MouseEvent| {
                        let button = e.current_target().and_then(|t| t.dyn_into::<web_sys::Element>().ok());
                        anchor.set(button.as_ref().map(Anchor::of));
                        picking.set(true);
                    }
                >
                    {move || view! { <FolderMark name=folder_name.get() id=folder_id.get() size=20 /> }}
                    <span class="folder-banner-text">
                        <span class="folder-banner-label">"Re-check"</span>
                        <span class="folder-banner-name">{move || folder_name.get()}</span>
                    </span>
                </button>
                <button class="btn" on:click=move |_| start_sweep()>"Re-check"</button>
            }
            .into_any()
        }
    };

    let queue = move || {
        view! {
            <aside class="rv-queue" aria-label="Waiting pairs">
                <div class="rv-chips" role="group" aria-label="Filter by kind">
                    {FILTERS
                        .iter()
                        .enumerate()
                        .map(|(i, (key, label))| {
                            let key = *key;
                            view! {
                                <button
                                    class=move || format!("rv-chip{}", if filter.get() == key { " on" } else { "" })
                                    disabled=move || counts.get()[i] == 0
                                    aria-pressed=move || (filter.get() == key).to_string()
                                    title=format!("Show {} ({})", label.to_lowercase(), i + 1)
                                    on:click=move |_| filter.set(key)
                                >
                                    {*label} " " <span class="rv-chip-n">{move || counts.get()[i]}</span>
                                </button>
                            }
                        })
                        .collect_view()}
                </div>

                <div
                    node_ref=list_ref
                    class="rv-list"
                    role="listbox"
                    aria-label="Pairs waiting on you"
                    aria-orientation="vertical"
                    tabindex="0"
                >
                    {move || {
                        loading()
                            .then(|| {
                                (0..6)
                                    .map(|_| view! { <div class="rv-row rv-skel" aria-hidden="true"></div> })
                                    .collect_view()
                            })
                    }}
                    <Show when=move || !loading()>
                        <For each=move || ordered.get() key=|i| i.id let:item>
                            {
                                let id = item.id;
                                let a = if item.title_a.trim().is_empty() { item.claim_a.clone() } else { item.title_a.trim().to_string() };
                                let b = if item.title_b.trim().is_empty() { item.claim_b.clone() } else { item.title_b.trim().to_string() };
                                let label = kind_label(&item.kind);
                                let conf = pct(item.confidence);
                                let spoken = format!("{a}, {b}, {conf}");
                                let is_skipped = move || skipped.with(|s| s.contains(&id));
                                let is_sel = move || sel_now.get() == Some(id);
                                view! {
                                    <div
                                        data-id=id
                                        role="option"
                                        aria-selected=move || is_sel().to_string()
                                        aria-label=move || {
                                            format!(
                                                "{label} {spoken}{}",
                                                if is_skipped() { ", skipped" } else { "" },
                                            )
                                        }
                                        class=move || {
                                            format!(
                                                "rv-row{}{}",
                                                if is_sel() { " sel" } else { "" },
                                                if is_skipped() { " skipped" } else { "" },
                                            )
                                        }
                                        on:click=move |_| sel_id.set(Some(id))
                                    >
                                        <span class=format!("rv-glyph {}", item.kind) aria-hidden="true"></span>
                                        <span class="rv-row-text">
                                            <span class="rv-row-title">{a}</span>
                                            <span class="rv-row-title">{b}</span>
                                            {move || is_skipped().then(|| view! { <span class="rv-row-note">"skipped"</span> })}
                                        </span>
                                        <span class="rv-row-conf" aria-hidden="true">
                                            <span class="rv-bar">
                                                <span style=format!("width: {conf}")></span>
                                            </span>
                                            <span class="rv-pct">{conf.clone()}</span>
                                        </span>
                                    </div>
                                }
                            }
                        </For>
                    </Show>
                </div>

                <p class="rv-hint muted">
                    <kbd>"J"</kbd>
                    <kbd>"K"</kbd>
                    " move · " <kbd>"A"</kbd> " accept · " <kbd>"X"</kbd> " reject · " <kbd>"S"</kbd> " skip · "
                    <kbd>"U"</kbd> " undo · " <kbd>"1"</kbd> "–" <kbd>"4"</kbd> " filter · " <kbd>"H"</kbd>
                    " history · " <kbd>"Esc"</kbd> " close"
                </p>
            </aside>
        }
    };

    let focus = move || {
        if loading() {
            return view! {
                <div class="rv-focus" aria-busy="true">
                    <div class="rv-focus-body">
                        <div class="rv-skel rv-skel-title"></div>
                        <div class="rv-pair">
                            <div class="rv-skel rv-skel-card"></div>
                            <div class="rv-skel rv-skel-card"></div>
                        </div>
                    </div>
                </div>
            }
            .into_any();
        }
        let Some(s) = sel.get() else {
            let any = items.with(|i| i.as_ref().is_some_and(|i| !i.is_empty()));
            return view! {
                <div class="rv-focus">
                    <div class="rv-empty">
                        <p>
                            {if any {
                                "Nothing in this filter."
                            } else {
                                "Nothing waiting. Possible repeats and contradictions the engine isn't sure about land here."
                            }}
                        </p>
                        <div class="rv-empty-actions">
                            {if any {
                                view! { <button class="btn" on:click=move |_| filter.set("all")>"Show all"</button> }
                                    .into_any()
                            } else {
                                view! {
                                    <button class="btn" disabled=move || sweeping.get() on:click=move |_| start_sweep()>
                                        "Re-check"
                                    </button>
                                }
                                    .into_any()
                            }}
                        </div>
                    </div>
                </div>
            }
            .into_any();
        };
        let votes = parse_votes(&s.votes);
        let (pa, pb) = diff_claims(&s.claim_a, &s.claim_b);
        let total = ordered.with(Vec::len);
        let (accept_item, reject_item, skip_item) = (s.clone(), s.clone(), s.clone());
        view! {
            <div class="rv-focus">
                <div class="rv-focus-body">
                    <div class="rv-question">
                        <h2>{kind_label(&s.kind)}</h2>
                        <span class="rv-meta">
                            {format!("{} of {total} · {}", sel_idx.get_untracked() + 1, pct(s.confidence))}
                        </span>
                    </div>

                    <div class="rv-pair">
                        {side("A", &s.title_a, &s.claim_a, pa)} {side("B", &s.title_b, &s.claim_b, pb)}
                    </div>

                    {(s.kind == "refines")
                        .then(|| s.merged_claim.clone())
                        .flatten()
                        .filter(|m| !m.is_empty())
                        .map(|m| {
                            view! {
                                <section class="rv-card rv-would" aria-label="Would read">
                                    <span class="rv-card-label">"Would read"</span>
                                    <p class="rv-card-claim">{m}</p>
                                </section>
                            }
                        })}

                    {s
                        .reason
                        .clone()
                        .filter(|r| !r.is_empty())
                        .map(|r| {
                            view! {
                                <div class="rv-why">
                                    <h3>"Why it was flagged"</h3>
                                    <p class="muted">{r}</p>
                                </div>
                            }
                        })}

                    {(!votes.is_empty())
                        .then(|| {
                            view! {
                                <ul class="rv-votes" aria-label="How the judges saw it">
                                    {votes
                                        .into_iter()
                                        .map(|v| {
                                            view! {
                                                <li class="rv-vote">
                                                    <span class="rv-vote-judge">{judge_label(&v.judge)}</span>
                                                    <span>{v.verdict.clone()}</span>
                                                    {(v.confidence > 0.0)
                                                        .then(|| view! { <span class="rv-vote-pct">{pct(v.confidence)}</span> })}
                                                </li>
                                            }
                                        })
                                        .collect_view()}
                                </ul>
                            }
                        })}
                </div>

                <div class="rv-actions">
                    <button class="btn on" on:click=move |_| decide(accept_item.clone(), true)>
                        {accept_label(&s.kind)} " " <kbd>"A"</kbd>
                    </button>
                    <button class="btn" on:click=move |_| decide(reject_item.clone(), false)>
                        {reject_label(&s.kind)} " " <kbd>"X"</kbd>
                    </button>
                    <button class="btn" on:click=move |_| skip(skip_item.clone())>"Skip " <kbd>"S"</kbd></button>
                </div>
            </div>
        }
        .into_any()
    };

    let history = move || {
        view! {
            <div class="rv-history">
                <p class="muted">
                    "Merges the engine made on its own, and ones you accepted. Undo puts the idea back as its own."
                </p>
                {move || match merges.get() {
                    None => {
                        (0..3)
                            .map(|_| view! { <div class="rv-skel rv-skel-card" aria-hidden="true"></div> })
                            .collect_view()
                            .into_any()
                    }
                    Some(m) if m.is_empty() => view! { <p class="muted">"No merges to take back."</p> }.into_any(),
                    Some(m) => {
                        m.into_iter()
                            .map(|m| {
                                let id = m.id;
                                view! {
                                    <div class="rv-merge">
                                        <div class="rv-merge-text">
                                            <strong>{m.kept_claim.clone()}</strong>
                                            <p class="muted">"← " {m.claim.clone()}</p>
                                            <span class="muted rv-merge-meta">
                                                {m.verdict.clone()} " · " {long_date(&m.created_at)}
                                            </span>
                                        </div>
                                        <button
                                            class="btn"
                                            disabled=move || busy_merge.get() == Some(id)
                                            on:click=move |_| undo_row(id)
                                        >
                                            "Undo"
                                        </button>
                                    </div>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }
                }}
            </div>
        }
    };

    view! {
        <Sheet on_close=on_close>
            <div class="pane-inner rv-root">
                <header class="head rv-head">
                    <button class="btn" on:click=move |_| on_close.run(())>"Back"</button>
                    <h1>"Review"</h1>
                    <div class="rv-tabs" role="tablist" aria-label="Review sections">
                        <button
                            role="tab"
                            aria-selected=move || (tab.get() == Tab::Waiting).to_string()
                            class=move || format!("btn{}", if tab.get() == Tab::Waiting { " on" } else { "" })
                            on:click=move |_| tab.set(Tab::Waiting)
                        >
                            "Waiting"
                            {move || items.with(|i| i.as_ref().map(|i| format!(" ({})", i.len())).unwrap_or_default())}
                        </button>
                        <button
                            role="tab"
                            aria-selected=move || (tab.get() == Tab::History).to_string()
                            class=move || format!("btn{}", if tab.get() == Tab::History { " on" } else { "" })
                            on:click=move |_| tab.set(Tab::History)
                        >
                            "History"
                            {move || merges.with(|m| m.as_ref().map(|m| format!(" ({})", m.len())).unwrap_or_default())}
                        </button>
                    </div>
                    <span class="head-end rv-head-end">{recheck}</span>
                </header>

                {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}

                {move || {
                    if tab.get() == Tab::Waiting {
                        view! { <div class="rv-shell">{queue()} {focus}</div> }.into_any()
                    } else {
                        history().into_any()
                    }
                }}
            </div>
        </Sheet>

        {move || {
            toast
                .with(Option::is_some)
                .then(|| {
                    view! {
                        <div class="rv-toast" role="status">
                            <span>"Merged"</span>
                            <button class="btn" on:click=move |_| undo_toast()>"Undo " <kbd>"U"</kbd></button>
                        </div>
                    }
                })
        }}

        <Show when=move || picking.get()>
            {move || {
                let color = folder_color(&folder_name.get_untracked()).to_string();
                let on_pick = Callback::new(move |id| folder_id.set(id));
                let on_close = Callback::new(move |()| {
                    picking.set(false);
                    anchor.set(None);
                });
                match anchor.get_untracked() {
                    Some(a) => view! {
                        <FolderPicker current=folder_id anchor=a color=color on_pick=on_pick on_close=on_close />
                    }
                    .into_any(),
                    None => view! {
                        <FolderPicker current=folder_id color=color on_pick=on_pick on_close=on_close />
                    }
                    .into_any(),
                }
            }}
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marked_words(parts: &[Part]) -> Vec<&str> {
        parts.iter().filter(|p| p.diff).map(|p| p.text.as_str()).collect()
    }

    #[test]
    fn marks_only_the_words_found_in_one_side() {
        let (a, b) = diff_claims("I like green tea a lot", "I like black tea a lot");
        assert_eq!(marked_words(&a), vec!["green"]);
        assert_eq!(marked_words(&b), vec!["black"]);
    }

    #[test]
    fn ignores_case_and_edge_punctuation() {
        let (a, b) = diff_claims("Cats sleep, mostly.", "cats sleep mostly");
        assert!(marked_words(&a).is_empty());
        assert!(marked_words(&b).is_empty());
    }

    #[test]
    fn keeps_whitespace_runs_so_the_text_rejoins() {
        let (a, _) = diff_claims("one  two\nthree", "one two three");
        let joined: String = a.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(joined, "one  two\nthree");
    }

    #[test]
    fn highlights_nothing_when_most_words_differ() {
        let (a, b) = diff_claims("alpha beta gamma delta", "one two three four");
        assert_eq!(a, vec![Part { text: "alpha beta gamma delta".into(), diff: false }]);
        assert_eq!(b, vec![Part { text: "one two three four".into(), diff: false }]);
    }

    #[test]
    fn exactly_sixty_percent_still_marks() {
        // Three of five words differ: 0.6 is not over the line.
        let (a, _) = diff_claims("a b c d e", "a b x y z");
        assert_eq!(marked_words(&a), vec!["c", "d", "e"]);
    }

    #[test]
    fn empty_claims_mark_nothing() {
        let (a, b) = diff_claims("", "  ");
        assert!(marked_words(&a).is_empty() && marked_words(&b).is_empty());
    }

    fn pair(a: i64, b: i64) -> ReviewItem {
        ReviewItem {
            id: 1,
            idea_a: a,
            idea_b: b,
            claim_a: String::new(),
            claim_b: String::new(),
            title_a: String::new(),
            title_b: String::new(),
            kind: "duplicate".into(),
            confidence: 0.9,
            reason: None,
            merged_claim: None,
            votes: "[]".into(),
            created_at: String::new(),
        }
    }

    fn merge(id: i64, kept: i64, absorbed: Option<i64>, at: &str) -> MergeItem {
        MergeItem {
            id,
            kept_id: kept,
            kept_claim: String::new(),
            absorbed_id: absorbed,
            claim: String::new(),
            verdict: String::new(),
            confidence: 1.0,
            created_at: at.into(),
        }
    }

    #[test]
    fn find_merge_picks_the_newest_merge_of_the_pair() {
        let merges = vec![
            merge(1, 10, Some(20), "2026-01-01"),
            merge(2, 20, Some(10), "2026-02-01"),
            merge(3, 10, Some(99), "2026-03-01"),
            merge(4, 10, None, "2026-04-01"),
        ];
        assert_eq!(find_merge(&merges, &pair(10, 20)).map(|m| m.id), Some(2));
        assert!(find_merge(&merges, &pair(5, 6)).is_none());
    }
}
