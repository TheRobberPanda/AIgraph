//! A microphone that lives inside one text box. Was `SpeakInto.tsx`.
//!
//! `Mic` is the composer's button: it carries a label, a silence-timeout menu
//! and a download offer, because that is the one place dictation is set up. A
//! box tucked beside an argument needs none of that furniture — it needs a
//! button the size of the box, and speech that lands in it.
//!
//! Without the speech model it is present and disabled, saying where to get
//! one. Not hidden: a control that is sometimes there and sometimes not reads
//! as a bug, and somebody who came here to say something out loud deserves an
//! answer rather than an absence. Not an offer to download half a gigabyte
//! either — that belongs on the composer and in Settings, not beside a
//! paragraph somebody is in the middle of writing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use leptos::prelude::*;

use crate::icons::IconMic;
use crate::local::on_cleanup;
use crate::shared::small::{on_dictation, speech_model_status, start_dictation, stop_dictation};
use crate::tauri::Unlisten;

#[component]
pub fn SpeakInto(
    /// One phrase, whole, on a silence boundary.
    on_phrase: Callback<String>,
    #[prop(optional)] disabled: bool,
) -> impl IntoView {
    let installed = RwSignal::new(false);
    // "idle" | "starting" | "listening" | "stopping".
    let phase = RwSignal::new("idle");
    let speaking = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let active = move || phase.get() == "listening";

    leptos::task::spawn_local(async move {
        if let Ok(s) = speech_model_status().await {
            let _ = installed.try_set(s.installed);
        }
    });

    // Kept for as long as this box is on screen; dropping them stops the
    // phrase, speaking and error events reaching a box that is gone.
    let held: Rc<RefCell<Vec<Unlisten>>> = Rc::default();
    let gone = Rc::new(Cell::new(false));
    {
        let (gone, held) = (gone.clone(), held.clone());
        on_cleanup(move || {
            gone.set(true);
            held.borrow_mut().clear();
        });
    }
    leptos::task::spawn_local(async move {
        let phrase = move |text: String| on_phrase.run(text);
        let live = move |on: bool| {
            let _ = speaking.try_set(on);
        };
        let failed = move |message: String| {
            let _ = error.try_set(Some(message));
            let _ = phase.try_set("idle");
        };
        if let Ok(subscriptions) = on_dictation(phrase, live, failed).await {
            // Subscribing is asynchronous, so the box can go first; then the
            // subscriptions are dropped the moment they arrive.
            if !gone.get() {
                *held.borrow_mut() = subscriptions;
            }
        }
    });

    // Leaving the microphone open after the box has gone is the one bug worth
    // being careful about here: nothing on screen would say it was listening.
    on_cleanup(move || {
        leptos::task::spawn_local(async {
            let _ = stop_dictation().await;
        });
    });

    let toggle = move || {
        error.set(None);
        if active() {
            phase.set("stopping");
            leptos::task::spawn_local(async move {
                let _ = stop_dictation().await;
                let _ = phase.try_set("idle");
            });
            return;
        }
        phase.set("starting");
        leptos::task::spawn_local(async move {
            match start_dictation().await {
                Ok(()) => {
                    let _ = phase.try_set("listening");
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                    let _ = phase.try_set("idle");
                }
            }
        });
    };

    let class = move || {
        let mut class = String::from("icon-btn speak-into");
        if active() {
            class.push_str(" on");
        }
        if speaking.get() {
            class.push_str(" live");
        }
        class
    };
    let tip = move || {
        if !installed.get() {
            return "Dictation needs the speech model — Settings › Voice & dictation".to_string();
        }
        if let Some(e) = error.get() {
            return e;
        }
        if active() {
            if speaking.get() {
                return "Hearing you — click to stop".to_string();
            }
            return "Listening".to_string();
        }
        "Say it instead".to_string()
    };

    view! {
        <button
            type="button"
            class=class
            disabled=move || {
                !installed.get()
                    || disabled
                    || phase.get() == "starting"
                    || phase.get() == "stopping"
            }
            aria-pressed=move || installed.get().then(|| active().to_string())
            data-tip=tip
            aria-label=move || if active() { "Stop dictating" } else { "Dictate" }
            on:click=move |_| toggle()
        >
            <IconMic />
        </button>
    }
}
