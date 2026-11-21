//! Tests for the idea hierarchy: making and linking main ideas, and every query
//! elsewhere in the store that must treat one differently from an idea read out
//! of a conversation.

use super::*;
use crate::store::{Graph, GraphNode, StoredIdea};

const T0: &str = "2026-01-01T00:00:00+00:00";

/// A conversation in `folder`, with one turn to hang quotes on.
fn session(store: &Store, folder: i64) -> i64 {
    store
        .conn
        .execute(
            "INSERT INTO sessions (started_at, transcript, model, folder_id)
             VALUES ('t', 'hi there', 'm', ?1)",
            [folder],
        )
        .unwrap();
    let s = store.conn.last_insert_rowid();
    store
        .conn
        .execute(
            "INSERT INTO turns (session_id, ord, role, text, start_byte, end_byte)
             VALUES (?1, 0, 'user', 'hi there', 0, 8)",
            [s],
        )
        .unwrap();
    s
}

/// An idea read out of `session`, named `name`, with a quote behind it.
fn say(store: &Store, session: i64, name: &str, tag: &str) -> i64 {
    store
        .conn
        .execute(
            "INSERT INTO ideas (claim, title, tag, revision, created_at, updated_at)
             VALUES (?1, ?2, ?3, 0, ?4, ?4)",
            params![format!("{name} claim."), name, tag, T0],
        )
        .unwrap();
    let id = store.conn.last_insert_rowid();
    support(store, id, session);
    id
}

/// One more quote for `idea`, from `session`.
fn support(store: &Store, idea: i64, session: i64) {
    store
        .conn
        .execute(
            "INSERT INTO evidence (idea_id, session_id, turn_id, quote, start_byte, end_byte,
                                   provider, model, created_at)
             SELECT ?1, ?2, id, 'hi', 0, 2, 'p', 'm', ?3 FROM turns WHERE session_id = ?2",
            params![idea, session, T0],
        )
        .unwrap();
}

fn main_of(store: &mut Store, name: &str, kids: &[i64]) -> i64 {
    store.create_main_idea(name, &format!("{name} claim."), kids, ROOT_FOLDER, "person").unwrap()
}

fn listed(store: &Store, folder: Option<i64>) -> Vec<StoredIdea> {
    store.ideas(folder).unwrap()
}

fn idea(store: &Store, id: i64) -> StoredIdea {
    listed(store, None).into_iter().find(|i| i.id == id).expect("listed")
}

fn sorted(mut v: Vec<i64>) -> Vec<i64> {
    v.sort_unstable();
    v
}

fn set_updated(store: &Store, id: i64, stamp: &str) {
    store
        .conn
        .execute("UPDATE ideas SET updated_at = ?2 WHERE id = ?1", params![id, stamp])
        .unwrap();
}

fn archive(store: &Store, id: i64) {
    store.conn.execute("UPDATE ideas SET archived = 1 WHERE id = ?1", [id]).unwrap();
}

fn count(store: &Store, sql: &str, id: i64) -> i64 {
    store.conn.query_row(sql, [id], |r| r.get(0)).unwrap()
}

fn err(r: Result<impl std::fmt::Debug>) -> String {
    r.unwrap_err().to_string()
}

// ---------------------------------------------------------------- making one

#[test]
fn a_main_idea_is_a_row_of_its_own_kind_held_over_its_children() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b) = (say(&store, s, "kings", "power"), say(&store, s, "bread", "money"));
    let m = store
        .create_main_idea(
            "  Power is a story ",
            " Everything holds by belief. ",
            &[a, b],
            ROOT_FOLDER,
            "person",
        )
        .unwrap();

    let got = idea(&store, m);
    assert_eq!(got.kind, "main");
    assert_eq!(got.made_by, "person");
    assert_eq!(got.title, "Power is a story", "trimmed");
    assert_eq!(got.claim, "Everything holds by belief.");
    assert!(got.evidence.is_empty(), "a main idea owns no quote");
    assert_eq!(sorted(got.children), vec![a, b]);
    assert_eq!(idea(&store, a).kind, "extracted");
    assert_eq!(idea(&store, a).made_by, "model");
    assert_eq!(idea(&store, a).parents, vec![m]);
}

#[test]
fn a_main_idea_the_model_proposed_is_marked_so_and_so_are_its_links() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "kings", "");
    let m = store.create_main_idea("T", "C.", &[a], ROOT_FOLDER, "model").unwrap();
    assert_eq!(idea(&store, m).made_by, "model");
    let by: String = store
        .conn
        .query_row("SELECT made_by FROM idea_links WHERE parent_id = ?1", [m], |r| r.get(0))
        .unwrap();
    assert_eq!(by, "model");
}

#[test]
fn only_the_person_or_the_model_can_have_made_one() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "kings", "");
    for who in ["", "user", "Person", "ai"] {
        let said = err(store.create_main_idea("T", "C.", &[a], ROOT_FOLDER, who));
        assert!(said.contains("made_by"), "{who:?}: {said}");
    }
    assert!(store.link_ideas(a, a, "robot").is_err());
    assert_eq!(listed(&store, None).len(), 1, "nothing was made");
}

#[test]
fn a_main_idea_needs_a_title_a_claim_and_something_under_it() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "kings", "");
    let make = |store: &mut Store, t: &str, c: &str, kids: &[i64]| {
        err(store.create_main_idea(t, c, kids, ROOT_FOLDER, "person"))
    };
    assert!(make(&mut store, "  ", "C.", &[a]).contains("title"));
    assert!(make(&mut store, &"w".repeat(121), "C.", &[a]).contains("120"));
    assert!(make(&mut store, "T", "  \n", &[a]).contains("claim"));
    assert!(make(&mut store, "T", "C.", &[]).contains("at least one"));
    // 120 is allowed, and counted in characters, not bytes.
    let long = "\u{015b}".repeat(120);
    assert!(store.create_main_idea(&long, "C.", &[a], ROOT_FOLDER, "person").is_ok());
    assert_eq!(listed(&store, None).len(), 2, "the idea, and the one main idea that was fine");
}

#[test]
fn a_child_that_is_gone_or_set_aside_stops_it_and_leaves_nothing_behind() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b) = (say(&store, s, "kings", ""), say(&store, s, "bread", ""));
    archive(&store, b);
    let aside = err(store.create_main_idea("T", "C.", &[a, b], ROOT_FOLDER, "person"));
    assert!(aside.contains("set aside"), "{aside}");
    let gone = err(store.create_main_idea("T", "C.", &[a, 9999], ROOT_FOLDER, "person"));
    assert!(gone.contains("9999"), "{gone}");
    let mains: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM ideas WHERE kind = 'main'", [], |r| r.get(0))
        .unwrap();
    let links: i64 =
        store.conn.query_row("SELECT COUNT(*) FROM idea_links", [], |r| r.get(0)).unwrap();
    assert_eq!((mains, links), (0, 0), "all or nothing");
}

#[test]
fn the_tag_is_the_most_common_among_the_children_and_the_first_on_a_tie() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b, c) =
        (say(&store, s, "a", "power"), say(&store, s, "b", "money"), say(&store, s, "c", "money"));
    let tag = |store: &mut Store, kids: &[i64]| {
        let m = main_of(store, "m", kids);
        idea(store, m).tag
    };
    assert_eq!(tag(&mut store, &[a, b, c]), "money");
    assert_eq!(tag(&mut store, &[a, b]), "power", "a tie: the first child's");
    assert_eq!(tag(&mut store, &[b, a]), "money");
    let blank = say(&store, s, "d", "");
    assert_eq!(tag(&mut store, &[blank, c]), "money", "no tag is not a tag");
    assert_eq!(tag(&mut store, &[blank]), "");
}

#[test]
fn a_child_named_twice_is_held_once_and_a_gone_folder_lands_in_root() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "kings", "");
    let m = store.create_main_idea("T", "C.", &[a, a], 4242, "person").unwrap();
    assert_eq!(idea(&store, m).children, vec![a]);
    assert_eq!(count(&store, "SELECT folder_id FROM ideas WHERE id = ?1", m), ROOT_FOLDER);
}

// ------------------------------------------------------------------- linking

#[test]
fn a_main_idea_may_spark_a_higher_one_and_an_idea_may_sit_under_several() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b, c) = (say(&store, s, "a", ""), say(&store, s, "b", ""), say(&store, s, "c", ""));
    let low = main_of(&mut store, "low", &[a, b]);
    let side = main_of(&mut store, "side", &[b, c]);
    let top = main_of(&mut store, "top", &[low, side]);

    assert_eq!(sorted(idea(&store, b).parents), sorted(vec![low, side]), "a graph, not a tree");
    assert_eq!(sorted(idea(&store, top).children), sorted(vec![low, side]));
    assert_eq!(idea(&store, low).parents, vec![top]);
    assert!(idea(&store, top).parents.is_empty());
}

#[test]
fn a_loop_is_refused_directly_and_through_one_two_or_more_levels() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    let low = main_of(&mut store, "low", &[a]);
    let mid = main_of(&mut store, "mid", &[low]);
    let top = main_of(&mut store, "top", &[mid]);

    assert!(err(store.link_ideas(top, top, "person")).contains("itself"));
    assert!(err(store.link_ideas(low, mid, "person")).contains("own sparks"), "one level");
    assert!(err(store.link_ideas(low, top, "person")).contains("own sparks"), "two levels");
    assert!(store.link_ideas(mid, top, "person").is_err());

    // A longer way round, drawn after the fact.
    let other = main_of(&mut store, "other", &[a]);
    store.link_ideas(other, top, "person").unwrap();
    assert!(store.link_ideas(low, other, "person").is_err(), "other > top > mid > low");

    // Nothing was drawn by a refusal, and a shortcut over a level is not a loop.
    assert_eq!(idea(&store, top).parents, vec![other]);
    assert_eq!(idea(&store, low).children, vec![a]);
    store.link_ideas(top, low, "person").unwrap();
    assert_eq!(sorted(idea(&store, top).children), sorted(vec![mid, low]));
}

#[test]
fn only_a_main_idea_can_hold_and_only_a_standing_idea_can_be_held() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b) = (say(&store, s, "a", ""), say(&store, s, "b", ""));
    let m = main_of(&mut store, "m", &[a]);
    assert!(err(store.link_ideas(a, b, "person")).contains("main idea"));
    assert!(err(store.link_ideas(9999, b, "person")).contains("main idea"));
    assert!(err(store.link_ideas(m, 9999, "person")).contains("does not exist"));
    archive(&store, b);
    assert!(store.link_ideas(m, b, "person").is_err());
}

#[test]
fn linking_twice_and_unlinking_what_is_not_there_are_no_ops() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b) = (say(&store, s, "a", ""), say(&store, s, "b", ""));
    let m = main_of(&mut store, "m", &[a]);
    store.link_ideas(m, b, "person").unwrap();
    store.link_ideas(m, b, "person").unwrap();
    assert_eq!(sorted(idea(&store, m).children), sorted(vec![a, b]));
    store.unlink_ideas(m, b).unwrap();
    store.unlink_ideas(m, b).unwrap();
    store.unlink_ideas(a, b).unwrap();
    store.unlink_ideas(9999, 8888).unwrap();
    assert_eq!(idea(&store, m).children, vec![a]);
    assert!(idea(&store, b).parents.is_empty());
    assert_eq!(listed(&store, None).len(), 3, "unlinking deletes no idea");
}

#[test]
fn a_change_to_what_a_main_idea_holds_puts_it_up_for_rating_again() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b) = (say(&store, s, "a", ""), say(&store, s, "b", ""));
    let m = main_of(&mut store, "m", &[a]);
    let due = |store: &Store| store.ideas_to_rate(None, 100).unwrap().iter().any(|i| i.id == m);

    set_updated(&store, m, T0);
    store.set_idea_quality(m, 0.8, "Sound.", T0).unwrap();
    assert!(!due(&store));

    store.link_ideas(m, b, "person").unwrap();
    assert!(due(&store), "gained a spark");

    set_updated(&store, m, T0);
    store.set_idea_quality(m, 0.8, "Sound.", T0).unwrap();
    store.link_ideas(m, b, "person").unwrap();
    assert!(!due(&store), "a link that was already there changes nothing");

    store.unlink_ideas(m, b).unwrap();
    assert!(due(&store), "lost one");
}

// ------------------------------------------------------------------- listing

#[test]
fn a_main_idea_is_listed_where_it_is_filed_and_an_archived_child_is_not_one_of_its_children() {
    let mut store = Store::open_in_memory().unwrap();
    let work = store.create_folder("work").unwrap();
    let (s_root, s_work) = (session(&store, ROOT_FOLDER), session(&store, work));
    let (a, b) = (say(&store, s_root, "a", ""), say(&store, s_work, "b", ""));
    let m = store.create_main_idea("T", "C.", &[a, b], work, "person").unwrap();

    let in_work: Vec<i64> = listed(&store, Some(work)).iter().map(|i| i.id).collect();
    assert!(in_work.contains(&m) && in_work.contains(&b) && !in_work.contains(&a));
    let in_root: Vec<i64> = listed(&store, Some(ROOT_FOLDER)).iter().map(|i| i.id).collect();
    assert!(!in_root.contains(&m), "filed in work, not in Root");
    assert_eq!(listed(&store, None).len(), 3);

    archive(&store, b);
    assert_eq!(idea(&store, m).children, vec![a], "archived children are omitted");
    assert!(!listed(&store, None).iter().any(|i| i.id == b));
}

// --------------------------------------------------------------- the hazards

#[test]
fn a_re_read_never_archives_a_main_idea_but_still_archives_an_idea_with_nothing_left() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    let m = main_of(&mut store, "m", &[a]);

    store.clear_extraction(s).unwrap();

    let archived = count(&store, "SELECT archived FROM ideas WHERE id = ?1", a);
    assert_eq!(archived, 1, "the read idea lost its quote and is set aside, as before");
    assert_eq!(count(&store, "SELECT archived FROM ideas WHERE id = ?1", m), 0);
    assert_eq!(idea(&store, m).kind, "main", "no evidence is what a main idea has");
    assert!(idea(&store, m).children.is_empty(), "its spark is set aside, so not listed");
    assert!(store.archived_ideas().unwrap().iter().all(|i| i.id != m));
    assert!(store.archived_ideas().unwrap().iter().any(|i| i.id == a));

    // The spark is still held: it comes back under it when read again.
    assert_eq!(count(&store, "SELECT COUNT(*) FROM idea_links WHERE parent_id = ?1", m), 1);
}

#[test]
fn a_main_idea_is_never_shortlisted_judged_swept_embedded_or_matched_for_a_repeat() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "power");
    let m = main_of(&mut store, "m", &[a]);
    // Even with a vector, which nothing writes for one, it stays out.
    store.set_embedding(m, &[0.1, 0.2]).unwrap();
    store.set_embedding(a, &[0.3, 0.4]).unwrap();

    let pool = |folder| store.engine_pool(folder).unwrap().iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(pool(None), vec![a]);
    assert_eq!(pool(Some(ROOT_FOLDER)), vec![a]);
    let vectors: Vec<i64> = store.ideas_with_embeddings().unwrap().iter().map(|p| p.0).collect();
    assert_eq!(vectors, vec![a]);

    // With no vector at all it is still not asked for one.
    store.conn.execute("DELETE FROM embeddings", []).unwrap();
    let missing: Vec<i64> = store.ideas_needing_embedding().unwrap().iter().map(|p| p.0).collect();
    assert_eq!(missing, vec![a]);

    // The sweep, and the engine-version bump that re-checks everything.
    assert_eq!(store.ideas_for_sweep(i64::MAX, "0000", 100, None, false).unwrap(), vec![a]);
    assert_eq!(store.ideas_for_sweep(0, "0000", 100, None, true).unwrap(), vec![a]);

    // A repeat is found among read ideas, never by a main idea's words.
    assert_eq!(store.same_idea("m claim.", "").unwrap(), None);
    assert_eq!(store.same_idea("", "m").unwrap(), None);
    assert_eq!(store.same_idea("a claim.", "").unwrap(), Some(a));
}

#[test]
fn a_main_idea_is_never_merged_and_nothing_is_changed_by_the_attempt() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b) = (say(&store, s, "a", ""), say(&store, s, "b", ""));
    let m = main_of(&mut store, "m", &[a]);
    assert!(err(store.merge_ideas(a, m, None, "duplicate", 0.9, "[]")).contains("never merged"));
    assert!(store.merge_ideas(m, b, None, "duplicate", 0.9, "[]").is_err());
    assert_eq!(idea(&store, m).children, vec![a]);
    assert!(listed(&store, None).iter().any(|i| i.id == b), "b was not folded in");
}

#[test]
fn a_merge_moves_the_links_of_the_folded_idea_to_the_survivor() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (kept, gone, third) =
        (say(&store, s, "kept", ""), say(&store, s, "gone", ""), say(&store, s, "third", ""));
    let only_gone = main_of(&mut store, "only gone", &[gone, third]);
    let both = main_of(&mut store, "both", &[gone, kept]);
    let only_kept = main_of(&mut store, "only kept", &[kept]);

    store.merge_ideas(kept, gone, None, "duplicate", 0.9, "[]").unwrap();

    let parents = sorted(idea(&store, kept).parents);
    assert_eq!(parents, sorted(vec![only_gone, both, only_kept]));
    assert_eq!(sorted(idea(&store, only_gone).children), sorted(vec![kept, third]));
    assert_eq!(idea(&store, both).children, vec![kept], "already held: not twice");
    let sql = "SELECT COUNT(*) FROM idea_links WHERE child_id = ?1 OR parent_id = ?1";
    assert_eq!(count(&store, sql, gone), 0, "no link points at a folded idea");

    // Undoing the merge brings the idea back; the links stay with the survivor.
    let merge = store.list_merges(10).unwrap()[0].id;
    let back = store.undo_merge(merge).unwrap();
    assert_eq!(back, gone);
    assert!(idea(&store, back).parents.is_empty());
    assert_eq!(idea(&store, kept).parents.len(), 3);
}

#[test]
fn a_merge_moves_links_it_held_as_a_parent_too() {
    // Not a state the app makes (only a main idea holds), but the rows mean
    // something if they ever exist, and a link must never name a folded idea.
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (kept, gone, kid) =
        (say(&store, s, "kept", ""), say(&store, s, "gone", ""), say(&store, s, "kid", ""));
    let link = "INSERT INTO idea_links (child_id, parent_id, made_by, created_at)
                VALUES (?1, ?2, 'person', 't')";
    store.conn.execute(link, [kid, gone]).unwrap();
    // The survivor under the folded idea would become its own parent.
    store.conn.execute(link, [kept, gone]).unwrap();

    store.merge_ideas(kept, gone, None, "duplicate", 0.9, "[]").unwrap();

    let rows: Vec<(i64, i64)> = store
        .conn
        .prepare("SELECT child_id, parent_id FROM idea_links ORDER BY child_id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(rows, vec![(kid, kept)], "moved; and the one that would be its own parent is gone");
}

#[test]
fn the_chat_never_recalls_a_main_idea_and_the_tag_vocabulary_counts_read_ideas_only() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b, c) =
        (say(&store, s, "a", "power"), say(&store, s, "b", "money"), say(&store, s, "c", "money"));
    // Two main ideas wearing "power" would make it the most used tag if they counted.
    main_of(&mut store, "m1", &[a]);
    main_of(&mut store, "m2", &[a]);

    for folder in [None, Some(ROOT_FOLDER)] {
        let recalled: Vec<i64> =
            store.recall_ideas(folder, 100).unwrap().iter().map(|r| r.0).collect();
        assert_eq!(sorted(recalled), sorted(vec![a, b, c]), "{folder:?}");
    }
    assert_eq!(store.tags_in(None).unwrap(), vec!["money".to_string(), "power".to_string()]);
}

#[test]
fn make_book_and_ask_inputs_stay_with_what_was_said() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "power");
    let m = main_of(&mut store, "m", &[a]);

    let picks = store.selectable(None).unwrap();
    let offered: Vec<i64> = picks.iter().flat_map(|c| c.ideas.iter().map(|i| i.idea_id)).collect();
    assert_eq!(offered, vec![a], "Make offers ideas under the conversation they came from");
    assert!(store.book_rows(None).unwrap().iter().all(|r| r.idea_id != m), "a book is quotes");
    assert_eq!(store.list_sessions(10, None).unwrap()[0].idea_count, 1);
    let threads = store.idea_threads(None).unwrap();
    assert!(threads.iter().all(|t| t.ideas.iter().all(|i| i.id != m)));
}

#[test]
fn the_counts_and_the_bin_treat_a_main_idea_as_an_idea() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    let m = main_of(&mut store, "m", &[a]);

    assert_eq!(store.diagnostics().unwrap().ideas, 1, "the drop rate is about read ideas");
    assert!(store.archived_ideas().unwrap().is_empty(), "no evidence is not 'archived' for it");

    store.trash_idea(m).unwrap();
    let bin = store.trash_list().unwrap();
    assert_eq!(bin.len(), 1);
    let got = (bin[0].kind.as_str(), bin[0].label.as_str(), bin[0].detail.as_str());
    assert_eq!(got, ("idea", "m", "main idea"));
    // Nothing that joins evidence trips over the binned or the standing one.
    store.diagnostics().unwrap();
    store.graph(None).unwrap();
    store.idea_view(a).unwrap();
}

#[test]
fn an_idea_view_of_a_main_idea_is_empty_but_sound() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    let m = main_of(&mut store, "m", &[a]);
    let view = store.idea_view(m).unwrap();
    assert!(view.evidence.is_empty());
    assert_eq!(view.claim, "m claim.");
}

#[test]
fn a_main_idea_can_be_reworded_freely_and_renamed() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    let m = main_of(&mut store, "m", &[a]);
    store.set_claim(m, "A better way to say it.").unwrap();
    store.rename_idea(m, "New name").unwrap();
    let got = idea(&store, m);
    assert_eq!((got.claim.as_str(), got.title.as_str()), ("A better way to say it.", "New name"));
    assert_eq!(got.kind, "main");
}

// -------------------------------------------------------------------- the map

fn node(g: &Graph, id: i64) -> Option<&GraphNode> {
    g.nodes.iter().find(|n| n.id == format!("i{id}"))
}

fn holds(g: &Graph) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = g
        .edges
        .iter()
        .filter(|e| e.kind == "holds")
        .map(|e| (e.source.clone(), e.target.clone()))
        .collect();
    v.sort();
    v
}

fn edges_of(g: &Graph, kind: &str) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = g
        .edges
        .iter()
        .filter(|e| e.kind == kind)
        .map(|e| (e.source.clone(), e.target.clone()))
        .collect();
    v.sort();
    v
}

#[test]
fn the_map_draws_a_main_idea_weighted_by_its_sparks_with_a_line_from_each_spark() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b) = (say(&store, s, "a", "power"), say(&store, s, "b", "power"));
    let m =
        store.create_main_idea("Power is a story", "C.", &[a, b], ROOT_FOLDER, "person").unwrap();
    let top = main_of(&mut store, "top", &[m]);
    store.set_idea_quality(m, 0.9, "Strong.", T0).unwrap();
    store.set_idea_quality(a, 0.4, "Thin.", T0).unwrap();

    let g = store.graph(None).unwrap();
    let n = node(&g, m).expect("on the map");
    assert_eq!(n.kind, "main");
    assert_eq!(n.label, "Power is a story");
    assert_eq!((n.weight, n.shared, n.tag.as_str(), n.idea_id), (3, false, "power", Some(m)));
    assert_eq!(n.quality, Some(0.9));
    assert_eq!(node(&g, top).unwrap().weight, 2);
    assert_eq!(node(&g, a).unwrap().quality, Some(0.4), "every idea node carries its rating");
    assert_eq!(node(&g, b).unwrap().quality, None);
    assert!(g.nodes.iter().filter(|n| n.kind == "conversation").all(|n| n.quality.is_none()));

    let mut want = vec![
        (format!("i{a}"), format!("i{m}")),
        (format!("i{b}"), format!("i{m}")),
        (format!("i{m}"), format!("i{top}")),
    ];
    want.sort();
    assert_eq!(holds(&g), want);
    let edge = g.edges.iter().find(|e| e.kind == "holds").unwrap();
    assert_eq!((edge.weight, edge.id), (1.0, None));
}

#[test]
fn a_folders_map_has_its_main_ideas_and_a_line_only_where_both_ends_are_on_it() {
    let mut store = Store::open_in_memory().unwrap();
    let work = store.create_folder("work").unwrap();
    let (s_root, s_work) = (session(&store, ROOT_FOLDER), session(&store, work));
    let (a, b) = (say(&store, s_root, "a", ""), say(&store, s_work, "b", ""));
    let m = store.create_main_idea("T", "C.", &[a, b], work, "person").unwrap();

    assert_eq!(holds(&store.graph(None).unwrap()).len(), 2);

    let on_work = store.graph(Some(work)).unwrap();
    assert!(node(&on_work, m).is_some() && node(&on_work, b).is_some());
    assert!(node(&on_work, a).is_none());
    assert_eq!(holds(&on_work), vec![(format!("i{b}"), format!("i{m}"))], "a is on another map");

    let on_root = store.graph(Some(ROOT_FOLDER)).unwrap();
    assert!(node(&on_root, m).is_none(), "filed in work");
    assert!(holds(&on_root).is_empty(), "no line to a node that is not there");
}

#[test]
fn a_main_idea_does_not_cut_the_tag_chain_and_the_other_edges_are_unchanged() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let ids: Vec<i64> = ["a", "b", "c"].iter().map(|n| say(&store, s, n, "power")).collect();
    let before = store.graph(None).unwrap();
    assert_eq!(edges_of(&before, "tag").len(), 2);

    // Wears the same tag as the ideas it holds, and has the highest id.
    let m = main_of(&mut store, "m", &ids);
    let after = store.graph(None).unwrap();
    assert_eq!(edges_of(&after, "tag"), edges_of(&before, "tag"), "the chain joins read ideas");
    for kind in ["from", "related", "contradicts", "walkback", "bridges"] {
        assert_eq!(edges_of(&after, kind), edges_of(&before, kind), "{kind}");
    }
    assert_eq!(after.nodes.len(), before.nodes.len() + 1);
    assert!(node(&after, m).is_some());
}

#[test]
fn a_main_idea_that_says_what_a_read_idea_says_is_not_drawn_as_the_same_node() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "Kings", "");
    // The same name as the read idea's, which the map's repeat check would fold.
    let m = store.create_main_idea("Kings", "Whatever.", &[a], ROOT_FOLDER, "person").unwrap();
    let g = store.graph(None).unwrap();
    assert!(node(&g, a).is_some() && node(&g, m).is_some());
    assert_eq!(holds(&g).len(), 1);
}

#[test]
fn a_set_aside_main_idea_leaves_the_map_with_its_lines() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    let m = main_of(&mut store, "m", &[a]);
    archive(&store, m);
    let g = store.graph(None).unwrap();
    assert!(node(&g, m).is_none());
    assert!(holds(&g).is_empty());
}

// ------------------------------------------------------------------- folders

#[test]
fn a_main_idea_follows_its_folder_when_it_is_merged_or_deleted() {
    let mut store = Store::open_in_memory().unwrap();
    let (one, two, three) = (
        store.create_folder("one").unwrap(),
        store.create_folder("two").unwrap(),
        store.create_folder("three").unwrap(),
    );
    let s = session(&store, one);
    let a = say(&store, s, "a", "");
    let m = store.create_main_idea("T", "C.", &[a], one, "person").unwrap();
    let folder_of = |store: &Store| count(store, "SELECT folder_id FROM ideas WHERE id = ?1", m);

    store.merge_folders(one, two).unwrap();
    assert_eq!(folder_of(&store), two);
    assert!(listed(&store, Some(two)).iter().any(|i| i.id == m));

    store.delete_folder(two).unwrap();
    assert_eq!(folder_of(&store), ROOT_FOLDER);
    assert!(listed(&store, Some(ROOT_FOLDER)).iter().any(|i| i.id == m));
    assert!(!listed(&store, Some(three)).iter().any(|i| i.id == m));
}

// ------------------------------------------------------------------- the bin

#[test]
fn a_binned_main_idea_comes_back_with_its_links() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b) = (say(&store, s, "a", "power"), say(&store, s, "b", "power"));
    let m = store.create_main_idea("T", "C.", &[a, b], ROOT_FOLDER, "model").unwrap();
    let top = main_of(&mut store, "top", &[m]);
    store.set_idea_quality(m, 0.7, "Good.", T0).unwrap();

    store.trash_idea(m).unwrap();
    assert!(!listed(&store, None).iter().any(|i| i.id == m));
    assert!(idea(&store, a).parents.is_empty(), "the sparks are free again");
    assert!(idea(&store, top).children.is_empty());

    let bin = store.trash_list().unwrap()[0].id;
    store.trash_restore(bin, None).unwrap();

    let got = idea(&store, m);
    assert_eq!(
        (got.kind.as_str(), got.made_by.as_str(), got.quality),
        ("main", "model", Some(0.7))
    );
    assert_eq!(sorted(got.children), sorted(vec![a, b]));
    assert_eq!(got.parents, vec![top]);
    assert_eq!(idea(&store, top).children, vec![m]);
    assert!(store.trash_list().unwrap().is_empty());
}

#[test]
fn only_the_links_whose_other_end_is_still_there_come_back() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b) = (say(&store, s, "a", ""), say(&store, s, "b", ""));
    let m = main_of(&mut store, "m", &[a, b]);
    store.trash_idea(m).unwrap();
    store.trash_idea(b).unwrap();
    let bin: Vec<i64> =
        store.trash_list().unwrap().iter().filter(|t| t.label == "m").map(|t| t.id).collect();
    store.trash_restore(bin[0], None).unwrap();
    assert_eq!(idea(&store, m).children, vec![a], "b is in the bin and so is not held");
}

#[test]
fn a_spark_that_was_binned_goes_back_under_its_main_idea() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    let m = main_of(&mut store, "m", &[a]);
    store.trash_idea(a).unwrap();
    assert!(idea(&store, m).children.is_empty());
    let bin = store.trash_list().unwrap()[0].id;
    store.trash_restore(bin, None).unwrap();
    assert_eq!(idea(&store, m).children, vec![a]);
    assert_eq!(idea(&store, a).parents, vec![m]);
}

#[test]
fn restoring_under_a_new_id_carries_the_links_with_it() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    let m = main_of(&mut store, "m", &[a]);
    store.trash_idea(m).unwrap();
    // Takes the id the binned idea had.
    let squatter = say(&store, s, "squatter", "");
    assert_eq!(squatter, m);

    let bin = store.trash_list().unwrap()[0].id;
    store.trash_restore(bin, None).unwrap();
    let restored = listed(&store, None).into_iter().find(|i| i.kind == "main").expect("back");
    assert_ne!(restored.id, squatter);
    assert_eq!(restored.children, vec![a]);
    assert!(idea(&store, squatter).parents.is_empty(), "the links went to the idea that came back");
}

#[test]
fn a_restore_does_not_close_a_loop_drawn_while_it_was_in_the_bin() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    let x = main_of(&mut store, "x", &[a]);
    let m1 = main_of(&mut store, "m1", &[x]);
    let m2 = main_of(&mut store, "m2", &[m1]);

    store.trash_idea(m1).unwrap();
    // With m1 gone, x may hold m2.
    store.link_ideas(x, m2, "person").unwrap();
    let bin = store.trash_list().unwrap()[0].id;
    store.trash_restore(bin, None).unwrap();

    // m2 over m1 over x over m2 cannot stand: one of the two old links is not redrawn.
    let held = |p: i64, c: i64| idea(&store, p).children.contains(&c);
    assert!(held(x, m2), "what was drawn since stands");
    assert!(held(m1, x) ^ held(m2, m1), "exactly one of the two that would close it");
}

#[test]
fn a_main_idea_whose_folder_is_gone_comes_back_in_root() {
    let mut store = Store::open_in_memory().unwrap();
    let work = store.create_folder("work").unwrap();
    let s = session(&store, work);
    let a = say(&store, s, "a", "");
    let m = store.create_main_idea("T", "C.", &[a], work, "person").unwrap();
    store.trash_idea(m).unwrap();
    store.delete_folder(work).unwrap();
    let bin = store.trash_list().unwrap()[0].id;
    store.trash_restore(bin, None).unwrap();
    assert!(listed(&store, Some(ROOT_FOLDER)).iter().any(|i| i.id == m));
}

#[test]
fn a_bin_entry_from_before_the_hierarchy_still_restores_as_a_read_idea() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    store.trash_idea(a).unwrap();
    // The payload as the last release wrote it: no links, none of the new columns.
    let (bin, payload): (i64, String) = store
        .conn
        .query_row("SELECT id, payload FROM trash", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap();
    let mut data: serde_json::Value = serde_json::from_str(&payload).unwrap();
    data.as_object_mut().unwrap().remove("idea_links");
    for key in ["kind", "made_by", "folder_id", "quality", "quality_why", "quality_rated_at"] {
        data["idea"].as_object_mut().unwrap().remove(key);
    }
    store
        .conn
        .execute("UPDATE trash SET payload = ?2 WHERE id = ?1", params![bin, data.to_string()])
        .unwrap();
    store.trash_restore(bin, None).unwrap();
    let got = idea(&store, a);
    assert_eq!((got.kind.as_str(), got.made_by.as_str()), ("extracted", "model"));
}

// -------------------------------------------------------------------- rating

fn due(store: &Store, folder: Option<i64>) -> Vec<i64> {
    store.ideas_to_rate(folder, 1000).unwrap().iter().map(|i| i.id).collect()
}

#[test]
fn only_standing_unrated_or_changed_ideas_are_up_for_rating() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (new, rated, edited, aside) = (
        say(&store, s, "new", ""),
        say(&store, s, "rated", ""),
        say(&store, s, "edited", ""),
        say(&store, s, "aside", ""),
    );
    let m = main_of(&mut store, "m", &[new]);
    archive(&store, aside);
    store.set_idea_quality(rated, 0.7, "Fine.", T0).unwrap();
    store.set_idea_quality(edited, 0.7, "Fine.", T0).unwrap();
    set_updated(&store, edited, "2026-02-01T00:00:00+00:00");

    let got = sorted(due(&store, None));
    assert_eq!(got, sorted(vec![new, edited, m]), "unrated, revised since, and a main idea");
    assert_eq!(idea(&store, edited).quality, Some(0.7), "the old rating stands until replaced");

    store.set_idea_quality(edited, 0.5, "Weaker.", "2026-02-01T00:00:00+00:00").unwrap();
    assert!(!due(&store, None).contains(&edited));
}

#[test]
fn a_rating_made_from_a_version_edited_while_the_model_read_it_comes_up_again() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    set_updated(&store, a, "2026-03-01T00:00:00+00:00");
    store.set_idea_quality(a, 0.5, "Fine.", "2026-02-28T00:00:00+00:00").unwrap();
    assert_eq!(due(&store, None), vec![a]);
    // Rating is not an edit: the idea does not move.
    assert_eq!(idea(&store, a).quality_why, "Fine.");
    let at: String = store
        .conn
        .query_row("SELECT updated_at FROM ideas WHERE id = ?1", [a], |r| r.get(0))
        .unwrap();
    assert_eq!(at, "2026-03-01T00:00:00+00:00");
    // A rating with no stamp is asked for again.
    store
        .conn
        .execute("UPDATE ideas SET quality_rated_at = NULL, quality = 0.9 WHERE id = ?1", [a])
        .unwrap();
    assert_eq!(due(&store, None), vec![a]);
}

#[test]
fn a_score_is_kept_between_nought_and_one_and_a_gone_idea_is_an_error() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let a = say(&store, s, "a", "");
    store.set_idea_quality(a, 3.0, "  Sharp.  ", T0).unwrap();
    let got = idea(&store, a);
    assert_eq!((got.quality, got.quality_why.as_str()), (Some(1.0), "Sharp."));
    store.set_idea_quality(a, -2.0, "", T0).unwrap();
    assert_eq!(idea(&store, a).quality, Some(0.0));
    assert!(store.set_idea_quality(9999, 0.5, "x", T0).is_err());
}

#[test]
fn rating_is_scoped_to_a_folder_capped_and_newest_change_first() {
    let mut store = Store::open_in_memory().unwrap();
    let work = store.create_folder("work").unwrap();
    let (s_root, s_work) = (session(&store, ROOT_FOLDER), session(&store, work));
    let ids: Vec<i64> = (0..5).map(|n| say(&store, s_root, &format!("r{n}"), "")).collect();
    for (n, id) in ids.iter().enumerate() {
        set_updated(&store, *id, &format!("2026-01-0{}T00:00:00+00:00", n + 1));
    }
    let w = say(&store, s_work, "w", "");
    let m_work = store.create_main_idea("T", "C.", &[w], work, "person").unwrap();

    let capped = store.ideas_to_rate(Some(ROOT_FOLDER), 3).unwrap();
    assert_eq!(capped.iter().map(|i| i.id).collect::<Vec<_>>(), vec![ids[4], ids[3], ids[2]]);
    assert_eq!(sorted(due(&store, Some(work))), sorted(vec![w, m_work]));
    assert!(!due(&store, Some(ROOT_FOLDER)).contains(&m_work), "filed in work");
    assert_eq!(due(&store, None).len(), 7);
    assert_eq!(store.ideas_to_rate(None, 0).unwrap().len(), 0);
}

#[test]
fn the_model_is_shown_how_well_supported_an_idea_is_and_what_a_main_idea_covers() {
    let mut store = Store::open_in_memory().unwrap();
    let (s1, s2) = (session(&store, ROOT_FOLDER), session(&store, ROOT_FOLDER));
    let (a, b) = (say(&store, s1, "kings", ""), say(&store, s1, "bread", ""));
    support(&store, a, s2);
    let m = main_of(&mut store, "belief", &[a, b]);

    let ra = store.idea_to_rate(a).unwrap().unwrap();
    assert_eq!((ra.sessions, ra.main, ra.title.as_str()), (2, false, "kings"));
    assert_eq!(store.idea_to_rate(b).unwrap().unwrap().sessions, 1);
    let rm = store.idea_to_rate(m).unwrap().unwrap();
    assert!(rm.main);
    assert_eq!(rm.sparks, vec!["kings".to_string(), "bread".to_string()]);
    assert_eq!(rm.sessions, 0);
    archive(&store, b);
    assert_eq!(store.idea_to_rate(m).unwrap().unwrap().sparks, vec!["kings".to_string()]);
    assert!(store.idea_to_rate(9999).unwrap().is_none());
    assert!(store.idea_to_rate(b).unwrap().is_some(), "asked for by name, even set aside");
}

// ------------------------------------------------------------------ grouping

fn offered(store: &Store, folder: Option<i64>, among: Option<&[i64]>, cap: usize) -> Vec<i64> {
    store.groupable(folder, among, cap).unwrap().iter().map(|c| c.id).collect()
}

#[test]
fn by_default_the_roots_are_offered_and_a_later_call_offers_the_main_ideas() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b, c) = (say(&store, s, "a", ""), say(&store, s, "b", ""), say(&store, s, "c", ""));
    assert_eq!(sorted(offered(&store, None, None, 150)), sorted(vec![a, b, c]));

    let m = main_of(&mut store, "m", &[a, b]);
    let roots = sorted(offered(&store, None, None, 150));
    assert_eq!(roots, sorted(vec![c, m]), "sparks that are held are not roots");

    let top = main_of(&mut store, "top", &[m, c]);
    assert_eq!(offered(&store, None, None, 150), vec![top]);
    // A main idea that is set aside no longer holds anything up.
    archive(&store, top);
    assert_eq!(sorted(offered(&store, None, None, 150)), sorted(vec![m, c]));
}

#[test]
fn what_is_offered_is_what_the_person_could_see_in_that_folder() {
    let mut store = Store::open_in_memory().unwrap();
    let work = store.create_folder("work").unwrap();
    let (s_root, s_work) = (session(&store, ROOT_FOLDER), session(&store, work));
    let (a, b, c) =
        (say(&store, s_root, "a", ""), say(&store, s_root, "b", ""), say(&store, s_root, "c", ""));
    let w = say(&store, s_work, "w", "");
    let m = store.create_main_idea("T", "C.", &[w], work, "person").unwrap();
    archive(&store, a);
    store.conn.execute("UPDATE sessions SET archived = 1 WHERE id = ?1", [s_work]).unwrap();

    assert_eq!(sorted(offered(&store, Some(ROOT_FOLDER), None, 150)), sorted(vec![b, c]));
    // w's conversation is set aside, so w is not there; the main idea is filed here.
    assert_eq!(offered(&store, Some(work), None, 150), vec![m]);
}

#[test]
fn named_ideas_are_offered_whether_or_not_they_are_roots_and_the_rest_dropped() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (a, b, c) = (say(&store, s, "a", ""), say(&store, s, "b", ""), say(&store, s, "c", ""));
    let _m = main_of(&mut store, "m", &[a, b]);
    archive(&store, c);
    assert_eq!(sorted(offered(&store, None, Some(&[a, b, c, 9999]), 150)), sorted(vec![a, b]));
    assert!(offered(&store, None, Some(&[]), 150).is_empty());
    // The folder does not narrow what was named.
    assert_eq!(sorted(offered(&store, Some(4242), Some(&[a, b]), 150)), sorted(vec![a, b]));
}

#[test]
fn the_strongest_then_the_newest_are_kept_when_there_are_too_many() {
    let mut store = Store::open_in_memory().unwrap();
    let s = session(&store, ROOT_FOLDER);
    let (strong, middling, weak, unrated) = (
        say(&store, s, "strong", ""),
        say(&store, s, "middling", ""),
        say(&store, s, "weak", ""),
        say(&store, s, "new", ""),
    );
    store.set_idea_quality(strong, 0.9, "", T0).unwrap();
    store.set_idea_quality(middling, 0.5, "", T0).unwrap();
    store.set_idea_quality(weak, 0.1, "", T0).unwrap();
    set_updated(&store, unrated, "2026-06-01T00:00:00+00:00");

    // Unrated counts as middling, so it does not lose to one rated badly, and
    // among equals the newest comes first.
    assert_eq!(offered(&store, None, None, 150), vec![strong, unrated, middling, weak]);
    assert_eq!(offered(&store, None, None, 2), vec![strong, unrated]);
    assert_eq!(offered(&store, None, Some(&[weak, strong, middling]), 2), vec![strong, middling]);
}
