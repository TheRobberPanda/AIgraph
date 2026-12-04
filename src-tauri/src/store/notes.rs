//! Notes in the database: pages the person writes, and the conversations that
//! are also pages.
//!
//! What a body may contain, and how it reads as plain text or markdown, is
//! `crate::notes`; this is only rows.

use std::path::Path;

use chrono::{DateTime, Utc};
use rusqlite::{params, OptionalExtension, Row, Transaction};
use serde::Serialize;

use super::{Result, Store, StoreError, ROOT_FOLDER};
use crate::notes;

/// How much of a note a list row shows.
const PREVIEW_CHARS: usize = 140;

/// How much of an untitled note names it in the bin.
const BIN_LABEL_CHARS: usize = 60;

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
    /// How much of the person's words has been put on the map, as for
    /// [`NoteSummary::map_state`]; the editor says it under the title.
    pub map_state: String,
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
    /// The sentence the rating came with. Empty until rated.
    pub quality_why: String,
    pub words: usize,
    pub archived: bool,
    pub updated_at: String,
    /// How much of the person's words has been put on the map: `empty` (none of
    /// their own words, no label), `none`, `slightly`, `partly`, `mostly` or
    /// `mapped` (`notes::mapping::map_state`).
    pub map_state: String,
    /// A conversation's page that has not been asked for: the rail's list leaves
    /// it out and shows the conversation instead (see `notes.hidden` in the
    /// schema).
    pub hidden: bool,
    /// Kept at the top of the list.
    pub pinned: bool,
    /// The one word it is tagged with, empty for none.
    pub tag: String,
}

/// What a paragraph said before the model rewrote it (see `note_versions` in
/// the schema). `pid` is the paragraph's id in the body, `html` its inside.
#[derive(Debug, Clone, Serialize)]
pub struct NoteVersion {
    pub id: i64,
    pub pid: String,
    /// `original` (the writer's paragraph before the model's words went over it),
    /// `ai` (what the model wrote into it) or `edited` (the paragraph after the
    /// writer changed model text that was still yellow).
    pub kind: String,
    pub html: String,
    pub created_at: String,
}

/// An editor's note on one paragraph.
#[derive(Debug, Clone, Serialize)]
pub struct NoteComment {
    pub id: i64,
    pub pid: String,
    pub text: String,
    pub created_at: String,
}

/// The kinds of version a row may be.
const VERSION_KINDS: [&str; 3] = ["original", "ai", "edited"];

/// An `edited` row younger than this is rewritten by the next save of the same
/// paragraph instead of being followed by another: autosave runs every second or
/// so while someone types, and a history is not a keystroke log.
const EDITED_DEBOUNCE_SECS: i64 = 60;

/// How many `edited` rows one paragraph keeps. Older ones go; `original` and
/// `ai` rows never do.
const EDITED_KEEP: i64 = 50;

/// The longest comment kept. The editor's own are far shorter
/// (`notes::polish::MAX_COMMENT_CHARS`); this is only a bound.
const MAX_COMMENT_CHARS: usize = 1_000;

/// What `title_candidate` found worth naming: the writer's words, and the number
/// they are remembered by so that the same words are never named twice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleCandidate {
    pub words: String,
    pub hash: i64,
}

/// A note read for a model: its plain text, and the `updated_at` that text was
/// current at, so a rating made from it can say what it was made from.
#[derive(Debug, Clone)]
pub struct NoteText {
    pub id: i64,
    pub title: String,
    pub text: String,
    pub words: usize,
    pub updated_at: String,
}

const GET_NOTE: &str = "SELECT id, folder_id, title, body, source_session_id, quality,
                               quality_why, archived, created_at, updated_at
                        FROM notes WHERE id = ?1";

const SUMMARY_COLUMNS: &str = "id, folder_id, title, body, source_session_id, quality, archived,
                               updated_at, quality_why, hidden, pinned, tag";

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
        map_state: String::new(),
    })
}

/// What of each note's paragraphs is in its log, for the notes being listed: note
/// id, then paragraph id to hash (`note_map_paras`).
type MapIndex = std::collections::HashMap<i64, std::collections::HashMap<String, i64>>;

/// Reads the columns of [`SUMMARY_COLUMNS`] in that order. `mapped` is what is
/// known of the notes' logs, read for all of them at once.
fn summary_from_row(r: &Row, mapped: &MapIndex) -> rusqlite::Result<NoteSummary> {
    let id: i64 = r.get(0)?;
    let body: String = r.get(3)?;
    let (preview, words) = notes::summarise(&body, PREVIEW_CHARS);
    let none = std::collections::HashMap::new();
    let map_state = notes::mapping::map_state(
        &notes::mapping::paragraphs(&body),
        mapped.get(&id).unwrap_or(&none),
    )
    .to_string();
    Ok(NoteSummary {
        id,
        folder_id: r.get(1)?,
        title: r.get(2)?,
        preview,
        source_session_id: r.get(4)?,
        quality: r.get(5)?,
        quality_why: r.get(8)?,
        words,
        archived: r.get::<_, i64>(6)? != 0,
        updated_at: r.get(7)?,
        map_state,
        hidden: r.get::<_, i64>(9)? != 0,
        pinned: r.get::<_, i64>(10)? != 0,
        tag: r.get(11)?,
    })
}

/// For notes with no words of their own: what the person said first in the
/// conversation the note is about. `?1` is the notes' ids joined by commas
/// (one static statement, so it can be cached whatever their number). The
/// conversation is the longest one linked to the note by `session_notes`
/// (most turns, the newer of two equals), set-aside ones left out, else the
/// conversation the note was made from. Notes with no conversation, or one
/// the person said nothing in, have no row.
const CONVERSATION_OPENINGS: &str = "
    SELECT pick.note_id,
           (SELECT t.text FROM turns t
             WHERE t.session_id = pick.session_id AND t.role = 'user' AND TRIM(t.text) <> ''
             ORDER BY t.ord LIMIT 1)
    FROM (
        SELECT n.id AS note_id,
               COALESCE(
                   (SELECT l.session_id FROM session_notes l
                      JOIN sessions s ON s.id = l.session_id
                     WHERE l.note_id = n.id AND s.archived = 0
                     ORDER BY (SELECT COUNT(*) FROM turns c WHERE c.session_id = s.id) DESC,
                              s.id DESC
                     LIMIT 1),
                   n.source_session_id) AS session_id
        FROM notes n
        WHERE instr(',' || ?1 || ',', ',' || n.id || ',') > 0
    ) pick
    WHERE pick.session_id IS NOT NULL";

/// Reads `id, title, body, updated_at`.
fn text_from_row(r: &Row) -> rusqlite::Result<NoteText> {
    let body: String = r.get(2)?;
    let text = notes::to_plain(&body);
    Ok(NoteText {
        id: r.get(0)?,
        title: r.get(1)?,
        words: text.split_whitespace().count(),
        text,
        updated_at: r.get(3)?,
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

/// Keep the new content of paragraphs the writer changed while they held model
/// text (`notes::versions::edited_paragraphs`) as `edited` versions: `(pid, inner
/// html)` each. Called by `save_note` inside its transaction.
///
/// - Content a paragraph already has a version of (any kind) is not kept twice.
///   Putting the original back, or typing back to what the model wrote, is a
///   step into history that is already there; and it keeps a Restore from the
///   history window, which writes the text it puts in itself, from being folded
///   into the row that holds what it replaced.
/// - An `edited` row that is the paragraph's latest and younger than
///   [`EDITED_DEBOUNCE_SECS`] is rewritten in place (text and time) rather than
///   followed by another, so that typing is one row, not one per autosave.
/// - Past [`EDITED_KEEP`] `edited` rows the oldest go. Only `edited` ones: the
///   writer's original and the model's wording are never deleted.
fn record_edited_snapshots(
    conn: &rusqlite::Connection,
    note_id: i64,
    edited: &[(String, String)],
) -> Result<()> {
    let now = Utc::now();
    for (pid, html) in edited {
        let html = notes::sanitise_inner(html);
        let kept = conn
            .prepare_cached(
                "SELECT 1 FROM note_versions WHERE note_id = ?1 AND pid = ?2 AND html = ?3 LIMIT 1",
            )?
            .query_row(params![note_id, pid, html], |_| Ok(()))
            .optional()?
            .is_some();
        if kept {
            continue;
        }
        let latest: Option<(i64, String, String)> = conn
            .prepare_cached(
                "SELECT id, kind, created_at FROM note_versions
                 WHERE note_id = ?1 AND pid = ?2 ORDER BY id DESC LIMIT 1",
            )?
            .query_row(params![note_id, pid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        if let Some((row, kind, at)) = latest {
            let fresh = DateTime::parse_from_rfc3339(&at)
                .is_ok_and(|t| (now - t.with_timezone(&Utc)).num_seconds() < EDITED_DEBOUNCE_SECS);
            if kind == "edited" && fresh {
                conn.execute(
                    "UPDATE note_versions SET html = ?2, created_at = ?3 WHERE id = ?1",
                    params![row, html, now.to_rfc3339()],
                )?;
                continue;
            }
        }
        conn.execute(
            "INSERT INTO note_versions (note_id, pid, kind, html, created_at)
             VALUES (?1, ?2, 'edited', ?3, ?4)",
            params![note_id, pid, html, now.to_rfc3339()],
        )?;
        conn.execute(
            "DELETE FROM note_versions
             WHERE note_id = ?1 AND pid = ?2 AND kind = 'edited'
               AND id NOT IN (SELECT id FROM note_versions
                              WHERE note_id = ?1 AND pid = ?2 AND kind = 'edited'
                              ORDER BY id DESC LIMIT ?3)",
            params![note_id, pid, EDITED_KEEP],
        )?;
    }
    Ok(())
}

/// What a conversation is called as a note: its own title, or the day it began.
pub(super) fn conversation_title(title: &str, started_at: &str) -> String {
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
    /// Notes, newest edit first. `None` means every folder. A note with no
    /// words of its own is previewed by the opening of a conversation about it
    /// (see [`CONVERSATION_OPENINGS`]), so its row is not a blank.
    pub fn list_notes(&self, folder: Option<i64>, archived: bool) -> Result<Vec<NoteSummary>> {
        // What is mapped of every note in one query, not one per row.
        let mapped = super::note_maps::map_index(&self.conn, folder, archived)?;
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SUMMARY_COLUMNS} FROM notes
             WHERE (?1 IS NULL OR folder_id = ?1) AND archived = ?2
             ORDER BY updated_at DESC, id DESC"
        ))?;
        let rows =
            stmt.query_map(params![folder, archived as i64], |r| summary_from_row(r, &mapped))?;
        let mut list: Vec<NoteSummary> = rows.collect::<rusqlite::Result<_>>()?;
        self.preview_blank_from_conversations(&mut list)?;
        Ok(list)
    }

    /// Gives each note whose preview is empty the first thing the person said
    /// in the conversation it is about, clipped as a preview is. One query for
    /// all of them. `words` stays the note's own count: it is not the
    /// conversation's.
    fn preview_blank_from_conversations(&self, list: &mut [NoteSummary]) -> Result<()> {
        let blank: Vec<String> =
            list.iter().filter(|n| n.preview.is_empty()).map(|n| n.id.to_string()).collect();
        if blank.is_empty() {
            return Ok(());
        }
        let mut stmt = self.conn.prepare_cached(CONVERSATION_OPENINGS)?;
        let rows = stmt.query_map([blank.join(",")], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
        })?;
        let mut said: std::collections::HashMap<i64, String> = std::collections::HashMap::new();
        for row in rows {
            if let (id, Some(text)) = row? {
                said.insert(id, text);
            }
        }
        for note in list.iter_mut().filter(|n| n.preview.is_empty()) {
            if let Some(text) = said.get(&note.id) {
                note.preview = notes::summarise_plain(text, PREVIEW_CHARS).0;
            }
        }
        Ok(())
    }

    /// A note as the editor opens it. A body with a block that has no paragraph
    /// id (a page made before ids, or a conversation made into a note) is given
    /// ids here and stored that way, silently: not an edit, so `updated_at` does
    /// not move and nothing is announced.
    pub fn get_note(&self, id: i64) -> Result<Note> {
        let mut stmt = self.conn.prepare_cached(GET_NOTE)?;
        let mut note =
            stmt.query_row([id], note_from_row).optional()?.ok_or_else(|| missing(id))?;
        drop(stmt);
        let ided = notes::assign_pids(&note.body, notes::new_pid);
        if ided != note.body {
            self.conn.execute("UPDATE notes SET body = ?2 WHERE id = ?1", params![id, ided])?;
            note.body = ided;
        }
        note.map_state = notes::mapping::map_state(
            &notes::mapping::paragraphs(&note.body),
            &super::note_maps::mapped_of(&self.conn, id)?,
        )
        .to_string();
        Ok(note)
    }

    pub(crate) fn note_summary(&self, id: i64) -> Result<NoteSummary> {
        self.note_summary_opt(id)?.ok_or_else(|| missing(id))
    }

    fn note_summary_opt(&self, id: i64) -> Result<Option<NoteSummary>> {
        let mapped = MapIndex::from([(id, super::note_maps::mapped_of(&self.conn, id)?)]);
        let mut stmt = self
            .conn
            .prepare_cached(&format!("SELECT {SUMMARY_COLUMNS} FROM notes WHERE id = ?1"))?;
        Ok(stmt.query_row([id], |r| summary_from_row(r, &mapped)).optional()?)
    }

    /// The list rows of these notes, in the order given. An id with no note, or
    /// given twice, is left out: this is for a selection that may be stale.
    pub fn note_summaries(&self, ids: &[i64]) -> Result<Vec<NoteSummary>> {
        let mut out: Vec<NoteSummary> = Vec::new();
        for &id in ids {
            if out.iter().all(|n| n.id != id) {
                out.extend(self.note_summary_opt(id)?);
            }
        }
        Ok(out)
    }

    /// The plain text of these notes, in the order given, each once. A note
    /// that is gone is left out. Archived ones are read too: the person chose
    /// them.
    pub fn note_texts(&self, ids: &[i64]) -> Result<Vec<NoteText>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id, title, body, updated_at FROM notes WHERE id = ?1")?;
        let mut out: Vec<NoteText> = Vec::new();
        for &id in ids {
            if out.iter().all(|n| n.id != id) {
                out.extend(stmt.query_row([id], text_from_row).optional()?);
            }
        }
        Ok(out)
    }

    /// The plain text of the newest-edited notes that say something, set aside
    /// ones excluded. `None` means every folder.
    pub fn recent_note_texts(&self, folder: Option<i64>, limit: usize) -> Result<Vec<NoteText>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, body, updated_at FROM notes
             WHERE (?1 IS NULL OR folder_id = ?1) AND archived = 0
             ORDER BY updated_at DESC, id DESC",
        )?;
        let mut rows = stmt.query(params![folder])?;
        let mut out = Vec::new();
        while out.len() < limit {
            let Some(row) = rows.next()? else { break };
            let note = text_from_row(row)?;
            if !note.text.trim().is_empty() {
                out.push(note);
            }
        }
        Ok(out)
    }

    /// Notes worth rating: not set aside, long enough to judge, and either never
    /// rated or edited since they were. Newest edit first, at most `limit`.
    pub fn rate_candidates(&self, folder: Option<i64>, limit: usize) -> Result<Vec<NoteText>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, title, body, updated_at FROM notes
             WHERE (?1 IS NULL OR folder_id = ?1) AND archived = 0
               AND (quality IS NULL OR quality_rated_at IS NULL OR updated_at > quality_rated_at)
             ORDER BY updated_at DESC, id DESC",
        )?;
        let mut rows = stmt.query(params![folder])?;
        let mut out = Vec::new();
        while out.len() < limit {
            let Some(row) = rows.next()? else { break };
            let note = text_from_row(row)?;
            if note.words >= notes::rating::MIN_WORDS {
                out.push(note);
            }
        }
        Ok(out)
    }

    /// Write a rating. `rated_at` is the `updated_at` of the text it was made
    /// from, which may be older than the note's by now if it was edited while
    /// the model was thinking: that note then comes up for rating again.
    ///
    /// Not an edit, so the note does not move in the list.
    pub fn set_note_quality(
        &mut self,
        id: i64,
        quality: f64,
        why: &str,
        rated_at: &str,
    ) -> Result<NoteSummary> {
        let changed = self.conn.execute(
            "UPDATE notes SET quality = ?2, quality_why = ?3, quality_rated_at = ?4 WHERE id = ?1",
            params![id, quality.clamp(0.0, 1.0), why.trim(), rated_at],
        )?;
        if changed == 0 {
            return Err(missing(id));
        }
        self.note_summary(id)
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
    ///
    /// A paragraph that held the model's words and now says something else is a
    /// stage of its history: its new content is kept as an `edited` version
    /// (`record_edited_snapshots`), in the same transaction. That is no edit of
    /// the note beyond the one already made, and a page with no model text in it
    /// pays nothing for it.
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
        let (old_title, old_body, old_auto): (String, String, i64) = self
            .conn
            .query_row("SELECT title, body, title_auto FROM notes WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })
            .optional()?
            .ok_or_else(|| missing(id))?;
        // Sanitised, and every block given an id of its own. The editor sends the
        // ids it has; a body with none takes the ones the blocks had before, so
        // a save that changed nothing still changes nothing.
        let body = notes::assign_pids_from(body, &old_body, notes::new_pid);
        if old_title != title || old_body != body {
            // The editor sends the title with every save. One that differs from
            // the stored one is the writer's doing (typed, or cleared: a note
            // with no title is the model's to name again, even from the words it
            // named it from); one that is the same leaves whose title it is as
            // it was.
            let cleared = old_title != title && title.trim().is_empty();
            let auto = if old_title != title { i64::from(cleared) } else { old_auto };
            // One transaction, so that a paragraph's new stage and the page that
            // holds it are written together or not at all.
            let tx = self.conn.transaction()?;
            // A page somebody changes is one they care about, so a hidden one
            // is listed from now on.
            tx.execute(
                "UPDATE notes SET title = ?2, body = ?3, updated_at = ?4, title_auto = ?5,
                                  titled_hash = CASE WHEN ?6 THEN NULL ELSE titled_hash END,
                                  hidden = 0
                 WHERE id = ?1",
                params![id, title, body, Utc::now().to_rfc3339(), auto, cleared],
            )?;
            if old_body != body {
                let edited = notes::versions::edited_paragraphs(&old_body, &body);
                if !edited.is_empty() {
                    record_edited_snapshots(&tx, id, &edited)?;
                }
            }
            tx.commit()?;
        }
        if old_title != title {
            super::note_maps::sync_title(&self.conn, id, &title)?;
        }
        if let Some(dir) = notes_dir {
            notes::write_mirror(dir, id, &title, &body);
        }
        self.note_summary(id)
    }

    /// Give a note a new title, from a list rather than from the page.
    ///
    /// Always an edit, where `save_note` is one only if something changed: the
    /// person asked for this, so the note moves to the top. The conversation a
    /// note began as keeps its own title.
    ///
    /// A hidden page stays hidden: the list's Rename is how a conversation is
    /// renamed, and naming one is not asking to have its page listed.
    pub fn rename_note(
        &mut self,
        id: i64,
        title: &str,
        notes_dir: Option<&Path>,
    ) -> Result<NoteSummary> {
        let title = clean_title(title.trim());
        // The writer's own name, unless they cleared it: then it is the model's
        // to give again, even from the words it named the note from before.
        let cleared = title.is_empty();
        let changed = self.conn.execute(
            "UPDATE notes SET title = ?2, updated_at = ?3, title_auto = ?4,
                              titled_hash = CASE WHEN ?4 THEN NULL ELSE titled_hash END
             WHERE id = ?1",
            params![id, title, Utc::now().to_rfc3339(), i64::from(cleared)],
        )?;
        if changed == 0 {
            return Err(missing(id));
        }
        super::note_maps::sync_title(&self.conn, id, &title)?;
        if let Some(dir) = notes_dir {
            let body: String =
                self.conn.query_row("SELECT body FROM notes WHERE id = ?1", [id], |r| r.get(0))?;
            notes::write_mirror(dir, id, &title, &body);
        }
        self.note_summary(id)
    }

    /// Keep what a paragraph said, under the paragraph's id. `html` is the inside
    /// of the paragraph; it is cut to the body's subset here, because it will be
    /// put back into the page. Not an edit of the note, so `updated_at` stays.
    /// Returns the version's id.
    pub fn add_note_version(
        &mut self,
        note_id: i64,
        pid: &str,
        kind: &str,
        html: &str,
    ) -> Result<i64> {
        if !notes::valid_pid(pid) {
            return Err(StoreError::Other("that is not a paragraph id".into()));
        }
        if !VERSION_KINDS.contains(&kind) {
            return Err(StoreError::Other(format!("{kind:?} is not a kind of version")));
        }
        if html.len() > notes::MAX_BODY_BYTES {
            return Err(StoreError::Other("that paragraph is too long to keep".into()));
        }
        self.require_note(note_id)?;
        self.conn.execute(
            "INSERT INTO note_versions (note_id, pid, kind, html, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![note_id, pid, kind, notes::sanitise_inner(html), Utc::now().to_rfc3339()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Every version kept for a note, oldest first.
    pub fn list_note_versions(&self, note_id: i64) -> Result<Vec<NoteVersion>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, pid, kind, html, created_at FROM note_versions
             WHERE note_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map([note_id], |r| {
            Ok(NoteVersion {
                id: r.get(0)?,
                pid: r.get(1)?,
                kind: r.get(2)?,
                html: r.get(3)?,
                created_at: r.get(4)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Put an editor's note on a paragraph. Not an edit of the note. Returns the
    /// comment's id.
    pub fn add_note_comment(&mut self, note_id: i64, pid: &str, text: &str) -> Result<i64> {
        if !notes::valid_pid(pid) {
            return Err(StoreError::Other("that is not a paragraph id".into()));
        }
        let text = notes::text::collapse(text);
        if !notes::text::has_word(&text) {
            return Err(StoreError::Other("a note needs some words".into()));
        }
        let text = text.chars().take(MAX_COMMENT_CHARS).collect::<String>();
        self.require_note(note_id)?;
        // The same remark on the same paragraph is one remark: running the Editor
        // twice must not stack its own repeat.
        let same: Option<i64> = self
            .conn
            .query_row(
                "SELECT id FROM note_comments WHERE note_id = ?1 AND pid = ?2 AND text = ?3",
                params![note_id, pid, text],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = same {
            return Ok(id);
        }
        self.conn.execute(
            "INSERT INTO note_comments (note_id, pid, text, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![note_id, pid, text, Utc::now().to_rfc3339()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Every editor's note on a note's paragraphs, oldest first.
    pub fn list_note_comments(&self, note_id: i64) -> Result<Vec<NoteComment>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, pid, text, created_at FROM note_comments WHERE note_id = ?1 ORDER BY id",
        )?;
        let rows = stmt.query_map([note_id], |r| {
            Ok(NoteComment {
                id: r.get(0)?,
                pid: r.get(1)?,
                text: r.get(2)?,
                created_at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Dismiss an editor's note. One already gone is as good as dismissed.
    pub fn delete_note_comment(&mut self, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM note_comments WHERE id = ?1", [id])?;
        Ok(())
    }

    fn require_note(&self, id: i64) -> Result<()> {
        let there = self
            .conn
            .query_row("SELECT 1 FROM notes WHERE id = ?1", [id], |_| Ok(()))
            .optional()?
            .is_some();
        if there {
            Ok(())
        } else {
            Err(missing(id))
        }
    }

    /// File a note in another folder. One that began as a conversation takes
    /// the conversation with it, and the other way round (`set_session_folder`
    /// is the same write), so the two never end up in different places. Not an
    /// edit, so it does not move the note in the list.
    pub fn move_note(&mut self, id: i64, folder: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        let session = tx
            .query_row("SELECT source_session_id FROM notes WHERE id = ?1", [id], |r| {
                r.get::<_, Option<i64>>(0)
            })
            .optional()?
            .ok_or_else(|| missing(id))?;
        let folder_stands = tx
            .query_row("SELECT 1 FROM folders WHERE id = ?1", [folder], |_| Ok(()))
            .optional()?
            .is_some();
        if !folder_stands {
            return Err(StoreError::Other(format!("folder {folder} does not exist")));
        }
        tx.execute("UPDATE notes SET folder_id = ?2 WHERE id = ?1", params![id, folder])?;
        if let Some(session) = session {
            super::put_session_in_folder(&tx, session, folder)?;
        }
        // The log of what was mapped moves with the page.
        super::note_maps::follow_note(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Put a note out of the way, or bring it back. Not an edit, so it does not
    /// move the note in the list. One that began as a conversation sets the
    /// conversation aside with it, and the other way round (`set_session_archived`
    /// is the same write).
    pub fn archive_note(&mut self, id: i64, archived: bool) -> Result<()> {
        let tx = self.conn.transaction()?;
        let session = tx
            .query_row("SELECT source_session_id FROM notes WHERE id = ?1", [id], |r| {
                r.get::<_, Option<i64>>(0)
            })
            .optional()?
            .ok_or_else(|| missing(id))?;
        tx.execute("UPDATE notes SET archived = ?2 WHERE id = ?1", params![id, archived as i64])?;
        if let Some(session) = session {
            super::put_session_archived(&tx, session, archived)?;
        }
        // A page set aside is not read, and its log goes with it.
        super::note_maps::follow_note(&tx, id)?;
        tx.commit()?;
        Ok(())
    }

    /// Keep a note at the top of the list, or let it back to its place. Not an
    /// edit, so it does not move the note's date.
    pub fn set_note_pinned(&mut self, id: i64, pinned: bool) -> Result<()> {
        let found = self
            .conn
            .execute("UPDATE notes SET pinned = ?2 WHERE id = ?1", params![id, pinned as i64])?;
        if found == 0 {
            return Err(missing(id));
        }
        Ok(())
    }

    /// Tag a note, or take its tag off with an empty string. A tag is one
    /// lowercase word, the first of whatever was given. Not an edit either.
    pub fn set_note_tag(&mut self, id: i64, tag: &str) -> Result<()> {
        let word: String =
            tag.split_whitespace().next().unwrap_or("").to_lowercase().chars().take(40).collect();
        let found =
            self.conn.execute("UPDATE notes SET tag = ?2 WHERE id = ?1", params![id, word])?;
        if found == 0 {
            return Err(missing(id));
        }
        Ok(())
    }

    /// Move a note to the bin, whole, to be restored from there.
    ///
    /// Only for a page with no conversation behind it. A note that is the other
    /// face of a live conversation goes with it (`trash_session`), because
    /// binning one and not the other is how the two drift apart. The markdown
    /// copy is removed once the bin entry is committed.
    pub fn trash_note(&mut self, id: i64, notes_dir: Option<&Path>) -> Result<()> {
        let note = self.get_note(id)?;
        let conversation_stands = match note.source_session_id {
            Some(session) => self.conn.query_row(
                "SELECT EXISTS (SELECT 1 FROM sessions WHERE id = ?1)",
                [session],
                |r| r.get::<_, bool>(0),
            )?,
            None => false,
        };
        if conversation_stands {
            return Err(StoreError::Other(
                "this note belongs to a conversation; delete the conversation instead".into(),
            ));
        }
        let mut row = super::capture_rows(&self.conn, "SELECT * FROM notes WHERE id = ?1", [id])?
            .into_iter()
            .next()
            .ok_or_else(|| missing(id))?;
        attach_extras(&self.conn, &mut row, id)?;

        // What the bin list shows: the title, else how the page begins.
        let (preview, words) = notes::summarise(&note.body, BIN_LABEL_CHARS);
        let title = note.title.trim();
        let label = if !title.is_empty() {
            title.to_string()
        } else if preview.is_empty() {
            "Untitled note".to_string()
        } else {
            preview
        };
        let detail = format!("{words} {}", if words == 1 { "word" } else { "words" });
        let payload = serde_json::json!({ "note": row }).to_string();

        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO trash (kind, label, detail, deleted_at, payload)
             VALUES ('note', ?1, ?2, ?3, ?4)",
            params![label, detail, Utc::now().to_rfc3339(), payload],
        )?;
        // What was mapped of it goes: the hidden log is deleted (its ideas
        // archived, not lost), and a page restored from the bin is mapped anew.
        super::note_maps::drop_note_source(&tx, id)?;
        tx.execute("DELETE FROM notes WHERE id = ?1", [id])?;
        tx.commit()?;

        if let Some(dir) = notes_dir {
            notes::remove_mirror(dir, id);
        }
        Ok(())
    }

    /// Delete every note that nothing was ever put into, for good, and say how
    /// many went. Run when the app closes and once when it starts.
    ///
    /// A note is empty when its title is blank, its body has no words in it (the
    /// model's or the writer's), no conversation was had about it or made it, and
    /// it has no versions or comments. A title with no body is not empty: the
    /// title is something. Folder and archive state do not matter. There is no
    /// bin entry, because there is nothing to bring back, and the markdown copies
    /// go with the rows. One transaction.
    pub fn purge_empty_notes(&mut self, notes_dir: Option<&Path>) -> Result<usize> {
        let empty: Vec<i64> = {
            let mut stmt = self.conn.prepare_cached(
                "SELECT n.id, n.title, n.body FROM notes n
                 WHERE n.source_session_id IS NULL
                   AND NOT EXISTS (SELECT 1 FROM session_notes s WHERE s.note_id = n.id)
                   AND NOT EXISTS (SELECT 1 FROM note_comments c WHERE c.note_id = n.id)
                   AND NOT EXISTS (SELECT 1 FROM note_versions v WHERE v.note_id = n.id)
                   -- Words were mapped from it once: the ideas stand on its log.
                   AND NOT EXISTS (SELECT 1 FROM note_maps m WHERE m.note_id = n.id)",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
            })?;
            let mut ids = Vec::new();
            for row in rows {
                let (id, title, body) = row?;
                if title.trim().is_empty() && notes::to_plain(&body).trim().is_empty() {
                    ids.push(id);
                }
            }
            ids
        };
        if empty.is_empty() {
            return Ok(0);
        }
        let tx = self.conn.transaction()?;
        for id in &empty {
            tx.execute("DELETE FROM notes WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        if let Some(dir) = notes_dir {
            for id in &empty {
                notes::remove_mirror(dir, *id);
            }
        }
        Ok(empty.len())
    }

    /// What the model needs to name a note, or `None` when it should not be asked:
    /// the note has a name of the writer's (a title they typed), fewer than
    /// [`notes::title::MIN_WORDS`] words of their own, or the same words as when
    /// it was last named. Only the writer's words count; the model's yellow ink is
    /// left out.
    pub fn title_candidate(&self, id: i64) -> Result<Option<TitleCandidate>> {
        let (title, auto, body, titled): (String, i64, String, Option<i64>) = self
            .conn
            .query_row(
                "SELECT title, title_auto, body, titled_hash FROM notes WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?
            .ok_or_else(|| missing(id))?;
        if !title.trim().is_empty() && auto == 0 {
            return Ok(None);
        }
        let words = notes::to_plain_mine(&body);
        Ok(notes::title::worth_titling(&words, titled).map(|hash| TitleCandidate { words, hash }))
    }

    /// Give a note the title the model made for it, if it is still unnamed: one
    /// the writer has named since the request went out is left as they named it,
    /// and so is a note already titled from these same words. `hash` is that of
    /// the words the title was made from. Says whether the title was written.
    ///
    /// Not an edit of the note, so it does not move in the list. The markdown copy
    /// is rewritten, since the title is its first line.
    pub fn set_auto_title(
        &mut self,
        id: i64,
        title: &str,
        hash: i64,
        notes_dir: Option<&Path>,
    ) -> Result<bool> {
        let title = clean_title(title.trim());
        if title.is_empty() {
            return Ok(false);
        }
        let changed = self.conn.execute(
            "UPDATE notes SET title = ?2, title_auto = 1, titled_hash = ?3
             WHERE id = ?1 AND (trim(title) = '' OR title_auto = 1)
               AND titled_hash IS NOT ?3",
            params![id, title, hash],
        )?;
        if changed == 0 {
            return Ok(false);
        }
        // A named note's source session is named the same.
        super::note_maps::sync_title(&self.conn, id, &title)?;
        if let Some(dir) = notes_dir {
            let body: String =
                self.conn.query_row("SELECT body FROM notes WHERE id = ?1", [id], |r| r.get(0))?;
            notes::write_mirror(dir, id, &title, &body);
        }
        Ok(true)
    }

    /// Give every finished conversation that has none a note of its own, and say
    /// how many were made. Nothing in the app does this any more (a
    /// conversation gets a page when it is asked for, see
    /// [`Store::file_session_page`]); the tests use it to make pages in bulk.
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
    #[cfg(test)]
    pub fn sync_session_notes(&mut self, notes_dir: Option<&Path>) -> Result<usize> {
        self.make_pages(None, false, notes_dir)
    }

    /// Make the page of a conversation as it is filed, and say which note it is.
    ///
    /// With `listed` false the page is hidden, but only if this call is what
    /// makes it: a conversation continued and filed again keeps the page it has
    /// as it was. With `listed` true the page is listed even if it was hidden
    /// before. `None` where the conversation gets no page (it said nothing).
    pub fn file_session_page(
        &mut self,
        session_id: i64,
        listed: bool,
        notes_dir: Option<&Path>,
    ) -> Result<Option<i64>> {
        self.make_pages(Some(session_id), !listed, notes_dir)?;
        if listed {
            self.conn.execute(
                "UPDATE notes SET hidden = 0 WHERE source_session_id = ?1",
                [session_id],
            )?;
        }
        Ok(self
            .conn
            .query_row("SELECT id FROM notes WHERE source_session_id = ?1", [session_id], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// The pages still wanting to be made: all of them, or `only`'s.
    fn make_pages(
        &mut self,
        only: Option<i64>,
        hidden: bool,
        notes_dir: Option<&Path>,
    ) -> Result<usize> {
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
                   -- A note's own source session is a log of words that are a
                   -- note already, not a conversation to make one of.
                   AND s.kind = 'chat'
                   AND (?1 IS NULL OR s.id = ?1)
                   AND EXISTS (SELECT 1 FROM turns t WHERE t.session_id = s.id)
                   AND NOT EXISTS (SELECT 1 FROM notes n WHERE n.source_session_id = s.id)
                 ORDER BY s.id",
            )?;
            let rows = stmt.query_map([only], |r| {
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
            // `title_auto`: the title came from the conversation's own, which the
            // model wrote, so the note counts as unnamed until the writer names it.
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO notes
                   (folder_id, title, body, source_session_id, archived, created_at, updated_at,
                    title_auto, hidden)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8)",
                params![
                    s.folder,
                    title,
                    body,
                    s.id,
                    s.archived as i64,
                    started,
                    ended,
                    hidden as i64
                ],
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

/// Put a note's versions and comments into its bin snapshot row, as `versions`
/// and `comments`, so they come back with it. A note's own columns stay as
/// `SELECT *` gave them; these two keys are taken off again by [`restore_note`].
pub(super) fn attach_extras(
    conn: &rusqlite::Connection,
    row: &mut serde_json::Value,
    note_id: i64,
) -> Result<()> {
    let versions = super::capture_rows(
        conn,
        "SELECT * FROM note_versions WHERE note_id = ?1 ORDER BY id",
        [note_id],
    )?;
    let comments = super::capture_rows(
        conn,
        "SELECT * FROM note_comments WHERE note_id = ?1 ORDER BY id",
        [note_id],
    )?;
    if let Some(map) = row.as_object_mut() {
        map.insert("versions".into(), serde_json::Value::Array(versions));
        map.insert("comments".into(), serde_json::Value::Array(comments));
    }
    Ok(())
}

/// A note that came back from the bin: its id now, and what its markdown copy
/// is written from.
pub(super) struct RestoredNote {
    pub(super) id: i64,
    pub(super) title: String,
    pub(super) body: String,
}

/// The conversation a binned note may be linked to again: the one it was, if
/// that is still filed and no other note has taken its place. Anything else
/// leaves the note a page of its own.
pub(super) fn linkable_session(tx: &Transaction, was: Option<i64>) -> Result<Option<i64>> {
    let Some(session) = was else {
        return Ok(None);
    };
    let free = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM sessions WHERE id = ?1)
            AND NOT EXISTS (SELECT 1 FROM notes WHERE source_session_id = ?1)",
        [session],
        |r| r.get::<_, bool>(0),
    )?;
    Ok(free.then_some(session))
}

/// Put one binned note row back, under its own id where that is free. It is
/// linked to `session` as the caller decided (see [`linkable_session`]; a
/// conversation restored with its notes passes the id it came back under), and
/// lands in Root if its folder has gone since.
pub(super) fn restore_note(
    tx: &Transaction,
    row: &serde_json::Value,
    session: Option<i64>,
) -> Result<RestoredNote> {
    let folder = row["folder_id"].as_i64().unwrap_or(ROOT_FOLDER);
    let folder_stands = tx
        .query_row("SELECT 1 FROM folders WHERE id = ?1", [folder], |_| Ok(()))
        .optional()?
        .is_some();
    let mut overrides = vec![("source_session_id", serde_json::json!(session))];
    if !folder_stands {
        overrides.push(("folder_id", serde_json::json!(ROOT_FOLDER)));
    }
    // The versions and comments ride in the row (`attach_extras`); the notes
    // table has no such columns. An entry from before they were kept has none.
    let mut plain = row.clone();
    let (versions, comments) = match plain.as_object_mut() {
        Some(map) => (map.remove("versions"), map.remove("comments")),
        None => (None, None),
    };
    let (_, id) = super::insert_row(tx, "notes", &plain, &overrides)?;
    for (table, rows) in [("note_versions", versions), ("note_comments", comments)] {
        for extra in rows.as_ref().and_then(serde_json::Value::as_array).into_iter().flatten() {
            super::insert_row(tx, table, extra, &[("note_id", serde_json::json!(id))])?;
        }
    }
    let text = |key: &str| row[key].as_str().unwrap_or_default().to_string();
    Ok(RestoredNote { id, title: text("title"), body: text("body") })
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
        assert_eq!(notes::strip_pids(&n.body), "<p>One <strong>two</strong></p>");
        assert!(n.body.starts_with("<p data-pid=\""), "every block has an id once saved");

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
        assert_eq!(
            (n.title.as_str(), notes::strip_pids(&n.body).as_str()),
            ("keep", "<p>kept</p>")
        );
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
            notes::strip_pids(&n.body),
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
    fn a_conversation_in_the_bin_gets_no_note_and_takes_its_note_with_it() {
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

        // The note is the other face of the conversation: it goes too, and the
        // sync has nothing left to make.
        store.trash_session(2).unwrap();
        assert!(store.list_notes(None, false).unwrap().is_empty());
        assert!(store.list_notes(None, true).unwrap().is_empty());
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
        assert_eq!(
            (n.title.as_str(), notes::strip_pids(&n.body).as_str()),
            ("My own title", "<p>my own words</p>")
        );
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
            notes::strip_pids(&n.body),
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

    #[test]
    fn the_same_remark_on_the_same_paragraph_is_kept_once() {
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_note(None).unwrap().id;
        let first = store.add_note_comment(id, "abcdef12", "This runs long.").unwrap();
        let again = store.add_note_comment(id, "abcdef12", "This runs long.").unwrap();
        assert_eq!(first, again);
        store.add_note_comment(id, "abcdef12", "A different remark.").unwrap();
        store.add_note_comment(id, "abcdef34", "This runs long.").unwrap();
        assert_eq!(store.list_note_comments(id).unwrap().len(), 3);
    }

    // -- a note with no words is previewed by a conversation about it --------

    fn first_preview(store: &Store, id: i64) -> String {
        store.list_notes(None, false).unwrap().into_iter().find(|n| n.id == id).unwrap().preview
    }

    #[test]
    fn a_note_with_words_keeps_its_own_preview() {
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_note(None).unwrap().id;
        store.save_note(id, "Mine", "<p>My own words</p>", None).unwrap();
        file(&store, 1, "Talk", OLD, Some(OLD), &[("user", "Said in a conversation")]);
        store.link_session_notes(1, &[id]).unwrap();
        assert_eq!(first_preview(&store, id), "My own words");
    }

    #[test]
    fn an_empty_note_is_previewed_by_what_was_first_said_in_a_conversation_about_it() {
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_note(None).unwrap().id;
        file(
            &store,
            1,
            "Talk",
            OLD,
            Some(OLD),
            &[
                ("assistant", "Hello, what is on your mind?"),
                ("user", "  I keep\n  wondering about rest  "),
                ("user", "and then something else"),
            ],
        );
        store.link_session_notes(1, &[id]).unwrap();
        let note = store.list_notes(None, false).unwrap().remove(0);
        // The person's first turn, not the model's, with its whitespace collapsed.
        assert_eq!(note.preview, "I keep wondering about rest");
        assert_eq!(note.words, 0, "the word count stays the note's own");
    }

    #[test]
    fn a_long_first_turn_is_clipped_like_any_preview() {
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_note(None).unwrap().id;
        let long = "word ".repeat(100);
        file(&store, 1, "Talk", OLD, Some(OLD), &[("user", long.as_str())]);
        store.link_session_notes(1, &[id]).unwrap();
        let preview = first_preview(&store, id);
        assert_eq!(
            preview.chars().count(),
            PREVIEW_CHARS - 1,
            "cut at the preview length, trailing space dropped"
        );
        assert!(preview.starts_with("word word"));
    }

    #[test]
    fn an_empty_note_with_no_conversation_stays_empty() {
        let mut store = Store::open_in_memory().unwrap();
        let alone = store.create_note(None).unwrap().id;
        // A conversation the person said nothing in has nothing to show either.
        let quiet = store.create_note(None).unwrap().id;
        file(&store, 1, "Quiet", OLD, Some(OLD), &[("assistant", "Anyone there?")]);
        store.link_session_notes(1, &[quiet]).unwrap();
        assert_eq!(first_preview(&store, alone), "");
        assert_eq!(first_preview(&store, quiet), "");
    }

    #[test]
    fn the_longest_conversation_gives_the_preview_set_aside_ones_are_passed_over_and_the_source_is_the_fallback(
    ) {
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_note(None).unwrap().id;
        file(&store, 1, "Short", OLD, Some(OLD), &[("user", "short opening"), ("assistant", "ok")]);
        file(
            &store,
            2,
            "Long",
            OLD,
            Some(OLD),
            &[("user", "long opening"), ("assistant", "a"), ("user", "b"), ("assistant", "c")],
        );
        store.link_session_notes(1, &[id]).unwrap();
        store.link_session_notes(2, &[id]).unwrap();
        assert_eq!(first_preview(&store, id), "long opening", "most turns wins");
        store.conn.execute("UPDATE sessions SET archived = 1 WHERE id = 2", []).unwrap();
        assert_eq!(
            first_preview(&store, id),
            "short opening",
            "a set-aside conversation is passed over"
        );

        // No conversation about it at all: the one it was made from, if any.
        let made = store.create_note(None).unwrap().id;
        file(&store, 3, "Source", OLD, Some(OLD), &[("user", "this is where it began")]);
        store.conn.execute("UPDATE notes SET source_session_id = 3 WHERE id = ?1", [made]).unwrap();
        assert_eq!(first_preview(&store, made), "this is where it began");
    }

    #[test]
    fn markup_in_what_was_said_is_not_read_as_markup() {
        let mut store = Store::open_in_memory().unwrap();
        let id = store.create_note(None).unwrap().id;
        file(&store, 1, "Talk", OLD, Some(OLD), &[("user", "is <b>x</b> < y & z?")]);
        store.link_session_notes(1, &[id]).unwrap();
        assert_eq!(first_preview(&store, id), "is <b>x</b> < y & z?");
    }

    // -- a conversation and its note stay together --------------------------

    const OLD: &str = "2020-01-01T00:00:00+00:00";

    fn plain_note(store: &mut Store, title: &str, body: &str) -> i64 {
        let id = store.create_note(None).unwrap().id;
        store.save_note(id, title, body, None).unwrap();
        id
    }

    /// A finished conversation, filed and given its note; returns the note.
    fn conversation_note(store: &mut Store, session: i64, title: &str) -> i64 {
        file(
            store,
            session,
            title,
            "2024-01-01T00:00:00+00:00",
            Some("2024-01-01T01:00:00+00:00"),
            &[("user", "hello there"), ("assistant", "hi")],
        );
        store.sync_session_notes(None).unwrap();
        store
            .conn
            .query_row("SELECT id FROM notes WHERE source_session_id = ?1", [session], |r| r.get(0))
            .unwrap()
    }

    fn session_state(store: &Store, id: i64) -> (i64, bool) {
        store
            .conn
            .query_row("SELECT folder_id, archived FROM sessions WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get::<_, i64>(1)? != 0))
            })
            .unwrap()
    }

    fn bin_payload(store: &Store, trash_id: i64) -> serde_json::Value {
        let payload: String = store
            .conn
            .query_row("SELECT payload FROM trash WHERE id = ?1", [trash_id], |r| r.get(0))
            .unwrap();
        serde_json::from_str(&payload).unwrap()
    }

    fn set_bin_payload(store: &Store, trash_id: i64, payload: &serde_json::Value) {
        store
            .conn
            .execute(
                "UPDATE trash SET payload = ?2 WHERE id = ?1",
                params![trash_id, payload.to_string()],
            )
            .unwrap();
    }

    fn only_bin_entry(store: &Store) -> crate::store::TrashItem {
        let mut bin = store.trash_list().unwrap();
        assert_eq!(bin.len(), 1);
        bin.remove(0)
    }

    #[test]
    fn renaming_trims_flattens_bumps_and_rewrites_the_copy() {
        let dir = temp("notes-rename");
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "Old", "<p>body</p>");
        set_updated(&store, id, OLD);

        let s = store.rename_note(id, "  Two\nlines \r\n ", Some(&dir)).unwrap();
        assert_eq!(s.title, "Two lines");
        assert!(s.updated_at.as_str() > OLD, "a rename is an edit");
        assert_eq!(store.get_note(id).unwrap().title, "Two lines");
        assert_eq!(notes::strip_pids(&store.get_note(id).unwrap().body), "<p>body</p>");
        let md = std::fs::read_to_string(dir.join(format!("{id}.md"))).unwrap();
        assert_eq!(md, "# Two lines\n\nbody\n");
        std::fs::remove_dir_all(&dir).ok();

        let long = "x".repeat(300);
        let s = store.rename_note(id, &long, None).unwrap();
        assert_eq!(s.title.chars().count(), notes::MAX_TITLE_CHARS);

        // Said again, it is still the person's doing.
        store.rename_note(id, "Same", None).unwrap();
        set_updated(&store, id, OLD);
        let s = store.rename_note(id, "Same", None).unwrap();
        assert!(s.updated_at.as_str() > OLD);

        let s = store.rename_note(id, "   ", None).unwrap();
        assert_eq!(s.title, "");
        assert!(store.rename_note(9_999, "x", None).is_err());
    }

    #[test]
    fn moving_a_note_moves_its_conversation_and_moving_the_conversation_moves_the_note() {
        let mut store = Store::open_in_memory().unwrap();
        let work = store.create_folder("Work").unwrap();
        let play = store.create_folder("Play").unwrap();
        let plain = plain_note(&mut store, "Alone", "<p>x</p>");
        let talk = conversation_note(&mut store, 1, "Talk");
        set_updated(&store, talk, OLD);

        store.move_note(plain, work).unwrap();
        assert_eq!(store.get_note(plain).unwrap().folder_id, work);

        store.move_note(talk, work).unwrap();
        let n = store.get_note(talk).unwrap();
        assert_eq!(n.folder_id, work);
        assert_eq!(n.updated_at, OLD, "moving is not an edit");
        assert_eq!(session_state(&store, 1).0, work);

        // The other way round, through the one write the commands use.
        store.set_session_folder(1, play).unwrap();
        assert_eq!(store.get_note(talk).unwrap().folder_id, play);
        assert_eq!(session_state(&store, 1).0, play);
        assert_eq!(store.get_note(plain).unwrap().folder_id, work, "other notes stay put");

        // A folder that is not there, and a note that is not there, change nothing.
        assert!(store.move_note(talk, 9_999).is_err());
        assert!(store.move_note(9_999, work).is_err());
        assert_eq!(store.get_note(talk).unwrap().folder_id, play);
        assert_eq!(session_state(&store, 1).0, play);
    }

    #[test]
    fn archiving_a_note_or_its_conversation_sets_both_aside() {
        let mut store = Store::open_in_memory().unwrap();
        let plain = plain_note(&mut store, "Alone", "<p>x</p>");
        let talk = conversation_note(&mut store, 1, "Talk");
        let other = conversation_note(&mut store, 2, "Other");

        store.archive_note(talk, true).unwrap();
        assert!(store.get_note(talk).unwrap().archived);
        assert!(session_state(&store, 1).1);
        assert!(!session_state(&store, 2).1, "only its own conversation");
        assert!(!store.get_note(other).unwrap().archived);

        store.archive_note(talk, false).unwrap();
        assert!(!store.get_note(talk).unwrap().archived);
        assert!(!session_state(&store, 1).1);

        store.set_session_archived(2, true).unwrap();
        assert!(store.get_note(other).unwrap().archived);
        assert!(session_state(&store, 2).1);
        store.set_session_archived(2, false).unwrap();
        assert!(!store.get_note(other).unwrap().archived);

        // A page with no conversation is still just a page.
        store.archive_note(plain, true).unwrap();
        assert!(store.get_note(plain).unwrap().archived);
        assert!(store.archive_note(9_999, true).is_err());
    }

    #[test]
    fn deleting_a_note_bins_it_under_a_name_and_takes_its_copy_away() {
        let dir = temp("notes-delete");
        let mut store = Store::open_in_memory().unwrap();
        let titled = plain_note(&mut store, "My plan", "<p>one two three</p>");
        let untitled = plain_note(
            &mut store,
            "",
            "<p>First thing I wrote about the long road to somewhere far away and then more</p>",
        );
        let blank = plain_note(&mut store, "  ", "");
        let single = plain_note(&mut store, "Word", "<p>solo</p>");
        for id in [titled, untitled, blank, single] {
            notes::write_mirror(&dir, id, "t", "<p>b</p>");
            store.trash_note(id, Some(&dir)).unwrap();
            assert!(!dir.join(format!("{id}.md")).exists());
        }
        assert!(store.list_notes(None, false).unwrap().is_empty());

        let bin = store.trash_list().unwrap();
        assert_eq!(bin.len(), 4);
        assert!(bin.iter().all(|t| t.kind == "note"));
        let by_label = |label: &str| bin.iter().find(|t| t.label == label);
        assert_eq!(by_label("My plan").unwrap().detail, "3 words");
        assert_eq!(by_label("Untitled note").unwrap().detail, "0 words");
        assert_eq!(by_label("Word").unwrap().detail, "1 word");
        let opening = bin.iter().find(|t| t.label.starts_with("First thing")).unwrap();
        assert!(opening.label.chars().count() <= 60);
        assert_eq!(opening.detail, "15 words");

        assert!(store.trash_note(titled, None).is_err(), "it is gone");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_note_with_a_conversation_behind_it_is_not_deleted_on_its_own() {
        let mut store = Store::open_in_memory().unwrap();
        let talk = conversation_note(&mut store, 1, "Talk");
        let err = store.trash_note(talk, None).unwrap_err().to_string();
        assert_eq!(err, "this note belongs to a conversation; delete the conversation instead");
        assert!(store.trash_list().unwrap().is_empty());
        assert_eq!(store.get_note(talk).unwrap().source_session_id, Some(1));
    }

    #[test]
    fn a_binned_note_comes_back_whole_under_its_own_id() {
        let dir = temp("notes-restore");
        let md_dir = dir.join("transcripts");
        let mut store = Store::open_in_memory().unwrap();
        let folder = store.create_folder("Ideas").unwrap();
        let id = plain_note(&mut store, "Keep me", "<p>one <span class=\"ai\">two</span></p>");
        store.move_note(id, folder).unwrap();
        store.archive_note(id, true).unwrap();
        store
            .conn
            .execute("UPDATE notes SET quality = 0.8, quality_why = 'clear' WHERE id = ?1", [id])
            .unwrap();
        let before = store.get_note(id).unwrap();

        store.trash_note(id, None).unwrap();
        store.trash_restore(only_bin_entry(&store).id, Some(&md_dir)).unwrap();

        let after = store.get_note(id).unwrap();
        assert_eq!(
            (after.title.as_str(), after.body.as_str(), after.folder_id, after.archived),
            (before.title.as_str(), before.body.as_str(), folder, true)
        );
        assert_eq!(after.quality, Some(0.8));
        assert_eq!(after.quality_why, "clear");
        assert_eq!((after.created_at, after.updated_at), (before.created_at, before.updated_at));
        assert!(store.trash_list().unwrap().is_empty(), "the bin entry is spent");
        let md = std::fs::read_to_string(dir.join("notes").join(format!("{id}.md"))).unwrap();
        assert_eq!(md, "# Keep me\n\none <ai>two</ai>\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_binned_note_takes_a_new_id_when_its_own_is_taken() {
        let dir = temp("notes-restore-taken");
        let md_dir = dir.join("transcripts");
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "Mine", "<p>mine</p>");
        store.trash_note(id, None).unwrap();
        let squatter = plain_note(&mut store, "Theirs", "<p>theirs</p>");
        assert_eq!(squatter, id, "the empty table hands the id out again");

        store.trash_restore(only_bin_entry(&store).id, Some(&md_dir)).unwrap();
        let all = store.list_notes(None, false).unwrap();
        assert_eq!(all.len(), 2);
        let restored = all.iter().find(|n| n.title == "Mine").unwrap();
        assert_ne!(restored.id, id);
        assert_eq!(store.get_note(id).unwrap().title, "Theirs");
        let md = std::fs::read_to_string(dir.join("notes").join(format!("{}.md", restored.id)));
        assert_eq!(md.unwrap(), "# Mine\n\nmine\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_binned_note_whose_folder_has_gone_lands_in_root() {
        let mut store = Store::open_in_memory().unwrap();
        let folder = store.create_folder("Short lived").unwrap();
        let id = plain_note(&mut store, "Orphan", "<p>x</p>");
        store.move_note(id, folder).unwrap();
        store.trash_note(id, None).unwrap();
        store.delete_folder(folder).unwrap();

        store.trash_restore(only_bin_entry(&store).id, None).unwrap();
        assert_eq!(store.get_note(id).unwrap().folder_id, ROOT_FOLDER);
    }

    #[test]
    fn a_binned_note_is_linked_to_its_conversation_only_if_that_is_still_there_and_free() {
        let mut store = Store::open_in_memory().unwrap();

        // Notes are only binned with no conversation behind them, so the link
        // is written into the entry by hand: what an entry from elsewhere,
        // or one binned some other way, might carry.
        fn bin_linked_to(store: &mut Store, session: i64) -> i64 {
            let id = plain_note(store, "Linked", "<p>x</p>");
            store.trash_note(id, None).unwrap();
            let entry = only_bin_entry(store).id;
            let mut payload = bin_payload(store, entry);
            payload["note"]["source_session_id"] = serde_json::json!(session);
            set_bin_payload(store, entry, &payload);
            entry
        }
        fn linked(store: &Store) -> Option<i64> {
            store.list_notes(None, false).unwrap().last().unwrap().source_session_id
        }

        // Its conversation stands and has no note: the link is kept, and the
        // next sync has nothing to add.
        file(
            &store,
            5,
            "Five",
            "2024-01-01T00:00:00+00:00",
            Some("2024-01-01T01:00:00+00:00"),
            &[("user", "a")],
        );
        let entry = bin_linked_to(&mut store, 5);
        store.trash_restore(entry, None).unwrap();
        assert_eq!(linked(&store), Some(5));
        assert_eq!(store.sync_session_notes(None).unwrap(), 0);

        // Another note has the conversation now: this one is a page of its own.
        store.conn.execute("DELETE FROM notes", []).unwrap();
        store.conn.execute("DELETE FROM sessions WHERE id = 5", []).unwrap();
        let taken = conversation_note(&mut store, 6, "Six");
        let entry = bin_linked_to(&mut store, 6);
        store.trash_restore(entry, None).unwrap();
        let restored: Vec<_> =
            store.list_notes(None, false).unwrap().into_iter().filter(|n| n.id != taken).collect();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].source_session_id, None);
        assert_eq!(store.get_note(taken).unwrap().source_session_id, Some(6));

        // Its conversation is gone.
        store.conn.execute("DELETE FROM notes", []).unwrap();
        let entry = bin_linked_to(&mut store, 99);
        store.trash_restore(entry, None).unwrap();
        assert_eq!(linked(&store), None);
    }

    #[test]
    fn a_conversation_takes_its_notes_to_the_bin_and_brings_them_back_linked() {
        let dir = temp("notes-bin-session");
        let md_dir = dir.join("transcripts");
        let mirror = dir.join("notes");
        let mut store = Store::open_in_memory().unwrap();
        let folder = store.create_folder("Work").unwrap();
        let talk = conversation_note(&mut store, 1, "Talk");
        store.set_session_folder(1, folder).unwrap();
        store.save_note(talk, "My title", "<p>mine</p>", Some(&mirror)).unwrap();
        let bystander = plain_note(&mut store, "Bystander", "<p>b</p>");

        let binned = store.trash_session(1).unwrap();
        assert_eq!(binned, vec![talk]);
        let ids: Vec<i64> = store.list_notes(None, false).unwrap().iter().map(|n| n.id).collect();
        assert_eq!(ids, vec![bystander], "the conversation's note went with it");

        // One bin entry, and the note rides inside it.
        let entry = only_bin_entry(&store);
        assert_eq!(entry.kind, "session");
        let payload = bin_payload(&store, entry.id);
        let carried = payload["notes"].as_array().unwrap();
        assert_eq!(carried.len(), 1);
        assert_eq!(carried[0]["id"], talk);
        assert_eq!(carried[0]["title"], "My title");

        notes::remove_mirror(&mirror, talk);
        store.trash_restore(entry.id, Some(&md_dir)).unwrap();

        let n = store.get_note(talk).unwrap();
        assert_eq!(n.source_session_id, Some(1));
        assert_eq!(
            (n.title.as_str(), notes::strip_pids(&n.body).as_str()),
            ("My title", "<p>mine</p>")
        );
        assert_eq!(n.folder_id, folder);
        assert_eq!(store.sync_session_notes(None).unwrap(), 0, "no second note for it");
        assert_eq!(store.list_notes(None, false).unwrap().len(), 2);
        let md = std::fs::read_to_string(mirror.join(format!("{talk}.md"))).unwrap();
        assert_eq!(md, "# My title\n\nmine\n");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_restored_conversation_that_lands_under_a_new_id_takes_its_note_to_the_new_id() {
        let mut store = Store::open_in_memory().unwrap();
        let old = conversation_note(&mut store, 1, "Old");
        store.trash_session(1).unwrap();

        // The ids are free again, so a newer conversation takes them.
        let newer = conversation_note(&mut store, 1, "Newer");
        assert_eq!(newer, old);
        let entry = only_bin_entry(&store).id;
        store.trash_restore(entry, None).unwrap();

        let session: i64 = store
            .conn
            .query_row("SELECT id FROM sessions WHERE title = 'Old'", [], |r| r.get(0))
            .unwrap();
        assert_ne!(session, 1);
        let all = store.list_notes(None, false).unwrap();
        assert_eq!(all.len(), 2);
        let of = |s: i64| all.iter().find(|n| n.source_session_id == Some(s)).unwrap();
        assert_eq!(of(session).title, "Old");
        assert_eq!(of(1).title, "Newer");
        assert_ne!(of(session).id, of(1).id);
        assert_eq!(store.sync_session_notes(None).unwrap(), 0);
    }

    #[test]
    fn a_bin_entry_from_before_notes_rode_along_still_restores() {
        let mut store = Store::open_in_memory().unwrap();
        file(
            &store,
            1,
            "Legacy",
            "2024-01-01T00:00:00+00:00",
            Some("2024-01-01T01:00:00+00:00"),
            &[("user", "a")],
        );
        store.trash_session(1).unwrap();
        let entry = only_bin_entry(&store).id;
        let mut payload = bin_payload(&store, entry);
        payload.as_object_mut().unwrap().remove("notes");
        set_bin_payload(&store, entry, &payload);

        store.trash_restore(entry, None).unwrap();
        assert_eq!(session_state(&store, 1), (ROOT_FOLDER, false));
        assert!(store.list_notes(None, false).unwrap().is_empty());
        assert!(store.trash_list().unwrap().is_empty());
    }

    #[test]
    fn purging_or_emptying_the_bin_removes_note_entries() {
        let mut store = Store::open_in_memory().unwrap();
        for title in ["a", "b", "c"] {
            let id = plain_note(&mut store, title, "<p>x</p>");
            store.trash_note(id, None).unwrap();
        }
        let bin = store.trash_list().unwrap();
        assert_eq!(bin.len(), 3);

        store.trash_purge(bin[0].id).unwrap();
        assert_eq!(store.trash_list().unwrap().len(), 2);
        assert!(store.trash_restore(bin[0].id, None).is_err(), "purged for good");

        store.trash_empty().unwrap();
        assert!(store.trash_list().unwrap().is_empty());
        assert!(store.list_notes(None, false).unwrap().is_empty());
    }

    #[test]
    fn taking_a_folder_merge_apart_takes_the_conversations_notes_back_too() {
        let mut store = Store::open_in_memory().unwrap();
        let a = store.create_folder("A").unwrap();
        let b = store.create_folder("B").unwrap();
        let talk = conversation_note(&mut store, 1, "Talk");
        store.set_session_folder(1, a).unwrap();
        let plain = plain_note(&mut store, "Page", "<p>x</p>");
        store.move_note(plain, a).unwrap();

        store.merge_folders(a, b).unwrap();
        assert_eq!(store.get_note(talk).unwrap().folder_id, b);
        assert_eq!(store.get_note(plain).unwrap().folder_id, b);

        let restored = store.unmerge_folders(store.folder_merges().unwrap()[0].id).unwrap();
        assert_eq!(session_state(&store, 1).0, restored);
        assert_eq!(
            store.get_note(talk).unwrap().folder_id,
            restored,
            "it follows its conversation"
        );
        assert_eq!(
            store.get_note(plain).unwrap().folder_id,
            b,
            "a page the merge did not record stays"
        );
    }

    /// A bin made before notes existed refuses their kind until it is rebuilt,
    /// and the rebuild must not lose what is in it.
    #[test]
    fn an_old_bin_is_widened_to_hold_notes_without_losing_its_entries() {
        let store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute_batch(
                "DROP TABLE trash;
                 CREATE TABLE IF NOT EXISTS trash (
                     id         INTEGER PRIMARY KEY,
                     kind       TEXT NOT NULL CHECK (kind IN ('session','idea','make_output')),
                     label      TEXT NOT NULL DEFAULT '',
                     detail     TEXT NOT NULL DEFAULT '',
                     deleted_at TEXT NOT NULL,
                     payload    TEXT NOT NULL
                 );
                 INSERT INTO trash (kind, label, deleted_at, payload)
                 VALUES ('idea', 'old', '2024-01-01T00:00:00Z', '{}');",
            )
            .unwrap();
        let insert_note =
            "INSERT INTO trash (kind, deleted_at, payload) VALUES ('note', 'now', '{}')";
        assert!(store.conn.execute(insert_note, []).is_err());

        crate::store::schema::migrate(&store.conn).unwrap();
        assert_eq!(store.conn.execute(insert_note, []).unwrap(), 1);
        let kept: String = store
            .conn
            .query_row("SELECT label FROM trash WHERE kind = 'idea'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(kept, "old");

        // Already wide: a second open leaves it alone.
        crate::store::schema::migrate(&store.conn).unwrap();
        let rows: i64 =
            store.conn.query_row("SELECT COUNT(*) FROM trash", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 2);
    }

    /// A note of `words` words in Root, titled `title`.
    fn page(store: &mut Store, title: &str, words: usize) -> i64 {
        let n = store.create_note(None).unwrap();
        let body = format!("<p>{}</p>", vec!["word"; words].join(" "));
        store.save_note(n.id, title, &body, None).unwrap();
        n.id
    }

    fn candidate_ids(store: &Store, folder: Option<i64>) -> Vec<i64> {
        store.rate_candidates(folder, 100).unwrap().into_iter().map(|n| n.id).collect()
    }

    #[test]
    fn only_unrated_notes_long_enough_and_not_set_aside_are_up_for_rating() {
        let mut store = Store::open_in_memory().unwrap();
        let long = page(&mut store, "long", notes::rating::MIN_WORDS);
        let short = page(&mut store, "short", notes::rating::MIN_WORDS - 1);
        let aside = page(&mut store, "aside", 40);
        store.archive_note(aside, true).unwrap();
        let blank = store.create_note(None).unwrap().id;

        let got = candidate_ids(&store, None);
        assert_eq!(got, vec![long], "20 words is enough, 19 is not, and set aside or blank never");
        assert!(![short, aside, blank].iter().any(|id| got.contains(id)));
    }

    #[test]
    fn a_rated_note_waits_until_it_is_edited() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, "kings", 30);
        set_updated(&store, id, "2026-01-01T00:00:00+00:00");

        let text = store.note_texts(&[id]).unwrap().remove(0);
        assert_eq!(text.updated_at, "2026-01-01T00:00:00+00:00");
        let summary =
            store.set_note_quality(id, 0.7, " Names a claim. ", &text.updated_at).unwrap();
        assert_eq!(summary.quality, Some(0.7));
        assert_eq!(summary.quality_why, "Names a claim.");
        assert_eq!(summary.updated_at, "2026-01-01T00:00:00+00:00", "rating is not an edit");
        assert!(candidate_ids(&store, None).is_empty(), "rated, so not asked again");

        // Edited since: the note's own stamp moves past the one it was rated at.
        set_updated(&store, id, "2026-02-01T00:00:00+00:00");
        assert_eq!(candidate_ids(&store, None), vec![id]);
        assert_eq!(
            store.get_note(id).unwrap().quality,
            Some(0.7),
            "the old rating stands until replaced"
        );
    }

    #[test]
    fn a_rating_made_from_text_that_was_edited_while_the_model_read_it_comes_up_again() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, "kings", 30);
        set_updated(&store, id, "2026-03-01T00:00:00+00:00");

        // Rated from the text as it was at an earlier stamp.
        store.set_note_quality(id, 0.5, "Fine.", "2026-02-28T00:00:00+00:00").unwrap();
        assert_eq!(candidate_ids(&store, None), vec![id]);
    }

    #[test]
    fn a_rating_with_no_stamp_is_asked_for_again() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, "kings", 30);
        // Rated by something that did not record when.
        store.conn.execute("UPDATE notes SET quality = 0.9 WHERE id = ?1", [id]).unwrap();
        assert_eq!(candidate_ids(&store, None), vec![id]);
    }

    #[test]
    fn a_quality_is_kept_between_zero_and_one_and_a_missing_note_is_an_error() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, "kings", 30);
        assert_eq!(store.set_note_quality(id, 3.0, "", "t").unwrap().quality, Some(1.0));
        assert_eq!(store.set_note_quality(id, -1.0, "", "t").unwrap().quality, Some(0.0));
        assert!(store.set_note_quality(9_999, 0.5, "x", "t").is_err());
    }

    #[test]
    fn rating_selection_is_capped_newest_first_and_can_be_scoped_to_a_folder() {
        let mut store = Store::open_in_memory().unwrap();
        let folder = store.create_folder("Ideas").unwrap();
        let mut ids = Vec::new();
        for i in 0..45 {
            let id = page(&mut store, &format!("n{i}"), 25);
            set_updated(&store, id, &format!("2026-01-{:02}T00:00:00+00:00", i % 28 + 1));
            ids.push(id);
        }
        store.move_note(ids[3], folder).unwrap();

        let capped = store.rate_candidates(None, notes::rating::PER_CALL).unwrap();
        assert_eq!(capped.len(), notes::rating::PER_CALL);
        assert!(capped.windows(2).all(|w| w[0].updated_at >= w[1].updated_at), "newest edit first");

        let scoped = store.rate_candidates(Some(folder), 100).unwrap();
        assert_eq!(scoped.iter().map(|n| n.id).collect::<Vec<_>>(), vec![ids[3]]);
    }

    #[test]
    fn notes_are_read_as_plain_text_in_the_order_asked_once_each() {
        let mut store = Store::open_in_memory().unwrap();
        let a = store.create_note(None).unwrap().id;
        store
            .save_note(a, "Kings", "<h2>Heading</h2><p>A <em>king</em> is a story.</p>", None)
            .unwrap();
        let b = page(&mut store, "Bread", 3);
        store.archive_note(b, true).unwrap();

        let got = store.note_texts(&[b, 9_999, a, b]).unwrap();
        assert_eq!(got.iter().map(|n| n.id).collect::<Vec<_>>(), vec![b, a]);
        assert_eq!(got[1].title, "Kings");
        assert_eq!(got[1].text, "Heading\n\nA king is a story.");
        assert_eq!(got[1].words, 6);
        assert_eq!(got[0].words, 3, "a set aside note is still read when asked for by name");
    }

    #[test]
    fn recent_note_texts_skips_blank_and_set_aside_pages_and_stops_at_the_limit() {
        let mut store = Store::open_in_memory().unwrap();
        let folder = store.create_folder("Ideas").unwrap();
        let old = page(&mut store, "old", 5);
        let mid = page(&mut store, "mid", 5);
        let new = page(&mut store, "new", 5);
        let aside = page(&mut store, "aside", 5);
        let _blank = store.create_note(None).unwrap();
        store.archive_note(aside, true).unwrap();
        store.move_note(mid, folder).unwrap();
        for (id, day) in [(old, 1), (mid, 2), (new, 3), (aside, 4)] {
            set_updated(&store, id, &format!("2026-01-0{day}T00:00:00+00:00"));
        }

        let all: Vec<i64> =
            store.recent_note_texts(None, 10).unwrap().into_iter().map(|n| n.id).collect();
        assert_eq!(all, vec![new, mid, old]);
        assert_eq!(store.recent_note_texts(None, 2).unwrap().len(), 2);
        let scoped: Vec<i64> =
            store.recent_note_texts(Some(folder), 10).unwrap().into_iter().map(|n| n.id).collect();
        assert_eq!(scoped, vec![mid]);
    }

    #[test]
    fn note_summaries_follow_the_order_asked_and_skip_what_is_gone() {
        let mut store = Store::open_in_memory().unwrap();
        let a = page(&mut store, "a", 3);
        let b = page(&mut store, "b", 3);
        store.set_note_quality(b, 0.4, "Thin.", "t").unwrap();

        let got = store.note_summaries(&[b, 9_999, a, b]).unwrap();
        assert_eq!(got.iter().map(|n| n.id).collect::<Vec<_>>(), vec![b, a]);
        assert_eq!(got[0].quality_why, "Thin.");
        assert_eq!(got[1].quality_why, "");
    }

    #[test]
    fn a_note_from_the_bin_keeps_its_rating_and_its_stamp() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, "kings", 30);
        let stamp = store.note_texts(&[id]).unwrap().remove(0).updated_at;
        store.set_note_quality(id, 0.8, "Clear.", &stamp).unwrap();

        store.trash_note(id, None).unwrap();
        let bin = store.trash_list().unwrap();
        store.trash_restore(bin[0].id, None).unwrap();

        let back = store.get_note(id).unwrap();
        assert_eq!((back.quality, back.quality_why.as_str()), (Some(0.8), "Clear."));
        assert!(candidate_ids(&store, None).is_empty(), "restored, still rated, not asked again");
    }

    // ── paragraph ids, versions and comments ────────────────────────────────

    /// The ids of a stored body's blocks, in order.
    fn pids_of(store: &Store, id: i64) -> Vec<String> {
        let body = store.get_note(id).unwrap().body;
        body.split("data-pid=\"")
            .skip(1)
            .map(|s| s.split('"').next().unwrap().to_string())
            .collect()
    }

    #[test]
    fn a_saved_note_has_an_id_on_every_block_and_keeps_them_across_saves() {
        let mut store = Store::open_in_memory().unwrap();
        let id =
            plain_note(&mut store, "T", "<p>one</p><h2>two</h2><blockquote>three</blockquote>");
        let first = pids_of(&store, id);
        assert_eq!(first.len(), 3);
        assert!(first.iter().all(|p| notes::valid_pid(p)));

        // The page hands back what it was given, with one paragraph added.
        let body = store.get_note(id).unwrap().body;
        let more = format!("{body}<p>four</p>");
        store.save_note(id, "T", &more, None).unwrap();
        let second = pids_of(&store, id);
        assert_eq!(&second[..3], &first[..], "the ones it had stay");
        assert_eq!(second.len(), 4);
        assert!(!first.contains(&second[3]));
    }

    #[test]
    fn a_body_saved_without_ids_takes_the_ones_the_blocks_had_and_changes_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "T", "<p>one</p><p>two</p>");
        let ids = pids_of(&store, id);
        set_updated(&store, id, OLD);

        let s = store.save_note(id, "T", "<p>one</p><div>two</div>", None).unwrap();
        assert_eq!(s.updated_at, OLD, "nothing changed");
        assert_eq!(pids_of(&store, id), ids);

        // Another paragraph on the end is new and gets its own.
        store.save_note(id, "T", "<p>one</p><p>two</p><p>three</p>", None).unwrap();
        let after = pids_of(&store, id);
        assert_eq!(&after[..2], &ids[..]);
        assert!(!ids.contains(&after[2]));
    }

    #[test]
    fn the_same_id_on_two_blocks_is_fixed_on_save() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "T", "<p>x</p>");
        store
            .save_note(id, "T", "<p data-pid=\"dup123\">a</p><p data-pid=\"dup123\">b</p>", None)
            .unwrap();
        let ids = pids_of(&store, id);
        assert_eq!(ids[0], "dup123");
        assert_ne!(ids[1], "dup123");
    }

    #[test]
    fn opening_a_note_with_no_ids_gives_it_some_without_touching_its_date() {
        let mut store = Store::open_in_memory().unwrap();
        let talk = conversation_note(&mut store, 1, "Talk");
        // As a conversation made it: no ids, and an `updated_at` of its own.
        store
            .conn
            .execute("UPDATE notes SET body = '<p>a</p><p>b</p>' WHERE id = ?1", [talk])
            .unwrap();
        let before: String = store
            .conn
            .query_row("SELECT updated_at FROM notes WHERE id = ?1", [talk], |r| r.get(0))
            .unwrap();

        let opened = store.get_note(talk).unwrap();
        assert_eq!(opened.body.matches("data-pid=").count(), 2);
        assert_eq!(opened.updated_at, before);
        let stored: (String, String) = store
            .conn
            .query_row("SELECT body, updated_at FROM notes WHERE id = ?1", [talk], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap();
        assert_eq!(stored, (opened.body.clone(), before), "stored, silently");

        // Opened again: the same ids, nothing more to do.
        assert_eq!(store.get_note(talk).unwrap().body, opened.body);
    }

    #[test]
    fn versions_and_comments_round_trip_and_leave_the_note_where_it_was() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "T", "<p>one two three</p>");
        set_updated(&store, id, OLD);
        let pid = pids_of(&store, id).remove(0);

        let v1 = store.add_note_version(id, &pid, "original", "one <em>two</em> three").unwrap();
        let v2 = store.add_note_version(id, &pid, "original", "second").unwrap();
        let c1 = store.add_note_comment(id, &pid, "  Say what\n the plan is. ").unwrap();
        let c2 = store.add_note_comment(id, &pid, "And why.").unwrap();
        assert!(v2 > v1 && c2 > c1);

        let versions = store.list_note_versions(id).unwrap();
        assert_eq!(versions.iter().map(|v| v.id).collect::<Vec<_>>(), vec![v1, v2], "oldest first");
        assert_eq!(
            (versions[0].pid.as_str(), versions[0].kind.as_str(), versions[0].html.as_str()),
            (pid.as_str(), "original", "one <em>two</em> three")
        );
        assert!(DateTime::parse_from_rfc3339(&versions[0].created_at).is_ok());
        let comments = store.list_note_comments(id).unwrap();
        assert_eq!(comments.len(), 2);
        assert_eq!(
            (comments[0].pid.as_str(), comments[0].text.as_str()),
            (pid.as_str(), "Say what the plan is.")
        );

        store.delete_note_comment(c1).unwrap();
        store.delete_note_comment(c1).unwrap();
        assert_eq!(
            store.list_note_comments(id).unwrap().iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![c2]
        );

        assert_eq!(store.get_note(id).unwrap().updated_at, OLD, "keeping a version is not an edit");
        let other = plain_note(&mut store, "Other", "<p>x</p>");
        assert!(store.list_note_versions(other).unwrap().is_empty());
        assert!(store.list_note_comments(other).unwrap().is_empty());
    }

    #[test]
    fn a_version_or_comment_must_be_for_a_real_note_a_real_pid_and_a_known_kind() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "T", "<p>one two three</p>");
        assert!(store.add_note_version(9_999, "abc123", "original", "x").is_err());
        assert!(store.add_note_comment(9_999, "abc123", "x").is_err());
        assert!(store.add_note_version(id, "BAD", "original", "x").is_err());
        assert!(store.add_note_comment(id, "bad id", "x").is_err());
        assert!(store.add_note_version(id, "abc123", "mine", "x").is_err());
        assert!(store.add_note_comment(id, "abc123", "  ...  ").is_err(), "no words");
        for kind in ["original", "ai", "edited"] {
            assert!(store.add_note_version(id, "abc123", kind, "x").is_ok(), "{kind}");
        }
        let too_big = "a".repeat(notes::MAX_BODY_BYTES + 1);
        assert!(store.add_note_version(id, "abc123", "original", &too_big).is_err());
        let long = store.add_note_comment(id, "abc123", &"w ".repeat(2_000)).unwrap();
        let got = store.list_note_comments(id).unwrap().into_iter().find(|c| c.id == long).unwrap();
        assert!(got.text.chars().count() <= MAX_COMMENT_CHARS);
    }

    #[test]
    fn a_kept_paragraph_is_cut_to_the_subset_because_it_goes_back_into_the_page() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "T", "<p>one two three</p>");
        store
            .add_note_version(
                id,
                "abc123",
                "original",
                "ok <img src=x onerror=alert(1)><script>x()</script> <b>b</b>",
            )
            .unwrap();
        assert_eq!(store.list_note_versions(id).unwrap()[0].html, "ok <strong>b</strong>");
    }

    #[test]
    fn versions_and_comments_go_with_their_note() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "T", "<p>one two three</p>");
        store.add_note_version(id, "abc123", "original", "x").unwrap();
        store.add_note_comment(id, "abc123", "x y").unwrap();
        store.trash_note(id, None).unwrap();
        let count = |table: &str| -> i64 {
            store
                .conn
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!((count("note_versions"), count("note_comments")), (0, 0), "the cascade ran");
    }

    #[test]
    fn a_binned_note_brings_its_versions_and_comments_back() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "T", "<p>one two three</p>");
        let pid = pids_of(&store, id).remove(0);
        store.add_note_version(id, &pid, "original", "was <em>this</em>").unwrap();
        store.add_note_comment(id, &pid, "Unclear.").unwrap();
        let other = plain_note(&mut store, "Other", "<p>x y z</p>");
        store.add_note_comment(other, "other1", "Not mine.").unwrap();

        store.trash_note(id, None).unwrap();
        let entry = store.trash_list().unwrap().remove(0);
        // The bin's note row carries them; the notes table has no such columns.
        let payload = bin_payload(&store, entry.id);
        assert_eq!(payload["note"]["versions"].as_array().unwrap().len(), 1);
        assert_eq!(payload["note"]["comments"].as_array().unwrap().len(), 1);

        store.trash_restore(entry.id, None).unwrap();
        let versions = store.list_note_versions(id).unwrap();
        assert_eq!((versions.len(), versions[0].html.as_str()), (1, "was <em>this</em>"));
        assert_eq!(versions[0].pid, pid);
        assert_eq!(store.list_note_comments(id).unwrap()[0].text, "Unclear.");
        assert_eq!(
            store.list_note_comments(other).unwrap().len(),
            1,
            "the other note's is its own"
        );
    }

    #[test]
    fn a_binned_note_that_comes_back_under_a_new_id_takes_them_to_it() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "Mine", "<p>one two three</p>");
        store.add_note_version(id, "abc123", "original", "was").unwrap();
        store.add_note_comment(id, "abc123", "Unclear.").unwrap();
        store.trash_note(id, None).unwrap();
        let squatter = plain_note(&mut store, "Theirs", "<p>x y z</p>");
        assert_eq!(squatter, id);
        store.add_note_version(squatter, "zzz999", "original", "theirs").unwrap();

        store.trash_restore(only_bin_entry(&store).id, None).unwrap();
        let restored = store
            .list_notes(None, false)
            .unwrap()
            .into_iter()
            .find(|n| n.title == "Mine")
            .unwrap()
            .id;
        assert_ne!(restored, id);
        assert_eq!(store.list_note_versions(restored).unwrap()[0].html, "was");
        assert_eq!(store.list_note_comments(restored).unwrap()[0].text, "Unclear.");
        assert_eq!(store.list_note_versions(id).unwrap()[0].html, "theirs", "not the squatter's");
    }

    #[test]
    fn a_conversations_notes_take_their_versions_with_them_through_the_bin() {
        let mut store = Store::open_in_memory().unwrap();
        let talk = conversation_note(&mut store, 1, "Talk");
        let pid = pids_of(&store, talk).remove(0);
        store.add_note_version(talk, &pid, "original", "was").unwrap();
        store.add_note_comment(talk, &pid, "Unclear.").unwrap();

        store.trash_session(1).unwrap();
        store.trash_restore(only_bin_entry(&store).id, None).unwrap();

        let back = store.list_notes(None, false).unwrap().remove(0).id;
        assert_eq!(store.list_note_versions(back).unwrap().len(), 1);
        assert_eq!(store.list_note_comments(back).unwrap().len(), 1);
    }

    #[test]
    fn an_old_bin_entry_with_no_versions_restores_as_it_did() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "Old", "<p>one two three</p>");
        store.trash_note(id, None).unwrap();
        let entry = only_bin_entry(&store).id;
        let mut payload = bin_payload(&store, entry);
        payload["note"].as_object_mut().unwrap().remove("versions");
        payload["note"].as_object_mut().unwrap().remove("comments");
        set_bin_payload(&store, entry, &payload);
        store.trash_restore(entry, None).unwrap();
        assert_eq!(store.get_note(id).unwrap().title, "Old");
        assert!(store.list_note_versions(id).unwrap().is_empty());
    }

    // ── the history of a paragraph: `edited` versions written by `save_note` ──

    /// A page of a plain paragraph and a paragraph of model text, saved.
    fn page_with_model_text(store: &mut Store) -> (i64, String) {
        let id = plain_note(store, "T", "<p>Mine.</p><p><span class=\"ai\">Theirs.</span></p>");
        let pid = pids_of(store, id).remove(1);
        (id, pid)
    }

    fn save_second(store: &mut Store, id: i64, second: &str) {
        let body = format!("<p>Mine.</p>{second}");
        store.save_note(id, "T", &body, None).unwrap();
    }

    fn kept(store: &Store, id: i64) -> Vec<(String, String)> {
        store.list_note_versions(id).unwrap().into_iter().map(|v| (v.kind, v.html)).collect()
    }

    /// Make every version of the note look old, so the next save is not folded into one.
    fn age_versions(store: &Store, id: i64) {
        store
            .conn
            .execute(
                "UPDATE note_versions SET created_at = ?2 WHERE note_id = ?1",
                params![id, OLD],
            )
            .unwrap();
    }

    #[test]
    fn changing_model_text_keeps_the_new_content_as_an_edited_version() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, pid) = page_with_model_text(&mut store);
        store.add_note_version(id, &pid, "original", "Mine, first.").unwrap();
        save_second(&mut store, id, "<p><span class=\"ai\">Theirs, better.</span></p>");

        let versions = store.list_note_versions(id).unwrap();
        assert_eq!(versions.len(), 2);
        assert_eq!(
            (versions[1].pid.as_str(), versions[1].kind.as_str(), versions[1].html.as_str()),
            (pid.as_str(), "edited", "<span class=\"ai\">Theirs, better.</span>")
        );
    }

    #[test]
    fn taking_the_model_text_as_ones_own_is_kept_as_an_edited_version() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = page_with_model_text(&mut store);
        save_second(&mut store, id, "<p>Theirs.</p>");
        assert_eq!(kept(&store, id), vec![("edited".to_string(), "Theirs.".to_string())]);
    }

    #[test]
    fn a_save_that_leaves_model_text_alone_keeps_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = page_with_model_text(&mut store);
        // The plain paragraph changes; the yellow one does not.
        store
            .save_note(
                id,
                "T",
                "<p>Mine, changed.</p><p><span class=\"ai\">Theirs.</span></p>",
                None,
            )
            .unwrap();
        // Only the title changes.
        store
            .save_note(
                id,
                "Other",
                "<p>Mine, changed.</p><p><span class=\"ai\">Theirs.</span></p>",
                None,
            )
            .unwrap();
        assert!(kept(&store, id).is_empty());
    }

    #[test]
    fn a_page_with_no_model_text_keeps_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "T", "<p>one</p><p>two</p>");
        store.save_note(id, "T", "<p>one, edited</p><p>two, edited</p>", None).unwrap();
        assert!(kept(&store, id).is_empty());
    }

    #[test]
    fn typing_inside_a_minute_rewrites_the_edited_version_in_place() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = page_with_model_text(&mut store);
        for text in ["Theirs, a", "Theirs, ab", "Theirs, abc"] {
            save_second(&mut store, id, &format!("<p><span class=\"ai\">{text}</span></p>"));
        }
        assert_eq!(
            kept(&store, id),
            vec![("edited".to_string(), "<span class=\"ai\">Theirs, abc</span>".to_string())],
            "one row, with the latest text"
        );

        // Later, it is a new stage.
        age_versions(&store, id);
        save_second(&mut store, id, "<p><span class=\"ai\">Theirs, abcd</span></p>");
        assert_eq!(kept(&store, id).len(), 2);
    }

    #[test]
    fn a_row_that_is_not_an_edit_is_never_folded_into() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, pid) = page_with_model_text(&mut store);
        // Just written, and not an `edited` one: the next stage is a row of its own.
        store.add_note_version(id, &pid, "ai", "<span class=\"ai\">Theirs.</span>").unwrap();
        save_second(&mut store, id, "<p><span class=\"ai\">Theirs, edited</span></p>");
        let kinds: Vec<_> = kept(&store, id).into_iter().map(|(k, _)| k).collect();
        assert_eq!(kinds, ["ai", "edited"]);
    }

    #[test]
    fn only_the_oldest_edited_versions_go_past_the_cap() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, pid) = page_with_model_text(&mut store);
        store.add_note_version(id, &pid, "original", "Mine, first.").unwrap();
        store.add_note_version(id, &pid, "ai", "<span class=\"ai\">Theirs.</span>").unwrap();
        for n in 0..EDITED_KEEP + 10 {
            age_versions(&store, id);
            save_second(&mut store, id, &format!("<p><span class=\"ai\">Theirs {n}</span></p>"));
        }
        let rows = kept(&store, id);
        let count = |kind: &str| rows.iter().filter(|(k, _)| k == kind).count();
        assert_eq!((count("original"), count("ai")), (1, 1), "never deleted");
        assert_eq!(count("edited") as i64, EDITED_KEEP);
        let last = format!("<span class=\"ai\">Theirs {}</span>", EDITED_KEEP + 9);
        assert_eq!(rows.last().unwrap(), &("edited".to_string(), last), "the newest stay");
        let first_edited = rows.iter().find(|(k, _)| k == "edited").unwrap();
        assert_eq!(first_edited.1, "<span class=\"ai\">Theirs 10</span>", "the oldest went");
    }

    #[test]
    fn the_cap_is_per_paragraph() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(
            &mut store,
            "T",
            "<p><span class=\"ai\">A</span></p><p><span class=\"ai\">B</span></p>",
        );
        for n in 0..EDITED_KEEP + 3 {
            age_versions(&store, id);
            let body =
                format!("<p><span class=\"ai\">A {n}</span></p><p><span class=\"ai\">B</span></p>");
            store.save_note(id, "T", &body, None).unwrap();
        }
        let second = pids_of(&store, id).remove(1);
        store.add_note_version(id, &second, "edited", "b").unwrap();
        let count: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM note_versions WHERE note_id = ?1 AND kind = 'edited'",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            count,
            EDITED_KEEP + 1,
            "the other paragraph's row is not counted against the first's"
        );
    }

    #[test]
    fn content_the_paragraph_already_has_a_version_of_is_not_kept_twice() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, pid) = page_with_model_text(&mut store);
        store.add_note_version(id, &pid, "original", "Back again.").unwrap();
        // The writer puts the original back, and the page is saved with it.
        save_second(&mut store, id, "<p>Back again.</p>");
        assert_eq!(kept(&store, id).len(), 1, "no second copy of the original");
    }

    #[test]
    fn a_restore_is_not_folded_into_the_version_of_what_it_replaced() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, pid) = page_with_model_text(&mut store);
        store.add_note_version(id, &pid, "original", "Mine, first.").unwrap();
        // The writer typed in the yellow, and that was kept.
        save_second(&mut store, id, "<p><span class=\"ai\">Theirs, typed over</span></p>");
        // Restore, as the window does it: what is replaced, then what goes in, then the save.
        store
            .add_note_version(
                id,
                &pid,
                "edited",
                "<span class=\"ai\">Theirs, typed over, again</span>",
            )
            .unwrap();
        store.add_note_version(id, &pid, "edited", "Theirs.").unwrap();
        save_second(&mut store, id, "<p>Theirs.</p>");
        let rows = kept(&store, id);
        assert_eq!(rows.len(), 4);
        assert_eq!(
            rows[2].1, "<span class=\"ai\">Theirs, typed over, again</span>",
            "what was replaced survives"
        );
    }

    #[test]
    fn keeping_a_stage_is_no_edit_beyond_the_save() {
        let mut store = Store::open_in_memory().unwrap();
        let (id, _) = page_with_model_text(&mut store);
        set_updated(&store, id, OLD);
        // Nothing to keep, nothing changed: the date stays where it was.
        store
            .save_note(id, "T", "<p>Mine.</p><p><span class=\"ai\">Theirs.</span></p>", None)
            .unwrap();
        assert_eq!(store.get_note(id).unwrap().updated_at, OLD);
        // A change moves it, as it always did.
        save_second(&mut store, id, "<p>Theirs.</p>");
        assert_ne!(store.get_note(id).unwrap().updated_at, OLD);
    }

    // ── empty notes ─────────────────────────────────────────────────────────

    fn note_count(store: &Store) -> i64 {
        store.conn.query_row("SELECT COUNT(*) FROM notes", [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn a_note_with_nothing_in_it_is_deleted_for_good_and_its_copy_goes_with_it() {
        let dir = temp("notes-purge");
        let mut store = Store::open_in_memory().unwrap();
        let bare = store.create_note(None).unwrap().id;
        let blank = plain_note(&mut store, "  \t ", "<p><br></p><p>&nbsp;</p>");
        // Folder and archive state do not matter.
        let folder = store.create_folder("Elsewhere").unwrap();
        let aside = store.create_note(Some(folder)).unwrap().id;
        store.archive_note(aside, true).unwrap();
        for id in [bare, blank, aside] {
            notes::write_mirror(&dir, id, "", "");
            assert!(dir.join(format!("{id}.md")).exists());
        }
        let kept = plain_note(&mut store, "Kept", "<p>words</p>");
        notes::write_mirror(&dir, kept, "Kept", "<p>words</p>");

        assert_eq!(store.purge_empty_notes(Some(&dir)).unwrap(), 3);
        assert_eq!(note_count(&store), 1);
        assert_eq!(store.get_note(kept).unwrap().title, "Kept");
        for id in [bare, blank, aside] {
            assert!(!dir.join(format!("{id}.md")).exists(), "copy of {id} removed");
        }
        assert!(dir.join(format!("{kept}.md")).exists());
        let in_the_bin: i64 =
            store.conn.query_row("SELECT COUNT(*) FROM trash", [], |r| r.get(0)).unwrap();
        assert_eq!(in_the_bin, 0, "there is nothing to restore, so no bin entry");

        assert_eq!(
            store.purge_empty_notes(Some(&dir)).unwrap(),
            0,
            "a second run has nothing to do"
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn a_title_or_any_words_keep_a_note() {
        let mut store = Store::open_in_memory().unwrap();
        let titled = plain_note(&mut store, "Only a title", "");
        let worded = plain_note(&mut store, "", "<p>one word</p>");
        // The model's words are words.
        let inked = plain_note(&mut store, "", "<p><span class=\"ai\">model</span></p>");
        assert_eq!(store.purge_empty_notes(None).unwrap(), 0);
        for id in [titled, worded, inked] {
            assert!(store.get_note(id).is_ok());
        }
    }

    #[test]
    fn a_conversation_a_version_or_a_comment_keep_an_empty_note() {
        let mut store = Store::open_in_memory().unwrap();
        // The note a conversation became.
        let made = conversation_note(&mut store, 1, "");
        store.conn.execute("UPDATE notes SET title = '', body = '' WHERE id = ?1", [made]).unwrap();
        // A conversation was had about this one.
        let talked = store.create_note(None).unwrap().id;
        file(
            &store,
            2,
            "About it",
            "2024-01-01T00:00:00+00:00",
            Some("2024-01-01T01:00:00+00:00"),
            &[("user", "hi")],
        );
        store
            .conn
            .execute("INSERT INTO session_notes (session_id, note_id) VALUES (2, ?1)", [talked])
            .unwrap();
        let versioned = store.create_note(None).unwrap().id;
        store.add_note_version(versioned, "abc123", "original", "x").unwrap();
        let commented = store.create_note(None).unwrap().id;
        store.add_note_comment(commented, "abc123", "Unclear.").unwrap();
        let bare = store.create_note(None).unwrap().id;

        assert_eq!(store.purge_empty_notes(None).unwrap(), 1);
        for id in [made, talked, versioned, commented] {
            assert!(store.get_note(id).is_ok(), "{id} kept");
        }
        assert!(store.get_note(bare).is_err());
    }

    // ── titles ──────────────────────────────────────────────────────────────

    const SEVEN: &str = "<p>one two three four five six seven</p>";

    fn auto_of(store: &Store, id: i64) -> (i64, Option<i64>) {
        store
            .conn
            .query_row("SELECT title_auto, titled_hash FROM notes WHERE id = ?1", [id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .unwrap()
    }

    #[test]
    fn a_title_the_writer_typed_is_theirs_and_is_never_offered_for_naming() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "Mine", SEVEN);
        assert_eq!(auto_of(&store, id).0, 0);
        assert_eq!(store.title_candidate(id).unwrap(), None);
        assert!(!store.set_auto_title(id, "Not mine", 7, None).unwrap());
        assert_eq!(store.get_note(id).unwrap().title, "Mine");
        // A save that sends the same title back says nothing new about whose it is.
        store
            .save_note(id, "Mine", "<p>one two three four five six seven eight</p>", None)
            .unwrap();
        assert_eq!(auto_of(&store, id).0, 0);
        assert!(store.title_candidate(99_999).is_err());
    }

    #[test]
    fn the_models_title_is_marked_so_and_remembers_the_words_it_came_from() {
        let dir = temp("notes-autotitle");
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "", SEVEN);
        set_updated(&store, id, OLD);
        let job = store.title_candidate(id).unwrap().expect("unnamed and long enough");
        assert_eq!(job.words, "one two three four five six seven");

        assert!(store.set_auto_title(id, "  Counting to seven ", job.hash, Some(&dir)).unwrap());
        let n = store.get_note(id).unwrap();
        assert_eq!(n.title, "Counting to seven");
        assert_eq!(n.updated_at, OLD, "a name is not an edit, so the note stays where it was");
        assert_eq!(auto_of(&store, id), (1, Some(job.hash)));
        let md = std::fs::read_to_string(dir.join(format!("{id}.md"))).unwrap();
        assert!(md.starts_with("# Counting to seven\n"));
        std::fs::remove_dir_all(&dir).ok();

        // Still the model's, so still unnamed: but never the same words twice.
        assert_eq!(store.title_candidate(id).unwrap(), None);
        // Grown, it is offered again, and the new title replaces the old.
        store
            .save_note(
                id,
                "Counting to seven",
                "<p>one two three four five six seven eight nine</p>",
                None,
            )
            .unwrap();
        assert_eq!(
            auto_of(&store, id).0,
            1,
            "saving the title back unchanged does not make it theirs"
        );
        let again = store.title_candidate(id).unwrap().expect("the words changed");
        assert_ne!(again.hash, job.hash);
        assert!(store.set_auto_title(id, "Counting to nine", again.hash, None).unwrap());
        assert_eq!(store.get_note(id).unwrap().title, "Counting to nine");
    }

    #[test]
    fn a_title_that_arrives_after_the_writer_named_the_note_is_dropped() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "", SEVEN);
        let job = store.title_candidate(id).unwrap().unwrap();
        // The model was thinking; the writer typed a title meanwhile.
        store.save_note(id, "Typed", SEVEN, None).unwrap();
        assert!(!store.set_auto_title(id, "Too late", job.hash, None).unwrap());
        assert_eq!(store.get_note(id).unwrap().title, "Typed");
        assert_eq!(auto_of(&store, id), (0, None));
        // The same through the list's rename.
        let other = plain_note(&mut store, "", SEVEN);
        let job = store.title_candidate(other).unwrap().unwrap();
        store.rename_note(other, "Renamed", None).unwrap();
        assert!(!store.set_auto_title(other, "Too late", job.hash, None).unwrap());
        assert_eq!(store.get_note(other).unwrap().title, "Renamed");
    }

    #[test]
    fn two_answers_for_the_same_words_write_one_title() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "", SEVEN);
        let job = store.title_candidate(id).unwrap().unwrap();
        assert!(store.set_auto_title(id, "First", job.hash, None).unwrap());
        assert!(!store.set_auto_title(id, "Second", job.hash, None).unwrap());
        assert_eq!(store.get_note(id).unwrap().title, "First");
        assert!(
            !store.set_auto_title(id, "  ", job.hash + 1, None).unwrap(),
            "a blank is no title"
        );
    }

    #[test]
    fn a_note_with_fewer_than_six_words_of_the_writers_own_is_not_offered() {
        let mut store = Store::open_in_memory().unwrap();
        let few = plain_note(&mut store, "", "<p>one two three four five</p>");
        assert_eq!(store.title_candidate(few).unwrap(), None);
        // The model's ink does not count towards the six, and is not shown to it.
        let inked = plain_note(
            &mut store,
            "",
            "<p>one two three <span class=\"ai\">four five six seven eight nine</span></p>",
        );
        assert_eq!(store.title_candidate(inked).unwrap(), None);
        let mixed = plain_note(
            &mut store,
            "",
            "<p>one two three four five six <span class=\"ai\">and the model said more</span></p>",
        );
        assert_eq!(
            store.title_candidate(mixed).unwrap().unwrap().words,
            "one two three four five six"
        );
        let bare = store.create_note(None).unwrap().id;
        assert_eq!(store.title_candidate(bare).unwrap(), None);
    }

    #[test]
    fn clearing_the_title_makes_the_note_unnamed_again_even_for_the_same_words() {
        let mut store = Store::open_in_memory().unwrap();
        let id = plain_note(&mut store, "", SEVEN);
        let job = store.title_candidate(id).unwrap().unwrap();
        store.set_auto_title(id, "Counting", job.hash, None).unwrap();
        assert_eq!(store.title_candidate(id).unwrap(), None);

        // From the title field.
        store.save_note(id, "My own", SEVEN, None).unwrap();
        assert_eq!(auto_of(&store, id).0, 0);
        assert_eq!(store.title_candidate(id).unwrap(), None);
        store.save_note(id, "", SEVEN, None).unwrap();
        assert_eq!(auto_of(&store, id), (1, None));
        assert_eq!(store.title_candidate(id).unwrap().unwrap().hash, job.hash);

        // From the list.
        store.set_auto_title(id, "Counting", job.hash, None).unwrap();
        store.rename_note(id, "Named", None).unwrap();
        assert_eq!(auto_of(&store, id), (0, Some(job.hash)));
        store.rename_note(id, "   ", None).unwrap();
        assert_eq!(auto_of(&store, id), (1, None));
        assert!(store.title_candidate(id).unwrap().is_some());
    }

    #[test]
    fn a_conversation_made_into_a_note_is_unnamed_and_the_writers_notes_are_not() {
        let mut store = Store::open_in_memory().unwrap();
        let talk = conversation_note(&mut store, 1, "Talk");
        let mine = plain_note(&mut store, "Mine", "<p>x</p>");
        assert_eq!(auto_of(&store, talk), (1, None), "its title came from the model");
        assert_eq!(auto_of(&store, mine), (0, None));
    }
}
