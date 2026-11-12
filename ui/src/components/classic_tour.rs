//! The first start in classic: each side panel shows as an empty slot, and the
//! ribbon icon for what belongs there drags itself across and opens into it.
//! Shown once, so the ribbon reads as things to drag rather than only to click.
//! Was `ClassicTour.tsx`.
//!
//! The animation is drawn onto a layer of its own rather than being a state of
//! the panels: the panels are already on screen, laid out by the workspace, and
//! a tour that moved them would have to put them back.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::local::{on_cleanup, store, stored};

const KEY: &str = "aigraph-classic-tour";

/// One object property, set as the value it is: numbers stay numbers, so Web
/// Animations reads offsets and opacities as numbers rather than lengths.
fn property(target: &js_sys::Object, key: &str, value: &str) {
    let value = value.parse::<f64>().map_or_else(|_| JsValue::from_str(value), JsValue::from_f64);
    let _ = js_sys::Reflect::set(target, &JsValue::from_str(key), &value);
}

fn keyframe(props: &[(&str, &str)]) -> JsValue {
    let frame = js_sys::Object::new();
    for (key, value) in props {
        property(&frame, key, value);
    }
    frame.into()
}

fn options(props: &[(&str, &str)]) -> JsValue {
    let opts = js_sys::Object::new();
    for (key, value) in props {
        property(&opts, key, value);
    }
    opts.into()
}

/// `element.animate(frames, options)`. Called through reflection because this
/// is the only place in the app that animates by hand, and the whole
/// `Animation` surface is not worth a web-sys feature for one flourish.
fn animate(el: &web_sys::Element, frames: &js_sys::Array, opts: &JsValue) {
    let Some(animate) = js_sys::Reflect::get(el, &JsValue::from_str("animate"))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
    else {
        return;
    };
    let _ = animate.call2(el, frames.as_ref(), opts);
}

/// Whether the window asks for motion to be kept still.
fn reduced_motion() -> bool {
    let Some(match_media) = js_sys::Reflect::get(&window(), &JsValue::from_str("matchMedia"))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
    else {
        return false;
    };
    let Ok(list) = match_media.call1(&window(), &JsValue::from_str("(prefers-reduced-motion: reduce)"))
    else {
        return false;
    };
    js_sys::Reflect::get(&list, &JsValue::from_str("matches"))
        .ok()
        .and_then(|m| m.as_bool())
        .unwrap_or(false)
}

/// Draw the whole tour onto `root`, and take it all away again either when it
/// is finished or when the workspace that owns it goes.
fn play(root: &web_sys::Element, sides: [(&'static str, String); 2]) {
    let made: Rc<RefCell<Vec<web_sys::Element>>> = Rc::default();

    let place = {
        let (root, made) = (root.clone(), made.clone());
        move |class: &str, box_: &web_sys::DomRect| -> Option<web_sys::Element> {
            let el = document().create_element("div").ok()?;
            el.set_class_name(class);
            let _ = el.set_attribute(
                "style",
                &format!(
                    "left: {}px; top: {}px; width: {}px; height: {}px",
                    box_.left(),
                    box_.top(),
                    box_.width(),
                    box_.height(),
                ),
            );
            root.append_child(&el).ok()?;
            made.borrow_mut().push(el.clone());
            Some(el)
        }
    };

    // A beat for the panels to be laid out; then one slot and one ghost per
    // side, the second starting after the first has landed.
    let Some(start) = set_timeout_with_handle(
        move || {
            let doc = document();
            for (i, (side, place_name)) in sides.into_iter().enumerate() {
                let Some(panel) = doc
                    .query_selector(&format!("[data-side=\"{side}\"]"))
                    .ok()
                    .flatten()
                    .map(|el| el.get_bounding_client_rect())
                else {
                    continue;
                };
                let Some(button) = doc
                    .query_selector(&format!(".ribbon [data-place=\"{place_name}\"]"))
                    .ok()
                    .flatten()
                else {
                    continue;
                };
                let from = button.get_bounding_client_rect();
                let delay = 400.0 + i as f64 * 1500.0;

                let Some(slot) = place("tour-slot", &panel) else { continue };
                if let Ok(hint) = doc.create_element("span") {
                    hint.set_class_name("tour-hint");
                    hint.set_text_content(Some("Drag an icon here"));
                    let _ = slot.append_child(&hint);
                }
                let slot_frames = js_sys::Array::new();
                slot_frames.push(&keyframe(&[("opacity", "1")]));
                slot_frames.push(&keyframe(&[("opacity", "1")]));
                slot_frames.push(&keyframe(&[("opacity", "0")]));
                animate(
                    &slot,
                    &slot_frames,
                    &options(&[
                        ("duration", &format!("{}", delay + 1500.0)),
                        ("fill", "forwards"),
                    ]),
                );

                let Some(ghost) = place("tour-ghost", &from) else { continue };
                ghost.set_inner_html(&button.inner_html());
                let dx = panel.left() + panel.width() / 2.0 - (from.left() + from.width() / 2.0);
                let dy = panel.top() + panel.height() / 2.0 - (from.top() + from.height() / 2.0);
                let sx = panel.width() / from.width();
                let sy = panel.height() / from.height();
                let middle = format!("translate({dx}px,{dy}px)");
                let sized = format!("{middle} scale({sx},{sy})");
                let frames = js_sys::Array::new();
                frames.push(&keyframe(&[
                    ("transform", "translate(0,0) scale(1)"),
                    ("opacity", "0"),
                    ("offset", "0"),
                ]));
                frames.push(&keyframe(&[
                    ("transform", "translate(0,0) scale(1.15)"),
                    ("opacity", "1"),
                    ("offset", "0.1"),
                ]));
                frames.push(&keyframe(&[
                    ("transform", &format!("{middle} scale(1.15)")),
                    ("opacity", "1"),
                    ("offset", "0.55"),
                    ("easing", "ease-in-out"),
                ]));
                frames.push(&keyframe(&[
                    ("transform", &sized),
                    ("opacity", "0.9"),
                    ("offset", "0.85"),
                    ("easing", "ease-out"),
                ]));
                frames.push(&keyframe(&[
                    ("transform", &sized),
                    ("opacity", "0"),
                    ("offset", "1"),
                ]));
                animate(
                    &ghost,
                    &frames,
                    &options(&[
                        ("duration", "1600"),
                        ("delay", &format!("{delay}")),
                        ("fill", "both"),
                    ]),
                );
            }
        },
        Duration::from_millis(300),
    )
    .ok()
    else {
        return;
    };

    let end = set_timeout_with_handle(
        {
            let made = made.clone();
            move || {
                for el in made.borrow_mut().drain(..) {
                    el.remove();
                }
            }
        },
        Duration::from_millis(4200),
    )
    .ok();

    on_cleanup(move || {
        start.clear();
        if let Some(end) = end {
            end.clear();
        }
        for el in made.borrow_mut().drain(..) {
            el.remove();
        }
    });
}

/// `left` and `right` are what each side panel holds — the `sides` record the
/// React version took, as two arguments.
#[component]
pub fn ClassicTour(#[prop(into)] left: String, #[prop(into)] right: String) -> impl IntoView {
    let layer = NodeRef::<html::Div>::new();
    Effect::new(move |_| {
        let Some(root) = layer.get() else { return };
        if stored(KEY).as_deref() == Some("1") {
            return;
        }
        // Marked as seen before anything is drawn: a start that draws nothing,
        // or that cannot write to storage afterwards, should not run again.
        store(KEY, "1");
        if reduced_motion() {
            return;
        }
        play(&root, [("left", left.clone()), ("right", right.clone())]);
    });

    view! { <div node_ref=layer class="tour-layer" aria-hidden="true"></div> }
}
