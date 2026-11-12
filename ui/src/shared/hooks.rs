//! What the React hooks did, for Leptos: remembered flags and drafts, undo in
//! a text box, and sliders that ignore a passing scroll.

use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::local::{listen_dom, now_ms, store, stored, unstore};

/// A folded-or-open flag that survives leaving the tab and restarting the app.
/// Stored as "1"/"0" under `key`.
pub fn use_remembered_open(key: &str, fallback: bool) -> (ReadSignal<bool>, Callback<()>) {
    let initial = stored(key).map(|v| v != "0").unwrap_or(fallback);
    let (open, set_open) = signal(initial);
    let key = key.to_string();
    let toggle = Callback::new(move |()| {
        let next = !open.get_untracked();
        store(&key, if next { "1" } else { "0" });
        set_open.set(next);
    });
    (open, toggle)
}

/// What is typed in a box, kept as it is typed so switching tabs, closing a
/// window or the app dying does not lose it. An empty box removes the entry.
/// When `key` changes (another conversation), the box shows that one's draft.
pub fn use_remembered_text(key: Signal<String>) -> RwSignal<String> {
    let read = |k: &str| stored(k).unwrap_or_default();
    let first = key.get_untracked();
    let text = RwSignal::new(read(&first));
    let shown = StoredValue::new(first);
    Effect::new(move |_| {
        let k = key.get();
        if shown.get_value() != k {
            text.set(read(&k));
            shown.set_value(k);
        }
    });
    Effect::new(move |_| {
        let t = text.get();
        let k = shown.get_value();
        if t.is_empty() {
            unstore(&k);
        } else {
            store(&k, &t);
        }
    });
    text
}

/// A pause this long ends the current undo step.
const SETTLE_MS: f64 = 500.0;
/// So does a change this big — a paste is its own step, never half of one.
const JUMP: usize = 24;
/// Deep enough to get back out of a mistake, bounded so it cannot grow for
/// the lifetime of the window.
const DEPTH: usize = 200;

struct History {
    past: Vec<String>,
    future: Vec<String>,
    /// The value already accounted for.
    at: String,
    when: f64,
}

/// Ctrl+Z in a box whose value lives in a signal.
///
/// Setting a box's value from outside discards the browser's own history, so
/// the most reflexive shortcut there is either does nothing or jumps somewhere
/// arbitrary. Steps coalesce: a sentence typed straight through is one undo.
///
/// Returns the keydown handler; it reports whether it took the key.
pub fn use_undoable(
    value: RwSignal<String>,
) -> impl Fn(&web_sys::KeyboardEvent) -> bool + Copy + Send + Sync + 'static {
    let h = StoredValue::new(History {
        past: Vec::new(),
        future: Vec::new(),
        at: value.get_untracked(),
        when: 0.0,
    });
    Effect::new(move |_| {
        let v = value.get();
        h.update_value(|h| {
            // Already ours — the change caused by our own undo or redo.
            if v == h.at {
                return;
            }
            let now = now_ms();
            if now - h.when > SETTLE_MS || v.len().abs_diff(h.at.len()) > JUMP {
                let at = std::mem::take(&mut h.at);
                h.past.push(at);
                if h.past.len() > DEPTH {
                    h.past.remove(0);
                }
                // Anything typed after an undo abandons the redo branch.
                h.future.clear();
            }
            h.at = v;
            h.when = now;
        });
    });
    move |e: &web_sys::KeyboardEvent| {
        if !(e.ctrl_key() || e.meta_key()) || e.key().to_lowercase() != "z" {
            return false;
        }
        e.prevent_default();
        let redo = e.shift_key();
        let to = h
            .try_update_value(|h| {
                // Ctrl+Shift+Z redoes.
                let to = if redo { h.future.pop() } else { h.past.pop() }?;
                let at = std::mem::replace(&mut h.at, to.clone());
                if redo {
                    h.past.push(at);
                } else {
                    h.future.push(at);
                }
                h.when = 0.0;
                Some(to)
            })
            .flatten();
        // `at` is set before the effect can see it, so the change is not
        // recorded as a fresh edit and undone again on the next press.
        if let Some(to) = to {
            value.set(to);
        }
        true
    }
}

/// Stop a slider from being changed by a scroll that was aimed past it.
///
/// A range input under the pointer takes the wheel, so scrolling down a panel
/// of settings silently rewrites every one the cursor crosses. The listener
/// has to be non-passive for `preventDefault` to count.
pub fn use_no_wheel() -> NodeRef<html::Input> {
    let node = NodeRef::<html::Input>::new();
    Effect::new(move |_| {
        if let Some(el) = node.get() {
            let target: &web_sys::EventTarget = el.unchecked_ref();
            listen_dom(target, "wheel", Some(false), |e| e.prevent_default());
        }
    });
    node
}

/// Run `f` after `ms`, unless the current scope ends first.
pub fn timeout_scoped(ms: u64, f: impl FnOnce() + 'static) {
    if let Ok(handle) = set_timeout_with_handle(f, std::time::Duration::from_millis(ms)) {
        on_cleanup(move || handle.clear());
    }
}

/// Run `f` every `ms` for as long as the current scope lives.
pub fn interval_scoped(ms: u64, f: impl Fn() + 'static) {
    if let Ok(handle) = set_interval_with_handle(f, std::time::Duration::from_millis(ms)) {
        on_cleanup(move || handle.clear());
    }
}
