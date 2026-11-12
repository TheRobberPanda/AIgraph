//! The forks of the conversation, behind a branch button at the top right. Was
//! `ForkMap.tsx`.
//!
//! The tree itself is [`ForkMinimap`]. Nothing shows until there is a fork to
//! pick between.

use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::fork_minimap::ForkMinimap;
use crate::icons::IconBranch;
use crate::local::listen_dom;
use crate::shared::chat::Turn;
use crate::shared::minimap::map_layout;

#[component]
pub fn ForkMap(
    turns: Signal<Vec<Turn>>,
    /// Nothing is pickable while an answer is being written, or a fork is
    /// already being asked about.
    disabled: Signal<bool>,
    on_show: Callback<Vec<Turn>>,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let box_ = NodeRef::<html::Div>::new();

    // An answer still being written is not part of the tree yet: a fork needs
    // an answer that has arrived.
    let settled =
        Memo::new(move |_| turns.get().into_iter().filter(|t| !t.queued).collect::<Vec<_>>());
    let layout = Memo::new(move |_| map_layout(&settled.get()));
    let wanted = Memo::new(move |_| layout.get().leaves >= 2);

    // While it is open, a press anywhere else or Escape puts it away. The
    // listeners belong to the effect, so closing the map takes them with it
    // rather than leaving them on the document for the rest of the session.
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let doc: web_sys::EventTarget = document().into();
        listen_dom(&doc, "mousedown", None, move |e| {
            let target = e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
            let inside = box_.try_get_untracked().flatten().is_some_and(|b| b.contains(target.as_ref()));
            if !inside {
                let _ = open.try_set(false);
            }
        });
        listen_dom(&doc, "keydown", None, move |e| {
            if e.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|k| k.key() == "Escape") {
                let _ = open.try_set(false);
            }
        });
    });

    // A branch can be dropped from the map itself, which can leave one branch
    // behind — and a popup with nothing to pick between is in the way.
    Effect::new(move |_| {
        if !wanted.get() {
            open.set(false);
        }
    });

    move || {
        wanted.get().then(|| {
            view! {
                <div class="fork-map" node_ref=box_>
                    <button
                        type="button"
                        class=move || if open.get() { "fork-map-btn on" } else { "fork-map-btn" }
                        data-tip="Branches of this conversation"
                        aria-label="Branches of this conversation"
                        aria-expanded=move || open.get().to_string()
                        on:click=move |_| open.update(|o| *o = !*o)
                    >
                        <IconBranch />
                        <span class="fork-map-count">{move || layout.get().leaves}</span>
                    </button>
                    <Show when=move || open.get()>
                        <div class="fork-map-pop" role="menu">
                            <ForkMinimap
                                turns=Signal::derive(move || settled.get())
                                layout=Signal::derive(move || layout.get())
                                disabled=disabled
                                on_show=on_show
                            />
                        </div>
                    </Show>
                </div>
            }
        })
    }
}
