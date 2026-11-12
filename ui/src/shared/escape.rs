//! A stack of overlays that close on Escape, so only the topmost closes.
//!
//! Without this, every overlay that listens for Escape on `document` closes at
//! once. Each overlay pushes its closer here on mount; a single listener calls
//! the top of the stack, and closing unmounts the overlay, popping its closer
//! and revealing the one beneath.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use leptos::prelude::*;
use wasm_bindgen::prelude::*;

thread_local! {
    static STACK: RefCell<Vec<(u32, Rc<dyn Fn()>)>> = const { RefCell::new(Vec::new()) };
    static NEXT: Cell<u32> = const { Cell::new(0) };
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

fn ensure() {
    if INSTALLED.replace(true) {
        return;
    }
    let cb = Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(|e: web_sys::KeyboardEvent| {
        if e.key() != "Escape" {
            return;
        }
        let top = STACK.with(|s| s.borrow().last().map(|(_, f)| f.clone()));
        if let Some(top) = top {
            top();
        }
    });
    let _ = document().add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref());
    cb.forget();
}

/// Register an overlay's close handler for as long as the current scope lives.
pub fn use_escape_layer(closer: impl Fn() + 'static) {
    ensure();
    let id = NEXT.get();
    NEXT.set(id + 1);
    STACK.with(|s| s.borrow_mut().push((id, Rc::new(closer))));
    crate::local::on_cleanup(move || {
        STACK.with(|s| s.borrow_mut().retain(|(i, _)| *i != id));
    });
}
