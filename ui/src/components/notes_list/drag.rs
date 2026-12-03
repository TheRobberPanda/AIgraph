//! Dragging a conversation's row to another note, or out among the noteless.
//!
//! By pointer events and not HTML drag-and-drop: on Windows the Tauri window
//! takes that for itself (it is how files are dropped on it), so a `dragstart`
//! in the page never reaches a `drop`.

use leptos::ev;
use leptos::html;
use leptos::portal::Portal;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::icons::IconChats;
use crate::local::listen_dom;
use crate::shared::escape::use_escape_layer;
use crate::shared::hooks::interval_scoped;

/// How far the pointer travels before a press on a row is a drag, not a click.
const THRESHOLD_PX: f64 = 5.0;
/// How near the list's top or bottom edge the pointer scrolls it.
const EDGE_PX: f64 = 32.0;
/// How far, and how often, it scrolls while it is held there.
const SCROLL_STEP: i32 = 10;
const SCROLL_MS: u64 = 30;

/// Where a conversation can be dropped: on a note's rows (the note and what is
/// under it), or, with `None`, on the noteless ones.
pub(super) type Group = Option<i64>;

/// A conversation row being pressed, and, once it has moved, dragged.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Drag {
    session: i64,
    title: String,
    /// The rows it was dragged from.
    from: Group,
    start: (f64, f64),
    at: (f64, f64),
    /// Past the threshold, so its name is out at the pointer.
    moving: bool,
    /// Where letting go would move it.
    over: Option<Group>,
}

impl Drag {
    pub(super) fn new(session: i64, title: String, from: Group, e: &ev::PointerEvent) -> Self {
        let at = (e.client_x() as f64, e.client_y() as f64);
        Self { session, title, from, start: at, at, moving: false, over: None }
    }
}

/// What a row of `group` says in `data-drop`.
pub(super) fn drop_key(group: Group) -> String {
    group.map_or_else(|| "loose".to_string(), |note| note.to_string())
}

fn group_of(key: &str) -> Option<Group> {
    if key == "loose" {
        Some(None)
    } else {
        key.parse().ok().map(Some)
    }
}

/// Whether the rows of `group` are where the drag would land, for lighting them.
/// A row that takes no drop passes `None`.
pub(super) fn lit(drag: RwSignal<Option<Drag>>, group: Option<Group>) -> Memo<bool> {
    Memo::new(move |_| {
        group.is_some() && drag.with(|d| d.as_ref().is_some_and(|d| d.over == group))
    })
}

/// Follows a press on a conversation's row until it is let go. Mounted only
/// while there is one, so its listeners, its Escape layer and its timer end with
/// the drag, or with the list.
#[component]
pub(super) fn DragLayer(
    drag: RwSignal<Option<Drag>>,
    /// Set when a drag ends, so the click the browser may send after it is not
    /// taken for a click on the row.
    swallow: StoredValue<bool>,
    scroller: NodeRef<html::Div>,
    /// Whether a group can take the conversation at all.
    takes: Callback<(i64, Group), bool>,
    on_drop: Callback<(i64, Group)>,
) -> impl IntoView {
    // The group under the pointer, if dropping there would move anything.
    let target = move |now: &Drag| -> Option<Group> {
        let list = scroller.try_get_untracked().flatten()?;
        let zone = document()
            .element_from_point(now.at.0 as f32, now.at.1 as f32)?
            .closest("[data-drop]")
            .ok()
            .flatten()?;
        if !list.contains(Some(&zone)) {
            return None;
        }
        let group = group_of(&zone.get_attribute("data-drop")?)?;
        (group != now.from && takes.run((now.session, group))).then_some(group)
    };
    let look = move || {
        let Some(Some(now)) = drag.try_get_untracked() else { return };
        if !now.moving {
            return;
        }
        let over = target(&now);
        if over != now.over {
            let _ = drag.try_update(|d| {
                if let Some(d) = d {
                    d.over = over;
                }
            });
        }
    };
    // The end of it. `dropped` is false when it is called off.
    let finish = move |dropped: bool| {
        let Some(Some(done)) = drag.try_get_untracked() else { return };
        let _ = drag.try_set(None);
        // A press that never moved is a click, and the row hears it as one.
        if !done.moving {
            return;
        }
        let _ = swallow.try_set_value(true);
        if let (true, Some(group)) = (dropped, done.over) {
            on_drop.run((done.session, group));
        }
    };

    let win: web_sys::EventTarget = window().into();
    listen_dom(&win, "pointermove", None, move |e| {
        let Some(e) = e.dyn_ref::<web_sys::PointerEvent>() else { return };
        // Let go somewhere the window never heard of.
        if e.buttons() == 0 {
            finish(false);
            return;
        }
        let at = (e.client_x() as f64, e.client_y() as f64);
        let _ = drag.try_update(|d| {
            if let Some(d) = d {
                d.at = at;
                d.moving = d.moving
                    || (at.0 - d.start.0).hypot(at.1 - d.start.1) >= THRESHOLD_PX;
            }
        });
        look();
    });
    listen_dom(&win, "pointerup", None, move |_| finish(true));
    listen_dom(&win, "pointercancel", None, move |_| finish(false));
    listen_dom(&win, "blur", None, move |_| finish(false));
    use_escape_layer(move || finish(false));
    // Held near an edge, the list scrolls under the pointer.
    interval_scoped(SCROLL_MS, move || {
        let Some(Some(now)) = drag.try_get_untracked() else { return };
        let Some(Some(list)) = scroller.try_get_untracked() else { return };
        let bounds = list.get_bounding_client_rect();
        let (x, y) = now.at;
        if !now.moving || x < bounds.left() || x > bounds.right() {
            return;
        }
        let step = if y < bounds.top() + EDGE_PX {
            -SCROLL_STEP
        } else if y > bounds.bottom() - EDGE_PX {
            SCROLL_STEP
        } else {
            return;
        };
        list.set_scroll_top(list.scroll_top() + step);
        look();
    });

    let label = Memo::new(move |_| {
        drag.with(|d| d.as_ref().filter(|d| d.moving).map(|d| (d.title.clone(), d.at)))
    });
    view! {
        <Portal>
            {move || {
                label
                    .get()
                    .map(|(title, (x, y))| {
                        view! {
                            <div
                                class="rail-drag"
                                aria-hidden="true"
                                style=format!("left:{}px;top:{}px", x + 12.0, y + 8.0)
                            >
                                <IconChats />
                                <span>{title}</span>
                            </div>
                        }
                    })
            }}
        </Portal>
    }
}
