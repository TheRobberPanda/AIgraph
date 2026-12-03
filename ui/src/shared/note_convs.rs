//! The conversations filed under a note, and which of them the window shows.
//!
//! A conversation is filed under its home note, the one open in the editor when
//! its first message was sent, and can be moved to another or to none
//! (`file_conversation`). The backend keeps the link and nothing of what the
//! note said (`note_conversations`). The Notes list shows a note's newest few as
//! child rows under it and the ones under no note in a section of their own; the
//! chat shows a small rail of a note's, longest first. All of them pick from one
//! list the backend sends whole, so the choosing is here, in plain code with
//! tests, and the components only draw.

use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::json;

use crate::shared::notes::{row_name, NoteRow};
use crate::tauri::{call, invoke};

type R<T> = Result<T, String>;

/// One conversation filed under a note, or, with `note_id` nought, under none.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct NoteConversation {
    pub note_id: i64,
    pub session_id: i64,
    pub title: String,
    /// The turns it holds, the person's and the model's.
    pub turns: i64,
    #[serde(default)]
    pub started_at: String,
    /// What it was used for: a subset of "ask", "edit", "chat", kept by the
    /// backend and not drawn. An ordinary conversation arrives as `["chat"]`.
    #[serde(default)]
    pub modes: Vec<String>,
    /// The page made of this conversation is not listed (Make note lists it).
    #[serde(default)]
    pub page_hidden: bool,
}

/// Every conversation that is filed under a note.
pub async fn note_conversations() -> R<Vec<NoteConversation>> {
    call("note_conversations").await
}

/// Move a conversation under `note_id`, or under no note with `None`.
pub async fn file_conversation(session_id: i64, note_id: Option<i64>) -> R<()> {
    invoke("file_conversation", json!({ "sessionId": session_id, "noteId": note_id })).await
}

/// List the page made of a conversation again, and say which note it is.
pub async fn show_conversation_page(session_id: i64) -> R<i64> {
    invoke("show_conversation_page", json!({ "sessionId": session_id })).await
}

/// The conversations filed under no note, most recent first. `rows` are the
/// folder's as the Notes list joins them; each that has a conversation behind it,
/// is not set aside and is named by no link in `links` gives one. `untitled` is
/// what a conversation with nothing to call it is called.
pub fn noteless(
    rows: &[NoteRow],
    links: &HashMap<i64, Vec<NoteConversation>>,
    untitled: &str,
) -> Vec<NoteConversation> {
    let filed: HashSet<i64> = links.values().flatten().map(|c| c.session_id).collect();
    let mut out: Vec<NoteConversation> = rows
        .iter()
        .filter(|row| !row.archived())
        .filter_map(|row| {
            let s = row.session.as_ref().filter(|s| !filed.contains(&s.id))?;
            Some(NoteConversation {
                note_id: 0,
                session_id: s.id,
                title: row_name(row, untitled),
                turns: s.turn_count,
                started_at: s.started_at.clone(),
                modes: s.modes.clone(),
                page_hidden: row.note.as_ref().is_some_and(|n| n.hidden),
            })
        })
        .collect();
    newest_first(&mut out);
    out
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

/// Whether `moved`, put among a note's conversations `there`, would come after
/// the first `limit` of them, which is to say behind "more". A limit of nought
/// shows none and has no "more" to be behind.
pub fn behind_more(there: &[NoteConversation], moved: &NoteConversation, limit: usize) -> bool {
    let newer = there
        .iter()
        .filter(|c| (&c.started_at, c.session_id) > (&moved.started_at, moved.session_id))
        .count();
    limit > 0 && newer >= limit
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
    use crate::shared::chat::SessionSummary;

    fn c(note: i64, session: i64, turns: i64) -> NoteConversation {
        NoteConversation {
            note_id: note,
            session_id: session,
            title: format!("talk {session}"),
            turns,
            started_at: String::new(),
            modes: Vec::new(),
            page_hidden: false,
        }
    }

    /// A row of the list made from conversation `session`, with its page.
    fn row(session: i64, started_at: &str, hidden: bool) -> NoteRow {
        NoteRow {
            note: Some(crate::shared::notes::NoteSummary {
                id: 100 + session,
                folder_id: 1,
                title: format!("page {session}"),
                preview: String::new(),
                source_session_id: Some(session),
                quality: None,
                quality_why: String::new(),
                words: 0,
                archived: false,
                updated_at: String::new(),
                map_state: String::new(),
                hidden,
            }),
            session: Some(SessionSummary {
                id: session,
                started_at: started_at.into(),
                turn_count: 2,
                ..Default::default()
            }),
        }
    }

    #[test]
    fn the_noteless_are_the_conversations_no_link_names_newest_first() {
        let mut aside = row(13, "2026-11-04", true);
        aside.note.as_mut().unwrap().archived = true;
        let written = NoteRow { session: None, ..row(14, "", false) };
        let rows = [
            row(10, "2026-11-01", true),
            row(11, "2026-11-02", false),
            row(12, "2026-11-03", true),
            aside,
            written,
        ];
        let links = by_note(&[c(1, 12, 2)]);
        let got = noteless(&rows, &links, "Untitled");
        let ids: Vec<i64> = got.iter().map(|x| x.session_id).collect();
        assert_eq!(ids, vec![11, 10], "not the filed one, the set aside one or a written note");
        assert_eq!(got[1].title, "page 10");
        assert!(got[1].page_hidden && !got[0].page_hidden);
    }

    #[test]
    fn a_conversation_older_than_those_shown_would_be_behind_more() {
        let dated = |session: i64, day: &str| {
            let mut x = c(1, session, 2);
            x.started_at = day.into();
            x
        };
        let there = [dated(11, "2026-11-20"), dated(12, "2026-11-10")];
        assert!(behind_more(&there, &dated(9, "2026-11-01"), 2));
        assert!(!behind_more(&there, &dated(13, "2026-11-15"), 2), "second of three shows");
        assert!(!behind_more(&there, &dated(9, "2026-11-01"), 3));
        assert!(!behind_more(&there, &dated(9, "2026-11-01"), 0));
        // Begun at the same moment, the higher id is the newer, as in the list.
        assert!(behind_more(&there, &dated(10, "2026-11-10"), 2));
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
