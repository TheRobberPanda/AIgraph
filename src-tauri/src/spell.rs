//! Spelling suggestions for the note editor's right-click menu.
//!
//! The webview already draws the red underline, but the menu that replaces its
//! own cannot ask it what it would have suggested, so the words come from here.
//! On Windows that is the system's Spell Checking API, reached through the
//! `windows` crate: Tauri already builds that crate, so naming it adds no new
//! code to the lock file, and no dictionary ships with the app. Elsewhere there
//! is no answer yet, and the menu simply has no spelling rows.

/// Most suggestions a menu is offered.
#[cfg(windows)]
const MAX_SUGGESTIONS: usize = 5;

/// Longer than this is not a word anybody wants spelled for them.
const MAX_WORD_CHARS: usize = 64;

/// `None` when the word is spelled correctly or cannot be checked; otherwise it
/// is misspelled and these are the suggestions, possibly none.
#[tauri::command]
pub async fn spell_suggest(word: String) -> Result<Option<Vec<String>>, String> {
    if !checkable(&word) {
        return Ok(None);
    }
    check(word).await
}

fn checkable(word: &str) -> bool {
    !word.is_empty()
        && word.chars().count() <= MAX_WORD_CHARS
        && !word.chars().any(|c| c.is_numeric())
}

#[cfg(windows)]
async fn check(word: String) -> Result<Option<Vec<String>>, String> {
    use crate::settings::Language;

    let app_language = match crate::settings::pinned_language() {
        Language::English => Some("en-US"),
        Language::Polish => Some("pl-PL"),
        Language::Spanish => Some("es-ES"),
        Language::Auto => None,
    };
    // COM is set up per thread, so the work gets a thread it can own for the
    // length of one question.
    tauri::async_runtime::spawn_blocking(move || {
        windows_checker::suggest(&word, &windows_checker::languages(app_language))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(windows))]
async fn check(_word: String) -> Result<Option<Vec<String>>, String> {
    Ok(None)
}

#[cfg(windows)]
mod windows_checker {
    use super::MAX_SUGGESTIONS;
    use windows::core::{HRESULT, HSTRING, PWSTR};
    use windows::Win32::Globalization::{
        GetUserDefaultLocaleName, ISpellChecker, ISpellCheckerFactory, SpellCheckerFactory,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };

    /// "There was one", as against S_FALSE, "there was not".
    const S_OK: HRESULT = HRESULT(0);

    /// Undoes `CoInitializeEx` when it succeeded, and only then.
    struct Com(bool);

    impl Com {
        fn new() -> Self {
            // SAFETY: balanced by `CoUninitialize` in `drop`, on this thread.
            Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
        }
    }

    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: pairs with the successful call in `new`.
                unsafe { CoUninitialize() };
            }
        }
    }

    /// The app's language first, then the person's own locale, then English.
    pub fn languages(app: Option<&str>) -> Vec<String> {
        let mut buffer = [0u16; 85];
        // SAFETY: the buffer is the documented maximum length of a locale name.
        let length = unsafe { GetUserDefaultLocaleName(&mut buffer) };
        let locale = (length > 1).then(|| String::from_utf16_lossy(&buffer[..length as usize - 1]));

        let mut tags: Vec<String> = Vec::new();
        let asked = [app.map(str::to_string), locale, Some("en-US".to_string())];
        for tag in asked.into_iter().flatten() {
            if !tags.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
                tags.push(tag);
            }
        }
        tags
    }

    /// Whether this machine has a dictionary for the language at all.
    #[cfg(test)]
    pub(super) fn available(tag: &str) -> bool {
        let _com = Com::new();
        let found = checkers(&[tag.to_string()]).is_ok_and(|c| !c.is_empty());
        found
    }

    /// A word is misspelled only if every checker that exists says so.
    pub fn suggest(word: &str, tags: &[String]) -> Result<Option<Vec<String>>, String> {
        // Declared first, so every COM object below is released before it goes.
        let _com = Com::new();
        let checkers = checkers(tags).map_err(|e| e.to_string())?;
        if checkers.is_empty() {
            return Ok(None);
        }

        let word = HSTRING::from(word);
        for checker in &checkers {
            if accepts(checker, &word).map_err(|e| e.to_string())? {
                return Ok(None);
            }
        }

        let lists: Vec<Vec<String>> =
            checkers.iter().map(|checker| suggestions(checker, &word)).collect();
        Ok(Some(merge(&lists)))
    }

    fn checkers(tags: &[String]) -> windows::core::Result<Vec<ISpellChecker>> {
        // SAFETY: plain COM calls on objects this thread created.
        unsafe {
            let factory: ISpellCheckerFactory =
                CoCreateInstance(&SpellCheckerFactory, None, CLSCTX_INPROC_SERVER)?;
            let mut found = Vec::new();
            for tag in tags {
                let tag = HSTRING::from(tag.as_str());
                if factory.IsSupported(&tag).is_ok_and(|yes| yes.as_bool()) {
                    if let Ok(checker) = factory.CreateSpellChecker(&tag) {
                        found.push(checker);
                    }
                }
            }
            Ok(found)
        }
    }

    fn accepts(checker: &ISpellChecker, word: &HSTRING) -> windows::core::Result<bool> {
        // SAFETY: as above.
        unsafe {
            let errors = checker.Check(word)?;
            let mut first = None;
            // S_OK means there was a spelling error to hand over.
            Ok(errors.Next(&mut first) != S_OK)
        }
    }

    fn suggestions(checker: &ISpellChecker, word: &HSTRING) -> Vec<String> {
        let mut out = Vec::new();
        // SAFETY: each string the enumerator hands over is ours to free.
        unsafe {
            let Ok(list) = checker.Suggest(word) else {
                return out;
            };
            while out.len() < MAX_SUGGESTIONS {
                let mut next = [PWSTR::null()];
                if list.Next(&mut next, None) != S_OK || next[0].is_null() {
                    break;
                }
                if let Ok(text) = next[0].to_string() {
                    out.push(text);
                }
                CoTaskMemFree(Some(next[0].0 as _));
            }
        }
        out
    }

    /// One from each list in turn, the app's language first, so one dictionary's
    /// five cannot crowd out another's best guess.
    pub(super) fn merge(lists: &[Vec<String>]) -> Vec<String> {
        let longest = lists.iter().map(Vec::len).max().unwrap_or(0);
        let mut out: Vec<String> = Vec::new();
        for rank in 0..longest {
            for list in lists {
                match list.get(rank) {
                    Some(s) if out.len() < MAX_SUGGESTIONS && !out.contains(s) => {
                        out.push(s.clone())
                    }
                    _ => {}
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_very_long_words_are_left_alone() {
        assert!(checkable("helo"));
        assert!(!checkable(""));
        assert!(!checkable("h3lo"));
        assert!(!checkable(&"a".repeat(MAX_WORD_CHARS + 1)));
    }

    #[cfg(windows)]
    #[test]
    fn suggestions_are_taken_in_turn_without_repeats() {
        let list = |words: &[&str]| words.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let merged =
            windows_checker::merge(&[list(&["a", "b", "c", "d"]), list(&["b", "e", "f", "g"])]);
        assert_eq!(merged, list(&["a", "b", "e", "c", "f"]));
    }

    #[cfg(windows)]
    #[test]
    fn windows_flags_a_misspelling_and_passes_a_word() {
        // No English dictionary on this machine: nothing to prove.
        if !windows_checker::available("en-US") {
            eprintln!("skipped: no en-US spell checker");
            return;
        }
        let english = ["en-US".to_string()];
        let suggested = windows_checker::suggest("helo", &english)
            .expect("spell check")
            .expect("helo is not a word");
        assert!(suggested.iter().any(|s| s.eq_ignore_ascii_case("hello")), "{suggested:?}");
        assert_eq!(windows_checker::suggest("hello", &english).expect("spell check"), None);
    }
}
