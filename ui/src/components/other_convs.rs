//! "Other conversations (N)": a slim bar under the chat's box with a menu, drawn
//! upward, of the other conversations had about the notes this chat is about.
//!
//! The notes a chat is about are the ones attached to it, which include the open
//! note while there is one (`shared::chat_context`), and, once a filed
//! conversation is picked back up, the notes *it* was about. Which conversations
//! count, and in what order, is `chat_context::other_conversations` (newest
//! first, the one being had left out); the list is `conv_rail::use_conversations`,
//! kept current. A row picks its conversation back up, as the minirail's chips do.
//! The bar is not drawn when there are none.

use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::conv_rail::use_conversations;
use crate::local::listen_dom;
use crate::on_bus;
use crate::shared::chat_context::other_conversations;
use crate::shared::escape::use_escape_layer;
use crate::shared::i18n::{t, tv};
use crate::shared::notes::{chat_notes, CHAT_NOTES_CHANGED};

/// The bar. `current` is the filed conversation being had again, if there is
/// one; `reset` moves when a conversation is filed, so the attached notes are
/// read again; `on_open` picks a conversation back up.
#[component]
pub fn OtherConversations(
    #[prop(into)] current: Signal<Option<i64>>,
    #[prop(into)] reset: Signal<usize>,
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
        all.with(|a| attached.with(|n| other_conversations(a, n, current.get())))
    });
    let open = RwSignal::new(false);
    let root = NodeRef::<html::Div>::new();
    // A menu left open over a list that has since emptied would hang in the air.
    Effect::new(move |_| {
        if list.with(Vec::is_empty) {
            open.set(false);
        }
    });

    view! {
        <Show when=move || list.with(|l| !l.is_empty())>
            <div class="other-convs" node_ref=root>
                <button
                    type="button"
                    class=move || if open.get() { "other-convs-btn open" } else { "other-convs-btn" }
                    aria-haspopup="menu"
                    aria-expanded=move || open.get().to_string()
                    data-tip=move || t("chat_other_convs_tip")
                    on:click=move |_| open.update(|o| *o = !*o)
                >
                    <span class="other-convs-label">
                        {move || tv("chat_other_convs", &[("n", &list.with(Vec::len))])}
                    </span>
                    <span class="mode-caret" aria-hidden="true"></span>
                </button>
                <Show when=move || open.get()>
                    <OtherMenu list=list root=root open=open busy=busy on_open=on_open />
                </Show>
            </div>
        </Show>
    }
}

/// The open menu, so its listeners and its place in the Escape stack last as
/// long as it is open.
#[component]
fn OtherMenu(
    list: Memo<Vec<crate::shared::note_convs::NoteConversation>>,
    root: NodeRef<html::Div>,
    open: RwSignal<bool>,
    busy: Signal<bool>,
    on_open: Callback<i64>,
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

    view! {
        <div class="other-convs-menu" role="menu" aria-label=move || t("chat_other_convs_label")>
            {move || {
                list.get()
                    .into_iter()
                    .map(|c| {
                        let id = c.session_id;
                        view! {
                            <button
                                type="button"
                                class="other-convs-row"
                                role="menuitem"
                                data-tip=move || t("rail_continue_tip")
                                disabled=move || busy.get()
                                on:click=move |_| {
                                    open.set(false);
                                    on_open.run(id);
                                }
                            >
                                <span class="other-convs-title">{c.title.clone()}</span>
                                <span class="other-convs-n">{tv("rail_turns", &[("n", &c.turns)])}</span>
                            </button>
                        }
                    })
                    .collect_view()
            }}
        </div>
    }
}
