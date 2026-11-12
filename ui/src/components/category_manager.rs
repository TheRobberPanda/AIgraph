//! The categories table in Settings. Was `CategoryManager.tsx`.
//!
//! Every category, what kind of talk it is, the line the model is told, and how
//! many conversations wear it. The rail's picker only picks; creating,
//! renaming and deleting happen here.
//!
//! A default keeps its name, kind and line, and is hidden rather than deleted —
//! the model stops guessing it and the picker stops offering it, until the
//! defaults are reset.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::kit::{ArmedButton, Select, SelectOption};
use crate::icons::{IconPlus, IconTrash};
use crate::local::listen_dom;
use crate::on_bus;
use crate::shared::categories::{
    forget_category_everywhere, rename_category_everywhere, single_word, sync_catalog, Catalog,
    CATEGORIES_CHANGED,
};
use crate::shared::chat::{
    category_kinds, delete_category, rename_category, reset_default_categories, set_category_meta,
    suggest_category_meta, CategoryKinds, CategoryMeta, CategorySuggestion,
};
use crate::shared::labels::{label_color, set_label_color, LABEL_COLORS, LABEL_COLORS_CHANGED};

/// A change already under way, handed over as one future so every row can end
/// the same way: reload on success, say what went wrong on failure.
type Job = Pin<Box<dyn Future<Output = Result<(), String>>>>;

/// Only a single word is a valid category, so a name box refuses whitespace
/// before it is ever typed.
fn one_word(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()
}

fn talks(n: i64) -> String {
    format!("{n} talk{}", if n == 1 { "" } else { "s" })
}

/// The kinds a category can sit under, as the dropdown wants them.
fn kind_options(kinds: &[(String, String)]) -> Vec<SelectOption> {
    kinds
        .iter()
        .map(|(name, line)| SelectOption {
            value: name.clone(),
            label: name.clone(),
            meta: Some(line.clone()),
            color: None,
        })
        .collect()
}

#[component]
pub fn CategoryManager(
    /// Open with the add row already showing.
    #[prop(optional)]
    start_adding: bool,
) -> impl IntoView {
    let data = RwSignal::new(None::<CategoryKinds>);
    let error = RwSignal::new(None::<String>);
    let adding = RwSignal::new(start_adding);

    let reload = move || {
        leptos::task::spawn_local(async move {
            match category_kinds().await {
                Ok(k) => {
                    // The picker lists from the local mirror, so it is brought
                    // in step with the store every time the table is read.
                    sync_catalog(Catalog {
                        hidden: k.hidden.clone(),
                        custom: k.custom.iter().map(|m| m.name.clone()).collect(),
                    });
                    let _ = data.try_set(Some(k));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    reload();
    // A pick in the rail changes the counts.
    on_bus!(CATEGORIES_CHANGED, move |()| reload());

    let run = move |job: Job| {
        error.set(None);
        leptos::task::spawn_local(async move {
            match job.await {
                Ok(()) => reload(),
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    let rename = move |from: String, to: String| {
        run(Box::pin(async move {
            rename_category(&from, &to).await?;
            // The store owns the rename; the local cache follows it, so the
            // rail and the map wear the new word without a reload.
            rename_category_everywhere(&from, &to);
            Ok(())
        }));
    };
    let remove = move |name: String| {
        run(Box::pin(async move {
            delete_category(&name).await?;
            forget_category_everywhere(&name);
            Ok(())
        }));
    };

    let body = move || {
        let Some(kinds) = data.get() else {
            return error.get().map(|e| view! { <p class="error">{e}</p> }.into_any());
        };

        let usage: HashMap<String, i64> = kinds.usage.iter().cloned().collect();
        let default_names: HashSet<String> =
            kinds.defaults.iter().map(|d| d.name.clone()).collect();
        let hidden: HashSet<String> = kinds.hidden.iter().cloned().collect();
        // Custom: those given a kind, and any worn by hand without one (an
        // older category, or a retired default kept) — those can still be
        // given a kind.
        let mut custom: Vec<CategoryMeta> = kinds.custom.clone();
        for (name, _) in &kinds.usage {
            if !default_names.contains(name) && !custom.iter().any(|m| &m.name == name) {
                custom.push(CategoryMeta {
                    name: name.clone(),
                    kind: String::new(),
                    hint: String::new(),
                });
            }
        }
        custom.sort_by(|a, b| a.name.cmp(&b.name));
        let mut taken = default_names.clone();
        taken.extend(custom.iter().map(|m| m.name.clone()));

        let rows = custom
            .iter()
            .map(|m| {
                let meta = m.clone();
                let from = m.name.clone();
                let for_meta = m.name.clone();
                let for_delete = m.name.clone();
                view! {
                    <CustomRow
                        meta=meta
                        count=usage.get(&m.name).copied().unwrap_or(0)
                        kinds=kinds.kinds.clone()
                        taken=taken.clone()
                        on_rename=Callback::new(move |to: String| rename(from.clone(), to))
                        on_meta=Callback::new(move |(kind, hint): (String, String)| {
                            let name = for_meta.clone();
                            run(Box::pin(async move { set_category_meta(&name, &kind, &hint).await }))
                        })
                        on_delete=Callback::new(move |()| remove(for_delete.clone()))
                    />
                }
            })
            .collect::<Vec<_>>();

        let defaults = kinds
            .defaults
            .iter()
            .filter(|d| !hidden.contains(&d.name))
            .map(|d| {
                let n = usage.get(&d.name).copied().unwrap_or(0);
                let tip = if n > 0 {
                    format!("Hide “{}” and take it off {} — click again", d.name, talks(n))
                } else {
                    format!("Hide “{}” — click again", d.name)
                };
                let name = StoredValue::new(d.name.clone());
                let colour = label_color(&d.name);
                view! {
                    <div class="cat-mgr-row">
                        <i
                            class="tag-dot"
                            style=format!("background: {colour}")
                            aria-hidden="true"
                        ></i>
                        <span class="cat-mgr-name">{d.name.clone()}</span>
                        <span class="cat-mgr-kind">{d.kind.clone()}</span>
                        <span class="cat-mgr-hint">{d.hint.clone()}</span>
                        <span class="cat-mgr-count">{talks(n)}</span>
                        <ArmedButton
                            tip=tip
                            danger=true
                            on_fire=Callback::new(move |()| remove(name.get_value()))
                        >
                            <IconTrash />
                        </ArmedButton>
                    </div>
                }
            })
            .collect::<Vec<_>>();

        let hidden_names = kinds.hidden.clone();
        let kinds_for_new = kinds.kinds.clone();
        let taken_for_new = taken.clone();
        let hidden_for_new = hidden.clone();
        let empty = custom.is_empty();
        Some(
            view! {
                <div class="cat-mgr">
                    {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

                    <div class="section">
                        "Yours"
                        <Show when=move || !adding.get()>
                            <button
                                class="btn subtle cat-mgr-add-btn"
                                type="button"
                                on:click=move |_| adding.set(true)
                            >
                                <IconPlus />
                                "New category"
                            </button>
                        </Show>
                    </div>
                    {move || {
                        adding
                            .get()
                            .then(|| {
                                view! {
                                    <NewCategory
                                        kinds=kinds_for_new.clone()
                                        taken=taken_for_new.clone()
                                        hidden=hidden_for_new.clone()
                                        on_add=Callback::new(move |(name, kind, hint): (String, String, String)| {
                                            leptos::task::spawn_local(async move {
                                                match set_category_meta(&name, &kind, &hint).await {
                                                    Ok(()) => reload(),
                                                    Err(e) => {
                                                        let _ = error.try_set(Some(e));
                                                    }
                                                }
                                                let _ = adding.try_set(false);
                                            });
                                        })
                                        on_cancel=Callback::new(move |()| adding.set(false))
                                    />
                                }
                            })
                    }}
                    {move || {
                        (empty && !adding.get())
                            .then(|| {
                                view! {
                                    <p class="set-desc cat-mgr-empty">
                                        "None yet. Add one only when no default fits: the set stays small so a glance at the map means something."
                                    </p>
                                }
                            })
                    }}
                    <div class="cat-mgr-list">{rows}</div>

                    <div class="section">"Defaults"</div>
                    <div class="cat-mgr-list">{defaults}</div>
                    {(!hidden_names.is_empty())
                        .then(|| {
                            view! {
                                <div class="row cat-mgr-hidden">
                                    <span class="set-desc">
                                        {format!(
                                            "Hidden: {}. The model won't file anything under these.",
                                            hidden_names.join(", "),
                                        )}
                                    </span>
                                    <button
                                        class="btn"
                                        type="button"
                                        on:click=move |_| {
                                            run(Box::pin(async { reset_default_categories().await }))
                                        }
                                    >
                                        "Reset defaults"
                                    </button>
                                </div>
                            }
                        })}
                </div>
            }
            .into_any(),
        )
    };

    view! { {body} }
}

/// One category the person added: its name renames on leaving the box, its
/// kind saves on choosing, its line on leaving the box.
#[component]
fn CustomRow(
    meta: CategoryMeta,
    count: i64,
    kinds: Vec<(String, String)>,
    taken: HashSet<String>,
    on_rename: Callback<String>,
    on_meta: Callback<(String, String)>,
    on_delete: Callback<()>,
) -> impl IntoView {
    let name = RwSignal::new(meta.name.clone());
    let hint = RwSignal::new(meta.hint.clone());
    // What is on disk, so a box left unchanged saves nothing.
    let saved_name = StoredValue::new(meta.name.clone());
    let saved_hint = StoredValue::new(meta.hint.clone());
    // Reactive, not just remembered: the row survives its own reload — the key
    // is the name — so the dropdown has to move when the choice does.
    let kind = RwSignal::new(meta.kind.clone());
    let taken = StoredValue::new(taken);

    let clash = move || {
        let now = name.get();
        now != saved_name.get_value() && taken.with_value(|t| t.contains(&now))
    };
    let commit_name = move || {
        let to = single_word(&name.get_untracked());
        if to.is_empty() || to == saved_name.get_value() || clash() {
            name.set(saved_name.get_value());
            return;
        }
        on_rename.run(to);
    };
    let commit_hint = move || {
        // A line with no kind has nowhere to be kept: the store files it by
        // kind.
        let wanted = hint.get_untracked();
        let kind = kind.get_untracked();
        if wanted != saved_hint.get_value() && !kind.is_empty() {
            saved_hint.set_value(wanted.clone());
            on_meta.run((kind, wanted));
        }
    };
    let blur = move |e: ev::KeyboardEvent| {
        if e.key() == "Enter" {
            if let Some(target) = e.current_target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) {
                let _ = target.blur();
            }
        }
        if e.key() == "Escape" {
            name.set(saved_name.get_value());
        }
    };
    let blur_hint = move |e: ev::KeyboardEvent| {
        if e.key() == "Enter" {
            if let Some(target) = e.current_target().and_then(|t| t.dyn_into::<web_sys::HtmlElement>().ok()) {
                let _ = target.blur();
            }
        }
    };
    let tip = move || {
        if clash() {
            format!("“{}” is already a category", name.get())
        } else {
            "Rename on every talk wearing it".to_string()
        }
    };
    let kind_now = Signal::derive(move || kind.get());
    let hint_placeholder = move || {
        if kind.with(|k| k.is_empty()) { "Pick a kind first" } else { "Which talks go here" }
    };
    let hint_disabled = move || kind.with(|k| k.is_empty());
    let delete_tip = if count > 0 {
        format!("Delete “{}” and take it off {} — click again", meta.name, talks(count))
    } else {
        format!("Delete “{}” — click again", meta.name)
    };
    let options = Signal::stored(kind_options(&kinds));

    view! {
        <div class="cat-mgr-row">
            <DotPicker name=meta.name.clone() />
            <input
                class=move || if clash() { "field cat-mgr-name bad" } else { "field cat-mgr-name" }
                prop:value=move || name.get()
                aria-label="Name"
                data-tip=tip
                on:input=move |e| name.set(one_word(&event_target_value(&e)))
                on:blur=move |_| commit_name()
                on:keydown=blur
            />
            <Select
                class="cat-mgr-kind"
                value=kind_now
                label="Kind of talk"
                placeholder="Kind…"
                on_change=Callback::new(move |v: String| {
                    kind.set(v.clone());
                    on_meta.run((v, hint.get_untracked()));
                })
                options=options
            />
            <input
                class="field cat-mgr-hint"
                prop:value=move || hint.get()
                placeholder=hint_placeholder
                disabled=hint_disabled
                aria-label="Which talks go here"
                on:input=move |e| hint.set(event_target_value(&e))
                on:blur=move |_| commit_hint()
                on:keydown=blur_hint
            />
            <span class="cat-mgr-count">{talks(count)}</span>
            <ArmedButton tip=delete_tip danger=true on_fire=on_delete>
                <IconTrash />
            </ArmedButton>
        </div>
    }
}

/// The add row. A new category needs a kind — which the model is shown, never
/// the person elsewhere — and a line saying what it holds, so the app's own
/// guesses can choose it as well as a default. The model suggests both; the
/// person's own edits are never overwritten by a suggestion that lands late.
#[component]
fn NewCategory(
    kinds: Vec<(String, String)>,
    taken: HashSet<String>,
    hidden: HashSet<String>,
    on_add: Callback<(String, String, String)>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let value = RwSignal::new(String::new());
    let kind = RwSignal::new(String::new());
    let hint = RwSignal::new(String::new());
    // Held rather than owned by the closures: a `HashSet` is not `Copy`, and
    // every one of these closures must be callable more than once.
    let taken = StoredValue::new(taken);
    let hidden = StoredValue::new(hidden);
    // Whether the person has had the last word on each box.
    let kind_touched = RwSignal::new(false);
    let hint_touched = RwSignal::new(false);
    let advice = RwSignal::new(None::<CategorySuggestion>);
    let name_ref = NodeRef::<html::Input>::new();
    // Bumped for every name asked about, so a suggestion for a name that has
    // since been typed over is dropped rather than landing on the new one.
    let asked = StoredValue::new(0u32);

    Effect::new(move |_| {
        if let Some(input) = name_ref.get() {
            let _ = input.focus();
        }
    });

    Effect::new(move |_| {
        advice.set(None);
        let name = value.get();
        // Read, so touching either box asks again: a guess for the box still
        // untouched is worth having even after the other was edited.
        let (kind_done, hint_done) = (kind_touched.get(), hint_touched.get());
        if name.is_empty() {
            return;
        }
        let mine = asked.get_value() + 1;
        asked.set_value(mine);
        leptos::task::spawn_local(async move {
            // Long enough that a name typed a letter at a time is asked about
            // once, not once per letter.
            crate::local::sleep(600).await;
            if asked.try_get_value() != Some(mine) {
                return;
            }
            let Ok(suggestion) = suggest_category_meta(&name).await else { return };
            if asked.try_get_value() != Some(mine) {
                return;
            }
            if let Some(k) = suggestion.kind.clone() {
                if !kind_done {
                    let _ = kind.try_set(k);
                }
            }
            if let Some(h) = suggestion.hint.clone() {
                if !hint_done {
                    let _ = hint.try_set(h);
                }
            }
            let _ = advice.try_set(Some(suggestion));
        });
    });

    let clash = move || {
        let now = value.get();
        if !taken.with_value(|t| t.contains(&now)) {
            return None;
        }
        Some(if hidden.with_value(|h| h.contains(&now)) {
            format!("“{now}” is a hidden default — reset the defaults to bring it back.")
        } else {
            format!("“{now}” is already a category.")
        })
    };
    let note = move || {
        if let Some(clash) = clash() {
            return clash;
        }
        match advice.get() {
            Some(a) if a.topic => {
                "This looks like a subject. Talks about it may fit an existing category better."
                    .to_string()
            }
            Some(a) => a.close.map(|c| format!("Close to “{c}”.")).unwrap_or_default(),
            None => String::new(),
        }
    };
    let note_class = move || {
        let warn = clash().is_some()
            || advice.with(|a| a.as_ref().is_some_and(|a| a.topic || a.close.is_some()));
        if warn { "cat-mgr-note warn" } else { "cat-mgr-note" }
    };
    let ready = move || {
        !value.with(|v| v.is_empty()) && !kind.with(|k| k.is_empty()) && clash().is_none()
    };
    let add = move || {
        if ready() {
            on_add.run((
                single_word(&value.get_untracked()),
                kind.get_untracked(),
                hint.get_untracked(),
            ));
        }
    };
    let keys = move |e: ev::KeyboardEvent| {
        if e.key() == "Enter" {
            add();
        }
        if e.key() == "Escape" {
            e.stop_propagation();
            on_cancel.run(());
        }
    };
    let dot = move || {
        let now = value.get();
        if now.is_empty() {
            "background: var(--line)".to_string()
        } else {
            format!("background: {}", label_color(&now))
        }
    };
    let options = Signal::stored(kind_options(&kinds));

    view! {
        <div class="cat-mgr-new">
            <div class="cat-mgr-row">
                <i class="tag-dot" style=dot aria-hidden="true"></i>
                <input
                    node_ref=name_ref
                    class="field cat-mgr-name"
                    prop:value=move || value.get()
                    placeholder="one word"
                    aria-label="Name"
                    on:input=move |e| value.set(one_word(&event_target_value(&e)))
                    on:keydown=keys
                />
                <Select
                    class="cat-mgr-kind"
                    value=kind
                    label="Kind of talk"
                    placeholder="Kind…"
                    on_change=Callback::new(move |v: String| {
                        kind.set(v);
                        kind_touched.set(true);
                    })
                    options=options
                />
                <input
                    class="field cat-mgr-hint"
                    prop:value=move || hint.get()
                    placeholder="Which talks go here"
                    aria-label="Which talks go here"
                    on:input=move |e| {
                        hint.set(event_target_value(&e));
                        hint_touched.set(true);
                    }
                    on:keydown=keys
                />
            </div>
            <div class="cat-mgr-new-foot">
                <p class=note_class>{note}</p>
                <button class="btn" type="button" on:click=move |_| on_cancel.run(())>
                    "Cancel"
                </button>
                <button class="btn btn-send" type="button" on:click=move |_| add() disabled=move || !ready()>
                    "Add"
                </button>
            </div>
        </div>
    }
}

/// The row's dot: click to pick its colour from the label palette.
#[component]
fn DotPicker(#[prop(into)] name: String) -> impl IntoView {
    let open = RwSignal::new(false);
    // Colours are remembered by name, so a pick anywhere redraws this dot too.
    let bump = RwSignal::new(0u32);
    on_bus!(LABEL_COLORS_CHANGED, move |()| {
        let _ = bump.try_update(|b| *b += 1);
    });
    let label = StoredValue::new(name);
    let colour = move || {
        bump.get();
        label_color(&label.get_value())
    };

    let node = NodeRef::<html::Span>::new();
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let doc: web_sys::EventTarget = document().into();
        listen_dom(&doc, "mousedown", None, move |e| {
            let inside = node.try_get_untracked().flatten().is_some_and(|el| {
                let target = e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
                el.contains(target.as_ref())
            });
            if !inside {
                let _ = open.try_set(false);
            }
        });
    });

    view! {
        <span class="cat-dot-pick" node_ref=node>
            <button
                type="button"
                class="tag-dot cat-dot-btn"
                style=move || format!("background: {}", colour())
                aria-label="Colour"
                data-tip="Colour"
                on:click=move |_| open.update(|o| *o = !*o)
            ></button>
            <Show when=move || open.get()>
                <span class="cat-dot-menu">
                    <For each=move || LABEL_COLORS.to_vec() key=|c| *c let:swatch>
                        {
                            let mine = swatch.to_string();
                            let pick = mine.clone();
                            let on = move || colour() == mine;
                            view! {
                                <button
                                    type="button"
                                    class=move || {
                                        if on() { "cat-dot-swatch on" } else { "cat-dot-swatch" }
                                    }
                                    style=format!("background: {swatch}")
                                    aria-label=swatch
                                    on:click=move |_| {
                                        set_label_color(&label.get_value(), &pick);
                                        open.set(false);
                                    }
                                ></button>
                            }
                        }
                    </For>
                </span>
            </Show>
        </span>
    }
}
