//! The map is made from notes: each mapped note has a hidden source session.
//!
//! The reading pipeline hangs on a session: its turns, the evidence offsets into
//! its transcript, the check that every quote is found verbatim, reconciliation.
//! Rather than rewrite any of that for a page of HTML, a note that has been
//! mapped gets one session of kind `note` whose transcript is a log of what has
//! been mapped of it (`note_maps` links the two; `note_map_paras` records which
//! paragraphs, by their `data-pid`, with a hash of the person's words).
//!
//! Mapping a note appends only its unmapped paragraphs, in page order, as new
//! turns at the end of that session, through the same code that grows a
//! conversation picked back up (`write_extension`): nothing before the join
//! moves, so evidence stays valid, and the extractor reads only the turns after
//! `digested_turns`. A paragraph the person edits after it was mapped is added
//! again as a new turn and the old turn stays; one deleted stays in the log.
//! Nothing here calls a model: mapping only puts words on the list to be read,
//! and reading waits for the person (invariant 10).
//!
//! The session is not a conversation. Which lists leave it out, and which keep
//! it, is the table in `docs/vault/store-and-schema.md`.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use rusqlite::{params, Connection, OptionalExtension};

use super::{write_extension, Result, Store, StoreError, StoredTurn};
use crate::llm::types::{Message, Role};
use crate::notes::{self, mapping};
use crate::session::transcript;

/// The paragraphs of one note that are in its log: paragraph id to the hash of
/// what was mapped.
pub(super) fn mapped_of(conn: &Connection, note_id: i64) -> Result<HashMap<String, i64>> {
    let mut stmt =
        conn.prepare_cached("SELECT pid, hash FROM note_map_paras WHERE note_id = ?1")?;
    let rows = stmt.query_map([note_id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// [`mapped_of`] for every note in a folder (all of them for `None`) that is, or
/// is not, set aside: one query for a whole list, so that saying what is mapped
/// of each note costs no more than reading them.
pub(super) fn map_index(
    conn: &Connection,
    folder: Option<i64>,
    archived: bool,
) -> Result<HashMap<i64, HashMap<String, i64>>> {
    let mut stmt = conn.prepare_cached(
        "SELECT p.note_id, p.pid, p.hash
           FROM note_map_paras p JOIN notes n ON n.id = p.note_id
          WHERE (?1 IS NULL OR n.folder_id = ?1) AND n.archived = ?2",
    )?;
    let rows = stmt.query_map(params![folder, archived as i64], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
    })?;
    let mut out: HashMap<i64, HashMap<String, i64>> = HashMap::new();
    for row in rows {
        let (note, pid, hash) = row?;
        out.entry(note).or_default().insert(pid, hash);
    }
    Ok(out)
}

/// A note's source session follows the note: its folder and whether it is set
/// aside. A log that stayed behind in another folder would put a note's ideas in
/// a folder the note is not in.
pub(super) fn follow_note(conn: &Connection, note_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE sessions SET
            folder_id = (SELECT n.folder_id FROM notes n JOIN note_maps m ON m.note_id = n.id
                          WHERE m.session_id = sessions.id),
            archived  = (SELECT n.archived FROM notes n JOIN note_maps m ON m.note_id = n.id
                          WHERE m.session_id = sessions.id)
          WHERE kind = 'note'
            AND id IN (SELECT m.session_id FROM note_maps m WHERE m.note_id = ?1)",
        [note_id],
    )?;
    Ok(())
}

/// [`follow_note`] for the notes a conversation became, when the conversation
/// (and with it those notes) is moved or set aside.
pub(super) fn follow_notes_of(conn: &Connection, session_id: i64) -> Result<()> {
    conn.execute(
        "UPDATE sessions SET
            folder_id = (SELECT n.folder_id FROM notes n JOIN note_maps m ON m.note_id = n.id
                          WHERE m.session_id = sessions.id),
            archived  = (SELECT n.archived FROM notes n JOIN note_maps m ON m.note_id = n.id
                          WHERE m.session_id = sessions.id)
          WHERE kind = 'note'
            AND id IN (SELECT m.session_id FROM note_maps m JOIN notes n ON n.id = m.note_id
                        WHERE n.source_session_id = ?1)",
        [session_id],
    )?;
    Ok(())
}

/// [`follow_note`] for every mapped note: after a folder merge is taken apart,
/// which moves conversations and their notes back but leaves a page of its own
/// where it is.
pub(super) fn follow_all(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE sessions SET
            folder_id = (SELECT n.folder_id FROM notes n JOIN note_maps m ON m.note_id = n.id
                          WHERE m.session_id = sessions.id),
            archived  = (SELECT n.archived FROM notes n JOIN note_maps m ON m.note_id = n.id
                          WHERE m.session_id = sessions.id)
          WHERE kind = 'note' AND id IN (SELECT session_id FROM note_maps)",
        [],
    )?;
    Ok(())
}

/// The source session keeps the note's current title (the Ideas panel names it
/// that way). Locked from its creation, so a read never renames it.
pub(super) fn sync_title(conn: &Connection, note_id: i64, title: &str) -> Result<()> {
    conn.execute(
        "UPDATE sessions SET title = ?2
          WHERE kind = 'note' AND title <> ?2
            AND id IN (SELECT session_id FROM note_maps WHERE note_id = ?1)",
        params![note_id, title.trim()],
    )?;
    Ok(())
}

/// Remove a note's source session, because the note is going (to the bin, or
/// with the conversation it was made from). Run inside the transaction that
/// deletes the note.
///
/// A session delete cascades to its turns and quotes, so an idea left with no
/// quote anywhere is archived first, not deleted: nothing the person thought is
/// lost to this (invariant 8), exactly as when a conversation is deleted. The
/// mapped state goes too, and is not restored with the note. Returns the ideas
/// that had a quote in the session, so a caller that is deleting more than this
/// can look at them again once it has.
pub(super) fn drop_note_source(conn: &Connection, note_id: i64) -> Result<Vec<i64>> {
    let Some(session) = conn
        .query_row("SELECT session_id FROM note_maps WHERE note_id = ?1", [note_id], |r| {
            r.get::<_, i64>(0)
        })
        .optional()?
    else {
        return Ok(Vec::new());
    };
    let touched: Vec<i64> = {
        let mut stmt =
            conn.prepare("SELECT DISTINCT idea_id FROM evidence WHERE session_id = ?1")?;
        let rows = stmt.query_map([session], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    conn.execute(
        "UPDATE ideas SET archived = 1
          WHERE kind = 'extracted'
            AND id IN (SELECT DISTINCT idea_id FROM evidence WHERE session_id = ?1)
            AND NOT EXISTS (SELECT 1 FROM evidence e2
                             WHERE e2.idea_id = ideas.id AND e2.session_id <> ?1)",
        [session],
    )?;
    conn.execute("DELETE FROM note_map_paras WHERE note_id = ?1", [note_id])?;
    // Turns, quotes and the link go by cascade.
    conn.execute("DELETE FROM sessions WHERE id = ?1", [session])?;
    Ok(touched)
}

impl Store {
    /// Make sure this session is not a note's. Everything a person can do to a
    /// conversation by its id (rename, file, set aside, bin) is refused for the
    /// hidden log of a note: it is not theirs to rename or bin, and doing it
    /// there would leave the note and its log disagreeing. The note is what to
    /// change.
    pub(super) fn refuse_note_session(&self, session_id: i64) -> Result<()> {
        if self.session_kind(session_id)?.as_deref() == Some("note") {
            return Err(StoreError::Other(
                "That is the record of a note's words, not a conversation. Change the note instead."
                    .into(),
            ));
        }
        Ok(())
    }

    /// The session this note's mapped words are logged in, if it has been mapped.
    pub fn note_source_session(&self, note_id: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row("SELECT session_id FROM note_maps WHERE note_id = ?1", [note_id], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// The note a source session is the log of, if it is one.
    pub fn note_of_session(&self, session_id: i64) -> Result<Option<i64>> {
        Ok(self
            .conn
            .query_row("SELECT note_id FROM note_maps WHERE session_id = ?1", [session_id], |r| {
                r.get(0)
            })
            .optional()?)
    }

    /// Put the unmapped paragraphs of one note on the list to be read: append
    /// them, in page order, to the end of the note's source session (made if the
    /// note has none) and record them as mapped, in one transaction. Returns how
    /// many paragraphs were appended; nothing is appended, and the session is left
    /// as it was, when there is nothing of the person's words to add or the note
    /// is being read this moment (a read counts the turns when it ends, so turns
    /// added during it would be marked read without having been).
    ///
    /// A paragraph that is wholly the model's goes in as an `assistant` turn so
    /// the reader has the context, and is never counted as the person's; on its
    /// own it is not worth a read and waits for some of the person's words to go
    /// with. The session is left `pending`. No model is called.
    pub fn map_note(&mut self, note_id: i64) -> Result<usize> {
        let (title, body, folder, archived, created_at): (String, String, i64, i64, String) = self
            .conn
            .query_row(
                "SELECT title, body, folder_id, archived, created_at FROM notes WHERE id = ?1",
                [note_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .optional()?
            .ok_or_else(|| StoreError::Other(format!("note {note_id} does not exist")))?;

        // The log is tied to paragraph ids, and a body written before ids existed
        // (or by anything but the editor) has none. Give them, and keep them: ids
        // made on every call would leave nothing ever mapped. Not an edit of the
        // note, so `updated_at` stays; the editor's next save takes the ids the
        // blocks already hold (`assign_pids_from`).
        let body_ided = notes::assign_pids(&body, notes::new_pid);
        if body_ided != body {
            self.conn
                .execute("UPDATE notes SET body = ?2 WHERE id = ?1", params![note_id, body_ided])?;
        }
        let paras = mapping::paragraphs(&body_ided);
        let mapped = mapped_of(&self.conn, note_id)?;
        if !mapping::has_work(&paras, &mapped) {
            return Ok(0);
        }
        let todo = mapping::unmapped(&paras, &mapped);

        let tx = self.conn.transaction()?;
        let existing: Option<(i64, String)> = tx
            .query_row(
                "SELECT m.session_id, s.extract_state
                   FROM note_maps m JOIN sessions s ON s.id = m.session_id
                  WHERE m.note_id = ?1",
                [note_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let session_id = match existing {
            Some((_, state)) if state == "extracting" => return Ok(0),
            Some((id, _)) => id,
            None => {
                let now = Utc::now().to_rfc3339();
                // When the person began the page, not when it was mapped: the
                // ideas read from it are dated by it.
                let started = DateTime::parse_from_rfc3339(&created_at)
                    .map(|d| d.to_rfc3339())
                    .unwrap_or_else(|_| now.clone());
                tx.execute(
                    "INSERT INTO sessions
                       (uid, started_at, ended_at, transcript, model, title, title_locked,
                        archived, folder_id, extract_state, kind)
                     VALUES (lower(hex(randomblob(16))), ?1, ?2, '', ?3, ?4, 1, ?5, ?6, 'pending', 'note')",
                    params![started, now, format!("note/{note_id}"), title.trim(), archived, folder],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO note_maps (note_id, session_id) VALUES (?1, ?2)",
                    params![note_id, id],
                )?;
                id
            }
        };

        // What the log says now, with the new paragraphs after it.
        let before: Vec<StoredTurn> = {
            let mut stmt = tx.prepare(
                "SELECT id, ord, role, text, start_byte, end_byte
                   FROM turns WHERE session_id = ?1 ORDER BY ord",
            )?;
            let rows = stmt.query_map([session_id], |r| {
                Ok(StoredTurn {
                    id: r.get(0)?,
                    ord: r.get(1)?,
                    role: r.get(2)?,
                    text: r.get(3)?,
                    start_byte: r.get(4)?,
                    end_byte: r.get(5)?,
                })
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut messages: Vec<Message> = before
            .iter()
            .map(|t| Message {
                role: if t.role == "user" { Role::User } else { Role::Assistant },
                content: t.text.clone(),
            })
            .collect();
        for p in &todo {
            messages.push(Message {
                role: if p.is_ai() { Role::Assistant } else { Role::User },
                content: p.text().to_string(),
            });
        }
        // Rendered where every transcript is (invariant 4), so the offsets that
        // evidence is stored against come from the same place as any other's.
        let rendered = transcript::render(&messages);
        write_extension(&tx, session_id, &rendered, &before, None)?;

        let now = Utc::now().to_rfc3339();
        for p in &todo {
            tx.execute(
                "INSERT INTO note_map_paras (note_id, pid, hash, words, mapped_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(note_id, pid) DO UPDATE
                   SET hash = excluded.hash, words = excluded.words, mapped_at = excluded.mapped_at",
                params![note_id, p.pid, p.hash(), p.words() as i64, now],
            )?;
        }
        tx.commit()?;
        Ok(todo.len())
    }

    /// Map every note in a folder (every folder for `None`) that is not set aside
    /// and has words not yet mapped, and say how many notes now wait to be read.
    /// Calls no model: reading starts when the person asks for it.
    pub fn map_notes(&mut self, folder: Option<i64>) -> Result<usize> {
        let ids: Vec<i64> = {
            let mut stmt = self.conn.prepare_cached(
                "SELECT id FROM notes WHERE archived = 0 AND (?1 IS NULL OR folder_id = ?1)
                  ORDER BY id",
            )?;
            let rows = stmt.query_map([folder], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for id in ids {
            self.map_note(id)?;
        }
        Ok(self.pending_extraction_in(folder)?.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Kinds, ROOT_FOLDER};

    /// A page of paragraphs, each with an id, as the editor saves them.
    fn page(store: &mut Store, blocks: &[(&str, &str)]) -> i64 {
        let note = store.create_note(None).unwrap();
        let body: String = blocks
            .iter()
            .map(|(pid, inner)| format!("<p data-pid=\"{pid}\">{inner}</p>"))
            .collect();
        store.save_note(note.id, "A page", &body, None).unwrap();
        note.id
    }

    fn rewrite(store: &mut Store, id: i64, blocks: &[(&str, &str)]) {
        let body: String = blocks
            .iter()
            .map(|(pid, inner)| format!("<p data-pid=\"{pid}\">{inner}</p>"))
            .collect();
        store.save_note(id, "A page", &body, None).unwrap();
    }

    fn turns_of(store: &Store, note: i64) -> Vec<(String, String)> {
        let session = store.note_source_session(note).unwrap().expect("mapped");
        store.turns(session).unwrap().into_iter().map(|t| (t.role, t.text)).collect()
    }

    fn state(store: &Store, note: i64) -> String {
        store.list_notes(None, false).unwrap().into_iter().find(|n| n.id == note).unwrap().map_state
    }

    /// A model that quotes the one thing it is told to, and says nothing else.
    struct Quoting(&'static str);

    #[async_trait::async_trait]
    impl crate::llm::IdeaExtractor for Quoting {
        async fn extract(
            &self,
            _transcript: &str,
            _tags: &[String],
        ) -> std::result::Result<crate::extract::prompt::Extracted, crate::llm::LlmError> {
            Ok(crate::extract::prompt::Extracted {
                title: String::new(),
                subtags: Vec::new(),
                ideas: vec![crate::llm::types::RawIdea {
                    claim: self.0.into(),
                    title: String::new(),
                    quote: self.0.into(),
                    reasoning: String::new(),
                    tag: "debt".into(),
                }],
                definitions: Vec::new(),
            })
        }
        async fn judge(
            &self,
            _prompt: &str,
            _schema: serde_json::Value,
        ) -> std::result::Result<String, crate::llm::LlmError> {
            unimplemented!("nothing is adjudicated here")
        }
        fn model_id(&self) -> String {
            "quoting".into()
        }
    }

    /// Read what is waiting in a note's session the way a read does: the turns
    /// after `digested_turns`, then the idea saved against the real turn it was
    /// found in and the session marked read to the end.
    async fn read(store: &mut Store, session: i64, quote: &'static str) -> Vec<(String, String)> {
        let all = store.verify_turns(session).unwrap();
        let done = store.digested_turns(session).unwrap() as usize;
        let turns: Vec<_> = all.into_iter().skip(done).collect();
        let seen: Vec<(String, String)> = turns
            .iter()
            .map(|t| {
                let who = if matches!(t.role, Role::User) { "user" } else { "assistant" };
                (who.to_string(), t.text.clone())
            })
            .collect();
        let extraction = crate::extract::run(&Quoting(quote), &turns).await.unwrap();
        assert_eq!(extraction.ideas.len(), 1, "the quote is in a turn the read was given: {quote}");
        for idea in &extraction.ideas {
            store
                .apply_decision(
                    session,
                    idea,
                    &crate::reconcile::Decision::New { related: vec![] },
                    "t",
                    "m",
                )
                .unwrap();
        }
        store.save_rejections(session, &extraction).unwrap();
        seen
    }

    #[tokio::test]
    async fn a_note_is_read_like_a_conversation_and_a_second_read_sees_only_what_was_added() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "Debt is a promise made to the future")]);
        store.map_note(id).unwrap();
        let session = store.note_source_session(id).unwrap().unwrap();

        // The first read is given the paragraph, and its quote is found in it.
        let seen = read(&mut store, session, "Debt is a promise made to the future").await;
        assert_eq!(seen.len(), 1);
        assert!(
            store.pending_extraction().unwrap().is_empty(),
            "read to the end: no longer waiting"
        );
        let idea = store.ideas(None).unwrap().remove(0);
        let view = store.source_view(idea.evidence[0].id).unwrap();
        assert_eq!(view.highlight, "Debt is a promise made to the future");
        assert_eq!(view.session_id, session);

        // A paragraph added later is mapped on the end; only it is read.
        rewrite(
            &mut store,
            id,
            &[
                ("aaaaaa", "Debt is a promise made to the future"),
                ("bbbbbb", "Interest is the price of waiting"),
            ],
        );
        assert_eq!(store.map_note(id).unwrap(), 1);
        assert_eq!(store.pending_extraction().unwrap(), vec![session]);
        let seen = read(&mut store, session, "Interest is the price of waiting").await;
        assert_eq!(
            seen,
            vec![("user".to_string(), "Interest is the price of waiting".to_string())],
            "what was read already is not read again"
        );

        // Both ideas stand on the same session, each quote at its own place, and
        // the first idea's evidence is exactly where it was.
        let ideas = store.ideas(None).unwrap();
        assert_eq!(ideas.len(), 2);
        for i in &ideas {
            let v = store.source_view(i.evidence[0].id).unwrap();
            assert_eq!(v.highlight, i.evidence[0].quote);
        }
        assert_eq!(state(&store, id), "mapped");
    }

    #[test]
    fn mapping_a_note_makes_a_hidden_session_with_one_turn_per_paragraph() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(
            &mut store,
            &[
                ("aaaaaa", "Debt is a promise"),
                ("bbbbbb", "<span class=\"ai\">What kind of promise?</span>"),
                ("cccccc", "One that <span class=\"ai\">can</span> be broken"),
            ],
        );
        assert_eq!(store.map_note(id).unwrap(), 3);

        let turns = turns_of(&store, id);
        assert_eq!(
            turns,
            vec![
                ("user".to_string(), "Debt is a promise".to_string()),
                ("assistant".to_string(), "What kind of promise?".to_string()),
                ("user".to_string(), "One that be broken".to_string()),
            ],
            "the model's paragraph is context, and a mixed one is the person's words alone"
        );

        let session = store.note_source_session(id).unwrap().unwrap();
        let (kind, model, title, locked, state, folder): (String, String, String, i64, String, i64) = store
            .conn
            .query_row(
                "SELECT kind, model, title, title_locked, extract_state, folder_id FROM sessions WHERE id = ?1",
                [session],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .unwrap();
        assert_eq!(
            (kind.as_str(), model.as_str(), title.as_str()),
            ("note", &*format!("note/{id}"), "A page")
        );
        assert_eq!((locked, state.as_str(), folder), (1, "pending", ROOT_FOLDER));
    }

    #[test]
    fn the_transcript_is_rendered_like_any_other_so_offsets_are_valid() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "first thought"), ("bbbbbb", "second thought")]);
        store.map_note(id).unwrap();
        let session = store.note_source_session(id).unwrap().unwrap();
        let text = store.transcript(session).unwrap().unwrap();
        for t in store.turns(session).unwrap() {
            assert_eq!(&text[t.start_byte as usize..t.end_byte as usize], t.text);
        }
        assert_eq!(text, "USER: first thought\n\nUSER: second thought");
    }

    #[test]
    fn mapping_again_with_nothing_changed_appends_nothing() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "one"), ("bbbbbb", "two")]);
        assert_eq!(store.map_note(id).unwrap(), 2);
        let session = store.note_source_session(id).unwrap().unwrap();
        store.set_extract_state(session, "done", None).unwrap();

        assert_eq!(store.map_note(id).unwrap(), 0);
        assert_eq!(turns_of(&store, id).len(), 2);
        let state: String = store
            .conn
            .query_row("SELECT extract_state FROM sessions WHERE id = ?1", [session], |r| r.get(0))
            .unwrap();
        assert_eq!(state, "done", "a read note is not put back in the queue for nothing");
    }

    #[test]
    fn an_edited_paragraph_is_appended_again_and_the_old_turn_stays() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "one"), ("bbbbbb", "two")]);
        store.map_note(id).unwrap();
        let session = store.note_source_session(id).unwrap().unwrap();
        store.set_extract_state(session, "done", None).unwrap();
        store
            .conn
            .execute("UPDATE sessions SET digested_turns = 2 WHERE id = ?1", [session])
            .unwrap();
        let first_turn = store.turns(session).unwrap()[0].id;

        rewrite(&mut store, id, &[("aaaaaa", "one"), ("bbbbbb", "two and more")]);
        assert_eq!(
            state(&store, id),
            "slightly",
            "1 of 4 words: the edited paragraph is no longer mapped"
        );
        assert_eq!(store.map_note(id).unwrap(), 1, "only the changed paragraph");

        assert_eq!(
            turns_of(&store, id),
            vec![
                ("user".to_string(), "one".to_string()),
                ("user".to_string(), "two".to_string()),
                ("user".to_string(), "two and more".to_string()),
            ],
            "the old words stay: nothing is lost"
        );
        assert_eq!(
            store.turns(session).unwrap()[0].id,
            first_turn,
            "the turns already read keep their rows"
        );
        assert_eq!(state(&store, id), "mapped");

        // The read picks up from where the last one stopped: only the new turn.
        assert_eq!(store.digested_turns(session).unwrap(), 2);
        assert_eq!(store.pending_extraction().unwrap(), vec![session]);
        let all = store.verify_turns(session).unwrap();
        assert_eq!(all.len(), 3);
        let after_read: Vec<&str> = all.iter().skip(2).map(|t| t.text.as_str()).collect();
        assert_eq!(after_read, vec!["two and more"]);
    }

    #[test]
    fn a_new_paragraph_is_appended_after_the_rest_and_a_deleted_one_stays_in_the_log() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "one"), ("bbbbbb", "two")]);
        store.map_note(id).unwrap();

        rewrite(&mut store, id, &[("bbbbbb", "two"), ("cccccc", "three")]);
        assert_eq!(
            state(&store, id),
            "partly",
            "'two' is mapped, 'three' is new, 'one' no longer counts"
        );
        assert_eq!(store.map_note(id).unwrap(), 1);
        assert_eq!(state(&store, id), "mapped", "a deleted paragraph does not count");
        let said: Vec<String> = turns_of(&store, id).into_iter().map(|(_, t)| t).collect();
        assert_eq!(
            said,
            vec!["one", "two", "three"],
            "'one' was deleted from the page and is still in the log"
        );
    }

    #[test]
    fn a_paragraph_of_the_models_alone_is_not_worth_a_read_until_there_is_more() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "my words")]);
        store.map_note(id).unwrap();

        rewrite(
            &mut store,
            id,
            &[("aaaaaa", "my words"), ("bbbbbb", "<span class=\"ai\">A reply.</span>")],
        );
        assert_eq!(store.map_note(id).unwrap(), 0, "nothing of the person's to read");
        assert_eq!(turns_of(&store, id).len(), 1);
        assert_eq!(state(&store, id), "mapped", "the model's words never count");

        rewrite(
            &mut store,
            id,
            &[
                ("aaaaaa", "my words"),
                ("bbbbbb", "<span class=\"ai\">A reply.</span>"),
                ("cccccc", "my answer"),
            ],
        );
        assert_eq!(store.map_note(id).unwrap(), 2, "the reply comes along, before what answers it");
        let turns = turns_of(&store, id);
        assert_eq!(turns[1], ("assistant".to_string(), "A reply.".to_string()));
        assert_eq!(turns[2], ("user".to_string(), "my answer".to_string()));
    }

    #[test]
    fn a_note_with_no_ids_gets_them_once_and_keeps_them() {
        let mut store = Store::open_in_memory().unwrap();
        let note = store.create_note(None).unwrap();
        // Written by something that is not the editor: no ids.
        store
            .conn
            .execute("UPDATE notes SET body = '<p>no ids</p><p>yet</p>' WHERE id = ?1", [note.id])
            .unwrap();
        assert_eq!(store.map_note(note.id).unwrap(), 2);
        assert_eq!(
            store.map_note(note.id).unwrap(),
            0,
            "the ids made the first time are the ones used the second"
        );
        assert_eq!(state(&store, note.id), "mapped");
    }

    #[test]
    fn a_note_being_read_is_left_alone() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "one")]);
        store.map_note(id).unwrap();
        let session = store.note_source_session(id).unwrap().unwrap();
        store.set_extract_state(session, "extracting", None).unwrap();
        rewrite(&mut store, id, &[("aaaaaa", "one"), ("bbbbbb", "two")]);
        assert_eq!(store.map_note(id).unwrap(), 0);
        assert_eq!(
            turns_of(&store, id).len(),
            1,
            "turns added mid-read would be marked read without having been"
        );
    }

    #[test]
    fn a_note_cleared_after_it_was_mapped_is_not_purged_as_empty() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "words that were mapped")]);
        store.map_note(id).unwrap();
        store.save_note(id, "", "", None).unwrap();
        assert_eq!(store.purge_empty_notes(None).unwrap(), 0, "ideas stand on its log");
        assert!(store.note_source_session(id).unwrap().is_some());

        // One nothing was ever put in still goes.
        let blank = store.create_note(None).unwrap().id;
        assert_eq!(store.purge_empty_notes(None).unwrap(), 1);
        assert!(store.get_note(blank).is_err());
    }

    #[test]
    fn an_empty_note_makes_no_session() {
        let mut store = Store::open_in_memory().unwrap();
        let note = store.create_note(None).unwrap();
        assert_eq!(store.map_note(note.id).unwrap(), 0);
        assert_eq!(store.note_source_session(note.id).unwrap(), None);
        assert_eq!(state(&store, note.id), "empty");
    }

    #[test]
    fn the_status_of_each_note_is_in_the_list_and_in_a_single_summary() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "one two three")]);
        assert_eq!(state(&store, id), "none");
        store.map_note(id).unwrap();
        assert_eq!(state(&store, id), "mapped");
        let one = store.note_summaries(&[id]).unwrap();
        assert_eq!(one[0].map_state, "mapped");
        let archived = store.list_notes(None, true).unwrap();
        assert!(archived.is_empty());
    }

    #[test]
    fn a_note_session_is_hidden_from_conversation_lists_and_is_the_whole_queue() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "one")]);
        store.map_note(id).unwrap();
        let session = store.note_source_session(id).unwrap().unwrap();

        assert!(store.list_sessions(10, None).unwrap().is_empty(), "not a conversation");
        let listed = store.list_sessions_of(10, None, Kinds::Notes).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!((listed[0].kind.as_str(), listed[0].note_id), ("note", Some(id)));
        assert_eq!(store.list_sessions_of(10, None, Kinds::All).unwrap().len(), 1);
        assert_eq!(store.pending_extraction().unwrap(), vec![session]);
        assert!(store.folder_turns(None).unwrap().is_empty(), "Make and Ask pack conversations");
        assert_eq!(store.folders().unwrap()[0].session_count, 0, "a folder counts conversations");
        assert!(!store.has_transcript("USER: one").unwrap());
        assert_eq!(store.diagnostics().unwrap().sessions_pending, 1);
    }

    #[test]
    fn a_conversation_is_never_queued_to_be_read() {
        let store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute(
                "INSERT INTO sessions (id, started_at, ended_at, transcript, model, extract_state)
                 VALUES (1, 't', 't', 'USER: hi', 'm', 'pending')",
                [],
            )
            .unwrap();
        assert!(store.pending_extraction().unwrap().is_empty());
        assert_eq!(store.diagnostics().unwrap().sessions_pending, 0);
        store.conn.execute("UPDATE sessions SET reread_queued = 1", []).unwrap();
        assert!(store.pending_extraction().unwrap().is_empty());
        assert_eq!(store.queue_reread(None).unwrap(), 0);
        assert!(!store.queue_reread_one(1).unwrap());
    }

    #[test]
    fn a_note_session_cannot_be_renamed_filed_set_aside_or_binned_as_a_conversation() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "one")]);
        store.map_note(id).unwrap();
        let session = store.note_source_session(id).unwrap().unwrap();
        assert!(store.rename_session(session, "x").is_err());
        assert!(store.set_session_archived(session, true).is_err());
        assert!(store.set_session_folder(session, ROOT_FOLDER).is_err());
        assert!(store.set_session_category(session, "x").is_err());
        assert!(store.trash_session(session).is_err());
        assert!(store.note_source_session(id).unwrap().is_some(), "nothing happened");
    }

    #[test]
    fn sync_session_notes_never_makes_a_note_of_a_note_session() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "one")]);
        store.map_note(id).unwrap();
        // It has turns and an end time, as a filed conversation does.
        assert_eq!(store.sync_session_notes(None).unwrap(), 0);
        assert_eq!(store.list_notes(None, false).unwrap().len(), 1);
    }

    #[test]
    fn the_session_follows_the_note_by_name_folder_and_archive_flag() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "one")]);
        store.map_note(id).unwrap();
        let session = store.note_source_session(id).unwrap().unwrap();
        let row = |store: &Store| -> (String, i64, i64) {
            store
                .conn
                .query_row(
                    "SELECT title, folder_id, archived FROM sessions WHERE id = ?1",
                    [session],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .unwrap()
        };
        assert_eq!(row(&store), ("A page".to_string(), ROOT_FOLDER, 0));

        store.rename_note(id, "Renamed", None).unwrap();
        assert_eq!(row(&store).0, "Renamed");
        // The model's name for a note it named itself goes onto the log as well.
        store.rename_note(id, "", None).unwrap();
        assert!(store.set_auto_title(id, "Named by the model", 7, None).unwrap());
        assert_eq!(row(&store).0, "Named by the model");
        store.rename_note(id, "Renamed", None).unwrap();
        store.save_note(id, "Saved as", "<p data-pid=\"aaaaaa\">one</p>", None).unwrap();
        assert_eq!(row(&store).0, "Saved as", "the editor's autosave renames it too");

        let play = store.create_folder("Play").unwrap();
        store.move_note(id, play).unwrap();
        assert_eq!(row(&store).1, play, "a note moved between folders moves its session");
        store.archive_note(id, true).unwrap();
        assert_eq!(row(&store).2, 1);
        assert!(store.pending_extraction().unwrap().is_empty(), "a note set aside is not read");
        store.archive_note(id, false).unwrap();
        assert_eq!(row(&store).2, 0);
    }

    #[test]
    fn a_folder_merge_and_its_undoing_keep_a_note_and_its_session_together() {
        let mut store = Store::open_in_memory().unwrap();
        let from = store.create_folder("From").unwrap();
        let into = store.create_folder("Into").unwrap();
        let id = page(&mut store, &[("aaaaaa", "one")]);
        store.move_note(id, from).unwrap();
        store.map_note(id).unwrap();
        let session = store.note_source_session(id).unwrap().unwrap();
        let folder_of = |store: &Store| -> (i64, i64) {
            let note = store.get_note(id).unwrap().folder_id;
            let log: i64 = store
                .conn
                .query_row("SELECT folder_id FROM sessions WHERE id = ?1", [session], |r| r.get(0))
                .unwrap();
            (note, log)
        };
        store.merge_folders(from, into).unwrap();
        assert_eq!(folder_of(&store), (into, into));
        let merge = store.folder_merges().unwrap()[0].id;
        store.unmerge_folders(merge).unwrap();
        let (note, log) = folder_of(&store);
        assert_eq!(note, log, "whatever happened to the page happened to its log");
    }

    #[test]
    fn deleting_a_note_removes_its_session_and_archives_the_ideas_that_stood_on_it() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "debt is a promise")]);
        store.map_note(id).unwrap();
        let session = store.note_source_session(id).unwrap().unwrap();
        let turn = store.turns(session).unwrap()[0].id;
        // An idea read from it, with its quote.
        store
            .conn
            .execute("INSERT INTO ideas (id, claim, created_at, updated_at) VALUES (1, 'Debt is a promise', 't', 't')", [])
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO evidence (idea_id, session_id, turn_id, quote, start_byte, end_byte, provider, model, created_at)
                 VALUES (1, ?1, ?2, 'debt is a promise', 0, 17, 'p', 'm', 't')",
                params![session, turn],
            )
            .unwrap();

        store.trash_note(id, None).unwrap();

        assert_eq!(store.session_kind(session).unwrap(), None, "the hidden session is gone");
        let (archived,): (i64,) = store
            .conn
            .query_row("SELECT archived FROM ideas WHERE id = 1", [], |r| Ok((r.get(0)?,)))
            .unwrap();
        assert_eq!(archived, 1, "archived, not deleted (invariant 8)");
        let left: i64 =
            store.conn.query_row("SELECT COUNT(*) FROM note_map_paras", [], |r| r.get(0)).unwrap();
        assert_eq!(left, 0);

        // Restored from the bin it is a page like any other, mapped again as new.
        let bin = store.trash_list().unwrap();
        store.trash_restore(bin[0].id, None).unwrap();
        let notes = store.list_notes(None, false).unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].map_state, "none");
        assert_eq!(store.note_source_session(notes[0].id).unwrap(), None);
    }

    #[test]
    fn an_idea_with_a_quote_elsewhere_is_not_archived_when_a_note_goes() {
        let mut store = Store::open_in_memory().unwrap();
        let id = page(&mut store, &[("aaaaaa", "debt is a promise")]);
        store.map_note(id).unwrap();
        let session = store.note_source_session(id).unwrap().unwrap();
        let note_turn = store.turns(session).unwrap()[0].id;
        store
            .conn
            .execute(
                "INSERT INTO sessions (id, started_at, ended_at, transcript, model) VALUES (50, 't', 't', 'USER: debt is a promise', 'm')",
                [],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO turns (id, session_id, ord, role, text, start_byte, end_byte) VALUES (500, 50, 0, 'user', 'debt is a promise', 6, 23)",
                [],
            )
            .unwrap();
        store
            .conn
            .execute("INSERT INTO ideas (id, claim, created_at, updated_at) VALUES (1, 'Debt is a promise', 't', 't')", [])
            .unwrap();
        for (s, t) in [(session, note_turn), (50, 500)] {
            store
                .conn
                .execute(
                    "INSERT INTO evidence (idea_id, session_id, turn_id, quote, start_byte, end_byte, provider, model, created_at)
                     VALUES (1, ?1, ?2, 'debt is a promise', 0, 17, 'p', 'm', 't')",
                    params![s, t],
                )
                .unwrap();
        }
        store.trash_note(id, None).unwrap();
        let archived: i64 = store
            .conn
            .query_row("SELECT archived FROM ideas WHERE id = 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(archived, 0, "a conversation still says it");
    }

    #[test]
    fn deleting_the_conversation_a_note_was_made_from_removes_that_notes_session_too() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute(
                "INSERT INTO sessions (id, started_at, ended_at, transcript, model, title)
                 VALUES (1, '2024-01-01T00:00:00+00:00', '2024-01-01T01:00:00+00:00', 'USER: hi there', 'm', 'Chat')",
                [],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO turns (session_id, ord, role, text, start_byte, end_byte) VALUES (1, 0, 'user', 'hi there', 6, 14)",
                [],
            )
            .unwrap();
        assert_eq!(store.sync_session_notes(None).unwrap(), 1);
        let note = store.list_notes(None, false).unwrap()[0].id;
        assert_eq!(store.map_note(note).unwrap(), 1);
        let log = store.note_source_session(note).unwrap().unwrap();

        store.trash_session(1).unwrap();
        assert_eq!(store.session_kind(log).unwrap(), None);
        assert!(store.list_notes(None, false).unwrap().is_empty());
    }
}
