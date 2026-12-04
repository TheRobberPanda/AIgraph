//! What the model changed in a paragraph, and what the writer can do about it.
//!
//! A paragraph the model has put words into carries, beside it, two small buttons
//! (accept and deny, in the left margin, centred on the paragraph) and one under
//! it that flips the paragraph between the edit and the words as they were. The
//! head has the same flip for the whole page, next to Accept all changes. One
//! change inside a paragraph is dealt with from the right-click menu
//! (`context.rs`): `accept_one` and `deny_one` here. Words of the model's that are
//! accepted either way stay marked `ai-kept`, which only a setting tints.
//!
//! A paragraph the editor split in several is one change, with ink or none: the
//! paragraph and the ones split off it that directly follow it (`data-split`,
//! `shared::polish::split_groups`) have one pair of buttons, and are accepted or
//! denied together. They have no struck-through words and no before view, since
//! the kept original is the whole paragraph and one part set against it would
//! show the rest as removed. For the same reason nothing inside one can be dealt
//! with alone. A split-off paragraph whose head is gone, or no longer just before
//! it, only stops being one, either way.
//!
//! None of this is in the page's own document, which is the `contenteditable` and
//! is saved as it stands. The buttons are an overlay (`.nt-chg-layer`, positioned
//! from each paragraph's box, as `comments.rs` does for the editor's notes), and
//! the before view is a rule in a `<style>` element keyed by the paragraph's id
//! that hides the model's words and shows the removed ones as plain text.
//!
//! The words that went are the one thing put into the page for this: an empty
//! `<span class="nt-del" data-del="the removed words">`, drawn by the stylesheet
//! in red with a line through it (`::before`, so the words are never text of the
//! page, never selected, never counted, and never read by the model). The backend
//! drops the empty span on save, so a stored body is exactly what it was. They are
//! found again whenever a note opens, by setting the paragraph against the
//! `original` version the editor kept for it (`decorate`).

use std::collections::HashSet;

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Element, Node};

use super::decisions::decide;
use super::{
    accept_change, ai_spans, block_by_pid, blocks, comments, elements, has_neighbour, is_doc,
    is_split_part, keep_selection, page_is_blank, pid_of, split_marks, text_nodes, top_block, Ed,
};
use crate::icons::{IconCheck, IconClose};
use crate::local::frame;
use crate::shared::i18n::t;
use crate::shared::notes::{add_note_version, canonical_html, inline_html};
use crate::shared::notice::warn;
use crate::shared::polish::{in_split, part_starts, same_words, split_groups, SPLIT_ATTR};
use crate::shared::word_diff::{
    close_gap, hue_of_class, ink_class, next_hue, put_back, removals, word_diff, Piece,
};

/// The attribute that holds the words a marker stands for.
const DEL_ATTR: &str = "data-del";

/// A measurement to the nearest half pixel, so that a re-read that finds the same
/// layout does not say it changed.
fn half(px: f64) -> f64 {
    (px * 2.0).round() / 2.0
}

/// A paragraph with the model's words in it, in the page's own coordinates (from
/// its top edge).
#[derive(Clone, Debug, PartialEq)]
pub(super) struct EditSpot {
    pub pid: String,
    pub top: f64,
    pub bottom: f64,
    /// How far an open note of the editor's reaches below the paragraph, so what
    /// is placed under it clears the note.
    pub room: f64,
    /// The writer's own words from before are known, so it can be shown as it was.
    pub has_before: bool,
    /// The colour of the model's ink in it.
    pub hue: u8,
}

/// Read the page again for where the paragraphs with the model's words are.
pub(super) fn relayout(ed: Ed) {
    let (Some(doc), Some(page)) = (ed.doc_el(), ed.page.try_get_untracked().flatten()) else {
        return;
    };
    let page_top = page.get_bounding_client_rect().top();
    let mut spots: Vec<EditSpot> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    // From the top of `first` to the foot of `last`, in the ink's colour.
    let spot = |pid: String, first: &Element, last: &Element, ink: Option<&Element>| EditSpot {
        top: half(first.get_bounding_client_rect().top() - page_top),
        bottom: half(last.get_bounding_client_rect().bottom() - page_top),
        room: half(comments::room_below(ed, last)),
        hue: ink.map_or(0, |i| hue_of_class(&i.get_attribute("class").unwrap_or_default())),
        has_before: false,
        pid,
    };
    // A split is one change: one pair of buttons for all of it, ink or none.
    for split in splits(&doc) {
        seen.extend(split.blocks().filter_map(pid_of));
        let (Some(first), Some(last)) = (split.blocks().next(), split.blocks().last()) else {
            continue;
        };
        let Some(pid) = pid_of(first) else { continue };
        let ink = split.blocks().find_map(|b| b.query_selector("span.ai").ok().flatten());
        spots.push(spot(pid, first, last, ink.as_ref()));
    }
    for span in ai_spans(&doc) {
        let Some(block) = top_block(&doc, &span) else { continue };
        let Some(pid) = pid_of(&block) else { continue };
        if !seen.insert(pid.clone()) {
            continue;
        }
        let has_before = ed.originals.with_value(|o| o.contains_key(&pid))
            && !is_split_part(&doc, &block);
        spots.push(EditSpot { has_before, ..spot(pid, &block, &block, Some(&span)) });
    }
    if ed.edits.try_get_untracked().as_ref() != Some(&spots) {
        let _ = ed.edits.try_set(spots);
    }
}

// ── the model's ink: colour and diff ────────────────────────────────────────

/// The colour for the next edit on this page: the one after the highest the ink
/// on it already uses, so two edits side by side are never the same.
pub(super) fn page_hue(doc: &Element) -> u8 {
    let used: Vec<u8> = ai_spans(doc)
        .iter()
        .map(|s| hue_of_class(&s.get_attribute("class").unwrap_or_default()))
        .collect();
    next_hue(&used)
}

/// A paragraph's new wording as the page holds it: what was there before stays
/// the writer's plain words, and only what is new is the model's ink, in `hue`.
/// The words that went are not in it.
pub(super) fn pieces_html(pieces: &[Piece], hue: u8) -> String {
    let class = ink_class(hue);
    let mut out = String::new();
    for piece in pieces {
        match piece {
            Piece::Kept(s) => out.push_str(&inline_html(s)),
            Piece::Added(s) => {
                out.push_str(&format!("<span class=\"{class}\">{}</span>", inline_html(s)));
            }
            Piece::Removed(_) => {}
        }
    }
    out
}

// ── the words that went ─────────────────────────────────────────────────────

/// Take every marker out of `block`.
pub(super) fn clear_removed(block: &Element) {
    if let Ok(found) = block.query_selector_all(".nt-del") {
        for i in 0..found.length() {
            if let Some(el) = found.item(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                el.remove();
            }
        }
    }
}

/// Take every marker out of the page.
pub(super) fn clear_all_removed(doc: &Element) {
    clear_removed(doc);
}

/// Mark where `removed` words stood in `block`, each with how far into its text
/// (in UTF-16 units). Any markers it had are taken first.
pub(super) fn mark_removed(block: &Element, removed: &[(usize, String)]) {
    clear_removed(block);
    // From the end, so the places still to be marked have not moved.
    for (at, words) in removed.iter().rev() {
        put_marker(block, *at, words);
    }
}

/// Mark what a paragraph lost, by setting its words against `original` (the
/// inside of the paragraph as the writer had it).
pub(super) fn decorate(block: &Element, original_html: &str) {
    let Ok(holder) = document().create_element("div") else { return };
    holder.set_inner_html(original_html);
    let before = holder.text_content().unwrap_or_default();
    let now = block.text_content().unwrap_or_default();
    mark_removed(block, &removals(&word_diff(&before, &now)));
}

/// Mark what every paragraph with the model's words in it lost, for those whose
/// original the editor knows. Run when a note has been read in.
pub(super) fn decorate_all(ed: Ed) {
    let Some(doc) = ed.doc_el() else { return };
    let all = blocks(&doc);
    let marks = split_marks(&all);
    for (i, block) in all.into_iter().enumerate() {
        let Some(pid) = pid_of(&block) else { continue };
        // Part of a split, set against the whole it was cut from, would show the
        // rest as removed.
        if in_split(&marks, i) || block.query_selector("span.ai").ok().flatten().is_none() {
            continue;
        }
        if let Some(original) = ed.originals.with_value(|o| o.get(&pid).cloned()) {
            decorate(&block, &original);
        }
    }
}

fn put_marker(block: &Element, at: usize, words: &str) {
    let Ok(marker) = document().create_element("span") else { return };
    marker.set_class_name("nt-del");
    let _ = marker.set_attribute(DEL_ATTR, words);
    let _ = marker.set_attribute("contenteditable", "false");
    let mut texts = Vec::new();
    text_nodes(block, &mut texts);
    let mut seen = 0usize;
    for (i, text) in texts.iter().enumerate() {
        let len = text.length() as usize;
        let last = i + 1 == texts.len();
        if at < seen + len || (at == seen + len && last) {
            let offset = at - seen;
            if offset == 0 {
                // Before the node, and outside any ink or emphasis it starts.
                let mut anchor: Node = text.clone().into();
                while let Some(parent) = anchor.parent_node() {
                    if parent.is_same_node(Some(block)) || anchor.previous_sibling().is_some() {
                        break;
                    }
                    anchor = parent;
                }
                if let Some(parent) = anchor.parent_node() {
                    let _ = parent.insert_before(&marker, Some(&anchor));
                }
            } else if offset < len {
                if let Ok(rest) = text.split_text(offset as u32) {
                    if let Some(parent) = rest.parent_node() {
                        let _ = parent.insert_before(&marker, Some(&rest));
                    }
                }
            } else {
                // After the last of the words, outside what it ends.
                let mut anchor: Node = text.clone().into();
                while let Some(parent) = anchor.parent_node() {
                    if parent.is_same_node(Some(block)) || anchor.next_sibling().is_some() {
                        break;
                    }
                    anchor = parent;
                }
                if let Some(parent) = anchor.parent_node() {
                    let _ = parent.insert_before(&marker, anchor.next_sibling().as_ref());
                }
            }
            return;
        }
        seen += len;
    }
    let _ = block.append_child(&marker);
}

// ── what the writer can do ──────────────────────────────────────────────────

/// Something changed on the page: save it, and put the overlays where the text
/// now is.
pub(super) fn settle(ed: Ed) {
    ed.touch();
    ed.reposition();
    comments::relayout(ed);
}

/// Take the model's words in `block` as the writer's own: they stay, the colour
/// and the struck words go. The original stays where it is kept. A paragraph
/// that is part of a split takes the whole split with it.
pub(super) fn accept_edit(ed: Ed, block: &Element) {
    match split_of(ed, block) {
        Some(split) => accept_split(ed, &split),
        None => accept_ink(ed, block),
    }
    settle(ed);
}

fn accept_ink(ed: Ed, block: &Element) {
    for span in elements(block, "span.ai") {
        accept_change(&span);
    }
    clear_removed(block);
    block.normalize();
    forget_view(ed, block);
}

/// A paragraph that has been dealt with is no longer shown as it was: a later
/// edit of it starts from the edit.
fn forget_view(ed: Ed, block: &Element) {
    if let Some(pid) = pid_of(block) {
        let _ = ed.before.try_update(|b| {
            b.remove(&pid);
        });
    }
}

/// Put the writer's paragraph back. With no original kept (the model wrote the
/// paragraph whole, after another), its words go, and the paragraph with them
/// when nothing else is in it. A paragraph that is part of a split puts the whole
/// split back.
pub(super) fn deny_edit(ed: Ed, block: &Element) {
    if let Some(split) = split_of(ed, block) {
        deny_split(ed, &split);
        settle(ed);
        return;
    }
    forget_view(ed, block);
    let original = pid_of(block).and_then(|pid| ed.originals.with_value(|o| o.get(&pid).cloned()));
    match original {
        Some(html) => block.set_inner_html(&html),
        None => {
            for span in elements(block, "span.ai") {
                span.remove();
            }
            clear_removed(block);
            if page_is_blank(block) {
                drop_paragraph(ed, block);
            }
        }
    }
    settle(ed);
}

/// A paragraph with nothing left in it goes, unless it is all the page has.
fn drop_paragraph(ed: Ed, block: &Element) {
    let alone = ed.doc_el().map_or(true, |doc| blocks(&doc).len() <= 1);
    if alone {
        block.set_inner_html("<br>");
    } else {
        block.remove();
    }
}

// ── a split paragraph ───────────────────────────────────────────────────────

/// A split on the page that waits for the writer: `shared::polish::SplitGroup`
/// with the blocks themselves. With no `head` it is a split-off paragraph that
/// stands alone.
struct Split {
    head: Option<Element>,
    followers: Vec<Element>,
}

impl Split {
    fn blocks(&self) -> impl Iterator<Item = &Element> {
        self.head.iter().chain(&self.followers)
    }
}

fn splits(doc: &Element) -> Vec<Split> {
    let all = blocks(doc);
    split_groups(&split_marks(&all))
        .into_iter()
        .map(|g| Split {
            head: g.head.map(|i| all[i].clone()),
            followers: g.followers.into_iter().map(|i| all[i].clone()).collect(),
        })
        .collect()
}

/// The split `block` is in, if it is in one.
fn split_of(ed: Ed, block: &Element) -> Option<Split> {
    splits(&ed.doc_el()?).into_iter().find(|s| s.blocks().any(|b| b == block))
}

/// Keep the paragraphs as they now stand: each is its own, and its ink the
/// writer's. One that stands alone only stops being split off.
fn accept_split(ed: Ed, split: &Split) {
    for follower in &split.followers {
        let _ = follower.remove_attribute(SPLIT_ATTR);
    }
    if split.head.is_some() {
        for block in split.blocks() {
            accept_ink(ed, block);
        }
    }
}

/// Make the split one paragraph again. When only the breaks are new, the parts
/// are joined as they are, so formatting and anything typed since stay; when the
/// words changed too, the kept original goes back.
fn deny_split(ed: Ed, split: &Split) {
    let Some(head) = &split.head else {
        for follower in &split.followers {
            let _ = follower.remove_attribute(SPLIT_ATTR);
        }
        return;
    };
    forget_view(ed, head);
    let original = pid_of(head).and_then(|pid| ed.originals.with_value(|o| o.get(&pid).cloned()));
    let texts: Vec<String> = split.blocks().map(|b| b.text_content().unwrap_or_default()).collect();
    // With no original known, joining is the way back that loses nothing.
    let changed =
        original.filter(|html| words_of(html).is_some_and(|was| !same_words(&texts, &was)));
    match changed {
        Some(html) => {
            head.set_inner_html(&html);
            for follower in &split.followers {
                follower.remove();
            }
        }
        None => rejoin(head, &split.followers),
    }
}

/// Move what the split-off paragraphs hold back into the head, a space between.
fn rejoin(head: &Element, followers: &[Element]) {
    for follower in followers {
        if !page_is_blank(follower) {
            let said = head.text_content().unwrap_or_default();
            let next = follower.text_content().unwrap_or_default();
            if said.trim().is_empty() {
                // Only the line break an emptied paragraph is held open by.
                head.set_inner_html("");
            } else if !said.ends_with(char::is_whitespace) && !next.starts_with(char::is_whitespace)
            {
                let _ = head.append_child(&document().create_text_node(" "));
            }
            while let Some(child) = follower.first_child() {
                if head.append_child(&child).is_err() {
                    return;
                }
            }
        }
        follower.remove();
    }
    head.normalize();
}

/// Cut `block` where a reply broke it: each part after the first goes into a
/// block of its own after it, marked as split off it. A range does the cutting,
/// so formatting that a cut goes through is closed on one side and opened again
/// on the other. False when nothing was cut.
pub(super) fn split_block(block: &Element, parts: &[&str]) -> bool {
    let (Some(pid), Some(parent)) = (pid_of(block), block.parent_node()) else { return false };
    let words = || {
        let mut texts = Vec::new();
        text_nodes(block, &mut texts);
        texts
    };
    let whole: String = words().iter().map(|t| t.text_content().unwrap_or_default()).collect();
    let Some(starts) = part_starts(&whole, parts) else { return false };
    let tag = block.tag_name().to_lowercase();
    // A heading is one line: what is split off it is ordinary text.
    let tag = match tag.as_str() {
        "h1" | "h2" | "h3" => "p",
        other => other,
    };
    let mut cut = false;
    // From the end, so that the places still to be cut have not moved.
    for &at in starts.iter().rev() {
        let mut seen = 0;
        let found = words().into_iter().find_map(|text| {
            let offset = (at < seen + text.length()).then(|| at - seen);
            seen += text.length();
            offset.map(|offset| (Node::from(text), offset))
        });
        let (Some((node, offset)), Ok(range), Ok(next)) =
            (found, document().create_range(), document().create_element(tag))
        else {
            break;
        };
        // At the very start of an element (a bold sentence, say) the cut goes
        // before it, or an empty one would be left behind.
        let placed = if offset == 0 {
            let mut start = node;
            while let Some(up) = start.parent_node() {
                if up.is_same_node(Some(block)) || has_neighbour(&start, true) {
                    break;
                }
                start = up;
            }
            range.set_start_before(&start)
        } else {
            range.set_start(&node, offset)
        };
        if placed.is_err() || range.set_end(block, block.child_nodes().length()).is_err() {
            break;
        }
        let Ok(rest) = range.extract_contents() else { break };
        let _ = next.append_child(&rest);
        let _ = next.set_attribute(SPLIT_ATTR, &pid);
        let _ = parent.insert_before(&next, block.next_sibling().as_ref());
        // The space the cut was made after.
        for text in words().iter().rev() {
            let said = text.text_content().unwrap_or_default();
            text.set_text_content(Some(said.trim_end()));
            if !said.trim_end().is_empty() {
                break;
            }
        }
        prune(block);
        prune(&next);
        cut = true;
    }
    block.normalize();
    cut
}

/// Take out the elements a cut left with nothing in them, the inner ones first.
fn prune(block: &Element) {
    for el in elements(block, "*").into_iter().rev() {
        if !el.tag_name().eq_ignore_ascii_case("br")
            && el.text_content().unwrap_or_default().is_empty()
            && el.query_selector("br").ok().flatten().is_none()
        {
            el.remove();
        }
    }
}

// ── one change at a time ────────────────────────────────────────────────────

/// One change of the model's: the struck-through markers for what it took out
/// and the ink it put in their place. A pure insertion has no marker, a pure
/// deletion no ink.
struct Change {
    removed: Vec<Element>,
    ink: Option<Element>,
}

impl Change {
    /// Is `el` part of this change?
    fn holds(&self, el: &Element) -> bool {
        self.removed.iter().any(|m| m.is_same_node(Some(el)))
            || self.ink.as_ref().is_some_and(|ink| ink.contains(Some(el)))
    }

    /// Where it is in the paragraph, which is where words come back to.
    fn anchor(&self) -> Option<&Element> {
        self.ink.as_ref().or_else(|| self.removed.first())
    }
}

/// What a paragraph is made of, in order, as far as telling changes apart goes.
enum Found {
    Marker(Element),
    Ink(Element),
    /// The writer's words or a line break: what ends a deletion on its own.
    Words,
}

fn walk(node: &Node, out: &mut Vec<Found>) {
    let children = node.child_nodes();
    for i in 0..children.length() {
        let Some(child) = children.item(i) else { continue };
        match child.dyn_ref::<Element>() {
            Some(el) if el.class_list().contains("nt-del") => out.push(Found::Marker(el.clone())),
            Some(el) if el.class_list().contains("ai") => out.push(Found::Ink(el.clone())),
            Some(el) if el.tag_name().eq_ignore_ascii_case("br") => out.push(Found::Words),
            Some(_) => walk(&child, out),
            None => {
                if child.node_type() == Node::TEXT_NODE
                    && !child.text_content().unwrap_or_default().trim().is_empty()
                {
                    out.push(Found::Words);
                }
            }
        }
    }
}

/// The model's changes in `block`, in order: the markers just before a stretch
/// of ink go with it, and markers with words after them stand alone.
fn changes_in(block: &Element) -> Vec<Change> {
    let mut found = Vec::new();
    walk(block, &mut found);
    let mut out = Vec::new();
    let mut waiting: Vec<Element> = Vec::new();
    for piece in found {
        match piece {
            Found::Marker(marker) => waiting.push(marker),
            Found::Ink(ink) => {
                let mut removed = std::mem::take(&mut waiting);
                removed.extend(elements(&ink, ".nt-del"));
                out.push(Change { removed, ink: Some(ink) });
            }
            Found::Words if !waiting.is_empty() => {
                out.push(Change { removed: std::mem::take(&mut waiting), ink: None });
            }
            Found::Words => {}
        }
    }
    if !waiting.is_empty() {
        out.push(Change { removed: waiting, ink: None });
    }
    out
}

/// The element of the change `node` is on, if it is on one: the model's ink, a
/// struck-through marker, or anywhere in a split-off paragraph. The one place
/// that says what the right-click menu can accept or deny; a new kind of change
/// is a new case here.
pub(super) fn change_under(doc: &Element, node: &Node) -> Option<Element> {
    if let Some(block) = top_block(doc, node).filter(|b| b.has_attribute(SPLIT_ATTR)) {
        return Some(block);
    }
    let mut here = Some(node.clone());
    while let Some(n) = here {
        if is_doc(doc, &n) {
            return None;
        }
        if let Some(el) = n.dyn_ref::<Element>() {
            let classes = el.class_list();
            if classes.contains("nt-del") || classes.contains("ai") {
                return Some(el.clone());
            }
        }
        here = n.parent_node();
    }
    None
}

/// The paragraph `el`'s change is in, its changes, and which of them it is. Read
/// afresh at the click: the page may have moved on since the menu opened.
fn locate(ed: Ed, el: &Element) -> Option<(Element, Vec<Change>, usize)> {
    let doc = ed.doc_el().filter(|doc| doc.contains(Some(el)))?;
    let block = top_block(&doc, el)?;
    let all = changes_in(&block);
    let at = all.iter().position(|c| c.holds(el))?;
    Some((block, all, at))
}

/// Take one change: its words stay and what it took out is forgotten.
fn take(change: &Change) {
    for marker in &change.removed {
        marker.remove();
    }
    if let Some(ink) = &change.ink {
        accept_change(ink);
    }
}

/// The text and line breaks under `node`, in order.
pub(super) fn leaves(node: &Node, out: &mut Vec<Node>) {
    let children = node.child_nodes();
    for i in 0..children.length() {
        let Some(child) = children.item(i) else { continue };
        let text = child.node_type() == Node::TEXT_NODE
            && !child.text_content().unwrap_or_default().is_empty();
        let br = child.dyn_ref::<Element>().is_some_and(|el| el.tag_name().eq_ignore_ascii_case("br"));
        if text || br {
            out.push(child);
        } else {
            leaves(&child, out);
        }
    }
}

/// The text just before `el` in its paragraph, and just after it.
fn neighbours(block: &Element, el: &Element) -> (Option<Node>, Option<Node>) {
    let mut all = Vec::new();
    leaves(block, &mut all);
    let side = |n: &&Node, which: u16, inside: u16| {
        let at = el.compare_document_position(n);
        at & which != 0 && at & inside == 0
    };
    let before = all.iter().rev().find(|n| {
        side(n, Node::DOCUMENT_POSITION_PRECEDING, Node::DOCUMENT_POSITION_CONTAINS)
    });
    let after = all.iter().find(|n| {
        side(n, Node::DOCUMENT_POSITION_FOLLOWING, Node::DOCUMENT_POSITION_CONTAINED_BY)
    });
    (before.cloned(), after.cloned())
}

/// Drop the space at the end of a text node, or at its start.
fn trim(node: Option<&Node>, end: bool) {
    let Some(node) = node.filter(|n| n.node_type() == Node::TEXT_NODE) else { return };
    let text = node.text_content().unwrap_or_default();
    node.set_text_content(Some(if end { text.trim_end() } else { text.trim_start() }));
}

/// Undo one change: its ink goes and the words it took out come back there.
fn undo(block: &Element, change: &Change) {
    let words = change
        .removed
        .iter()
        .filter_map(|m| m.get_attribute(DEL_ATTR))
        .map(|w| w.trim().to_string())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let Some(anchor) = change.anchor() else { return };
    let Some(parent) = anchor.parent_node() else { return };
    let (before, after) = neighbours(block, anchor);
    // A line break reads as the space it is.
    let text = |n: &Node| match n.node_type() {
        Node::TEXT_NODE => n.text_content().unwrap_or_default(),
        _ => "\n".to_string(),
    };
    let left = before.as_ref().and_then(|n| text(n).chars().next_back());
    let right = after.as_ref().and_then(|n| text(n).chars().next());
    let insert = |words: &str| {
        let node = document().create_text_node(words);
        let _ = parent.insert_before(&node, Some(anchor));
    };
    if !words.is_empty() {
        insert(&put_back(left, &words, right));
    } else if let Some(ink) = &change.ink {
        let gap = close_gap(left, &ink.text_content().unwrap_or_default(), right);
        if gap.trim_before {
            trim(before.as_ref(), true);
        }
        if gap.trim_after {
            trim(after.as_ref(), false);
        }
        if gap.join {
            insert(" ");
        }
    }
    for marker in &change.removed {
        marker.remove();
    }
    if let Some(ink) = &change.ink {
        ink.remove();
    }
}

/// The paragraph as it would be with every change but the `keep`th undone and
/// that one taken. It is the original from then on: set against the old one, the
/// next look would find the accepted removal and strike it through again.
fn baseline(block: &Element, keep: usize) -> Option<String> {
    let copy = block.clone_node_with_deep(true).ok()?.dyn_into::<Element>().ok()?;
    let changes = changes_in(&copy);
    for (i, change) in changes.iter().enumerate() {
        if i != keep {
            undo(&copy, change);
        }
    }
    take(changes.get(keep)?);
    clear_removed(&copy);
    copy.normalize();
    Some(canonical_html(&copy.inner_html()))
}

/// The words a kept paragraph says, however it marks them.
fn words_of(html: &str) -> Option<String> {
    let holder = document().create_element("div").ok()?;
    holder.set_inner_html(html);
    holder.text_content()
}

/// The paragraph `el` is in, when it is part of a split not yet settled. There
/// is no one change to deal with in such a paragraph: with no struck-through
/// words, only the whole can be settled without losing any.
fn split_part(ed: Ed, el: &Element) -> Option<Element> {
    let doc = ed.doc_el().filter(|doc| doc.contains(Some(el)))?;
    top_block(&doc, el).filter(|block| is_split_part(&doc, block))
}

/// Take the one change `el` is on as the writer's own, and no other.
pub(super) fn accept_one(ed: Ed, el: &Element) {
    if let Some(block) = split_part(ed, el) {
        return accept_edit(ed, &block);
    }
    let Some((block, changes, at)) = locate(ed, el) else { return };
    // With others still waiting, the kept original has to move with this one.
    let moved = (changes.len() > 1)
        .then(|| pid_of(&block))
        .flatten()
        .filter(|pid| ed.originals.with_value(|o| o.contains_key(pid)))
        .and_then(|pid| Some((pid, baseline(&block, at)?)));
    take(&changes[at]);
    block.normalize();
    if changes_in(&block).is_empty() {
        forget_view(ed, &block);
    } else if let Some((pid, html)) = moved {
        ed.originals.update_value(|o| {
            o.insert(pid.clone(), html.clone());
        });
        decorate(&block, &html);
        let id = ed.id;
        leptos::task::spawn_local(async move {
            // The latest original wins when the note is next read.
            if let Err(e) = add_note_version(id, &pid, "original", &html).await {
                warn(e);
            }
        });
    }
    settle(ed);
}

/// Undo the one change `el` is on, and no other.
pub(super) fn deny_one(ed: Ed, el: &Element) {
    if let Some(block) = split_part(ed, el) {
        return deny_edit(ed, &block);
    }
    let Some((block, changes, at)) = locate(ed, el) else { return };
    undo(&block, &changes[at]);
    block.normalize();
    if changes_in(&block).is_empty() {
        forget_view(ed, &block);
        let original =
            pid_of(&block).and_then(|pid| ed.originals.with_value(|o| o.get(&pid).cloned()));
        match original {
            // Every word is the writer's again, so is the formatting they had.
            Some(html)
                if words_of(&html).is_some_and(|was| {
                    same_words(&[block.text_content().unwrap_or_default()], &was)
                }) =>
            {
                block.set_inner_html(&html)
            }
            None if page_is_blank(&block) => drop_paragraph(ed, &block),
            _ if page_is_blank(&block) => block.set_inner_html("<br>"),
            _ => {}
        }
    }
    settle(ed);
}

/// Take all of the model's words as the writer's own, and every split. Returns
/// how many changes that was: a split is one, whatever ink is in it.
pub(super) fn accept_all(ed: Ed) -> usize {
    let Some(doc) = ed.doc_el() else { return 0 };
    let splits = splits(&doc);
    let spans = ai_spans(&doc);
    let apart = spans
        .iter()
        .filter(|span| !splits.iter().any(|s| s.blocks().any(|b| b.contains(Some(span)))))
        .count();
    for follower in splits.iter().flat_map(|s| &s.followers) {
        let _ = follower.remove_attribute(SPLIT_ATTR);
    }
    for span in &spans {
        accept_change(span);
    }
    clear_all_removed(&doc);
    let _ = ed.before.try_set(HashSet::new());
    settle(ed);
    apart + splits.len()
}

/// Flip one paragraph between the edit and the words as they were.
fn flip(ed: Ed, pid: &str) {
    let _ = ed.before.try_update(|b| {
        if !b.remove(pid) {
            b.insert(pid.to_string());
        }
    });
    frame(move || comments::relayout(ed));
}

/// Is every paragraph that can be shown as it was shown so?
pub(super) fn all_before(ed: Ed) -> bool {
    let wanted: Vec<String> = ed
        .edits
        .try_with(|all| all.iter().filter(|s| s.has_before).map(|s| s.pid.clone()).collect())
        .unwrap_or_default();
    !wanted.is_empty()
        && ed.before.try_with(|b| wanted.iter().all(|p| b.contains(p))).unwrap_or(false)
}

/// Flip the whole page: if every paragraph is shown as it was, back to the edits;
/// otherwise every one that can be, to what it was.
pub(super) fn flip_all(ed: Ed) {
    let wanted: Vec<String> = ed
        .edits
        .try_with(|all| all.iter().filter(|s| s.has_before).map(|s| s.pid.clone()).collect())
        .unwrap_or_default();
    if wanted.is_empty() {
        return;
    }
    let every = all_before(ed);
    let _ = ed.before.try_update(|b| {
        if every {
            for p in &wanted {
                b.remove(p);
            }
        } else {
            b.extend(wanted);
        }
    });
    frame(move || comments::relayout(ed));
}

// ── the overlay ─────────────────────────────────────────────────────────────

/// The rules that show a paragraph as it was: the model's words are hidden, and
/// the words that went are plain. A paragraph shown so cannot be typed in.
fn layer_css(ed: Ed) -> String {
    let mut css = String::new();
    for pid in ed.before.try_get().unwrap_or_default() {
        css.push_str(&format!(
            ".nt-doc > [data-pid=\"{pid}\"]:has(span.ai) {{ -webkit-user-modify: read-only; }}\n\
             .nt-doc > [data-pid=\"{pid}\"] span.ai {{ display: none; }}\n\
             .nt-doc > [data-pid=\"{pid}\"] .nt-del::before {{ color: inherit; text-decoration: none; }}\n"
        ));
    }
    css
}

/// The buttons: for every paragraph with the model's words in it, and every
/// split, accept and deny beside it, and for a paragraph that can be shown as it
/// was the flip under it. Sits in `.nt-page` beside the document, never in it.
#[component]
pub(super) fn ChangeLayer(ed: Ed) -> impl IntoView {
    // The page moves when a paragraph is flipped or dealt with: the next frame is
    // when it has done it.
    Effect::new(move |_| {
        ed.before.track();
        frame(move || comments::relayout(ed));
    });
    let pids = move || {
        ed.edits
            .try_with(|all| all.iter().map(|s| s.pid.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    };
    view! {
        <style>{move || layer_css(ed)}</style>
        <div class="nt-chg-layer">
            <For each=pids key=|pid| pid.clone() let:pid>
                <EditControls ed=ed pid=pid />
            </For>
        </div>
    }
}

/// One paragraph's buttons.
#[component]
fn EditControls(ed: Ed, pid: String) -> impl IntoView {
    let pid = StoredValue::new(pid);
    // Every closure below holds only handles, so each is copied freely.
    let spot = Memo::new(move |_| {
        let pid = pid.get_value();
        ed.edits.try_with(|all| all.iter().find(|s| s.pid == pid).cloned()).flatten()
    });
    let side_style = move || {
        spot.get()
            .map(|s| format!("top: {}px; height: {}px;", s.top, (s.bottom - s.top).max(0.0)))
            .unwrap_or_default()
    };
    let flip_style = move || {
        spot.get().map(|s| format!("top: {}px;", s.bottom + s.room + 2.0)).unwrap_or_default()
    };
    let hue = move || spot.get().map_or(0, |s| s.hue);
    let has_before = move || spot.get().is_some_and(|s| s.has_before);
    let shown_before =
        move || ed.before.try_with(|b| b.contains(&pid.get_value())).unwrap_or(false);
    let block = move || ed.doc_el().and_then(|d| block_by_pid(&d, &pid.get_value()));
    view! {
        <div class=move || format!("nt-chg-side h{}", hue()) style=side_style>
            <button
                type="button"
                class="nt-chg-btn yes"
                data-tip=move || t("notes_edit_accept")
                aria-label=move || t("notes_edit_accept")
                on:mousedown=keep_selection
                on:click=move |_| {
                    if let Some(block) = block() {
                        decide(ed, || accept_edit(ed, &block));
                    }
                }
            >
                <IconCheck />
            </button>
            <button
                type="button"
                class="nt-chg-btn no"
                data-tip=move || t("notes_edit_deny")
                aria-label=move || t("notes_edit_deny")
                on:mousedown=keep_selection
                on:click=move |_| {
                    if let Some(block) = block() {
                        decide(ed, || deny_edit(ed, &block));
                    }
                }
            >
                <IconClose />
            </button>
        </div>
        <Show when=has_before>
            <button
                type="button"
                class=move || format!("nt-chg-flip h{}", hue())
                style=flip_style
                aria-pressed=move || shown_before().to_string()
                data-tip=move || {
                    if shown_before() { t("notes_view_after_tip") } else { t("notes_view_before_tip") }
                }
                on:mousedown=keep_selection
                on:click=move |_| flip(ed, &pid.get_value())
            >
                {move || if shown_before() { t("notes_view_after") } else { t("notes_view_before") }}
            </button>
        </Show>
    }
}
