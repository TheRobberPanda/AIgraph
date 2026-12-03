//! Which paragraphs the writer has changed while they still held the model's
//! words, for the history of a page (`note_versions`, kind `edited`).
//!
//! A paragraph the model rewrote wears yellow (`<span class="ai">`) until the
//! writer takes it as their own. Everything the writer does to such a paragraph
//! (types inside the yellow, takes it with Merge changes, puts their original
//! back) is a stage of that paragraph worth keeping, and `save_note` is where it
//! is seen: it holds both the body that was stored and the one that replaces it.
//! This module only decides which paragraphs those are. Writing the rows, and
//! not writing one per keystroke, is `store/notes.rs`.

use std::collections::{HashMap, HashSet};

use super::{parse, write_nodes, Mark, Node};

/// The paragraphs of `new_body` that were changed by the writer while the stored
/// `old_body` had model text in them: `(pid, inner html)` for each, in page
/// order. Both bodies are read the way the sanitiser reads them, so an id, a
/// run of spaces or an attribute the subset drops is not a change.
///
/// A paragraph that held no model text is the writer's own business and is not
/// here; neither is one that is gone, one that has no words left (what a
/// half-typed replacement looks like for a moment) or a new one. Taking the
/// model's words as one's own (the yellow unwrapped) does change the paragraph
/// and is here: it is the accepted wording.
pub fn edited_paragraphs(old_body: &str, new_body: &str) -> Vec<(String, String)> {
    // Most saves are of pages with no model text at all. This is the cheap way out.
    if !old_body.contains("class=\"ai") {
        return Vec::new();
    }
    let mut was: HashMap<String, String> = HashMap::new();
    for block in parse(old_body) {
        if let Some(pid) = block.pid.as_ref().filter(|_| holds_ai(&block.nodes)) {
            was.entry(pid.clone()).or_insert_with(|| inner(&block.nodes));
        }
    }
    if was.is_empty() {
        return Vec::new();
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for block in parse(new_body) {
        let Some(pid) = block.pid else { continue };
        let Some(before) = was.get(&pid) else { continue };
        if !seen.insert(pid.clone()) || !has_words(&block.nodes) {
            continue;
        }
        let now = inner(&block.nodes);
        if squash(&now) != squash(before) {
            out.push((pid, now));
        }
    }
    out
}

/// Is there model text (`span.ai`) anywhere in these nodes?
fn holds_ai(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| match n {
        Node::Mark(Mark::Ai(_), _) => true,
        Node::Mark(_, children) => holds_ai(children),
        _ => false,
    })
}

/// Is there a word, or at least a character that is not space, in these nodes?
fn has_words(nodes: &[Node]) -> bool {
    nodes.iter().any(|n| match n {
        Node::Text(s) => !s.trim().is_empty(),
        Node::Br => false,
        Node::Mark(_, children) => has_words(children),
    })
}

/// The inside of a block as the sanitiser writes it.
fn inner(nodes: &[Node]) -> String {
    let mut out = String::new();
    write_nodes(nodes, &mut out);
    out
}

/// Runs of white space as one space, and none at the ends: two paragraphs that
/// differ only there are the same.
fn squash(html: &str) -> String {
    html.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ai(pid: &str, words: &str) -> String {
        format!("<p data-pid=\"{pid}\"><span class=\"ai\">{words}</span></p>")
    }

    fn plain(pid: &str, words: &str) -> String {
        format!("<p data-pid=\"{pid}\">{words}</p>")
    }

    #[test]
    fn an_untouched_paragraph_of_model_text_is_not_an_edit() {
        let body = format!("{}{}", plain("aaaaaa", "Mine."), ai("bbbbbb", "Theirs."));
        assert!(edited_paragraphs(&body, &body).is_empty());
    }

    #[test]
    fn typing_inside_the_yellow_is_an_edit() {
        let old = ai("bbbbbb", "Their wording.");
        let new = ai("bbbbbb", "Their better wording.");
        assert_eq!(
            edited_paragraphs(&old, &new),
            vec![(
                "bbbbbb".to_string(),
                "<span class=\"ai\">Their better wording.</span>".to_string()
            )]
        );
    }

    #[test]
    fn taking_the_yellow_as_ones_own_records_the_accepted_wording() {
        let old = ai("bbbbbb", "Their wording.");
        let new = plain("bbbbbb", "Their wording.");
        assert_eq!(
            edited_paragraphs(&old, &new),
            vec![("bbbbbb".to_string(), "Their wording.".to_string())]
        );
    }

    #[test]
    fn a_paragraph_with_no_model_text_is_the_writers_own_business() {
        let old = format!("{}{}", plain("aaaaaa", "Mine."), ai("bbbbbb", "Theirs."));
        let new = format!("{}{}", plain("aaaaaa", "Mine, changed."), ai("bbbbbb", "Theirs."));
        assert!(edited_paragraphs(&old, &new).is_empty());
    }

    #[test]
    fn a_page_with_no_model_text_is_skipped_at_once() {
        let old = plain("aaaaaa", "Mine.");
        let new = plain("aaaaaa", "Mine, changed.");
        assert!(edited_paragraphs(&old, &new).is_empty());
    }

    #[test]
    fn a_deleted_or_new_paragraph_is_not_an_edit() {
        let old = format!("{}{}", ai("bbbbbb", "Theirs."), plain("cccccc", "More."));
        let new = format!("{}{}", plain("cccccc", "More."), plain("dddddd", "Brand new."));
        assert!(edited_paragraphs(&old, &new).is_empty());
    }

    #[test]
    fn an_emptied_paragraph_is_not_worth_keeping() {
        let old = ai("bbbbbb", "Their wording.");
        let new = "<p data-pid=\"bbbbbb\"><br></p>";
        assert!(edited_paragraphs(&old, new).is_empty());
    }

    #[test]
    fn spaces_and_ids_are_not_changes() {
        let old = "<p data-pid=\"bbbbbb\"><span class=\"ai\">Their   wording.</span></p>";
        let new = "<p data-pid=\"bbbbbb\"> <span class=\"ai\">Their wording. </span></p>";
        assert!(edited_paragraphs(old, new).is_empty());
        // A body that comes without ids has none to be matched by.
        let bare = "<p><span class=\"ai\">Their wording, edited.</span></p>";
        assert!(edited_paragraphs(old, bare).is_empty());
    }

    #[test]
    fn several_at_once_come_in_page_order() {
        let old = format!(
            "{}{}{}",
            ai("aaaaaa", "One."),
            plain("bbbbbb", "Two."),
            ai("cccccc", "Three.")
        );
        let new = format!(
            "{}{}{}",
            ai("aaaaaa", "One!"),
            plain("bbbbbb", "Two."),
            plain("cccccc", "Three.")
        );
        let got = edited_paragraphs(&old, &new);
        let pids: Vec<&str> = got.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(pids, ["aaaaaa", "cccccc"]);
    }

    #[test]
    fn yellow_inside_bold_still_counts_as_model_text() {
        let old = "<p data-pid=\"bbbbbb\"><strong><span class=\"ai\">Loud.</span></strong></p>";
        let new = "<p data-pid=\"bbbbbb\"><strong>Loud.</strong></p>";
        assert_eq!(edited_paragraphs(old, new).len(), 1);
    }
}
