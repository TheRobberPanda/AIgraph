//! Notes: a small rich-text editor, and the page of the Simple layout that sets
//! it beside the list.
//!
//! The window opens here. A note is a short document the writer shapes by
//! hand; the model can add to it, and everything it adds is set in its own
//! colour and typeface (`span.ai`) so the page always shows who wrote what.
//! The model inserts — after the paragraph it was asked about — and does not
//! replace a word the writer put down, with one exception: the Editor. Its
//! proposals are listed in a window, and only the ones the writer ticks go into
//! the text, each as a tracked change (`span.chg-KIND`, the original kept in
//! `data-was`) coloured by what it is for. Hovering one offers to accept it,
//! to ask for another, or to put the original back; until then the writer's
//! words are one click from returning. To drop what the model wrote the writer
//! deletes it, like any other text.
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

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use send_wrapper::SendWrapper;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, Node};

use crate::components::kit::Sheet;
use crate::icons::{IconChats, IconClose, IconPencil, IconPlus, IconSliders};
use crate::local::{on_cleanup, listen_dom, sleep};
use crate::on_bus;
use crate::shared::escape::use_escape_layer;
use crate::shared::i18n::{t, tv};
use crate::shared::notes::{
    ai_html, canonical_html, clip, create_note, edit_rows, get_note, is_strong, join_blocks,
    list_notes, mark_fresh, note_ai, note_edit_other, note_edits, note_instruct, note_simplify,
    note_styles, note_suggest_prompts, paste_html, quality_score, quality_tip, save_note, style_rows,
    take_fresh, utf16_span, AiAction, EditHint, EditKind, EditRow, NoteChange, NoteSummary, StyleBlock,
    StyleRole, StyleRow, NOTE_CHANGED, WAS_ATTR,
};
use crate::shared::notice::{notify, warn};

/// How long after the last keystroke the note is written.
const AUTOSAVE_MS: i32 = 800;
/// What an empty page holds, so there is a paragraph to put a caret in.
const EMPTY_PAGE: &str = "<p><br></p>";
/// The paragraph that is left for the writer after what the model wrote. It
/// is found again by this mark and the mark removed; the backend never sees it.
const FRESH: &str = "<p data-nt-fresh=\"\"><br></p>";
/// What the floating menu takes of the window, for placing it clear of the
/// selection it belongs to.
const MENU_ROOM: f64 = 230.0;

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
            if let Some(first) = got.ok().and_then(|l| l.into_iter().next()) {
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
    block: Block,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Block {
    #[default]
    Text,
    Title,
    Heading,
    Quote,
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
    /// Where the Continue button hangs, in the page's own coordinates.
    cont: RwSignal<Option<(f64, f64)>>,
    /// One request to the model at a time, from either the button or the menu.
    busy: RwSignal<bool>,
    snap: StoredValue<Snap>,
    /// The paragraph the Continue button hangs under.
    active: StoredValue<Option<SendWrapper<Element>>>,
    /// Where the pointer is, vertically, while it is over the page.
    hover_y: StoredValue<Option<f64>>,
    /// The last selection made inside the page. The title takes the browser's
    /// one selection when it is clicked, and a toolbar button pressed from
    /// there should still know what it was for.
    saved: StoredValue<Option<SendWrapper<web_sys::Range>>>,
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
        // A page with no words on it is an empty body, not a bare paragraph.
        let blank = page_is_blank(&doc);
        let body = if blank { String::new() } else { canonical_html(&doc.inner_html()) };
        let _ = self.blank.try_set(blank);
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
        self.take_back_selection();
        // Quote is a switch: the same press puts the paragraph back.
        let tag = if tag == "blockquote" && self.marks.get_untracked().block == Block::Quote {
            "p"
        } else {
            tag
        };
        command("formatBlock", Some(&format!("<{tag}>")));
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
            block: match block.tag_name().to_lowercase().as_str() {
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

    /// Put the Continue button under the paragraph that is "active": the one
    /// under the pointer, else the one the caret is in, else the last.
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
            active_block(&doc, hover).map(|block| {
                let (b, p) = (block.get_bounding_client_rect(), page.get_bounding_client_rect());
                (block, (b.left() - p.left(), b.bottom() - p.top()))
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
        let Some(doc) = self.doc_el() else { return };
        let html = ai_html(text);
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
        self.reposition();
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
    let from_chat = RwSignal::new(false);
    let load_error = RwSignal::new(None::<String>);
    let menu = RwSignal::new(None::<Captured>);
    // The model's rating of the page and its reason, once the list has given one.
    let quality = RwSignal::new(None::<(f64, String)>);
    // The Editor's window, which the toolbar opens.
    let editing = RwSignal::new(false);
    // The Editor's window again, asked to simplify the wording a paragraph at a time.
    let simplifying = RwSignal::new(false);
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
    // button was placed for the old wrapping. The browser may still deliver a
    // notification after this page has gone, so the callback is made inert by a
    // flag rather than dropped.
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
                let _ = from_chat.try_set(note.source_session_id.is_some());
                let _ = quality.try_set(note.quality.map(|q| (q, note.quality_why.clone())));
                let _ = ed.blank.try_set(page_is_blank(&el));
                ed.snap.try_update_value(|s| {
                    s.body = if page_is_blank(&el) { String::new() } else { canonical_html(&el.inner_html()) };
                    s.dirty = false;
                });
                // Enter in the page starts a `<p>`, not the browser's `<div>`.
                command("defaultParagraphSeparator", Some("p"));
                let _ = ed.ready.try_set(true);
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

    // Renamed from the list while this page is open: take it as it now is, or
    // the next save would write the old title back over it.
    on_bus!(NOTE_CHANGED, move |done: NoteChange| match done {
        NoteChange::Renamed(renamed, title) if renamed == id => {
            let _ = ed.title.try_set(title);
        }
        // Rated from the list: only the rating is taken, never the body, which
        // the page holds and may have changed.
        NoteChange::Rated => leptos::task::spawn_local(async move {
            if let Ok(note) = get_note(id).await {
                let _ = quality.try_set(note.quality.map(|q| (q, note.quality_why)));
            }
        }),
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
        if menu.with_untracked(Option::is_some) && !ed.busy.get_untracked() {
            // Clicking into the menu's own box takes the selection, and the
            // menu must stay for that.
            let in_menu = document()
                .active_element()
                .is_some_and(|a| a.closest(".nt-menu").ok().flatten().is_some());
            if !in_menu && !has_selection_in(&doc) {
                menu.set(None);
            }
        }
    });

    let check_selection = move || {
        let Some(doc) = ed.doc_el() else { return };
        let Some(now) = capture_selection(&doc) else { return };
        if menu.with_untracked(|m| m.as_ref().is_some_and(|m| m.same_as(&now))) {
            return;
        }
        menu.set(Some(now));
    };
    let close_menu = Callback::new(move |()| menu.set(None));

    let on_continue = move || {
        if ed.busy.get_untracked() || !ed.ready.get_untracked() {
            return;
        }
        let Some(doc) = ed.doc_el() else { return };
        // The paragraph the button is shown under, not whatever is active now.
        let shown = ed
            .active
            .get_value()
            .map(|b| (*b).clone())
            .filter(|b| holds(&doc, b) && !is_doc(&doc, b));
        let Some(block) = shown.or_else(|| active_block(&doc, None)) else { return };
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
    let show_continue = Memo::new(move |_| ed.cont.get().is_some() && menu.get().is_none());

    let open_editor = move |_| {
        if ed.ready.get_untracked() {
            editing.set(true);
        }
    };
    let open_simplifier = move |_| {
        if ed.ready.get_untracked() {
            simplifying.set(true);
        }
    };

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

    view! {
        <div class="nt-editor">
            <div class="nt-ed-head">
                <input
                    class="nt-title"
                    type="text"
                    node_ref=title_ref
                    placeholder=move || t("notes_untitled")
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
                {move || quality.get().map(|(q, why)| view! {
                    <span
                        class=if is_strong(Some(q)) { "nt-quality strong" } else { "nt-quality" }
                        data-tip=quality_tip(q, &why, &t("notes_rate_strong"))
                    >
                        {quality_score(q)}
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
            </div>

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
                <span class="nt-tool-grow"></span>
                <button
                    type="button"
                    class="nt-tool"
                    data-tip=move || t("notes_editor_tip")
                    disabled=move || !ed.ready.get()
                    on:click=open_editor
                >
                    <IconSliders />
                    {move || t("notes_editor")}
                </button>
                <button
                    type="button"
                    class="nt-tool"
                    data-tip=move || t("notes_simplify_tip")
                    disabled=move || !ed.ready.get()
                    on:click=open_simplifier
                >
                    <IconPencil />
                    {move || t("notes_simplify")}
                </button>
            </div>

            {move || load_error.get().map(|e| view! {
                <p class="nt-load-error" role="alert">{t("notes_load_failed")} " " {e}</p>
            })}

            <div
                class="nt-scroll"
                on:mouseup=move |_| check_selection()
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
                on:scroll=move |_| {
                    // A menu fixed to the window would be left behind by the
                    // text it belongs to.
                    if menu.with_untracked(Option::is_some) && !ed.busy.get_untracked() {
                        menu.set(None);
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
                            // A page made of a conversation shows the model's turns
                            // in yellow: that page is mostly the model's words.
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
                        contenteditable=move || if ed.ready.get() { "true" } else { "false" }
                        spellcheck="true"
                        role="textbox"
                        aria-multiline="true"
                        aria-label=move || t("notes_doc_label")
                        data-placeholder=move || t("notes_placeholder")
                        on:input=move |e: ev::Event| {
                            let Some(el) = ed.doc_el() else { return };
                            if let Some(typed) = e.dyn_ref::<web_sys::InputEvent>() {
                                claim_typing(typed, &el);
                            }
                            keep_blocks(&el);
                            // Typing brings attention to the caret, not the pointer.
                            ed.hover_y.set_value(None);
                            if change.with_untracked(Option::is_some) {
                                close_change.run(());
                            }
                            ed.touch();
                            ed.reposition();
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
                            // Only the words: a page copied from the web
                            // brings its styles along, and none of them are
                            // in the subset a note is kept in.
                            e.prevent_default();
                            let text = e
                                .clipboard_data()
                                .and_then(|d| d.get_data("text/plain").ok())
                                .unwrap_or_default();
                            let html = paste_html(&text);
                            if !html.is_empty() {
                                command("insertHTML", Some(&html));
                                ed.touch();
                            }
                        }
                    ></div>
                    <Show when=move || show_continue.get()>
                        <button
                            type="button"
                            class="nt-continue"
                            style=move || {
                                let (x, y) = ed.cont.get().unwrap_or_default();
                                format!("left: {x}px; top: {y}px;")
                            }
                            disabled=move || ed.busy.get()
                            data-tip=move || t("notes_continue_tip")
                            on:mousedown=keep_selection
                            on:click=move |_| on_continue()
                        >
                            <IconPencil />
                            {move || if ed.busy.get() { t("notes_thinking") } else { t("notes_continue") }}
                        </button>
                    </Show>
                </div>
            </div>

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

            {move || editing.get().then(|| view! {
                <EditorSheet ed=ed simplify=false on_close=Callback::new(move |()| editing.set(false)) />
            })}
            {move || simplifying.get().then(|| view! {
                <EditorSheet ed=ed simplify=true on_close=Callback::new(move |()| simplifying.set(false)) />
            })}
        </div>
    }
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
    /// Viewport coordinates of the menu's anchor, and whether it sits above it.
    x: f64,
    y: f64,
    above: bool,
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
    let quote = clip(&cap.text.split_whitespace().collect::<Vec<_>>().join(" "), 70);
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
            <div class="nt-menu-quote">"“" {quote} "”"</div>
            <div class="nt-menu-row">
                <button
                    type="button"
                    class="nt-menu-btn"
                    disabled=move || ed.busy.get()
                    on:mousedown=keep_selection
                    on:click=move |_| run(AiAction::Ask, None)
                >
                    {move || t("notes_ask_me")}
                </button>
                <button
                    type="button"
                    class="nt-menu-btn"
                    disabled=move || ed.busy.get()
                    on:mousedown=keep_selection
                    on:click=move |_| run(AiAction::Reorganise, None)
                >
                    {move || t("notes_reorganise")}
                </button>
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
    let shift = if c.above { "-100%" } else { "0" };
    format!(
        "left: clamp(calc(min(12rem, 46vw) + 8px), {}px, calc(100vw - min(12rem, 46vw) - 8px)); \
         top: {}px; transform: translate(-50%, {shift});",
        c.x, c.y
    )
}

// ── styles ──────────────────────────────────────────────────────────────────
//
// The model proposes how the page should look; the writer picks which of it to
// take. Only the look moves: a block's kind and which phrases are in italics.
// The words are never touched, and a paragraph that is not what was read (the
// writer typed with the window open) is left alone.

/// The page's top-level blocks that have words in them, in order. This is the
/// list the model is shown and the list its answers count in.
fn worded_blocks(doc: &Element) -> Vec<Element> {
    blocks(doc).into_iter().filter(|b| !page_is_blank(b)).collect()
}

fn read_blocks(found: &[Element]) -> Vec<StyleBlock> {
    found
        .iter()
        .map(|b| StyleBlock {
            text: b.text_content().unwrap_or_default(),
            role: StyleRole::of_tag(&b.tag_name()),
        })
        .collect()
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

/// A range over `start..end` of `block`'s words, counted in the UTF-16 units
/// the browser counts in, however many text nodes they are spread over.
fn range_over(block: &Element, start: u32, end: u32) -> Option<web_sys::Range> {
    let range = document().create_range().ok()?;
    let mut texts = Vec::new();
    text_nodes(block, &mut texts);
    let (mut seen, mut begun) = (0u32, false);
    for text in texts {
        let len = text.length();
        if !begun && start < seen + len {
            range.set_start(&text, start - seen).ok()?;
            begun = true;
        }
        if begun && end <= seen + len {
            range.set_end(&text, end - seen).ok()?;
            return Some(range);
        }
        seen += len;
    }
    None
}

/// Is `node` somewhere inside italic words of the page?
fn inside_italic(doc: &Element, node: &Node) -> bool {
    let mut here = Some(node.clone());
    while let Some(n) = here {
        if is_doc(doc, &n) {
            return false;
        }
        if n.dyn_ref::<Element>().is_some_and(|e| matches!(e.tag_name().as_str(), "EM" | "I")) {
            return true;
        }
        here = n.parent_node();
    }
    false
}

/// Set the first appearance of `phrase` in `block` in italics, by the same
/// command the toolbar's button uses. False when it is not there, or is
/// already italic: the command is a switch, and a second press would take the
/// italics off again.
fn italicise(ed: Ed, doc: &Element, block: &Element, phrase: &str) -> bool {
    let text = block.text_content().unwrap_or_default();
    let Some(at) = text.find(phrase) else { return false };
    let start = u32::try_from(text[..at].encode_utf16().count()).unwrap_or(0);
    let end = start + u32::try_from(phrase.encode_utf16().count()).unwrap_or(0);
    let Some(range) = range_over(block, start, end) else { return false };
    if range.common_ancestor_container().ok().is_some_and(|n| inside_italic(doc, &n)) {
        return false;
    }
    // Focus first: it can move the selection, and the selection is the point.
    ed.focus_doc();
    let Some(sel) = selection() else { return false };
    let _ = sel.remove_all_ranges();
    if sel.add_range(&range).is_err() {
        return false;
    }
    // "On" only when all of the selection already is.
    if command_on("italic") {
        return false;
    }
    command("italic", None)
}

/// Carry out `rows` on the live page. `read` is the page as it was when the
/// model was asked, which `rows` count in. Returns how many things changed,
/// and whether a paragraph was skipped because it is no longer what was read.
fn apply_styles(ed: Ed, read: &[StyleBlock], rows: &[StyleRow]) -> (usize, bool) {
    let Some(doc) = ed.doc_el() else { return (0, false) };
    let (mut changes, mut skipped) = (0, false);
    for row in rows {
        // Found again for every row: giving a block another kind replaces its
        // element, and the words are the only thing that stays the same.
        let found = |doc: &Element| worded_blocks(doc).get(row.para).cloned();
        let Some(block) = found(&doc) else {
            skipped = true;
            continue;
        };
        let was = read.get(row.para).map(|b| b.text.as_str());
        if was != block.text_content().as_deref() {
            skipped = true;
            continue;
        }
        if let Some(role) = row.role.filter(|r| StyleRole::of_tag(&block.tag_name()) != Some(*r)) {
            caret_into(&doc, &block);
            command("formatBlock", Some(&format!("<{}>", role.tag())));
            let now = found(&doc).and_then(|b| StyleRole::of_tag(&b.tag_name()));
            if now == Some(role) {
                changes += 1;
            }
        }
        let Some(block) = found(&doc) else { continue };
        for phrase in &row.italic {
            if italicise(ed, &doc, &block, phrase) {
                changes += 1;
            }
        }
    }
    if changes > 0 {
        if let Some(sel) = selection() {
            let _ = sel.collapse_to_end();
        }
        ed.touch();
        ed.refresh_marks();
        ed.reposition();
    }
    (changes, skipped)
}

fn role_name(role: StyleRole) -> String {
    t(match role {
        StyleRole::Title => "notes_style_title",
        StyleRole::Heading => "notes_style_heading",
        StyleRole::Quote => "notes_style_quote",
        StyleRole::Text => "notes_style_text",
    })
}

// ── the Editor: tracked changes ─────────────────────────────────────────────
//
// What the writer ticks in the Editor's window goes into the page as a span of
// the new words that remembers the old: `<span class="chg-KIND" data-was="…">`.
// Only a phrase that sits whole inside one plain run of text is changed, so
// that putting the original back restores exactly what was there, and nothing
// that is the model's ink or another change is ever written over.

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

/// Replace the first plain appearance of `row.was` in `block` with a tracked
/// change holding `row.now`. False when it is not there as plain words in one
/// piece, which is when it is across a bold or italic edge, or inside the
/// model's ink or another change.
fn track_change(block: &Element, row: &EditRow) -> bool {
    let mut texts = Vec::new();
    plain_text(block, &mut texts);
    for text in texts {
        let words = text.text_content().unwrap_or_default();
        let Some((start, end)) = utf16_span(&words, &row.was) else { continue };
        // Cut the text node in three and put the change where the middle was.
        let Ok(middle) = text.split_text(start) else { return false };
        if middle.split_text(end - start).is_err() {
            return false;
        }
        let (Ok(span), Some(parent)) = (document().create_element("span"), middle.parent_node())
        else {
            return false;
        };
        span.set_class_name(row.kind.class());
        let _ = span.set_attribute(WAS_ATTR, &row.was);
        span.set_text_content(Some(&row.now));
        return parent.replace_child(&span, &middle).is_ok();
    }
    false
}

/// Put the ticked `rows` into the live page as tracked changes. `read` is the
/// page as it was when the model was asked, which `rows` count in. Returns how
/// many went in, and whether one was left out because its paragraph is no
/// longer what was read, or its phrase is no longer there to be changed.
fn apply_edits(ed: Ed, read: &[StyleBlock], rows: &[EditRow]) -> (usize, bool) {
    let Some(doc) = ed.doc_el() else { return (0, false) };
    let (done, skipped) = apply_edits_to(&doc, read, rows);
    if done > 0 {
        ed.touch();
        ed.reposition();
    }
    (done, skipped)
}

/// [`apply_edits`] on any page element, the live one or a copy built from a
/// stored body, and nothing more: saving what it changed is the caller's.
fn apply_edits_to(doc: &Element, read: &[StyleBlock], rows: &[EditRow]) -> (usize, bool) {
    let page = worded_blocks(doc);
    // Judged before the first change, which changes its own paragraph's words.
    let unchanged: Vec<bool> = page
        .iter()
        .enumerate()
        .map(|(i, b)| read.get(i).map(|r| r.text.as_str()) == b.text_content().as_deref())
        .collect();
    let (mut done, mut skipped) = (0, false);
    for row in rows {
        let block = page.get(row.para).filter(|_| unchanged.get(row.para) == Some(&true));
        match block {
            Some(block) if track_change(block, row) => done += 1,
            _ => skipped = true,
        }
    }
    if done > 0 {
        // Adjacent pieces of text, left by cutting, are one again.
        for block in &page {
            block.normalize();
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

/// Change a note as the writer has asked, in words: the model reads the page
/// and says which phrases to replace, and each goes in as a tracked change
/// (`polish`), so the writer's own words are one click from coming back. Goes
/// through the editor if the note is on screen, so what the writer has typed
/// and not yet saved is not lost; else through the stored body, saved here.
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
    let texts: Vec<String> = page.iter().map(|b| b.text.clone()).collect();
    let rows = edit_rows(&note_instruct(&texts, instruction).await?, &page);
    if rows.is_empty() {
        return Ok(Instructed { title, changes: 0, skipped: false });
    }
    // The page may have been closed, or opened, while the model thought: go by
    // what is on screen now.
    if let Some(ed) = live_editor(id) {
        let (changes, skipped) = apply_edits(ed, &page, &rows);
        return Ok(Instructed { title, changes, skipped });
    }
    settled().await;
    let note = get_note(id).await?;
    let doc = detached(&note.body)?;
    let (changes, skipped) = apply_edits_to(&doc, &page, &rows);
    if changes > 0 {
        let body = canonical_html(&doc.inner_html());
        save(id, &note.title, &body).await?;
    }
    Ok(Instructed { title: note.title, changes, skipped })
}

/// The change becomes the writer's own words: they stay, the marking and the
/// original go.
fn accept_change(span: &Element) {
    let Some(parent) = span.parent_node() else { return };
    while let Some(child) = span.first_child() {
        let _ = parent.insert_before(&child, Some(span));
    }
    span.remove();
    parent.normalize();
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
        accept_change(&span());
        ed.touch();
        ed.reposition();
        on_close.run(());
    };
    let revert = move |_| {
        revert_change(&span());
        ed.touch();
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

/// What the last Apply did, in words.
fn applied_said(n: usize, skipped: bool) -> String {
    let said = match n {
        0 => t("notes_styles_applied_none"),
        1 => t("notes_styles_applied_one"),
        n => tv("notes_styles_applied", &[("n", &n)]),
    };
    if skipped { format!("{said}. {}", t("notes_styles_page_moved")) } else { said }
}

/// A row of the Editor's wording list: the phrase, what would replace it, and
/// what the change is for.
fn edit_row_view(row: EditRow, chosen: RwSignal<HashSet<usize>>) -> impl IntoView {
    let (id, kind) = (row.id, row.kind);
    view! {
        <li class="nt-style-row">
            <label class="nt-style-pick">
                <input
                    type="checkbox"
                    prop:checked=move || chosen.with(|c| c.contains(&id))
                    on:change=move |e| {
                        let on = event_target_checked(&e);
                        chosen.update(|c| {
                            if on {
                                c.insert(id);
                            } else {
                                c.remove(&id);
                            }
                        });
                    }
                />
                <span class="nt-edit-text">
                    <span class="nt-edit-was">{row.was}</span>
                    <span class="nt-edit-arrow" aria-hidden="true">"→"</span>
                    <span class="nt-edit-now">{row.now}</span>
                </span>
            </label>
            <span class="nt-style-chips">
                <span class=format!("nt-kind {}", kind.class()) data-tip=move || t(kind.tip_key())>
                    {move || t(kind.label_key())}
                </span>
            </span>
        </li>
    }
}

/// A row of the Editor's look list: a paragraph, and what is proposed for it.
fn look_row_view(row: StyleRow, chosen: RwSignal<HashSet<usize>>) -> impl IntoView {
    let para = row.para;
    view! {
        <li class="nt-style-row">
            <label class="nt-style-pick">
                <input
                    type="checkbox"
                    prop:checked=move || chosen.with(|c| c.contains(&para))
                    on:change=move |e| {
                        let on = event_target_checked(&e);
                        chosen.update(|c| {
                            if on {
                                c.insert(para);
                            } else {
                                c.remove(&para);
                            }
                        });
                    }
                />
                <span class="nt-style-text">{row.excerpt}</span>
            </label>
            <span class="nt-style-chips">
                {row.role.map(|r| view! { <span class="nt-role">{role_name(r)}</span> })}
                {row
                    .italic
                    .into_iter()
                    .map(|phrase| view! {
                        <span class="nt-italic" data-tip=t("notes_styles_italic")>{phrase}</span>
                    })
                    .collect_view()}
            </span>
        </li>
    }
}

/// How many paragraphs are with the model at once when a page is simplified. A
/// local model takes them in turn anyway; a hosted one takes a few together.
const SIMPLIFY_AT_ONCE: usize = 3;

/// Ask for plainer wording, one call for each paragraph with words in it, and
/// give the proposals in page order. `on_step` is told how many calls are done.
/// `None` when `alive` says the window has gone, with the calls still out
/// dropped; else the proposals and the last error, if any call failed.
async fn simplify_page(
    page: &[StyleBlock],
    alive: impl Fn() -> bool,
    on_step: impl Fn(usize, usize),
) -> Option<(Vec<EditHint>, Option<String>)> {
    use futures::StreamExt;
    let todo: Vec<(usize, String)> = page
        .iter()
        .enumerate()
        .filter(|(_, b)| !b.text.trim().is_empty())
        .map(|(i, b)| (i, b.text.clone()))
        .collect();
    let total = todo.len();
    on_step(0, total);
    let mut calls = futures::stream::iter(todo.into_iter().map(|(i, text)| async move {
        note_simplify(i, &text).await
    }))
    .buffer_unordered(SIMPLIFY_AT_ONCE);
    let (mut hints, mut failed, mut done) = (Vec::new(), None, 0);
    while let Some(got) = calls.next().await {
        if !alive() {
            return None;
        }
        match got {
            Ok(h) => hints.extend(h),
            Err(e) => failed = Some(e),
        }
        done += 1;
        on_step(done, total);
    }
    // Calls finish in any order; the list reads in the page's.
    hints.sort_by_key(|h: &EditHint| {
        (h.para, page.get(h.para).and_then(|b| b.text.find(&h.was)))
    });
    Some((hints, failed))
}

/// The Editor's window: what the model would change to make the page fit to
/// publish, the words first and then how it looks, each with a tick, and the
/// button that puts the ticked ones into the page. With `simplify` it asks for
/// something else: plainer wording, a paragraph at a time, and no look.
#[component]
fn EditorSheet(ed: Ed, simplify: bool, on_close: Callback<()>) -> impl IntoView {
    // `None` while the model is reading.
    let words = RwSignal::new(None::<Vec<EditRow>>);
    let looks = RwSignal::new(None::<Vec<StyleRow>>);
    // Paragraphs simplified so far, and how many there are, while that goes on.
    let progress = RwSignal::new(None::<(usize, usize)>);
    let words_on = RwSignal::new(HashSet::<usize>::new());
    let looks_on = RwSignal::new(HashSet::<usize>::new());
    // How many things the last Apply did, and whether it skipped any.
    let done = RwSignal::new(None::<(usize, bool)>);
    // The page as it was read, which both lists count in.
    let read = StoredValue::new(Vec::<StyleBlock>::new());

    leptos::task::spawn_local(async move {
        // What is on the page is what is stored, and what the model reads.
        ed.flush().await;
        let Some(doc) = ed.doc_el() else { return };
        let page = read_blocks(&worded_blocks(&doc));
        if page.is_empty() {
            let _ = words.try_set(Some(Vec::new()));
            let _ = looks.try_set(Some(Vec::new()));
            return;
        }
        if simplify {
            let _ = looks.try_set(Some(Vec::new()));
            let got = simplify_page(
                &page,
                || words.try_with_untracked(|_| ()).is_some(),
                |done, total| {
                    let _ = progress.try_set(Some((done, total)));
                },
            )
            .await;
            // The window was closed meanwhile.
            let Some((hints, failed)) = got else { return };
            if let Some(e) = failed {
                warn(e);
                if hints.is_empty() {
                    on_close.try_run(());
                    return;
                }
            }
            let rows = edit_rows(&hints, &page);
            let _ = words_on.try_set(rows.iter().map(|r| r.id).collect());
            let _ = read.try_set_value(page);
            let _ = progress.try_set(None);
            let _ = words.try_set(Some(rows));
            return;
        }
        let texts: Vec<String> = page.iter().map(|b| b.text.clone()).collect();
        // Two questions about two things, asked together.
        let (edited, styled) = futures::join!(note_edits(&texts), note_styles(&texts));
        if let (Err(e), Err(_)) = (&edited, &styled) {
            warn(e.clone());
            on_close.try_run(());
            return;
        }
        let proposed_words = match edited {
            Ok(hints) => edit_rows(&hints, &page),
            Err(e) => {
                warn(e);
                Vec::new()
            }
        };
        let proposed_looks = styled.map(|h| style_rows(&h, &page)).unwrap_or_default();
        let _ = words_on.try_set(proposed_words.iter().map(|r| r.id).collect());
        let _ = looks_on.try_set(proposed_looks.iter().map(|r| r.para).collect());
        let _ = read.try_set_value(page);
        let _ = words.try_set(Some(proposed_words));
        let _ = looks.try_set(Some(proposed_looks));
    });

    let apply = move |_| {
        let page = read.get_value();
        let picked_words: Vec<EditRow> = words.with_untracked(|all| {
            all.iter()
                .flatten()
                .filter(|r| words_on.with_untracked(|on| on.contains(&r.id)))
                .cloned()
                .collect()
        });
        let picked_looks: Vec<StyleRow> = looks.with_untracked(|all| {
            all.iter()
                .flatten()
                .filter(|r| looks_on.with_untracked(|on| on.contains(&r.para)))
                .cloned()
                .collect()
        });
        // The look first: a block of another kind, or a phrase in italics, moves
        // no word, so the wording is still where the model read it afterwards.
        let (styled, styles_moved) = apply_styles(ed, &page, &picked_looks);
        let (edited, words_moved) = apply_edits(ed, &page, &picked_words);
        let (n, skipped) = (styled + edited, styles_moved || words_moved);
        if n > 0 && !skipped {
            // Closed, to leave the changes in the page to be looked at.
            notify(applied_said(n, false));
            on_close.run(());
        } else {
            done.set(Some((n, skipped)));
        }
    };
    let loading = move || words.with(Option::is_none) || looks.with(Option::is_none);
    let nothing_to_do = move || {
        words.with(|w| w.as_ref().is_some_and(Vec::is_empty))
            && looks.with(|l| l.as_ref().is_some_and(Vec::is_empty))
    };
    let nothing_ticked = move || words_on.with(HashSet::is_empty) && looks_on.with(HashSet::is_empty);

    view! {
        <Sheet on_close=on_close class="nt-sheet">
            <div class="sheet-head">
                <h2 class="sheet-title">
                    {move || t(if simplify { "notes_simplify_title" } else { "notes_editor_title" })}
                </h2>
                <button class="icon-btn" data-tip=move || t("close") on:click=move |_| on_close.run(())>
                    <IconClose />
                </button>
            </div>
            <div class="nt-sheet-body">
                {move || {
                    if loading() {
                        let said = match progress.get() {
                            Some((done, total)) => {
                                tv("notes_simplify_progress", &[("done", &done), ("total", &total)])
                            }
                            None => t("notes_styles_loading"),
                        };
                        return view! { <p class="nt-wait" role="status">{said}</p> }.into_any();
                    }
                    if nothing_to_do() {
                        return view! { <p class="nt-wait">{t("notes_styles_none")}</p> }.into_any();
                    }
                    let (w, l) = (words.get().unwrap_or_default(), looks.get().unwrap_or_default());
                    view! {
                        {(!w.is_empty()).then(|| view! {
                            <h3 class="nt-read-label">{t("notes_editor_words")}</h3>
                            <p class="nt-hint">
                                {t(if simplify { "notes_simplify_hint" } else { "notes_editor_hint" })}
                            </p>
                            <ul class="nt-styles-list">
                                {w.into_iter().map(|row| edit_row_view(row, words_on)).collect_view()}
                            </ul>
                        })}
                        {(!l.is_empty()).then(|| view! {
                            <h3 class="nt-read-label">{t("notes_editor_look")}</h3>
                            <p class="nt-hint">{t("notes_styles_hint")}</p>
                            <ul class="nt-styles-list">
                                {l.into_iter().map(|row| look_row_view(row, looks_on)).collect_view()}
                            </ul>
                        })}
                    }
                    .into_any()
                }}
            </div>
            <div class="nt-sheet-foot">
                <span class="nt-sheet-note" role="status">
                    {move || done.get().map(|(n, skipped)| applied_said(n, skipped))}
                </span>
                <button
                    type="button"
                    class="btn"
                    disabled=move || loading() || nothing_to_do() || nothing_ticked()
                    on:click=apply
                >
                    {move || t("notes_styles_apply")}
                </button>
                <button type="button" class="btn" on:click=move |_| on_close.run(())>
                    {move || t("notes_styles_close")}
                </button>
            </div>
        </Sheet>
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
    let above = rect.top() >= MENU_ROOM;
    let y = if above {
        (rect.top() - 8.0).min(height - 8.0)
    } else {
        (rect.bottom() + 8.0).min(height - MENU_ROOM)
    };
    Some(Captured {
        text,
        before: join_blocks(&before),
        after: join_blocks(&after),
        context: words(&last),
        block: SendWrapper::new(last),
        x: rect.left() + rect.width() / 2.0,
        y: y.max(8.0),
        above,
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

/// Words typed inside AI ink are the writer's, so they are lifted out of the
/// span they landed in: after it when they were typed at its end, before it
/// at its start, between its two halves otherwise.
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
    let Some(span) = text.parent_element().filter(|p| is_marked(p) && holds(doc, p)) else {
        return;
    };
    let Some(parent) = span.parent_node() else { return };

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
    let words = document().create_text_node(&typed);
    let at_end = tail.is_empty() && text.next_sibling().is_none();
    let at_start = head.is_empty() && text.previous_sibling().is_none();
    // Typed in the middle of a change, it is part of the change. The span is
    // not cut in two: each half would carry the same original.
    if !at_end && !at_start && is_change(&span) {
        return;
    }

    if at_end {
        text.set_text_content(Some(&head));
        let _ = parent.insert_before(&words, span.next_sibling().as_ref());
    } else if at_start {
        text.set_text_content(Some(&tail));
        let _ = parent.insert_before(&words, Some(&span));
    } else {
        // The span is cut in two, and the typing goes in the cut.
        let Ok(rest) = span.clone_node_with_deep(false) else { return };
        text.set_text_content(Some(&head));
        if !tail.is_empty() {
            let _ = rest.append_child(&document().create_text_node(&tail));
        }
        while let Some(sibling) = text.next_sibling() {
            let _ = rest.append_child(&sibling);
        }
        let _ = parent.insert_before(&rest, span.next_sibling().as_ref());
        let _ = parent.insert_before(&words, Some(&rest));
    }
    if span.text_content().unwrap_or_default().is_empty() {
        span.remove();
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
