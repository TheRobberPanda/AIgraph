//! Notes in the database: pages the person writes, and the conversations that
//! are also pages.
//!
//! What a body may contain, and how it reads as plain text or markdown, is
//! `crate::notes`; this is only rows.

use std::path::Path;

use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension, Row};
use serde::Serialize;

use super::{Result, Store, StoreError, ROOT_FOLDER};
use crate::notes;

/// How much of a note a list row shows.
const PREVIEW_CHARS: usize = 140;

/// A whole note, as the editor opens it.
#[derive(Debug, Clone, Serialize)]
pub struct Note {
    pub id: i64,
    pub folder_id: i64,
    pub title: String,
    /// The sanitised HTML subset described in `crate::notes`.
    pub body: String,
    /// The conversation this page began as, if it did.
    pub source_session_id: Option<i64>,
    /// 0..1, once something has rated it.
    pub quality: Option<f64>,
    pub quality_why: String,
    pub archived: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// A note as a list shows it: no body, a line of preview in its place.
#[derive(Debug, Clone, Serialize)]
pub struct NoteSummary {
    pub id: i64,
    pub folder_id: i64,
    pub title: String,
    pub preview: String,
    pub source_session_id: Option<i64>,
    pub quality: Option<f64>,
    pub words: usize,
    pub archived: bool,
    pub updated_at: String,
}

const GET_NOTE: &str = "SELECT id, folder_id, title, body, source_session_id, quality,
                               quality_why, archived, created_at, updated_at
                        FROM notes WHERE id = ?1";

const SUMMARY_COLUMNS: &str = "id, folder_id, title, body, source_session_id, quality, archived,
                               updated_at";

fn note_from_row(r: &Row) -> rusqlite::Result<Note> {
    Ok(Note {
        id: r.get(0)?,
        folder_id: r.get(1)?,
        title: r.get(2)?,
        body: r.get(3)?,
        source_session_id: r.get(4)?,
        quality: r.get(5)?,
        quality_why: r.get(6)?,
        archived: r.get::<_, i64>(7)? != 0,
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
    })
}

/// Reads the columns of [`SUMMARY_COLUMNS`] in that order.
fn summary_from_row(r: &Row) -> rusqlite::Result<NoteSummary> {
    let body: String = r.get(3)?;
    let (preview, words) = notes::summarise(&body, PREVIEW_CHARS);
    Ok(NoteSummary {
        id: r.get(0)?,
        folder_id: r.get(1)?,
        title: r.get(2)?,
        preview,
        source_session_id: r.get(4)?,
        quality: r.get(5)?,
        words,
        archived: r.get::<_, i64>(6)? != 0,
        updated_at: r.get(7)?,
    })
}

fn missing(id: i64) -> StoreError {
    StoreError::Other(format!("note {id} does not exist"))
}

/// One line, at most [`notes::MAX_TITLE_CHARS`] long. Whitespace is left as
/// typed: a title being edited must not lose its trailing space under the
/// cursor.
fn clean_title(title: &str) -> String {
    title.replace(['\r', '\n'], " ").chars().take(notes::MAX_TITLE_CHARS).collect()
}

/// What a conversation is called as a note: its own title, or the day it began.
fn conversation_title(title: &str, started_at: &str) -> String {
    let title = clean_title(title.trim());
    if !title.is_empty() {
        return title;
    }
    let day = DateTime::parse_from_rfc3339(started_at)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .ok()
        .or_else(|| {
            started_at
                .get(..10)
                .filter(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok())
                .map(str::to_string)
        });
    match day {
        Some(day) => format!("Conversation of {day}"),
        None => "Conversation".to_string(),
    }
}

impl Store {
    /// Notes, newest edit first. `None` means every folder.
    pub fn list_notes(&self, folder: Option<i64>, archived: bool) -> Result<Vec<NoteSummary>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SUMMARY_COLUMNS} FROM notes
             WHERE (?1 IS NULL OR folder_id = ?1) AND archived = ?2
             ORDER BY updated_at DESC, id DESC"
        ))?;
        let rows = stmt.query_map(params![folder, archived as i64], summary_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_note(&self, id: i64) -> Result<Note> {
        let mut stmt = self.conn.prepare_cached(GET_NOTE)?;
        stmt.query_row([id], note_from_row).optional()?.ok_or_else(|| missing(id))
    }

    fn note_summary(&self, id: i64) -> Result<NoteSummary> {
        let mut stmt = self
            .conn
            .prepare_cached(&format!("SELECT {SUMMARY_COLUMNS} FROM notes WHERE id = ?1"))?;
        stmt.query_row([id], summary_from_row).optional()?.ok_or_else(|| missing(id))
    }

    /// A new, empty note. A folder that is gone lands in Root, as it does when
    /// folders are merged.
    pub fn create_note(&mut self, folder: Option<i64>) -> Result<Note> {
        let folder = match folder {
            Some(id)
                if self
                    .conn
                    .query_row("SELECT 1 FROM folders WHERE id = ?1", [id], |_| Ok(()))
                    .optional()?
                    .is_some() =>
            {
                id
            }
            _ => ROOT_FOLDER,
        };
        let now = Utc::now().to_rfc3339();
        self.conn.execute(
            "INSERT INTO notes (folder_id, created_at, updated_at) VALUES (?1, ?2, ?2)",
            params![folder, now],
        )?;
        self.get_note(self.conn.last_insert_rowid())
    }

    /// Store what the editor sent.
    ///
    /// The body is sanitised here, on the way in, so nothing the page hands over
    /// can reach the database unfiltered. `updated_at` moves only when the title
    /// or the cleaned body differ from what is stored: the editor saves on a
    /// timer, and a save that changed nothing must not push the note to the top
    /// of the list. The markdown copy is rewritten either way, so one that was
    /// deleted comes back.
    pub fn save_note(
        &mut self,
        id: i64,
        title: &str,
        body: &str,
        notes_dir: Option<&Path>,
    ) -> Result<NoteSummary> {
        if body.len() > notes::MAX_BODY_BYTES {
            return Err(StoreError::Other(format!(
                "That note is too long to save ({} bytes; the limit is {}).",
                body.len(),
                notes::MAX_BODY_BYTES
            )));
        }
        let title = clean_title(title);
        let body = notes::sanitise(body);

        let (old_title, old_body): (String, String) = self
            .conn
            .query_row("SELECT title, body FROM notes WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?
            .ok_or_else(|| missing(id))?;
        if old_title != title || old_body != body {
            self.conn.execute(
                "UPDATE notes SET title = ?2, body = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, title, body, Utc::now().to_rfc3339()],
            )?;
        }
        if let Some(dir) = notes_dir {
            notes::write_mirror(dir, id, &title, &body);
        }
        self.note_summary(id)
    }

    /// Put a note out of the way, or bring it back. Not an edit, so it does not
    /// move the note in the list.
    pub fn archive_note(&mut self, id: i64, archived: bool) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE notes SET archived = ?2 WHERE id = ?1",
            params![id, archived as i64],
        )?;
        if changed == 0 {
            return Err(missing(id));
        }
        Ok(())
    }

    /// Give every finished conversation that has none a note of its own, and say
    /// how many were made.
    ///
    /// A conversation is finished once it is in `sessions` with an `ended_at`:
    /// `archive_session` and `extend_session` are the only writers and both set
    /// it, and the conversation being had now lives in the journal until Done.
    /// One in the bin has no row here at all (see `trash_session`), so it is
    /// skipped without being asked about.
    ///
    /// A note made here is never touched again. The person may have edited it,
    /// and the transcript it came from is not altered by any of this: evidence
    /// offsets point into it. `source_session_id` and its unique index are what
    /// make a second run a no-op, including when two overlap.
    pub fn sync_session_notes(&mut self, notes_dir: Option<&Path>) -> Result<usize> {
        struct Pending {
            id: i64,
            started_at: String,
            ended_at: Option<String>,
            title: String,
            archived: bool,
            folder: i64,
        }
        let pending: Vec<Pending> = {
            let mut stmt = self.conn.prepare_cached(
                "SELECT s.id, s.started_at, s.ended_at, s.title, s.archived,
                        COALESCE((SELECT f.id FROM folders f WHERE f.id = s.folder_id), 1)
                 FROM sessions s
                 WHERE s.ended_at IS NOT NULL
                   AND EXISTS (SELECT 1 FROM turns t WHERE t.session_id = s.id)
                   AND NOT EXISTS (SELECT 1 FROM notes n WHERE n.source_session_id = s.id)
                 ORDER BY s.id",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok(Pending {
                    id: r.get(0)?,
                    started_at: r.get(1)?,
                    ended_at: r.get(2)?,
                    title: r.get(3)?,
                    archived: r.get::<_, i64>(4)? != 0,
                    folder: r.get(5)?,
                })
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if pending.is_empty() {
            return Ok(0);
        }

        let tx = self.conn.transaction()?;
        let mut created: Vec<(i64, String, String)> = Vec::new();
        for s in pending {
            let turns: Vec<(String, String)> = {
                let mut stmt = tx.prepare_cached(
                    "SELECT role, text FROM turns WHERE session_id = ?1 ORDER BY ord",
                )?;
                let rows = stmt.query_map([s.id], |r| Ok((r.get(0)?, r.get(1)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let body = notes::conversation_body(
                turns.iter().map(|(role, text)| (role == "assistant", text.as_str())),
            );
            let title = conversation_title(&s.title, &s.started_at);
            let now = Utc::now().to_rfc3339();
            let started = if s.started_at.trim().is_empty() { now.clone() } else { s.started_at };
            let ended = s.ended_at.filter(|e| !e.trim().is_empty()).unwrap_or(now);
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO notes
                   (folder_id, title, body, source_session_id, archived, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![s.folder, title, body, s.id, s.archived as i64, started, ended],
            )?;
            if inserted > 0 {
                created.push((tx.last_insert_rowid(), title, body));
            }
        }
        tx.commit()?;

        if let Some(dir) = notes_dir {
            for (id, title, body) in &created {
                notes::write_mirror(dir, *id, title, body);
            }
        }
        Ok(created.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::types::{Message, Role};
    use crate::session::transcript;

    /// File a conversation straight into the tables, so a test can say exactly
    /// what it looks like (a missing `ended_at`, an empty title).
    fn file(
        store: &Store,
        id: i64,
        title: &str,
        started_at: &str,
        ended_at: Option<&str>,
        turns: &[(&str, &str)],
    ) {
        store
            .conn
            .execute(
                "INSERT INTO sessions (id, started_at, ended_at, transcript, model, title)
                 VALUES (?1, ?2, ?3, 't', 'm', ?4)",
                params![id, started_at, ended_at, title],
            )
            .unwrap();
        for (ord, (role, text)) in turns.iter().enumerate() {
            store
                .conn
                .execute(
                    "INSERT INTO turns (session_id, ord, role, text, start_byte, end_byte)
                     VALUES (?1, ?2, ?3, ?4, 0, 0)",
                    params![id, ord as i64, role, text],
                )
                .unwrap();
        }
    }

    fn set_updated(store: &Store, id: i64, at: &str) {
        store
            .conn
            .execute("UPDATE notes SET updated_at = ?2 WHERE id = ?1", params![id, at])
            .unwrap();
    }

    fn temp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("aigraph-{name}-{}", std::process::id()))
    }

    #[test]
    fn a_new_note_is_empty_and_in_root() {
        let mut store = Store::open_in_memory().unwrap();
        let n = store.create_note(None).unwrap();
        assert_eq!((n.folder_id, n.title.as_str(), n.body.as_str()), (ROOT_FOLDER, "", ""));
        assert_eq!(n.source_session_id, None);
        assert_eq!(n.quality, None);
        assert!(!n.archived);
        assert_eq!(n.created_at, n.updated_at);
        assert!(DateTime::parse_from_rfc3339(&n.created_at).is_ok());
        assert_eq!(store.get_note(n.id).unwrap().id, n.id);
    }

    #[test]
    fn a_new_note_goes_to_the_folder_asked_for_or_root_if_it_is_gone() {
        let mut store = Store::open_in_memory().unwrap();
        let folder = store.create_folder("Ideas").unwrap();
        assert_eq!(store.create_note(Some(folder)).unwrap().folder_id, folder);
        assert_eq!(store.create_note(Some(9_999)).unwrap().folder_id, ROOT_FOLDER);
    }

    #[test]
    fn a_missing_note_is_an_error_not_a_panic() {
        let mut store = Store::open_in_memory().unwrap();
        assert!(store.get_note(5).is_err());
        assert!(store.save_note(5, "t", "<p>b</p>", None).is_err());
        assert!(store.archive_note(5, true).is_err());
    }

    #[test]
    fn saving_cleans_the_body_and_the_title_and_returns_the_list_row() {
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_note(None).unwrap().id;
        let s = store
            .save_note(
                id,
                "A\ntitle ",
                "<div onclick=x>One <b>two</b></div><script>x</script>",
                None,
            )
            .unwrap();
        assert_eq!(s.title, "A title ");
        assert_eq!(s.preview, "One two");
        assert_eq!(s.words, 2);
        let n = store.get_note(id).unwrap();
        assert_eq!(n.body, "<p>One <strong>two</strong></p>");

        let long = "x".repeat(300);
        let s = store.save_note(id, &long, "", None).unwrap();
        assert_eq!(s.title.chars().count(), notes::MAX_TITLE_CHARS);
    }

    #[test]
    fn a_body_that_is_too_big_is_refused_and_the_note_left_alone() {
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_note(None).unwrap().id;
        store.save_note(id, "keep", "<p>kept</p>", None).unwrap();
        let huge = "a".repeat(notes::MAX_BODY_BYTES + 1);
        assert!(store.save_note(id, "new", &huge, None).is_err());
        let n = store.get_note(id).unwrap();
        assert_eq!((n.title.as_str(), n.body.as_str()), ("keep", "<p>kept</p>"));
        let edge = "a".repeat(notes::MAX_BODY_BYTES);
        assert!(store.save_note(id, "new", &edge, None).is_ok());
    }

    #[test]
    fn a_save_that_changes_nothing_does_not_move_the_note() {
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_note(None).unwrap().id;
        store.save_note(id, "T", "<p>body</p>", None).unwrap();
        let old = "2020-01-01T00:00:00+00:00";
        set_updated(&store, id, old);

        // The same words, written the way a page might hand them back.
        let s = store.save_note(id, "T", "<div>body</div>", None).unwrap();
        assert_eq!(s.updated_at, old);
        assert_eq!(store.get_note(id).unwrap().updated_at, old);

        let s = store.save_note(id, "T", "<p>body, more</p>", None).unwrap();
        assert_ne!(s.updated_at, old);
        assert!(s.updated_at.as_str() > old);

        set_updated(&store, id, old);
        let s = store.save_note(id, "T2", "<p>body, more</p>", None).unwrap();
        assert_ne!(s.updated_at, old, "a new title alone is a change");
    }

    #[test]
    fn the_list_is_newest_edit_first_and_filtered_by_folder_and_archive() {
        let mut store = Store::open_in_memory().unwrap();
        let folder = store.create_folder("Ideas").unwrap();
        let a = store.create_note(None).unwrap().id;
        let b = store.create_note(Some(folder)).unwrap().id;
        let c = store.create_note(None).unwrap().id;
        let d = store.create_note(None).unwrap().id;
        set_updated(&store, a, "2024-01-01T00:00:00+00:00");
        set_updated(&store, b, "2024-03-01T00:00:00+00:00");
        set_updated(&store, c, "2024-02-01T00:00:00+00:00");
        set_updated(&store, d, "2024-02-01T00:00:00+00:00");

        fn ids(store: &Store, folder: Option<i64>, archived: bool) -> Vec<i64> {
            store.list_notes(folder, archived).unwrap().iter().map(|n| n.id).collect()
        }
        assert_eq!(ids(&store, None, false), vec![b, d, c, a], "ties go to the later id");
        assert_eq!(ids(&store, Some(folder), false), vec![b]);
        assert_eq!(ids(&store, Some(ROOT_FOLDER), false), vec![d, c, a]);

        store.archive_note(c, true).unwrap();
        assert_eq!(ids(&store, None, false), vec![b, d, a]);
        assert_eq!(ids(&store, None, true), vec![c]);
        assert!(store.list_notes(Some(folder), true).unwrap().is_empty());
        assert!(store.list_notes(None, true).unwrap()[0].archived);
    }

    #[test]
    fn archiving_is_reversible_and_is_not_an_edit() {
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_note(None).unwrap().id;
        let old = "2020-01-01T00:00:00+00:00";
        set_updated(&store, id, old);
        store.archive_note(id, true).unwrap();
        let n = store.get_note(id).unwrap();
        assert!(n.archived);
        assert_eq!(n.updated_at, old);
        store.archive_note(id, false).unwrap();
        assert!(!store.get_note(id).unwrap().archived);
    }

    #[test]
    fn saving_writes_the_markdown_copy() {
        let dir = temp("notes-save");
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_note(None).unwrap().id;
        store
            .save_note(id, "Title", "<p>one <span class=\"ai\">two</span></p>", Some(&dir))
            .unwrap();
        let md = std::fs::read_to_string(dir.join(format!("{id}.md"))).unwrap();
        assert_eq!(md, "# Title\n\none <ai>two</ai>\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    // -- conversations as notes ------------------------------------------------

    #[test]
    fn a_conversation_becomes_a_note_with_the_assistant_marked() {
        let mut store = Store::open_in_memory().unwrap();
        let folder = store.create_folder("Work").unwrap();
        file(
            &store,
            1,
            "Debt binds",
            "2024-05-06T10:00:00+00:00",
            Some("2024-05-06T10:30:00+00:00"),
            &[
                ("user", "debt is a promise\nabout time\n\nand I mean a < b"),
                ("assistant", "Whose time?"),
                ("user", "theirs"),
            ],
        );
        store.set_session_folder(1, folder).unwrap();
        store.set_session_archived(1, true).unwrap();

        assert_eq!(store.sync_session_notes(None).unwrap(), 1);
        let notes = store.list_notes(None, true).unwrap();
        assert_eq!(notes.len(), 1);
        let n = store.get_note(notes[0].id).unwrap();
        assert_eq!(n.title, "Debt binds");
        assert_eq!(n.folder_id, folder);
        assert_eq!(n.source_session_id, Some(1));
        assert!(n.archived);
        assert_eq!(n.created_at, "2024-05-06T10:00:00+00:00");
        assert_eq!(n.updated_at, "2024-05-06T10:30:00+00:00");
        assert_eq!(
            n.body,
            "<p>debt is a promise<br>about time</p><p>and I mean a &lt; b</p>\
             <p><span class=\"ai\">Whose time?</span></p><p>theirs</p>"
        );
        assert_eq!(
            notes[0].preview,
            "debt is a promise about time and I mean a < b Whose time? theirs"
        );
    }

    #[test]
    fn an_untitled_conversation_is_named_for_its_day() {
        let mut store = Store::open_in_memory().unwrap();
        file(
            &store,
            1,
            "",
            "2024-05-06T23:59:00+00:00",
            Some("2024-05-07T00:10:00+00:00"),
            &[("user", "hi")],
        );
        file(&store, 2, "  ", "not a date", Some("x"), &[("user", "hi")]);
        file(&store, 3, "", "2024-09-01", Some("x"), &[("user", "hi")]);
        assert_eq!(store.sync_session_notes(None).unwrap(), 3);
        let titles: Vec<String> = [1, 2, 3].iter().map(|s| title_for_session(&store, *s)).collect();
        assert_eq!(
            titles,
            vec!["Conversation of 2024-05-06", "Conversation", "Conversation of 2024-09-01"]
        );
    }

    fn title_for_session(store: &Store, session: i64) -> String {
        store
            .conn
            .query_row("SELECT title FROM notes WHERE source_session_id = ?1", [session], |r| {
                r.get(0)
            })
            .unwrap()
    }

    #[test]
    fn a_second_sync_makes_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        file(
            &store,
            1,
            "A",
            "2024-01-01T00:00:00+00:00",
            Some("2024-01-01T01:00:00+00:00"),
            &[("user", "x")],
        );
        file(
            &store,
            2,
            "B",
            "2024-01-02T00:00:00+00:00",
            Some("2024-01-02T01:00:00+00:00"),
            &[("user", "y")],
        );
        assert_eq!(store.sync_session_notes(None).unwrap(), 2);
        assert_eq!(store.sync_session_notes(None).unwrap(), 0);
        assert_eq!(store.list_notes(None, false).unwrap().len(), 2);
    }

    #[test]
    fn a_conversation_with_no_turns_or_no_end_gets_no_note() {
        let mut store = Store::open_in_memory().unwrap();
        file(
            &store,
            1,
            "Empty",
            "2024-01-01T00:00:00+00:00",
            Some("2024-01-01T01:00:00+00:00"),
            &[],
        );
        file(&store, 2, "Unfinished", "2024-01-01T00:00:00+00:00", None, &[("user", "x")]);
        assert_eq!(store.sync_session_notes(None).unwrap(), 0);
        assert!(store.list_notes(None, false).unwrap().is_empty());

        // Once it ends it is picked up.
        store
            .conn
            .execute("UPDATE sessions SET ended_at = '2024-01-01T02:00:00+00:00' WHERE id = 2", [])
            .unwrap();
        assert_eq!(store.sync_session_notes(None).unwrap(), 1);
    }

    #[test]
    fn a_conversation_in_the_bin_gets_no_note_and_its_note_stays_when_it_goes() {
        let mut store = Store::open_in_memory().unwrap();
        file(
            &store,
            1,
            "Binned",
            "2024-01-01T00:00:00+00:00",
            Some("2024-01-01T01:00:00+00:00"),
            &[("user", "a")],
        );
        file(
            &store,
            2,
            "Kept",
            "2024-01-01T00:00:00+00:00",
            Some("2024-01-01T01:00:00+00:00"),
            &[("user", "b")],
        );
        store.trash_session(1).unwrap();
        assert_eq!(store.sync_session_notes(None).unwrap(), 1);
        assert_eq!(title_for_session(&store, 2), "Kept");

        // The note outlives its conversation: it is the person's now.
        store.trash_session(2).unwrap();
        let n = &store.list_notes(None, false).unwrap()[0];
        assert_eq!(n.title, "Kept");
        assert_eq!(n.source_session_id, None);
        assert_eq!(store.sync_session_notes(None).unwrap(), 0);
    }

    #[test]
    fn an_edited_note_is_never_overwritten_by_a_later_sync() {
        let mut store = Store::open_in_memory().unwrap();
        file(
            &store,
            1,
            "Talk",
            "2024-01-01T00:00:00+00:00",
            Some("2024-01-01T01:00:00+00:00"),
            &[("user", "first")],
        );
        store.sync_session_notes(None).unwrap();
        let id = store.list_notes(None, false).unwrap()[0].id;
        store.save_note(id, "My own title", "<p>my own words</p>", None).unwrap();

        // The conversation is picked back up and grows; its title is changed.
        store
            .conn
            .execute(
                "INSERT INTO turns (session_id, ord, role, text, start_byte, end_byte)
                 VALUES (1, 1, 'assistant', 'more', 0, 0)",
                [],
            )
            .unwrap();
        store.conn.execute("UPDATE sessions SET title = 'Renamed' WHERE id = 1", []).unwrap();
        assert_eq!(store.sync_session_notes(None).unwrap(), 0);

        let n = store.get_note(id).unwrap();
        assert_eq!((n.title.as_str(), n.body.as_str()), ("My own title", "<p>my own words</p>"));
    }

    #[test]
    fn syncing_writes_a_markdown_copy_of_each_new_note() {
        let dir = temp("notes-sync");
        let mut store = Store::open_in_memory().unwrap();
        file(
            &store,
            1,
            "Talk",
            "2024-01-01T00:00:00+00:00",
            Some("2024-01-01T01:00:00+00:00"),
            &[("user", "hello"), ("assistant", "hi")],
        );
        store.sync_session_notes(Some(&dir)).unwrap();
        let id = store.list_notes(None, false).unwrap()[0].id;
        let md = std::fs::read_to_string(dir.join(format!("{id}.md"))).unwrap();
        assert_eq!(md, "# Talk\n\nhello\n\n<ai>hi</ai>\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The real path: a conversation filed the way Done files it is picked up,
    /// without the test saying anything about `ended_at`.
    #[test]
    fn a_conversation_filed_by_done_is_found() {
        let mut store = Store::open_in_memory().unwrap();
        let rendered = transcript::render(&[
            Message { role: Role::User, content: "latency is the problem".into() },
            Message { role: Role::Assistant, content: "say more".into() },
        ]);
        store.archive_session(&rendered, "m", Utc::now(), None).unwrap();
        assert_eq!(store.sync_session_notes(None).unwrap(), 1);
        let n = store.get_note(store.list_notes(None, false).unwrap()[0].id).unwrap();
        assert_eq!(
            n.body,
            "<p>latency is the problem</p><p><span class=\"ai\">say more</span></p>"
        );
        assert!(n.title.starts_with("Conversation of "));
    }

    // -- folders ---------------------------------------------------------------

    #[test]
    fn deleting_or_merging_a_folder_takes_its_notes_along() {
        let mut store = Store::open_in_memory().unwrap();
        let a = store.create_folder("A").unwrap();
        let b = store.create_folder("B").unwrap();
        let in_a = store.create_note(Some(a)).unwrap().id;
        let in_b = store.create_note(Some(b)).unwrap().id;

        store.merge_folders(a, b).unwrap();
        assert_eq!(store.get_note(in_a).unwrap().folder_id, b);

        store.delete_folder(b).unwrap();
        assert_eq!(store.get_note(in_a).unwrap().folder_id, ROOT_FOLDER);
        assert_eq!(store.get_note(in_b).unwrap().folder_id, ROOT_FOLDER);
    }
}
