//! Drop anything on the window. While files hover, what they hold is already
//! being worked out; letting go imports it. A running import shows its
//! progress in the same place. Was `DropImport.tsx`.
//!
//! The gesture comes from the webview rather than from a command, so it is
//! bound here: it is a window event, not something the store answers, and
//! nothing else in the interface listens for it. No new dependency — the
//! binding is to the same `@tauri-apps/api` package `tauri.rs` uses.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::import_batches::ImportBatches;
use crate::on_bus;
use crate::shared::notice::{
    describe_origins, import_paths, intake_state, scan_import, set_intake, IntakeState, INTAKE,
};

#[wasm_bindgen(module = "@tauri-apps/api/webview")]
extern "C" {
    #[wasm_bindgen(js_name = getCurrentWebview, catch)]
    fn current_webview() -> Result<JsValue, JsValue>;
}

/// One gesture over the window. Only what the import needs is read from it;
/// the pointer position is left behind.
#[derive(Clone, Debug, Default, serde::Deserialize)]
struct DropEvent {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    paths: Vec<String>,
}

/// A live gesture subscription: the take-down function, and the closure it
/// calls, held together so the webview never calls into one that is gone.
struct Watching {
    off: js_sys::Function,
    _handler: Closure<dyn FnMut(JsValue)>,
}

/// Watch the window's drag-and-drop gestures for as long as the current scope
/// lives. In a browser harness there is no webview to ask, and nothing can be
/// dropped there — that is not an error.
fn watch_drops(mut on_event: impl FnMut(DropEvent) + 'static) {
    let Ok(webview) = current_webview() else { return };
    let Some(on) = js_sys::Reflect::get(&webview, &JsValue::from_str("onDragDropEvent"))
        .ok()
        .and_then(|f| f.dyn_into::<js_sys::Function>().ok())
    else {
        return;
    };

    let handler = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
        let payload =
            js_sys::Reflect::get(&e, &JsValue::from_str("payload")).unwrap_or(JsValue::NULL);
        if let Ok(ev) = serde_wasm_bindgen::from_value::<DropEvent>(payload) {
            on_event(ev);
        }
    });
    let Ok(subscription) = on.call1(&webview, handler.as_ref()) else { return };

    // Subscribing is asynchronous, so the scope can end first; the
    // subscription is then taken down the moment it arrives.
    let gone = Rc::new(Cell::new(false));
    let kept: Rc<RefCell<Option<Watching>>> = Rc::new(RefCell::new(None));
    {
        let (gone, kept) = (gone.clone(), kept.clone());
        crate::local::on_cleanup(move || {
            gone.set(true);
            if let Some(watching) = kept.borrow_mut().take() {
                let _ = watching.off.call0(&JsValue::NULL);
            }
        });
    }
    leptos::task::spawn_local(async move {
        let promise: js_sys::Promise = subscription.unchecked_into();
        let Ok(off) = wasm_bindgen_futures::JsFuture::from(promise).await else { return };
        let Ok(off) = off.dyn_into::<js_sys::Function>() else { return };
        if gone.get() {
            let _ = off.call0(&JsValue::NULL);
            return;
        }
        *kept.borrow_mut() = Some(Watching { off, _handler: handler });
    });
}

#[component]
pub fn DropImport() -> impl IntoView {
    let state = RwSignal::new(intake_state());
    on_bus!(INTAKE, move |s: IntakeState| {
        let _ = state.try_set(s);
    });

    // Which drag is being looked at, so a scan that comes back after the
    // pointer has moved on does not describe whatever is under it now.
    let scan_for = Rc::new(RefCell::new(String::new()));
    {
        let scan_for = scan_for.clone();
        watch_drops(move |ev: DropEvent| match ev.kind.as_str() {
            "enter" => {
                // Internal drags (the panel buttons) carry no paths.
                if ev.paths.is_empty() {
                    return;
                }
                let key = ev.paths.join("\n");
                *scan_for.borrow_mut() = key.clone();
                set_intake(|s| {
                    s.hovering = true;
                    s.preview = None;
                });
                let scan_for = scan_for.clone();
                leptos::task::spawn_local(async move {
                    if let Ok(preview) = scan_import(&ev.paths).await {
                        if *scan_for.borrow() == key {
                            set_intake(|s| s.preview = Some(preview));
                        }
                    }
                });
            }
            "leave" => {
                *scan_for.borrow_mut() = String::new();
                set_intake(|s| {
                    s.hovering = false;
                    s.preview = None;
                });
            }
            "drop" => {
                *scan_for.borrow_mut() = String::new();
                set_intake(|s| {
                    s.hovering = false;
                    s.preview = None;
                });
                let paths = ev.paths;
                leptos::task::spawn_local(async move { import_paths(paths).await });
            }
            _ => {}
        });
    }

    move || {
        let s = state.get();
        if s.hovering {
            let what = if s.progress.is_some() {
                "An import is already running — wait for it to finish.".to_string()
            } else {
                match s.preview {
                    None => "Looking at what this is…".to_string(),
                    Some(p) if p.total == 0 => "Nothing in this can be imported.".to_string(),
                    Some(p) => {
                        format!("{} to import — {}", p.total, describe_origins(&p.origins))
                    }
                }
            };
            return view! {
                <div class="drop-import" aria-live="polite">
                    <div class="drop-card">
                        <div class="drop-title">"Drop here"</div>
                        <div class="drop-sub">{what}</div>
                    </div>
                </div>
            }
            .into_any();
        }
        if let Some(p) = s.progress {
            let pct = if p.total > 0 { p.done as f64 / p.total as f64 * 100.0 } else { 0.0 };
            let so_far = if p.total > 0 {
                format!(" {} of {}", p.done, p.total)
            } else {
                "…".to_string()
            };
            return view! {
                <div class="import-progress" aria-live="polite">
                    <span>"Importing" {so_far}</span>
                    <span class="import-progress-bar">
                        <span style=format!("width: {pct}%")></span>
                    </span>
                </div>
            }
            .into_any();
        }
        // Just finished: offer the batch a folder of its own, while it is still
        // obvious which conversations "these" are.
        if let Some(id) = s.just_imported {
            return view! {
                <div class="import-progress import-done" aria-live="polite">
                    <ImportBatches
                        only=id
                        on_dismiss=Callback::new(move |()| set_intake(|s| s.just_imported = None))
                    />
                </div>
            }
            .into_any();
        }
        ().into_any()
    }
}
