//! What selecting words offers: a small bar over them with bold, underline,
//! highlight and a three-dot button. It does not ask anything of the model; the
//! three dots are what open the panel that does (`SelectionMenu` in the parent
//! module), so a selection made only to copy or to mark is left alone.
//!
//! The bar does not take the selection or the focus from the page: a press on it
//! is not let through to the browser, so the words stay selected for the button
//! that was pressed. Bold and underline are the browser's own commands, which
//! keep the page's undo history. Highlight is done here, by wrapping the words in
//! `<mark>`, because the browser's own highlight command writes a style the note
//! does not keep; a press on words that are all highlighted takes it off again.

use leptos::ev;
use leptos::prelude::*;
use web_sys::{Element, Node, Range, Text};

use super::{keep_selection, selection, text_nodes, Captured, Ed};
use crate::shared::escape::use_escape_layer;
use crate::shared::i18n::t;

/// Where the bar goes: centred over the selection, above it when there is room
/// and under it when not, and kept inside the window by the stylesheet's clamp.
fn bar_style(c: &Captured) -> String {
    let (y, shift) =
        if c.rect_top >= 52.0 { (c.rect_top - 8.0, "-100%") } else { (c.rect_bottom + 8.0, "0") };
    format!(
        "left: clamp(calc(5rem + 8px), {}px, calc(100vw - 5rem - 8px)); top: {y}px; \
         transform: translate(-50%, {shift});",
        c.x
    )
}

fn tool(on: bool) -> &'static str {
    if on { "nt-selbar-btn on" } else { "nt-selbar-btn" }
}

/// The bar. Mounted while there is a selection to act on, so its Escape layer
/// lasts only that long.
#[component]
pub(super) fn SelectionBar(
    ed: Ed,
    cap: Captured,
    /// The three dots: open the panel that asks the model.
    on_more: Callback<()>,
    on_close: Callback<()>,
) -> impl IntoView {
    use_escape_layer(move || on_close.run(()));
    let style = bar_style(&cap);
    view! {
        <div
            class="nt-selbar"
            role="toolbar"
            aria-label=move || t("notes_sel_label")
            style=style
            // Not let through: a press that reached the page would take the selection.
            on:mousedown=keep_selection
        >
            <button
                type="button"
                class=move || tool(ed.marks.get().bold)
                aria-pressed=move || ed.marks.get().bold.to_string()
                data-tip=move || t("notes_bold")
                on:click=move |_| ed.mark("bold")
            >
                <b>"B"</b>
            </button>
            <button
                type="button"
                class=move || tool(ed.marks.get().underline)
                aria-pressed=move || ed.marks.get().underline.to_string()
                data-tip=move || t("notes_sel_underline")
                on:click=move |_| ed.mark("underline")
            >
                <u>"U"</u>
            </button>
            <button
                type="button"
                class="nt-selbar-btn"
                data-tip=move || t("notes_sel_highlight")
                aria-label=move || t("notes_sel_highlight")
                on:click=move |_: ev::MouseEvent| ed.highlight()
            >
                <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="M4 20h16" />
                    <path d="M14.5 4.5l5 5L10 19H5v-5z" />
                </svg>
            </button>
            <span class="nt-selbar-sep" aria-hidden="true"></span>
            <button
                type="button"
                class="nt-selbar-btn"
                data-tip=move || t("notes_sel_more")
                aria-label=move || t("notes_sel_more")
                aria-haspopup="dialog"
                on:click=move |_| on_more.run(())
            >
                <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                    <circle cx="5" cy="12" r="1.7" />
                    <circle cx="12" cy="12" r="1.7" />
                    <circle cx="19" cy="12" r="1.7" />
                </svg>
            </button>
        </div>
    }
}

// ── highlight ───────────────────────────────────────────────────────────────

impl Ed {
    /// Highlight the selected words, or take the highlight off when all of them
    /// have it.
    pub(super) fn highlight(self) {
        self.take_back_selection();
        let Some(doc) = self.doc_el() else { return };
        let Some(range) = selection()
            .filter(|s| s.range_count() > 0 && !s.is_collapsed())
            .and_then(|s| s.get_range_at(0).ok())
        else {
            return;
        };
        if toggle_highlight(&doc, &range) {
            self.touch();
            self.refresh_marks();
        }
    }
}

/// The text nodes the range covers, each with the part of it that is covered, in
/// UTF-16 units.
fn covered(doc: &Element, range: &Range) -> Vec<(Text, u32, u32)> {
    let mut texts = Vec::new();
    text_nodes(doc, &mut texts);
    let (start, end) = (range.start_container().ok(), range.end_container().ok());
    let (start_at, end_at) = (range.start_offset().unwrap_or(0), range.end_offset().unwrap_or(0));
    let mut out = Vec::new();
    for text in texts {
        let node: &Node = &text;
        if !range.intersects_node(node).unwrap_or(false) {
            continue;
        }
        let len = text.length();
        let from = if start.as_ref().is_some_and(|s| s.is_same_node(Some(node))) { start_at } else { 0 };
        let to = if end.as_ref().is_some_and(|e| e.is_same_node(Some(node))) { end_at } else { len };
        if from < to {
            out.push((text, from, to.min(len)));
        }
    }
    out
}

fn mark_of(text: &Text) -> Option<Element> {
    text.parent_element().and_then(|p| p.closest("mark").ok().flatten())
}

/// Put the words in `<mark>`, or take it off when they all have it. False when
/// there was nothing to do it to.
fn toggle_highlight(doc: &Element, range: &Range) -> bool {
    let parts = covered(doc, range);
    if parts.is_empty() {
        return false;
    }
    if parts.iter().all(|(t, _, _)| mark_of(t).is_some()) {
        for (text, _, _) in &parts {
            if let Some(mark) = mark_of(text) {
                unwrap(&mark);
            }
        }
        return true;
    }
    let (mut first, mut last): (Option<Element>, Option<Element>) = (None, None);
    // From the end, so the offsets still to be used have not moved.
    for (text, from, to) in parts.into_iter().rev() {
        if mark_of(&text).is_some() {
            continue;
        }
        let Some(mark) = wrap(&text, from, to) else { continue };
        last.get_or_insert_with(|| mark.clone());
        first = Some(mark);
    }
    // The words stay selected, as the mark they are in now.
    if let (Some(first), Some(last), Some(sel), Ok(fresh)) =
        (first, last, selection(), document().create_range())
    {
        let _ = fresh.set_start_before(&first);
        let _ = fresh.set_end_after(&last);
        let _ = sel.remove_all_ranges();
        let _ = sel.add_range(&fresh);
    }
    true
}

/// Wrap `text[from..to]` in a `<mark>`.
fn wrap(text: &Text, from: u32, to: u32) -> Option<Element> {
    let len = text.length();
    let middle = if from > 0 { text.split_text(from).ok()? } else { text.clone() };
    if to < len {
        middle.split_text(to - from).ok()?;
    }
    let parent = middle.parent_node()?;
    let mark = document().create_element("mark").ok()?;
    parent.insert_before(&mark, Some(&middle)).ok()?;
    mark.append_child(&middle).ok()?;
    Some(mark)
}

/// Take a `<mark>` off: its words stay where they are.
fn unwrap(mark: &Element) {
    let Some(parent) = mark.parent_node() else { return };
    while let Some(child) = mark.first_child() {
        let _ = parent.insert_before(&child, Some(mark));
    }
    mark.remove();
    parent.normalize();
}
