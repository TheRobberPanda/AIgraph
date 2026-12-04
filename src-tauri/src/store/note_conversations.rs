//! Which conversations are filed under which note.
//!
//! A conversation is filed under its home note, the one open in the editor when
//! its first message was sent, and the person may move it to another note or to
//! none ([`Store::file_conversation`]). Notes merely attached to the chat are not
//! linked, though links made that way before are kept. Only the pair of ids is
//! stored: what a note said rides on the latest message and goes nowhere else
//! (invariant 1). A note's own conversation, the one it was made from, is never
//! listed against it, since a conversation is not about the page made of it.
//!
//! The window uses this twice: the Notes list shows the newest few conversations
//! under a note's title, and the chat shows one small rail of them.
//!
//! The modes a conversation used (`session_modes`: ask, edit, chat) live here
//! too, since they are the other thing the window says about a filed
//! conversation. They are written once, at filing, and only ever read back as a
//! sorted list.

use rusqlite::params;
use serde::Serialize;

use super::notes::conversation_title;
use super::{Result, Store, StoreError};

/// The modes a conversation can have used, in the order they are told.
pub const MODES: [&str; 3] = ["ask", "edit", "chat"];

/// One conversation filed under a note.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct NoteConversation {
    pub note_id: i64,
    pub session_id: i64,
    /// The name of the note this conversation became, else the conversation's
    /// own title, else the day it began. Never empty.
    pub title: String,
    /// How much was said: the conversation's turns, the person's and the model's.
    pub turns: i64,
    pub started_at: String,
    /// The modes the conversation used, ask, edit, chat in that order. One filed
    /// before modes were recorded reads as `["chat"]`.
    pub modes: Vec<String>,
    /// True while the page made of this conversation is not listed, so the row
    /// can offer to make a note of it.
    pub page_hidden: bool,
}

/// A comma-joined list of modes as the database hands it over (`GROUP_CONCAT`,
/// in no particular order), as the sorted list the window gets. Nothing stored
/// means chat: every filed conversation has turns, and old ones were recorded
/// before the modes were.
pub(super) fn modes_from_concat(joined: Option<String>) -> Vec<String> {
    let mut modes: Vec<String> = joined
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|m| MODES.contains(m))
        .map(str::to_string)
        .collect();
    modes.sort_by_key(|m| MODES.iter().position(|x| x == m));
    modes.dedup();
    if modes.is_empty() {
        modes.push("chat".to_string());
    }
    modes
}

impl Store {
    /// Record the modes a conversation used. Anything that is not a mode is
    /// ignored; saying one twice changes nothing. Returns how many are new.
    pub fn write_session_modes<S: AsRef<str>>(
        &self,
        session_id: i64,
        modes: &[S],
    ) -> Result<usize> {
        let mut stmt = self.conn.prepare_cached(
            "INSERT OR IGNORE INTO session_modes (session_id, mode) VALUES (?1, ?2)",
        )?;
        let mut made = 0;
        for mode in modes.iter().map(AsRef::as_ref).filter(|m| MODES.contains(m)) {
            made += stmt.execute(params![session_id, mode])?;
        }
        Ok(made)
    }

    /// The modes a filed conversation used: ask, edit, chat in that order, and
    /// `["chat"]` when none was recorded.
    pub fn session_modes(&self, session_id: i64) -> Result<Vec<String>> {
        let joined: Option<String> = self
            .conn
            .prepare_cached("SELECT GROUP_CONCAT(mode) FROM session_modes WHERE session_id = ?1")?
            .query_row([session_id], |r| r.get(0))?;
        Ok(modes_from_concat(joined))
    }

    /// Move a conversation under `note_id`, or out from under every note with
    /// `None`. Whatever it was filed under before is let go of. A note that is
    /// gone, or the conversation's own page, is refused before anything changes.
    pub fn file_conversation(&mut self, session_id: i64, note_id: Option<i64>) -> Result<()> {
        if let Some(note) = note_id {
            let takes: bool = self.conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM notes WHERE id = ?2
                                AND (source_session_id IS NULL OR source_session_id <> ?1))",
                params![session_id, note],
                |r| r.get(0),
            )?;
            if !takes {
                return Err(StoreError::Other(
                    "That conversation cannot be put under that note.".into(),
                ));
            }
        }
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM session_notes WHERE session_id = ?1", [session_id])?;
        if let Some(note) = note_id {
            tx.execute(
                "INSERT INTO session_notes (session_id, note_id) VALUES (?1, ?2)",
                params![session_id, note],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Record that this conversation belongs under these notes. A note that is gone
    /// is skipped, and so is the conversation's own note. Saying it twice changes
    /// nothing. Returns how many links are new.
    pub fn link_session_notes(&self, session_id: i64, note_ids: &[i64]) -> Result<usize> {
        let mut stmt = self.conn.prepare_cached(
            "INSERT OR IGNORE INTO session_notes (session_id, note_id)
             SELECT ?1, id FROM notes
             WHERE id = ?2 AND (source_session_id IS NULL OR source_session_id <> ?1)",
        )?;
        let mut made = 0;
        for &note in note_ids {
            made += stmt.execute(params![session_id, note])?;
        }
        Ok(made)
    }

    /// Every conversation filed under a note, grouped by note and, within a
    /// note, the longest first (most turns), the newer of two equals first.
    /// Conversations set aside are left out. Each place in the window orders and
    /// picks from this as it wants: the rail takes the newest few of a note.
    pub fn note_conversations(&self) -> Result<Vec<NoteConversation>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT l.note_id, s.id, s.title, s.started_at,
                    (SELECT COUNT(*) FROM turns t WHERE t.session_id = s.id) AS turns,
                    own.title, m.modes, own.hidden
             FROM session_notes l
             JOIN sessions s ON s.id = l.session_id
             JOIN notes n ON n.id = l.note_id
             LEFT JOIN notes own ON own.source_session_id = s.id
             LEFT JOIN (SELECT session_id, GROUP_CONCAT(mode) AS modes
                        FROM session_modes GROUP BY session_id) m ON m.session_id = s.id
             WHERE s.archived = 0
             ORDER BY l.note_id, turns DESC, s.id DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let own: Option<String> = r.get(5)?;
            let title: String = r.get(2)?;
            let started_at: String = r.get(3)?;
            let named = own.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
            Ok(NoteConversation {
                note_id: r.get(0)?,
                session_id: r.get(1)?,
                title: named.unwrap_or_else(|| conversation_title(&title, &started_at)),
                turns: r.get(4)?,
                started_at,
                modes: modes_from_concat(r.get(6)?),
                // No page of its own reads the same as one nobody asked to see.
                page_hidden: r.get::<_, Option<i64>>(7)?.unwrap_or(1) != 0,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(store: &Store, id: i64, title: &str, turns: usize) {
        store
            .conn
            .execute(
                "INSERT INTO sessions (id, started_at, ended_at, transcript, model, title)
                 VALUES (?1, '2024-03-05T10:00:00+00:00', '2024-03-05T11:00:00+00:00', 't', 'm', ?2)",
                params![id, title],
            )
            .unwrap();
        for ord in 0..turns {
            store
                .conn
                .execute(
                    "INSERT INTO turns (session_id, ord, role, text, start_byte, end_byte)
                     VALUES (?1, ?2, 'user', 'x', 0, 0)",
                    params![id, ord as i64],
                )
                .unwrap();
        }
    }

    fn note(store: &mut Store, title: &str) -> i64 {
        let id = store.create_note(None).unwrap().id;
        store.save_note(id, title, "<p>body</p>", None).unwrap();
        id
    }

    #[test]
    fn the_longest_conversation_comes_first_and_ties_go_to_the_newer() {
        let mut store = Store::open_in_memory().unwrap();
        let page = note(&mut store, "Page");
        session(&store, 1, "short", 2);
        session(&store, 2, "long", 6);
        session(&store, 3, "also two", 2);
        for s in [1, 2, 3] {
            store.link_session_notes(s, &[page]).unwrap();
        }
        let titles: Vec<_> =
            store.note_conversations().unwrap().into_iter().map(|c| (c.title, c.turns)).collect();
        assert_eq!(titles, vec![("long".into(), 6), ("also two".into(), 2), ("short".into(), 2)]);
    }

    #[test]
    fn each_note_has_its_own_conversations() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, b) = (note(&mut store, "A"), note(&mut store, "B"));
        session(&store, 1, "one", 3);
        session(&store, 2, "two", 3);
        store.link_session_notes(1, &[a, b]).unwrap();
        store.link_session_notes(2, &[b]).unwrap();
        let rows = store.note_conversations().unwrap();
        let of = |n: i64| -> Vec<i64> {
            rows.iter().filter(|c| c.note_id == n).map(|c| c.session_id).collect()
        };
        assert_eq!(of(a), vec![1]);
        assert_eq!(of(b), vec![2, 1]);
    }

    #[test]
    fn linking_twice_changes_nothing_and_a_missing_note_is_skipped() {
        let mut store = Store::open_in_memory().unwrap();
        let page = note(&mut store, "Page");
        session(&store, 1, "talk", 2);
        assert_eq!(store.link_session_notes(1, &[page, 9_999]).unwrap(), 1);
        assert_eq!(store.link_session_notes(1, &[page]).unwrap(), 0);
        assert_eq!(store.note_conversations().unwrap().len(), 1);
    }

    #[test]
    fn a_conversation_is_not_about_the_note_made_of_it() {
        let mut store = Store::open_in_memory().unwrap();
        session(&store, 1, "Talk", 2);
        store.sync_session_notes(None).unwrap();
        let own: i64 = store
            .conn
            .query_row("SELECT id FROM notes WHERE source_session_id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(store.link_session_notes(1, &[own]).unwrap(), 0);
        assert!(store.note_conversations().unwrap().is_empty());
    }

    #[test]
    fn a_conversation_is_named_for_its_note_when_it_has_one() {
        let mut store = Store::open_in_memory().unwrap();
        let page = note(&mut store, "Page");
        session(&store, 1, "", 2);
        store.link_session_notes(1, &[page]).unwrap();
        // No title anywhere: the day it began.
        assert_eq!(store.note_conversations().unwrap()[0].title, "Conversation of 2024-03-05");
        store.sync_session_notes(None).unwrap();
        let own: i64 = store
            .conn
            .query_row("SELECT id FROM notes WHERE source_session_id = 1", [], |r| r.get(0))
            .unwrap();
        store.rename_note(own, "Renamed by hand", None).unwrap();
        assert_eq!(store.note_conversations().unwrap()[0].title, "Renamed by hand");
    }

    #[test]
    fn set_aside_conversations_and_deleted_ends_drop_out() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, b) = (note(&mut store, "A"), note(&mut store, "B"));
        session(&store, 1, "kept", 2);
        session(&store, 2, "away", 2);
        store.link_session_notes(1, &[a, b]).unwrap();
        store.link_session_notes(2, &[a]).unwrap();
        store.conn.execute("UPDATE sessions SET archived = 1 WHERE id = 2", []).unwrap();
        assert_eq!(store.note_conversations().unwrap().len(), 2);
        // The note goes: its links go with it, and nothing is left to be
        // picked up by a later note that reuses the number.
        store.conn.execute("DELETE FROM notes WHERE id = ?1", [b]).unwrap();
        let rows = store.note_conversations().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].note_id, a);
    }

    fn under(store: &Store, session: i64) -> Vec<i64> {
        let rows = store.note_conversations().unwrap();
        rows.iter().filter(|c| c.session_id == session).map(|c| c.note_id).collect()
    }

    #[test]
    fn moving_a_conversation_leaves_it_under_one_note_or_none() {
        let mut store = Store::open_in_memory().unwrap();
        let (a, b, c) = (note(&mut store, "A"), note(&mut store, "B"), note(&mut store, "C"));
        session(&store, 1, "talk", 2);
        session(&store, 2, "other", 2);
        store.link_session_notes(1, &[a, b]).unwrap();
        store.link_session_notes(2, &[a]).unwrap();

        store.file_conversation(1, Some(c)).unwrap();
        assert_eq!(under(&store, 1), vec![c], "every earlier link is let go of");
        assert_eq!(under(&store, 2), vec![a], "and nobody else is moved");
        store.file_conversation(1, Some(c)).unwrap();
        assert_eq!(under(&store, 1), vec![c]);

        store.file_conversation(1, None).unwrap();
        assert!(under(&store, 1).is_empty());
    }

    #[test]
    fn a_move_that_cannot_be_made_changes_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let a = note(&mut store, "A");
        session(&store, 1, "talk", 2);
        store.link_session_notes(1, &[a]).unwrap();
        let own = store.file_session_page(1, true, None).unwrap().unwrap();

        assert!(store.file_conversation(1, Some(9_999)).is_err());
        assert!(store.file_conversation(1, Some(own)).is_err(), "never under its own page");
        assert_eq!(under(&store, 1), vec![a]);
    }

    #[test]
    fn a_page_is_hidden_only_by_the_filing_that_makes_it() {
        let mut store = Store::open_in_memory().unwrap();
        let a = note(&mut store, "A");
        session(&store, 1, "quiet", 2);
        store.link_session_notes(1, &[a]).unwrap();

        let page = store.file_session_page(1, false, None).unwrap().unwrap();
        assert!(store.note_summary(page).unwrap().hidden);
        assert!(store.note_conversations().unwrap()[0].page_hidden);
        assert_eq!(store.sync_session_notes(None).unwrap(), 0, "the page is there already");

        // Make note lists it, and filing the conversation quietly again, as
        // happens after it has been continued, does not take it away.
        assert_eq!(store.file_session_page(1, true, None).unwrap(), Some(page));
        assert!(!store.note_summary(page).unwrap().hidden);
        assert_eq!(store.file_session_page(1, false, None).unwrap(), Some(page));
        assert!(!store.note_summary(page).unwrap().hidden);
        assert!(!store.note_conversations().unwrap()[0].page_hidden);
    }

    #[test]
    fn a_page_made_by_the_sync_is_listed() {
        let mut store = Store::open_in_memory().unwrap();
        session(&store, 1, "imported", 2);
        session(&store, 2, "silent", 0);
        assert_eq!(store.sync_session_notes(None).unwrap(), 1);
        let page = store.file_session_page(1, false, None).unwrap().unwrap();
        assert!(!store.note_summary(page).unwrap().hidden);
        assert_eq!(store.file_session_page(2, false, None).unwrap(), None);
    }

    #[test]
    fn changing_a_hidden_page_lists_it_again() {
        let mut store = Store::open_in_memory().unwrap();
        session(&store, 1, "talk", 2);
        let saved = store.file_session_page(1, false, None).unwrap().unwrap();

        // A save that changes nothing is not an edit.
        let page = store.get_note(saved).unwrap();
        store.save_note(saved, &page.title, &page.body, None).unwrap();
        assert!(store.note_summary(saved).unwrap().hidden);

        store.save_note(saved, &page.title, "<p>Mine.</p>", None).unwrap();
        assert!(!store.note_summary(saved).unwrap().hidden);
    }

    #[test]
    fn renaming_a_conversation_leaves_its_hidden_page_hidden() {
        let mut store = Store::open_in_memory().unwrap();
        let a = note(&mut store, "A");
        session(&store, 1, "talk", 2);
        store.link_session_notes(1, &[a]).unwrap();
        let page = store.file_session_page(1, false, None).unwrap().unwrap();

        // The rail's Rename writes the page's title, which names the row.
        store.rename_note(page, "Kept", None).unwrap();

        let summary = store.note_summary(page).unwrap();
        assert_eq!(summary.title, "Kept");
        assert!(summary.hidden);
        let row = &store.note_conversations().unwrap()[0];
        assert_eq!((row.title.as_str(), row.page_hidden), ("Kept", true));
    }

    #[test]
    fn the_bin_takes_a_hidden_page_with_its_conversation_and_brings_it_back_hidden() {
        let mut store = Store::open_in_memory().unwrap();
        session(&store, 1, "talk", 2);
        let page = store.file_session_page(1, false, None).unwrap().unwrap();

        store.trash_session(1).unwrap();
        assert!(store.note_summary(page).is_err(), "no unseen copy is left behind");

        let entry: i64 = store.conn.query_row("SELECT id FROM trash", [], |r| r.get(0)).unwrap();
        store.trash_restore(entry, None).unwrap();
        let back: i64 = store
            .conn
            .query_row("SELECT hidden FROM notes WHERE source_session_id IS NOT NULL", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(back, 1);
    }

    #[test]
    fn a_database_from_before_hidden_pages_lists_all_of_them() {
        let dir = std::env::temp_dir().join(format!("aigraph-hidden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("aigraph.db");
        let id = {
            let mut store = Store::open(&path).unwrap();
            let id = note(&mut store, "Old");
            store.conn.execute_batch("ALTER TABLE notes DROP COLUMN hidden;").unwrap();
            id
        };
        let store = Store::open(&path).unwrap();
        assert!(!store.note_summary(id).unwrap().hidden);
        drop(store);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn modes_are_written_read_back_and_listed_in_the_told_order() {
        let store = Store::open_in_memory().unwrap();
        session(&store, 1, "talk", 2);
        // Written out of order, with a repeat and something that is no mode.
        assert_eq!(store.write_session_modes(1, &["chat", "ask", "ask", "sing"]).unwrap(), 2);
        assert_eq!(store.write_session_modes(1, &["edit"]).unwrap(), 1);
        assert_eq!(store.session_modes(1).unwrap(), vec!["ask", "edit", "chat"]);
    }

    #[test]
    fn a_conversation_with_no_modes_recorded_reads_as_chat() {
        let mut store = Store::open_in_memory().unwrap();
        session(&store, 1, "old", 2);
        assert_eq!(store.session_modes(1).unwrap(), vec!["chat"]);
        // And so does its row in the lists.
        let page = note(&mut store, "Page");
        store.link_session_notes(1, &[page]).unwrap();
        assert_eq!(store.note_conversations().unwrap()[0].modes, vec!["chat"]);
    }

    #[test]
    fn the_modes_ride_on_the_note_conversation_and_the_session_list() {
        let mut store = Store::open_in_memory().unwrap();
        let page = note(&mut store, "Page");
        session(&store, 1, "asked", 4);
        session(&store, 2, "plain", 2);
        store.link_session_notes(1, &[page]).unwrap();
        store.link_session_notes(2, &[page]).unwrap();
        store.write_session_modes(1, &["edit", "chat"]).unwrap();
        let rows = store.note_conversations().unwrap();
        let of = |id: i64| rows.iter().find(|c| c.session_id == id).unwrap().modes.clone();
        assert_eq!(of(1), vec!["edit", "chat"]);
        assert_eq!(of(2), vec!["chat"]);

        let listed = store.list_sessions(10, None).unwrap();
        let listed_modes = |id: i64| listed.iter().find(|s| s.id == id).unwrap().modes.clone();
        assert_eq!(listed_modes(1), vec!["edit", "chat"]);
        assert_eq!(listed_modes(2), vec!["chat"]);
    }

    #[test]
    fn the_modes_go_with_the_conversation() {
        let store = Store::open_in_memory().unwrap();
        session(&store, 1, "gone", 2);
        store.write_session_modes(1, &["ask", "chat"]).unwrap();
        store.conn.execute("DELETE FROM sessions WHERE id = 1", []).unwrap();
        let left: i64 =
            store.conn.query_row("SELECT COUNT(*) FROM session_modes", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0, "the rows cascade with the conversation");
    }

    #[test]
    fn the_table_only_takes_the_three_modes() {
        let store = Store::open_in_memory().unwrap();
        session(&store, 1, "talk", 2);
        let refused = store
            .conn
            .execute("INSERT INTO session_modes (session_id, mode) VALUES (1, 'sing')", [])
            .is_err();
        assert!(refused);
    }
}
