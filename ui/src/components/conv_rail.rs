//! The conversations had about a note, drawn twice: a few lines under a note's
//! title in the Notes list (`RailConversations`), and a small rail down the edge
//! of the chat (`ConvMiniRail`).
//!
//! New with the "Make note" button, so there is no React file behind it. What
//! counts as "about a note", and which conversations each place picks, is
//! `shared::note_convs`; this file only draws and keeps the list current.
//!
//! The chat's rail is one per chat: it lists the conversations about the notes
//! this chat is attached to, or, once a filed conversation is picked back up,
//! about the notes that conversation was about. A chat with neither shows none.

use leptos::prelude::*;

use crate::on_bus;
use crate::shared::chat::{Archived, SESSIONS_CHANGED, SESSION_ARCHIVED};
use crate::shared::i18n::{t, tv};
use crate::shared::note_convs::{
    by_note, for_chat, note_conversations, NoteConversation, IN_LIST,
};
use crate::shared::notes::{chat_notes, CHAT_NOTES_CHANGED, NOTES_CHANGED};
use crate::tauri::listen_scoped;

/// Every conversation had about a note, read now and again whenever one is
/// filed, a note changes or a conversation is deleted or set aside. Call it
/// from a component: its listeners go when the component does.
pub fn use_conversations() -> RwSignal<Vec<NoteConversation>> {
    let rows = RwSignal::new(Vec::<NoteConversation>::new());
    let refresh = move || {
        leptos::task::spawn_local(async move {
            if let Ok(list) = note_conversations().await {
                // Only a list that really moved is set: a redraw for nothing
                // would drop a row that is being renamed.
                if rows.try_with_untracked(|r| *r != list) == Some(true) {
                    let _ = rows.try_set(list);
                }
            }
        });
    };
    refresh();
    listen_scoped::<Archived>(SESSION_ARCHIVED, move |_| refresh());
    listen_scoped::<serde_json::Value>(NOTES_CHANGED, move |_| refresh());
    on_bus!(SESSIONS_CHANGED, move |()| refresh());
    rows
}

/// The conversations of each note, longest first, kept current.
pub fn use_conversations_by_note() -> Memo<std::collections::HashMap<i64, Vec<NoteConversation>>> {
    let all = use_conversations();
    Memo::new(move |_| all.with(|a| by_note(a)))
}

/// Under a note's title: the first few conversations had about it, longest
/// first, each one a button that picks it back up in the chat.
#[component]
pub fn RailConversations(
    /// This note's conversations, longest first.
    rows: Vec<NoteConversation>,
    on_open: Callback<i64>,
    #[prop(into)] busy: Signal<bool>,
) -> impl IntoView {
    let more = rows.len().saturating_sub(IN_LIST);
    let shown = rows.into_iter().take(IN_LIST).collect::<Vec<_>>();
    view! {
        <ul class="rail-convs">
            {shown
                .into_iter()
                .map(|c| {
                    let id = c.session_id;
                    let tip = format!("{} — {}", c.title, t("rail_continue_tip"));
                    view! {
                        <li>
                            <button
                                type="button"
                                class="rail-conv"
                                data-tip=tip
                                disabled=move || busy.get()
                                on:click=move |ev| {
                                    // The row under it opens the note.
                                    ev.stop_propagation();
                                    on_open.run(id);
                                }
                            >
                                <span class="rail-conv-title">{c.title.clone()}</span>
                                <span class="rail-conv-n">{tv("rail_turns", &[("n", &c.turns)])}</span>
                            </button>
                        </li>
                    }
                })
                .collect_view()}
            {(more > 0)
                .then(|| view! {
                    <li class="rail-conv-more">{tv("rail_conv_more", &[("n", &more)])}</li>
                })}
        </ul>
    }
}

/// Down the edge of the chat: one chip per conversation had about the notes
/// this chat is about, longest first, each showing how many turns it holds.
/// A fresh conversation shows as the lit dot at the top; one picked back up is
/// lit in its place. Clicking another picks it up.
#[component]
pub fn ConvMiniRail(
    /// The filed conversation being had again, if there is one.
    #[prop(into)]
    current: Signal<Option<i64>>,
    /// Moves when a conversation is filed, so the attached notes are read again.
    #[prop(into)]
    reset: Signal<usize>,
    on_open: Callback<i64>,
    #[prop(into)] busy: Signal<bool>,
) -> impl IntoView {
    let all = use_conversations();
    let attached = RwSignal::new(Vec::<i64>::new());
    let refresh = move || {
        leptos::task::spawn_local(async move {
            if let Ok(list) = chat_notes().await {
                let _ = attached.try_set(list.into_iter().map(|n| n.id).collect());
            }
        });
    };
    Effect::new(move |_| {
        reset.track();
        refresh();
    });
    on_bus!(CHAT_NOTES_CHANGED, move |()| refresh());

    let list = Memo::new(move |_| {
        all.with(|a| attached.with(|n| for_chat(a, n, current.get())))
    });

    view! {
        {move || {
            let items = list.get();
            if items.is_empty() {
                return ().into_any();
            }
            let now = current.get();
            view! {
                <nav class="conv-mini" aria-label=t("conv_mini_label")>
                    {now
                        .is_none()
                        .then(|| view! {
                            <span class="conv-mini-chip open live" data-tip=t("conv_mini_live")>
                                "•"
                            </span>
                        })}
                    {items
                        .into_iter()
                        .map(|c| {
                            let id = c.session_id;
                            let here = now == Some(id);
                            let tip = if here {
                                c.title.clone()
                            } else {
                                format!("{} — {}", c.title, t("rail_continue_tip"))
                            };
                            view! {
                                <button
                                    type="button"
                                    class=if here { "conv-mini-chip open" } else { "conv-mini-chip" }
                                    data-tip=tip
                                    aria-current=here.then_some("true")
                                    disabled=move || busy.get() && !here
                                    on:click=move |_| {
                                        // The one already open would close
                                        // itself, as it does in the rail.
                                        if !here {
                                            on_open.run(id);
                                        }
                                    }
                                >
                                    {c.turns}
                                </button>
                            }
                        })
                        .collect_view()}
                </nav>
            }
                .into_any()
        }}
    }
}
