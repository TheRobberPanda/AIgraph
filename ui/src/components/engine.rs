//! The thing that runs a model, as opposed to the model itself. Was `Engine.tsx`.
//!
//! Here rather than beside the model: which build of llama.cpp is installed is
//! a question you answer once, and having it in front of someone choosing a
//! model every time made a two-line decision look like a ten-line one.

use std::future::Future;
use std::pin::Pin;

use leptos::prelude::*;

use crate::shared::downloads::is_cancelled;
use crate::shared::settings::{
    embedded_status, install_llama_server, set_engine_flavour, setup_cuda, Download,
    EmbeddedStatus, SERVER_DOWNLOAD,
};
use crate::tauri::listen_scoped;

/// Installing a build and setting up CUDA report progress on the same busy
/// flag and end the same way, so each is handed over as one future.
type Job = Pin<Box<dyn Future<Output = Result<(), String>>>>;

/// How a flavour is named on its button.
fn flavour_name(flavour: &str) -> &'static str {
    match flavour {
        "cuda" => "CUDA",
        "vulkan" => "Vulkan",
        _ => "CPU",
    }
}

/// What a flavour is good for, under the pointer.
fn flavour_tip(flavour: &str) -> &'static str {
    match flavour {
        "cuda" => "Nvidia, fastest",
        "vulkan" => "GPU on any vendor",
        _ => "No GPU needed",
    }
}

/// What the bar says while an install runs: the toolkit and the build name
/// themselves, a download says how far along it is.
fn busy_text(busy: &str, fetching: Option<&Download>, pct: Option<i64>) -> String {
    let what = fetching.map(|f| f.what.as_str());
    match (busy, what) {
        ("cuda", Some("toolkit")) => {
            "Installing the CUDA toolkit — approve the password prompt".to_string()
        }
        ("cuda", Some("compiling")) => {
            "Compiling the CUDA build — this takes a few minutes".to_string()
        }
        _ => {
            // Vulkan is "the GPU build" in this sentence: which vendor's API it
            // speaks is the button's business.
            let build = match busy {
                "vulkan" => "GPU",
                "cuda" => "CUDA",
                _ => "CPU",
            };
            match pct {
                Some(p) => format!("Fetching the {build} build — {p}%"),
                None => format!("Fetching the {build} build…"),
            }
        }
    }
}

/// The figure at the far right of the busy row.
fn busy_meta(busy: &str, fetching: Option<&Download>) -> String {
    let what = fetching.map(|f| f.what.as_str());
    match (busy, what) {
        ("cuda", Some("toolkit")) => "installing".to_string(),
        ("cuda", Some("compiling")) => "building".to_string(),
        _ => match fetching {
            Some(f) => format!("{:.0} MB", f.received / 1e6),
            None => "starting".to_string(),
        },
    }
}

/// Re-read what is installed, then let the model list refetch. Every button
/// here ends this way; only the command before it differs.
async fn reread(
    status: RwSignal<Option<EmbeddedStatus>>,
    on_changed: Option<Callback<()>>,
) -> Result<(), String> {
    let found = embedded_status().await?;
    let _ = status.try_set(Some(found));
    if let Some(cb) = on_changed {
        // The panel can be gone by the time an install finishes.
        let _ = cb.try_run(());
    }
    Ok(())
}

/// Which build of llama.cpp runs a model here, and how to get another.
#[component]
pub fn Engine(
    /// Told after anything changed, so the model list can re-read what is
    /// installed.
    #[prop(optional, into)]
    on_changed: Option<Callback<()>>,
) -> impl IntoView {
    let status = RwSignal::new(None::<EmbeddedStatus>);
    // The flavour being installed, switched or set up. Every button sits
    // disabled while one runs.
    let busy = RwSignal::new(None::<String>);
    let fetching = RwSignal::new(None::<Download>);
    let error = RwSignal::new(None::<String>);

    leptos::task::spawn_local(async move {
        if let Ok(s) = embedded_status().await {
            let _ = status.try_set(Some(s));
        }
    });
    // Each report replaces the last: the bar shows the latest count, not a
    // running total.
    listen_scoped::<Download>(SERVER_DOWNLOAD, move |d| {
        let _ = fetching.try_set(Some(d));
    });

    let progress = move || {
        fetching
            .get()
            .filter(|f| f.total > 0.0)
            .map(|f| ((f.received / f.total) * 100.0).round().min(100.0) as i64)
    };

    let install = move |flavour: &'static str, job: Job| {
        busy.set(Some(flavour.to_string()));
        fetching.set(None);
        error.set(None);
        leptos::task::spawn_local(async move {
            let result = match job.await {
                Ok(()) => reread(status, on_changed).await,
                Err(e) => Err(e),
            };
            if let Err(e) = result {
                if !is_cancelled(&e) {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = busy.try_set(None);
            let _ = fetching.try_set(None);
        });
    };

    // Switching does not touch `fetching`: the progress bar is not on screen
    // for it, and a leftover count belonged to a download that has finished.
    let choose_flavour = move |flavour: String| {
        busy.set(Some(flavour.clone()));
        error.set(None);
        leptos::task::spawn_local(async move {
            let result = match set_engine_flavour(&flavour).await {
                Ok(()) => reread(status, on_changed).await,
                Err(e) => Err(e),
            };
            if let Err(e) = result {
                let _ = error.try_set(Some(e));
            }
            let _ = busy.try_set(None);
        });
    };

    // "Reinstall" only ever appears once something is installed, hence the
    // same flag answering both.
    let installed = move || status.with(|s| s.as_ref().is_some_and(|s| s.server_ready));

    view! {
        {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

        // Shown whether or not one is installed already. It used to be an
        // alternative to the "ready" line, so pressing Reinstall — only ever
        // pressed when one *is* installed — showed nothing at all, and a
        // twenty-second download looked like a dead button.
        {move || {
            if let Some(b) = busy.get() {
                let downloading = fetching.get();
                let pct = progress();
                view! {
                    <div class="installing">
                        <div class="row">
                            <span class="spinner" aria-hidden="true"></span>
                            <span>{busy_text(&b, downloading.as_ref(), pct)}</span>
                            <span class="row-meta">{busy_meta(&b, downloading.as_ref())}</span>
                        </div>
                        <div class="bar-track">
                            <div
                                class=if pct.is_none() { "bar-fill idle" } else { "bar-fill" }
                                style=pct.map(|p| format!("width: {p}%"))
                            ></div>
                        </div>
                    </div>
                }
                    .into_any()
            } else if let Some(s) = status.get().filter(|s| s.server_ready) {
                view! {
                    <div class="row">
                        <span class="tag ready">
                            {s.server_build.clone().unwrap_or_else(|| "found on PATH".to_string())}
                        </span>
                        <span class="row-meta">{s.server_path.clone()}</span>
                    </div>
                    // More than one engine installed: pick which one runs.
                    // Switching stops a running server; the next start uses
                    // the choice.
                    {(s.flavours.len() > 1)
                        .then(|| {
                            let buttons: Vec<_> = s
                                .flavours
                                .iter()
                                .map(|flavour| {
                                    let mine = flavour.clone();
                                    let chosen = Signal::derive(move || {
                                        status
                                            .with(|s| {
                                                s
                                                    .as_ref()
                                                    .and_then(|s| s.flavour.clone())
                                                    .as_deref()
                                                    == Some(mine.as_str())
                                            })
                                    });
                                    let picked = flavour.clone();
                                    view! {
                                        <button
                                            type="button"
                                            class=move || {
                                                if chosen.get() { "seg-btn on" } else { "seg-btn" }
                                            }
                                            disabled=move || busy.get().is_some()
                                            data-tip=flavour_tip(flavour)
                                            on:click=move |_| choose_flavour(picked.clone())
                                        >
                                            {flavour_name(flavour)}
                                            {move || if chosen.get() { " ✓" } else { "" }}
                                        </button>
                                    }
                                })
                                .collect();
                            view! {
                                <div class="row">
                                    <span class="row-meta">"Engine"</span>
                                    <span class="seg">{buttons}</span>
                                </div>
                            }
                        })}
                }
                    .into_any()
            } else {
                view! { <p class="blurb">"No engine installed."</p> }.into_any()
            }
        }}

        <div class="row wrap">
            <button
                class=move || {
                    if busy.with(|b| b.as_deref() == Some("cpu")) { "btn busy" } else { "btn" }
                }
                disabled=move || busy.get().is_some()
                on:click=move |_| install("cpu", Box::pin(install_llama_server("cpu")))
            >
                {move || {
                    busy
                        .with(|b| b.as_deref() == Some("cpu"))
                        .then(|| view! { <span class="spinner" aria-hidden="true"></span> })
                }}
                {move || if installed() { "Reinstall CPU" } else { "Install CPU" }}
            </button>
            {move || {
                status
                    .with(|s| s.as_ref().is_some_and(|s| s.vulkan_available))
                    .then(|| {
                        view! {
                            <button
                                class=move || {
                                    if busy.with(|b| b.as_deref() == Some("vulkan")) {
                                        "btn busy"
                                    } else {
                                        "btn"
                                    }
                                }
                                disabled=move || busy.get().is_some()
                                on:click=move |_| {
                                    install("vulkan", Box::pin(install_llama_server("vulkan")))
                                }
                            >
                                {move || {
                                    busy
                                        .with(|b| b.as_deref() == Some("vulkan"))
                                        .then(|| {
                                            view! { <span class="spinner" aria-hidden="true"></span> }
                                        })
                                }}
                                {move || if installed() { "Reinstall Vulkan" } else { "Install Vulkan" }}
                            </button>
                        }
                    })
            }}
            {move || {
                status
                    .with(|s| s.as_ref().is_some_and(|s| s.cuda_available))
                    .then(|| {
                        view! {
                            <button
                                class=move || {
                                    if busy.with(|b| b.as_deref() == Some("cuda")) {
                                        "btn busy"
                                    } else {
                                        "btn"
                                    }
                                }
                                disabled=move || busy.get().is_some()
                                data-tip="Fastest on Nvidia. Builds here on Linux, downloads on Windows."
                                on:click=move |_| {
                                    install("cuda", Box::pin(install_llama_server("cuda")))
                                }
                            >
                                {move || {
                                    busy
                                        .with(|b| b.as_deref() == Some("cuda"))
                                        .then(|| {
                                            view! { <span class="spinner" aria-hidden="true"></span> }
                                        })
                                }}
                                {move || if installed() { "Reinstall CUDA" } else { "Install CUDA" }}
                            </button>
                        }
                    })
            }}
            {move || {
                status
                    .with(|s| s.as_ref().is_some_and(|s| s.cuda_setup_available))
                    .then(|| {
                        view! {
                            <button
                                class=move || {
                                    if busy.with(|b| b.as_deref() == Some("cuda")) {
                                        "btn busy"
                                    } else {
                                        "btn"
                                    }
                                }
                                disabled=move || busy.get().is_some()
                                data-tip="Installs the CUDA toolkit and cmake (asks for your password), then builds for this card."
                                on:click=move |_| install("cuda", Box::pin(setup_cuda()))
                            >
                                {move || {
                                    busy
                                        .with(|b| b.as_deref() == Some("cuda"))
                                        .then(|| {
                                            view! { <span class="spinner" aria-hidden="true"></span> }
                                        })
                                }}
                                "Set up CUDA"
                            </button>
                        }
                    })
            }}
        </div>

        {move || {
            status
                .with(|s| {
                    s
                        .as_ref()
                        .is_some_and(|s| {
                            s.vulkan_available && !s.cuda_available && !s.cuda_setup_available
                        })
                })
                .then(|| {
                    view! {
                        <p class="blurb">
                            "Vulkan runs on any GPU. CUDA is faster on Nvidia: install the CUDA toolkit and cmake to build it here. A "
                            <code>"llama-server"</code>
                            " on your PATH wins over both."
                        </p>
                    }
                })
        }}
        <p class="blurb">"Installs the latest llama.cpp build."</p>
    }
}
