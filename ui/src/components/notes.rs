//! Notes: a small rich-text editor, and the page of the Simple layout that sets
//! it beside the list.
//!
//! The window opens here. A note is a short document the writer shapes by
//! hand; the model can add to it, and everything it adds is yellow (`span.ai`,
//! `--gold`) so the page always shows who wrote what, and what is still waiting
//! to be taken as the writer's own. The model inserts — after the paragraph it
//! was asked about — and does not replace a word the writer put down, with two
//! exceptions, both asked for: the Editor menu's Rewrite (`notes/editor_menu.rs`)
//! and the chat's Edit mode (`instruct_note`). Each puts its new wording over a
//! paragraph's own, and only after the writer's paragraph has been kept as an
//! `original` version, so that it can be put back (the deny button beside the
//! paragraph) however the page has changed since. Only the words that are new
//! are ink; the ones the writer had stay their own. Each edit's ink has a colour
//! of its own, and `notes/changes.rs` gives each edited paragraph its accept and
//! deny buttons and a flip to the words as they were. The writer takes the
//! model's words as their own one change at a time (the right-click menu,
//! `notes/context.rs`, which also accepts or denies just that one), one
//! paragraph at a time (the accept button) or all at once (Accept all changes in
//! the head). Accepted words are remembered as `span.ai-kept`: the writer's in
//! every way, tinted only if a setting asks. Pages made before this may still hold a
//! tracked change (`span.chg-KIND`, the original in `data-was`): hovering one
//! offers to accept it, to ask for another, or to put the original back.
//!
//! The Editor menu can also split a paragraph in several. The new ones carry
//! `data-split`, the id of the one they came from, until the writer accepts or
//! denies the split as one change (`notes/changes.rs`).
//!
//! Every block has a stable id (`data-pid`), which the backend gives it on save
//! and which versions and the editor's notes (`notes/comments.rs`) are tied to.
//! The History window (`notes/history.rs`) lists a paragraph's versions: the
//! `original` kept before a rewrite, the `ai` rewrite itself (kept by whichever
//! of the two writes it, right after it is in the page) and the `edited` stages
//! the backend keeps when the writer changes model text still in yellow.
//!
//! The list of notes is `notes_list.rs`, a place of its own: the editor shows
//! whichever note `open_note` names, and anything that can pick a note sets it.
//!
//! The document is a `contenteditable` element driven through the browser's
//! own editing commands; its `innerHTML` is the note's body, in the small
//! subset of HTML the backend keeps (see `shared::notes`). The page is never
//! bound to a signal: redrawing it from state would throw the caret away on
//! every keystroke, so it is read out when something changes and written in
//! once, when a note opens.
//!
//! Saving is a quiet debounce. Switching notes or leaving the screen writes
//! straight away, from a snapshot kept as the writer types, so nothing waits
//! on a timer that the screen outlived.

mod changes;
mod comments;
mod context;
mod decisions;
mod editor_menu;
mod history;
mod selbar;

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use futures::StreamExt;
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use send_wrapper::SendWrapper;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, Node};

use crate::components::resume;
use crate::icons::{IconCheck, IconChats, IconClose, IconList, IconPlus};
use crate::local::{on_cleanup, listen_dom, sleep};
use crate::on_bus;
use crate::shared::escape::use_escape_layer;
use crate::shared::i18n::{t, tv};
use crate::shared::note_questions;
use crate::shared::word_diff::{ink_class, word_diff, Piece};
use crate::shared::notes::{
    add_note_version, ai_html_in, canonical_html, clip, create_note, edit_rows, get_note, join_blocks,
    list_note_comments, list_note_versions, list_notes, map_state_key, mark_fresh, note_ai,
    note_auto_title, note_edit_other, note_instruct_para, note_suggest_prompts, paste_html, save_note,
    take_fresh, utf16_span, AiAction, EditKind, EditRow, NoteChange, NoteComment, NoteSummary,
    PageBlock, NOTES_CHANGED, NOTE_CHANGED, WAS_ATTR,
};
use crate::shared::notice::{notify, warn};
use crate::shared::polish::{
    self, BlockInfo, SplitMark, ITEM_ATTR, PID_ATTR, POLISH_PARALLEL, SPLIT_ATTR,
};
use crate::shared::settings::{live_settings, setting};
use crate::tauri::listen_scoped;

use changes::{ChangeLayer, EditSpot};
use comments::{CommentLayer, Spot};
use context::{Context, ContextBox};
use editor_menu::EditorMenu;
use history::HistoryButton;
use selbar::SelectionBar;

/// How long after the last keystroke the note is written.
const AUTOSAVE_MS: i32 = 800;
/// How long the writer must leave a note alone before the model names it.
const TITLE_QUIET_MS: i32 = 60_000;
/// What an empty page holds, so there is a paragraph to put a caret in.
const EMPTY_PAGE: &str = "<p><br></p>";
/// The paragraph that is left for the writer after what the model wrote. It
/// is found again by this mark and the mark removed; the backend never sees it.
const FRESH: &str = "<p data-nt-fresh=\"\"><br></p>";
/// What the floating menu takes of the window when it is all showing (the
/// quoted words, two buttons, a few wrapped suggestions and the box), for
/// placing it clear of the selection it belongs to.
const MENU_ROOM: f64 = 340.0;
/// The least room worth putting it in: under this it scrolls inside itself
/// rather than running off the window.
const MENU_MIN: f64 = 160.0;
/// The Continue arrow's size, and its gap from the last word, in pixels.
const ARROW_SIZE: f64 = 22.0;
const ARROW_GAP: f64 = 6.0;

// ── the screen ──────────────────────────────────────────────────────────────

/// The Notes page of the Simple layout, which has no side panels to dock the
/// list in: the list beside the editor, stacked in a narrow window. The list is
/// the caller's — it is wired to the shell, which this file knows nothing of —
/// and is handed in as the children. The other layouts put the list and the
/// editor in places of their own.
#[component]
pub fn Notes(
    /// The folder whose notes are shown and in which new ones are made;
    /// `None` means every folder.
    #[prop(into)]
    folder: Signal<Option<i64>>,
    /// The note the editor shows.
    open_note: RwSignal<Option<i64>>,
    /// The Notes list.
    children: Children,
) -> impl IntoView {
    view! {
        <div class="nt-shell">
            <div class="nt-grid">
                <aside class="nt-list-col">{children()}</aside>
                <NoteEditor folder=folder open_note=open_note />
            </div>
        </div>
    }
}

/// One note, open for writing: the editor on its own, with the note it shows
/// named from outside (`open_note`), so a list anywhere in the window can pick
/// it. With none named it opens the newest in `folder`, and with none to open
/// it offers to start one.
#[component]
pub fn NoteEditor(
    /// The folder whose newest note is opened when none is, and in which a new
    /// note is made; `None` means every folder.
    #[prop(into)]
    folder: Signal<Option<i64>>,
    /// The note shown. Set by whatever picks one; set to `None` when the note
    /// shown has gone, which is when the next one opens.
    open_note: RwSignal<Option<i64>>,
    /// Shown in a side panel: the page gives up some of its margins.
    #[prop(optional)]
    compact: bool,
) -> impl IntoView {
    // Whether the newest note has been looked for, so that an empty folder is
    // not mistaken for one that has not answered yet.
    let looked = RwSignal::new(false);
    let creating = RwSignal::new(false);

    // Nothing open: take the newest note in scope, when there is one. Run on
    // mount, and again each time the note shown is let go of (set aside,
    // deleted, another folder's). Not when one was picked while it looked.
    let open_newest = move || {
        let Some(scope) = folder.try_get_untracked() else { return };
        // Until it has answered, an empty folder is not yet known to be one.
        looked.set(false);
        leptos::task::spawn_local(async move {
            let got = list_notes(scope, false).await;
            let _ = looked.try_set(true);
            if open_note.try_get_untracked().flatten().is_some() {
                return;
            }
            // Not a page the rail does not list: that one was never asked for.
            if let Some(first) = got.ok().and_then(|l| l.into_iter().find(|n| !n.hidden)) {
                let _ = open_note.try_set(Some(first.id));
            }
        });
    };
    Effect::new(move |_| {
        if open_note.get().is_none() {
            open_newest();
        }
    });

    let create = move || {
        if creating.get_untracked() {
            return;
        }
        creating.set(true);
        let into = folder.get_untracked();
        leptos::task::spawn_local(async move {
            match create_note(into).await {
                Ok(note) => {
                    mark_fresh(note.id);
                    let _ = open_note.try_set(Some(note.id));
                }
                Err(e) => warn(e),
            }
            let _ = creating.try_set(false);
        });
    };
    // The editor is rebuilt per note, and only when the note changes.
    let open_now = Memo::new(move |_| open_note.get());

    view! {
        <div class=if compact { "nt-shell nt-solo nt-compact" } else { "nt-shell nt-solo" }>
            <section class="nt-pane">
                // `try_get`: when a layout change rebuilds the page this closure can
                // be woken once more after its own memo has been disposed with the
                // component, and reading it then panicked the whole window.
                {move || match open_now.try_get().flatten() {
                    Some(id) => view! {
                        <Editor id=id fresh=take_fresh(id) />
                    }
                    .into_any(),
                    None if looked.try_get().unwrap_or(false) => view! {
                        <div class="nt-empty">
                            <h2 class="nt-empty-title">{move || t("notes_empty_title")}</h2>
                            <p class="nt-empty-hint">{move || t("notes_empty_hint")}</p>
                            <button
                                class="btn"
                                disabled=move || creating.try_get().unwrap_or(false)
                                on:click=move |_| create()
                            >
                                <IconPlus />
                                {move || t("notes_new")}
                            </button>
                        </div>
                    }
                    .into_any(),
                    None => ().into_any(),
                }}
            </section>
        </div>
    }
}

// ── the editor ──────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Saved,
    Pending,
    Saving,
    Failed,
}

/// What the toolbar says about where the caret is.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Marks {
    bold: bool,
    italic: bool,
    underline: bool,
    block: Block,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Block {
    #[default]
    Text,
    Title,
    Heading,
    Quote,
    /// A plain paragraph that is an item of a list.
    Item,
    Other,
}

/// What would be written right now, and whether it has been.
#[derive(Default)]
struct Snap {
    dirty: bool,
    /// Bumped by every change, so a save knows whether anything moved while
    /// it was in flight.
    epoch: u64,
    body: String,
}

thread_local! {
    /// Saves sent and not yet answered, across every editor that has been open.
    static IN_FLIGHT: Cell<u32> = const { Cell::new(0) };
    /// The editor that is on screen, for words that arrive from outside it (the
    /// chat's edit mode), tagged with the turn it was made on so that a page
    /// closing after its replacement opened does not take the replacement's
    /// place.
    static LIVE: Cell<Option<(u64, Ed)>> = const { Cell::new(None) };
    static LIVE_TURN: Cell<u64> = const { Cell::new(0) };
}

/// A save that the next note to open can wait for.
async fn save(id: i64, title: &str, body: &str) -> Result<NoteSummary, String> {
    IN_FLIGHT.with(|n| n.set(n.get() + 1));
    let out = save_note(id, title, body).await;
    IN_FLIGHT.with(|n| n.set(n.get().saturating_sub(1)));
    out
}

/// Wait for saves already on their way, so a note opened straight after
/// leaving it reads what was just written rather than what was there before.
async fn settled() {
    for _ in 0..50 {
        if IN_FLIGHT.with(Cell::get) == 0 {
            return;
        }
        sleep(40).await;
    }
}

/// Everything one open note's editor shares between its parts. Every field is
/// a handle, so it is copied freely into closures.
#[derive(Clone, Copy)]
struct Ed {
    id: i64,
    doc: NodeRef<html::Div>,
    page: NodeRef<html::Div>,
    title: RwSignal<String>,
    status: RwSignal<Status>,
    /// The note has been read in; until then nothing is saved from here.
    ready: RwSignal<bool>,
    blank: RwSignal<bool>,
    marks: RwSignal<Marks>,
    /// Where the Continue arrow hangs (just after the last word of the active
    /// paragraph), in the page's own coordinates.
    cont: RwSignal<Option<(f64, f64)>>,
    /// One request to the model at a time, from either the arrow or the menu.
    busy: RwSignal<bool>,
    snap: StoredValue<Snap>,
    /// The paragraph the Continue arrow hangs beside.
    active: StoredValue<Option<SendWrapper<Element>>>,
    /// Where the pointer is, vertically, while it is over the page.
    hover_y: StoredValue<Option<f64>>,
    /// The last selection made inside the page. The title takes the browser's
    /// one selection when it is clicked, and a toolbar button pressed from
    /// there should still know what it was for.
    saved: StoredValue<Option<SendWrapper<web_sys::Range>>>,
    /// How much of the page waits for the writer (`waiting`): the model's words
    /// (yellow) and the paragraphs split off, for the Accept all changes button.
    ai_spans: RwSignal<usize>,
    /// What an Editor run has done: paragraphs finished, and in all. `None`
    /// while there is no run.
    run: RwSignal<Option<(usize, usize)>>,
    /// Raised by Stop. Read by a run before each request.
    stop: StoredValue<bool>,
    /// The paragraphs a request is out for, by id, so they can look busy.
    working: RwSignal<HashSet<String>>,
    /// The editor's notes on this page's paragraphs.
    comments: RwSignal<Vec<NoteComment>>,
    /// The paragraphs whose notes are open, by id.
    open_notes: RwSignal<HashSet<String>>,
    /// Where the paragraphs with notes are, for their icons and open notes.
    spots: RwSignal<Vec<Spot>>,
    /// Where the paragraphs with the model's words in them are, for their
    /// accept, deny and before/after buttons (`notes/changes.rs`).
    edits: RwSignal<Vec<EditSpot>>,
    /// The paragraphs shown as they were before the model's edit, by id.
    before: RwSignal<HashSet<String>>,
    /// The writer's own words from before the model's went over them: for each
    /// paragraph (by id) the latest `original`, as the inside of the block.
    originals: StoredValue<HashMap<String, String>>,
    /// Bumped by every edit, so that the minute's wait before the note is named
    /// (`schedule_title`) knows whether anything happened since it began.
    title_turn: StoredValue<u32>,
    /// What was accepted and denied, for Ctrl+Z and Ctrl+Y.
    decisions: StoredValue<decisions::Decisions>,
}

impl Ed {
    fn doc_el(self) -> Option<Element> {
        self.doc.try_get_untracked().flatten().map(|d| d.unchecked_into::<Element>())
    }

    /// The page changed, by hand or by the model: take it as it now stands and
    /// schedule a save.
    fn touch(self) {
        if !self.ready.try_get_untracked().unwrap_or(false) {
            return;
        }
        let Some(doc) = self.doc_el() else { return };
        // Every block has an id of its own before it is written, so that what is
        // kept against a paragraph still finds it.
        ensure_pids(&doc);
        // A page with no words on it is an empty body, not a bare paragraph.
        let blank = page_is_blank(&doc);
        let body = if blank { String::new() } else { canonical_html(&doc.inner_html()) };
        let _ = self.blank.try_set(blank);
        let waiting = waiting(&doc);
        if self.ai_spans.try_get_untracked() != Some(waiting) {
            let _ = self.ai_spans.try_set(waiting);
        }
        let Some(epoch) = self.snap.try_update_value(|s| {
            s.body = body;
            s.dirty = true;
            s.epoch += 1;
            s.epoch
        }) else {
            return;
        };
        let _ = self.status.try_set(Status::Pending);
        leptos::task::spawn_local(async move {
            sleep(AUTOSAVE_MS).await;
            if self.snap.try_with_value(|s| s.dirty && s.epoch == epoch) == Some(true) {
                self.flush().await;
            }
        });
        self.schedule_title();
    }

    /// Wait for a minute of quiet, then ask the model to name the note. Every
    /// call (an edit, or the note being opened) supersedes the one before it, and
    /// a page that has gone takes its counter with it, so nothing is asked after
    /// the writer has moved on. Only the backend knows whether the note is
    /// unnamed, has enough words of the writer's own and has changed since it was
    /// last named, so a note that needs nothing costs one cheap command.
    fn schedule_title(self) {
        let Some(turn) = self.title_turn.try_update_value(|n| {
            *n += 1;
            *n
        }) else {
            return;
        };
        leptos::task::spawn_local(async move {
            sleep(TITLE_QUIET_MS).await;
            if self.title_turn.try_get_value() == Some(turn) {
                self.name_note().await;
            }
        });
    }

    /// Ask for a title. Silent on every failure: a note that stays unnamed is not
    /// worth a notice, and the next minute of quiet asks again.
    async fn name_note(self) {
        let on = live_settings().with_untracked(|s| s.as_ref().map_or(true, |s| s.auto_title));
        let typing_title = document()
            .active_element()
            .is_some_and(|a| a.class_list().contains("nt-title"));
        if !on
            || typing_title
            || !self.ready.try_get_untracked().unwrap_or(false)
            || self.blank.try_get_untracked().unwrap_or(true)
        {
            return;
        }
        let Some(before) = self.title.try_get_untracked() else { return };
        // What is on the page is what is named, so anything not yet written goes
        // first.
        self.flush().await;
        if let Ok(Some(named)) = note_auto_title(self.id).await {
            // A title typed while the model was thinking stands; the store has
            // already refused to write over it, and the field is left alone.
            if self.title.try_get_untracked().as_deref() == Some(before.as_str()) {
                let _ = self.title.try_set(named);
            }
        }
    }

    /// Write what is pending, if anything is.
    async fn flush(self) {
        let Some((epoch, body)) =
            self.snap.try_with_value(|s| s.dirty.then(|| (s.epoch, s.body.clone()))).flatten()
        else {
            return;
        };
        let Some(title) = self.title.try_get_untracked() else { return };
        let _ = self.status.try_set(Status::Saving);
        match save(self.id, &title, &body).await {
            Ok(_) => {
                let _ = self.snap.try_update_value(|s| {
                    if s.epoch == epoch {
                        s.dirty = false;
                    }
                });
                let clean = self.snap.try_with_value(|s| !s.dirty).unwrap_or(false);
                let _ = self.status.try_set(if clean { Status::Saved } else { Status::Pending });
            }
            Err(_) => {
                let _ = self.status.try_set(Status::Failed);
            }
        }
    }

    fn focus_doc(self) {
        if let Some(doc) = self.doc_el().and_then(|d| d.dyn_into::<web_sys::HtmlElement>().ok()) {
            let _ = doc.focus();
        }
    }

    /// Get the page ready to be commanded: focused, and with the selection it
    /// had if it was left for the title.
    fn take_back_selection(self) {
        let Some(doc) = self.doc_el() else { return };
        if document().active_element().is_some_and(|a| holds(&doc, &a)) {
            return;
        }
        self.focus_doc();
        let saved = self.saved.try_get_value().flatten();
        if let (Some(range), Some(sel)) = (saved, selection()) {
            let _ = sel.remove_all_ranges();
            let _ = sel.add_range(&range);
        }
    }

    /// Enter in the title: carry on into the page.
    fn start_writing(self) {
        let Some(doc) = self.doc_el() else { return };
        match doc.first_element_child() {
            Some(first) => caret_into(&doc, &first),
            None => self.focus_doc(),
        }
    }

    fn format_block(self, tag: &str) {
        // Text on a list item takes it out of the list.
        if tag == "p" && self.marks.get_untracked().block == Block::Item {
            return self.toggle_list();
        }
        self.take_back_selection();
        // Quote is a switch: the same press puts the paragraph back.
        let tag = if tag == "blockquote" && self.marks.get_untracked().block == Block::Quote {
            "p"
        } else {
            tag
        };
        command("formatBlock", Some(&format!("<{tag}>")));
        // The browser may carry the old paragraph's attributes over; only a
        // plain paragraph is an item.
        if let Some(doc) = self.doc_el() {
            for b in blocks(&doc) {
                if !b.tag_name().eq_ignore_ascii_case("p") {
                    let _ = b.remove_attribute(ITEM_ATTR);
                }
            }
        }
        self.touch();
        self.refresh_marks();
    }

    /// Turn the paragraphs under the selection into list items, or back into
    /// plain ones when they all are items already. Headings and quotes are left
    /// as they are: only a plain paragraph can be an item.
    fn toggle_list(self) {
        self.take_back_selection();
        decisions::decide(self, || self.switch_list());
    }

    fn switch_list(self) {
        let Some(doc) = self.doc_el() else { return };
        let picked: Vec<Element> = selected_blocks(&doc)
            .into_iter()
            .filter(|b| b.tag_name().eq_ignore_ascii_case("p"))
            .collect();
        if picked.is_empty() {
            return;
        }
        let all_items = picked.iter().all(|b| b.has_attribute(ITEM_ATTR));
        for b in &picked {
            let _ = if all_items {
                b.remove_attribute(ITEM_ATTR)
            } else {
                b.set_attribute(ITEM_ATTR, "")
            };
        }
        self.touch();
        self.refresh_marks();
    }

    fn mark(self, name: &str) {
        self.take_back_selection();
        command(name, None);
        self.touch();
        self.refresh_marks();
    }

    /// Bold, italic and the kind of paragraph, from the caret.
    fn refresh_marks(self) {
        let Some(doc) = self.doc_el() else { return };
        let Some(block) = caret_block(&doc) else { return };
        let next = Marks {
            bold: command_on("bold"),
            italic: command_on("italic"),
            underline: command_on("underline"),
            block: match block.tag_name().to_lowercase().as_str() {
                "p" if block.has_attribute(ITEM_ATTR) => Block::Item,
                "p" => Block::Text,
                "h1" => Block::Title,
                "h2" => Block::Heading,
                "blockquote" => Block::Quote,
                _ => Block::Other,
            },
        };
        if self.marks.try_get_untracked() != Some(next) {
            let _ = self.marks.try_set(next);
        }
    }

    /// Put the Continue arrow just after the last word of the paragraph that is
    /// "active": the one under the pointer, else the one the caret is in, else
    /// the last.
    fn reposition(self) {
        if !self.ready.try_get_untracked().unwrap_or(false) {
            return;
        }
        let (Some(doc), Some(page)) =
            (self.doc_el(), self.page.try_get_untracked().flatten())
        else {
            return;
        };
        let hover = self.hover_y.try_get_value().flatten();
        // A page with nothing on it has nothing to go on from.
        let spot = if page_is_blank(&doc) {
            None
        } else {
            active_block(&doc, hover).and_then(|block| {
                let p = page.get_bounding_client_rect();
                let (right, top, height) = end_of_words(&block)?;
                // Level with the line the words end on, and kept on the page
                // when they end at its very edge.
                let x = (right - p.left() + ARROW_GAP).min((p.width() - ARROW_SIZE).max(0.0));
                let y = top - p.top() + (height - ARROW_SIZE) / 2.0;
                Some((block, (x, y)))
            })
        };
        match spot {
            Some((block, at)) => {
                self.active.try_set_value(Some(SendWrapper::new(block)));
                if self.cont.try_get_untracked().flatten() != Some(at) {
                    let _ = self.cont.try_set(Some(at));
                }
            }
            None => {
                self.active.try_set_value(None);
                if self.cont.try_get_untracked().flatten().is_some() {
                    let _ = self.cont.try_set(None);
                }
            }
        }
    }

    /// Set what the model wrote into the page, after `block`, in AI ink, and
    /// leave the caret in a fresh paragraph of the writer's own.
    ///
    /// Nothing already on the page is touched. An empty paragraph is the one
    /// exception to "after": the writer is parked in it, so the text goes in
    /// front of it and it becomes the fresh paragraph, rather than leaving a
    /// gap between the two.
    fn insert_ai(self, block: &Element, text: &str) {
        // One step for undo: Ctrl+Z takes the model's words back out.
        decisions::decide(self, || self.put_ai(block, text));
    }

    fn put_ai(self, block: &Element, text: &str) {
        let Some(doc) = self.doc_el() else { return };
        // Each thing the model writes has a colour of its own.
        let html = ai_html_in(text, changes::page_hue(&doc));
        if html.is_empty() {
            notify(t("notes_ai_empty"));
            return;
        }
        let in_page = holds(&doc, block) && !is_doc(&doc, block);
        let mut parked = None;
        if !in_page {
            let _ = doc.insert_adjacent_html("beforeend", &format!("{html}{FRESH}"));
        } else if is_blank_paragraph(block) {
            let _ = block.insert_adjacent_html("beforebegin", &html);
            if block.inner_html().is_empty() {
                block.set_inner_html("<br>");
            }
            parked = Some(block.clone());
        } else {
            let _ = block.insert_adjacent_html("afterend", &format!("{html}{FRESH}"));
        }
        let landing = parked.or_else(|| {
            let found = doc.query_selector("[data-nt-fresh]").ok().flatten()?;
            let _ = found.remove_attribute("data-nt-fresh");
            Some(found)
        });
        if let Some(landing) = landing {
            caret_into(&doc, &landing);
            let opts = web_sys::ScrollIntoViewOptions::new();
            opts.set_block(web_sys::ScrollLogicalPosition::Nearest);
            landing.scroll_into_view_with_scroll_into_view_options(&opts);
        }
        self.touch();
        self.refresh_marks();
        // Also where the new paragraph's accept and deny go.
        comments::relayout(self);
    }
}

/// One note's editor: head, toolbar and the page. Built afresh per note, so
/// leaving a note ends its scope, which is when its last changes are written.
#[component]
fn Editor(
    id: i64,
    /// Made a moment ago: the title is where the caret starts.
    fresh: bool,
) -> impl IntoView {
    let title_ref = NodeRef::<html::Input>::new();
    let auto_title = setting(|s| s.auto_title);
    let from_chat = RwSignal::new(false);
    let load_error = RwSignal::new(None::<String>);
    // How much of the writer's words is on the map, said under the title. Read
    // with the note, and again whenever the notes change: a save moves it, and
    // so does mapping the note from the list.
    let map_state = RwSignal::new(String::new());
    // What is selected, offered a bar (bold, underline, highlight, three dots);
    // and, once the three dots are pressed, the panel that asks the model.
    let bar = RwSignal::new(None::<Captured>);
    let menu = RwSignal::new(None::<Captured>);
    // A right-click on the page, and the menu offered for it.
    let context = RwSignal::new(None::<Context>);
    // The tracked change the pointer is on, and the menu that is offered for it.
    let change = RwSignal::new(None::<Hovered>);
    // Bumped to call off a menu that was about to open or close.
    let change_turn = StoredValue::new(0u32);
    let ed = Ed {
        id,
        doc: NodeRef::new(),
        page: NodeRef::new(),
        title: RwSignal::new(String::new()),
        status: RwSignal::new(Status::Saved),
        ready: RwSignal::new(false),
        blank: RwSignal::new(true),
        marks: RwSignal::new(Marks::default()),
        cont: RwSignal::new(None),
        busy: RwSignal::new(false),
        snap: StoredValue::new(Snap::default()),
        active: StoredValue::new(None),
        hover_y: StoredValue::new(None),
        saved: StoredValue::new(None),
        ai_spans: RwSignal::new(0),
        run: RwSignal::new(None),
        stop: StoredValue::new(false),
        working: RwSignal::new(HashSet::new()),
        comments: RwSignal::new(Vec::new()),
        open_notes: RwSignal::new(HashSet::new()),
        spots: RwSignal::new(Vec::new()),
        edits: RwSignal::new(Vec::new()),
        before: RwSignal::new(HashSet::new()),
        originals: StoredValue::new(HashMap::new()),
        decisions: StoredValue::new(Default::default()),
        title_turn: StoredValue::new(0),
    };
    let doc = ed.doc;
    let page = ed.page;

    let turn = LIVE_TURN.with(|t| {
        t.set(t.get() + 1);
        t.get()
    });
    LIVE.with(|l| l.set(Some((turn, ed))));
    on_cleanup(move || {
        LIVE.with(|l| {
            if l.get().is_some_and(|(t, _)| t == turn) {
                l.set(None);
            }
        })
    });

    // The page can change width after it has loaded (the list beside it
    // finishes drawing, a panel opens, the window is resized), and the Continue
    // button and the icons of the editor's notes were placed for the old
    // wrapping. The browser may still deliver a notification after this page has
    // gone, so the callback is made inert by a flag rather than dropped.
    let gone = Rc::new(Cell::new(false));
    {
        let gone = gone.clone();
        on_cleanup(move || gone.set(true));
    }

    // Read the note in. A save that was sent as the previous note closed is
    // waited for first, in case it is this very note.
    leptos::task::spawn_local(async move {
        settled().await;
        let got = get_note(id).await;
        let Some(el) = mounted(doc).await else { return };
        let on_resize = Closure::<dyn FnMut()>::new(move || {
            if !gone.get() {
                ed.reposition();
                comments::relayout(ed);
            }
        });
        if let Ok(observer) = web_sys::ResizeObserver::new(on_resize.as_ref().unchecked_ref()) {
            observer.observe(&el);
        }
        on_resize.forget();
        match got {
            Ok(note) => {
                let body = if note.body.trim().is_empty() { EMPTY_PAGE } else { note.body.as_str() };
                el.set_inner_html(body);
                let _ = ed.title.try_set(note.title);
                let _ = map_state.try_set(note.map_state);
                let _ = from_chat.try_set(note.source_session_id.is_some());
                let _ = ed.blank.try_set(page_is_blank(&el));
                ed.snap.try_update_value(|s| {
                    s.body = if page_is_blank(&el) { String::new() } else { canonical_html(&el.inner_html()) };
                    s.dirty = false;
                });
                let _ = ed.ai_spans.try_set(waiting(&el));
                // Enter in the page starts a `<p>`, not the browser's `<div>`.
                command("defaultParagraphSeparator", Some("p"));
                let _ = ed.ready.try_set(true);
                // A note looked at for a minute that has words and no name of the
                // writer's is named then, if nothing is typed in the meantime.
                ed.schedule_title();
                // What was kept of the writer's paragraphs, and what the editor
                // said about them. The page does not wait for either.
                leptos::task::spawn_local(async move {
                    if let Ok(versions) = list_note_versions(id).await {
                        let _ = ed.originals.try_update_value(|o| {
                            // Oldest first, so the latest of a paragraph is what stays.
                            for v in versions.into_iter().filter(|v| v.kind == "original") {
                                o.insert(v.pid, v.html);
                            }
                        });
                        // What each edit took out, struck through in red, and
                        // the paragraphs that can be shown as they were.
                        changes::decorate_all(ed);
                        comments::relayout(ed);
                    }
                });
                leptos::task::spawn_local(async move {
                    if let Ok(list) = list_note_comments(id).await {
                        let _ = ed.comments.try_set(list);
                    }
                });
                // The title is enabled a moment after `ready` is set.
                crate::local::frame(move || {
                    if fresh {
                        if let Some(title) = title_ref.try_get_untracked().flatten() {
                            let _ = title.focus();
                        }
                    }
                    ed.reposition();
                });
            }
            Err(e) => {
                let _ = load_error.try_set(Some(e));
            }
        }
    });

    // Saved, mapped from the list, read: say how much of the page is on the map
    // as it now stands. Only the wording is taken; the page is the editor's.
    listen_scoped::<serde_json::Value>(NOTES_CHANGED, move |_| {
        leptos::task::spawn_local(async move {
            if let Ok(note) = get_note(id).await {
                let _ = map_state.try_set(note.map_state);
            }
        });
    });

    // Renamed from the list while this page is open: take it as it now is, or
    // the next save would write the old title back over it.
    on_bus!(NOTE_CHANGED, move |done: NoteChange| match done {
        NoteChange::Renamed(renamed, title) if renamed == id => {
            let _ = ed.title.try_set(title);
        }
        _ => {}
    });

    // Switching notes, or leaving the screen: write what is pending now. The
    // snapshot is read, not the page, which may already be on its way out.
    on_cleanup(move || {
        let pending = ed.snap.try_with_value(|s| s.dirty.then(|| s.body.clone())).flatten();
        if let (Some(body), Some(title)) = (pending, ed.title.try_get_untracked()) {
            leptos::task::spawn_local(async move {
                let _ = save(id, &title, &body).await;
            });
        }
    });

    // Ctrl+Z and Ctrl+Y for what was accepted or denied. Anywhere in the editor
    // or with nothing focused, but not in a text box, which has an undo of its
    // own; and only when there is a decision to move.
    listen_dom(&document(), "keydown", None, move |e| {
        let Some(key) = e.dyn_ref::<web_sys::KeyboardEvent>() else { return };
        let command = key.ctrl_key() || key.meta_key();
        let Some(way) = decisions::asked(&key.key(), command, key.shift_key(), key.alt_key()) else {
            return;
        };
        if ed.busy.get_untracked() || !meant_for_page(ed, e.target()) {
            return;
        }
        // While a run is writing into the page there is no page to go back to:
        // the press waits for it rather than falling to the browser's own undo.
        if ed.run.get_untracked().is_some() {
            key.prevent_default();
            return;
        }
        if decisions::travel(ed, way) {
            key.prevent_default();
        }
    });

    // The caret moves, the selection is made or lost: the toolbar, the
    // Continue button and the floating menu all follow it.
    listen_dom(&document(), "selectionchange", None, move |_| {
        let Some(doc) = ed.doc_el() else { return };
        // Only a selection on the page is worth coming back to.
        if let Some(range) = selection()
            .filter(|s| s.range_count() > 0 && s.anchor_node().is_some_and(|n| holds(&doc, &n)))
            .and_then(|s| s.get_range_at(0).ok())
        {
            ed.saved.set_value(Some(SendWrapper::new(range.clone_range())));
        }
        ed.refresh_marks();
        ed.reposition();
        // Clicking into the menu's own box takes the selection, and the menu
        // must stay for that.
        let in_menu = || {
            document()
                .active_element()
                .is_some_and(|a| a.closest(".nt-menu").ok().flatten().is_some())
        };
        if menu.with_untracked(Option::is_some) && !ed.busy.get_untracked() {
            if !in_menu() && !has_selection_in(&doc) {
                menu.set(None);
            }
        }
        // The bar is for words that are selected: with none, it goes.
        if bar.with_untracked(Option::is_some) && !has_selection_in(&doc) {
            bar.set(None);
        }
    });

    // Selecting words offers the bar, not the model: the panel that asks is behind
    // the bar's three dots. While that panel is open a new selection leaves it be.
    let check_selection = move || {
        let Some(doc) = ed.doc_el() else { return };
        // The right-click menu selects words too, and the bar is not wanted
        // beside it.
        if menu.with_untracked(Option::is_some) || context.with_untracked(Option::is_some) {
            return;
        }
        let Some(now) = capture_selection(&doc) else { return };
        if bar.with_untracked(|b| b.as_ref().is_some_and(|b| b.same_as(&now))) {
            return;
        }
        bar.set(Some(now));
    };
    let close_menu = Callback::new(move |()| menu.set(None));
    let close_bar = Callback::new(move |()| bar.set(None));
    // The three dots: the bar gives way to the panel, for the same words.
    let open_panel = Callback::new(move |()| {
        if let Some(cap) = bar.get_untracked() {
            bar.set(None);
            menu.set(Some(cap));
        }
    });

    // "How do I continue from here?", from the arrow after a paragraph. The
    // model reads the page up to the end of the paragraph and writes what comes
    // next, in ink of its own colour.
    let continue_at = move |block: Element| {
        if ed.busy.get_untracked() || !ed.ready.get_untracked() {
            return;
        }
        let Some(doc) = ed.doc_el() else { return };
        if !holds(&doc, &block) || is_doc(&doc, &block) {
            return;
        }
        let (before, after) = continue_context(&doc, &block);
        ed.busy.set(true);
        leptos::task::spawn_local(async move {
            let got = fetch_ai(AiAsk {
                action: AiAction::Continue,
                before,
                selection: None,
                after,
                prompt: None,
            })
            .await;
            let _ = ed.busy.try_set(false);
            match got {
                Ok(text) => ed.insert_ai(&block, &text),
                Err(e) => warn(e),
            }
        });
    };
    let on_continue = move || {
        let Some(doc) = ed.doc_el() else { return };
        // The paragraph the arrow is shown beside, not whatever is active now.
        let shown = ed
            .active
            .get_value()
            .map(|b| (*b).clone())
            .filter(|b| holds(&doc, b) && !is_doc(&doc, b));
        if let Some(block) = shown.or_else(|| active_block(&doc, None)) {
            continue_at(block);
        }
    };
    let show_continue = Memo::new(move |_| {
        ed.cont.get().is_some() && menu.get().is_none() && bar.get().is_none()
    });

    let merge = move |_| merge_changes(ed);
    let compare = move |_| changes::flip_all(ed);
    // The head's flip is offered while some paragraph can be shown as it was.
    let can_compare = Memo::new(move |_| ed.edits.with(|all| all.iter().any(|s| s.has_before)));
    let all_before = Memo::new(move |_| {
        ed.before.track();
        ed.edits.track();
        changes::all_before(ed)
    });

    // The menu of a tracked change comes a moment after the pointer settles on
    // it, and goes a moment after the pointer has left both the words and the
    // menu, so the gap between them can be crossed. Each call supersedes the
    // one before it: the turn is what a waiting call checks it is still.
    let next_turn = move || change_turn.try_update_value(|n| {
        *n += 1;
        *n
    });
    let show_change = move |span: Element, x: f64, at_once: bool| {
        let turn = next_turn();
        if change.with_untracked(|c| c.as_ref().is_some_and(|c| c.is(&span))) {
            return;
        }
        leptos::task::spawn_local(async move {
            if !at_once {
                sleep(CHANGE_SHOW_MS).await;
            }
            if change_turn.try_get_value() == turn {
                if let Some(now) = Hovered::of(&span, x) {
                    let _ = change.try_set(Some(now));
                }
            }
        });
    };
    let leave_change = move || {
        let turn = next_turn();
        leptos::task::spawn_local(async move {
            sleep(CHANGE_HIDE_MS).await;
            // Not while a new suggestion is being fetched: the menu is what
            // says so.
            let busy = ed.busy.try_get_untracked().unwrap_or(false);
            if change_turn.try_get_value() == turn && !busy {
                let _ = change.try_set(None);
            }
        });
    };
    let keep_change = Callback::new(move |()| {
        next_turn();
    });
    let leave_change_cb = Callback::new(move |()| leave_change());
    let close_change = Callback::new(move |()| {
        next_turn();
        change.set(None);
    });
    let close_context = Callback::new(move |()| context.set(None));

    // A right-click on the page brings its own menu (`notes/context.rs`) in
    // place of the webview's. Listened for on the document and checked against
    // the page, as the selection is, because the page is only there once it has
    // loaded.
    listen_dom(&document(), "contextmenu", None, move |e| {
        let Some(doc) = ed.doc_el() else { return };
        let Some(pointer) = e.dyn_ref::<web_sys::MouseEvent>() else { return };
        let Some(node) = e.target().and_then(|t| t.dyn_into::<Node>().ok()) else { return };
        if !holds(&doc, &node) {
            return;
        }
        e.prevent_default();
        // One menu at a time.
        bar.set(None);
        if !ed.busy.get_untracked() {
            menu.set(None);
        }
        close_change.run(());
        let (x, y) = (f64::from(pointer.client_x()), f64::from(pointer.client_y()));
        context.set(Some(context::at_click(ed, &doc, &node, x, y)));
    });

    view! {
        <div class="nt-editor">
            <div class="nt-ed-head">
                <input
                    class="nt-title"
                    type="text"
                    node_ref=title_ref
                    placeholder=move || {
                        // The faint text says the model will name it, but only
                        // while it is allowed to.
                        if auto_title.get().unwrap_or(true) {
                            t("notes_untitled_auto")
                        } else {
                            t("notes_untitled")
                        }
                    }
                    aria-label=move || t("notes_untitled")
                    disabled=move || !ed.ready.get()
                    prop:value=move || ed.title.get()
                    on:input=move |e| {
                        ed.title.set(event_target_value(&e));
                        ed.touch();
                    }
                    on:keydown=move |e: ev::KeyboardEvent| {
                        if e.key() == "Enter" && !e.is_composing() {
                            e.prevent_default();
                            ed.start_writing();
                        }
                    }
                />
                {move || from_chat.get().then(|| view! {
                    <span class="nt-chat-mark" data-tip=move || t("notes_from_chat")>
                        <IconChats />
                    </span>
                })}
                <span
                    class=move || match ed.status.get() {
                        Status::Failed => "nt-status failed",
                        Status::Saved => "nt-status",
                        _ => "nt-status busy",
                    }
                    aria-live="polite"
                >
                    {move || match ed.status.get() {
                        Status::Saved => t("notes_saved"),
                        Status::Pending | Status::Saving => t("notes_saving"),
                        Status::Failed => t("notes_save_failed"),
                    }}
                </span>
                // Only while some of the page can be shown as it was: the same
                // flip a paragraph has under it, for the whole page.
                {move || can_compare.get().then(|| view! {
                    <button
                        type="button"
                        class="nt-merge nt-compare"
                        aria-pressed=move || all_before.get().to_string()
                        data-tip=move || t("notes_compare_tip")
                        on:mousedown=keep_selection
                        on:click=compare
                    >
                        {move || if all_before.get() { t("notes_compare_after") } else { t("notes_compare_before") }}
                    </button>
                })}
                // Only while some of the page is the model's, in colour, or split.
                {move || (ed.ai_spans.get() > 0).then(|| view! {
                    <button
                        type="button"
                        class="nt-merge"
                        data-tip=move || t("notes_merge_tip")
                        on:mousedown=keep_selection
                        on:click=merge
                    >
                        <IconCheck />
                        {move || t("notes_merge")}
                    </button>
                })}
            </div>
            // A small, quiet line under the title, and nothing for a page with
            // none of the writer's own words in it.
            {move || {
                map_state_key(&map_state.get()).map(|key| {
                    view! {
                        <p class=format!("nt-map-line {}", map_state.get()) data-tip=move || t("note_map_tip")>
                            {t(key)}
                        </p>
                    }
                })
            }}

            <div class="nt-toolbar" role="toolbar">
                <button
                    type="button"
                    class=move || tool_class(ed.marks.get().bold)
                    aria-pressed=move || ed.marks.get().bold.to_string()
                    data-tip=move || t("notes_bold")
                    disabled=move || !ed.ready.get()
                    on:mousedown=keep_selection
                    on:click=move |_| ed.mark("bold")
                >
                    <b>"B"</b>
                </button>
                <button
                    type="button"
                    class=move || tool_class(ed.marks.get().italic)
                    aria-pressed=move || ed.marks.get().italic.to_string()
                    data-tip=move || t("notes_italic")
                    disabled=move || !ed.ready.get()
                    on:mousedown=keep_selection
                    on:click=move |_| ed.mark("italic")
                >
                    <i>"I"</i>
                </button>
                <span class="nt-tool-sep" aria-hidden="true"></span>
                <button
                    type="button"
                    class=move || tool_class(ed.marks.get().block == Block::Title)
                    aria-pressed=move || (ed.marks.get().block == Block::Title).to_string()
                    disabled=move || !ed.ready.get()
                    on:mousedown=keep_selection
                    on:click=move |_| ed.format_block("h1")
                >
                    {move || t("notes_style_title")}
                </button>
                <button
                    type="button"
                    class=move || tool_class(ed.marks.get().block == Block::Heading)
                    aria-pressed=move || (ed.marks.get().block == Block::Heading).to_string()
                    disabled=move || !ed.ready.get()
                    on:mousedown=keep_selection
                    on:click=move |_| ed.format_block("h2")
                >
                    {move || t("notes_style_heading")}
                </button>
                <button
                    type="button"
                    class=move || tool_class(ed.marks.get().block == Block::Text)
                    aria-pressed=move || (ed.marks.get().block == Block::Text).to_string()
                    disabled=move || !ed.ready.get()
                    on:mousedown=keep_selection
                    on:click=move |_| ed.format_block("p")
                >
                    {move || t("notes_style_text")}
                </button>
                <button
                    type="button"
                    class=move || tool_class(ed.marks.get().block == Block::Quote)
                    aria-pressed=move || (ed.marks.get().block == Block::Quote).to_string()
                    disabled=move || !ed.ready.get()
                    on:mousedown=keep_selection
                    on:click=move |_| ed.format_block("blockquote")
                >
                    {move || t("notes_style_quote")}
                </button>
                <button
                    type="button"
                    class=move || tool_class(ed.marks.get().block == Block::Item)
                    aria-pressed=move || (ed.marks.get().block == Block::Item).to_string()
                    aria-label=move || t("notes_style_list")
                    data-tip=move || t("notes_style_list")
                    disabled=move || !ed.ready.get()
                    on:mousedown=keep_selection
                    on:click=move |_| ed.toggle_list()
                >
                    <IconList />
                </button>
                <span class="nt-tool-grow"></span>
                <HistoryButton ed=ed />
                <EditorMenu ed=ed />
            </div>

            {move || load_error.get().map(|e| view! {
                <p class="nt-load-error" role="alert">{t("notes_load_failed")} " " {e}</p>
            })}

            <div
                class="nt-scroll"
                // Not for the right button: its menu is not a selection made.
                on:mouseup=move |e: ev::MouseEvent| {
                    if e.button() != 2 {
                        check_selection();
                    }
                }
                on:mousemove=move |e: ev::MouseEvent| {
                    // Over the button itself the paragraph stays as it was, or
                    // the button would move away from the pointer. Beside the
                    // page counts as on it: only the height matters.
                    let over_button = e
                        .target()
                        .and_then(|t| t.dyn_into::<Element>().ok())
                        .is_some_and(|t| t.closest(".nt-continue").ok().flatten().is_some());
                    if over_button {
                        return;
                    }
                    ed.hover_y.set_value(Some(f64::from(e.client_y())));
                    ed.reposition();
                }
                on:mouseleave=move |_| {
                    ed.hover_y.set_value(None);
                    ed.reposition();
                }
                on:scroll=move |e: ev::Event| {
                    if let Some(el) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) {
                        if ed.ready.get_untracked() {
                            resume::keep_scroll(ed.id, f64::from(el.scroll_top()));
                        }
                    }
                    // A menu fixed to the window would be left behind by the
                    // text it belongs to.
                    if menu.with_untracked(Option::is_some) && !ed.busy.get_untracked() {
                        menu.set(None);
                    }
                    if bar.with_untracked(Option::is_some) {
                        bar.set(None);
                    }
                    if change.with_untracked(Option::is_some) && !ed.busy.get_untracked() {
                        close_change.run(());
                    }
                    ed.reposition();
                }
            >
                <div class="nt-page" node_ref=page>
                    <div
                        class=move || {
                            // The model's words are yellow on every page; this one
                            // is made of a conversation, so mostly of them.
                            let mut c = String::from("nt-doc");
                            if ed.blank.get() {
                                c.push_str(" blank");
                            }
                            if from_chat.get() {
                                c.push_str(" from-chat");
                            }
                            c
                        }
                        node_ref=doc
                        data-note=id
                        contenteditable=move || if ed.ready.get() { "true" } else { "false" }
                        spellcheck="true"
                        role="textbox"
                        aria-multiline="true"
                        aria-label=move || t("notes_doc_label")
                        data-placeholder=move || t("notes_placeholder")
                        on:input=move |e: ev::Event| {
                            let Some(el) = ed.doc_el() else { return };
                            let typed = e.dyn_ref::<web_sys::InputEvent>();
                            if let Some(typed) = typed {
                                claim_typing(typed, &el);
                            }
                            keep_blocks(&el);
                            // Typing brings attention to the caret, not the pointer.
                            ed.hover_y.set_value(None);
                            if change.with_untracked(Option::is_some) {
                                close_change.run(());
                            }
                            ed.touch();
                            // After `touch`, which gives every paragraph an id.
                            if let Some(typed) = typed {
                                resume::typed_into(ed.id, &el, typed);
                            }
                            ed.reposition();
                            comments::relayout(ed);
                        }
                        // Enter on an item with nothing in it ends the list.
                        on:keydown=move |e: ev::KeyboardEvent| {
                            if e.key() != "Enter" || e.shift_key() || e.is_composing() {
                                return;
                            }
                            let Some(doc) = ed.doc_el() else { return };
                            let empty_item = caret_block(&doc)
                                .filter(|b| b.has_attribute(ITEM_ATTR) && page_is_blank(b));
                            if let Some(item) = empty_item {
                                e.prevent_default();
                                let _ = item.remove_attribute(ITEM_ATTR);
                                ed.touch();
                                ed.refresh_marks();
                            }
                        }
                        on:mouseover=move |e: ev::MouseEvent| {
                            let Some(doc) = ed.doc_el() else { return };
                            let span = e
                                .target()
                                .and_then(|t| t.dyn_into::<Node>().ok())
                                .and_then(|n| change_of(&doc, &n));
                            match span {
                                Some(span) => show_change(span, f64::from(e.client_x()), false),
                                None if change.with_untracked(Option::is_some) => leave_change(),
                                None => {}
                            }
                        }
                        on:mouseleave=move |_| leave_change()
                        // Without a pointer to hover with, a click on the words
                        // brings the menu up as well.
                        on:click=move |e: ev::MouseEvent| {
                            let Some(doc) = ed.doc_el() else { return };
                            let span = e
                                .target()
                                .and_then(|t| t.dyn_into::<Node>().ok())
                                .and_then(|n| change_of(&doc, &n));
                            if let Some(span) = span {
                                show_change(span, f64::from(e.client_x()), true);
                            }
                        }
                        on:keyup=move |e: ev::KeyboardEvent| {
                            // Escape has just closed the menu; the selection it
                            // was for is still there and must not reopen it.
                            if e.key() != "Escape" {
                                check_selection();
                            }
                        }
                        on:blur=move |_| {
                            leptos::task::spawn_local(async move { ed.flush().await });
                        }
                        on:paste=move |e: ev::ClipboardEvent| {
                            e.prevent_default();
                            let text = e
                                .clipboard_data()
                                .and_then(|d| d.get_data("text/plain").ok())
                                .unwrap_or_default();
                            insert_pasted(ed, &text);
                        }
                    ></div>
                    <CommentLayer ed=ed />
                    <ChangeLayer ed=ed />
                    // A right arrow just after the last word of the paragraph.
                    <Show when=move || show_continue.get()>
                        <button
                            type="button"
                            class=move || if ed.busy.get() { "nt-continue busy" } else { "nt-continue" }
                            style=move || {
                                let (x, y) = ed.cont.get().unwrap_or_default();
                                format!("left: {x}px; top: {y}px;")
                            }
                            disabled=move || ed.busy.get()
                            aria-label=move || t("notes_continue_from")
                            data-tip=move || {
                                if ed.busy.get() { t("notes_thinking") } else { t("notes_continue_from") }
                            }
                            on:mousedown=keep_selection
                            on:click=move |_| on_continue()
                        >
                            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                                <path d="M5 12h14M13 6l6 6-6 6" />
                            </svg>
                        </button>
                    </Show>
                </div>
            </div>

            {move || bar.get().map(|cap| view! {
                <SelectionBar ed=ed cap=cap on_more=open_panel on_close=close_bar />
            })}

            {move || menu.get().map(|cap| view! {
                <SelectionMenu ed=ed cap=cap on_close=close_menu />
            })}

            {move || change.get().map(|at| view! {
                <ChangeMenu
                    ed=ed
                    at=at
                    on_keep=keep_change
                    on_leave=leave_change_cb
                    on_close=close_change
                />
            })}

            {move || context.get().map(|at| view! {
                <ContextBox ed=ed at=at on_close=close_context />
            })}
        </div>
    }
}

/// Put pasted words where the selection is. Only the words: a page copied from
/// the web brings its styles along, and none of them are in the subset a note is
/// kept in. Ctrl+V and the right-click menu's Paste both come through here.
fn insert_pasted(ed: Ed, text: &str) {
    let html = paste_html(text);
    if !html.is_empty() {
        command("insertHTML", Some(&html));
        ed.touch();
    }
}

/// Whether a key pressed on `target` is the page's: on the editor outside its
/// text boxes, or on nothing at all.
fn meant_for_page(ed: Ed, target: Option<web_sys::EventTarget>) -> bool {
    let Some(el) = target.and_then(|t| t.dyn_into::<Element>().ok()) else { return false };
    if matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT") {
        return false;
    }
    el.tag_name() == "BODY"
        || ed.doc_el().is_some_and(|doc| {
            doc.closest(".nt-editor").ok().flatten().is_some_and(|editor| editor.contains(Some(&el)))
        })
}

/// A toolbar button must not take the selection or the focus from the page.
fn keep_selection(e: ev::MouseEvent) {
    e.prevent_default();
}

fn tool_class(on: bool) -> &'static str {
    if on { "nt-tool on" } else { "nt-tool" }
}

/// The page's element, once it exists. It is made with the view, but the task
/// that reads the note in can be the first thing to run.
async fn mounted(doc: NodeRef<html::Div>) -> Option<Element> {
    for _ in 0..20 {
        match doc.try_get_untracked() {
            Some(Some(el)) => return Some(el.unchecked_into::<Element>()),
            Some(None) => sleep(16).await,
            None => return None,
        }
    }
    None
}

// ── the floating menu ───────────────────────────────────────────────────────

/// A selection, taken at the moment the mouse came up or the key was
/// released, with everything the model needs: the words, what is around them,
/// and the paragraph its answer goes after. Held in the menu rather than read
/// again, because the menu's own input takes the selection away.
#[derive(Clone)]
struct Captured {
    text: String,
    before: String,
    after: String,
    /// The text of the paragraph the selection ends in.
    context: String,
    block: SendWrapper<Element>,
    /// Viewport coordinates of the menu's anchor (the edge of it that touches
    /// the selection), whether it sits above it, and how tall it may be there.
    x: f64,
    y: f64,
    above: bool,
    room: f64,
    /// The selection's own top and bottom edge in the window, which the bar over
    /// it is placed from.
    rect_top: f64,
    rect_bottom: f64,
}

impl Captured {
    fn same_as(&self, other: &Captured) -> bool {
        self.text == other.text && *self.block == *other.block
    }
}

/// The three things a request to the model is made of.
struct AiAsk {
    action: AiAction,
    before: String,
    selection: Option<String>,
    after: String,
    prompt: Option<String>,
}

/// Ask for words. Only the text of the answer comes back; where it goes is
/// the caller's decision.
async fn fetch_ai(ask: AiAsk) -> Result<String, String> {
    let after = (!ask.after.trim().is_empty()).then_some(ask.after.as_str());
    note_ai(ask.action, &ask.before, ask.selection.as_deref(), after, ask.prompt.as_deref())
        .await
        .map(|r| r.text)
}

/// What can be done with the words that are selected.
#[component]
fn SelectionMenu(ed: Ed, cap: Captured, on_close: Callback<()>) -> impl IntoView {
    // Escape always closes it, even with a request out: that is how one is
    // given up on.
    use_escape_layer(move || on_close.run(()));

    let node = NodeRef::<html::Div>::new();
    let suggestions = RwSignal::new(None::<Vec<String>>);
    let typed = RwSignal::new(String::new());
    // Gone with the menu, so an answer that arrives after it was closed can
    // tell it is not wanted.
    let alive = RwSignal::new(());
    let style = menu_style(&cap);
    let quote = clip(&cap.text.split_whitespace().collect::<Vec<_>>().join(" "), 220);
    // The two questions offered first, as the person worded them in Settings.
    let questions = note_questions::questions(
        &note_questions::custom(),
        [t("notes_ask_me"), t("notes_reorganise")],
    );
    let cap = StoredValue::new(cap);

    // Each opening of the menu is a new component, so an answer to a
    // selection the writer has since left can only land in a menu that is
    // already gone.
    {
        let (selection, context) = cap.with_value(|c| (c.text.clone(), c.context.clone()));
        leptos::task::spawn_local(async move {
            let got = note_suggest_prompts(&selection, &context).await.unwrap_or_default();
            let _ = suggestions.try_set(Some(got));
        });
    }

    // Clicking anywhere else dismisses it — unless it is waiting on an answer.
    listen_dom(&document(), "mousedown", None, move |e| {
        if ed.busy.get_untracked() {
            return;
        }
        let target = e.target().and_then(|t| t.dyn_into::<Node>().ok());
        if node.try_get_untracked().flatten().is_some_and(|n| !n.contains(target.as_ref())) {
            on_close.run(());
        }
    });

    let run = move |action: AiAction, prompt: Option<String>| {
        if ed.busy.get_untracked() {
            return;
        }
        let c = cap.get_value();
        ed.busy.set(true);
        leptos::task::spawn_local(async move {
            let got = fetch_ai(AiAsk {
                action,
                before: c.before.clone(),
                selection: Some(c.text.clone()),
                after: c.after.clone(),
                prompt,
            })
            .await;
            let _ = ed.busy.try_set(false);
            if alive.try_get_untracked().is_none() {
                return;
            }
            match got {
                Ok(text) => {
                    ed.insert_ai(&c.block, &text);
                    on_close.try_run(());
                }
                Err(e) => warn(e),
            }
        });
    };

    view! {
        <div
            class="nt-menu"
            node_ref=node
            style=style
            on:mousedown=move |e: ev::MouseEvent| {
                // The input is the one place in the menu that takes focus;
                // anywhere else a press would take the selection with it.
                let on_input = e
                    .target()
                    .is_some_and(|t| t.dyn_ref::<web_sys::HtmlInputElement>().is_some());
                if !on_input {
                    e.prevent_default();
                }
            }
        >
            // The words this is about, as the context of what is asked: a box in
            // the accent colour with a cross to put it away.
            <div class="nt-menu-context">
                <span class="nt-menu-context-text">"“" {quote} "”"</span>
                <button
                    type="button"
                    class="nt-menu-x"
                    data-tip=move || t("notes_menu_close")
                    aria-label=move || t("notes_menu_close")
                    on:mousedown=keep_selection
                    on:click=move |_| on_close.run(())
                >
                    <IconClose />
                </button>
            </div>
            // The two questions that are there from the start, side by side.
            <div class="nt-menu-row">
                {questions
                    .into_iter()
                    .map(|q| {
                        let (action, prompt) = (q.action, q.prompt.clone());
                        view! {
                            <button
                                type="button"
                                class="nt-menu-btn"
                                disabled=move || ed.busy.get()
                                on:mousedown=keep_selection
                                on:click=move |_| run(action, prompt.clone())
                            >
                                {q.label}
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
            <div class="nt-chips">
                {move || match suggestions.get() {
                    None => (0..3)
                        .map(|_| view! { <span class="nt-chip loading" aria-hidden="true"></span> })
                        .collect_view()
                        .into_any(),
                    Some(list) => list
                        .into_iter()
                        .map(|prompt| {
                            let asked = prompt.clone();
                            view! {
                                <button
                                    type="button"
                                    class="nt-chip"
                                    disabled=move || ed.busy.get()
                                    on:mousedown=keep_selection
                                    on:click=move |_| run(AiAction::Custom, Some(asked.clone()))
                                >
                                    {prompt}
                                </button>
                            }
                        })
                        .collect_view()
                        .into_any(),
                }}
            </div>
            <input
                class="nt-menu-input"
                type="text"
                placeholder=move || t("notes_ask_anything")
                aria-label=move || t("notes_ask_anything")
                disabled=move || ed.busy.get()
                prop:value=move || typed.get()
                on:input=move |e| typed.set(event_target_value(&e))
                on:keydown=move |e: ev::KeyboardEvent| {
                    if e.key() == "Enter" && !e.is_composing() {
                        e.prevent_default();
                        let words = typed.get_untracked().trim().to_string();
                        if !words.is_empty() {
                            run(AiAction::Custom, Some(words));
                        }
                    }
                }
            />
            {move || ed.busy.get().then(|| view! {
                <div class="nt-menu-wait" role="status">{t("notes_thinking")}</div>
            })}
        </div>
    }
}

/// Where the menu goes: centred over the selection and kept inside the window
/// by the stylesheet, since only it knows the menu's width in the person's
/// own text size.
fn menu_style(c: &Captured) -> String {
    // Above the selection it hangs from its bottom edge, so it grows upward as
    // the suggestions arrive instead of sliding down over the words.
    let edge = if c.above {
        format!("bottom: calc(100vh - {}px)", c.y)
    } else {
        format!("top: {}px", c.y)
    };
    format!(
        "left: clamp(calc(min(12rem, 46vw) + 8px), {}px, calc(100vw - min(12rem, 46vw) - 8px)); \
         {edge}; max-height: {}px; transform: translateX(-50%);",
        c.x, c.room
    )
}

// ── the page's blocks, their ids, and the model's yellow words ──────────────

/// The page's top-level blocks that have words in them, in order. This is the
/// list the chat's Edit mode shows the model, and the list its changes count in.
fn worded_blocks(doc: &Element) -> Vec<Element> {
    blocks(doc).into_iter().filter(|b| !page_is_blank(b)).collect()
}

fn read_blocks(found: &[Element]) -> Vec<PageBlock> {
    found.iter().map(|b| PageBlock { text: b.text_content().unwrap_or_default() }).collect()
}

/// Every text node under `node`, in the order the words are read.
fn text_nodes(node: &Node, out: &mut Vec<web_sys::Text>) {
    let children = node.child_nodes();
    for i in 0..children.length() {
        let Some(child) = children.item(i) else { continue };
        if child.node_type() == Node::TEXT_NODE {
            if let Ok(text) = child.dyn_into::<web_sys::Text>() {
                out.push(text);
            }
        } else {
            text_nodes(&child, out);
        }
    }
}

/// A block's id, when it has a valid one.
fn pid_of(block: &Element) -> Option<String> {
    block.get_attribute(PID_ATTR).filter(|p| polish::valid_pid(p))
}

/// Give every block of the page an id of its own: the ones without, the ones
/// with a bad one, and the ones that copy another's (pressing Enter in the
/// middle of a paragraph copies its attributes onto the new one). The first holder
/// of an id keeps it. Run before anything is saved or asked of the model.
fn ensure_pids(doc: &Element) {
    let all = blocks(doc);
    let have: Vec<Option<String>> = all.iter().map(|b| b.get_attribute(PID_ATTR)).collect();
    let fixes = polish::fix_pids(&have, crate::local::fresh_id);
    for ((block, had), fix) in all.iter().zip(&have).zip(fixes) {
        if let Some(pid) = fix {
            // An empty block that came with an id and needs another is one the
            // browser made by copying: Enter at the end of a split-off paragraph
            // must not make what is typed next part of the split, to go with it
            // if the split is denied.
            if had.is_some() && page_is_blank(block) {
                let _ = block.remove_attribute(SPLIT_ATTR);
            }
            let _ = block.set_attribute(PID_ATTR, &pid);
        }
    }
}

/// What each block says about splits, for `shared::polish` to group.
fn split_marks(all: &[Element]) -> Vec<SplitMark> {
    all.iter()
        .map(|b| SplitMark {
            pid: pid_of(b),
            from: b.get_attribute(SPLIT_ATTR).filter(|p| polish::valid_pid(p)),
        })
        .collect()
}

/// Is the paragraph any side of a split not yet settled?
fn is_split_part(doc: &Element, block: &Element) -> bool {
    let all = blocks(doc);
    all.iter().position(|b| b == block).is_some_and(|at| polish::in_split(&split_marks(&all), at))
}

/// The block with this id, if the page still has it.
fn block_by_pid(doc: &Element, pid: &str) -> Option<Element> {
    blocks(doc).into_iter().find(|b| b.get_attribute(PID_ATTR).as_deref() == Some(pid))
}

/// The page as a run of the Editor menu reads it, block by block.
fn read_infos(doc: &Element) -> Vec<BlockInfo> {
    let all = blocks(doc);
    let marks = split_marks(&all);
    all.iter()
        .enumerate()
        .map(|(i, b)| BlockInfo {
            tag: b.tag_name().to_lowercase(),
            text: b.text_content().unwrap_or_default(),
            // Any of the model's words in it, or a split: until they are taken or
            // put back, a paragraph is left out of a run, so that edits do not
            // stack.
            pending: has_ai(b) || polish::in_split(&marks, i),
        })
        .collect()
}

/// Is any of the paragraph the model's?
fn has_ai(block: &Element) -> bool {
    block.query_selector("span.ai").ok().flatten().is_some()
}

/// Every stretch of the model's words (yellow) on the page, in order.
fn ai_spans(doc: &Element) -> Vec<Element> {
    elements(doc, "span.ai")
}

/// How much of the page waits for the writer: stretches of the model's words and
/// paragraphs split off another. Above nought the head offers Accept all changes.
fn waiting(doc: &Element) -> usize {
    ai_spans(doc).len() + blocks(doc).iter().filter(|b| b.has_attribute(SPLIT_ATTR)).count()
}

/// Take all the model's words as the writer's own, and every split: Accept all
/// changes. Keeps no version of anything and removes none: the originals stay
/// where they are kept.
fn merge_changes(ed: Ed) {
    let mut n = 0;
    decisions::decide(ed, || n = changes::accept_all(ed));
    if n == 0 {
        return;
    }
    leptos::task::spawn_local(async move { ed.flush().await });
    notify(if n == 1 { t("notes_merged_one") } else { tv("notes_merged", &[("n", &n)]) });
}

// ── tracked changes ─────────────────────────────────────────────────────────
//
// A page made before the Editor wrote yellow ink may hold tracked changes: a
// span of new words that remembers the old, `<span class="chg-KIND" data-was="…">`.
// They are still drawn, and hovering one offers to accept it, to ask for another
// wording, or to put the original back. Nothing makes a new one.

/// The kind of change a span is, if it is one.
fn change_kind(el: &Element) -> Option<EditKind> {
    el.get_attribute("class")?.split_whitespace().find_map(EditKind::from_class)
}

/// A tracked change: a span of a kind that remembers its original.
fn is_change(el: &Element) -> bool {
    el.tag_name().eq_ignore_ascii_case("span")
        && el.has_attribute(WAS_ATTR)
        && change_kind(el).is_some()
}

/// Words that are not the writer's plain text: the model's ink, or a change.
fn is_marked(el: &Element) -> bool {
    el.class_list().contains("ai") || is_change(el)
}

/// The change `node` is somewhere inside, if it is.
fn change_of(doc: &Element, node: &Node) -> Option<Element> {
    let mut here = Some(node.clone());
    while let Some(n) = here {
        if is_doc(doc, &n) {
            return None;
        }
        if let Some(el) = n.dyn_ref::<Element>().filter(|el| is_change(el)) {
            return Some(el.clone());
        }
        here = n.parent_node();
    }
    None
}

/// The text nodes under `node` that are the writer's plain words, in order:
/// those inside the model's ink or a change are left out.
fn plain_text(node: &Node, out: &mut Vec<web_sys::Text>) {
    let children = node.child_nodes();
    for i in 0..children.length() {
        let Some(child) = children.item(i) else { continue };
        if child.node_type() == Node::TEXT_NODE {
            if let Ok(text) = child.dyn_into::<web_sys::Text>() {
                out.push(text);
            }
        } else if !child.dyn_ref::<Element>().is_some_and(is_marked) {
            plain_text(&child, out);
        }
    }
}

// ── the chat's Edit mode ────────────────────────────────────────────────────
//
// The writer says in the chat what to change; the model reads the page and says
// which phrases to replace. Each new wording goes in as the model's yellow ink,
// in place of the phrase, inside its own paragraph, and the paragraph as the
// writer had it is kept first as an `original` version (once for each paragraph,
// however many phrases of it change), so that it can be put back. Only a phrase
// that sits whole in one run of the writer's plain words is replaced: not one
// across a bold or italic edge, and never one inside yellow words or a change.

/// Does `row.was` sit whole in a run of `block`'s plain words?
fn has_phrase(block: &Element, row: &EditRow) -> bool {
    let mut texts = Vec::new();
    plain_text(block, &mut texts);
    texts.iter().any(|t| utf16_span(&t.text_content().unwrap_or_default(), &row.was).is_some())
}

/// Replace the first plain appearance of `row.was` in `block` with the model's
/// `row.now`. Only the words that are new are ink, in colour `hue`: the ones the
/// phrase already had stay the writer's plain words, and the ones that went are
/// gone. False when it is not there as plain words in one piece.
fn put_in_ink(block: &Element, row: &EditRow, hue: u8) -> bool {
    let mut texts = Vec::new();
    plain_text(block, &mut texts);
    for text in texts {
        let words = text.text_content().unwrap_or_default();
        let Some((start, end)) = utf16_span(&words, &row.was) else { continue };
        // Cut the text node in three and put the new wording where the middle was.
        let Ok(middle) = text.split_text(start) else { return false };
        if middle.split_text(end - start).is_err() {
            return false;
        }
        let (fragment, Some(parent)) = (document().create_document_fragment(), middle.parent_node())
        else {
            return false;
        };
        for piece in word_diff(&row.was, &row.now) {
            match piece {
                Piece::Kept(words) => {
                    let _ = fragment.append_child(&document().create_text_node(&words));
                }
                Piece::Added(words) => {
                    let Ok(span) = document().create_element("span") else { return false };
                    span.set_class_name(&ink_class(hue));
                    span.set_text_content(Some(&words));
                    let _ = fragment.append_child(&span);
                }
                Piece::Removed(_) => {}
            }
        }
        return parent.replace_child(&fragment, &middle).is_ok();
    }
    false
}

/// Carry out `rows` on `doc`, the live page or a copy built from a stored body,
/// a paragraph at a time. `read` is the page as it was when the model was asked,
/// which `rows` count in; a paragraph that is no longer what was read is left
/// alone. Returns how many changes went in, and whether one was left out. With
/// `live`, what is kept is also told to the editor, so that its right-click menu
/// can offer the original.
///
/// Saving a copy is the caller's. The order is the Editor menu's: the original
/// is kept before anything is written, and a paragraph whose original could not
/// be kept is not changed.
async fn apply_instructed(
    id: i64,
    doc: &Element,
    read: &[PageBlock],
    rows: &[EditRow],
    live: Option<Ed>,
) -> (usize, bool) {
    ensure_pids(doc);
    let (mut done, mut skipped) = (0, false);
    for (para, para_rows) in polish::rows_by_para(rows) {
        // Found again for every paragraph: the page is live, and the original is
        // kept over the network in between.
        let still = |doc: &Element| {
            worded_blocks(doc)
                .get(para)
                .filter(|b| Some(b.text_content().unwrap_or_default()) == read.get(para).map(|r| r.text.clone()))
                .cloned()
        };
        let Some(block) = still(doc) else {
            skipped = true;
            continue;
        };
        // A paragraph in a split not yet settled is left alone: the original kept
        // under its id is the whole of it from before the cut, and a new one here
        // would take that one's place.
        if is_split_part(doc, &block) {
            skipped = true;
            continue;
        }
        if !para_rows.iter().any(|r| has_phrase(&block, r)) {
            skipped = true;
            continue;
        }
        let Some(pid) = pid_of(&block) else {
            skipped = true;
            continue;
        };
        // Words an earlier edit took out are marked in the page, not part of the
        // writer's paragraph: the original is kept without them, and they are
        // marked again against it afterwards.
        changes::clear_removed(&block);
        let original = canonical_html(&block.inner_html());
        if add_note_version(id, &pid, "original", &original).await.is_err() {
            skipped = true;
            continue;
        }
        let Some(block) = still(doc) else {
            skipped = true;
            continue;
        };
        if let Some(ed) = live {
            let _ = ed.originals.try_update_value(|o| {
                o.insert(pid.clone(), original.clone());
            });
        }
        let before = done;
        // One colour for what the model did to this paragraph, the next one the
        // page has not used.
        let hue = changes::page_hue(doc);
        for row in &para_rows {
            if put_in_ink(&block, row, hue) {
                done += 1;
            } else {
                skipped = true;
            }
        }
        // Adjacent pieces of text, left by cutting, are one again.
        block.normalize();
        // What the paragraph says now is the model's stage of it. A history that
        // cannot be written to does not undo the change: the original is kept.
        if done > before && add_note_version(id, &pid, "ai", &canonical_html(&block.inner_html())).await.is_err() {
            notify(t("notes_hist_ai_unsaved"));
        }
        // On the live page, what went is struck through in red where it stood.
        if done > before && live.is_some() {
            changes::decorate(&block, &original);
        }
    }
    (done, skipped)
}

/// What the chat's edit mode did to a note.
pub struct Instructed {
    pub title: String,
    /// How many changes went into the page.
    pub changes: usize,
    /// One was left out: its paragraph had moved while the model was thinking,
    /// or its phrase was no longer there to be changed.
    pub skipped: bool,
}

/// The editor that has note `id` on screen and has read it in, if there is one.
fn live_editor(id: i64) -> Option<Ed> {
    let (_, ed) = LIVE.with(Cell::get)?;
    (ed.id == id && ed.ready.try_get_untracked() == Some(true)).then_some(ed)
}

/// A copy of a stored body that can be read and changed without a page on
/// screen.
fn detached(body: &str) -> Result<Element, String> {
    let div = document().create_element("div").map_err(|_| t("chat_edit_failed"))?;
    div.set_inner_html(if body.trim().is_empty() { EMPTY_PAGE } else { body });
    Ok(div)
}

/// Change a note as the writer has asked, in words: the model reads one
/// paragraph at a time, with its place in the page and the ends of the two beside
/// it, and says which phrases of that paragraph to replace. Each goes in as
/// yellow ink in place of the phrase, with the paragraph's original kept first,
/// so the writer's own words are a right-click from coming back. One request a
/// paragraph, `POLISH_PARALLEL` at a time, so that a long note costs time and
/// never more than a paragraph of the model's context, and no paragraph is left
/// out for want of room. Goes through the editor if the note is on screen, so
/// what the writer has typed and not yet saved is not lost, and Ctrl+Z takes the
/// whole run back at once; else through the stored body, saved here.
pub async fn instruct_note(id: i64, instruction: &str) -> Result<Instructed, String> {
    let (title, page) = match live_editor(id) {
        Some(ed) => {
            // What is on the page is what is stored, and what the model reads.
            ed.flush().await;
            let doc = ed.doc_el().ok_or_else(|| t("chat_edit_failed"))?;
            let title = ed.title.try_get_untracked().unwrap_or_default();
            (title, read_blocks(&worded_blocks(&doc)))
        }
        None => {
            settled().await;
            let note = get_note(id).await?;
            let doc = detached(&note.body)?;
            (note.title, read_blocks(&worded_blocks(&doc)))
        }
    };
    if page.is_empty() {
        return Err(t("chat_edit_empty_note"));
    }
    // The editor's own run is marked, so that a rewrite from its menu does not
    // start in the middle of this one, and Stop there ends this one too.
    let live = live_editor(id);
    if let Some(ed) = live {
        if ed.run.get_untracked().is_some() {
            return Err(t("chat_edit_busy"));
        }
        let _ = ed.run.try_set(Some((0, page.len())));
        ed.stop.set_value(false);
    }
    let started = live.and_then(decisions::snapshot);
    let run = run_instructed(id, instruction, &page, live).await;
    if let Some(ed) = live {
        let _ = ed.run.try_set(None);
    }
    if let Some(ed) = live_editor(id) {
        decisions::record(ed, started);
    }
    let Run { changes, skipped, answered, error } = run;
    // Nothing came back from any paragraph: say why, rather than "no change".
    if answered == 0 {
        if let Some(e) = error {
            return Err(e);
        }
    }
    Ok(Instructed { title, changes, skipped: skipped || error.is_some() })
}

/// What a run of Edit mode came to.
struct Run {
    changes: usize,
    /// A change was left out, or a paragraph was not answered for.
    skipped: bool,
    /// How many paragraphs the model answered for, with changes or none.
    answered: usize,
    /// The last paragraph's failure, if any.
    error: Option<String>,
}

/// Ask about every paragraph of `page`, and put each answer in as it comes.
async fn run_instructed(id: i64, instruction: &str, page: &[PageBlock], live: Option<Ed>) -> Run {
    let total = page.len();
    let mut calls = futures::stream::iter((0..total).map(|at| async move {
        // Stop ends the asking; the answers already out are still taken.
        if live.is_some_and(|ed| ed.stop.try_get_value() == Some(true)) {
            return None;
        }
        let text = |i: Option<usize>| i.and_then(|i| page.get(i)).map(|b| b.text.as_str()).unwrap_or("");
        let asked = note_instruct_para(
            &page[at].text,
            at,
            total,
            text(at.checked_sub(1)),
            text(at.checked_add(1)),
            instruction,
        )
        .await;
        Some(asked)
    }))
    .buffer_unordered(POLISH_PARALLEL);
    let mut run = Run { changes: 0, skipped: false, answered: 0, error: None };
    let mut done = 0;
    while let Some(asked) = calls.next().await {
        // A note closed while the model read is carried on in its stored body
        // (`put_instructed`); only the progress mark goes with its editor.
        done += 1;
        if let Some(ed) = live {
            let _ = ed.run.try_set(Some((done, total)));
        }
        match asked {
            None => run.skipped = true,
            Some(Err(e)) => {
                run.skipped = true;
                run.error = Some(e);
            }
            Some(Ok(hints)) => {
                run.answered += 1;
                let rows = edit_rows(&hints, page);
                if rows.is_empty() {
                    continue;
                }
                match put_instructed(id, page, &rows).await {
                    Ok((changes, skipped)) => {
                        run.changes += changes;
                        run.skipped |= skipped;
                    }
                    Err(e) => {
                        run.skipped = true;
                        run.error = Some(e);
                    }
                }
            }
        }
    }
    run
}

/// Put one paragraph's changes into the note: through the editor if it is on
/// screen now (the page may have been closed, or opened, while the model read),
/// else into the stored body, saved.
async fn put_instructed(id: i64, page: &[PageBlock], rows: &[EditRow]) -> Result<(usize, bool), String> {
    if let Some(ed) = live_editor(id) {
        if let Some(doc) = ed.doc_el() {
            let (changes, skipped) = apply_instructed(id, &doc, page, rows, Some(ed)).await;
            if changes > 0 {
                ed.touch();
                ed.reposition();
                comments::relayout(ed);
            }
            return Ok((changes, skipped));
        }
    }
    settled().await;
    let note = get_note(id).await?;
    let doc = detached(&note.body)?;
    let (changes, skipped) = apply_instructed(id, &doc, page, rows, None).await;
    if changes > 0 {
        save(id, &note.title, &canonical_html(&doc.inner_html())).await?;
    }
    Ok((changes, skipped))
}

/// The change becomes the writer's own words: they stay, the marking and the
/// original go. That the model wrote them is still remembered (`span.ai-kept`),
/// which the page only tints if the writer asked for that. An old tracked change
/// keeps no such memory.
fn accept_change(span: &Element) {
    let Some(parent) = span.parent_node() else { return };
    let inside_kept = span
        .parent_element()
        .and_then(|p| p.closest("span.ai-kept").ok().flatten())
        .is_some();
    if span.class_list().contains("ai") && !inside_kept {
        // One kept span never holds another.
        for inner in elements(span, "span.ai-kept") {
            unwrap(&inner);
        }
        span.set_class_name("ai-kept");
    } else {
        unwrap(span);
    }
    parent.normalize();
}

/// Take an element away and leave what was in it where it stood.
fn unwrap(el: &Element) {
    let Some(parent) = el.parent_node() else { return };
    while let Some(child) = el.first_child() {
        let _ = parent.insert_before(&child, Some(el));
    }
    el.remove();
}

/// Everything under `root` that `selector` names, in order.
fn elements(root: &Element, selector: &str) -> Vec<Element> {
    let Ok(found) = root.query_selector_all(selector) else { return Vec::new() };
    (0..found.length())
        .filter_map(|i| found.item(i))
        .filter_map(|n| n.dyn_into::<Element>().ok())
        .collect()
}

/// The original goes back where the change is.
fn revert_change(span: &Element) {
    let Some(parent) = span.parent_node() else { return };
    let was = span.get_attribute(WAS_ATTR).unwrap_or_default();
    let _ = parent.replace_child(&document().create_text_node(&was), span);
    parent.normalize();
}

/// How long the pointer rests on a change before its menu comes, and how long
/// the menu stays once the pointer has gone.
const CHANGE_SHOW_MS: i32 = 140;
const CHANGE_HIDE_MS: i32 = 280;
/// Less than this between the top of a change and the top of the window, and its
/// menu goes below it instead of above.
const CHANGE_ROOM: f64 = 150.0;

/// The change the pointer is on, with where its menu goes: viewport
/// coordinates, and whether it sits above the words.
#[derive(Clone)]
struct Hovered {
    span: SendWrapper<Element>,
    kind: EditKind,
    x: f64,
    y: f64,
    above: bool,
}

impl Hovered {
    fn of(span: &Element, pointer_x: f64) -> Option<Hovered> {
        // Dealt with, or typed over, while the pointer was getting here.
        let kind = change_kind(span).filter(|_| is_change(span) && span.is_connected())?;
        let r = span.get_bounding_client_rect();
        let above = r.top() > CHANGE_ROOM;
        Some(Hovered {
            span: SendWrapper::new(span.clone()),
            kind,
            x: pointer_x.clamp(r.left(), r.right()),
            y: if above { r.top() - 6.0 } else { r.bottom() + 6.0 },
            above,
        })
    }

    fn is(&self, span: &Element) -> bool {
        let mine: &Node = &self.span;
        mine.is_same_node(Some(span))
    }
}

/// Where a change's menu goes: centred on the pointer, kept inside the window.
fn change_style(c: &Hovered) -> String {
    let shift = if c.above { "-100%" } else { "0" };
    format!(
        "left: clamp(calc(min(11rem, 46vw) + 8px), {}px, calc(100vw - min(11rem, 46vw) - 8px)); \
         top: {}px; transform: translate(-50%, {shift});",
        c.x, c.y
    )
}

/// What can be done about a tracked change: take it, ask for another, or put
/// the writer's own words back.
#[component]
fn ChangeMenu(
    ed: Ed,
    at: Hovered,
    on_keep: Callback<()>,
    on_leave: Callback<()>,
    on_close: Callback<()>,
) -> impl IntoView {
    let style = change_style(&at);
    let kind = at.kind;
    let was = clip(&at.span.get_attribute(WAS_ATTR).unwrap_or_default(), 90);
    let at = StoredValue::new(at);
    let span = move || at.with_value(|h| (*h.span).clone());

    let accept = move |_| {
        decisions::decide(ed, || {
            accept_change(&span());
            ed.touch();
        });
        ed.reposition();
        on_close.run(());
    };
    let revert = move |_| {
        decisions::decide(ed, || {
            revert_change(&span());
            ed.touch();
        });
        ed.reposition();
        on_close.run(());
    };
    let other = move |_| {
        if ed.busy.get_untracked() {
            return;
        }
        let (span, Some(doc)) = (span(), ed.doc_el()) else { return };
        let was = span.get_attribute(WAS_ATTR).unwrap_or_default();
        let now = span.text_content().unwrap_or_default();
        let (before, after) =
            top_block(&doc, &span).map(|b| continue_context(&doc, &b)).unwrap_or_default();
        ed.busy.set(true);
        leptos::task::spawn_local(async move {
            let got = note_edit_other(kind, &was, &now, &before, &after).await;
            let _ = ed.busy.try_set(false);
            match got {
                Ok(text) => {
                    // The change may have been dealt with while the model thought.
                    if ed.doc_el().is_some_and(|d| holds(&d, &span)) && is_change(&span) {
                        span.set_text_content(Some(&text));
                        ed.touch();
                        ed.reposition();
                        on_close.try_run(());
                    }
                }
                Err(e) => warn(e),
            }
        });
    };

    view! {
        <div
            class="nt-menu nt-change-menu"
            role="menu"
            style=style
            on:mouseenter=move |_| on_keep.run(())
            on:mouseleave=move |_| on_leave.run(())
            // The page keeps its caret and selection while a button is pressed.
            on:mousedown=move |e: ev::MouseEvent| e.prevent_default()
        >
            <div class="nt-change-head">
                <span class=format!("nt-kind {}", kind.class()) data-tip=move || t(kind.tip_key())>
                    {move || t(kind.label_key())}
                </span>
                <span class="nt-change-was">
                    {move || t("notes_change_was")} " “" {was.clone()} "”"
                </span>
            </div>
            <div class="nt-menu-row">
                <button type="button" class="nt-menu-btn" role="menuitem" on:click=accept>
                    {move || t("notes_change_accept")}
                </button>
                <button
                    type="button"
                    class="nt-menu-btn"
                    role="menuitem"
                    disabled=move || ed.busy.get()
                    on:click=other
                >
                    {move || t("notes_change_other")}
                </button>
                <button type="button" class="nt-menu-btn" role="menuitem" on:click=revert>
                    {move || t("notes_change_revert")}
                </button>
            </div>
            {move || ed.busy.get().then(|| view! {
                <div class="nt-menu-wait" role="status">{t("notes_thinking")}</div>
            })}
        </div>
    }
}

// ── the page, as the browser holds it ───────────────────────────────────────

fn html_doc() -> Option<web_sys::HtmlDocument> {
    document().dyn_into().ok()
}

/// One of the browser's own editing commands, applied to the selection.
fn command(name: &str, value: Option<&str>) -> bool {
    let Some(d) = html_doc() else { return false };
    let done = match value {
        Some(v) => d.exec_command_with_show_ui_and_value(name, false, v),
        None => d.exec_command(name),
    };
    done.unwrap_or(false)
}

fn command_on(name: &str) -> bool {
    html_doc().and_then(|d| d.query_command_state(name).ok()).unwrap_or(false)
}

fn selection() -> Option<web_sys::Selection> {
    window().get_selection().ok().flatten()
}

/// What a selection or a range reads as, in the browser's own words.
fn text_of(thing: &JsValue) -> String {
    let object: &js_sys::Object = thing.unchecked_ref();
    String::from(object.to_string())
}

fn holds(doc: &Element, node: &Node) -> bool {
    doc.contains(Some(node))
}

fn is_doc(doc: &Element, node: &Node) -> bool {
    let doc: &Node = doc;
    doc == node
}

fn page_is_blank(doc: &Element) -> bool {
    doc.text_content().unwrap_or_default().trim().is_empty()
}

fn is_blank_paragraph(el: &Element) -> bool {
    el.tag_name().eq_ignore_ascii_case("p") && page_is_blank(el)
}

/// The page's paragraphs: whatever sits directly in it, headings and quotes
/// included.
fn blocks(doc: &Element) -> Vec<Element> {
    let mut out = Vec::new();
    let mut next = doc.first_element_child();
    while let Some(el) = next {
        next = el.next_element_sibling();
        out.push(el);
    }
    out
}

/// Every paragraph the selection touches, or the one the caret is in.
fn selected_blocks(doc: &Element) -> Vec<Element> {
    let all = blocks(doc);
    let span = selection()
        .filter(|s| s.range_count() > 0)
        .and_then(|s| s.get_range_at(0).ok())
        .and_then(|r| {
            let (start, end) = (r.start_container().ok()?, r.end_container().ok()?);
            if !holds(doc, &start) || !holds(doc, &end) {
                return None;
            }
            let first = block_at(doc, &all, &start, r.start_offset().ok()?, false)?;
            let last = block_at(doc, &all, &end, r.end_offset().ok()?, true)?;
            let (a, b) = (all.iter().position(|x| *x == first)?, all.iter().position(|x| *x == last)?);
            Some((a.min(b), a.max(b)))
        });
    match span {
        Some((a, b)) => all[a..=b].to_vec(),
        None => caret_block(doc).into_iter().collect(),
    }
}

/// The paragraph `node` is somewhere inside.
fn top_block(doc: &Element, node: &Node) -> Option<Element> {
    let doc: &Node = doc;
    let mut here = node.clone();
    loop {
        let parent = here.parent_node()?;
        if &parent == doc {
            return here.dyn_into::<Element>().ok();
        }
        here = parent;
    }
}

/// The paragraph a boundary point of a selection falls in. A point on the
/// page itself sits between paragraphs; an end belongs to the one before it.
fn block_at(doc: &Element, all: &[Element], node: &Node, offset: u32, is_end: bool) -> Option<Element> {
    if is_doc(doc, node) {
        let index = if is_end { offset.saturating_sub(1) } else { offset } as usize;
        return all.get(index.min(all.len().saturating_sub(1))).cloned();
    }
    top_block(doc, node)
}

fn block_under(all: &[Element], y: f64) -> Option<Element> {
    all.iter().rev().find(|b| b.get_bounding_client_rect().top() <= y).cloned()
}

fn caret_block(doc: &Element) -> Option<Element> {
    let sel = selection()?;
    let node = sel.focus_node()?;
    if !holds(doc, &node) {
        return None;
    }
    block_at(doc, &blocks(doc), &node, sel.focus_offset(), false)
}

/// The paragraph the Continue button belongs to: the one under the pointer,
/// else the one holding the caret, else the last.
fn active_block(doc: &Element, hover_y: Option<f64>) -> Option<Element> {
    let all = blocks(doc);
    hover_y
        .and_then(|y| block_under(&all, y))
        .or_else(|| caret_block(doc))
        .or_else(|| all.last().cloned())
}

/// Where the last word of `block` ends, in the window: the right edge of its
/// last letter, and the top and height of the line it is on. None for a block
/// with no words in it.
fn end_of_words(block: &Element) -> Option<(f64, f64, f64)> {
    let mut texts = Vec::new();
    text_nodes(block, &mut texts);
    let last = texts
        .into_iter()
        .rev()
        .find(|t| !t.text_content().unwrap_or_default().trim().is_empty())?;
    let words = last.text_content().unwrap_or_default();
    // Not past the space the caret may have left at the end, nor beyond a
    // letter that is not there.
    let end = js_sys::JsString::from(words.trim_end()).length();
    if end == 0 {
        return None;
    }
    let range = document().create_range().ok()?;
    range.set_start(&last, end - 1).ok()?;
    range.set_end(&last, end).ok()?;
    let r = range.get_bounding_client_rect();
    (r.height() > 0.0).then(|| (r.right(), r.top(), r.height()))
}

/// The words before the end of `active`, and the words after it, each as
/// paragraphs separated by a blank line.
fn continue_context(doc: &Element, active: &Element) -> (String, String) {
    let all = blocks(doc);
    let text = |b: &Element| b.text_content().unwrap_or_default();
    let at = all.iter().position(|b| b == active).map_or(all.len(), |i| i + 1);
    let (head, tail) = all.split_at(at);
    (
        join_blocks(&head.iter().map(text).collect::<Vec<_>>()),
        join_blocks(&tail.iter().map(text).collect::<Vec<_>>()),
    )
}

/// Is something on the page selected?
fn has_selection_in(doc: &Element) -> bool {
    let Some(sel) = selection() else { return false };
    !sel.is_collapsed() && sel.anchor_node().is_some_and(|n| holds(doc, &n))
}

/// Read the selection, if there is one on the page, with its surroundings.
fn capture_selection(doc: &Element) -> Option<Captured> {
    let sel = selection()?;
    if sel.is_collapsed() || sel.range_count() == 0 {
        return None;
    }
    let range = sel.get_range_at(0).ok()?;
    let (start, end) = (range.start_container().ok()?, range.end_container().ok()?);
    if !holds(doc, &start) || !holds(doc, &end) {
        return None;
    }
    let (start_at, end_at) = (range.start_offset().ok()?, range.end_offset().ok()?);
    let text = text_of(&sel).trim().to_string();
    if text.is_empty() {
        return None;
    }
    let all = blocks(doc);
    let first = block_at(doc, &all, &start, start_at, false)?;
    let last = block_at(doc, &all, &end, end_at, true)?;
    let first_i = all.iter().position(|b| *b == first)?;
    let last_i = all.iter().position(|b| *b == last)?;
    let words = |b: &Element| b.text_content().unwrap_or_default();

    let mut before: Vec<String> = all[..first_i].iter().map(words).collect();
    before.push(partial(&first, &start, start_at, true));
    let mut after = vec![partial(&last, &end, end_at, false)];
    after.extend(all[last_i + 1..].iter().map(words));

    // Anchored on the selection's own box, above it when there is room.
    let rect = range.get_bounding_client_rect();
    let height = window().inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
    // The side with the room for it, above by preference. What does not fit is
    // scrolled inside the menu (its `max-height`), never drawn off the window.
    let room_above = rect.top() - 8.0;
    let room_below = height - rect.bottom() - 8.0;
    let top_side = room_above >= MENU_ROOM || room_above >= room_below;
    let best = if top_side { room_above } else { room_below };
    let (above, y, room) = if best >= MENU_MIN {
        if top_side {
            (true, rect.top() - 8.0, room_above)
        } else {
            (false, rect.bottom() + 8.0, room_below)
        }
    } else {
        // A selection that fills the window leaves no side to stand on: the
        // menu goes over its lower part, kept in view.
        let y = (rect.bottom() + 8.0).clamp(8.0, (height - MENU_MIN - 8.0).max(8.0));
        (false, y, (height - y - 8.0).max(MENU_MIN))
    };
    Some(Captured {
        text,
        before: join_blocks(&before),
        after: join_blocks(&after),
        context: words(&last),
        block: SendWrapper::new(last),
        x: rect.left() + rect.width() / 2.0,
        y,
        above,
        room,
        rect_top: rect.top(),
        rect_bottom: rect.bottom(),
    })
}

/// The part of `block`'s text before a point inside it, or after it. A point
/// that is not inside the block is on the page itself, between paragraphs, and
/// cuts nothing.
fn partial(block: &Element, node: &Node, offset: u32, before_point: bool) -> String {
    if !holds(block, node) {
        return String::new();
    }
    let Ok(range) = document().create_range() else { return String::new() };
    if range.select_node_contents(block).is_err() {
        return String::new();
    }
    let moved = if before_point { range.set_end(node, offset) } else { range.set_start(node, offset) };
    if moved.is_err() {
        return String::new();
    }
    text_of(&range)
}

/// Put the caret at the start of `el`, with the page focused.
fn caret_into(doc: &Element, el: &Element) {
    if let Some(page) = doc.dyn_ref::<web_sys::HtmlElement>() {
        let _ = page.focus();
    }
    let (Some(sel), Ok(range)) = (selection(), document().create_range()) else { return };
    let _ = range.select_node_contents(el);
    range.collapse_with_to_start(true);
    let _ = sel.remove_all_ranges();
    let _ = sel.add_range(&range);
}

/// The model's ink, or words of its that were accepted: neither takes in what
/// the writer types.
fn is_tinted(el: &Element) -> bool {
    el.class_list().contains("ai") || el.class_list().contains("ai-kept")
}

/// Does anything but empty text sit beside `node`, on the side asked about?
fn has_neighbour(node: &Node, before: bool) -> bool {
    let step = |n: &Node| if before { n.previous_sibling() } else { n.next_sibling() };
    let mut next = step(node);
    while let Some(n) = next {
        if n.node_type() != Node::TEXT_NODE || !n.text_content().unwrap_or_default().is_empty() {
            return true;
        }
        next = step(&n);
    }
    false
}

/// Words typed inside AI ink, or inside words of the model's already accepted,
/// are the writer's, so they are lifted out of every such span round where they
/// landed: after it when they were typed at its end, before it at its start,
/// between its two halves otherwise. Emphasis and underlining stay with them.
///
/// Done after the fact, from the text node the browser typed into, because
/// the browser decides for itself which side of a span's edge a new letter
/// goes, and that decision cannot be steered from outside.
fn claim_typing(e: &web_sys::InputEvent, doc: &Element) {
    if e.input_type() != "insertText" || e.is_composing() {
        return;
    }
    let Some(typed) = e.data().filter(|d| !d.is_empty()) else { return };
    let Some(sel) = selection() else { return };
    if !sel.is_collapsed() {
        return;
    }
    let Some(text) = sel.anchor_node().and_then(|n| n.dyn_into::<web_sys::Text>().ok()) else {
        return;
    };
    // The elements round the typed words, innermost first, as far out as the
    // last one that must not hold them.
    let mut chain = Vec::new();
    let mut here = text.parent_element();
    while let Some(el) = here.filter(|el| holds(doc, el) && !is_doc(doc, el)) {
        here = el.parent_element();
        chain.push(el);
    }
    let Some(outermost) = chain.iter().rposition(|el| is_marked(el) || is_tinted(el)) else {
        return;
    };
    chain.truncate(outermost + 1);

    // Offsets are in UTF-16 units, so the arithmetic is done in them.
    let whole = js_sys::JsString::from(text.text_content().unwrap_or_default());
    let at = sel.anchor_offset();
    let n = u32::try_from(typed.encode_utf16().count()).unwrap_or(0);
    if n == 0 || at < n || at > whole.length() {
        return;
    }
    let slice = |a: u32, b: u32| String::from(whole.substring(a, b));
    if slice(at - n, at) != typed {
        return;
    }
    let (head, tail) = (slice(0, at - n), slice(at, whole.length()));
    // Typed in the middle of a change, it is part of the change. The span is
    // not cut in two: each half would carry the same original.
    if let Some(change) = chain.iter().position(is_change) {
        let mut inner: Node = text.clone().into();
        let (mut before, mut after) = (!head.is_empty(), !tail.is_empty());
        for el in &chain[..=change] {
            before |= has_neighbour(&inner, true);
            after |= has_neighbour(&inner, false);
            inner = el.clone().into();
        }
        if before && after {
            return;
        }
    }

    // The typed words get a node of their own, then are lifted a level at a time.
    let Some(parent) = text.parent_node() else { return };
    let words = document().create_text_node(&typed);
    let _ = parent.insert_before(&words, text.next_sibling().as_ref());
    if !tail.is_empty() {
        let rest = document().create_text_node(&tail);
        let _ = parent.insert_before(&rest, words.next_sibling().as_ref());
    }
    if head.is_empty() {
        let _ = parent.remove_child(&text);
    } else {
        text.set_text_content(Some(&head));
    }
    let mut node: Node = words.clone().into();
    for el in &chain {
        let Some(outer) = el.parent_node() else { break };
        let (before, after) = (has_neighbour(&node, true), has_neighbour(&node, false));
        if before && after {
            // The element is cut in two, and the words go in the cut.
            let Ok(rest) = el.clone_node_with_deep(false) else { break };
            while let Some(sibling) = node.next_sibling() {
                let _ = rest.append_child(&sibling);
            }
            let _ = outer.insert_before(&rest, el.next_sibling().as_ref());
            let _ = outer.insert_before(&node, Some(&rest));
        } else if after {
            let _ = outer.insert_before(&node, Some(el));
        } else {
            let _ = outer.insert_before(&node, el.next_sibling().as_ref());
        }
        if !is_tinted(el) && !is_change(el) {
            if let Ok(wrapper) = el.clone_node_with_deep(false) {
                let _ = outer.insert_before(&wrapper, Some(&node));
                let _ = wrapper.append_child(&node);
                node = wrapper;
            }
        }
        if el.first_element_child().is_none() && el.text_content().unwrap_or_default().is_empty() {
            el.remove();
        }
    }
    if let Ok(range) = document().create_range() {
        let _ = range.set_start(&words, n);
        range.collapse_with_to_start(true);
        let _ = sel.remove_all_ranges();
        let _ = sel.add_range(&range);
    }
}

/// Keep the page made of paragraphs. Emptied of everything it is given its
/// empty paragraph back, and words typed straight onto it are wrapped.
fn keep_blocks(doc: &Element) {
    let inner = doc.inner_html();
    if inner.is_empty() || inner == "<br>" {
        doc.set_inner_html(EMPTY_PAGE);
        if let Some(first) = doc.first_element_child() {
            caret_into(doc, &first);
        }
        return;
    }
    let children = doc.child_nodes();
    let bare = (0..children.length()).filter_map(|i| children.item(i)).any(|n| {
        n.node_type() == Node::TEXT_NODE && !n.text_content().unwrap_or_default().trim().is_empty()
    });
    if bare {
        command("formatBlock", Some("<p>"));
    }
}
