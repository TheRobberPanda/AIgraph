//! The mode pill in the composer bar and the menu it opens: Chat, Ask or Edit.
//!
//! Modelled on the permissions picker in Claude's own box. The pill names the
//! mode the box is in; pressing it opens a small panel *above* it (the composer
//! is at the bottom of the window) with a header, then one row per mode: its
//! name (what it does is on the hover), a check on the current one and its
//! number key at the far right.
//!
//! While the panel is open the number keys 1-3 choose, Up/Down move the
//! highlight and Enter chooses it. Escape closes it through the shared layer
//! stack and so does a press outside it. The keys are taken on the way down to
//! the box (`listen_capture`), so a digit pressed to choose a mode is never
//! typed into the message being written.

use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::icons::IconCheck;
use crate::local::{listen_capture, listen_dom};
use crate::shared::chat_mode::{ChatMode, ALL};
use crate::shared::escape::use_escape_layer;
use crate::shared::i18n::t;

/// The pill and its menu. `mode` is the window's; `on_chosen` runs after a mode
/// is picked, so the caller can put the caret back in the box.
#[component]
pub fn ModeMenu(mode: RwSignal<ChatMode>, on_chosen: Callback<()>) -> impl IntoView {
    let open = RwSignal::new(false);
    let root = NodeRef::<html::Div>::new();

    let pick = Callback::new(move |chosen: ChatMode| {
        mode.set(chosen);
        open.set(false);
        on_chosen.run(());
    });

    view! {
        <div class="mode-pick" node_ref=root>
            <button
                type="button"
                class=move || if open.get() { "btn on mode-btn" } else { "btn mode-btn" }
                aria-haspopup="menu"
                aria-expanded=move || open.get().to_string()
                data-tip=move || t("chat_mode_button_tip")
                on:click=move |_| open.update(|o| *o = !*o)
            >
                <span class="btn-label">{move || t(mode.get().name_key())}</span>
                <span class="mode-caret" aria-hidden="true"></span>
            </button>
            <Show when=move || open.get()>
                <ModePanel mode=mode root=root open=open pick=pick />
            </Show>
        </div>
    }
}

/// The open menu. A component of its own so that its listeners and its place
/// in the Escape stack last exactly as long as it is open.
#[component]
fn ModePanel(
    mode: RwSignal<ChatMode>,
    root: NodeRef<html::Div>,
    open: RwSignal<bool>,
    pick: Callback<ChatMode>,
) -> impl IntoView {
    // The row Enter would choose. It starts on the mode in use.
    let hot = RwSignal::new(mode.get_untracked());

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
    listen_capture(&doc, "keydown", move |e| {
        let Some(k) = e.dyn_ref::<web_sys::KeyboardEvent>() else { return };
        if k.ctrl_key() || k.meta_key() || k.alt_key() {
            return;
        }
        let key = k.key();
        let taken = if let Some(chosen) = ChatMode::from_key(&key) {
            pick.run(chosen);
            true
        } else {
            match key.as_str() {
                "ArrowDown" => {
                    let _ = hot.try_update(|h| *h = h.step(true));
                    true
                }
                "ArrowUp" => {
                    let _ = hot.try_update(|h| *h = h.step(false));
                    true
                }
                "Enter" => {
                    if let Some(chosen) = hot.try_get_untracked() {
                        pick.run(chosen);
                    }
                    true
                }
                _ => false,
            }
        };
        if taken {
            k.prevent_default();
            k.stop_propagation();
        }
    });

    view! {
        <div class="mode-menu" role="menu" aria-label=move || t("chat_mode_label")>
            <div class="mode-menu-head">{move || t("chat_mode_label")}</div>
            {ALL
                .into_iter()
                .map(|m| {
                    view! {
                        <button
                            type="button"
                            class=move || {
                                if hot.get() == m { "mode-item hot" } else { "mode-item" }
                            }
                            role="menuitemradio"
                            aria-checked=move || (mode.get() == m).to_string()
                            // What the mode does is on the hover, so the menu can
                            // stay a short list of names.
                            data-tip=move || t(m.tip_key())
                            on:mouseenter=move |_| hot.set(m)
                            on:click=move |_| pick.run(m)
                        >
                            <span class="mode-item-main">
                                <span class="mode-item-name">{move || t(m.name_key())}</span>
                            </span>
                            <span class="mode-item-check" aria-hidden="true">
                                {move || (mode.get() == m).then(|| view! { <IconCheck /> })}
                            </span>
                            <kbd class="mode-item-key">{m.number()}</kbd>
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}
