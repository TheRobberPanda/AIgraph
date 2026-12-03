//! The idea hierarchy in the database: main ideas, the links that hold them
//! over the ideas that sparked them, and the ratings the model gave.
//!
//! A main idea is an `ideas` row with `kind = 'main'`. It has no evidence, so
//! every query elsewhere that reads "no evidence" as "dead" or as "a candidate"
//! has to skip it; the guards are in `store/mod.rs` beside each query and
//! pinned by the tests below. What a main idea may be linked under, and why a
//! link is refused, is decided here and nowhere else.

use std::collections::HashMap;

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Transaction};

use super::{Result, Store, StoreError, ROOT_FOLDER};
use crate::hierarchy::{Candidate, Rateable, TITLE_CHARS};

/// Idea id to the ids on one side of it (parents, or children).
type Family = HashMap<i64, Vec<i64>>;

/// The ideas a request for ideas in a folder may see: not set aside, and either
/// read out of a conversation that is not set aside and filed there, or a main
/// idea filed there. `?1` is the folder, null for every folder.
const IN_SCOPE: &str = "i.archived = 0 AND i.merged_into IS NULL AND (
       (i.kind = 'extracted' AND EXISTS (
          SELECT 1 FROM evidence e JOIN sessions s ON s.id = e.session_id
           WHERE e.idea_id = i.id AND s.archived = 0 AND (?1 IS NULL OR s.folder_id = ?1)))
       OR (i.kind = 'main' AND (?1 IS NULL OR i.folder_id = ?1)))";

/// Whether making `child` a spark of `parent` would close a loop: the parent is
/// the child itself, or already sits somewhere below it.
fn would_loop(conn: &Connection, parent: i64, child: i64) -> Result<bool> {
    if parent == child {
        return Ok(true);
    }
    let found: i64 = conn.query_row(
        "WITH RECURSIVE below(id) AS (
             SELECT child_id FROM idea_links WHERE parent_id = ?1
             UNION
             SELECT l.child_id FROM idea_links l JOIN below b ON l.parent_id = b.id
         )
         SELECT EXISTS (SELECT 1 FROM below WHERE id = ?2)",
        params![child, parent],
        |r| r.get(0),
    )?;
    Ok(found != 0)
}

/// An idea that exists and is not set aside: the only kind that can be a spark.
fn live(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn
        .query_row("SELECT 1 FROM ideas WHERE id = ?1 AND archived = 0", [id], |_| Ok(()))
        .optional()?
        .is_some())
}

fn is_main(conn: &Connection, id: i64) -> Result<bool> {
    Ok(conn
        .query_row("SELECT 1 FROM ideas WHERE id = ?1 AND kind = 'main'", [id], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Draw one link, after the checks. Returns whether a link was added; one that
/// is already there is left as it was.
fn add_link(
    tx: &Transaction<'_>,
    parent: i64,
    child: i64,
    made_by: &str,
    at: &str,
) -> Result<bool> {
    let added = tx.execute(
        "INSERT OR IGNORE INTO idea_links (child_id, parent_id, made_by, created_at)
         VALUES (?1, ?2, ?3, ?4)",
        params![child, parent, made_by, at],
    )?;
    if added > 0 {
        // The main idea has changed under the person's hand, so a rating made
        // before it gained or lost a spark is out of date.
        tx.execute("UPDATE ideas SET updated_at = ?2 WHERE id = ?1", params![parent, at])?;
    }
    Ok(added > 0)
}

fn who(made_by: &str) -> Result<&str> {
    match made_by {
        "person" | "model" => Ok(made_by),
        other => Err(StoreError::Other(format!(
            "made_by must be \"person\" or \"model\", not {other:?}"
        ))),
    }
}

impl Store {
    /// Make a main idea out of the ideas that sparked it, and hold them under
    /// it. `made_by` is `person` when they wrote it and `model` when the model
    /// proposed it and they accepted: the model never makes one on its own.
    ///
    /// The tag is the most common among the children (the first, on a tie), so
    /// the main idea is coloured with what it gathers. A folder that is gone
    /// lands in Root, as it does everywhere else.
    pub fn create_main_idea(
        &mut self,
        title: &str,
        claim: &str,
        child_ids: &[i64],
        folder: i64,
        made_by: &str,
    ) -> Result<i64> {
        let made_by = who(made_by)?;
        let (title, claim) = (title.trim(), claim.trim());
        if title.is_empty() {
            return Err(StoreError::Other("A main idea needs a title.".into()));
        }
        if title.chars().count() > TITLE_CHARS {
            return Err(StoreError::Other(format!("A title is at most {TITLE_CHARS} characters.")));
        }
        if claim.is_empty() {
            return Err(StoreError::Other("A main idea needs a claim.".into()));
        }
        let mut children: Vec<i64> = Vec::new();
        for id in child_ids {
            if !children.contains(id) {
                children.push(*id);
            }
        }
        if children.is_empty() {
            return Err(StoreError::Other("A main idea needs at least one idea under it.".into()));
        }

        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;
        let mut tags: Vec<String> = Vec::new();
        for id in &children {
            let row: Option<(String, i64)> = tx
                .query_row("SELECT tag, archived FROM ideas WHERE id = ?1", [id], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            match row {
                None => {
                    return Err(StoreError::Other(format!("Idea {id} does not exist any more.")))
                }
                Some((_, archived)) if archived != 0 => {
                    return Err(StoreError::Other(format!("Idea {id} is set aside.")))
                }
                Some((tag, _)) => tags.push(tag),
            }
        }
        let tag = commonest(&tags);
        let folder = if tx
            .query_row("SELECT 1 FROM folders WHERE id = ?1", [folder], |_| Ok(()))
            .optional()?
            .is_some()
        {
            folder
        } else {
            ROOT_FOLDER
        };

        tx.execute(
            "INSERT INTO ideas (claim, title, tag, revision, kind, made_by, folder_id,
                                created_at, updated_at)
             VALUES (?1, ?2, ?3, 0, 'main', ?4, ?5, ?6, ?6)",
            params![claim, title, tag, made_by, folder, now],
        )?;
        let id = tx.last_insert_rowid();
        for child in &children {
            add_link(&tx, id, *child, made_by, &now)?;
        }
        tx.commit()?;
        Ok(id)
    }

    /// Hold `child` under the main idea `parent`. A link already there is left
    /// as it is. Refused when the parent is not a main idea, when either end is
    /// gone or set aside, and when it would close a loop.
    pub fn link_ideas(&mut self, parent: i64, child: i64, made_by: &str) -> Result<()> {
        let made_by = who(made_by)?;
        if parent == child {
            return Err(StoreError::Other("An idea cannot be under itself.".into()));
        }
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.transaction()?;
        if !live(&tx, parent)? || !is_main(&tx, parent)? {
            return Err(StoreError::Other("Only a main idea can hold other ideas.".into()));
        }
        if !live(&tx, child)? {
            return Err(StoreError::Other("That idea does not exist any more.".into()));
        }
        if would_loop(&tx, parent, child)? {
            return Err(StoreError::Other(
                "That would put a main idea under one of its own sparks.".into(),
            ));
        }
        add_link(&tx, parent, child, made_by, &now)?;
        tx.commit()?;
        Ok(())
    }

    /// Take `child` out from under `parent`. A link that is not there is not an
    /// error. Neither idea is touched beyond the parent noting that it changed.
    pub fn unlink_ideas(&mut self, parent: i64, child: i64) -> Result<()> {
        let tx = self.conn.transaction()?;
        let removed = tx.execute(
            "DELETE FROM idea_links WHERE parent_id = ?1 AND child_id = ?2",
            params![parent, child],
        )?;
        if removed > 0 {
            tx.execute(
                "UPDATE ideas SET updated_at = ?2 WHERE id = ?1",
                params![parent, Utc::now().to_rfc3339()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Every link between ideas that are both still standing, as
    /// (parents of each idea, children of each idea). Read once for a whole
    /// list rather than per idea.
    pub(super) fn idea_family(&self) -> Result<(Family, Family)> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT l.child_id, l.parent_id
               FROM idea_links l
               JOIN ideas c ON c.id = l.child_id AND c.archived = 0
               JOIN ideas p ON p.id = l.parent_id AND p.archived = 0
              ORDER BY l.rowid",
        )?;
        let mut parents: HashMap<i64, Vec<i64>> = HashMap::new();
        let mut children: HashMap<i64, Vec<i64>> = HashMap::new();
        for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            let (child, parent) = row?;
            parents.entry(child).or_default().push(parent);
            children.entry(parent).or_default().push(child);
        }
        Ok((parents, children))
    }

    /// The ideas a request to group them may send, at most `cap`.
    ///
    /// `among` names them. With none given it is the roots of the folder: the
    /// ideas, extracted or main, that sit under no main idea, so a first
    /// request groups sparks into main ideas and a later one groups main ideas
    /// into higher ones. Those with a higher rating come first, then the
    /// newest; one never rated counts as middling, so it is not held back
    /// behind one that was rated badly.
    pub fn groupable(
        &self,
        folder: Option<i64>,
        among: Option<&[i64]>,
        cap: usize,
    ) -> Result<Vec<Candidate>> {
        let order = "ORDER BY COALESCE(i.quality, 0.5) DESC, i.updated_at DESC, i.id DESC";
        let rows: Vec<(i64, String, String)> = match among {
            Some(ids) => {
                if ids.is_empty() {
                    return Ok(Vec::new());
                }
                let marks = vec!["?"; ids.len()].join(",");
                let mut stmt = self.conn.prepare(&format!(
                    "SELECT i.id, i.title, i.claim FROM ideas i
                      WHERE i.id IN ({marks}) AND i.archived = 0 AND i.merged_into IS NULL
                      {order} LIMIT {cap}"
                ))?;
                let rows = stmt
                    .query_map(rusqlite::params_from_iter(ids.iter()), |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                rows
            }
            None => {
                let mut stmt = self.conn.prepare_cached(&format!(
                    "SELECT i.id, i.title, i.claim FROM ideas i
                      WHERE {IN_SCOPE}
                        AND NOT EXISTS (
                          SELECT 1 FROM idea_links l JOIN ideas p ON p.id = l.parent_id
                           WHERE l.child_id = i.id AND p.archived = 0)
                      {order} LIMIT ?2"
                ))?;
                let rows = stmt
                    .query_map(params![folder, cap as i64], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                rows
            }
        };
        Ok(rows
            .into_iter()
            .map(|(id, title, claim)| {
                let title = if title.trim().is_empty() { claim.clone() } else { title };
                Candidate { id, title, claim }
            })
            .collect())
    }

    /// One idea as the rating prompt wants it, whether or not it was rated
    /// before. `None` when it is gone.
    pub fn idea_to_rate(&self, id: i64) -> Result<Option<Rateable>> {
        let head: Option<(String, String, String, String)> = self
            .conn
            .query_row(
                "SELECT title, claim, kind, updated_at FROM ideas WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((title, claim, kind, updated_at)) = head else { return Ok(None) };
        let sessions: i64 = self.conn.query_row(
            "SELECT COUNT(DISTINCT session_id) FROM evidence WHERE idea_id = ?1",
            [id],
            |r| r.get(0),
        )?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT COALESCE(NULLIF(c.title, ''), c.claim)
               FROM idea_links l JOIN ideas c ON c.id = l.child_id
              WHERE l.parent_id = ?1 AND c.archived = 0
              ORDER BY l.rowid",
        )?;
        let sparks: Vec<String> =
            stmt.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        Ok(Some(Rateable {
            id,
            title: if title.trim().is_empty() { claim.clone() } else { title },
            claim,
            main: kind == "main",
            sessions,
            sparks,
            updated_at,
        }))
    }

    /// The ideas worth rating: standing in `folder`, and either never rated or
    /// changed since they were. Newest change first, at most `limit`.
    pub fn ideas_to_rate(&self, folder: Option<i64>, limit: usize) -> Result<Vec<Rateable>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT i.id FROM ideas i
              WHERE {IN_SCOPE}
                AND (i.quality IS NULL OR i.quality_rated_at IS NULL
                     OR i.updated_at > i.quality_rated_at)
              ORDER BY i.updated_at DESC, i.id DESC
              LIMIT ?2"
        ))?;
        let ids: Vec<i64> = stmt
            .query_map(params![folder, limit as i64], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(idea) = self.idea_to_rate(id)? {
                out.push(idea);
            }
        }
        Ok(out)
    }

    /// Write a rating. `rated_at` is the `updated_at` of the idea as the model
    /// read it, which may be older than the idea's by now if it was edited while
    /// the model thought: it then comes up for rating again. Not an edit, so the
    /// idea does not move in the list.
    pub fn set_idea_quality(
        &mut self,
        id: i64,
        quality: f64,
        why: &str,
        rated_at: &str,
    ) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE ideas SET quality = ?2, quality_why = ?3, quality_rated_at = ?4
              WHERE id = ?1",
            params![id, quality.clamp(0.0, 1.0), why.trim(), rated_at],
        )?;
        if changed == 0 {
            return Err(StoreError::Other("That idea does not exist any more.".into()));
        }
        Ok(())
    }

    /// The links an idea has, as the bin keeps them with it.
    pub(super) fn links_of(&self, id: i64) -> Result<Vec<serde_json::Value>> {
        super::capture_rows(
            &self.conn,
            "SELECT child_id, parent_id, made_by, created_at FROM idea_links
              WHERE child_id = ?1 OR parent_id = ?1 ORDER BY rowid",
            [id],
        )
    }
}

/// Put back the links a binned idea had, wherever both ends still stand and the
/// link would not close a loop with what has been drawn since. `map` carries an
/// id that came back under a new number.
pub(super) fn restore_links(
    tx: &Transaction<'_>,
    rows: &[serde_json::Value],
    map: &HashMap<i64, i64>,
) -> Result<()> {
    for row in rows {
        let (Some(child), Some(parent)) = (row["child_id"].as_i64(), row["parent_id"].as_i64())
        else {
            continue;
        };
        let child = map.get(&child).copied().unwrap_or(child);
        let parent = map.get(&parent).copied().unwrap_or(parent);
        if !live(tx, child)? || !is_main(tx, parent)? || would_loop(tx, parent, child)? {
            continue;
        }
        let made_by = row["made_by"].as_str().unwrap_or("person");
        let at = row["created_at"].as_str().unwrap_or_default();
        // The restore is not a change to the parent: it keeps its own stamp.
        tx.execute(
            "INSERT OR IGNORE INTO idea_links (child_id, parent_id, made_by, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![child, parent, made_by, at],
        )?;
    }
    Ok(())
}

/// Fold the links of `from` into `to`, for a merge: where `from` sat under a
/// main idea `to` now does, and where it held others `to` now holds them. A
/// link `to` already had is kept as it was, and what is left of `from`'s is
/// removed so no link points at a folded idea. Undoing the merge does not put
/// them back; the survivor keeps them.
pub(super) fn move_links(tx: &Transaction<'_>, from: i64, to: i64) -> Result<()> {
    // `OR IGNORE` skips a row that would repeat a link or make an idea its own
    // spark; the delete then clears whatever stayed behind.
    tx.execute(
        "UPDATE OR IGNORE idea_links SET child_id = ?2 WHERE child_id = ?1",
        params![from, to],
    )?;
    tx.execute(
        "UPDATE OR IGNORE idea_links SET parent_id = ?2 WHERE parent_id = ?1",
        params![from, to],
    )?;
    tx.execute("DELETE FROM idea_links WHERE child_id = ?1 OR parent_id = ?1", [from])?;
    Ok(())
}

/// The most common of `tags`, ignoring blanks; the first to reach the count
/// wins a tie. Empty when none is tagged.
fn commonest(tags: &[String]) -> String {
    let mut best: Option<(&str, usize)> = None;
    for tag in tags.iter().map(|t| t.as_str()).filter(|t| !t.trim().is_empty()) {
        let n = tags.iter().filter(|t| t.as_str() == tag).count();
        if best.map_or(true, |(_, b)| n > b) {
            best = Some((tag, n));
        }
    }
    best.map(|(t, _)| t.to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests;
