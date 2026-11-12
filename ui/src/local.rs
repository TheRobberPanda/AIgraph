//! Small things the webview makes awkward: it is one thread, but Leptos asks
//! for `Send` in places, and browser storage can refuse.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use leptos::prelude::*;
use send_wrapper::SendWrapper;
use wasm_bindgen::prelude::*;

/// `on_cleanup` for a closure holding browser values, which are not `Send`.
/// There is one thread here, so nothing is ever actually sent.
pub fn on_cleanup(f: impl FnOnce() + 'static) {
    let f = SendWrapper::new(f);
    leptos::prelude::on_cleanup(move || (f.take())());
}

/// A `Callback` from a closure holding things that are not `Send` — an `Rc`,
/// a DOM node. Same single thread, same reasoning.
pub fn cb<A: 'static>(f: impl Fn(A) + 'static) -> Callback<A> {
    let f = SendWrapper::new(f);
    Callback::new(move |a| (*f)(a))
}

/// Run `f` on the next frame — unless the scope asking for it has ended by
/// then. A frame that outlived its screen reached for nodes that were gone.
pub fn frame(f: impl FnOnce() + 'static) {
    if let Ok(handle) = request_animation_frame_with_handle(f) {
        if Owner::current().is_some() {
            leptos::prelude::on_cleanup(move || handle.cancel());
        }
    }
}

/// Keep a value alive for as long as the current reactive scope.
pub fn hold<T: 'static>(v: T) {
    on_cleanup(move || drop(v));
}

pub fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

/// Read a remembered string. Storage can be missing or refuse; then nothing
/// is remembered, which only costs a click.
pub fn stored(key: &str) -> Option<String> {
    storage()?.get_item(key).ok().flatten()
}

pub fn store(key: &str, value: &str) {
    if let Some(s) = storage() {
        let _ = s.set_item(key, value);
    }
}

pub fn unstore(key: &str) {
    if let Some(s) = storage() {
        let _ = s.remove_item(key);
    }
}

/// Wait `ms`, letting the window paint and take input meanwhile.
pub async fn sleep(ms: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = window().set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// `fut`, or `fallback` if it has not finished within `ms`.
pub async fn within<T>(fut: impl std::future::Future<Output = T>, ms: i32, fallback: T) -> T {
    use futures::future::{select, Either};
    match select(Box::pin(fut), Box::pin(sleep(ms))).await {
        Either::Left((v, _)) => v,
        Either::Right(_) => fallback,
    }
}

/// A short id nothing else has: the time and a little noise, in base 36.
pub fn fresh_id() -> String {
    fn base36(mut n: u64) -> String {
        let mut out = Vec::new();
        loop {
            out.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
            n /= 36;
            if n == 0 {
                break;
            }
        }
        out.reverse();
        String::from_utf8(out).unwrap_or_default()
    }
    let noise = (js_sys::Math::random() * 1_679_616.0) as u64; // 36^4
    format!("{}{:0>4}", base36(now_ms() as u64), base36(noise))
}

/// Milliseconds since the epoch.
pub fn now_ms() -> f64 {
    js_sys::Date::now()
}

/// The current time as an ISO-8601 string, as `new Date().toISOString()`.
pub fn now_iso() -> String {
    String::from(js_sys::Date::new_0().to_iso_string())
}

/// A set of listeners outside the reactive graph: the module-level
/// `Set<callback>` the TypeScript used for app-wide announcements.
pub struct Bus<T: Clone + 'static> {
    next: Cell<u32>,
    subs: RefCell<Vec<(u32, Rc<dyn Fn(T)>)>>,
}

impl<T: Clone + 'static> Bus<T> {
    pub const fn new() -> Self {
        Self { next: Cell::new(0), subs: RefCell::new(Vec::new()) }
    }

    pub fn emit(&self, v: T) {
        let subs: Vec<_> = self.subs.borrow().iter().map(|(_, f)| f.clone()).collect();
        for f in subs {
            f(v.clone());
        }
    }

    /// Returns the id to pass to [`Bus::off`].
    pub fn on(&self, f: impl Fn(T) + 'static) -> u32 {
        let id = self.next.get();
        self.next.set(id + 1);
        self.subs.borrow_mut().push((id, Rc::new(f)));
        id
    }

    pub fn off(&self, id: u32) {
        self.subs.borrow_mut().retain(|(i, _)| *i != id);
    }
}

/// Listen on a thread-local [`Bus`] for as long as the current scope lives.
#[macro_export]
macro_rules! on_bus {
    ($bus:path, $f:expr) => {{
        let id = $bus.with(|b| b.on($f));
        $crate::local::on_cleanup(move || $bus.with(|b| b.off(id)));
    }};
}

/// A native listener on the way *down* to its target, removed when the
/// current scope ends — for events that must be seen before anything inside
/// handles them, or that do not bubble at all.
pub fn listen_capture(
    target: &web_sys::EventTarget,
    event: &'static str,
    f: impl FnMut(web_sys::Event) + 'static,
) {
    let cb = Closure::<dyn FnMut(web_sys::Event)>::new(f);
    let func: js_sys::Function = cb.as_ref().clone().unchecked_into();
    let _ = target.add_event_listener_with_callback_and_bool(event, &func, true);
    let target = target.clone();
    on_cleanup(move || {
        let _ = target.remove_event_listener_with_callback_and_bool(event, &func, true);
        drop(cb);
    });
}

/// A native DOM listener that is removed when the current scope ends.
pub fn listen_dom(
    target: &web_sys::EventTarget,
    event: &'static str,
    passive: Option<bool>,
    f: impl FnMut(web_sys::Event) + 'static,
) {
    let cb = Closure::<dyn FnMut(web_sys::Event)>::new(f);
    let func: js_sys::Function = cb.as_ref().clone().unchecked_into();
    match passive {
        Some(p) => {
            let opts = web_sys::AddEventListenerOptions::new();
            opts.set_passive(p);
            let _ = target
                .add_event_listener_with_callback_and_add_event_listener_options(event, &func, &opts);
        }
        None => {
            let _ = target.add_event_listener_with_callback(event, &func);
        }
    }
    let target = target.clone();
    on_cleanup(move || {
        let _ = target.remove_event_listener_with_callback(event, &func);
        drop(cb);
    });
}
