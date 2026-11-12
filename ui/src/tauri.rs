//! The one door to the backend: Tauri commands and events.
//!
//! Bound to the official `@tauri-apps/api` package rather than to Tauri's
//! internals, so a Tauri upgrade is an `npm update`, not a rewrite here.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use serde::de::DeserializeOwned;
use serde::Serialize;
use wasm_bindgen::prelude::*;

#[wasm_bindgen(module = "@tauri-apps/api/core")]
extern "C" {
    #[wasm_bindgen(js_name = invoke, catch)]
    async fn invoke_js(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
}

#[wasm_bindgen(module = "@tauri-apps/api/event")]
extern "C" {
    #[wasm_bindgen(js_name = listen, catch)]
    async fn listen_js(
        event: &str,
        handler: &Closure<dyn FnMut(JsValue)>,
    ) -> Result<JsValue, JsValue>;
}

#[wasm_bindgen(module = "@tauri-apps/plugin-dialog")]
extern "C" {
    #[wasm_bindgen(js_name = open, catch)]
    async fn dialog_open_js(options: JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(js_name = save, catch)]
    async fn dialog_save_js(options: JsValue) -> Result<JsValue, JsValue>;
}

#[wasm_bindgen(module = "@tauri-apps/plugin-opener")]
extern "C" {
    #[wasm_bindgen(js_name = openPath, catch)]
    async fn open_path_js(path: &str) -> Result<JsValue, JsValue>;
}

/// Hand a file or folder to the system's own handler: the file manager for a
/// folder, whatever opens that kind of file for an export. A refusal is
/// returned rather than swallowed — the caller decides whether it matters.
pub async fn open_path(path: &str) -> Result<(), String> {
    open_path_js(path).await.map(|_| ()).map_err(err_text)
}

/// The system's open dialog. `options` are the dialog plugin's own
/// (`multiple`, `directory`, `title`, `filters`…). Empty when cancelled.
pub async fn pick_paths(options: serde_json::Value) -> Vec<String> {
    let Ok(picked) = dialog_open_js(to_js(&options)).await else { return Vec::new() };
    if let Some(one) = picked.as_string() {
        return vec![one];
    }
    serde_wasm_bindgen::from_value(picked).unwrap_or_default()
}

/// The system's save dialog. `None` when cancelled.
pub async fn pick_save(options: serde_json::Value) -> Option<String> {
    dialog_save_js(to_js(&options)).await.ok()?.as_string()
}

/// A JS error as the sentence it carries.
pub fn err_text(e: JsValue) -> String {
    if let Some(s) = e.as_string() {
        return s;
    }
    if let Some(e) = e.dyn_ref::<js_sys::Error>() {
        return String::from(e.message());
    }
    js_sys::JSON::stringify(&e).map(String::from).unwrap_or_else(|_| "unknown error".into())
}

/// A Rust value as the plain JS object a Tauri command expects.
pub fn to_js(v: &impl Serialize) -> JsValue {
    v.serialize(&serde_wasm_bindgen::Serializer::json_compatible()).unwrap_or(JsValue::NULL)
}

/// Call a backend command. `args` is usually a `serde_json::json!({...})` with
/// the camelCase names Tauri gives a command's parameters.
pub async fn invoke<T: DeserializeOwned>(cmd: &str, args: impl Serialize) -> Result<T, String> {
    let out = invoke_js(cmd, to_js(&args)).await.map_err(err_text)?;
    serde_wasm_bindgen::from_value(out).map_err(|e| format!("{cmd}: {e}"))
}

/// A command with no arguments.
pub async fn call<T: DeserializeOwned>(cmd: &str) -> Result<T, String> {
    invoke(cmd, serde_json::json!({})).await
}

/// A live event subscription. Dropping it unsubscribes.
pub struct Unlisten {
    off: js_sys::Function,
    _handler: Closure<dyn FnMut(JsValue)>,
}

impl Drop for Unlisten {
    fn drop(&mut self) {
        let _ = self.off.call0(&JsValue::NULL);
    }
}

/// Subscribe to a backend event; `cb` gets each payload.
pub async fn listen<T: DeserializeOwned + 'static>(
    event: &str,
    mut cb: impl FnMut(T) + 'static,
) -> Result<Unlisten, String> {
    let handler = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
        let payload = js_sys::Reflect::get(&e, &"payload".into()).unwrap_or(JsValue::NULL);
        if let Ok(p) = serde_wasm_bindgen::from_value::<T>(payload) {
            cb(p);
        }
    });
    let off = listen_js(event, &handler).await.map_err(err_text)?;
    Ok(Unlisten { off: off.unchecked_into(), _handler: handler })
}

/// Subscribe for as long as the current reactive scope lives.
///
/// Subscribing is asynchronous, so the scope can end first; the subscription
/// is then dropped the moment it arrives instead of leaking.
pub fn listen_scoped<T: DeserializeOwned + 'static>(
    event: &'static str,
    cb: impl FnMut(T) + 'static,
) {
    let gone = Rc::new(Cell::new(false));
    let held: Rc<RefCell<Option<Unlisten>>> = Rc::new(RefCell::new(None));
    {
        let (gone, held) = (gone.clone(), held.clone());
        crate::local::on_cleanup(move || {
            gone.set(true);
            held.borrow_mut().take();
        });
    }
    leptos::task::spawn_local(async move {
        if let Ok(sub) = listen(event, cb).await {
            if !gone.get() {
                *held.borrow_mut() = Some(sub);
            }
        }
    });
}
