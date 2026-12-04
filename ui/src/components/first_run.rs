//! The two questions worth asking before anything else. Was `FirstRun.tsx`.
//!
//! Both of these used to be discovered rather than offered: the model, by
//! noticing the chip at the top had gone red and going looking; the speech
//! download, by turning dictation on and finding out it needs half a gigabyte
//! first. Neither is a decision that gets easier for being met later, and both
//! are slow enough that starting them early is most of the help.
//!
//! It is a prompt, not a gate. Every question can be skipped, the app is behind
//! it the whole time, and nothing here has to be answered for the app to work.
//! It is shown once, and only when there is no model yet — someone who has been
//! using this for months does not need to be asked how they would like to
//! start.

use leptos::prelude::*;

use crate::components::kit::Sheet;
use crate::local::{storage, store};
use crate::shared::downloads::is_cancelled;
use crate::shared::settings::{
    get_settings, install_voice, voice_status, Download, VOICE_DOWNLOAD,
};
use crate::shared::small::{
    download_speech_model, speech_model_status, DownloadProgress, SPEECH_DOWNLOAD,
};
use crate::tauri::listen_scoped;

const KEY: &str = "aigraph-first-run";

/// Where a first answer sends the model picker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    Local,
    Cloud,
}

/// A size the backend did not give us must not become "NaNMB" on screen.
fn mb(n: f64, fallback: f64) -> f64 {
    if n.is_finite() {
        n
    } else {
        fallback
    }
}

/// Whether this is the first start — asked once, and only with no model set.
///
/// A machine that cannot remember anything is not asked at all: a prompt that
/// comes back on every launch is worse than never seeing it.
pub fn first_run_pending() -> bool {
    match storage() {
        Some(s) => s.get_item(KEY).ok().flatten().as_deref() != Some("1"),
        None => false,
    }
}

#[component]
pub fn FirstRun(
    /// Closed, with the side of the picker they chose, if they chose one. The
    /// picker opens after this rather than during: opening it on the answer put
    /// a second sheet straight over the question that had not been asked yet.
    on_done: Callback<Option<Source>>,
) -> impl IntoView {
    let step = RwSignal::new("model");
    let source = RwSignal::new(None::<Source>);
    let speech_here = RwSignal::new(false);
    let neural_here = RwSignal::new(false);
    let speech_mb = RwSignal::new(488.0);
    let voice_mb = RwSignal::new(78.0);
    let fetching = RwSignal::new(None::<DownloadProgress>);
    let busy = RwSignal::new(false);
    let failed = RwSignal::new(None::<String>);

    leptos::task::spawn_local(async move {
        if let Ok(s) = speech_model_status().await {
            let _ = speech_mb.try_set(mb(s.download_mb, 488.0));
            let _ = speech_here.try_set(s.installed);
        }
    });
    leptos::task::spawn_local(async move {
        if let Ok(v) = voice_status().await {
            let _ = voice_mb.try_set(mb(v.download_mb, 78.0));
            let _ = neural_here.try_set(v.installed);
        }
    });
    // Each report replaces the last, and both downloads report on their own
    // channel because they can be running at once.
    listen_scoped::<DownloadProgress>(SPEECH_DOWNLOAD, move |p| {
        let _ = fetching.try_set(Some(p));
    });
    listen_scoped::<Download>(VOICE_DOWNLOAD, move |p| {
        let _ = fetching.try_set(Some(DownloadProgress {
            what: p.what,
            received: p.received,
            total: p.total,
        }));
    });

    let done = move || {
        // A machine that will not keep this asks again next time, which is a
        // far smaller problem than refusing to open.
        store(KEY, "1");
        on_done.run(source.get_untracked());
    };

    // Both downloads, back to back: dictation is the big one, the voice is the
    // one that reads replies out. Asking about them separately would be two
    // questions about the same answer.
    let fetch_both = move || {
        busy.set(true);
        failed.set(None);
        leptos::task::spawn_local(async move {
            // Read before the first await; the sheet can close mid-download.
            let (have_speech, have_voice) = (speech_here.get_untracked(), neural_here.get_untracked());
            let outcome = async {
                if !have_speech {
                    download_speech_model().await?;
                }
                if !have_voice {
                    let wanted = get_settings()
                        .await
                        .ok()
                        .map(|s| s.voice_id)
                        .unwrap_or_else(|| "libritts_r".to_string());
                    install_voice(&wanted).await?;
                }
                Ok::<(), String>(())
            }
            .await;
            match outcome {
                Ok(()) => {
                    let _ = speech_here.try_set(true);
                    let _ = neural_here.try_set(true);
                }
                Err(e) if is_cancelled(&e) => {}
                Err(e) => {
                    let _ = failed.try_set(Some(e));
                }
            }
            let _ = busy.try_set(false);
            let _ = fetching.try_set(None);
        });
    };

    let pct = move || {
        fetching
            .get()
            .filter(|f| f.total > 0.0)
            .map(|f| ((f.received / f.total) * 100.0).min(100.0).round() as i64)
    };
    let progress = move || {
        fetching.with(|f| f.as_ref().map(|f| f.what.clone()).unwrap_or_else(|| "…".to_string()))
    };

    let model_step = move || {
        view! {
            <p class="blurb">
                "This app needs a model to talk to. It can be one running on this machine, or one in the cloud. You can change your mind whenever — this only decides which list you see first."
            </p>
            <div class="first-run-choices">
                <button
                    class="first-run-choice"
                    on:click=move |_| {
                        source.set(Some(Source::Local));
                        step.set("voice");
                    }
                >
                    <strong>"On this machine"</strong>
                    <span>
                        "Nothing leaves the computer and nothing costs anything. Needs a few gigabytes of download and a reasonably recent machine."
                    </span>
                </button>
                <button
                    class="first-run-choice"
                    on:click=move |_| {
                        source.set(Some(Source::Cloud));
                        step.set("voice");
                    }
                >
                    <strong>"In the cloud"</strong>
                    <span>
                        "Faster, and better at long conversations. Needs an API key, and what you say goes to whoever holds it."
                    </span>
                </button>
            </div>
            <button class="btn quiet first-run-skip" on:click=move |_| step.set("voice")>
                "I'll decide later"
            </button>
        }
        .into_any()
    };

    let voice_step = move || {
        let already = speech_here.get() && neural_here.get();
        view! {
            <p class="blurb">
                "You can talk to this instead of typing, and have replies read back. Both need files downloaded once — about "
                {move || speech_mb.get()} "MB to listen and " {move || voice_mb.get()}
                "MB to speak. Getting them now means they are there the first time you reach for the microphone, instead of a wait in the middle of a thought."
            </p>
            {if already {
                view! { <p class="blurb">"Both are already here. Nothing to do."</p> }.into_any()
            } else if busy.get() {
                view! {
                    <div class="first-run-progress">
                        <p class="blurb">
                            <span class="spinner" aria-hidden="true"></span>
                            " Downloading " {progress()}
                            {pct().map(|p| format!(" · {p}%"))}
                        </p>
                        <p class="blurb muted">
                            "You can carry on using the app — this keeps going behind it."
                        </p>
                    </div>
                }
                    .into_any()
            } else {
                view! {
                    <div class="first-run-choices">
                        <button class="first-run-choice" on:click=move |_| fetch_both()>
                            <strong>"Download them now"</strong>
                            <span>
                                "About " {move || speech_mb.get() + voice_mb.get()} "MB in all, once."
                            </span>
                        </button>
                        <button class="first-run-choice" on:click=move |_| done()>
                            <strong>"Not now"</strong>
                            <span>
                                "Typing works without any of this. Settings has it when you want it."
                            </span>
                        </button>
                    </div>
                }
                    .into_any()
            }}
            {move || failed.get().map(|e| view! { <p class="error">{e}</p> })}
            <button class="btn first-run-skip" on:click=move |_| done()>
                {move || if busy.get() { "Leave it running and get started" } else { "Done" }}
            </button>
        }
        .into_any()
    };

    view! {
        <Sheet size="mid" class="sheet-first-run" on_close=Callback::new(move |()| done())>
            <div class="sheet-head">
                <h2 class="sheet-title">
                    {move || {
                        if step.get() == "model" {
                            "Where should the thinking happen?"
                        } else {
                            "Talking and listening"
                        }
                    }}
                </h2>
            </div>
            <div class="sheet-body first-run">
                {move || if step.get() == "model" { model_step() } else { voice_step() }}
            </div>
        </Sheet>
    }
}
