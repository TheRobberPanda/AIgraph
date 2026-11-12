//! Call mode: the screen becomes a waveform and the keyboard goes away. Was
//! `Call.tsx`.
//!
//! A call is not a screen you read, so there is nothing on it to read. What it
//! has to show is that it is hearing you — which is the one thing a person
//! cannot tell about a microphone without being told, and the reason a silent
//! listening state feels broken.
//!
//! The wave is drawn rather than animated in CSS so it can respond to whether
//! anything is being said: three sine bands that flatten to a line in silence
//! and swell while you talk. No audio is analysed here — the backend's voice
//! detector already knows, and asking the browser for a second microphone
//! stream to draw a picture would be an unnecessary second open device.

use std::cell::RefCell;
use std::rc::Rc;

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::shared::escape::use_escape_layer;

#[component]
pub fn Call(
    /// The voice detector hears something right now.
    #[prop(into)]
    speaking: Signal<bool>,
    /// A reply is being generated or read out.
    #[prop(into)]
    thinking: Signal<bool>,
    #[prop(into)]
    status: Signal<String>,
    /// What has been transcribed and is waiting to go.
    #[prop(into)]
    heard: Signal<String>,
    /// Seconds left before it sends, or `None` when nothing is pending.
    #[prop(into)]
    sending_in: Signal<Option<f64>>,
    /// The full wait, so the ring knows what a full circle means.
    #[prop(into)]
    silence: Signal<f64>,
    /// How far the model has got, 0–1, or `None` when it cannot say.
    #[prop(into)]
    progress: Signal<Option<f64>>,
    /// A reply is being read out right now.
    #[prop(into)]
    talking: Signal<bool>,
    on_stop_talking: Callback<()>,
    /// Stop the countdown and keep listening.
    on_hold: Callback<()>,
    on_send_now: Callback<()>,
    on_hang_up: Callback<()>,
) -> impl IntoView {
    let wave_ref = NodeRef::<leptos::html::Canvas>::new();

    use_escape_layer(move || on_hang_up.run(()));

    Effect::new(move |_| {
        let Some(canvas) = wave_ref.get() else {
            return;
        };
        let Ok(Some(context)) = canvas.get_context("2d") else {
            return;
        };
        let Ok(context) = context.dyn_into::<web_sys::CanvasRenderingContext2d>() else {
            return;
        };
        let state = Rc::new(RefCell::new(Wave::new()));
        next_frame(canvas, context, speaking, thinking, state.clone());
        // A loop left running against a closing screen paints into a canvas
        // that is gone.
        crate::local::on_cleanup(move || {
            if let Some(handle) = state.borrow_mut().handle {
                handle.cancel();
            }
        });
    });

    view! {
        <div class="call">
            <canvas class="call-wave" node_ref=wave_ref></canvas>
            <div class="call-body">
                // What was heard, so a misheard sentence is visible before it
                // is sent rather than after it is answered.
                {move || {
                    let heard = heard.get();
                    (!heard.is_empty()).then(|| view! { <p class="call-heard">{heard}</p> })
                }}

                {move || {
                    if let Some(seconds) = sending_in.get() {
                        // The wait is the one thing here with an end you can
                        // see coming, so it gets a shape rather than a number
                        // counting down alone.
                        view! {
                            <div class="call-countdown">
                                <Ring seconds=seconds total=silence.get() />
                                <div class="row">
                                    <button class="btn" on:click=move |_| on_hold.run(())>
                                        "Wait — still thinking"
                                    </button>
                                    <button class="btn on" on:click=move |_| on_send_now.run(())>
                                        "Send now"
                                    </button>
                                </div>
                            </div>
                        }
                            .into_any()
                    } else {
                        view! { <p class="call-status">{move || status.get()}</p> }.into_any()
                    }
                }}

                {move || {
                    (thinking.get() && progress.get().is_some())
                        .then(|| {
                            let at = progress.get_untracked().unwrap_or_default() * 100.0;
                            let at = at.round();
                            view! {
                                <div class="call-progress">
                                    <div class="bar-track">
                                        <div class="bar-fill" style=format!("width: {at}%")></div>
                                    </div>
                                    <span class="row-meta">
                                        "reading what you said · " {at as i64} "%"
                                    </span>
                                </div>
                            }
                        })
                }}

                <div class="row call-actions">
                    // A way to send whenever something has been heard and
                    // nothing is on its way. In a call with the wait turned off
                    // there is no countdown to carry the button, and "held" used
                    // to leave the status saying "or send" with nothing to
                    // press.
                    {move || {
                        let waiting = !heard.get().is_empty()
                            && !thinking.get()
                            && sending_in.get().is_none();
                        waiting
                            .then(|| {
                                view! {
                                    <button class="btn on" on:click=move |_| on_send_now.run(())>
                                        "Send now"
                                    </button>
                                }
                            })
                    }}
                    // Only while there is something to stop. A dead button for
                    // the other ninety per cent of a call is worse than no
                    // button.
                    {move || {
                        talking
                            .get()
                            .then(|| {
                                view! {
                                    <button class="btn" on:click=move |_| on_stop_talking.run(())>
                                        "Stop talking"
                                    </button>
                                }
                            })
                    }}
                    <button class="btn call-end" on:click=move |_| on_hang_up.run(())>
                        "End"
                    </button>
                </div>
            </div>
        </div>
    }
}

/// The moving part of the drawing: how far the wave has swelled, when it last
/// moved, and the frame on the way.
struct Wave {
    level: f64,
    start: f64,
    last: f64,
    handle: Option<leptos::prelude::AnimationFrameRequestHandle>,
}

impl Wave {
    fn new() -> Self {
        let now = performance_now();
        Self { level: 0.0, start: now, last: now, handle: None }
    }
}

fn performance_now() -> f64 {
    window().performance().map_or(0.0, |p| p.now())
}

/// One frame of the wave, and the one after it.
///
/// A free function rather than a closure so it can schedule itself: every
/// frame hands the next one its own copy of the canvas and the state.
fn next_frame(
    canvas: web_sys::HtmlCanvasElement,
    context: web_sys::CanvasRenderingContext2d,
    speaking: Signal<bool>,
    thinking: Signal<bool>,
    state: Rc<RefCell<Wave>>,
) {
    let dpr = window().device_pixel_ratio();
    let w = f64::from(canvas.client_width());
    let h = f64::from(canvas.client_height());
    // Nothing to draw into yet. Without this the loop happily paints into a
    // zero-sized buffer and the screen stays the flat background colour, which
    // reads as a hung window rather than as a call.
    if w > 0.0 && h > 0.0 {
        if f64::from(canvas.width()) != w * dpr || f64::from(canvas.height()) != h * dpr {
            canvas.set_width((w * dpr) as u32);
            canvas.set_height((h * dpr) as u32);
        }
        let _ = context.set_transform(dpr, 0.0, 0.0, dpr, 0.0, 0.0);
        context.clear_rect(0.0, 0.0, w, h);

        let mut wave = state.borrow_mut();
        // The props can be disposed with the call screen while a frame is queued.
        let target = if speaking.try_get_untracked().unwrap_or(false) {
            1.0
        } else if thinking.try_get_untracked().unwrap_or(false) {
            0.45
        } else {
            0.08
        };
        // On the clock rather than per frame. `level += d * 0.08` every frame
        // settles two and a half times faster on a 165Hz display than on a 60Hz
        // one, which is the difference between a wave that grows and one that
        // snaps.
        let now = performance_now();
        let dt = ((now - wave.last) / 1000.0).min(0.1);
        wave.last = now;
        wave.level += (target - wave.level) * (1.0 - (1.0 - 0.08_f64).powf(dt * 60.0));

        let t = (now - wave.start) / 1000.0;
        let accent = accent_colour();
        let mid = h / 2.0;
        let amplitude = h * 0.17 * wave.level;

        for band in 0..3 {
            let band = f64::from(band);
            context.begin_path();
            let speed = 1.1 + band * 0.35;
            let phase = band * 1.9;
            let scale = 1.0 - band * 0.28;
            let mut x = 0.0;
            while x <= w {
                let p = x / w;
                // Tapered at both ends so the wave begins and ends at the
                // centre line rather than being cut off against the edge of
                // the window.
                let envelope = (std::f64::consts::PI * p).sin();
                let y = mid
                    + (p * 9.0 + t * speed + phase).sin()
                        * amplitude
                        * scale
                        * envelope
                        * (1.0 + 0.4 * (p * 3.3 - t * 0.7).sin());
                if x == 0.0 {
                    context.move_to(x, y);
                } else {
                    context.line_to(x, y);
                }
                x += 4.0;
            }
            context.set_stroke_style_str(&accent);
            context.set_global_alpha(0.75 - band * 0.22);
            context.set_line_width(2.5 - band * 0.6);
            context.stroke();
        }
        context.set_global_alpha(1.0);
    }

    let scheduled = leptos::prelude::request_animation_frame_with_handle({
        let canvas = canvas.clone();
        let context = context.clone();
        let state = state.clone();
        move || next_frame(canvas, context, speaking, thinking, state)
    });
    if let Ok(handle) = scheduled {
        state.borrow_mut().handle = Some(handle);
    }
}

/// The accent the interface is wearing, read from the document each frame — a
/// theme switched mid-call is felt on the next frame rather than the next call.
fn accent_colour() -> String {
    document()
        .document_element()
        .and_then(|el| window().get_computed_style(&el).ok().flatten())
        .and_then(|style| style.get_property_value("--accent").ok())
        .map(|accent| accent.trim().to_string())
        .filter(|accent| !accent.is_empty())
        .unwrap_or_else(|| "#e08659".to_string())
}

/// The seconds left before what you said is sent, drawn as a closing ring.
///
/// A number counting down reads as a deadline; a ring closing reads as a pause
/// running out, which is what it is. The number is there too, because "how long
/// exactly" is a fair question when the answer decides whether you get cut off.
#[component]
fn Ring(seconds: f64, total: f64) -> impl IntoView {
    let size = 62.0;
    let r = (size - 6.0) / 2.0;
    let circumference = 2.0 * std::f64::consts::PI * r;
    let offset = circumference * (1.0 - seconds.max(0.0) / total.max(0.1));
    view! {
        <div class="ring" role="timer" aria-label=format!("Sending in {} seconds", seconds.ceil())>
            <svg
                width=size
                height=size
                viewBox=format!("0 0 {size} {size}")
                aria-hidden="true"
            >
                <circle
                    cx=size / 2.0
                    cy=size / 2.0
                    r=r
                    fill="none"
                    stroke="var(--line)"
                    stroke-width="3"
                ></circle>
                <circle
                    cx=size / 2.0
                    cy=size / 2.0
                    r=r
                    fill="none"
                    stroke="var(--accent)"
                    stroke-width="3"
                    stroke-linecap="round"
                    stroke-dasharray=circumference
                    stroke-dashoffset=offset
                    transform=format!("rotate(-90 {} {})", size / 2.0, size / 2.0)
                ></circle>
            </svg>
            <span class="ring-count">{seconds.ceil() as i64}</span>
        </div>
    }
}
