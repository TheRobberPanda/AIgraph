//! The pieces every surface is built from: the sheet a file opens in, the
//! confirmation, the two-click button, the app's own dropdown, hints, the
//! tooltip and the passing notice. Was `Sheet.tsx`, `Confirm.tsx`,
//! `ArmedButton.tsx`, `Select.tsx`, `Hint.tsx`, `Tooltip.tsx`, `Notice.tsx`.

use std::time::Duration;

use leptos::ev;
use leptos::html;
use leptos::portal::Portal;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::icons::{IconCheck, IconClose, IconWarning};
use crate::local::{listen_dom, now_ms};
use crate::on_bus;
use crate::shared::escape::use_escape_layer;
use crate::shared::notice::{NoticeDetail, NOTICE};
use crate::shared::settings::setting;

/// A file opened over what you were doing, rather than instead of it.
///
/// The background darkens but stays visible: you have not left the map or
/// the list, you are reading something on top of it. Clicking the wash or
/// pressing Escape puts it away.
///
/// `depth` stacks one over another — an idea opened from a conversation's
/// file sits above that file rather than replacing it, so going back is
/// closing rather than navigating. `size` is "full" for a file you read
/// against the thing behind it, "mid" for a control panel that only needs
/// its own height.
#[component]
pub fn Sheet(
    on_close: Callback<()>,
    #[prop(default = 0)] depth: usize,
    #[prop(default = "full")] size: &'static str,
    /// An extra class on the sheet itself, for one that needs its own size.
    #[prop(optional, into)]
    class: String,
    children: ChildrenFn,
) -> impl IntoView {
    use_escape_layer(move || on_close.run(()));

    // Only a press that starts on the wash may close it. A click ends
    // wherever the button comes up, so selecting text that slipped past the
    // sheet's edge, or dragging out of it, closed the sheet on release.
    let down_on_wash = StoredValue::new(false);

    let overlay = if depth > 0 { "sheet-overlay stacked" } else { "sheet-overlay" };
    let mut sheet = String::from("sheet");
    if size == "mid" {
        sheet.push_str(" sheet-mid");
    }
    if !class.is_empty() {
        sheet.push(' ');
        sheet.push_str(&class);
    }
    // A stacked sheet is inset on every side rather than pushed down, so it
    // stays centred and still shows there is something behind it.
    let width = (depth > 0).then(|| format!("width: calc(min(72rem, 92vw) - {}rem)", depth * 3));

    // Rendered at the top of the document rather than where it was written:
    // a stacked sheet is written inside the sheet below it, which clips it.
    view! {
        <Portal>
            <div
                // The wash is only painted by the bottom layer. Stacked, each
                // one darkened the last and the whole window silted up.
                class=overlay
                style=format!("z-index: {}", 70 + depth * 2)
                on:mousedown=move |e: ev::MouseEvent| {
                    down_on_wash.set_value(e.target() == e.current_target());
                }
                on:click=move |e: ev::MouseEvent| {
                    if e.target() == e.current_target() && down_on_wash.get_value() {
                        on_close.run(());
                    }
                }
            >
                <div class=sheet.clone() style=width.clone() on:click=|e: ev::MouseEvent| e.stop_propagation()>
                    {children()}
                </div>
            </div>
        </Portal>
    }
}

/// An in-app confirmation, replacing the browser's own dialog — which
/// renders outside the window chrome and looks like it belongs to a
/// different app.
#[component]
pub fn Confirm(
    #[prop(into)] title: Signal<String>,
    #[prop(optional)] danger: bool,
    /// Enter does not confirm; the button has to be pressed.
    #[prop(optional)]
    no_enter: bool,
    on_confirm: Callback<()>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    use_escape_layer(move || on_cancel.run(()));
    let confirm = NodeRef::<html::Button>::new();
    if !no_enter {
        let doc: web_sys::EventTarget = document().into();
        listen_dom(&doc, "keydown", None, move |e| {
            if e.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|k| k.key() == "Enter") {
                on_confirm.run(());
            }
        });
        Effect::new(move |_| {
            if let Some(b) = confirm.get() {
                let _ = b.focus();
            }
        });
    }
    // `clear`: a question and two buttons does not need the window dimmed
    // and blurred behind it — over the chat that read as the conversation
    // being taken away, for a question about one message in it.
    view! {
        <div class="modal-overlay clear" on:click=move |_| on_cancel.run(())>
            <div class="modal confirm" on:click=|e: ev::MouseEvent| e.stop_propagation()>
                <p>{title}</p>
                <div class="modal-actions">
                    <button class="btn" on:click=move |_| on_cancel.run(())>
                        "Cancel"
                    </button>
                    <button
                        node_ref=confirm
                        class=if danger { "btn danger" } else { "btn on" }
                        on:click=move |_| on_confirm.run(())
                    >
                        "Confirm"
                    </button>
                </div>
            </div>
        </div>
    }
}

/// Three questions before anything is destroyed for good.
///
/// Only the bin can destroy, and it asks three times, each question harder
/// to say yes to by accident than the last. Enter does not answer any of
/// them: a key held or pressed three times is not three decisions.
///
/// `what` is what is about to go, as a phrase — “3 items”, “the
/// conversation “X””.
#[component]
pub fn ConfirmThrice(
    #[prop(into)] what: String,
    on_confirm: Callback<()>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let step = RwSignal::new(0usize);
    let title = Signal::derive(move || {
        let asked = match step.get() {
            0 => format!("Delete {what} for good?"),
            1 => format!("Are you sure? Once deleted, {what} cannot be restored."),
            _ => format!("Last chance — {what} will be destroyed permanently. Delete?"),
        };
        format!("{asked} ({} of 3)", step.get() + 1)
    });
    let next = Callback::new(move |()| {
        if step.get_untracked() < 2 {
            step.update(|s| *s += 1);
        } else {
            on_confirm.run(());
        }
    });
    view! { <Confirm title=title danger=true no_enter=true on_cancel=on_cancel on_confirm=next /> }
}

/// An icon button that takes two clicks: the first arms it — the icon turns
/// into a check on the accent colour, or an X on red with `danger` — the
/// second does it. Moving away disarms it. With `once`, one click does it.
#[component]
pub fn ArmedButton(
    #[prop(into)] tip: Signal<String>,
    on_fire: Callback<()>,
    #[prop(optional)] once: bool,
    #[prop(optional)] danger: bool,
    children: ChildrenFn,
) -> impl IntoView {
    let armed = RwSignal::new(false);
    view! {
        <button
            class=move || match (armed.get(), danger) {
                (true, true) => "icon-btn armed-btn danger",
                (true, false) => "icon-btn armed-btn",
                _ => "icon-btn",
            }
            data-tip=tip
            on:click=move |e: ev::MouseEvent| {
                e.stop_propagation();
                if !once && !armed.get_untracked() {
                    armed.set(true);
                    return;
                }
                armed.set(false);
                on_fire.run(());
            }
            on:mouseleave=move |_| armed.set(false)
        >
            {move || {
                if !armed.get() {
                    children().into_any()
                } else if danger {
                    view! { <IconClose /> }.into_any()
                } else {
                    view! { <IconCheck /> }.into_any()
                }
            }}
        </button>
    }
}

/// The warning from `notify` or `warn`. A plain one is gone once its
/// animation ends; a sticky one stays until clicked.
#[component]
pub fn Notice() -> impl IntoView {
    // The time is carried so the same words said twice still redraw, which
    // restarts the fade.
    let notice = RwSignal::new(None::<(NoticeDetail, f64)>);
    on_bus!(NOTICE, move |n: NoticeDetail| {
        let _ = notice.try_set(Some((n, now_ms())));
    });
    move || {
        notice.get().map(|(n, _)| {
            if n.sticky {
                view! {
                    <button
                        class="notice-warn sticky"
                        role="alert"
                        data-tip="Click to close"
                        on:click=move |_| notice.set(None)
                    >
                        <IconWarning attr:aria-hidden="true" />
                        <span>{n.text}</span>
                    </button>
                }
                .into_any()
            } else {
                view! {
                    <div class="notice-warn" role="status" on:animationend=move |_| notice.set(None)>
                        {n.text}
                    </div>
                }
                .into_any()
            }
        })
    }
}

/// Whether explanations belong on the page or under a mark.
///
/// `None` until the setting is known: showing a paragraph and then taking
/// it away is worse than a beat of nothing.
pub fn use_inline_explanations() -> Memo<Option<bool>> {
    setting(|s| s.show_explanations)
}

/// An explanation, on the page or one hover away.
///
/// The app explained itself in paragraphs beside almost every control. Read
/// once they stop being help and become furniture. So by default the words
/// move under a small mark, and the page is the controls. Nothing is
/// deleted: turning "Explain things on the page" back on in Settings puts
/// every one of them back exactly where it was.
#[component]
pub fn Hint(children: ChildrenFn) -> impl IntoView {
    let inline = use_inline_explanations();
    move || match inline.get() {
        None => ().into_any(),
        Some(true) => view! { <p class="blurb">{children()}</p> }.into_any(),
        Some(false) => {
            let children = children.clone();
            view! { <Mark>{children()}</Mark> }.into_any()
        }
    }
}

/// The mark itself, with its explanation folded under it.
#[component]
pub fn Mark(children: Children) -> impl IntoView {
    view! {
        <span class="hint">
            <span class="hint-mark" tabindex="0" role="note" aria-label="What this means">
                "?"
            </span>
            <span class="hint-body">{children()}</span>
        </span>
    }
}

/// A settings heading, and the explanation that belongs to it.
///
/// The mark goes *inside* the heading, beside the name it explains. With
/// explanations turned back on the heading cannot hold the paragraph, so it
/// goes back to a blurb underneath, which is where it was to begin with.
#[component]
pub fn Section(
    /// What it means. Omitted where the name is the whole explanation.
    #[prop(optional, into)]
    hint: Option<ViewFn>,
    /// The heading itself.
    children: Children,
) -> impl IntoView {
    let inline = use_inline_explanations();
    let (in_heading, below) = (hint.clone(), hint);
    view! {
        <h3 class="section">
            {children()}
            {move || {
                let hint = in_heading.clone()?;
                (inline.get() == Some(false)).then(|| view! { <Mark>{hint.run()}</Mark> })
            }}
        </h3>
        {move || {
            let hint = below.clone()?;
            (inline.get() == Some(true)).then(|| view! { <p class="blurb">{hint.run()}</p> })
        }}
    }
}

#[derive(Clone, PartialEq)]
struct Tip {
    text: String,
    x: f64,
    y: f64,
    above: bool,
    /// Right edge of the target, when the hint should grow leftward from it.
    end_at: Option<f64>,
}

fn viewport() -> (f64, f64) {
    let w = window();
    (
        w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
        w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0),
    )
}

/// One tooltip for the whole app, positioned against the viewport.
///
/// It used to be a `::after` on the element itself, which worked until the
/// element sat inside something with `overflow: hidden` — every workspace
/// panel, every scrolling list — and then the hint was clipped at that box's
/// edge. A pseudo-element cannot escape an ancestor's overflow; only a
/// separate element can.
///
/// Driven by delegation rather than per-component wiring, so anything
/// anywhere gets a hint just by carrying `data-tip`.
#[component]
pub fn Tooltip() -> impl IntoView {
    let tip = RwSignal::new(None::<Tip>);
    let node = NodeRef::<html::Div>::new();
    let timer = StoredValue::new(None::<TimeoutHandle>);
    let clear_timer = move || {
        // Also runs from timers and listeners that can outlive the component.
        if let Some(Some(t)) = timer.try_get_value() {
            t.clear();
            let _ = timer.try_set_value(None);
        }
    };

    // The anchor position only knows where the target is, not how wide the
    // hint ends up — so a hint on a button near the right edge opened past
    // the screen. Once it is in the DOM its real width is known, and it is
    // slid back inside.
    Effect::new(move |_| {
        let Some(now) = tip.get() else { return };
        let Some(el) = node.get() else { return };
        let width = f64::from(el.offset_width());
        // A target on the right half is usually beside a scrollbar, and a
        // hint growing rightward from it opened under that scrollbar. Grown
        // leftward from the target's right edge it stays clear.
        if let Some(end) = now.end_at {
            tip.set(Some(Tip { x: (end - width).max(8.0), end_at: None, ..now }));
            return;
        }
        let max = viewport().0 - 8.0;
        if now.x + width > max {
            let x = (max - width).max(8.0);
            if x != now.x {
                tip.set(Some(Tip { x, ..now }));
            }
        }
    });

    let show = move |target: web_sys::Element| {
        let Some(text) = target.get_attribute("data-tip").filter(|t| !t.is_empty()) else { return };
        let r = target.get_bounding_client_rect();
        let (width, height) = viewport();
        // Below by default; above when there isn't room.
        let above = r.bottom() + 44.0 > height;
        let _ = tip.try_set(Some(Tip {
            text,
            x: r.left().max(8.0).min(width - 8.0),
            y: if above { r.top() - 8.0 } else { r.bottom() + 8.0 },
            above,
            end_at: (r.left() > width / 2.0).then(|| r.right().min(width - 8.0)),
        }));
    };
    let hide = move || {
        clear_timer();
        if tip.try_get_untracked().is_some_and(|t| t.is_some()) {
            let _ = tip.try_set(None);
        }
    };

    let doc: web_sys::EventTarget = document().into();
    let win: web_sys::EventTarget = window().into();
    listen_dom(&doc, "mouseover", None, move |e| {
        // Element, not HtmlElement, so SVG parts (the fork map) get hints too.
        let target = e
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| el.closest("[data-tip]").ok().flatten());
        clear_timer();
        match target {
            None => hide(),
            // A short delay so sweeping the pointer across a toolbar doesn't
            // strobe.
            Some(target) => {
                let _ = timer.try_set_value(
                    set_timeout_with_handle(move || show(target), Duration::from_millis(260)).ok(),
                );
            }
        }
    });
    listen_dom(&doc, "mousedown", None, move |_| hide());
    listen_dom(&win, "blur", None, move |_| hide());
    // Scroll does not bubble, so it is caught on the way down.
    {
        use wasm_bindgen::closure::Closure;
        let on_scroll = Closure::<dyn FnMut()>::new(hide);
        let f: js_sys::Function = on_scroll.as_ref().clone().unchecked_into();
        let _ = win.add_event_listener_with_callback_and_bool("scroll", &f, true);
        crate::local::on_cleanup(move || {
            let _ = window().remove_event_listener_with_callback_and_bool("scroll", &f, true);
            drop(on_scroll);
        });
    }
    on_cleanup(clear_timer);

    move || {
        tip.get().map(|t| {
            view! {
                <div
                    node_ref=node
                    class="tip"
                    role="tooltip"
                    style:left=format!("{}px", t.x)
                    style:top=format!("{}px", t.y)
                    style:transform=t.above.then_some("translateY(-100%)")
                >
                    {t.text}
                </div>
            }
        })
    }
}

/// One choice in a [`Select`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectOption {
    pub value: String,
    pub label: String,
    /// Shown to the right, quieter — a count, a date.
    pub meta: Option<String>,
    /// A dot in the app's own subject colour.
    pub color: Option<String>,
}

impl SelectOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self { value: value.into(), label: label.into(), ..Default::default() }
    }
}

fn swatch(color: Option<String>) -> impl IntoView {
    color.map(|c| view! { <i class="tag-swatch" style=format!("--tag-color: {c}") aria-hidden="true"></i> })
}

/// A dropdown drawn by the app.
///
/// A native `<select>` opens the operating system's own list, which on
/// Linux arrives with a different typeface, corner radius and highlight
/// colour than everything around it. This one is styled like the rest of
/// the app and can carry a colour swatch, which a native option cannot.
#[component]
pub fn Select(
    #[prop(into)] value: Signal<String>,
    #[prop(into)] options: Signal<Vec<SelectOption>>,
    on_change: Callback<String>,
    #[prop(optional, into)] placeholder: Option<String>,
    #[prop(optional, into)] tip: Option<String>,
    /// A leading icon, drawn before the chosen label (e.g. a folder).
    #[prop(optional, into)]
    icon: Option<ViewFn>,
    #[prop(optional, into)] class: String,
    #[prop(optional, into)] disabled: Signal<bool>,
    /// Accessible name for the button.
    #[prop(optional, into)]
    label: Option<String>,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let root = NodeRef::<html::Div>::new();
    let chosen = Memo::new(move |_| {
        let v = value.get();
        options.with(|o| o.iter().find(|o| o.value == v).cloned())
    });

    Effect::new(move |_| {
        if !open.get() {
            return;
        }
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
        listen_dom(&doc, "keydown", None, move |e| {
            if e.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|k| k.key() == "Escape") {
                let _ = open.try_set(false);
            }
        });
    });

    let placeholder = placeholder.unwrap_or_else(|| "Choose".to_string());
    view! {
        <div class=if class.is_empty() { "pick".to_string() } else { format!("pick {class}") } node_ref=root>
            <button
                type="button"
                class=move || if open.get() { "pick-head open" } else { "pick-head" }
                disabled=disabled
                aria-label=label
                data-tip=tip
                aria-haspopup="listbox"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|o| *o = !*o)
            >
                {move || swatch(chosen.get().and_then(|c| c.color))}
                {icon.map(|icon| view! { <span class="pick-icon" aria-hidden="true">{icon.run()}</span> })}
                <span class="pick-label">
                    {move || chosen.get().map_or_else(|| placeholder.clone(), |c| c.label)}
                </span>
                <span class="pick-caret" aria-hidden="true"></span>
            </button>

            <Show when=move || open.get()>
                <ul class="pick-list" role="listbox">
                    <For each=move || options.get() key=|o| o.value.clone() let:o>
                        {
                            let picked = o.value.clone();
                            let mine = o.value.clone();
                            let is_on = Signal::derive(move || value.get() == mine);
                            view! {
                                <li>
                                    <button
                                        type="button"
                                        class=move || if is_on.get() { "pick-option on" } else { "pick-option" }
                                        role="option"
                                        aria-selected=move || is_on.get().to_string()
                                        on:click=move |_| {
                                            on_change.run(picked.clone());
                                            open.set(false);
                                        }
                                    >
                                        {swatch(o.color.clone())}
                                        <span class="pick-label">{o.label.clone()}</span>
                                        {o.meta.clone().map(|m| view! { <span class="row-meta">{m}</span> })}
                                    </button>
                                </li>
                            }
                        }
                    </For>
                </ul>
            </Show>
        </div>
    }
}
