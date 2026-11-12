//! What the model is doing, for anyone who wants to know. Was `Vitals.tsx`.
//!
//! A local model can spend a minute reading a long prompt before it writes a
//! word, and with nothing on screen that is indistinguishable from being hung.
//! This is the difference between "it is slow" and "it is broken", which are
//! the same picture without it.
//!
//! Off by default and out of the way. Open, it is the debug log's chart of
//! reasoning against output, with no words.

use leptos::prelude::*;

use crate::icons::{IconPlay, IconStop};
use crate::local::now_ms;
use crate::shared::hooks::interval_scoped;
use crate::shared::ideas::{wire_log, WireLog};
use crate::shared::settings::{embedded_status, start_embedded, stop_embedded, EmbeddedStatus};

/// Seconds of history the strip shows.
const STRIP: usize = 45;

/// One second of the wire, as the strip draws it.
struct Bar {
    at: f64,
    content: f64,
    reasoning: f64,
}

/// The last [`STRIP`] seconds, in order, with the tallest second among them —
/// which is what the bars are drawn as a share of. Seconds the log has not
/// filled in yet are drawn flat rather than left out, so the strip's width
/// never changes under the pointer.
fn strip(log: Option<&WireLog>, now: f64) -> (Vec<Bar>, f64) {
    let now_sec = (log.map_or(now, |l| l.now_ms) / 1000.0).floor();
    let bars = (0..STRIP)
        .map(|i| {
            let at = now_sec - STRIP as f64 + 1.0 + i as f64;
            match log.and_then(|l| l.seconds.iter().find(|b| b.at == at)) {
                Some(b) => Bar { at, content: b.content, reasoning: b.reasoning },
                None => Bar { at, content: 0.0, reasoning: 0.0 },
            }
        })
        .collect::<Vec<_>>();
    let peak = bars.iter().map(|b| b.content + b.reasoning).fold(1.0, f64::max);
    (bars, peak)
}

/// The debug log's chart stretched long and thin: what the model spent on
/// reasoning against what it spent on output, second by second.
///
/// The log is handed in rather than polled from here: the strip is only on
/// screen while the panel is open, and a poller living inside a view that is
/// built again on every toggle would leave the old one running.
fn wire_strip(log: RwSignal<Option<WireLog>>) -> impl IntoView {
    move || {
        let (bars, peak) = strip(log.get().as_ref(), now_ms());
        view! {
            <span class="vitals-strip">
                <span class="vitals-chart" aria-hidden="true">
                    {bars
                        .into_iter()
                        .map(|b| {
                            // Every tenth second is marked, so the strip visibly
                            // moves along even when nothing has come back.
                            let class = if b.at % 10.0 == 0.0 { "wire-col tick" } else { "wire-col" };
                            view! {
                                <span class=class>
                                    <span
                                        class="wire-bar reasoning"
                                        style:height=format!("{}%", (b.reasoning / peak) * 100.0)
                                    ></span>
                                    <span
                                        class="wire-bar content"
                                        style:height=format!("{}%", (b.content / peak) * 100.0)
                                    ></span>
                                </span>
                            }
                        })
                        .collect::<Vec<_>>()}
                </span>
            </span>
        }
    }
}

#[component]
pub fn Vitals(
    #[prop(optional, into)] on_changed: Option<Callback<()>>,
    /// Only the embedded model has an engine here to start and stop.
    #[prop(default = true)]
    embedded: bool,
    /// Draw just the engine switch or just the activity strip: "run" or
    /// "activity". Empty draws both.
    #[prop(optional, into)]
    only: String,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let engine = RwSignal::new(None::<EmbeddedStatus>);
    let busy = RwSignal::new(false);
    let running = move || engine.with(|e| e.as_ref().is_some_and(|e| e.running));
    let model_ready = move || engine.with(|e| e.as_ref().is_some_and(|e| e.model_ready));
    let show_run = embedded && only != "activity";

    // Whether the model is up is worth knowing wherever you are — it is the
    // difference between "slow" and "not running", and hunting for it in a tab
    // is the wrong moment to be navigating.
    if show_run {
        let check = move || {
            leptos::task::spawn_local(async move {
                if let Ok(s) = embedded_status().await {
                    let _ = engine.try_set(Some(s));
                }
            });
        };
        check();
        interval_scoped(4000, check);
    }

    // The strip is polled only while it is open, and only ever by one poller:
    // the handle is cleared before a new one is made, because a re-run of the
    // effect is not a new owner and would otherwise leave the last one
    // asking for the log every second for the life of the window.
    let log = RwSignal::new(None::<WireLog>);
    let poll = StoredValue::new(None::<IntervalHandle>);
    Effect::new(move |_| {
        if let Some(handle) = poll.get_value() {
            handle.clear();
            poll.set_value(None);
        }
        if !open.get() {
            return;
        }
        let tick = move || {
            leptos::task::spawn_local(async move {
                if let Ok(l) = wire_log().await {
                    let _ = log.try_set(Some(l));
                }
            });
        };
        tick();
        poll.set_value(
            set_interval_with_handle(tick, std::time::Duration::from_millis(1000)).ok(),
        );
    });
    crate::local::on_cleanup(move || {
        if let Some(Some(handle)) = poll.try_get_value() {
            handle.clear();
        }
    });

    let toggle = move || {
        busy.set(true);
        let was_running = running();
        leptos::task::spawn_local(async move {
            // A failure is left to the panel that owns this, which says why.
            if was_running {
                let _ = stop_embedded().await;
            } else {
                let _ = start_embedded(None).await;
            }
            if let Ok(s) = embedded_status().await {
                let _ = engine.try_set(Some(s));
            }
            if let Some(changed) = on_changed {
                changed.run(());
            }
            let _ = busy.try_set(false);
        });
    };

    let run = move || {
        show_run.then(|| {
            view! {
                <button
                    class=move || {
                        if busy.get() {
                            "status-toggle busy"
                        } else if running() {
                            "status-toggle on"
                        } else {
                            "status-toggle"
                        }
                    }
                    disabled=move || busy.get() || !model_ready()
                    data-tip=move || {
                        if running() {
                            "Stop the model and free the memory"
                        } else {
                            "Start the model"
                        }
                    }
                    on:click=move |_| toggle()
                >
                    {move || {
                        if busy.get() {
                            view! { <span class="spinner" aria-hidden="true"></span> }.into_any()
                        } else if running() {
                            view! { <IconStop /> }.into_any()
                        } else {
                            view! { <IconPlay /> }.into_any()
                        }
                    }}
                    {move || if busy.get() { "…" } else if running() { "running" } else { "stopped" }}
                </button>
            }
        })
    };

    move || {
        if only == "run" {
            return run().into_any();
        }
        if !open.get() {
            return view! {
                {run()}
                <button
                    class="status-toggle"
                    data-tip="Show what the model is doing right now — for working out why something is slow"
                    on:click=move |_| open.set(true)
                >
                    "show activity"
                </button>
            }
                .into_any();
        }
        view! {
            {run()}
            <button
                class="status-toggle on vitals"
                data-tip="Reasoning (gold) against output, last 45 seconds — click to hide"
                on:click=move |_| open.set(false)
            >
                {wire_strip(log)}
            </button>
        }
            .into_any()
    }
}
