//! Colours for labels — an idea's tag, a conversation's category.
//!
//! A fixed, hand-picked set rather than generated hues: these are chosen to
//! sit together on the warm ground, with the cool accent reserved for
//! conversations so the two node kinds stay legible.
//!
//! Assignment is by a hash of the label's own name, so the same label is the
//! same colour everywhere without those places agreeing on a list first, and a
//! new label never reshuffles the colours of the ones already there.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

use crate::format::name_hash;
use crate::local::{store, stored, Bus};

// None of these is one of the accents Settings offers: those belong to
// conversations.
pub const LABEL_COLORS: [&str; 8] = [
    "#cf93d6", // orchid
    "#a393d1", // violet
    "#7f9fd0", // slate blue
    "#5fb3a6", // teal
    "#96c46f", // green
    "#d9c25f", // yellow
    "#d99a55", // ochre
    "#cd7f86", // dusty red
];

/// The colour for an unlabelled idea — deliberately unremarkable.
pub const UNLABELLED: &str = "#a8a094";

const PICKED_KEY: &str = "aigraph.label-colors";

thread_local! {
    static PICKED: RefCell<Option<HashMap<String, String>>> = const { RefCell::new(None) };
    pub static LABEL_COLORS_CHANGED: Bus<()> = const { Bus::new() };
}

fn with_picked<T>(f: impl FnOnce(&mut HashMap<String, String>) -> T) -> T {
    PICKED.with(|p| {
        let mut p = p.borrow_mut();
        let map = p.get_or_insert_with(|| {
            stored(PICKED_KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
        });
        f(map)
    })
}

/// Give a label a colour of the person's choosing, over the hashed one.
pub fn set_label_color(label: &str, color: &str) {
    with_picked(|p| {
        p.insert(label.to_string(), color.to_string());
        if let Ok(s) = serde_json::to_string(p) {
            store(PICKED_KEY, &s);
        }
    });
    LABEL_COLORS_CHANGED.with(|b| b.emit(()));
}

/// The colour for one label: the person's pick, else from its name alone.
pub fn label_color(label: &str) -> String {
    if label.is_empty() {
        return UNLABELLED.to_string();
    }
    if let Some(c) = with_picked(|p| p.get(label).cloned()) {
        return c;
    }
    LABEL_COLORS[name_hash(label) % LABEL_COLORS.len()].to_string()
}

/// Each distinct, non-empty label with its colour, in name order.
pub fn label_colors<'a>(labels: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, String> {
    labels
        .into_iter()
        .filter(|l| !l.is_empty())
        .map(|l| (l.to_string(), label_color(l)))
        .collect()
}
