//! "Conversations" in the chat's head: a menu with a find box and every
//! conversation of the folder, newest first. Picking one takes it back up. It
//! stands where the rail down the side of the chat and the "other
//! conversations" bar under the box were.
//!
//! The list is read each time the menu opens, so a menu that is shut costs
//! nothing and an open one is never stale by more than the time it has been
//! open.

use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::format::{auto_name, long_date};
use crate::local::{frame, listen_dom};
use crate::shared::chat::{list_sessions, SessionSummary};
use crate::shared::escape::use_escape_layer;
use crate::icons::IconPlus;
use crate::shared::i18n::{t, tv};

/// What a conversation is called here, as its head in the chat calls it.
fn title_of(s: &SessionSummary) -> String {
    if !s.title.is_empty() {
        return s.title.clone();
    }
    let auto = auto_name(&s.opening, 6);
    if auto.is_empty() {
        tv("notes_list_untitled", &[("n", &s.id)])
    } else {
        auto
    }
}

/// The ones not set aside that hold every word of `query` in their name or
/// their opening, newest first.
fn matching(all: &[SessionSummary], query: &str) -> Vec<SessionSummary> {
    let query = query.to_lowercase();
    let mut out: Vec<SessionSummary> = all
        .iter()
        .filter(|s| !s.archived)
        .filter(|s| {
            let text = format!("{} {}", s.title, s.opening).to_lowercase();
            query.split_whitespace().all(|word| text.contains(word))
        })
        .cloned()
        .collect();
    out.sort_by(|a, b| b.started_at.cmp(&a.started_at).then(b.id.cmp(&a.id)));
    out
}

/// The button and its menu. `current` is the filed conversation being had
/// again, if there is one.
#[component]
pub fn ChatHistory(
    #[prop(into)] folder: Signal<Option<i64>>,
    #[prop(into)] current: Signal<Option<i64>>,
    on_open: Callback<i64>,
    /// Start a conversation of its own: the one on screen is filed first.
    on_new: Callback<()>,
    #[prop(into)] busy: Signal<bool>,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let root = NodeRef::<html::Div>::new();
    view! {
        <div class="chat-hist" node_ref=root>
            <button
                type="button"
                class=move || if open.get() { "chat-hist-btn open" } else { "chat-hist-btn" }
                aria-haspopup="menu"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|o| *o = !*o)
            >
                {move || t("chat_history")}
                <span class="mode-caret" aria-hidden="true"></span>
            </button>
            <Show when=move || open.get()>
                <Menu
                    folder=folder
                    current=current
                    root=root
                    open=open
                    busy=busy
                    on_open=on_open
                    on_new=on_new
                />
            </Show>
        </div>
    }
}

/// The open menu, so its listeners and its place in the Escape stack last as
/// long as it is open.
#[component]
fn Menu(
    folder: Signal<Option<i64>>,
    current: Signal<Option<i64>>,
    root: NodeRef<html::Div>,
    open: RwSignal<bool>,
    busy: Signal<bool>,
    on_open: Callback<i64>,
    on_new: Callback<()>,
) -> impl IntoView {
    use_escape_layer(move || {
        let _ = open.try_set(false);
    });
    let doc: web_sys::EventTarget = document().into();
    listen_dom(&doc, "mousedown", None, move |e| {
        let inside = root.try_get_untracked().flatten().is_some_and(|r| {
            let target = e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
            r.contains(target.as_ref())
        });
        if !inside {
            let _ = open.try_set(false);
        }
    });

    let all = RwSignal::new(None::<Vec<SessionSummary>>);
    let query = RwSignal::new(String::new());
    let which = folder.get_untracked();
    leptos::task::spawn_local(async move {
        let list = list_sessions(which).await.unwrap_or_default();
        let _ = all.try_set(Some(list));
    });
    let find = NodeRef::<html::Input>::new();
    frame(move || {
        if let Some(el) = find.try_get_untracked().flatten() {
            let _ = el.focus();
        }
    });

    view! {
        <div class="chat-hist-menu">
            <div class="chat-hist-bar">
                <input
                    class="field chat-hist-find"
                    type="search"
                    node_ref=find
                    placeholder=move || t("chat_history_find")
                    aria-label=move || t("chat_history_find")
                    prop:value=move || query.get()
                    on:input=move |e| query.set(event_target_value(&e))
                />
                <button
                    type="button"
                    class="icon-btn chat-hist-new"
                    data-tip=move || t("chat_new")
                    aria-label=move || t("chat_new")
                    disabled=move || busy.get()
                    on:click=move |_| {
                        open.set(false);
                        on_new.run(());
                    }
                >
                    <IconPlus />
                </button>
            </div>
            <div class="chat-hist-list" role="menu">
                {move || {
                    let Some(rows) = all.with(|a| {
                        a.as_ref().map(|a| query.with(|q| matching(a, q)))
                    }) else {
                        return ().into_any();
                    };
                    if rows.is_empty() {
                        let nothing = if query.with(|q| q.trim().is_empty()) {
                            t("chat_history_empty")
                        } else {
                            t("chat_history_none")
                        };
                        return view! { <p class="chat-hist-none">{nothing}</p> }.into_any();
                    }
                    rows.into_iter()
                        .map(|s| {
                            let id = s.id;
                            let here = current.get() == Some(id);
                            let title = title_of(&s);
                            let when = if s.started_at.is_empty() {
                                String::new()
                            } else {
                                long_date(&s.started_at)
                            };
                            view! {
                                <button
                                    type="button"
                                    class=if here { "chat-hist-row open" } else { "chat-hist-row" }
                                    role="menuitem"
                                    aria-current=here.then_some("true")
                                    disabled=move || busy.get() && !here
                                    on:click=move |_| {
                                        open.set(false);
                                        // Opening the one already open would
                                        // close it, as it does in the rail.
                                        if !here {
                                            on_open.run(id);
                                        }
                                    }
                                >
                                    <span class="chat-hist-title">{title}</span>
                                    <span class="chat-hist-meta">
                                        {when} " · " {tv("rail_turns", &[("n", &s.turn_count)])}
                                    </span>
                                </button>
                            }
                        })
                        .collect_view()
                        .into_any()
                }}
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(id: i64, title: &str, day: &str) -> SessionSummary {
        SessionSummary { id, title: title.into(), started_at: day.into(), ..Default::default() }
    }

    #[test]
    fn every_word_has_to_be_there_and_the_newest_leads() {
        let mut aside = talk(3, "rest days", "2026-11-03");
        aside.archived = true;
        let mut other = talk(2, "", "2026-11-02");
        other.opening = "Days off: do they count as rest?".into();
        let all = [talk(1, "Rest days", "2026-11-01"), other, aside, talk(4, "Taxes", "2026-11-04")];
        let ids = |q: &str| matching(&all, q).iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(ids(""), vec![4, 2, 1], "the one set aside is not listed");
        assert_eq!(ids("days REST"), vec![2, 1]);
        assert!(ids("rest taxes").is_empty());
    }
}
