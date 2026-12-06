//! How the model the app runs itself is started. Was `Runtime.tsx`.
//!
//! Lives beside the model rather than in Settings: everything about a model —
//! which one, where it runs, how much of the machine it gets — is one subject,
//! and splitting it across two tabs meant answering half a question in each.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;

use leptos::prelude::*;

use crate::components::kit::{Select, SelectOption};
use crate::icons::{IconRewind, IconSliders, IconWarning};
use crate::shared::hooks::use_no_wheel;
use crate::shared::settings::{
    embedded_status, get_settings, reset_runtime, save_settings, EmbeddedStatus, Runtime, Settings,
    SETTINGS_CHANGED,
};
use crate::tauri::listen_scoped;

/// Slider stops rather than a free number. Context and batch move in powers of
/// two, and a slider that has to land on 8192 exactly is worse than one that
/// cannot miss.
const CONTEXTS: [f64; 8] =
    [2048.0, 4096.0, 8192.0, 16384.0, 32768.0, 65536.0, 131072.0, 262144.0];
const BATCHES: [f64; 7] = [64.0, 128.0, 256.0, 512.0, 1024.0, 2048.0, 4096.0];
const KV_TYPES: [&str; 3] = ["f16", "q8_0", "q4_0"];

/// Where a value sits on one of those ladders, for the slider that picks it.
fn stop(stops: &[f64], value: f64) -> f64 {
    stops.iter().position(|s| *s == value).unwrap_or(0) as f64
}

/// The same for a ladder of names.
fn stop_at(names: &[&str], value: &str) -> f64 {
    names.iter().position(|s| *s == value).unwrap_or(0) as f64
}

/// A token count in thousands, where it is one.
fn tokens(n: f64) -> String {
    if n >= 1024.0 {
        format!("{}K", n / 1024.0)
    } else {
        format!("{n}")
    }
}

/// The switches that make the most difference to how a model feels.
const SWITCHES: [(&str, &str, &str); 5] = [
    (
        "kv_cache_on_gpu",
        "KV cache on the GPU",
        "several GB at a large context — left in system memory, every token of it crosses the bus",
    ),
    (
        "kv_unified",
        "Unified KV cache",
        "one cache shared across slots instead of one each",
    ),
    ("flash_attention", "Flash attention", "fused kernels where the backend has them"),
    ("mlock", "Lock in RAM", "stops the OS paging the weights out"),
    ("keep_in_memory", "Keep loaded", "hold the weights between sessions instead of reloading"),
];

fn switched_on(r: &Runtime, key: &str) -> bool {
    match key {
        "kv_cache_on_gpu" => r.kv_cache_on_gpu,
        "kv_unified" => r.kv_unified,
        "flash_attention" => r.flash_attention,
        "mlock" => r.mlock,
        _ => r.keep_in_memory,
    }
}

fn flip(r: &mut Runtime, key: &str) {
    let flag = match key {
        "kv_cache_on_gpu" => &mut r.kv_cache_on_gpu,
        "kv_unified" => &mut r.kv_unified,
        "flash_attention" => &mut r.flash_attention,
        "mlock" => &mut r.mlock,
        _ => &mut r.keep_in_memory,
    };
    *flag = !*flag;
}

thread_local! {
    /// The settings the running model was started with. Kept outside the panel
    /// so closing and reopening the model list does not forget them; `None`
    /// while nothing is running.
    static APPLIED: RefCell<Option<Runtime>> = const { RefCell::new(None) };
}

/// Reloading is the model list's work — stopping and starting a model needs
/// which file it is, which this panel does not know — but it is this panel that
/// has to wait for it, and say so where it failed.
type Reload = Pin<Box<dyn Future<Output = Result<(), String>>>>;

/// One labelled slider with its value beside it.
#[component]
fn Slider(
    #[prop(into)] label: String,
    #[prop(optional, into)] hint: Option<String>,
    min: f64,
    #[prop(into)] max: Signal<f64>,
    step: f64,
    #[prop(into)] value: Signal<f64>,
    #[prop(into)] display: Signal<String>,
    on_input: Callback<f64>,
    on_commit: Callback<()>,
) -> impl IntoView {
    let node = use_no_wheel();
    view! {
        <div class="knob">
            <label class="knob-name">{label}</label>
            <input
                node_ref=node
                type="range"
                class="scale-slider"
                min=min
                max=move || max.get()
                step=step
                prop:value=move || value.get().to_string()
                // Moved live, saved on release: saving every frame of a drag
                // writes the settings file a hundred times for one decision.
                on:input=move |e| on_input.run(event_target_value(&e).parse().unwrap_or_default())
                on:mouseup=move |_| on_commit.run(())
                on:keyup=move |_| on_commit.run(())
                on:touchend=move |_| on_commit.run(())
            />
            <span class="knob-value">{display}</span>
            {hint.map(|h| view! { <span class="knob-hint">{h}</span> })}
        </div>
    }
}

/// How the model the app runs itself is started: how much of the card and the
/// machine it gets, and what its answers sound like.
#[component]
pub fn RuntimePanel(
    /// The model the app runs itself is up.
    #[prop(into)]
    running: Signal<bool>,
    /// Stop it and start it again, so it reads these settings.
    on_reload: Callback<(), Reload>,
    /// The longest context the model that will run was trained for, or 0 where
    /// that is not known. The slider stops there: asking for more only costs
    /// memory the model cannot use.
    #[prop(into)]
    max_context: Signal<f64>,
) -> impl IntoView {
    let settings = RwSignal::new(None::<Settings>);
    let reloading = RwSignal::new(false);
    let status = RwSignal::new(None::<EmbeddedStatus>);
    let error = RwSignal::new(None::<String>);
    let advanced = RwSignal::new(false);
    let resetting = RwSignal::new(false);
    // Logical cores the machine has. More threads than this only fight each
    // other.
    let cores = window().navigator().hardware_concurrency().max(1.0);

    leptos::task::spawn_local(async move {
        if let Ok(mut s) = get_settings().await {
            // A thread count saved on a bigger machine, or before the cap, is
            // pulled down to what this one has.
            if s.runtime.threads > cores {
                s.runtime.threads = cores;
            }
            let _ = settings.try_set(Some(s));
        }
    });
    leptos::task::spawn_local(async move {
        if let Ok(s) = embedded_status().await {
            let _ = status.try_set(Some(s));
        }
    });
    // Reasoning can also be switched on by the app, for a model that needs it.
    listen_scoped::<Settings>(SETTINGS_CHANGED, move |n| {
        let _ = settings.try_update(|cur| {
            if let Some(cur) = cur {
                cur.reasoning = n.reasoning;
                cur.reasoning_auto = n.reasoning_auto;
            }
        });
    });

    let persist = move |next: Settings| {
        leptos::task::spawn_local(async move {
            if let Err(e) = save_settings(&next).await {
                let _ = error.try_set(Some(e));
            }
        });
    };

    // Changing one runtime setting: write it into the copy on screen, and save
    // the whole of it unless a drag is still going.
    let patch = move |change: Box<dyn FnOnce(&mut Runtime)>, save: bool| {
        let Some(mut next) = settings.get_untracked() else { return };
        change(&mut next.runtime);
        settings.set(Some(next.clone()));
        if save {
            persist(next);
        }
    };
    let commit = move || {
        if let Some(next) = settings.get_untracked() {
            persist(next);
        }
    };

    // One runtime field, read through the settings signal so a change redraws
    // only the control that shows it.
    let num = move |pick: fn(&Runtime) -> f64| {
        Signal::derive(move || {
            settings.with(|s| s.as_ref().map(|s| pick(&s.runtime)).unwrap_or_default())
        })
    };
    let text = move |pick: fn(&Runtime) -> String| {
        Signal::derive(move || {
            settings.with(|s| s.as_ref().map(|s| pick(&s.runtime)).unwrap_or_default())
        })
    };
    let flag = move |pick: fn(&Settings) -> bool| {
        Signal::derive(move || settings.with(|s| s.as_ref().is_some_and(pick)))
    };
    let reasoning = flag(|s| s.reasoning);

    // The settings LM Studio uses for a model this size on a card this size,
    // which is a well-tested answer to a question this app should not make
    // anyone research. Everything except how many layers fit, which depends on
    // the card and is left where it is.
    let tune = move || {
        patch(
            Box::new(|r| {
                r.kv_cache_on_gpu = true;
                r.keep_in_memory = true;
                r.kv_unified = true;
                r.flash_attention = true;
                r.batch_size = 2048.0;
                r.ubatch_size = 512.0;
                r.parallel = 4.0;
            }),
            true,
        );
    };

    // Remembered when it is running, so a change afterwards can say it will not
    // be read until the next start.
    Effect::new(move |_| {
        let Some(now) = settings.get() else { return };
        let up = running.get();
        APPLIED.with(|a| {
            let mut a = a.borrow_mut();
            if !up {
                *a = None;
            } else if a.is_none() {
                *a = Some(now.runtime);
            }
        });
    });

    // Read only when the model starts: changed since, they do nothing yet.
    let stale = move || {
        running.get()
            && APPLIED.with(|a| {
                a.borrow()
                    .as_ref()
                    .is_some_and(|was| {
                        settings.with(|s| s.as_ref().is_some_and(|s| s.runtime != *was))
                    })
            })
    };

    let tuned = move || {
        settings.with(|s| {
            s.as_ref().is_some_and(|s| {
                let r = &s.runtime;
                r.kv_cache_on_gpu
                    && r.kv_unified
                    && r.flash_attention
                    && r.batch_size >= 2048.0
                    && r.parallel >= 4.0
            })
        })
    };

    // The trap: the CPU build ignores `-ngl` entirely, so the offload slider
    // reads as if the card is being used when nothing is. Prompt processing at
    // CPU speed is the symptom, and there is no way to tell from the slider.
    let cpu_offload = move || {
        let cpu_build = status.with(|st| {
            st.as_ref()
                .and_then(|st| st.server_build.as_deref())
                .is_some_and(|build| build.contains("cpu"))
        });
        cpu_build
            && settings.with(|s| s.as_ref().is_some_and(|s| s.runtime.gpu_layers > 0.0))
    };

    // The ladder up to what the model can hold: the stops at or below its
    // trained context, and never fewer than the first one.
    let top_stop = move || {
        let max = max_context.get();
        if max <= 0.0 {
            return (CONTEXTS.len() - 1) as f64;
        }
        CONTEXTS.iter().rposition(|c| *c <= max).unwrap_or(0) as f64
    };

    let no_engine = move || status.with(|s| s.as_ref().map_or(true, |s| !s.server_ready));

    let reload = move || {
        reloading.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            match on_reload.run(()).await {
                Ok(()) => {
                    // The model was started with these.
                    let now = settings.try_with(|s| s.as_ref().map(|s| s.runtime.clone())).flatten();
                    APPLIED.with(|a| *a.borrow_mut() = now);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = reloading.try_set(false);
        });
    };

    view! {
        // Everything below reads the settings as they stand, so the panel is
        // only on the page once they are known — an empty frame and then a
        // page of sliders is worse than a beat of nothing.
        <Show when=move || settings.get().is_some()>
            <section class="model-role">
                {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

                {move || {
                    stale()
                        .then(|| {
                            view! {
                                <div class="runtime-stale" role="alert">
                                    <IconWarning />
                                    <span>
                                        "Settings changed. The model reads them when it starts — reload it to use them."
                                    </span>
                                    <button
                                        class="btn on"
                                        disabled=move || reloading.get()
                                        on:click=move |_| reload()
                                    >
                                        {move || {
                                            reloading
                                                .get()
                                                .then(|| {
                                                    view! {
                                                        <span class="spinner" aria-hidden="true"></span>
                                                    }
                                                })
                                        }}
                                        {move || if reloading.get() { "Reloading…" } else { "Reload model" }}
                                    </button>
                                </div>
                            }
                        })
                }}

                {move || {
                    no_engine()
                        .then(|| {
                            view! {
                                <p class="blurb warn">
                                    "Nothing to run a model with yet. Install an engine in "
                                    <b>"Settings → Engine"</b>
                                    "."
                                </p>
                            }
                        })
                }}

                {move || {
                    cpu_offload()
                        .then(|| {
                            view! {
                                <p class="blurb warn">
                                    "This is the CPU build, so GPU offload does nothing — the slider says "
                                    {move || {
                                        settings
                                            .with(|s| {
                                                s
                                                    .as_ref()
                                                    .map(|s| s.runtime.gpu_layers)
                                                    .unwrap_or_default()
                                            })
                                    }}
                                    " layers and none of them are on the card. Install the GPU build to use it."
                                </p>
                            }
                        })
                }}

                {move || {
                    (!tuned())
                        .then(|| {
                            view! {
                                <p class="blurb">
                                    "These are not set for speed. Where the key/value cache lives and how big a batch is read at once are, together, usually the difference between a model that answers and one you wait for."
                                </p>
                                <button class="btn on" on:click=move |_| tune()>
                                    "Set them for speed"
                                </button>
                            }
                        })
                }}

                <div class="knobs">
                    <Slider
                        label="GPU offload"
                        hint="0 keeps everything on the CPU"
                        min=0.0
                        max=128.0
                        step=1.0
                        value=num(|r| r.gpu_layers)
                        display=Signal::derive(move || {
                            let layers = settings
                                .with(|s| {
                                    s.as_ref().map(|s| s.runtime.gpu_layers).unwrap_or_default()
                                });
                            if layers == 0.0 {
                                "CPU only".to_string()
                            } else {
                                format!("{layers} layers")
                            }
                        })
                        on_input=Callback::new(move |v| {
                            patch(Box::new(move |r: &mut Runtime| r.gpu_layers = v), false)
                        })
                        on_commit=Callback::new(move |()| commit())
                    />
                    <Slider
                        label="Context"
                        hint="how much it holds at once — costs memory"
                        min=0.0
                        max=Signal::derive(top_stop)
                        step=1.0
                        // A value saved for a bigger model shows as the biggest
                        // this one has; the server is started with no more
                        // than that either way.
                        value=Signal::derive(move || {
                            settings
                                .with(|s| {
                                    s
                                        .as_ref()
                                        .map(|s| stop(&CONTEXTS, s.runtime.context_length))
                                        .unwrap_or_default()
                                })
                                .min(top_stop())
                        })
                        display=Signal::derive(move || {
                            settings
                                .with(|s| {
                                    s
                                        .as_ref()
                                        .map(|s| {
                                            let top = CONTEXTS[top_stop() as usize];
                                            tokens(s.runtime.context_length.min(top))
                                        })
                                        .unwrap_or_default()
                                })
                        })
                        on_input=Callback::new(move |i| {
                            let chosen = CONTEXTS.get(i as usize).copied().unwrap_or_default();
                            patch(Box::new(move |r: &mut Runtime| r.context_length = chosen), false)
                        })
                        on_commit=Callback::new(move |()| commit())
                    />
                    <Slider
                        label="CPU threads"
                        hint=format!("0 lets it decide — this machine has {cores}")
                        min=0.0
                        max=cores
                        step=1.0
                        value=num(|r| r.threads)
                        display=Signal::derive(move || {
                            let threads = settings
                                .with(|s| {
                                    s.as_ref().map(|s| s.runtime.threads).unwrap_or_default()
                                });
                            if threads == 0.0 { "auto".to_string() } else { format!("{threads}") }
                        })
                        on_input=Callback::new(move |v| {
                            patch(Box::new(move |r: &mut Runtime| r.threads = v), false)
                        })
                        on_commit=Callback::new(move |()| commit())
                    />
                </div>

                <div class="row runtime-actions">
                    <button
                        type="button"
                        class=move || if reasoning.get() { "btn on" } else { "btn" }
                        aria-pressed=move || reasoning.get().to_string()
                        on:click=move |_| {
                            let Some(mut next) = settings.get_untracked() else { return };
                            next.reasoning = !next.reasoning;
                            next.reasoning_auto = false;
                            settings.set(Some(next.clone()));
                            persist(next);
                        }
                    >
                        "Reasoning"
                    </button>
                    <button
                        type="button"
                        class=move || if advanced.get() { "icon-btn on" } else { "icon-btn" }
                        data-tip=move || if advanced.get() { "Fewer settings" } else { "More settings" }
                        aria-label=move || {
                            if advanced.get() { "Fewer settings" } else { "More settings" }
                        }
                        aria-pressed=move || advanced.get().to_string()
                        on:click=move |_| advanced.update(|a| *a = !*a)
                    >
                        <IconSliders />
                    </button>
                    // Two clicks, like anything else that throws work away —
                    // these are settings people spend an evening on.
                    {move || {
                        if resetting.get() {
                            view! {
                                <span class="row">
                                    <button
                                        class="btn danger"
                                        on:click=move |_| {
                                            resetting.set(false);
                                            leptos::task::spawn_local(async move {
                                                match reset_runtime().await {
                                                    Ok(s) => {
                                                        let _ = settings.try_set(Some(s));
                                                    }
                                                    Err(e) => {
                                                        let _ = error.try_set(Some(e));
                                                    }
                                                }
                                            });
                                        }
                                    >
                                        "Yes, reset them"
                                    </button>
                                    <button class="btn" on:click=move |_| resetting.set(false)>
                                        "Cancel"
                                    </button>
                                </span>
                            }
                                .into_any()
                        } else {
                            view! {
                                <button
                                    type="button"
                                    class="icon-btn"
                                    data-tip="Reset to defaults"
                                    aria-label="Reset to defaults"
                                    on:click=move |_| resetting.set(true)
                                >
                                    <IconRewind />
                                </button>
                            }
                                .into_any()
                        }
                    }}
                </div>

                {move || {
                    advanced
                        .get()
                        .then(|| {
                            view! {
                                <div class="knobs">
                                    <Slider
                                        label="Batch"
                                        hint="prompt tokens read at once — the one that decides how fast a long prompt is read"
                                        min=0.0
                                        max=(BATCHES.len() - 1) as f64
                                        step=1.0
                                        value=Signal::derive(move || {
                                            settings
                                                .with(|s| {
                                                    s
                                                        .as_ref()
                                                        .map(|s| stop(&BATCHES, s.runtime.batch_size))
                                                        .unwrap_or_default()
                                                })
                                        })
                                        display=text(|r| format!("{}", r.batch_size))
                                        on_input=Callback::new(move |i| {
                                            let chosen = BATCHES.get(i as usize).copied().unwrap_or_default();
                                            patch(
                                                Box::new(move |r: &mut Runtime| r.batch_size = chosen),
                                                false,
                                            )
                                        })
                                        on_commit=Callback::new(move |()| commit())
                                    />
                                    <Slider
                                        label="Micro-batch"
                                        hint="how many of those are computed in one pass; bounded by memory, rarely worth raising"
                                        min=0.0
                                        max=(BATCHES.len() - 1) as f64
                                        step=1.0
                                        value=Signal::derive(move || {
                                            settings
                                                .with(|s| {
                                                    s
                                                        .as_ref()
                                                        .map(|s| stop(&BATCHES, s.runtime.ubatch_size))
                                                        .unwrap_or_default()
                                                })
                                        })
                                        display=text(|r| format!("{}", r.ubatch_size))
                                        on_input=Callback::new(move |i| {
                                            let chosen = BATCHES.get(i as usize).copied().unwrap_or_default();
                                            patch(
                                                Box::new(move |r: &mut Runtime| r.ubatch_size = chosen),
                                                false,
                                            )
                                        })
                                        on_commit=Callback::new(move |()| commit())
                                    />
                                    <Slider
                                        label="Parallel"
                                        hint="answers at once; each takes a slice of the context"
                                        min=1.0
                                        max=8.0
                                        step=1.0
                                        value=num(|r| r.parallel)
                                        display=text(|r| format!("{}", r.parallel))
                                        on_input=Callback::new(move |v| {
                                            patch(
                                                Box::new(move |r: &mut Runtime| r.parallel = v),
                                                false,
                                            )
                                        })
                                        on_commit=Callback::new(move |()| commit())
                                    />
                                </div>

                                <div class="knobs">
                                    <Slider
                                        label="KV cache"
                                        hint="q8_0 halves the cache for no visible loss; needs flash attention"
                                        min=0.0
                                        max=(KV_TYPES.len() - 1) as f64
                                        step=1.0
                                        value=Signal::derive(move || {
                                            settings
                                                .with(|s| {
                                                    s
                                                        .as_ref()
                                                        .map(|s| {
                                                            stop_at(&KV_TYPES, s.runtime.kv_cache_type.as_str())
                                                        })
                                                        .unwrap_or_default()
                                                })
                                        })
                                        display=Signal::derive(move || {
                                            settings
                                                .with(|s| {
                                                    s
                                                        .as_ref()
                                                        .map(|s| {
                                                            if s.runtime.flash_attention {
                                                                s.runtime.kv_cache_type.clone()
                                                            } else {
                                                                "f16 (flash attention off)".to_string()
                                                            }
                                                        })
                                                        .unwrap_or_default()
                                                })
                                        })
                                        on_input=Callback::new(move |i| {
                                            let chosen = KV_TYPES
                                                .get(i as usize)
                                                .copied()
                                                .unwrap_or("f16")
                                                .to_string();
                                            patch(
                                                Box::new(move |r: &mut Runtime| r.kv_cache_type = chosen),
                                                false,
                                            )
                                        })
                                        on_commit=Callback::new(move |()| commit())
                                    />
                                    <Slider
                                        label="Cache reuse"
                                        hint="shared prompt chunks this long are reused instead of read again"
                                        min=0.0
                                        max=1024.0
                                        step=32.0
                                        value=num(|r| r.cache_reuse)
                                        display=Signal::derive(move || {
                                            let reuse = settings
                                                .with(|s| {
                                                    s.as_ref().map(|s| s.runtime.cache_reuse).unwrap_or_default()
                                                });
                                            if reuse == 0.0 { "off".to_string() } else { format!("{reuse}") }
                                        })
                                        on_input=Callback::new(move |v| {
                                            patch(
                                                Box::new(move |r: &mut Runtime| r.cache_reuse = v),
                                                false,
                                            )
                                        })
                                        on_commit=Callback::new(move |()| commit())
                                    />
                                    <Slider
                                        label="Ollama context"
                                        hint="the same on every request, so Ollama never reloads to resize"
                                        min=0.0
                                        max=(CONTEXTS.len() - 1) as f64
                                        step=1.0
                                        value=Signal::derive(move || {
                                            settings
                                                .with(|s| {
                                                    s
                                                        .as_ref()
                                                        .map(|s| stop(&CONTEXTS, s.runtime.ollama_context))
                                                        .unwrap_or_default()
                                                })
                                        })
                                        display=text(|r| format!("{}", r.ollama_context))
                                        on_input=Callback::new(move |i| {
                                            let chosen = CONTEXTS.get(i as usize).copied().unwrap_or_default();
                                            patch(
                                                Box::new(move |r: &mut Runtime| r.ollama_context = chosen),
                                                false,
                                            )
                                        })
                                        on_commit=Callback::new(move |()| commit())
                                    />
                                </div>

                                <div class="knobs">
                                    <div class="knob">
                                        <label class="knob-name">"Draft model"</label>
                                        <Select
                                            value=text(|r| r.draft_model.clone())
                                            on_change=Callback::new(move |v| {
                                                patch(
                                                    Box::new(move |r: &mut Runtime| r.draft_model = v),
                                                    true,
                                                )
                                            })
                                            options=Signal::derive(move || {
                                                let mut all = vec![SelectOption::new("", "Off")];
                                                if let Some(st) = status.get() {
                                                    for file in &st.downloaded {
                                                        all
                                                            .push(
                                                                SelectOption::new(file.clone(), file.clone()),
                                                            );
                                                    }
                                                }
                                                all
                                            })
                                        />
                                        <span class="knob-hint">
                                            "a small model from the same family guesses tokens the big one checks in one pass"
                                        </span>
                                    </div>
                                    {move || {
                                        let drafted = settings
                                            .with(|s| {
                                                s
                                                    .as_ref()
                                                    .is_some_and(|s| !s.runtime.draft_model.is_empty())
                                            });
                                        drafted
                                            .then(|| {
                                                view! {
                                                    <Slider
                                                        label="Draft length"
                                                        hint="longest run guessed before checking"
                                                        min=1.0
                                                        max=32.0
                                                        step=1.0
                                                        value=num(|r| r.draft_max)
                                                        display=text(|r| format!("{}", r.draft_max))
                                                        on_input=Callback::new(move |v| {
                                                            patch(
                                                                Box::new(move |r: &mut Runtime| r.draft_max = v),
                                                                false,
                                                            )
                                                        })
                                                        on_commit=Callback::new(move |()| commit())
                                                    />
                                                }
                                            })
                                    }}
                                </div>

                                <p class="blurb">
                                    "Left at llama.cpp's own defaults. Anything else would be this app quietly having an opinion about how every model should sound."
                                </p>
                                <div class="knobs">
                                    <Slider
                                        label="Temperature"
                                        hint="how adventurous the wording is"
                                        min=0.0
                                        max=2.0
                                        step=0.05
                                        value=num(|r| r.temperature)
                                        display=text(|r| format!("{:.2}", r.temperature))
                                        on_input=Callback::new(move |v| {
                                            patch(
                                                Box::new(move |r: &mut Runtime| r.temperature = v),
                                                false,
                                            )
                                        })
                                        on_commit=Callback::new(move |()| commit())
                                    />
                                    <Slider
                                        label="Top P"
                                        hint="share of the probability mass considered"
                                        min=0.05
                                        max=1.0
                                        step=0.01
                                        value=num(|r| r.top_p)
                                        display=text(|r| format!("{:.2}", r.top_p))
                                        on_input=Callback::new(move |v| {
                                            patch(Box::new(move |r: &mut Runtime| r.top_p = v), false)
                                        })
                                        on_commit=Callback::new(move |()| commit())
                                    />
                                    <Slider
                                        label="Top K"
                                        hint="how many candidates are considered at all"
                                        min=0.0
                                        max=200.0
                                        step=1.0
                                        value=num(|r| r.top_k)
                                        display=Signal::derive(move || {
                                            let k = settings
                                                .with(|s| {
                                                    s.as_ref().map(|s| s.runtime.top_k).unwrap_or_default()
                                                });
                                            if k == 0.0 { "off".to_string() } else { format!("{k}") }
                                        })
                                        on_input=Callback::new(move |v| {
                                            patch(Box::new(move |r: &mut Runtime| r.top_k = v), false)
                                        })
                                        on_commit=Callback::new(move |()| commit())
                                    />
                                    <Slider
                                        label="Repeat penalty"
                                        hint="pressure against repeating itself; 1 is off"
                                        min=1.0
                                        max=2.0
                                        step=0.01
                                        value=num(|r| r.repeat_penalty)
                                        display=text(|r| format!("{:.2}", r.repeat_penalty))
                                        on_input=Callback::new(move |v| {
                                            patch(
                                                Box::new(move |r: &mut Runtime| r.repeat_penalty = v),
                                                false,
                                            )
                                        })
                                        on_commit=Callback::new(move |()| commit())
                                    />
                                </div>

                                <div class="row wrap">
                                    {SWITCHES
                                        .iter()
                                        .map(|(key, label, hint)| {
                                            let k = *key;
                                            view! {
                                                <button
                                                    class=move || {
                                                        if settings
                                                            .with(|s| {
                                                                s
                                                                    .as_ref()
                                                                    .is_some_and(|s| switched_on(&s.runtime, k))
                                                            })
                                                        {
                                                            "btn on"
                                                        } else {
                                                            "btn"
                                                        }
                                                    }
                                                    data-tip=*hint
                                                    on:click=move |_| patch(Box::new(move |r| flip(r, k)), true)
                                                >
                                                    {*label}
                                                </button>
                                            }
                                        })
                                        .collect::<Vec<_>>()}
                                </div>
                            }
                        })
                }}
            </section>
        </Show>
    }
}
