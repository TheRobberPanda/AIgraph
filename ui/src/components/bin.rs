//! The trash bin and the archive: what was deleted, and what was set aside.
//! Was `Trash.tsx` and `Archive.tsx`.

use std::collections::HashSet;

use leptos::prelude::*;

use crate::components::kit::{ArmedButton, Confirm, ConfirmThrice, Sheet};
use crate::components::lists::{BinRow, BinSection};
use crate::format::long_date;
use crate::icons::{IconRewind, IconTrash};
use crate::shared::chat::{delete_session, set_session_archived, SessionSummary};
use crate::shared::compose::{delete_make_output, list_make_outputs, set_make_output_archived};
use crate::shared::ideas::{archived_ideas, archived_sessions, delete_idea, on_ideas_changed};
use crate::shared::small::{
    archived_definitions, empty_trash, list_trash, purge_trashed, remove_definition,
    restore_trashed, set_definition_archived, TrashedItem,
};

/// A sheet over the app, or — in a side panel — nothing around it at all.
#[component]
fn Wrap(inline: bool, on_close: Callback<()>, children: ChildrenFn) -> impl IntoView {
    if inline {
        children().into_any()
    } else {
        view! { <Sheet on_close=on_close>{children()}</Sheet> }.into_any()
    }
}

/// The filter box and the row of category tabs both bins share.
#[component]
fn Filters(
    query: RwSignal<String>,
    category: RwSignal<String>,
    /// The category actually shown: "all" when the chosen one is empty.
    #[prop(into)]
    current: Signal<String>,
    #[prop(into)] total: Signal<usize>,
    /// (kind, heading, how many), for sections with anything in them.
    #[prop(into)]
    tabs: Signal<Vec<(&'static str, &'static str, usize)>>,
    #[prop(into)] show_filter: Signal<bool>,
) -> impl IntoView {
    view! {
        <Show when=move || show_filter.get()>
            <input
                class="field defs-search"
                type="search"
                placeholder="Filter"
                prop:value=move || query.get()
                on:input=move |e| query.set(event_target_value(&e))
            />
        </Show>
        <Show when=move || tabs.with(|t| t.len() > 1)>
            <div class="row source-tabs bin-tabs" role="tablist">
                <button
                    class=move || if current.get() == "all" { "btn on" } else { "btn" }
                    role="tab"
                    aria-selected=move || (current.get() == "all").to_string()
                    on:click=move |_| category.set("all".into())
                >
                    "All "
                    <span class="muted">{total}</span>
                </button>
                <For each=move || tabs.get() key=|t| *t let:tab>
                    {
                        let (kind, heading, n) = tab;
                        view! {
                            <button
                                class=move || if current.get() == kind { "btn on" } else { "btn" }
                                role="tab"
                                aria-selected=move || (current.get() == kind).to_string()
                                on:click=move |_| category.set(kind.into())
                            >
                                {heading}
                                " "
                                <span class="muted">{n}</span>
                            </button>
                        }
                    }
                </For>
            </div>
        </Show>
    }
}

fn items(n: usize) -> String {
    format!("{n} {}", if n == 1 { "item" } else { "items" })
}

/// The bin's sections, in the order they are shown: (kind, heading, one).
///
/// Notes have a section of their own. A conversation takes its note into the
/// bin with it and the backend brings both back; a note with no conversation
/// behind it is binned by itself.
const TRASH_KINDS: [(&str, &str, &str); 6] = [
    ("session", "Conversations", "conversation"),
    ("note", "Notes", "note"),
    ("idea", "Ideas", "idea"),
    ("make_output", "Outputs", "output"),
    ("definition", "Terms", "term"),
    ("message", "Messages", "message"),
];

fn one_of(kind: &str) -> &'static str {
    TRASH_KINDS.iter().find(|k| k.0 == kind).map_or("item", |k| k.2)
}

/// The bin.
///
/// Every delete lands here instead of gone: conversations with their turns
/// and their ideas, notes with their pages, ideas with their quotes, outputs
/// with their text. A restore puts the whole thing back where it was. This is
/// the only place anything can be destroyed for good, and it asks three times
/// before it does — for one thing, for a selection, or for the whole bin.
#[component]
pub fn Trash(
    on_close: Callback<()>,
    on_changed: Callback<()>,
    /// Shown in a side panel rather than over the app.
    #[prop(optional)]
    inline: bool,
) -> impl IntoView {
    let all = RwSignal::new(None::<Vec<TrashedItem>>);
    let error = RwSignal::new(None::<String>);
    let picked = RwSignal::new(HashSet::<i64>::new());
    // What is about to be destroyed, once the three questions are answered.
    // No ids means the whole bin.
    let purging = RwSignal::new(None::<(Option<Vec<i64>>, String)>);
    let category = RwSignal::new("all".to_string());
    let query = RwSignal::new(String::new());

    let refresh = move || {
        leptos::task::spawn_local(async move {
            match list_trash().await {
                Ok(rows) => {
                    // A selection only ever holds what is still in the bin.
                    let here: HashSet<i64> = rows.iter().map(|r| r.id).collect();
                    let _ = picked.try_update(|p| p.retain(|id| here.contains(id)));
                    let _ = all.try_set(Some(rows));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    refresh();
    on_ideas_changed(refresh);

    let q = Memo::new(move |_| query.with(|q| q.trim().to_lowercase()));
    let matched = Memo::new(move |_| {
        let q = q.get();
        all.with(|a| {
            a.iter()
                .flatten()
                .filter(|i| q.is_empty() || format!("{}\n{}", i.label, i.detail).to_lowercase().contains(&q))
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let of_kind = move |kind: &str| {
        matched.with(|m| m.iter().filter(|i| i.kind == kind).cloned().collect::<Vec<_>>())
    };
    let tabs = Memo::new(move |_| {
        TRASH_KINDS
            .iter()
            .map(|(kind, heading, _)| (*kind, *heading, of_kind(kind).len()))
            .filter(|(_, _, n)| *n > 0)
            .collect::<Vec<_>>()
    });
    // A category that has just been emptied falls back to showing everything.
    let current = Memo::new(move |_| {
        let c = category.get();
        if tabs.with(|t| t.iter().any(|(k, ..)| *k == c)) { c } else { "all".to_string() }
    });
    let shown_tabs = Memo::new(move |_| {
        let c = current.get();
        tabs.with(|t| t.iter().filter(|(k, ..)| c == "all" || *k == c).copied().collect::<Vec<_>>())
    });

    let toggle = move |ids: Vec<i64>, on: bool| {
        let _ = picked.try_update(|p| {
            for id in ids {
                if on {
                    p.insert(id);
                } else {
                    p.remove(&id);
                }
            }
        });
    };

    let restore = move |ids: Vec<i64>| {
        leptos::task::spawn_local(async move {
            for id in ids {
                // A deleted message has no conversation to go back into, so
                // it is kept to be read here and nothing else.
                let message = all
                    .try_with_untracked(|a| a.iter().flatten().any(|i| i.id == id && i.kind == "message"))
                    .unwrap_or(false);
                if message {
                    continue;
                }
                if let Err(e) = restore_trashed(id).await {
                    let _ = error.try_set(Some(e));
                    break;
                }
            }
            refresh();
            on_changed.run(());
        });
    };

    let purge = move |ids: Option<Vec<i64>>| {
        leptos::task::spawn_local(async move {
            let done = match ids {
                None => empty_trash().await,
                Some(ids) => {
                    let mut done = Ok(());
                    for id in ids {
                        done = purge_trashed(id).await;
                        if done.is_err() {
                            break;
                        }
                    }
                    done
                }
            };
            if let Err(e) = done {
                let _ = error.try_set(Some(e));
            }
            refresh();
        });
    };

    let picked_keys = Memo::new(move |_| picked.with(|p| p.iter().map(i64::to_string).collect::<HashSet<_>>()));
    let count = move || all.with(|a| a.as_ref().map_or(0, Vec::len));

    view! {
        <Wrap inline=inline on_close=on_close>
            <div class="pane-inner">
                <header class="head">
                    {(!inline)
                        .then(|| view! { <button class="btn" on:click=move |_| on_close.run(())>"Back"</button> })}
                    <h1>"Trash bin"</h1>
                    <span class="muted">
                        {move || if all.with(Option::is_none) { "Loading…".to_string() } else { items(count()) }}
                    </span>
                    <Show when=move || { count() > 0 }>
                        {move || {
                            let c = current.get();
                            if c != "all" {
                                let (one, heading) = TRASH_KINDS
                                    .iter()
                                    .find(|k| k.0 == c)
                                    .map_or(("item", "Items"), |k| (k.2, k.1));
                                view! {
                                    <button
                                        class="btn quiet-danger head-end"
                                        on:click=move |_| {
                                            let rows = of_kind(&c);
                                            purging.set(Some((
                                                Some(rows.iter().map(|r| r.id).collect()),
                                                format!("every {one} in the trash ({})", rows.len()),
                                            )));
                                        }
                                    >
                                        <IconTrash />
                                        "Empty "
                                        {heading.to_lowercase()}
                                    </button>
                                }
                                    .into_any()
                            } else {
                                view! {
                                    <button
                                        class="btn quiet-danger head-end"
                                        disabled=move || matched.with(Vec::is_empty)
                                        on:click=move |_| {
                                            let m = matched.get_untracked();
                                            purging.set(Some(if q.get_untracked().is_empty() {
                                                (None, format!("everything in the trash ({})", items(count())))
                                            } else {
                                                (
                                                    Some(m.iter().map(|i| i.id).collect()),
                                                    format!(
                                                        "everything matching “{}” ({})",
                                                        query.get_untracked().trim(),
                                                        items(m.len()),
                                                    ),
                                                )
                                            }));
                                        }
                                    >
                                        <IconTrash />
                                        {move || {
                                            if q.get().is_empty() { "Empty the trash" } else { "Delete matches for good" }
                                        }}
                                    </button>
                                }
                                    .into_any()
                            }
                        }}
                    </Show>
                </header>

                {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

                <Filters
                    query=query
                    category=category
                    current=current
                    total=Signal::derive(move || matched.with(Vec::len))
                    tabs=tabs
                    show_filter=Signal::derive(move || count() > 0)
                />

                <Show when=move || picked.with(|p| !p.is_empty())>
                    <div class="row bin-bar">
                        <span class="bin-count">{move || picked.with(HashSet::len)} " selected"</span>
                        <button
                            class="btn"
                            on:click=move |_| restore(picked.get_untracked().into_iter().collect())
                        >
                            <IconRewind />
                            "Restore"
                        </button>
                        <button
                            class="btn quiet-danger"
                            on:click=move |_| {
                                let ids: Vec<i64> = picked.get_untracked().into_iter().collect();
                                let what = items(ids.len());
                                purging.set(Some((Some(ids), what)));
                            }
                        >
                            <IconTrash />
                            "Delete for good"
                        </button>
                        <button class="btn" on:click=move |_| picked.set(HashSet::new())>
                            "Clear"
                        </button>
                    </div>
                </Show>

                {move || {
                    if all.with(Option::is_none) {
                        view! { <p class="empty">"Loading…"</p> }.into_any()
                    } else if count() == 0 {
                        view! {
                            <p class="empty">
                                "Nothing here. Deleted conversations, notes, ideas, outputs, terms and messages wait in this bin rather than vanishing — restore them, or delete them for good from here."
                            </p>
                        }
                            .into_any()
                    } else if !q.get().is_empty() && matched.with(Vec::is_empty) {
                        view! { <p class="empty">"Nothing in the trash matches “" {query.get()} "”."</p> }
                            .into_any()
                    } else {
                        view! {
                            <For each=move || shown_tabs.get() key=|t| t.0 let:tab>
                                {
                                    let kind = tab.0;
                                    let rows = Signal::derive(move || {
                                        of_kind(kind)
                                            .into_iter()
                                            .map(|item| BinRow {
                                                key: item.id.to_string(),
                                                title: if item.label.is_empty() {
                                                    format!("Untitled {}", one_of(kind))
                                                } else {
                                                    item.label
                                                },
                                                sub: None,
                                                meta: format!(
                                                    "{}deleted {}",
                                                    if item.detail.is_empty() {
                                                        String::new()
                                                    } else {
                                                        format!("{} · ", item.detail)
                                                    },
                                                    if item.deleted_at.is_empty() {
                                                        String::new()
                                                    } else {
                                                        long_date(&item.deleted_at)
                                                    },
                                                ),
                                            })
                                            .collect::<Vec<_>>()
                                    });
                                    view! {
                                        <BinSection
                                            heading=tab.1
                                            rows=rows
                                            picked=picked_keys
                                            on_toggle=Callback::new(move |(keys, on): (Vec<String>, bool)| {
                                                toggle(keys.iter().filter_map(|k| k.parse().ok()).collect(), on)
                                            })
                                            actions=move |r: BinRow| {
                                                let id: i64 = r.key.parse().unwrap_or(0);
                                                let label = all
                                                    .try_with_untracked(|a| {
                                                        a.iter().flatten().find(|i| i.id == id).map(|i| i.label.clone())
                                                    })
                                                    .flatten()
                                                    .filter(|l| !l.is_empty())
                                                    .unwrap_or_else(|| id.to_string());
                                                view! {
                                                    {(kind != "message")
                                                        .then(|| {
                                                            view! {
                                                                <button
                                                                    class="icon-btn"
                                                                    data-tip=if kind == "note" {
                                                                        "Put it back in the notes"
                                                                    } else {
                                                                        "Put it back where it was"
                                                                    }
                                                                    on:click=move |_| restore(vec![id])
                                                                >
                                                                    <IconRewind />
                                                                </button>
                                                            }
                                                        })}
                                                    <button
                                                        class="icon-btn"
                                                        data-tip="Delete for good"
                                                        on:click=move |_| {
                                                            purging.set(Some((
                                                                Some(vec![id]),
                                                                format!("the {} “{label}”", one_of(kind)),
                                                            )));
                                                        }
                                                    >
                                                        <IconTrash />
                                                    </button>
                                                }
                                            }
                                        />
                                    }
                                }
                            </For>
                        }
                            .into_any()
                    }
                }}

                {move || {
                    purging.get().map(|(ids, what)| {
                        let ids = StoredValue::new(ids);
                        view! {
                            <ConfirmThrice
                                what=what
                                on_cancel=Callback::new(move |()| purging.set(None))
                                on_confirm=Callback::new(move |()| {
                                    let ids = ids.get_value();
                                    purging.set(None);
                                    if let Some(ids) = &ids {
                                        toggle(ids.clone(), false);
                                    }
                                    purge(ids);
                                })
                            />
                        }
                    })
                }}
            </div>
        </Wrap>
    }
}

/// One thing set aside.
///
/// Notes are not among them. A conversation set aside is listed here, and its
/// note is set aside with it; a note the writer made and set aside is listed
/// in the Notes list's own Archived view, which is where it is put back from.
/// Listing the pair here as well would show one thing twice.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    key: String,
    /// "session" | "idea" | "output" | "definition".
    kind: &'static str,
    id: i64,
    title: String,
    sub: String,
    meta: String,
}

/// The archive's sections: (kind, heading, what putting it back does — ideas
/// cannot be put back).
const ARCHIVE_KINDS: [(&str, &str, Option<&str>); 4] = [
    ("session", "Conversations", Some("Put it back with the other conversations")),
    ("idea", "Ideas", None),
    ("output", "Outputs", Some("Put it back with the other outputs")),
    ("definition", "Terms", Some("Put it back in the definitions")),
];

/// A conversation's name when it has no title yet: its first spoken line.
fn title_of(s: &SessionSummary) -> String {
    if !s.title.trim().is_empty() {
        return s.title.clone();
    }
    let first: String =
        s.opening.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(90).collect();
    if first.is_empty() { format!("Conversation {}", s.id) } else { first }
}

/// What was set aside — out of the way, not gone.
///
/// Conversations put aside before they were read, ideas a re-read left with
/// no conversation to stand on, and outputs archived from Make. From here
/// any of it goes back, or on to the trash bin; nothing here is destroyed.
#[component]
pub fn Archive(
    on_close: Callback<()>,
    on_changed: Callback<()>,
    /// Shown in a side panel rather than over the app.
    #[prop(optional)]
    inline: bool,
) -> impl IntoView {
    // Each kind's rows, `None` until its list is in.
    let sessions = RwSignal::new(None::<Vec<Row>>);
    let ideas = RwSignal::new(None::<Vec<Row>>);
    let outputs = RwSignal::new(None::<Vec<Row>>);
    let definitions = RwSignal::new(None::<Vec<Row>>);
    let error = RwSignal::new(None::<String>);
    let picked = RwSignal::new(HashSet::<String>::new());
    let binning = RwSignal::new(None::<Vec<Row>>);
    let category = RwSignal::new("all".to_string());
    let query = RwSignal::new(String::new());

    let date = |iso: &str| if iso.is_empty() { String::new() } else { long_date(iso) };
    let refresh = move || {
        leptos::task::spawn_local(async move {
            match archived_sessions().await {
                Ok(list) => {
                    let _ = sessions.try_set(Some(
                    list.iter()
                        .map(|s| {
                            let title = title_of(s);
                            let opening = s.opening.trim();
                            Row {
                                key: format!("session-{}", s.id),
                                kind: "session",
                                id: s.id,
                                sub: if title != opening { opening.to_string() } else { String::new() },
                                title,
                                meta: format!("{} · {} turns", date(&s.started_at), s.turn_count),
                            }
                        })
                        .collect(),
                ));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
        leptos::task::spawn_local(async move {
            match archived_ideas().await {
                Ok(list) => {
                    let _ = ideas.try_set(Some(
                    list.into_iter()
                        .map(|i| Row {
                            key: format!("idea-{}", i.id),
                            kind: "idea",
                            id: i.id,
                            sub: if i.title != i.claim.trim() { i.claim.trim().to_string() } else { String::new() },
                            title: i.title,
                            meta: if i.tag.is_empty() { "idea".to_string() } else { i.tag },
                        })
                        .collect(),
                ));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
        leptos::task::spawn_local(async move {
            match archived_definitions().await {
                Ok(list) => {
                    let _ = definitions.try_set(Some(
                    list.into_iter()
                        .map(|d| {
                            // A coined term has no conversation behind it.
                            let coined = d.is_coined();
                            Row {
                                key: format!("definition-{}", d.id),
                                kind: "definition",
                                id: d.id,
                                title: d.term,
                                sub: d.definition,
                                meta: if coined {
                                    "From your notes".to_string()
                                } else if d.session_title.is_empty() {
                                    format!("Conversation {}", d.session_id)
                                } else {
                                    d.session_title
                                },
                            }
                        })
                        .collect(),
                ));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
        leptos::task::spawn_local(async move {
            match list_make_outputs(None).await {
                Ok(list) => {
                    let _ = outputs.try_set(Some(
                    list.into_iter()
                        .filter(|o| o.archived)
                        .map(|o| Row {
                            key: format!("output-{}", o.id),
                            kind: "output",
                            id: o.id,
                            title: if o.title.is_empty() { format!("Output {}", o.id) } else { o.title },
                            sub: o.summary,
                            meta: date(&o.created_at),
                        })
                        .collect(),
                ));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    refresh();
    on_ideas_changed(refresh);

    let rows = Memo::new(move |_| {
        [sessions, ideas, outputs, definitions]
            .iter()
            .flat_map(|s| s.get().unwrap_or_default())
            .collect::<Vec<Row>>()
    });
    let loading = move || {
        [sessions, ideas, outputs, definitions].iter().any(|s| s.with(Option::is_none))
    };
    let q = Memo::new(move |_| query.with(|q| q.trim().to_lowercase()));
    let matched = Memo::new(move |_| {
        let q = q.get();
        rows.with(|r| {
            r.iter()
                .filter(|r| {
                    q.is_empty() || format!("{}\n{}\n{}", r.title, r.sub, r.meta).to_lowercase().contains(&q)
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let of_kind = move |kind: &str| {
        matched.with(|m| m.iter().filter(|r| r.kind == kind).cloned().collect::<Vec<_>>())
    };
    let tabs = Memo::new(move |_| {
        ARCHIVE_KINDS
            .iter()
            .map(|(kind, heading, _)| (*kind, *heading, of_kind(kind).len()))
            .filter(|(_, _, n)| *n > 0)
            .collect::<Vec<_>>()
    });
    // A category that has just been emptied falls back to showing everything.
    let current = Memo::new(move |_| {
        let c = category.get();
        if tabs.with(|t| t.iter().any(|(k, ..)| *k == c)) { c } else { "all".to_string() }
    });
    let shown_tabs = Memo::new(move |_| {
        let c = current.get();
        tabs.with(|t| t.iter().filter(|(k, ..)| c == "all" || *k == c).copied().collect::<Vec<_>>())
    });
    let shown_rows = move || {
        shown_tabs.with(|t| t.iter().flat_map(|(kind, ..)| of_kind(kind)).collect::<Vec<Row>>())
    };

    let toggle = move |keys: Vec<String>, on: bool| {
        let _ = picked.try_update(|p| {
            for k in keys {
                if on {
                    p.insert(k);
                } else {
                    p.remove(&k);
                }
            }
        });
    };

    let run = move |list: Vec<Row>, restore: bool| {
        leptos::task::spawn_local(async move {
            for r in &list {
                let done = match (restore, r.kind) {
                    (true, "session") => set_session_archived(r.id, false).await,
                    (true, "output") => set_make_output_archived(r.id, false).await,
                    (true, "definition") => set_definition_archived(r.id, false).await,
                    (true, _) => Ok(()),
                    (false, "session") => delete_session(r.id).await,
                    (false, "idea") => delete_idea(r.id).await,
                    (false, "definition") => remove_definition(r.id).await,
                    (false, _) => delete_make_output(r.id).await,
                };
                if let Err(e) = done {
                    let _ = error.try_set(Some(e));
                    break;
                }
            }
            toggle(list.into_iter().map(|r| r.key).collect(), false);
            refresh();
            on_changed.run(());
        });
    };

    let selected = move || {
        rows.with(|r| picked.with(|p| r.iter().filter(|r| p.contains(&r.key)).cloned().collect::<Vec<Row>>()))
    };
    let restorable = move || selected().into_iter().filter(|r| r.kind != "idea").collect::<Vec<Row>>();

    view! {
        <Wrap inline=inline on_close=on_close>
            <div class="pane-inner">
                <header class="head">
                    {(!inline)
                        .then(|| view! { <button class="btn" on:click=move |_| on_close.run(())>"Back"</button> })}
                    <h1>"Archived"</h1>
                    <span class="muted">
                        {move || {
                            if loading() {
                                "Loading…".to_string()
                            } else {
                                format!("{} set aside", rows.with(Vec::len))
                            }
                        }}
                    </span>
                    <Show when=move || !shown_rows().is_empty()>
                        <button class="btn quiet-danger head-end" on:click=move |_| binning.set(Some(shown_rows()))>
                            <IconTrash />
                            {move || {
                                let c = current.get();
                                match ARCHIVE_KINDS.iter().find(|k| k.0 == c) {
                                    Some(k) => format!("Move all {} to the trash bin", k.1.to_lowercase()),
                                    None => "Move all to the trash bin".to_string(),
                                }
                            }}
                        </button>
                    </Show>
                </header>

                {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

                <Filters
                    query=query
                    category=category
                    current=current
                    total=Signal::derive(move || matched.with(Vec::len))
                    tabs=tabs
                    show_filter=Signal::derive(move || rows.with(|r| !r.is_empty()))
                />

                <Show when=move || !selected().is_empty()>
                    <div class="row bin-bar">
                        <span class="bin-count">{move || selected().len()} " selected"</span>
                        <Show when=move || !restorable().is_empty()>
                            <button class="btn" on:click=move |_| run(restorable(), true)>
                                <IconRewind />
                                "Put back"
                            </button>
                        </Show>
                        <button class="btn quiet-danger" on:click=move |_| binning.set(Some(selected()))>
                            <IconTrash />
                            "Move to the trash bin"
                        </button>
                        <button class="btn" on:click=move |_| picked.set(HashSet::new())>
                            "Clear"
                        </button>
                    </div>
                </Show>

                {move || {
                    if !loading() && rows.with(Vec::is_empty) {
                        view! {
                            <p class="empty">
                                "Nothing set aside. Conversations you archive before they are read, ideas a re-read leaves without a conversation, outputs you archive in Make, and terms you archive wait here."
                            </p>
                        }
                            .into_any()
                    } else if !q.get().is_empty() && matched.with(Vec::is_empty) {
                        view! { <p class="empty">"Nothing set aside matches “" {query.get()} "”."</p> }
                            .into_any()
                    } else {
                        view! {
                            <For each=move || shown_tabs.get() key=|t| t.0 let:tab>
                                {
                                    let kind = tab.0;
                                    let back = ARCHIVE_KINDS.iter().find(|k| k.0 == kind).and_then(|k| k.2);
                                    let bin_rows = Signal::derive(move || {
                                        of_kind(kind)
                                            .into_iter()
                                            .map(|r| BinRow {
                                                key: r.key,
                                                title: r.title,
                                                sub: (!r.sub.is_empty()).then_some(r.sub),
                                                meta: r.meta,
                                            })
                                            .collect::<Vec<_>>()
                                    });
                                    let find = move |key: &str| {
                                        rows.try_with_untracked(|r| r.iter().find(|r| r.key == key).cloned()).flatten()
                                    };
                                    view! {
                                        <BinSection
                                            heading=tab.1
                                            rows=bin_rows
                                            picked=picked
                                            on_toggle=Callback::new(move |(keys, on)| toggle(keys, on))
                                            actions=move |b: BinRow| {
                                                let key = StoredValue::new(b.key);
                                                let act = move |restore: bool| {
                                                    if let Some(r) = find(&key.get_value()) {
                                                        run(vec![r], restore);
                                                    }
                                                };
                                                view! {
                                                    {back
                                                        .map(|tip| {
                                                            view! {
                                                                <button
                                                                    class="icon-btn"
                                                                    data-tip=tip
                                                                    on:click=move |_| act(true)
                                                                >
                                                                    <IconRewind />
                                                                </button>
                                                            }
                                                        })}
                                                    <ArmedButton
                                                        tip="Move to the trash bin"
                                                        danger=true
                                                        on_fire=Callback::new(move |()| act(false))
                                                    >
                                                        <IconTrash />
                                                    </ArmedButton>
                                                }
                                            }
                                        />
                                    }
                                }
                            </For>
                        }
                            .into_any()
                    }
                }}

                {move || {
                    binning.get().map(|list| {
                        let n = list.len();
                        let list = StoredValue::new(list);
                        view! {
                            <Confirm
                                title=format!(
                                    "Move {n} {} to the trash bin? You can restore them from there.",
                                    if n == 1 { "item" } else { "items" },
                                )
                                on_cancel=Callback::new(move |()| binning.set(None))
                                on_confirm=Callback::new(move |()| {
                                    binning.set(None);
                                    run(list.get_value(), false);
                                })
                            />
                        }
                    })
                }}
            </div>
        </Wrap>
    }
}
