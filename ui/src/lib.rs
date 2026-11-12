//! AIGraph's interface, in Rust: Leptos compiled to WASM, drawn in the Tauri
//! webview.
//!
//! One export, [`mount_app`], which hands the whole window to [`app::App`].
//! Everything the interface draws lives under `app/` (the shell and its panes)
//! and `components/` (one module per surface), and everything it knows how to
//! ask the backend for lives under `shared/`.

// Much of this is written ahead of the surface that will use it.
#![allow(dead_code)]

mod app;
pub mod components;
mod credits;
mod format;
mod icons;
pub mod local;
pub mod shared;
pub mod tauri;

use leptos::prelude::*;
use wasm_bindgen::prelude::*;

/// The whole interface, drawn into `el`, for the life of the window.
///
/// Nothing is handed back: a handle the caller let go of was collected a
/// little later, and collecting it took the whole app off the screen.
#[wasm_bindgen(js_name = mountApp)]
pub fn mount_app(el: web_sys::HtmlElement) {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to(el, || view! { <app::App /> }).forget();
}

