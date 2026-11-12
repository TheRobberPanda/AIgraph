//! Push-to-think dictation. Was `Mic.tsx`.
//!
//! Speech goes into the composer, not into the conversation. Whisper-style
//! "speak and it sends" would make every transcription error an evidence error
//! — a quote attributed to you that you never said. Editing first is cheap and
//! removes the whole class of problem.

use std::cell::RefCell;
use std::rc::Rc;

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::icons::{IconChevron, IconMic};
use crate::local::on_cleanup;
use crate::shared::hooks::interval_scoped;
use crate::shared::small::{
    download_speech_model, on_dictation, speech_model_status, start_dictation, stop_dictation,
    DownloadProgress, SPEECH_DOWNLOAD,
};
use crate::tauri::{listen_scoped, Unlisten};

/// Choices offered in the timeout dropdown, in seconds. 0 is "never".
const TIMEOUTS: [f64; 6] = [30.0, 60.0, 120.0, 300.0, 600.0, 0.0];

fn timeout_label(seconds: f64) -> String {
    if seconds == 0.0 {
        "Never".to_string()
    } else if seconds < 60.0 {
        format!("{seconds}s")
    } else {
        format!("{} min", seconds / 60.0)
    }
}

/// Four states, not two. Opening the microphone and loading the recogniser
/// takes well over a second, and a button that shows nothing during that reads
/// as broken — you click again, which is worse than waiting.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Idle,
    Starting,
    Listening,
    Stopping,
}

#[component]
pub fn Mic(
    on_phrase: Callback<String>,
    /// Whether anything is being said right now, for whoever is drawing it.
    #[prop(optional)]
    on_speaking: Option<Callback<bool>>,
    /// Whether the box this mic feeds can take words yet. A signal rather
    /// than a snapshot: the mic outlives the load it is waiting on.
    #[prop(optional, into)]
    disabled: Signal<bool>,
    /// Seconds of silence before listening stops itself. 0 means never.
    #[prop(into)]
    timeout_seconds: Signal<f64>,
    on_timeout_change: Callback<f64>,
    /// Inside a text box: icon only, no timeout dropdown — the timeout comes
    /// from the shared setting, changed in the composer's own picker.
    #[prop(optional)]
    compact: bool,
) -> impl IntoView {
    let installed = RwSignal::new(None::<bool>);
    let download_mb = RwSignal::new(0.0);
    let downloading = RwSignal::new(None::<DownloadProgress>);
    let phase = RwSignal::new(Phase::Idle);
    let speaking = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let show_timeouts = RwSignal::new(false);
    let menu_ref = NodeRef::<leptos::html::Span>::new();
    // Seconds since the last time anything was heard, or since listening
    // started if nothing has been yet. Not a signal: it moves every second and
    // nothing on screen reads it.
    let quiet_for = StoredValue::new(0.0_f64);

    let active = Memo::new(move |_| phase.get() == Phase::Listening);
    let busy = Memo::new(move |_| matches!(phase.get(), Phase::Starting | Phase::Stopping));

    leptos::task::spawn_local(async move {
        match speech_model_status().await {
            Ok(s) => {
                let _ = installed.try_set(Some(s.installed));
                let _ = download_mb.try_set(s.download_mb);
            }
            Err(_) => {
                let _ = installed.try_set(Some(false));
            }
        }
    });

    // Held until the screen goes, so the events never need re-subscribing
    // mid-session; and so a task that lands after the unmount drops what it
    // subscribed instead of leaving three listeners behind.
    let held: Rc<RefCell<Vec<Unlisten>>> = Rc::new(RefCell::new(Vec::new()));
    {
        let held = held.clone();
        on_cleanup(move || held.borrow_mut().clear());
    }
    {
        let held = held.clone();
        leptos::task::spawn_local(async move {
            let subscribed = on_dictation(
                move |t: String| {
                    let _ = quiet_for.try_set_value(0.0);
                    on_phrase.run(t);
                },
                move |on: bool| {
                    if on {
                        let _ = quiet_for.try_set_value(0.0);
                    }
                    let _ = speaking.try_set(on);
                    if let Some(cb) = on_speaking {
                        cb.run(on);
                    }
                },
                move |e: String| {
                    let _ = error.try_set(Some(e));
                    let _ = phase.try_set(Phase::Idle);
                },
            )
            .await;
            if let Ok(subs) = subscribed {
                held.borrow_mut().extend(subs);
            }
        });
    }

    listen_scoped(SPEECH_DOWNLOAD, move |p: DownloadProgress| {
        let _ = downloading.try_set(Some(p));
    });

    // Never leave the microphone open behind a closing window.
    on_cleanup(move || {
        leptos::task::spawn_local(async {
            let _ = stop_dictation().await;
        });
    });

    // Stops listening after a stretch with nothing said, so an open mic left
    // behind by someone who got up records an empty room instead of forever.
    // Reset by any speech, and off entirely at 0.
    Effect::new(move |_| {
        if phase.get() != Phase::Listening {
            return;
        }
        quiet_for.set_value(0.0);
        interval_scoped(1000, move || {
            let _ = quiet_for.try_update_value(|q| *q += 1.0);
            let (Some(limit), Some(quiet)) =
                (timeout_seconds.try_get_untracked(), quiet_for.try_get_value())
            else {
                return;
            };
            if limit > 0.0 && quiet >= limit {
                leptos::task::spawn_local(async {
                    let _ = stop_dictation().await;
                });
                let _ = speaking.try_set(false);
                if let Some(cb) = on_speaking {
                    cb.run(false);
                }
                let _ = phase.try_set(Phase::Idle);
            }
        });
    });

    // Close the timeout dropdown when clicking elsewhere.
    Effect::new(move |_| {
        if !show_timeouts.get() {
            return;
        }
        let doc: web_sys::EventTarget = document().into();
        crate::local::listen_dom(&doc, "mousedown", None, move |e| {
            let inside = menu_ref.try_get_untracked().flatten().is_some_and(|menu| {
                e.target()
                    .and_then(|t| t.dyn_into::<web_sys::Node>().ok())
                    .is_some_and(|target| menu.contains(Some(&target)))
            });
            if !inside {
                let _ = show_timeouts.try_set(false);
            }
        });
    });

    let toggle = move || {
        if busy.get_untracked() {
            return;
        }
        error.set(None);
        // Set the visible state *before* awaiting, so the label and spinner
        // change on the click rather than when the backend gets round to
        // answering.
        if active.get_untracked() {
            phase.set(Phase::Stopping);
            leptos::task::spawn_local(async move {
                if let Err(e) = stop_dictation().await {
                    let _ = error.try_set(Some(e));
                }
                let _ = speaking.try_set(false);
                let _ = phase.try_set(Phase::Idle);
            });
            return;
        }
        phase.set(Phase::Starting);
        leptos::task::spawn_local(async move {
            match start_dictation().await {
                Ok(()) => {
                    let _ = phase.try_set(Phase::Listening);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                    let _ = phase.try_set(Phase::Idle);
                }
            }
        });
    };

    let get_model = move || {
        error.set(None);
        // Shown immediately at 0%, before the first progress event arrives —
        // the first chunk can be seconds away on a slow connection.
        downloading.set(Some(DownloadProgress {
            what: "speech model".to_string(),
            received: 0.0,
            total: download_mb.get_untracked() * 1e6,
        }));
        leptos::task::spawn_local(async move {
            match download_speech_model().await {
                Ok(()) => {
                    let _ = installed.try_set(Some(true));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = downloading.try_set(None);
        });
    };

    let tip = move || {
        if active.get() {
            if speaking.get() {
                "Hearing you — click to stop".to_string()
            } else {
                "Listening. Speak, or click to stop".to_string()
            }
        } else if phase.get() == Phase::Starting {
            "Loading the speech model…".to_string()
        } else if phase.get() == Phase::Stopping {
            "Stopping…".to_string()
        } else {
            "Dictate".to_string()
        }
    };

    let body = move || -> AnyView {
        let Some(ready) = installed.get() else {
            return ().into_any();
        };
        if let Some(p) = downloading.get() {
            let pct = if p.total > 0.0 {
                ((p.received / p.total) * 100.0).round().min(100.0)
            } else {
                0.0
            };
            return view! {
                <span class="mic-status">
                    "Downloading " {p.what.clone()} "… " {pct as i64} "%"
                </span>
            }
                .into_any();
        }
        if !ready {
            return view! {
                <button
                    class="btn"
                    on:click=move |_| get_model()
                    data-tip=format!("Downloads the speech model (about {}MB), once", download_mb.get())
                >
                    "Enable dictation"
                </button>
            }
                .into_any();
        }
        if compact {
            // No room for the status line or the timeout picker inside a text
            // box: errors and the state go on the hover instead.
            return view! {
                <button
                    type="button"
                    class=move || {
                        format!(
                            "btn mic compact{}{}",
                            if active.get() { " on" } else { "" },
                            if busy.get() { " busy" } else { "" },
                        )
                    }
                    on:click=move |_| toggle()
                    disabled=move || disabled.get()
                    data-tip=move || match error.get() {
                        Some(e) => format!("{} — {e}", tip()),
                        None => tip(),
                    }
                    aria-label=move || if active.get() { "Stop dictating" } else { "Dictate" }
                    aria-pressed=move || active.get().to_string()
                    aria-busy=move || busy.get().to_string()
                >
                    {move || {
                        if busy.get() {
                            view! { <span class="spinner" aria-hidden="true"></span> }.into_any()
                        } else {
                            view! {
                                <span
                                    class=move || {
                                        format!(
                                            "mic-dot{}{}",
                                            if active.get() { " rec" } else { "" },
                                            if speaking.get() { " live" } else { "" },
                                        )
                                    }
                                    aria-hidden="true"
                                ></span>
                            }
                                .into_any()
                        }
                    }}
                    <IconMic />
                </button>
            }
                .into_any();
        }
        view! {
            {move || error.get().map(|e| view! { <span class="mic-status error">{e}</span> })}
            <span class="idle-pick" node_ref=menu_ref>
                <button
                    type="button"
                    class=move || {
                        format!(
                            "btn mic{}{}",
                            if active.get() { " on" } else { "" },
                            if busy.get() { " busy" } else { "" },
                        )
                    }
                    on:click=move |_| toggle()
                    disabled=move || disabled.get()
                    data-tip=tip
                    aria-label=move || if active.get() { "Stop dictating" } else { "Dictate" }
                    aria-pressed=move || active.get().to_string()
                    aria-busy=move || busy.get().to_string()
                >
                    {move || {
                        if busy.get() {
                            view! { <span class="spinner" aria-hidden="true"></span> }.into_any()
                        } else {
                            view! {
                                <span
                                    class=move || {
                                        format!(
                                            "mic-dot{}{}",
                                            if active.get() { " rec" } else { "" },
                                            if speaking.get() { " live" } else { "" },
                                        )
                                    }
                                    aria-hidden="true"
                                ></span>
                            }
                                .into_any()
                        }
                    }}
                    <IconMic />
                </button>
                // How long a silent mic stays open. Its own small control, off
                // the side of the button that does the listening, so choosing
                // "never" doesn't require starting to dictate first.
                <button
                    type="button"
                    class="mic-caret"
                    aria-expanded=move || show_timeouts.get().to_string()
                    aria-label="Dictation timeout"
                    data-tip=move || {
                        format!("Stop listening after {} of silence", timeout_label(timeout_seconds.get()).to_lowercase())
                    }
                    on:click=move |e: web_sys::MouseEvent| {
                        e.stop_propagation();
                        show_timeouts.update(|v| *v = !*v);
                    }
                >
                    <IconChevron attr:class=move || if show_timeouts.get() { "flip" } else { "" } />
                </button>
                {move || {
                    show_timeouts
                        .get()
                        .then(|| {
                            view! {
                                <ul class="idle-list">
                                    {TIMEOUTS
                                        .iter()
                                        .map(|secs| {
                                            let secs = *secs;
                                            let chosen = move || timeout_seconds.get() == secs;
                                            view! {
                                                <li>
                                                    <button
                                                        type="button"
                                                        class=move || {
                                                            if chosen() { "pick-option on" } else { "pick-option" }
                                                        }
                                                        on:click=move |_| {
                                                            on_timeout_change.run(secs);
                                                            show_timeouts.set(false);
                                                        }
                                                    >
                                                        {timeout_label(secs)}
                                                    </button>
                                                </li>
                                            }
                                        })
                                        .collect::<Vec<_>>()}
                                </ul>
                            }
                        })
                }}
            </span>
        }
            .into_any()
    };

    view! { {body} }
}
