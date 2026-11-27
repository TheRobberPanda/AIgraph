//! What the model changed in a paragraph, and what the writer can do about it.
//!
//! A paragraph the model has put words into carries, beside it, two small buttons
//! (accept and deny, in the left margin, centred on the paragraph) and one under
//! it that flips the paragraph between the edit and the words as they were. The
//! head has the same flip for the whole page, next to Accept all changes.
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

use super::{
    accept_change, ai_spans, block_by_pid, blocks, comments, keep_selection, page_is_blank, pid_of,
    text_nodes, top_block, Ed,
};
use crate::icons::{IconCheck, IconClose};
use crate::local::frame;
use crate::shared::i18n::t;
use crate::shared::notes::inline_html;
use crate::shared::word_diff::{
    hue_of_class, ink_class, next_hue, removals, word_diff, Piece,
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
    for span in ai_spans(&doc) {
        let Some(block) = top_block(&doc, &span) else { continue };
        let Some(pid) = pid_of(&block) else { continue };
        if !seen.insert(pid.clone()) {
            continue;
        }
        let r = block.get_bounding_client_rect();
        spots.push(EditSpot {
            has_before: ed.originals.with_value(|o| o.contains_key(&pid)),
            hue: hue_of_class(&span.get_attribute("class").unwrap_or_default()),
            room: half(comments::room_below(ed, &block)),
            top: half(r.top() - page_top),
            bottom: half(r.bottom() - page_top),
            pid,
        });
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
    for block in blocks(&doc) {
        let Some(pid) = pid_of(&block) else { continue };
        if block.query_selector("span.ai").ok().flatten().is_none() {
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

/// The model's ink in `block`, in order.
fn ink_in(block: &Element) -> Vec<Element> {
    let Ok(found) = block.query_selector_all("span.ai") else { return Vec::new() };
    (0..found.length())
        .filter_map(|i| found.item(i))
        .filter_map(|n| n.dyn_into::<Element>().ok())
        .collect()
}

/// Something changed on the page: save it, and put the overlays where the text
/// now is.
fn settle(ed: Ed) {
    ed.touch();
    ed.reposition();
    comments::relayout(ed);
}

/// Take the model's words in `block` as the writer's own: they stay, the colour
/// and the struck words go. The original stays where it is kept.
pub(super) fn accept_edit(ed: Ed, block: &Element) {
    for span in ink_in(block) {
        accept_change(&span);
    }
    clear_removed(block);
    block.normalize();
    forget_view(ed, block);
    settle(ed);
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
/// when nothing else is in it.
pub(super) fn deny_edit(ed: Ed, block: &Element) {
    forget_view(ed, block);
    let original = pid_of(block).and_then(|pid| ed.originals.with_value(|o| o.get(&pid).cloned()));
    match original {
        Some(html) => block.set_inner_html(&html),
        None => {
            for span in ink_in(block) {
                span.remove();
            }
            clear_removed(block);
            if page_is_blank(block) {
                let alone = ed.doc_el().map_or(true, |doc| blocks(&doc).len() <= 1);
                if alone {
                    block.set_inner_html("<br>");
                } else {
                    block.remove();
                }
            }
        }
    }
    settle(ed);
}

/// Take all of the model's words as the writer's own.
pub(super) fn accept_all(ed: Ed) -> usize {
    let Some(doc) = ed.doc_el() else { return 0 };
    let spans = ai_spans(&doc);
    for span in &spans {
        accept_change(span);
    }
    clear_all_removed(&doc);
    let _ = ed.before.try_set(HashSet::new());
    settle(ed);
    spans.len()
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

/// The buttons: for every paragraph with the model's words in it, accept and deny
/// beside it and the flip under it. Sits in `.nt-page` beside the document, never
/// in it.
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
                        accept_edit(ed, &block);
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
                        deny_edit(ed, &block);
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
