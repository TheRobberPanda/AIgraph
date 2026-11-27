//! The two questions the selection panel in a note offers first ("Ask me a
//! question" and "Reorganise" until the person words them differently).
//!
//! They are kept in the window's local storage like the Editor menu's ticks, not
//! in the settings file: they are a habit of this window and nothing on the
//! backend reads them. Settings edits them (`components/settings.rs`); the panel
//! reads them each time it opens. A question left empty, or left as the built-in
//! wording, is the built-in action; reworded, it is sent as the person's own
//! prompt.

use crate::local::{store, stored};
use crate::shared::notes::AiAction;

const KEY: &str = "notes.defaultQuestions";

/// What one of the two buttons says and does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    pub label: String,
    pub action: AiAction,
    /// The person's own wording, sent as the prompt; none for a built-in action.
    pub prompt: Option<String>,
}

/// The built-in action behind each of the two places.
const BUILT_IN: [AiAction; 2] = [AiAction::Ask, AiAction::Reorganise];

/// What is stored, as two strings (empty where there is nothing). Anything that
/// is not a list of strings is as good as nothing.
pub fn parse(raw: Option<&str>) -> [String; 2] {
    let list: Vec<String> = raw.and_then(|r| serde_json::from_str(r).ok()).unwrap_or_default();
    let get = |i: usize| list.get(i).map(|s| s.trim().to_string()).unwrap_or_default();
    [get(0), get(1)]
}

pub fn serialize(words: &[String; 2]) -> String {
    serde_json::to_string(words).unwrap_or_default()
}

/// The two wordings the person has set, empty where they have not.
pub fn custom() -> [String; 2] {
    parse(stored(KEY).as_deref())
}

pub fn save(words: &[String; 2]) {
    store(KEY, &serialize(words));
}

/// The two buttons, given the built-in labels in the person's language.
pub fn questions(set: &[String; 2], built_in_labels: [String; 2]) -> [Question; 2] {
    let one = |i: usize| {
        let word = set[i].trim();
        if word.is_empty() || word == built_in_labels[i] {
            Question { label: built_in_labels[i].clone(), action: BUILT_IN[i], prompt: None }
        } else {
            Question { label: word.to_string(), action: AiAction::Custom, prompt: Some(word.to_string()) }
        }
    };
    [one(0), one(1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels() -> [String; 2] {
        ["Ask me a question".to_string(), "Reorganise".to_string()]
    }

    #[test]
    fn nothing_stored_is_two_empty_wordings() {
        assert_eq!(parse(None), [String::new(), String::new()]);
        assert_eq!(parse(Some("not json")), [String::new(), String::new()]);
        assert_eq!(parse(Some("{\"a\":1}")), [String::new(), String::new()]);
        assert_eq!(parse(Some("[\"only one\"]")), ["only one".to_string(), String::new()]);
    }

    #[test]
    fn what_is_saved_is_what_is_read_back_trimmed() {
        let words = ["  Why?  ".to_string(), "Shorter".to_string()];
        assert_eq!(parse(Some(&serialize(&words))), ["Why?".to_string(), "Shorter".to_string()]);
    }

    #[test]
    fn an_empty_or_unchanged_wording_is_the_built_in_action() {
        let q = questions(&[String::new(), "Reorganise".to_string()], labels());
        assert_eq!(q[0], Question { label: "Ask me a question".into(), action: AiAction::Ask, prompt: None });
        assert_eq!(q[1], Question { label: "Reorganise".into(), action: AiAction::Reorganise, prompt: None });
    }

    #[test]
    fn a_reworded_question_is_sent_as_the_persons_own_prompt() {
        let q = questions(&["What am I missing?".to_string(), String::new()], labels());
        assert_eq!(q[0].label, "What am I missing?");
        assert_eq!(q[0].action, AiAction::Custom);
        assert_eq!(q[0].prompt.as_deref(), Some("What am I missing?"));
        assert_eq!(q[1].action, AiAction::Reorganise);
    }
}
