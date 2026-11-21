//! Notes: a small rich-text editor, and the page of the Simple layout that sets
//! it beside the list.
//!
//! The window opens here. A note is a short document the writer shapes by
//! hand; the model can add to it, and everything it adds is set in its own
//! colour and typeface (`span.ai`) so the page always shows who wrote what.
//! The model only ever inserts — after the paragraph it was asked about —
//! and never replaces a word the writer put down. To drop what it wrote the
//! writer deletes it, like any other text.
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
use std::rc::Rc;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use send_wrapper::SendWrapper;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, Node};

use crate::icons::{IconArchive, IconChats, IconPencil, IconPlus, IconReturn};
use crate::local::{listen_dom, on_cleanup, sleep};
use crate::on_bus;
use crate::shared::escape::use_escape_layer;
use crate::shared::i18n::t;
use crate::shared::notes::{
    ai_html, archive_note, canonical_html, clip, create_note, get_note, join_blocks, list_notes,
    mark_fresh, note_ai, note_suggest_prompts, paste_html, save_note, take_fresh, AiAction,
    NoteChange, NoteSummary, NOTE_CHANGED,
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
    // The note on the page was set aside: it has left, so the next one opens.
    let gone = Callback::new(move |id: i64| {
        if open_note.get_untracked() == Some(id) {
            open_note.set(None);
        }
    });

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
                        <Editor id=id fresh=take_fresh(id) on_gone=gone />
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
    /// The note was set aside, and so has no page to show any more.
    on_gone: Callback<i64>,
) -> impl IntoView {
    let title_ref = NodeRef::<html::Input>::new();
    let archived = RwSignal::new(false);
    let from_chat = RwSignal::new(false);
    let load_error = RwSignal::new(None::<String>);
    let menu = RwSignal::new(None::<Captured>);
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
                let _ = archived.try_set(note.archived);
                let _ = from_chat.try_set(note.source_session_id.is_some());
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

    // Renamed or set aside from the list while this page is open: take it as
    // it now is, or the next save would write the old title back over it.
    on_bus!(NOTE_CHANGED, move |change: NoteChange| match change {
        NoteChange::Renamed(renamed, title) if renamed == id => {
            let _ = ed.title.try_set(title);
        }
        NoteChange::Archived(archived_id, now) if archived_id == id => {
            let _ = archived.try_set(now);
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

    let archive_toggle = move |_| {
        let put_away = !archived.get_untracked();
        leptos::task::spawn_local(async move {
            ed.flush().await;
            match archive_note(id, put_away).await {
                // Setting a note aside moves on to the next one; putting one
                // back leaves it where it is, now among the current ones.
                Ok(()) => {
                    let _ = archived.try_set(put_away);
                    if put_away {
                        on_gone.try_run(id);
                    }
                }
                Err(e) => warn(e),
            }
        });
    };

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
                    disabled=move || !ed.ready.get()
                    on:click=archive_toggle
                >
                    {move || if archived.get() {
                        view! { <IconReturn /> }.into_any()
                    } else {
                        view! { <IconArchive /> }.into_any()
                    }}
                    {move || if archived.get() { t("notes_put_back") } else { t("notes_aside") }}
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
                    ed.reposition();
                }
            >
                <div class="nt-page" node_ref=page>
                    <div
                        class=move || if ed.blank.get() { "nt-doc blank" } else { "nt-doc" }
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
                            ed.touch();
                            ed.reposition();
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
    let Some(span) = text
        .parent_element()
        .filter(|p| p.class_list().contains("ai") && holds(doc, p))
    else {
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
