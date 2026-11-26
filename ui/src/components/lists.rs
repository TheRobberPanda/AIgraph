//! Menus and lists: the right-click menu, rows drawn only where they can be
//! seen, the folder glyph, and the bin's ticked sections. Was
//! `ContextMenu.tsx`, `WindowedList.tsx`, `FolderMark.tsx`, `BinSection.tsx`.

use std::cell::Cell;
use std::rc::Rc;

use leptos::ev;
use leptos::html;
use leptos::portal::Portal;
use leptos::prelude::*;
use send_wrapper::SendWrapper;
use wasm_bindgen::prelude::*;

use crate::format::name_hash;
use crate::icons::*;
use crate::local::{listen_capture, listen_dom};
use crate::shared::folders::{folder_color, ROOT_FOLDER};

#[derive(Clone)]
pub struct MenuItem {
    pub label: String,
    pub on_select: Callback<()>,
    pub danger: bool,
    /// Ask again before doing it. The first click swaps the label for this
    /// one and the second carries it out.
    ///
    /// For anything that throws work away. A right-click menu opens under
    /// the pointer, which is exactly where the next click lands — so the gap
    /// between meaning to open it and having deleted something is one twitch
    /// wide.
    pub confirm: Option<String>,
    /// Drawn in place of the label, which becomes its hover hint. Guessed
    /// from the label when not given.
    pub icon: Option<ViewFn>,
    /// A category the item belongs to, for menus laid out as icon rows:
    /// items in different groups are spaced apart.
    pub group: Option<String>,
    /// What the item says on hover, when that is not its label: "Set aside"
    /// reads "Archive" on the button.
    pub tip: Option<String>,
    /// Why the item cannot be used now. `Some` greys it out and the reason
    /// replaces its hover hint; it never runs.
    pub off: Option<String>,
}

impl MenuItem {
    pub fn new(label: impl Into<String>, on_select: Callback<()>) -> Self {
        Self {
            label: label.into(),
            on_select,
            danger: false,
            confirm: None,
            icon: None,
            group: None,
            tip: None,
            off: None,
        }
    }

    pub fn tip(mut self, tip: impl Into<String>) -> Self {
        self.tip = Some(tip.into());
        self
    }

    pub fn off(mut self, why: impl Into<String>) -> Self {
        self.off = Some(why.into());
        self
    }

    /// What the item says on hover: why it is off, else its own hint, else its
    /// label.
    pub fn hint(&self) -> String {
        self.off.clone().or_else(|| self.tip.clone()).unwrap_or_else(|| self.label.clone())
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn confirm(mut self, ask: impl Into<String>) -> Self {
        self.confirm = Some(ask.into());
        self
    }

    pub fn icon(mut self, icon: impl Into<ViewFn>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }
}

/// The icon a label stands for, so every menu gets one without each caller
/// having to pick it. Checked in order: "Delete this message" is a delete.
pub fn icon_for(item: &MenuItem) -> Option<AnyView> {
    if let Some(icon) = &item.icon {
        return Some(icon.run());
    }
    let l = item.label.to_lowercase();
    Some(if l.starts_with("delete") {
        view! { <IconTrash /> }.into_any()
    } else if l.contains("archive") {
        view! { <IconArchive /> }.into_any()
    } else if l.contains("rename") {
        view! { <IconPencil /> }.into_any()
    } else if l.starts_with("copy") {
        view! { <IconCopy /> }.into_any()
    } else if l.starts_with("expand") {
        view! { <IconExpand /> }.into_any()
    } else if l.contains("aloud") {
        view! { <IconSpeaker /> }.into_any()
    } else if l.contains("go back") || l.contains("rewind") {
        view! { <IconRewind /> }.into_any()
    } else if l.contains("fork") {
        view! { <IconBranch /> }.into_any()
    } else if l.contains("again") || l.contains("retry") || l.contains("re-try") {
        view! { <IconRemake /> }.into_any()
    } else if l.contains("folder") {
        view! { <IconFolder /> }.into_any()
    } else if l.contains("tag") {
        view! { <IconTag /> }.into_any()
    } else if l.contains("continue") {
        view! { <IconSend /> }.into_any()
    } else {
        return None;
    })
}

/// A box on screen, in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl Bounds {
    pub fn of(el: &web_sys::Element) -> Self {
        let r = el.get_bounding_client_rect();
        Self { left: r.left(), top: r.top(), width: r.width(), height: r.height() }
    }

    fn holds(&self, x: f64, y: f64) -> bool {
        x >= self.left && x <= self.left + self.width && y >= self.top && y <= self.top + self.height
    }
}

fn viewport() -> (f64, f64) {
    let w = window();
    (
        w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
        w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
    )
}

/// A small floating menu at a point on screen, replacing the browser's own
/// right-click menu with actions that actually apply here.
///
/// It renders through a portal at the document root, because `position:
/// fixed` is only relative to the viewport while no ancestor transforms it —
/// and this menu is mounted from panels, sheets and canvases, some of which
/// do.
///
/// The clamping reads the menu's own rendered size rather than counting
/// items: labels wrap, and a guess that is wrong by a line is a menu cut off
/// at the bottom edge — the exact thing this exists to prevent.
#[component]
pub fn ContextMenu(
    x: f64,
    y: f64,
    items: Vec<MenuItem>,
    on_close: Callback<()>,
    /// For a menu anchored under something rather than at the pointer: where
    /// that thing's top edge is. With no room below, the menu sits above it
    /// instead of being pushed up over what it belongs to.
    #[prop(optional)]
    above: Option<f64>,
    /// Each item shows its icon and its words, not the icon alone.
    #[prop(optional)]
    labelled: bool,
    /// `x` is where the menu's middle goes, not its left edge.
    #[prop(optional)]
    centered: bool,
    /// The box of the thing right-clicked. The menu is laid over exactly
    /// that box, its icons in a row as if part of the title, and only that
    /// box is darkened. `x`, `y` and `centered` are ignored.
    #[prop(optional)]
    over: Option<Bounds>,
) -> impl IntoView {
    let node = NodeRef::<html::Div>::new();
    // Which item is armed, if any.
    let armed = RwSignal::new(None::<String>);
    // Where the menu actually goes, decided from its own measured box.
    let pos = RwSignal::new(None::<(f64, f64)>);

    let doc: web_sys::EventTarget = document().into();
    listen_dom(&doc, "mousedown", None, move |e| {
        let Some(e) = e.dyn_ref::<web_sys::MouseEvent>() else { return };
        // Laid over a row, a right-click is left to the handler below:
        // closing here would let the same click open the menu straight back.
        if over.is_some() && e.button() == 2 {
            return;
        }
        let target = e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
        if node.try_get_untracked().flatten().is_some_and(|n| !n.contains(target.as_ref())) {
            on_close.run(());
        }
    });
    listen_dom(&doc, "keydown", None, move |e| {
        if e.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|k| k.key() == "Escape") {
            on_close.run(());
        }
    });
    // A second right-click on the row closes the menu rather than reopening it.
    listen_capture(&doc, "contextmenu", move |e| {
        let (Some(over), Some(m)) = (over, e.dyn_ref::<web_sys::MouseEvent>()) else { return };
        if over.holds(f64::from(m.client_x()), f64::from(m.client_y())) {
            e.prevent_default();
            e.stop_propagation();
        }
        on_close.run(());
    });

    Effect::new(move |_| {
        let Some(el) = node.get() else { return };
        if let Some(over) = over {
            pos.set(Some((over.left, over.top)));
            return;
        }
        let b = el.get_bounding_client_rect();
        let (win_w, win_h) = viewport();
        let margin = 8.0;
        // Near the right or bottom edge the menu is pulled back inside, past
        // its own width and height — the pointer stays over the first item.
        let left = if centered {
            (x - b.width() / 2.0).max(margin).min(win_w - b.width() - margin)
        } else if x + b.width() + margin > win_w {
            (x - b.width()).max(margin)
        } else {
            x
        };
        let top = if y + b.height() + margin <= win_h {
            y
        } else {
            match above {
                Some(a) if a - b.height() - margin >= margin => a - b.height() - margin / 2.0,
                _ => (win_h - b.height() - margin).max(margin),
            }
        };
        pos.set(Some((left, top)));
    });

    let class = if labelled {
        "context-menu labelled"
    } else if over.is_some() {
        "context-menu over"
    } else {
        "context-menu"
    };
    let buttons: Vec<_> = items
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            let label = StoredValue::new(item.label.clone());
            let hint = StoredValue::new(item.hint());
            let off = item.off.is_some();
            let confirm = StoredValue::new(item.confirm.clone());
            let is_armed = Signal::derive(move || armed.get() == Some(label.get_value()));
            // The first action is the one most reached for: its icon sits on
            // the accent. Never a delete, which stays red.
            let primary = i == 0 && !item.danger && item.confirm.is_none() && !off;
            let danger = item.danger;
            let on_select = item.on_select;
            let shown = move || match confirm.get_value() {
                Some(ask) if is_armed.get() => ask,
                _ => label.get_value(),
            };
            let tip = move || match confirm.get_value() {
                Some(ask) if is_armed.get() => ask,
                _ => hint.get_value(),
            };
            let icon = icon_for(&item);
            view! {
                <button
                    class=move || {
                        let mut c = String::from(if danger || is_armed.get() {
                            "context-item danger"
                        } else {
                            "context-item"
                        });
                        if is_armed.get() {
                            c.push_str(" armed");
                        }
                        if primary {
                            c.push_str(" primary");
                        }
                        if off {
                            c.push_str(" off");
                        }
                        c
                    }
                    on:click=move |_| {
                        // Not `disabled`: a disabled button swallows the mouse
                        // events its hover hint is built on, and the hint is
                        // where the reason is given.
                        if off {
                            return;
                        }
                        if confirm.get_value().is_some() && !is_armed.get_untracked() {
                            armed.set(Some(label.get_value()));
                            return;
                        }
                        on_select.run(());
                        on_close.run(());
                    }
                    on:mouseleave=move |_| {
                        if is_armed.get_untracked() {
                            armed.set(None);
                        }
                    }
                    aria-disabled=off.then_some("true")
                    data-tip=move || (!labelled || off).then(tip)
                    aria-label=shown
                >
                    // Armed, the button fills red in place rather than
                    // growing words: a wider menu slid out from under the
                    // pointer, and leaving it closed the menu before the
                    // second click.
                    {if labelled {
                        view! {
                            {icon}
                            <span class="context-label">{shown}</span>
                        }
                            .into_any()
                    } else {
                        match icon {
                            Some(icon) => icon,
                            None => label.get_value().into_any(),
                        }
                    }}
                </button>
            }
        })
        .collect();
    let buttons = StoredValue::new_local(Some(buttons));

    view! {
        <Portal>
            {over.map(|o| {
                view! {
                    <div
                        class="context-dim"
                        aria-hidden="true"
                        style=format!(
                            "left: {}px; top: {}px; width: {}px; height: {}px",
                            o.left, o.top, o.width, o.height,
                        )
                    ></div>
                }
            })}
            <div
                node_ref=node
                class=class
                style:position="fixed"
                style:width=over.map(|o| format!("{}px", o.width))
                style:height=over.map(|o| format!("{}px", o.height))
                style:left=move || format!("{}px", pos.get().map_or(x, |p| p.0))
                style:top=move || format!("{}px", pos.get().map_or(y, |p| p.1))
                // Measured before it is placed: invisible, not flickering at
                // the raw point and then jumping.
                style:visibility=move || pos.get().is_none().then_some("hidden")
            >
                {buttons.try_update_value(Option::take).flatten()}
            </div>
        </Portal>
    }
}

/// Below this, the whole list is cheaper than the arithmetic of windowing.
const WINDOW_FROM: usize = 60;
/// Rows kept above and below the opening, so a flick scrolls onto drawn rows.
const OVERSCAN: usize = 8;
/// Only until a kind of row has been measured.
const GUESS_ROW: f64 = 34.0;

/// Where each row begins, laid end to end: `starts[i]` is the top of row `i`
/// and the last entry is the height of the whole list. `kinds[i]` says which
/// measured height row `i` has; a kind not measured yet borrows the first
/// kind's, then a guess.
fn row_starts(kinds: impl Iterator<Item = usize>, heights: &[f64]) -> Vec<f64> {
    let height_of = |k: usize| heights.get(k).or(heights.first()).copied().unwrap_or(GUESS_ROW);
    let mut out = vec![0.0];
    let mut at = 0.0;
    for k in kinds {
        at += height_of(k);
        out.push(at);
    }
    out
}

/// The rows that show when the viewport spans `pos..pos + view` of a list
/// laid out as `starts` says: a half-open range of row indexes, with the
/// overscan added on both sides and kept inside the list.
fn rows_in_window(starts: &[f64], pos: f64, view: f64) -> (usize, usize) {
    let n = starts.len().saturating_sub(1);
    // The row holding the top edge, and the first one that starts below the
    // bottom edge.
    let first = starts.partition_point(|&s| s <= pos).saturating_sub(1);
    let last = starts.partition_point(|&s| s < pos + view);
    (first.saturating_sub(OVERSCAN).min(n), (last + OVERSCAN).min(n))
}

/// A list's rows, drawn only where they can be seen.
///
/// An imported archive puts thousands of conversations in the app, and every
/// one of them was a row of its own. Nothing looped over them, so nothing
/// showed up as slow code; the cost was the engine restyling and laying out
/// tens of thousands of elements whenever anything at all changed.
///
/// So the ones outside the scroller are not built. Their height is held open
/// by padding, which keeps the scrollbar honest and the scroll position
/// exactly where it would otherwise be.
///
/// Rows of one kind have to be the same height for the arithmetic to hold.
/// By default every row is one kind. A list that mixes heights — notes and the
/// shorter conversation rows under them — says which kind a row is with
/// `kind`; the first drawn row of each kind is measured and that height is
/// used for every row of the kind. Where heights vary within a kind — a row
/// opened out to show a whole conversation — the caller says so with `off`,
/// and the list is drawn whole again.
#[component]
pub fn WindowedList<T, F, V>(
    /// The element that scrolls these rows; every window is measured against it.
    scroller: NodeRef<html::Div>,
    #[prop(into)] list: Signal<Vec<T>>,
    #[prop(optional, into)] class: String,
    /// Draw everything, whatever the length: rows are not one height right now.
    #[prop(optional, into)]
    off: Signal<bool>,
    /// Which kind of row an item is, as a small number. Rows of a kind share
    /// one height. Left out, every row is the same.
    #[prop(optional)]
    kind: Option<fn(&T) -> usize>,
    /// Draws one row; the flag says whether it is the list's last.
    row: F,
) -> impl IntoView
where
    T: Clone + Send + Sync + 'static,
    F: Fn(T, bool) -> V + Send + Sync + 'static,
    V: IntoView + 'static,
{
    let ul = NodeRef::<html::Ul>::new();
    // One measured height per kind of row, grown as kinds turn up.
    let heights = RwSignal::new(vec![GUESS_ROW]);
    let range = RwSignal::new((0usize, WINDOW_FROM));
    let length = Memo::new(move |_| list.with(Vec::len));
    let windowed = Memo::new(move |_| !off.get() && length.get() > WINDOW_FROM);
    let kind_of = move |item: &T| kind.map_or(0, |k| k(item));
    // Where every row begins. Only worked out while the list is windowed.
    let starts = Memo::new(move |_| {
        if !windowed.get() {
            return Vec::new();
        }
        let hs = heights.get();
        list.with(|all| row_starts(all.iter().map(kind_of), &hs))
    });
    // Whether this list is still on the page, and whether it has its observer
    // yet. Both are read from the resize callback, which can arrive after the
    // list has been taken down.
    let disposed: SendWrapper<Rc<Cell<bool>>> = SendWrapper::new(Rc::new(Cell::new(false)));
    let observing: SendWrapper<Rc<Cell<bool>>> = SendWrapper::new(Rc::new(Cell::new(false)));
    {
        let gone = disposed.clone();
        crate::local::on_cleanup(move || gone.set(true));
    }

    // A row's height is rem, and the app's text can be scaled. Measure the
    // first drawn row of each kind rather than assume it. The drawn rows are
    // the list's children, in order, starting at the window's first.
    Effect::new(move |_| {
        list.track();
        range.track();
        windowed.track();
        crate::local::frame(move || {
            let Some(Some(u)) = ul.try_get_untracked() else { return };
            if windowed.try_get_untracked() != Some(true) {
                return;
            }
            let Some((first, _)) = range.try_get_untracked() else { return };
            let mut seen: Vec<usize> = Vec::new();
            let mut found: Vec<(usize, f64)> = Vec::new();
            list.try_with_untracked(|all| {
                let mut child = u.first_element_child();
                let mut i = first;
                while let (Some(el), Some(item)) = (child, all.get(i)) {
                    let k = kind_of(item);
                    if !seen.contains(&k) {
                        seen.push(k);
                        found.push((k, el.get_bounding_client_rect().height()));
                    }
                    child = el.next_element_sibling();
                    i += 1;
                }
            });
            let moved = heights.try_with_untracked(|hs| {
                found.iter().any(|&(k, h)| {
                    h > 0.0 && hs.get(k).map_or(h != GUESS_ROW, |&known| (h - known).abs() > 0.5)
                })
            });
            if moved == Some(true) {
                let _ = heights.try_update(|hs| {
                    for (k, h) in found {
                        if h <= 0.0 {
                            continue;
                        }
                        // A kind first met out of order borrows the first
                        // kind's height until it has its own.
                        while hs.len() <= k {
                            hs.push(hs[0]);
                        }
                        hs[k] = h;
                    }
                });
            }
        });
    });

    let measure = move || {
        // Run from scroll and resize callbacks, which can outlive the list.
        let (Some(Some(scroll_box)), Some(Some(el))) = (scroller.try_get_untracked(), ul.try_get_untracked())
        else {
            return;
        };
        let view = scroll_box.get_bounding_client_rect();
        let Some(next) = starts.try_with_untracked(|s| {
            // Where the list starts, relative to what the scroller shows.
            // Includes the padding standing in for the rows above, so it does
            // not drift as the window moves.
            let top = el.get_bounding_client_rect().top() - view.top();
            rows_in_window(s, -top, view.height())
        }) else {
            return;
        };
        if range.try_get_untracked().is_some_and(|r| r != next) {
            let _ = range.try_set(next);
        }
    };

    Effect::new(move |_| {
        starts.track();
        if !windowed.get() {
            return;
        }
        let Some(scroll_box) = scroller.get() else { return };
        if ul.get().is_none() {
            return;
        }
        measure();
        let target: &web_sys::EventTarget = scroll_box.as_ref();
        listen_dom(target, "scroll", Some(true), move |_| measure());
        // One observer for the life of the list, and its callback forgotten
        // rather than dropped: the browser can deliver a notification for a
        // list that has just been taken down, and a closure dropped in the
        // meantime throws "invoked recursively or after being dropped" when
        // it arrives. The flag makes the callback inert instead.
        if observing.get() {
            return;
        }
        observing.set(true);
        let gone = disposed.clone();
        let on_resize = Closure::<dyn FnMut()>::new(move || {
            if gone.get() {
                return;
            }
            measure();
        });
        if let Ok(observer) = web_sys::ResizeObserver::new(on_resize.as_ref().unchecked_ref()) {
            observer.observe(&scroll_box);
            // Disconnecting does not recall a notification already queued, so
            // the observer goes with the list and the flag does the work.
            let _ = observer;
        }
        on_resize.forget();
    });

    let bounds = move || {
        let n = length.get();
        if !windowed.get() {
            return (0, n);
        }
        let (a, b) = range.get();
        (a.min(n.saturating_sub(1)), b.min(n))
    };
    // The height standing in for the rows above the window and below it.
    let pad_top = move || {
        windowed.get().then(|| {
            let (a, _) = bounds();
            starts.with(|s| format!("{}px", s.get(a).copied().unwrap_or(0.0)))
        })
    };
    let pad_bottom = move || {
        windowed.get().then(|| {
            let (_, b) = bounds();
            starts.with(|s| {
                let whole = s.last().copied().unwrap_or(0.0);
                format!("{}px", whole - s.get(b).copied().unwrap_or(whole))
            })
        })
    };
    view! {
        <ul
            class=class
            node_ref=ul
            style:padding-top=pad_top
            style:padding-bottom=pad_bottom
        >
            {move || {
                let (first, last) = bounds();
                let n = length.get();
                list.with(|all| {
                    all.get(first..last)
                        .unwrap_or(&[])
                        .iter()
                        .enumerate()
                        .map(|(i, item)| row(item.clone(), first + i + 1 == n))
                        .collect::<Vec<_>>()
                })
            }}
        </ul>
    }
}

/// The glyph that stands for a folder.
///
/// Root is the tree — everything unsorted grows on it. Every other folder is
/// a branch off it, turned one of four ways so two folders side by side are
/// told apart by shape as well as by colour. Both the turn and the colour
/// come from the name, so a folder looks the same everywhere without storing
/// anything extra.
#[component]
pub fn FolderMark(
    #[prop(into)] name: String,
    /// Root is the tree; anything else is a branch off it.
    #[prop(optional, into)]
    id: Option<i64>,
    #[prop(default = 16)] size: u32,
) -> impl IntoView {
    let color = folder_color(&name);
    let turn = (name_hash(&name) % 4) * 90;
    view! {
        <svg
            class="folder-glyph"
            width=size.to_string()
            height=size.to_string()
            viewBox="0 0 16 16"
            fill="none"
            stroke=color
            stroke-width="1.3"
            stroke-linecap="round"
            stroke-linejoin="round"
            aria-hidden="true"
        >
            {if id == Some(ROOT_FOLDER) {
                // Trunk and a two-tier crown — unmistakably a tree even small.
                view! {
                    <path d="M8 15 L8 11" />
                    <path d="M8 1.5 L12 7 L4 7 Z" fill=color fill-opacity="0.18" />
                    <path d="M8 5 L13.5 11.5 L2.5 11.5 Z" fill=color fill-opacity="0.18" />
                }
                    .into_any()
            } else {
                // Shoots leave the stem angled the way it is already going,
                // the way a real branch forks.
                view! {
                    <g transform=format!("rotate({turn} 8 8)")>
                        <path d="M2.8 13.6 L13.2 3.2" />
                        <path d="M6.6 9.8 L5.4 4.8" />
                        <path d="M9.6 6.8 L14.2 7.6" />
                    </g>
                }
                    .into_any()
            }}
        </svg>
    }
}

/// How much of something is ticked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TickState {
    On,
    Part,
    Off,
}

/// The app's own tick, for the bin and the archive. A native checkbox looked
/// like it came from another program; this is the one the Make picker uses,
/// with its third state for "some of this section".
#[component]
pub fn Tick(
    #[prop(into)] state: Signal<TickState>,
    on_change: Callback<bool>,
    #[prop(into)] label: String,
) -> impl IntoView {
    view! {
        <button
            type="button"
            role="checkbox"
            aria-checked=move || match state.get() {
                TickState::On => "true",
                TickState::Part => "mixed",
                TickState::Off => "false",
            }
            aria-label=label
            class=move || match state.get() {
                TickState::On => "tick on",
                TickState::Part => "tick part",
                TickState::Off => "tick",
            }
            on:click=move |e: ev::MouseEvent| {
                e.stop_propagation();
                on_change.run(state.get_untracked() != TickState::On);
            }
        >
            {move || match state.get() {
                TickState::On => "✓",
                TickState::Part => "–",
                TickState::Off => "",
            }}
        </button>
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BinRow {
    pub key: String,
    pub title: String,
    pub sub: Option<String>,
    pub meta: String,
}

/// One kind of thing in the bin or the archive: a folding head like the
/// conversations rail's, and rows shaped like the rail's too.
#[component]
pub fn BinSection<F, V>(
    #[prop(into)] heading: String,
    #[prop(into)] rows: Signal<Vec<BinRow>>,
    #[prop(into)] picked: Signal<std::collections::HashSet<String>>,
    /// Tick or untick these keys.
    on_toggle: Callback<(Vec<String>, bool)>,
    /// The hover buttons at the end of a row.
    actions: F,
) -> impl IntoView
where
    F: Fn(BinRow) -> V + Clone + Send + Sync + 'static,
    V: IntoView + 'static,
{
    let open = RwSignal::new(true);
    // Copy, so the nested views can each reach it.
    let actions = StoredValue::new(actions);
    let keys = move || rows.with(|r| r.iter().map(|r| r.key.clone()).collect::<Vec<_>>());
    let all_state = Signal::derive(move || {
        let keys = keys();
        let n = picked.with(|p| keys.iter().filter(|k| p.contains(*k)).count());
        if n == 0 {
            TickState::Off
        } else if n == keys.len() {
            TickState::On
        } else {
            TickState::Part
        }
    });
    let title = heading.clone();
    view! {
        <section class="bin-section">
            <div class="bin-heading">
                <Tick
                    state=all_state
                    on_change=Callback::new(move |on| on_toggle.run((keys(), on)))
                    label=format!("Select every one of {}", heading.to_lowercase())
                />
                <button
                    class="rail-section-head"
                    aria-expanded=move || open.get().to_string()
                    on:click=move |_| open.update(|o| *o = !*o)
                >
                    <IconChevron attr:class=move || {
                        if open.get() { "queue-chevron d1" } else { "queue-chevron d0" }
                    } />
                    {title}
                    " · "
                    {move || rows.with(Vec::len)}
                </button>
            </div>
            <Show when=move || open.get()>
                <ul class="bin-list">
                    <For each=move || rows.get() key=|r| r.clone() let:r>
                        {
                            let key = StoredValue::new(r.key.clone());
                            let on = Signal::derive(move || picked.with(|p| p.contains(&key.get_value())));
                            let state = Signal::derive(move || {
                                if on.get() { TickState::On } else { TickState::Off }
                            });
                            view! {
                                <li class=move || if on.get() { "bin-item picked" } else { "bin-item" }>
                                    <Tick
                                        state=state
                                        on_change=Callback::new(move |v| {
                                            on_toggle.run((vec![key.get_value()], v))
                                        })
                                        label=r.title.clone()
                                    />
                                    <button
                                        class="bin-row"
                                        on:click=move |_| {
                                            on_toggle.run((vec![key.get_value()], !on.get_untracked()))
                                        }
                                    >
                                        <span class="bin-name">{r.title.clone()}</span>
                                        {r.sub.clone().map(|s| view! { <span class="bin-sub">{s}</span> })}
                                        <span class="bin-meta">{r.meta.clone()}</span>
                                    </button>
                                    <span class="chat-actions">{actions.with_value(|a| a(r.clone()))}</span>
                                </li>
                            }
                        }
                    </For>
                </ul>
            </Show>
        </section>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_of_one_kind_lie_end_to_end_at_the_measured_height() {
        let starts = row_starts([0, 0, 0].into_iter(), &[40.0]);
        assert_eq!(starts, vec![0.0, 40.0, 80.0, 120.0]);
        assert_eq!(row_starts(std::iter::empty(), &[40.0]), vec![0.0], "an empty list has no height");
    }

    #[test]
    fn a_short_row_between_tall_ones_shifts_everything_after_it() {
        // A note (kind 0, 60px) with two conversation rows (kind 1, 24px) under
        // it, then another note.
        let starts = row_starts([0, 1, 1, 0].into_iter(), &[60.0, 24.0]);
        assert_eq!(starts, vec![0.0, 60.0, 84.0, 108.0, 168.0]);
    }

    #[test]
    fn a_kind_not_measured_yet_borrows_the_first_kinds_height() {
        let starts = row_starts([0, 2, 0].into_iter(), &[50.0]);
        assert_eq!(starts, vec![0.0, 50.0, 100.0, 150.0]);
        // With nothing measured at all there is still a guess to lay out by.
        assert_eq!(row_starts([5].into_iter(), &[]), vec![0.0, GUESS_ROW]);
    }

    #[test]
    fn the_window_is_the_rows_the_viewport_touches_plus_overscan() {
        // 100 rows of 10px.
        let starts = row_starts(std::iter::repeat(0).take(100), &[10.0]);
        // The viewport 300..400 touches rows 30..40.
        assert_eq!(rows_in_window(&starts, 300.0, 100.0), (30 - OVERSCAN, 40 + OVERSCAN));
        // At the top the overscan above is cut off.
        assert_eq!(rows_in_window(&starts, 0.0, 100.0), (0, 10 + OVERSCAN));
        // Past the bottom it is cut off at the list's end.
        assert_eq!(rows_in_window(&starts, 950.0, 400.0), (95 - OVERSCAN, 100));
        // A viewport that starts above the list shows from row 0.
        assert_eq!(rows_in_window(&starts, -30.0, 100.0).0, 0);
    }

    #[test]
    fn mixed_heights_move_the_window_by_pixels_not_by_row_count() {
        // Rows alternate 60px and 20px: 80px a pair, so row 2k starts at 80k.
        let starts = row_starts((0..100).map(|i| i % 2), &[60.0, 20.0]);
        assert_eq!(starts[2], 80.0);
        // 800px in is row 20; an 80px viewport reaches 880 = row 22's start,
        // which is not shown.
        let (first, last) = rows_in_window(&starts, 800.0, 80.0);
        assert_eq!((first, last), (20 - OVERSCAN, 22 + OVERSCAN));
        // The row holding the top edge is found even when the edge is mid-row.
        assert_eq!(rows_in_window(&starts, 830.0, 80.0).0, 20 - OVERSCAN, "row 20 spans 800..860");
        assert_eq!(rows_in_window(&starts, 870.0, 80.0).0, 21 - OVERSCAN, "row 21 spans 860..880");
    }
}
