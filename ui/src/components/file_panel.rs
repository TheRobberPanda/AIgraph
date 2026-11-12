//! A node or row's file, opened beside what it was opened from.
//! Was `FilePanel.tsx`.
//!
//! Laid out in flow rather than floated on top, so the thing it was opened
//! from keeps the rest of the space to itself and never renders underneath.
//! Resizable by dragging its inner edge, and movable to the other side.

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::local::listen_dom;

/// How much of the split the panel takes when first opened.
///
/// Two thirds. A file is opened to be read, and the map behind it only has to
/// show where the thing being read sits — a third is enough for that, and less
/// than that for the words is not enough to read them in.
const DEFAULT_SHARE: f64 = 0.65;
/// Narrower than this and the transcript and the list of ideas cannot both fit
/// beside each other at a readable width — 15rem for the words, the list's
/// fixed 19rem, the gap between them, and the pane's own padding.
const MIN_WIDTH: f64 = 640.0;
/// What the other half of the split is always left with.
const MIN_REST: f64 = 260.0;

#[component]
pub fn FilePanel(
    /// "left" or "right".
    #[prop(into)]
    side: Signal<String>,
    on_side_change: Callback<String>,
    /// Pixels, or none for the default share of the split.
    width: MaybeProp<f64>,
    on_width_change: Callback<f64>,
    children: Children,
) -> impl IntoView {
    let panel = NodeRef::<html::Div>::new();
    // Where the drag began: the pointer, and the width the panel had then.
    // Measured rather than taken from the prop, so the first drag from the
    // default share starts from where the panel actually is.
    let start = StoredValue::new(None::<(f64, f64)>);

    // Both listeners live for as long as the panel does and do nothing unless
    // a drag is under way: attaching them on the press and detaching them on
    // the release loses the release whenever it lands outside the window.
    let doc: web_sys::EventTarget = document().into();
    listen_dom(&doc, "mousemove", None, move |e| {
        let Some(Some((from_x, from_w))) = start.try_get_value() else { return };
        let Some(m) = e.dyn_ref::<web_sys::MouseEvent>() else { return };
        let at = f64::from(m.client_x());
        // Dragging toward the panel's own edge grows it, whichever side it is
        // docked on.
        let Some(side) = side.try_get_untracked() else { return };
        let dx = if side == "right" { from_x - at } else { at - from_x };
        let available = panel
            .try_get_untracked()
            .flatten()
            .and_then(|p| p.parent_element())
            .map_or_else(
                || window().inner_width().ok().and_then(|w| w.as_f64()).unwrap_or(0.0),
                |p| f64::from(p.client_width()),
            );
        // Always leave the other half something to be. A panel dragged to
        // fill the window would be the full-page view this exists to replace
        // — and one dragged below MIN_WIDTH has a transcript too narrow to
        // read, which is the same thing from the other end.
        on_width_change.run((from_w + dx).max(MIN_WIDTH).min(available - MIN_REST));
    });
    listen_dom(&doc, "mouseup", None, move |_| {
        let _ = start.try_set_value(None);
    });

    let begin = move |e: ev::MouseEvent| {
        e.prevent_default();
        let measured = panel.get_untracked().map_or(0.0, |p| f64::from(p.client_width()));
        start.set_value(Some((f64::from(e.client_x()), measured)));
    };
    let basis = move || match width.get() {
        // A share of the split, but never below what the file needs — on a
        // small screen a third of the window is not enough to read in.
        None => format!("max({}%, {}px)", DEFAULT_SHARE * 100.0, MIN_WIDTH),
        Some(w) => format!("{w}px"),
    };
    let flip_to = move |_| {
        let next = if side.get_untracked() == "right" { "left" } else { "right" };
        on_side_change.run(next.to_string());
    };

    view! {
        <div
            node_ref=panel
            class=move || format!("file-panel {}", side.get())
            style:flex-basis=basis
        >
            <div class="file-panel-resize" on:mousedown=begin></div>
            <button
                class="file-panel-flip"
                data-tip=move || {
                    if side.get() == "right" { "Move to the left" } else { "Move to the right" }
                }
                on:click=flip_to
            >
                "⇄"
            </button>
            {children()}
        </div>
    }
}
