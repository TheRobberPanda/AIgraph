//! What the reconciliation engine would not settle alone. Was `Review.tsx`.
//!
//! Possible repeats, refinements and contradictions wait here until a person
//! says what to do with them. Merges the engine did make on its own are
//! listed underneath, each one still takeable-back, so an over-eager fold is
//! a click to undo rather than something lost.

use leptos::ev;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::folders::{Anchor, FolderPicker};
use crate::components::kit::Sheet;
use crate::components::lists::FolderMark;
use crate::format::long_date;
use crate::shared::folders::{current_folder, folder_color, list_folders, ROOT_FOLDER};
use crate::shared::hooks::timeout_scoped;
use crate::shared::ideas::on_ideas_changed;
use crate::shared::views::{
    decide_review, list_merges, list_review, parse_votes, sweep_engine, undo_merge, MergeItem,
    ReviewItem, Vote, REVIEW_CHANGED,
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

/// How the judges saw it, on one line. A swapped read is named apart so its
/// agreement with the first one is not read as two judges. A verdict without
/// a confidence — the local check's — is left bare rather than rounded to a
/// false "0%".
fn judged(votes: &[Vote]) -> String {
    votes
        .iter()
        .map(|v| {
            let judge = match v.judge.as_str() {
                "llm" => "language model",
                "llm_swapped" => "language model, sides swapped",
                "nli" => "local check",
                other => other,
            };
            let pct = if v.confidence > 0.0 {
                format!(" {}%", (v.confidence * 100.0).round())
            } else {
                String::new()
            };
            format!("{judge}: {}{pct}", v.verdict)
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// One claim, with the name above it when that name adds anything.
fn side(title: &str, claim: &str) -> impl IntoView {
    let named = !title.trim().is_empty() && title.trim() != claim.trim();
    view! {
        <div class="review-side">
            {named.then(|| view! { <strong>{title.to_string()}</strong> })}
            <span>{claim.to_string()}</span>
        </div>
    }
}

#[component]
pub fn Review(on_close: Callback<()>) -> impl IntoView {
    let items = RwSignal::new(None::<Vec<ReviewItem>>);
    let merges = RwSignal::new(None::<Vec<MergeItem>>);
    let error = RwSignal::new(None::<String>);
    // The card whose call is running, so both its buttons can sit disabled.
    let busy = RwSignal::new(None::<String>);
    let sweeping = RwSignal::new(false);
    // Which folder the re-check runs on. Picked here, not in Settings: the
    // list below is not filtered, so the scope is only about what to read.
    let folder_id = RwSignal::new(ROOT_FOLDER);
    let folder_name = RwSignal::new("Root".to_string());
    // Where the folder button is, so the picker can grow from it.
    let picking = RwSignal::new(None::<Anchor>);

    let refresh = move || {
        // A re-check reports its changes as events; the first of those is
        // how the notice stops saying it is still going.
        // Run from event callbacks too, so it may outlive the sheet.
        let _ = sweeping.try_set(false);
        leptos::task::spawn_local(async move {
            match list_review().await {
                Ok(r) => {
                    let _ = items.try_set(Some(r));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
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
    // Ideas moving can bring pairs with them, so both are watched.
    listen_scoped::<serde_json::Value>(REVIEW_CHANGED, move |_| refresh());
    on_ideas_changed(refresh);

    // The folder this re-check defaults to is the one being worked in.
    leptos::task::spawn_local(async move {
        if let Ok(id) = current_folder().await {
            let _ = folder_id.try_set(id);
        }
    });
    Effect::new(move |_| {
        let id = folder_id.get();
        picking.track();
        leptos::task::spawn_local(async move {
            if let Ok(all) = list_folders().await {
                let name = all.into_iter().find(|f| f.id == id).map_or_else(|| "Root".to_string(), |f| f.name);
                let _ = folder_name.try_set(name);
            }
        });
    });

    let decide = move |id: i64, accept: bool| {
        busy.set(Some(format!("review-{id}")));
        leptos::task::spawn_local(async move {
            if let Err(e) = decide_review(id, accept).await {
                let _ = error.try_set(Some(e));
            }
            let _ = busy.try_set(None);
            refresh();
        });
    };
    let undo = move |id: i64| {
        busy.set(Some(format!("merge-{id}")));
        leptos::task::spawn_local(async move {
            if let Err(e) = undo_merge(id).await {
                let _ = error.try_set(Some(e));
            }
            let _ = busy.try_set(None);
            refresh();
        });
    };
    // A long re-check says so until it reports a change or the notice times
    // out.
    let start_sweep = move |_| {
        sweeping.set(true);
        let folder = folder_id.get_untracked();
        leptos::task::spawn_local(async move {
            if let Err(e) = sweep_engine(true, Some(folder)).await {
                let _ = error.try_set(Some(e));
            }
        });
        timeout_scoped(60_000, move || {
            let _ = sweeping.try_set(false);
        });
    };

    view! {
        <Sheet on_close=on_close>
            <div class="pane-inner">
                <header class="head">
                    <button class="btn" on:click=move |_| on_close.run(())>"Back"</button>
                    <h1>"Review"</h1>
                    <span class="muted">
                        {move || match items.with(|i| i.as_ref().map(Vec::len)) {
                            None => "Loading…".to_string(),
                            Some(0) => "Nothing waiting".to_string(),
                            Some(n) => format!("{n} waiting"),
                        }}
                    </span>
                    <span class="head-end">
                        {move || {
                            if sweeping.get() {
                                view! {
                                    <span class="muted">
                                        "Checking " {move || folder_name.get()} " in the background…"
                                    </span>
                                }
                                    .into_any()
                            } else {
                                view! {
                                    <button
                                        class="folder-banner compact"
                                        style=move || format!("--folder-color: {}", folder_color(&folder_name.get()))
                                        on:click=move |e: ev::MouseEvent| {
                                            let button = e
                                                .current_target()
                                                .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
                                            picking.set(button.as_ref().map(Anchor::of));
                                        }
                                    >
                                        {move || {
                                            view! { <FolderMark name=folder_name.get() id=folder_id.get() size=20 /> }
                                        }}
                                        <span class="folder-banner-text">
                                            <span class="folder-banner-label">"Re-check"</span>
                                            <span class="folder-banner-name">{move || folder_name.get()}</span>
                                        </span>
                                    </button>
                                    <button class="btn" on:click=start_sweep>"Re-check"</button>
                                }
                                    .into_any()
                            }
                        }}
                    </span>
                </header>

                {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

                <h2 class="section">"Waiting on you"</h2>
                <Show when=move || items.with(|i| i.as_ref().is_some_and(Vec::is_empty))>
                    <p class="muted">
                        "Nothing waiting. Possible repeats and contradictions the engine isn't sure about land here."
                    </p>
                </Show>
                <For each=move || items.get().unwrap_or_default() key=|i| i.id let:item>
                    {
                        let id = item.id;
                        let line = judged(&parse_votes(&item.votes));
                        let contradicts = item.kind == "contradicts";
                        let is_busy = Signal::derive(move || busy.get() == Some(format!("review-{id}")));
                        view! {
                            <div class="review-card">
                                <div class="row">
                                    <strong>{kind_label(&item.kind)}</strong>
                                    <span class="muted">{format!("{}%", (item.confidence * 100.0).round())}</span>
                                </div>

                                <div class="review-pair">
                                    {side(&item.title_a, &item.claim_a)} {side(&item.title_b, &item.claim_b)}
                                </div>

                                {item.reason.clone().filter(|r| !r.is_empty()).map(|r| view! { <p class="muted">{r}</p> })}

                                {(item.kind == "refines")
                                    .then(|| item.merged_claim.clone())
                                    .flatten()
                                    .filter(|m| !m.is_empty())
                                    .map(|m| {
                                        view! {
                                            <p class="muted">
                                                <em>"Would read: " {m}</em>
                                            </p>
                                        }
                                    })}

                                {(!line.is_empty()).then(|| view! { <p class="muted">"How it was judged: " {line}</p> })}

                                <div class="review-actions">
                                    <button class="btn on" disabled=is_busy on:click=move |_| decide(id, true)>
                                        {if contradicts { "Mark as contradiction" } else { "Merge" }}
                                    </button>
                                    <button class="btn" disabled=is_busy on:click=move |_| decide(id, false)>
                                        {if contradicts { "Not a contradiction" } else { "Keep apart" }}
                                    </button>
                                </div>
                            </div>
                        }
                    }
                </For>

                <Show when=move || merges.with(|m| m.as_ref().is_some_and(|m| !m.is_empty()))>
                    <h2 class="section">"Recent merges"</h2>
                    <p class="muted">
                        "Merges the engine made on its own, and ones you accepted. Undo puts the idea back as its own."
                    </p>
                    <For each=move || merges.get().unwrap_or_default() key=|m| m.id let:merge>
                        {
                            let id = merge.id;
                            view! {
                                <div class="review-card">
                                    <div class="row">
                                        <strong>{merge.kept_claim.clone()}</strong>
                                    </div>
                                    <p class="muted">"← " {merge.claim.clone()}</p>
                                    <div class="review-actions">
                                        <span class="muted">
                                            {merge.verdict.clone()} " · " {long_date(&merge.created_at)}
                                        </span>
                                        <button
                                            class="btn"
                                            disabled=move || busy.get() == Some(format!("merge-{id}"))
                                            on:click=move |_| undo(id)
                                        >
                                            "Undo"
                                        </button>
                                    </div>
                                </div>
                            }
                        }
                    </For>
                </Show>
            </div>
        </Sheet>

        {move || {
            picking.get().map(|anchor| {
                view! {
                    <FolderPicker
                        current=folder_id
                        anchor=anchor
                        color=folder_color(&folder_name.get_untracked()).to_string()
                        on_pick=Callback::new(move |id| folder_id.set(id))
                        on_close=Callback::new(move |()| picking.set(None))
                    />
                }
            })
        }}
    }
}
