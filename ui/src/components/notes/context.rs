//! The page's own right-click menu, in place of the webview's.
//!
//! Replacing that one means bringing what the writer would miss from it: the
//! spelling suggestions (`spell_suggest`; the red underline itself is still the
//! webview's), cut, copy and paste. On a change by the model it also offers to
//! accept or deny that one change (`changes.rs`); on a split paragraph the same
//! two buttons act on the whole split. It is offered inside `.nt-doc` only;
//! everywhere else keeps the menu it had.

use leptos::portal::Portal;
use leptos::prelude::*;
use leptos::{ev, html};
use send_wrapper::SendWrapper;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Element, Node, Range};

use super::changes::{accept_one, change_under, deny_one, leaves};
use super::decisions::decide;
use super::{command, has_selection_in, holds, insert_pasted, pid_of, selection, text_of, top_block, Ed};
use crate::icons::{IconCheck, IconClose, IconCopy, IconCut, IconPaste};
use crate::local::{frame, listen_capture, listen_dom};
use crate::shared::escape::use_escape_layer;
use crate::shared::i18n::t;
use crate::shared::notes::{spell_suggest, word_at};
use crate::shared::notice::warn;

/// How near the window's edge the menu may come.
const MARGIN: f64 = 8.0;

/// What a right-click on the page was on, and so what the menu offers.
#[derive(Clone)]
pub(super) struct Context {
    /// The pointer, in the window.
    x: f64,
    y: f64,
    /// The word under it.
    word: Option<SendWrapper<Range>>,
    /// The change by the model under it.
    change: Option<SendWrapper<Element>>,
    /// The paragraph cannot be written in just now: only copying is offered.
    read_only: bool,
}

/// Take a right-click on the page: set the selection as the click means it, and
/// say what the menu is for.
pub(super) fn at_click(ed: Ed, doc: &Element, node: &Node, x: f64, y: f64) -> Context {
    let read_only = read_only(ed, top_block(doc, node).as_ref());
    let caret = caret_at(x, y).filter(|(n, _)| holds(doc, n));
    if !selected_at(doc, x, y) {
        // As a click would have: the keyboard goes to the page, the caret to
        // the point.
        ed.focus_doc();
        if let (Some(sel), Some((n, at))) = (selection(), &caret) {
            let _ = sel.collapse_with_offset(Some(n), *at);
        }
    }
    let word = caret
        .filter(|_| !read_only)
        .and_then(|(n, at)| word_under(doc, &n, at, x, y))
        .map(SendWrapper::new);
    let change = change_under(doc, node).filter(|_| !read_only).map(SendWrapper::new);
    Context { x, y, word, change, read_only }
}

/// Not read in yet, being rewritten, or shown as it was before an edit.
fn read_only(ed: Ed, block: Option<&Element>) -> bool {
    if !ed.ready.get_untracked() {
        return true;
    }
    let Some((block, pid)) = block.and_then(|b| Some((b, pid_of(b)?))) else { return false };
    ed.working.with_untracked(|w| w.contains(&pid))
        || (ed.before.with_untracked(|b| b.contains(&pid))
            && block.query_selector("span.ai").ok().flatten().is_some())
}

/// The place in the text under a point, as the browser would put a caret.
/// Reached for by name: web-sys does not declare it.
fn caret_at(x: f64, y: f64) -> Option<(Node, u32)> {
    let page = JsValue::from(document());
    let find = js_sys::Reflect::get(&page, &"caretRangeFromPoint".into())
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;
    let range = find.call2(&page, &x.into(), &y.into()).ok()?.dyn_into::<Range>().ok()?;
    Some((range.start_container().ok()?, range.start_offset().ok()?))
}

/// Is the point inside one of the boxes the range is drawn in?
fn covers(range: &Range, x: f64, y: f64) -> bool {
    let Some(rects) = range.get_client_rects() else { return false };
    (0..rects.length())
        .filter_map(|i| rects.item(i))
        .any(|r| x >= r.left() && x <= r.right() && y >= r.top() && y <= r.bottom())
}

/// Is the point on words that are already selected? Then they stay selected.
fn selected_at(doc: &Element, x: f64, y: f64) -> bool {
    selection()
        .filter(|s| !s.is_collapsed() && s.range_count() > 0)
        .and_then(|s| s.get_range_at(0).ok())
        .filter(|r| r.common_ancestor_container().is_ok_and(|n| holds(doc, &n)))
        .is_some_and(|r| covers(&r, x, y))
}

/// The word the point is on, as a range over it. Read across the paragraph's
/// formatting, so that a half-bold word is still one word.
fn word_under(doc: &Element, node: &Node, at: u32, x: f64, y: f64) -> Option<Range> {
    let block = top_block(doc, node)?;
    let mut parts = Vec::new();
    leaves(&block, &mut parts);
    // Where each stretch of text starts, a line break counting as one unit.
    let mut whole = String::new();
    let mut starts = Vec::with_capacity(parts.len());
    let mut units = 0u32;
    for part in &parts {
        let text = match part.node_type() {
            Node::TEXT_NODE => part.text_content().unwrap_or_default(),
            _ => "\n".to_string(),
        };
        starts.push(units);
        units += text.encode_utf16().count() as u32;
        whole.push_str(&text);
    }
    let here = parts.iter().position(|p| p.is_same_node(Some(node)))?;
    let (from, to) = word_at(&whole, starts[here] + at)?;
    let first = starts.iter().rposition(|&s| s <= from)?;
    let last = starts.iter().rposition(|&s| s < to)?;
    let range = document().create_range().ok()?;
    range.set_start(&parts[first], from - starts[first]).ok()?;
    range.set_end(&parts[last], to - starts[last]).ok()?;
    // The nearest letter is not the same as a letter that was clicked.
    covers(&range, x, y).then_some(range)
}

fn select(range: &Range) {
    if let Some(sel) = selection() {
        let _ = sel.remove_all_ranges();
        let _ = sel.add_range(range);
    }
}

/// Put a suggestion where the word is, through the browser's own editing so
/// that undo takes it back.
fn replace(ed: Ed, word: &Range, was: &str, with: &str) {
    let Some(doc) = ed.doc_el() else { return };
    // The page may have moved on while the menu was open.
    let there = word.common_ancestor_container().is_ok_and(|n| holds(&doc, &n));
    if !there || text_of(word) != was {
        return;
    }
    ed.focus_doc();
    select(&word.clone_range());
    command("insertText", Some(with));
    ed.touch();
}

/// Paste the clipboard's words, as Ctrl+V would.
fn paste(ed: Ed) {
    let Some(range) = selection().and_then(|s| s.get_range_at(0).ok()).map(|r| r.clone_range())
    else {
        return;
    };
    // Not every webview has a clipboard to ask, and asking a missing one throws.
    let navigator = window().navigator();
    let offered = js_sys::Reflect::get(&navigator, &"clipboard".into())
        .is_ok_and(|c| !c.is_undefined() && !c.is_null());
    if !offered {
        warn(t("notes_paste_failed"));
        return;
    }
    let reading = navigator.clipboard().read_text();
    leptos::task::spawn_local(async move {
        let Some(text) = JsFuture::from(reading).await.ok().and_then(|v| v.as_string()) else {
            warn(t("notes_paste_failed"));
            return;
        };
        // The note may have been left while the clipboard answered.
        let Some(doc) = ed.doc_el() else { return };
        if !range.common_ancestor_container().is_ok_and(|n| holds(&doc, &n)) {
            return;
        }
        ed.focus_doc();
        select(&range);
        insert_pasted(ed, &text);
    });
}

/// The menu, at the pointer and kept inside the window.
#[component]
pub(super) fn ContextBox(ed: Ed, at: Context, on_close: Callback<()>) -> impl IntoView {
    let node = NodeRef::<html::Div>::new();
    // The suggestions, once the word is known to be misspelled.
    let spelled = RwSignal::new(None::<Vec<String>>);
    let has_selection = move || ed.doc_el().is_some_and(|d| has_selection_in(&d));
    let selected = RwSignal::new(has_selection());
    let page: web_sys::EventTarget = document().into();
    listen_dom(&page, "selectionchange", None, move |_| {
        let _ = selected.try_set(has_selection());
    });

    // The menu does not wait for the spelling: the rows come when they come.
    let was = at.word.as_ref().map(|w| text_of(w)).unwrap_or_default();
    if let Some(word) = at.word.clone() {
        let asked = was.clone();
        leptos::task::spawn_local(async move {
            let Ok(Some(found)) = spell_suggest(&asked).await else { return };
            // A reply to a menu that has closed is nobody's.
            if spelled.try_set(Some(found)).is_some() {
                return;
            }
            // With nothing selected, the misspelled word is what is meant.
            if selection().is_some_and(|s| s.is_collapsed()) {
                select(&word.clone_range());
            }
        });
    }

    // Placed from its own measured box, and again once suggestions have made it
    // taller.
    let (x, y) = (at.x, at.y);
    let pos = RwSignal::new((x, y));
    Effect::new(move |_| {
        spelled.track();
        if node.get().is_none() {
            return;
        }
        frame(move || {
            let Some(el) = node.try_get_untracked().flatten() else { return };
            let r = el.get_bounding_client_rect();
            let size = |v: Result<JsValue, JsValue>| v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
            let (wide, high) = (size(window().inner_width()), size(window().inner_height()));
            let _ = pos.try_set((
                x.min(wide - r.width() - MARGIN).max(MARGIN),
                y.min(high - r.height() - MARGIN).max(MARGIN),
            ));
        });
    });

    use_escape_layer(move || on_close.run(()));
    listen_capture(&page, "mousedown", move |e| {
        let target = e.target().and_then(|t| t.dyn_into::<Node>().ok());
        let inside = node.try_get_untracked().flatten().is_some_and(|n| n.contains(target.as_ref()));
        if !inside {
            on_close.run(());
        }
    });
    // Only a scroll that moves the page moves what the menu belongs to.
    listen_capture(&page, "scroll", move |e| {
        let target = e.target().and_then(|t| t.dyn_into::<Node>().ok());
        if target.zip(ed.doc_el()).is_some_and(|(t, doc)| t.contains(Some(&doc))) {
            on_close.run(());
        }
    });
    // Typed under the menu: what it was offered for has changed.
    listen_capture(&page, "input", move |_| on_close.run(()));
    let win: web_sys::EventTarget = window().into();
    listen_dom(&win, "blur", None, move |_| on_close.run(()));

    let word = StoredValue::new(at.word);
    let was = StoredValue::new(was);
    let change = StoredValue::new(at.change);
    let read_only = at.read_only;

    view! {
        <Portal>
            <div
                class="nt-ctx"
                role="menu"
                node_ref=node
                aria-label=move || t("notes_ctx_label")
                style=move || {
                    let (left, top) = pos.get();
                    format!("left: {left}px; top: {top}px;")
                }
                // The page keeps its selection while the menu is pressed.
                on:mousedown=|e: ev::MouseEvent| e.prevent_default()
                on:contextmenu=|e: ev::MouseEvent| e.prevent_default()
            >
                {move || spelled.get().map(|found| view! {
                    <div class="nt-ctx-group nt-ctx-spell">
                        {found.is_empty().then(|| view! {
                            <button type="button" class="nt-ctx-item" role="menuitem" disabled=true>
                                {t("notes_no_suggestions")}
                            </button>
                        })}
                        {found.into_iter().map(|suggestion| {
                            let with = suggestion.clone();
                            view! {
                                <button
                                    type="button"
                                    class="nt-ctx-item"
                                    role="menuitem"
                                    on:click=move |_| {
                                        if let Some(word) = word.get_value() {
                                            replace(ed, &word, &was.get_value(), &with);
                                        }
                                        on_close.run(());
                                    }
                                >
                                    {suggestion}
                                </button>
                            }
                        }).collect_view()}
                    </div>
                })}
                {change.with_value(Option::is_some).then(|| view! {
                    <div class="nt-ctx-group nt-ctx-change">
                        <button
                            type="button"
                            class="nt-chg-btn yes"
                            role="menuitem"
                            data-tip=move || t("notes_edit_accept")
                            aria-label=move || t("notes_edit_accept")
                            on:click=move |_| {
                                if let Some(el) = change.get_value() {
                                    decide(ed, || accept_one(ed, &el));
                                }
                                on_close.run(());
                            }
                        >
                            <IconCheck />
                        </button>
                        <button
                            type="button"
                            class="nt-chg-btn no"
                            role="menuitem"
                            data-tip=move || t("notes_edit_deny")
                            aria-label=move || t("notes_edit_deny")
                            on:click=move |_| {
                                if let Some(el) = change.get_value() {
                                    decide(ed, || deny_one(ed, &el));
                                }
                                on_close.run(());
                            }
                        >
                            <IconClose />
                        </button>
                    </div>
                })}
                <div class="nt-ctx-group nt-ctx-row">
                    {(!read_only).then(|| view! {
                        <button
                            type="button"
                            class="nt-ctx-btn"
                            role="menuitem"
                            data-tip=move || t("notes_ctx_cut")
                            aria-label=move || t("notes_ctx_cut")
                            disabled=move || !selected.get()
                            on:click=move |_| {
                                command("cut", None);
                                on_close.run(());
                            }
                        >
                            <IconCut />
                        </button>
                    })}
                    <button
                        type="button"
                        class="nt-ctx-btn"
                        role="menuitem"
                        data-tip=move || t("notes_ctx_copy")
                        aria-label=move || t("notes_ctx_copy")
                        disabled=move || !selected.get()
                        on:click=move |_| {
                            command("copy", None);
                            on_close.run(());
                        }
                    >
                        <IconCopy />
                    </button>
                    {(!read_only).then(|| view! {
                        <button
                            type="button"
                            class="nt-ctx-btn"
                            role="menuitem"
                            data-tip=move || t("notes_ctx_paste")
                            aria-label=move || t("notes_ctx_paste")
                            on:click=move |_| {
                                paste(ed);
                                on_close.run(());
                            }
                        >
                            <IconPaste />
                        </button>
                    })}
                </div>
            </div>
        </Portal>
    }
}
