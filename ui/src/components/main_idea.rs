//! The windows that make a main idea, and the small picker that puts one idea
//! under another. Shared by the Ideas tab, the idea's own file and the map.
//!
//! A main idea is the larger truth some ideas point at. It has no quote and no
//! evidence; it is made by the person in their own words, or proposed by the
//! model from what the person picked and made only when they accept it. A
//! proposal is shown here and nowhere else: nothing is stored until the person
//! presses "Make main idea", so closing the window loses nothing that was
//! really kept.
//!
//! None of these windows adds an Escape handler: they sit in a `Sheet`, which
//! owns that.

use std::collections::HashMap;

use leptos::ev;
use leptos::prelude::*;

use crate::components::kit::Sheet;
use crate::icons::IconClose;
use crate::shared::folders::ROOT_FOLDER;
use crate::shared::hierarchy::IdeaRef;
use crate::shared::i18n::{t, tv};
use crate::shared::ideas::{
    create_main_idea, edit_idea, link_ideas, suggest_main_ideas, unlink_ideas, MainProposal,
};
use crate::shared::notice::{notify, warn};

/// How many choices the picker lists at once. A long list is narrowed by typing,
/// not scrolled.
const PICK_SHOWN: usize = 80;

/// Put `child` under the main idea `parent`. A refusal (a loop, an idea under
/// itself) is shown as the backend worded it. The lists follow `ideas:changed`.
pub fn attach(parent: i64, child: i64) {
    leptos::task::spawn_local(async move {
        if let Err(e) = link_ideas(parent, child).await {
            warn(e);
        }
    });
}

/// Take `child` out from under `parent`. Neither idea is deleted.
pub fn detach(parent: i64, child: i64) {
    leptos::task::spawn_local(async move {
        if let Err(e) = unlink_ideas(parent, child).await {
            warn(e);
        }
    });
}

fn head(title: &'static str, on_close: Callback<()>) -> impl IntoView {
    view! {
        <div class="sheet-head">
            <h2 class="sheet-title">{move || t(title)}</h2>
            <button class="icon-btn" data-tip=move || t("close") on:click=move |_| on_close.run(())>
                <IconClose />
            </button>
        </div>
    }
}

/// "Make a main idea": the ideas picked, a title and a claim, both the
/// person's own.
#[component]
pub fn GatherSheet(
    /// The ideas that will sit under it.
    selected: Vec<IdeaRef>,
    /// Where it is filed. `None` is the root folder.
    folder: Option<i64>,
    /// Called with the new idea's id once it is made.
    on_done: Callback<i64>,
    /// Cancel, Escape, or a click outside.
    on_close: Callback<()>,
    /// Over another sheet, such as an idea's file.
    #[prop(default = 0)]
    depth: usize,
) -> impl IntoView {
    let title = RwSignal::new(String::new());
    let claim = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let ids: Vec<i64> = selected.iter().map(|r| r.id).collect();
    let count = ids.len();
    let named = StoredValue::new(selected);

    let make = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        let (name, said) =
            (title.get_untracked().trim().to_string(), claim.get_untracked().trim().to_string());
        let problem = if ids.is_empty() {
            Some("main_idea_need_ideas")
        } else if name.is_empty() {
            Some("main_idea_need_title")
        } else if said.is_empty() {
            Some("main_idea_need_claim")
        } else {
            None
        };
        if let Some(key) = problem {
            error.set(Some(t(key)));
            return;
        }
        error.set(None);
        busy.set(true);
        let ids = ids.clone();
        leptos::task::spawn_local(async move {
            match create_main_idea(&name, &said, &ids, folder.unwrap_or(ROOT_FOLDER), "person").await {
                Ok(id) => {
                    notify(tv("main_idea_made", &[("title", &name)]));
                    on_done.try_run(id);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = busy.try_set(false);
        });
    });

    view! {
        <Sheet on_close=on_close depth=depth class="nt-sheet hy-sheet">
            {head("main_idea_gather_title", on_close)}
            <div class="nt-sheet-body">
                <p class="nt-hint">{move || t("main_idea_gather_blurb")}</p>
                <div class="hy-gathers">
                    <p class="hy-label">
                        {move || {
                            if count == 1 {
                                t("main_idea_gathers_one")
                            } else {
                                tv("main_idea_gathers", &[("n", &count)])
                            }
                        }}
                    </p>
                    <ul class="hy-gather-list">
                        {move || {
                            named
                                .get_value()
                                .into_iter()
                                .map(|r| view! { <li>{r.title}</li> })
                                .collect_view()
                        }}
                    </ul>
                </div>
                <label class="hy-field">
                    <span class="hy-label">{move || t("main_idea_title_label")}</span>
                    <input
                        type="text"
                        class="field"
                        placeholder=move || t("main_idea_title_hint")
                        prop:value=move || title.get()
                        on:input=move |e| title.set(event_target_value(&e))
                        on:keydown=move |e: ev::KeyboardEvent| {
                            if e.key() == "Enter" {
                                e.prevent_default();
                                make.run(());
                            }
                        }
                    />
                </label>
                <label class="hy-field">
                    <span class="hy-label">{move || t("main_idea_claim_label")}</span>
                    <textarea
                        class="field"
                        rows="4"
                        placeholder=move || t("main_idea_claim_hint")
                        prop:value=move || claim.get()
                        on:input=move |e| claim.set(event_target_value(&e))
                    ></textarea>
                </label>
                {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
            </div>
            <div class="nt-sheet-foot">
                <span class="nt-sheet-note"></span>
                <button type="button" class="btn" on:click=move |_| on_close.run(())>
                    {move || t("cancel")}
                </button>
                <button
                    type="button"
                    class="btn on"
                    disabled=move || busy.get()
                    on:click=move |_| make.run(())
                >
                    {move || t("main_idea_make")}
                </button>
            </div>
        </Sheet>
    }
}

/// "Suggest main ideas": the model proposes larger ideas, each shown with the
/// ideas it would gather and why. Accepting one makes it (marked as coming from
/// the model); dismissing one only drops it from this window.
#[component]
pub fn SuggestSheet(
    /// Look only at these ideas. `None` looks at the folder's ideas that sit
    /// under no main idea yet.
    #[prop(optional_no_strip)]
    among: Option<Vec<i64>>,
    /// The folder looked at, and where an accepted idea is filed.
    folder: Option<i64>,
    /// Every idea the caller knows by name, so a proposal can say what it
    /// gathers.
    titles: Vec<IdeaRef>,
    /// Called with the new idea's id each time one is accepted.
    on_done: Callback<i64>,
    on_close: Callback<()>,
    #[prop(default = 0)] depth: usize,
) -> impl IntoView {
    let hint = RwSignal::new(String::new());
    // `None` until the model has been asked; the number is the card's own, so a
    // card stays the same card as the others leave.
    let proposals = RwSignal::new(None::<Vec<(usize, MainProposal)>>);
    let proposed = RwSignal::new(0usize);
    let busy = RwSignal::new(false);
    let making = RwSignal::new(None::<usize>);
    let error = RwSignal::new(None::<String>);
    let among_count = among.as_ref().map(Vec::len);
    let names: StoredValue<HashMap<i64, String>> =
        StoredValue::new(titles.into_iter().map(|r| (r.id, r.title)).collect());

    let ask = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        proposals.set(None);
        let said = hint.get_untracked().trim().to_string();
        let among = among.clone();
        leptos::task::spawn_local(async move {
            let hint = (!said.is_empty()).then_some(said.as_str());
            match suggest_main_ideas(folder, hint, among.as_deref()).await {
                Ok(list) => {
                    let _ = proposed.try_set(list.len());
                    let _ = proposals.try_set(Some(list.into_iter().enumerate().collect()));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = busy.try_set(false);
        });
    });

    let drop_card = move |card: usize| {
        let _ = proposals.try_update(|all| {
            if let Some(all) = all {
                all.retain(|(at, _)| *at != card);
            }
        });
    };
    let accept = move |card: usize, p: MainProposal| {
        if making.get_untracked().is_some() {
            return;
        }
        making.set(Some(card));
        leptos::task::spawn_local(async move {
            let at = folder.unwrap_or(ROOT_FOLDER);
            // "model": it is the model's proposal, and the person accepted it.
            match create_main_idea(&p.title, &p.claim, &p.child_ids, at, "model").await {
                Ok(id) => {
                    notify(tv("main_idea_made", &[("title", &p.title)]));
                    drop_card(card);
                    on_done.try_run(id);
                }
                Err(e) => warn(e),
            }
            let _ = making.try_set(None);
        });
    };

    view! {
        <Sheet on_close=on_close depth=depth class="nt-sheet hy-sheet">
            {head("main_idea_suggest_title", on_close)}
            <div class="nt-sheet-body">
                <p class="nt-hint">{move || t("main_idea_suggest_blurb")}</p>
                <p class="nt-sheet-note">
                    {move || match among_count {
                        Some(1) => t("main_idea_suggest_among_one"),
                        Some(n) => tv("main_idea_suggest_among", &[("n", &n)]),
                        None => t("main_idea_suggest_all"),
                    }}
                </p>
                <div class="hy-ask">
                    <label class="hy-field">
                        <span class="hy-label">{move || t("main_idea_hint_label")}</span>
                        <input
                            type="text"
                            class="field"
                            placeholder=move || t("main_idea_hint_placeholder")
                            prop:value=move || hint.get()
                            prop:disabled=move || busy.get()
                            on:input=move |e| hint.set(event_target_value(&e))
                            on:keydown=move |e: ev::KeyboardEvent| {
                                if e.key() == "Enter" {
                                    e.prevent_default();
                                    ask.run(());
                                }
                            }
                        />
                    </label>
                    <button
                        type="button"
                        class="btn on"
                        disabled=move || busy.get()
                        on:click=move |_| ask.run(())
                    >
                        {move || t("main_idea_suggest")}
                    </button>
                </div>
                {move || busy.get().then(|| view! {
                    <p class="nt-wait" role="status">{t("main_idea_suggesting")}</p>
                })}
                {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
                {move || {
                    if busy.get() {
                        return ().into_any();
                    }
                    match proposals.get() {
                        None => ().into_any(),
                        Some(list) if list.is_empty() => view! {
                            <p class="nt-wait">
                                {if proposed.get_untracked() == 0 {
                                    t("main_idea_none")
                                } else {
                                    t("main_idea_all_done")
                                }}
                            </p>
                        }
                        .into_any(),
                        Some(list) => list
                            .into_iter()
                            .map(|(card, p)| {
                                let gathers: Vec<String> = names.with_value(|n| {
                                    p.child_ids
                                        .iter()
                                        .map(|id| {
                                            n.get(id).cloned().unwrap_or_else(|| format!("Idea {id}"))
                                        })
                                        .collect()
                                });
                                let for_accept = p.clone();
                                view! {
                                    <article class="hy-proposal">
                                        <p class="hy-label">{move || t("main_idea_proposal")}</p>
                                        <h3 class="hy-prop-title">{p.title.clone()}</h3>
                                        <p class="hy-prop-claim">{p.claim.clone()}</p>
                                        <p class="hy-prop-gathers">
                                            <span class="hy-label">{move || t("main_idea_gathers_list")}</span>
                                            ": "
                                            {gathers.join(" · ")}
                                        </p>
                                        {(!p.why.trim().is_empty())
                                            .then(|| view! { <p class="hy-prop-why">{p.why.clone()}</p> })}
                                        <div class="hy-prop-btns">
                                            <button
                                                type="button"
                                                class="btn on"
                                                disabled=move || making.with(Option::is_some)
                                                aria-busy=move || (making.get() == Some(card)).to_string()
                                                on:click=move |_| accept(card, for_accept.clone())
                                            >
                                                {move || t("main_idea_accept")}
                                            </button>
                                            <button
                                                type="button"
                                                class="btn"
                                                on:click=move |_| drop_card(card)
                                            >
                                                {move || t("main_idea_dismiss")}
                                            </button>
                                        </div>
                                    </article>
                                }
                            })
                            .collect_view()
                            .into_any(),
                    }
                }}
            </div>
        </Sheet>
    }
}

/// A short list of ideas to pick one from, with a box that narrows it: "Add
/// under…" offers main ideas, "Add spark…" offers ideas.
#[component]
pub fn IdeaPicker(
    /// The key of the window's title.
    title: &'static str,
    choices: Vec<IdeaRef>,
    /// Called with the one picked. The caller closes the window.
    on_pick: Callback<i64>,
    on_close: Callback<()>,
    #[prop(default = 0)] depth: usize,
) -> impl IntoView {
    let query = RwSignal::new(String::new());
    let all = StoredValue::new(choices);
    let shown = Memo::new(move |_| {
        let q = query.with(|q| q.trim().to_lowercase());
        all.with_value(|all| {
            all.iter()
                .filter(|r| q.is_empty() || r.title.to_lowercase().contains(&q))
                .take(PICK_SHOWN + 1)
                .cloned()
                .collect::<Vec<_>>()
        })
    });

    view! {
        <Sheet on_close=on_close depth=depth class="nt-sheet hy-sheet">
            {head(title, on_close)}
            <div class="nt-sheet-body">
                <input
                    type="text"
                    class="field"
                    placeholder=move || t("main_idea_pick_filter")
                    prop:value=move || query.get()
                    on:input=move |e| query.set(event_target_value(&e))
                />
                {move || {
                    let list = shown.get();
                    if list.is_empty() {
                        return view! { <p class="nt-wait">{t("main_idea_pick_none")}</p> }.into_any();
                    }
                    let more = list.len() > PICK_SHOWN;
                    view! {
                        <ul class="hy-pick">
                            {list
                                .into_iter()
                                .take(PICK_SHOWN)
                                .map(|r| {
                                    let id = r.id;
                                    view! {
                                        <li>
                                            <button
                                                type="button"
                                                class="hy-pick-btn"
                                                on:click=move |_| on_pick.run(id)
                                            >
                                                {r.title}
                                            </button>
                                        </li>
                                    }
                                })
                                .collect_view()}
                        </ul>
                        {more.then(|| view! { <p class="nt-hint">"…"</p> })}
                    }
                    .into_any()
                }}
            </div>
        </Sheet>
    }
}

/// "Edit claim" for a main idea: reword it by hand. The earlier wording is kept
/// as a revision by the backend, as for any idea.
#[component]
pub fn EditClaimSheet(
    idea_id: i64,
    /// Said at the top, so it is plain which idea this is.
    title: String,
    claim: String,
    on_close: Callback<()>,
    #[prop(default = 0)] depth: usize,
) -> impl IntoView {
    let draft = RwSignal::new(claim);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let title = StoredValue::new(title);

    let save = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        let said = draft.get_untracked().trim().to_string();
        if said.is_empty() {
            error.set(Some(t("main_idea_need_claim")));
            return;
        }
        busy.set(true);
        leptos::task::spawn_local(async move {
            match edit_idea(idea_id, &said).await {
                Ok(()) => {
                    on_close.try_run(());
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = busy.try_set(false);
        });
    });

    view! {
        <Sheet on_close=on_close depth=depth class="nt-sheet hy-sheet">
            {head("ideas_tree_edit_claim", on_close)}
            <div class="nt-sheet-body">
                <p class="hy-label">{move || title.get_value()}</p>
                <textarea
                    class="field"
                    rows="5"
                    aria-label=move || t("main_idea_claim_label")
                    prop:value=move || draft.get()
                    on:input=move |e| draft.set(event_target_value(&e))
                ></textarea>
                {move || error.get().map(|e| view! { <p class="error" role="alert">{e}</p> })}
            </div>
            <div class="nt-sheet-foot">
                <span class="nt-sheet-note"></span>
                <button type="button" class="btn" on:click=move |_| on_close.run(())>
                    {move || t("cancel")}
                </button>
                <button
                    type="button"
                    class="btn on"
                    disabled=move || busy.get()
                    on:click=move |_| save.run(())
                >
                    {move || t("ideas_tree_edit_save")}
                </button>
            </div>
        </Sheet>
    }
}
