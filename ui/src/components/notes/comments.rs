//! The editor's notes on a page's paragraphs (the Editor menu's "Editor notes"
//! task). A paragraph that has one wears a speech-bubble icon in the right gutter
//! of the page; pressing it opens the notes under the paragraph and pushes the
//! text below down, as if they were part of it, and pressing it again puts them
//! away. Each note has a Dismiss button.
//!
//! None of it is in the page's own document, which is the `contenteditable` and
//! is saved as it stands. The icons and the notes are an overlay beside it
//! (`.nt-cmt-layer`, positioned from each block's box), and the room the open
//! notes take, and the marker on a paragraph that has a request out, are rules in
//! a `<style>` element keyed by the paragraph's id. So nothing of this can reach
//! the stored body, typing and the caret never notice it, and a paragraph that
//! is edited or removed simply loses its icon.
//!
//! Where things are is read back from the page (`relayout`) when the page
//! resizes, when something is typed, and when a note is opened, dismissed or
//! added; the observer that calls it is the editor's own and is removed with it.

use leptos::prelude::*;

use super::{blocks, keep_selection, Ed};
use crate::icons::IconThink;
use crate::local::frame;
use crate::shared::i18n::t;
use crate::shared::notes::{delete_note_comment, list_note_comments};
use crate::shared::notice::warn;
use crate::shared::polish::PID_ATTR;

/// Where a paragraph with notes is, in the page's own coordinates (from its top
/// edge), and how tall its open notes are.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Spot {
    pub pid: String,
    /// The top of the paragraph's box.
    pub top: f64,
    /// The bottom of the paragraph's box, margin not counted.
    pub bottom: f64,
    /// The height of its open notes, or nothing while they are closed.
    pub panel: f64,
}

/// Room between a paragraph and the notes under it, and what is added to the
/// space below them so the next paragraph is not pressed against them.
const PANEL_GAP: f64 = 6.0;

/// A measurement to the nearest half pixel, so that a re-read that finds the same
/// layout does not say it changed.
fn half(px: f64) -> f64 {
    (px * 2.0).round() / 2.0
}

/// Read the page again for where the paragraphs with notes are.
pub(super) fn relayout(ed: Ed) {
    let (Some(doc), Some(page)) = (ed.doc_el(), ed.page.try_get_untracked().flatten()) else {
        return;
    };
    let wanted: std::collections::HashSet<String> = ed
        .comments
        .try_with_untracked(|all| all.iter().map(|c| c.pid.clone()).collect())
        .unwrap_or_default();
    let mut spots: Vec<Spot> = Vec::new();
    if !wanted.is_empty() {
        let page_top = page.get_bounding_client_rect().top();
        for block in blocks(&doc) {
            let Some(pid) = block.get_attribute(PID_ATTR).filter(|p| wanted.contains(p)) else {
                continue;
            };
            let r = block.get_bounding_client_rect();
            let panel = page
                .query_selector(&format!(".nt-cmt-panel[data-pid=\"{pid}\"]"))
                .ok()
                .flatten()
                .map_or(0.0, |p| p.get_bounding_client_rect().height());
            spots.push(Spot {
                pid,
                top: half(r.top() - page_top),
                bottom: half(r.bottom() - page_top),
                panel: half(panel),
            });
        }
    }
    if ed.spots.try_get_untracked().as_ref() != Some(&spots) {
        let _ = ed.spots.try_set(spots);
    }
    // The buttons of the paragraphs the model wrote in are placed from the same
    // layout, and clear the notes that are open under them.
    super::changes::relayout(ed);
    // The Continue arrow follows the end of a paragraph's last line: when a note
    // opens above it, or the text wraps, it has to move with it, and nothing
    // else tells it the page moved.
    ed.reposition();
}

/// How far an open note reaches below its paragraph's own box, so that what is
/// placed under the paragraph (the before/after button) clears the note.
pub(super) fn room_below(ed: Ed, block: &web_sys::Element) -> f64 {
    let Some(pid) = block.get_attribute(PID_ATTR) else { return 0.0 };
    if !ed.open_notes.try_with_untracked(|o| o.contains(&pid)).unwrap_or(false) {
        return 0.0;
    }
    ed.spots
        .try_with_untracked(|all| all.iter().find(|s| s.pid == pid).map(|s| s.panel + PANEL_GAP))
        .flatten()
        .unwrap_or(0.0)
}

/// Read the page's notes in again, and place them.
pub(super) async fn reload(ed: Ed) {
    if let Ok(list) = list_note_comments(ed.id).await {
        let _ = ed.comments.try_set(list);
    }
}

/// The rules that keep room for open notes under their paragraphs and mark the
/// paragraphs that have a request out.
fn layer_css(ed: Ed) -> String {
    let mut css = String::new();
    let open = ed.open_notes.try_get().unwrap_or_default();
    for spot in ed.spots.try_get().unwrap_or_default() {
        if spot.panel > 0.0 && open.contains(&spot.pid) {
            css.push_str(&format!(
                ".nt-doc > [data-pid=\"{}\"] {{ margin-bottom: calc(1.45em + {}px); }}\n",
                spot.pid,
                spot.panel + PANEL_GAP
            ));
        }
    }
    for pid in ed.working.try_get().unwrap_or_default() {
        css.push_str(&format!(
            ".nt-doc > [data-pid=\"{pid}\"] {{ opacity: 0.6; animation: nt-working 1.3s ease-in-out infinite; }}\n"
        ));
    }
    css
}

/// The overlay: an icon for every paragraph with notes, and the notes of the ones
/// that are open. Sits in `.nt-page` beside the document, never in it.
#[component]
pub(super) fn CommentLayer(ed: Ed) -> impl IntoView {
    // The layout follows what is shown: a note opened, dismissed or added moves
    // the paragraphs under it, and the next frame is when the page has done it.
    Effect::new(move |_| {
        ed.open_notes.track();
        ed.comments.track();
        frame(move || relayout(ed));
    });
    let pids = move || {
        ed.spots.try_with(|all| all.iter().map(|s| s.pid.clone()).collect::<Vec<_>>()).unwrap_or_default()
    };
    view! {
        <style>{move || layer_css(ed)}</style>
        <div class="nt-cmt-layer">
            <For each=pids key=|pid| pid.clone() let:pid>
                <NoteSpot ed=ed pid=pid />
            </For>
        </div>
    }
}

/// One paragraph's icon, and its notes when they are open.
#[component]
fn NoteSpot(ed: Ed, pid: String) -> impl IntoView {
    let mine = {
        let pid = pid.clone();
        move || {
            ed.comments
                .try_with(|all| all.iter().filter(|c| c.pid == pid).cloned().collect::<Vec<_>>())
                .unwrap_or_default()
        }
    };
    let spot = {
        let pid = pid.clone();
        move || ed.spots.try_with(|all| all.iter().find(|s| s.pid == pid).cloned()).flatten()
    };
    let open = {
        let pid = pid.clone();
        Signal::derive(move || ed.open_notes.try_with(|o| o.contains(&pid)).unwrap_or(false))
    };
    let toggle = {
        let pid = pid.clone();
        move |_| {
            let _ = ed.open_notes.try_update(|o| {
                if !o.remove(&pid) {
                    o.insert(pid.clone());
                }
            });
        }
    };
    let icon_style = {
        let spot = spot.clone();
        move || spot().map(|s| format!("top: {}px;", s.top + 2.0)).unwrap_or_default()
    };
    let panel_style = {
        let spot = spot.clone();
        move || spot().map(|s| format!("top: {}px;", s.bottom + PANEL_GAP)).unwrap_or_default()
    };
    let panel_pid = pid.clone();
    view! {
        <button
            type="button"
            class=move || if open.get() { "nt-cmt-icon open" } else { "nt-cmt-icon" }
            style=icon_style
            aria-expanded=move || open.get().to_string()
            data-tip=move || t("notes_ed_comment_tip")
            on:mousedown=keep_selection
            on:click=toggle
        >
            <IconThink />
        </button>
        <Show when=move || open.get()>
            <div class="nt-cmt-panel" data-pid=panel_pid.clone() style=panel_style.clone()>
                <For each=mine.clone() key=|c| c.id let:note>
                    <div class="nt-cmt-note">
                        <div class="nt-cmt-label">{move || t("notes_ed_note_label")}</div>
                        <p class="nt-cmt-text">{note.text.clone()}</p>
                        <button
                            type="button"
                            class="nt-cmt-dismiss"
                            on:mousedown=keep_selection
                            on:click=move |_| {
                                let id = note.id;
                                leptos::task::spawn_local(async move {
                                    match delete_note_comment(id).await {
                                        Ok(()) => reload(ed).await,
                                        Err(e) => warn(e),
                                    }
                                });
                            }
                        >
                            {move || t("notes_ed_dismiss")}
                        </button>
                    </div>
                </For>
            </div>
        </Show>
    }
}
