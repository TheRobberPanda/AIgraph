//! The app's own words, in the languages people actually use it in.
//!
//! This is separate from the language setting that steers the model — that
//! one decides what the model writes into your notes and ideas; this one
//! decides what the app's own buttons and labels say. They share one dropdown
//! in Settings because most people want both to agree.
//!
//! English is the source text and the fallback: a key with no Polish or
//! Spanish entry yet still reads correctly in English rather than showing a
//! key name or a blank space. Add entries as they come up rather than trying
//! to translate every string in one pass — a stale translation sitting
//! unnoticed next to a live one is worse than an English string in a Polish
//! screen, which is at least legible.

use leptos::prelude::*;
use serde::Deserialize;

use crate::shared::i18n_table::STRINGS;
use crate::shared::settings::{get_settings, SETTINGS_CHANGED};
use crate::tauri::listen;

thread_local! {
    /// "auto" | "english" | "polish" | "spanish". A signal, so text read with
    /// `t` inside a view redraws when the language changes.
    static CURRENT: ArcRwSignal<String> = ArcRwSignal::new("auto".to_string());
}

/// The app language, tracked.
pub fn language() -> String {
    CURRENT.with(|c| c.get())
}

fn set_current(lang: String) {
    CURRENT.with(|c| {
        if c.get_untracked() != lang {
            c.set(lang);
        }
    });
}

#[derive(Deserialize)]
struct LanguageChange {
    language: Option<String>,
}

/// Load the language once at start, and follow the setting from then on, so
/// every screen agrees on it from the moment it mounts.
pub fn init_language() {
    leptos::task::spawn_local(async {
        if let Ok(s) = get_settings().await {
            set_current(s.language);
        }
        if let Ok(sub) = listen(SETTINGS_CHANGED, |c: LanguageChange| {
            if let Some(lang) = c.language.filter(|l| !l.is_empty()) {
                set_current(lang);
            }
        })
        .await
        {
            // For the life of the window.
            std::mem::forget(sub);
        }
    });
}

fn lookup(key: &str, lang: &str) -> &'static str {
    let Some((_, en, pl, es)) = STRINGS.iter().find(|(k, ..)| *k == key) else {
        return "";
    };
    match lang {
        "polish" => pl.unwrap_or(en),
        "spanish" => es.unwrap_or(en),
        _ => en,
    }
}

/// The app's own text, in the language currently chosen.
pub fn t(key: &str) -> String {
    lookup(key, &language()).to_string()
}

/// The same, with `{name}` placeholders filled in.
pub fn tv(key: &str, vars: &[(&str, &dyn std::fmt::Display)]) -> String {
    let mut out = t(key);
    for (name, value) in vars {
        out = out.replacen(&format!("{{{name}}}"), &value.to_string(), 1);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_translation_reads_in_english() {
        assert_eq!(lookup("tab_chat", "polish"), "Myśl");
        assert_eq!(lookup("chat_foreign_one", "polish"), "1 idea");
        assert_eq!(lookup("tab_chat", "auto"), "Think");
    }
}
