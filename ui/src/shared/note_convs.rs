//! The conversations had about a note, and which of them the window shows.
//!
//! A conversation is about a note when that note was attached to the chat as it
//! was filed (`set_chat_notes`). The backend keeps the link and nothing of what
//! the note said (`note_conversations`). The Notes list shows all of them as
//! child rows under the note, newest first; the chat shows a small rail of
//! them, longest first. Both pick from one list the backend sends whole, so the
//! choosing is here, in plain code with tests, and the components only draw.

use std::collections::HashMap;

use serde::Deserialize;

use crate::tauri::call;

type R<T> = Result<T, String>;

/// The three things a conversation can have been used for, in the order their
/// labels are drawn.
pub const MODES: [&str; 3] = ["ask", "edit", "chat"];

/// One conversation that was had about a note.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct NoteConversation {
    pub note_id: i64,
    pub session_id: i64,
    pub title: String,
    /// The turns it holds, the person's and the model's.
    pub turns: i64,
    #[serde(default)]
    pub started_at: String,
    /// What it was used for: a subset of `MODES`. Empty until the backend
    /// sends it; an ordinary conversation arrives as `["chat"]`.
    #[serde(default)]
    pub modes: Vec<String>,
}

/// Every conversation that was had about a note.
pub async fn note_conversations() -> R<Vec<NoteConversation>> {
    call("note_conversations").await
}

/// Longest first, the newer of two equals first. The backend sends them this
/// way already; this keeps the order true if a list is built by hand.
fn longest_first(list: &mut [NoteConversation]) {
    list.sort_by(|a, b| b.turns.cmp(&a.turns).then(b.session_id.cmp(&a.session_id)));
}

/// Most recent first. A conversation with no start date sorts by id, which
/// only ever grows, and below every dated one.
fn newest_first(list: &mut [NoteConversation]) {
    list.sort_by(|a, b| b.started_at.cmp(&a.started_at).then(b.session_id.cmp(&a.session_id)));
}

/// The conversations of each note, most recent first: the child rows under it
/// in the Notes list.
pub fn by_note(all: &[NoteConversation]) -> HashMap<i64, Vec<NoteConversation>> {
    let mut out: HashMap<i64, Vec<NoteConversation>> = HashMap::new();
    for c in all {
        out.entry(c.note_id).or_default().push(c.clone());
    }
    for list in out.values_mut() {
        newest_first(list);
    }
    out
}

/// The labels to draw for `modes`: only the three known modes, each once, in
/// the fixed order ask, edit, chat whatever order they arrived in.
pub fn mode_labels(modes: &[String]) -> Vec<&'static str> {
    MODES.into_iter().filter(|m| modes.iter().any(|x| x == m)).collect()
}

/// The conversations the chat has at hand: those about the notes attached to
/// it now, and, if a filed conversation was picked back up (`current`), those
/// about the notes it was about, so its siblings are one click away. A
/// conversation about two of them is listed once. Longest first.
pub fn for_chat(
    all: &[NoteConversation],
    attached: &[i64],
    current: Option<i64>,
) -> Vec<NoteConversation> {
    let mut notes: Vec<i64> = attached.to_vec();
    if let Some(now) = current {
        notes.extend(all.iter().filter(|c| c.session_id == now).map(|c| c.note_id));
    }
    let mut seen: Vec<i64> = Vec::new();
    let mut out: Vec<NoteConversation> = Vec::new();
    for c in all {
        if notes.contains(&c.note_id) && !seen.contains(&c.session_id) {
            seen.push(c.session_id);
            out.push(c.clone());
        }
    }
    longest_first(&mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(note: i64, session: i64, turns: i64) -> NoteConversation {
        NoteConversation {
            note_id: note,
            session_id: session,
            title: format!("talk {session}"),
            turns,
            started_at: String::new(),
            modes: Vec::new(),
        }
    }

    #[test]
    fn a_note_lists_its_newest_conversation_first() {
        let mut old = c(1, 11, 8);
        old.started_at = "2026-11-01 09:00:00".into();
        let mut new = c(1, 10, 2);
        new.started_at = "2026-11-20 09:00:00".into();
        let all = [old, new, c(2, 12, 5), c(1, 13, 2)];
        let grouped = by_note(&all);
        let ids: Vec<i64> = grouped[&1].iter().map(|x| x.session_id).collect();
        assert_eq!(ids, vec![10, 11, 13], "latest start first, an undated one last");
        assert_eq!(grouped[&2].len(), 1);
        assert!(!grouped.contains_key(&3));
    }

    #[test]
    fn undated_conversations_go_newest_id_first() {
        let all = [c(1, 10, 2), c(1, 12, 2), c(1, 11, 2)];
        let ids: Vec<i64> = by_note(&all)[&1].iter().map(|x| x.session_id).collect();
        assert_eq!(ids, vec![12, 11, 10]);
    }

    #[test]
    fn mode_labels_keep_the_known_ones_once_in_a_fixed_order() {
        let m = |xs: &[&str]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(mode_labels(&m(&["chat", "ask"])), vec!["ask", "chat"]);
        assert_eq!(mode_labels(&m(&["edit", "chat", "ask", "edit"])), vec!["ask", "edit", "chat"]);
        assert_eq!(mode_labels(&m(&["voice", "chat", "ASK"])), vec!["chat"], "unknown or odd-cased words are dropped");
        assert!(mode_labels(&[]).is_empty(), "no data, no labels");
    }

    #[test]
    fn the_chat_takes_the_attached_notes_conversations() {
        let all = [c(1, 10, 2), c(2, 11, 4), c(1, 12, 6)];
        let got: Vec<i64> = for_chat(&all, &[1], None).iter().map(|x| x.session_id).collect();
        assert_eq!(got, vec![12, 10]);
        assert!(for_chat(&all, &[], None).is_empty(), "nothing attached, nothing at hand");
    }

    #[test]
    fn a_picked_up_conversation_brings_its_siblings() {
        let all = [c(1, 10, 2), c(1, 11, 4), c(2, 12, 9)];
        // Session 10 is about note 1; its sibling 11 is about it too.
        let got: Vec<i64> = for_chat(&all, &[], Some(10)).iter().map(|x| x.session_id).collect();
        assert_eq!(got, vec![11, 10]);
        // One about no note brings nothing.
        assert!(for_chat(&all, &[], Some(99)).is_empty());
    }

    #[test]
    fn one_about_two_notes_is_listed_once() {
        let all = [c(1, 10, 3), c(2, 10, 3), c(2, 11, 1)];
        let got = for_chat(&all, &[1, 2], None);
        assert_eq!(got.iter().map(|x| x.session_id).collect::<Vec<_>>(), vec![10, 11]);
    }
}
