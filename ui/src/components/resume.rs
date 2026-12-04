//! Picking up after a sudden closure.
//!
//! The window writes down, as it goes, what was on screen: the places and where
//! they sat, the note that was open, how far down it was read, and the last
//! stretch typed into it. After a closure nobody asked for, the reminder offers
//! to put that back: the same windows, the note at the same words, and those
//! words written out again as they were written, with an arrow where they end.
//!
//! Only the browser's storage holds this. It is where the window was, not what
//! was said, and losing it costs only the offer. The replay hides words with a
//! highlight laid over them and never changes the page, so a save in the middle
//! of one saves the note whole.

use std::cell::Cell;
use std::rc::Rc;

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, Node};

use crate::local::{sleep, store, stored};

const WINDOW_KEY: &str = "resume.window";
const TYPED_KEY: &str = "resume.typed";
const SCROLL_KEY: &str = "resume.scroll";

/// The name of the highlight that hides what is not yet written out again; the
/// stylesheet draws it clear (`::highlight(resume-hidden)`).
const HIDDEN: &str = "resume-hidden";
/// A replayed stretch shorter than this is widened to its sentence.
const WORTH_WATCHING: u32 = 24;
/// How long one step of the typewriter takes.
const TICK_MS: i32 = 28;

/// The window as it stood.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub view: String,
    /// The place in the middle; `None` is the chat.
    pub center: Option<String>,
    pub left: String,
    pub right: String,
    /// "left" or "right", when one side had the whole width.
    pub expanded: Option<String>,
    pub note: Option<i64>,
    pub conversation: Option<i64>,
}

/// The last stretch typed into a note. Offsets are in UTF-16 units, as the page
/// counts them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Typed {
    pub note: i64,
    pub pid: String,
    pub start: u32,
    pub end: u32,
    /// The paragraph's length when this was written down.
    pub len: u32,
    pub text: String,
}

/// How far down a note was read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scroll {
    pub note: i64,
    pub top: f64,
}

/// What the last run left written down.
#[derive(Clone, Debug, Default)]
pub struct Left {
    pub window: Option<Workspace>,
    pub typed: Option<Typed>,
    pub scroll: Option<Scroll>,
}

fn read<T: DeserializeOwned>(key: &str) -> Option<T> {
    stored(key).and_then(|raw| serde_json::from_str(&raw).ok())
}

fn write<T: Serialize>(key: &str, value: &T) {
    if let Ok(json) = serde_json::to_string(value) {
        store(key, &json);
    }
}

/// Read once as the window starts, before anything of this run is written over
/// it.
pub fn left_behind() -> Left {
    Left { window: read(WINDOW_KEY), typed: read(TYPED_KEY), scroll: read(SCROLL_KEY) }
}

pub fn keep_window(window: &Workspace) {
    write(WINDOW_KEY, window);
}

pub fn keep_scroll(note: i64, top: f64) {
    write(SCROLL_KEY, &Scroll { note, top });
}

// ── what was typed ──────────────────────────────────────────────────────────

/// The stretch after a key: `caret` is where it left the caret in the paragraph
/// `pid`, which now reads `block`, and `inserted` how much it put there (nought
/// for a deletion). Typing that carries on from the stretch, or into it, grows
/// it; typing somewhere else starts another; deleting somewhere else leaves it.
pub fn follow(
    before: Option<Typed>,
    note: i64,
    pid: &str,
    block: &[u16],
    caret: u32,
    inserted: u32,
) -> Option<Typed> {
    let len = block.len() as u32;
    let caret = caret.min(len);
    let from = caret.saturating_sub(inserted);
    let same = before.as_ref().filter(|t| t.note == note && t.pid == pid);
    let (start, end) = match same {
        Some(t) if from >= t.start && from <= t.end => {
            let end = (i64::from(t.end) + i64::from(len) - i64::from(t.len)).max(i64::from(caret));
            (t.start, end as u32)
        }
        // Backspacing past where it began.
        Some(t) if inserted == 0 && from < t.start && from + 1 >= t.start => {
            let end = (i64::from(t.end) + i64::from(len) - i64::from(t.len)).max(i64::from(caret));
            (from, end as u32)
        }
        _ if inserted == 0 => return before,
        _ => (from, caret),
    };
    let end = end.min(len);
    let start = start.min(end);
    let text = String::from_utf16_lossy(&block[start as usize..end as usize]);
    Some(Typed { note, pid: pid.to_string(), start, end, len, text })
}

/// Write down what a key just typed on the page of `note`.
pub fn typed_into(note: i64, doc: &Element, event: &web_sys::InputEvent) {
    let Some(selection) = web_sys::window().and_then(|w| w.get_selection().ok().flatten()) else {
        return;
    };
    let Some(at) = selection.focus_node() else { return };
    let mut block = None;
    let mut here = Some(at.clone());
    while let Some(node) = here {
        let Some(parent) = node.parent_node() else { break };
        if parent == **doc {
            block = node.dyn_into::<Element>().ok();
            break;
        }
        here = Some(parent);
    }
    let Some(block) = block else { return };
    let Some(pid) = block.get_attribute(crate::shared::polish::PID_ATTR) else { return };
    let Some(range) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.create_range().ok())
    else {
        return;
    };
    if range.set_start(&block, 0).is_err() || range.set_end(&at, selection.focus_offset()).is_err() {
        return;
    }
    let caret = String::from(range.to_string()).encode_utf16().count() as u32;
    let words: Vec<u16> = block.text_content().unwrap_or_default().encode_utf16().collect();
    let kind = event.input_type();
    let inserted = if kind.starts_with("delete") {
        0
    } else {
        // Paste and the like do not say what went in: count it as one, and the
        // stretch is widened to its sentence when it is shown.
        event.data().map_or(1, |d| d.encode_utf16().count() as u32)
    };
    if let Some(next) = follow(read(TYPED_KEY), note, &pid, &words, caret, inserted) {
        write(TYPED_KEY, &next);
    }
}

// ── finding it again ────────────────────────────────────────────────────────

/// Where `wanted` stands in `block`: where it was, else wherever it is, else as
/// much of its start as is there, since the last words typed may not have been
/// saved before the end.
pub fn place(block: &[u16], start: u32, wanted: &[u16]) -> Option<(u32, u32)> {
    if wanted.is_empty() {
        return None;
    }
    let found = |part: &[u16]| {
        let at = start as usize;
        if block.get(at..at + part.len()) == Some(part) {
            return Some(at);
        }
        block.windows(part.len()).rposition(|w| w == part)
    };
    let mut take = wanted.len();
    loop {
        if let Some(at) = found(&wanted[..take]) {
            return Some((at as u32, (at + take) as u32));
        }
        let shorter = take * 3 / 4;
        if shorter < 8 {
            return None;
        }
        take = shorter;
    }
}

/// A stretch too short to watch is taken from the start of its sentence.
pub fn widen(block: &[u16], start: u32, end: u32) -> u32 {
    if end.saturating_sub(start) >= WORTH_WATCHING {
        return start;
    }
    let upto = (start as usize).min(block.len());
    let stop = |c: u16| matches!(char::from_u32(u32::from(c)), Some('.' | '!' | '?' | '\n'));
    // The last full stop followed by a space, before the stretch.
    let mut at = upto;
    while at >= 2 {
        if block[at - 1] == u16::from(b' ') && stop(block[at - 2]) {
            return at as u32;
        }
        at -= 1;
    }
    0
}

// ── writing it out again ────────────────────────────────────────────────────

/// The text nodes under `el`, each with where it starts in the element's text.
fn texts(el: &Node, out: &mut Vec<(Node, u32)>, at: &mut u32) {
    let children = el.child_nodes();
    for i in 0..children.length() {
        let Some(child) = children.item(i) else { continue };
        if child.node_type() == Node::TEXT_NODE {
            let len = child.text_content().unwrap_or_default().encode_utf16().count() as u32;
            out.push((child, *at));
            *at += len;
        } else {
            texts(&child, out, at);
        }
    }
}

/// The node and offset at `at` units into the text of the nodes.
fn point(nodes: &[(Node, u32)], at: u32) -> Option<(&Node, u32)> {
    let (node, from) = nodes.iter().rev().find(|(_, from)| *from <= at)?;
    Some((node, at - from))
}

fn range_between(nodes: &[(Node, u32)], from: u32, to: u32) -> Option<web_sys::Range> {
    let range = web_sys::window()?.document()?.create_range().ok()?;
    let (a, ao) = point(nodes, from)?;
    let (b, bo) = point(nodes, to)?;
    range.set_start(a, ao).ok()?;
    range.set_end(b, bo).ok()?;
    Some(range)
}

fn get(of: &JsValue, name: &str) -> Option<JsValue> {
    js_sys::Reflect::get(of, &JsValue::from_str(name)).ok().filter(|v| !v.is_undefined())
}

/// `CSS.highlights`, where the webview has it.
fn highlights() -> Option<JsValue> {
    let window: JsValue = web_sys::window()?.into();
    get(&get(&window, "CSS")?, "highlights")
}

fn hide(ranges: &js_sys::Array) -> Option<()> {
    let window: JsValue = web_sys::window()?.into();
    let make = get(&window, "Highlight")?.dyn_into::<js_sys::Function>().ok()?;
    let made = js_sys::Reflect::construct(&make, ranges).ok()?;
    let registry = highlights()?;
    let set = get(&registry, "set")?.dyn_into::<js_sys::Function>().ok()?;
    set.call2(&registry, &JsValue::from_str(HIDDEN), &made).ok()?;
    Some(())
}

fn unhide() {
    let Some(registry) = highlights() else { return };
    let Some(delete) = get(&registry, "delete").and_then(|f| f.dyn_into::<js_sys::Function>().ok())
    else {
        return;
    };
    let _ = delete.call1(&registry, &JsValue::from_str(HIDDEN));
}

/// An arrow just after `to`, pointing back at where the words end. It fades and
/// takes itself away.
fn arrow(nodes: &[(Node, u32)], to: u32) {
    let Some(range) = range_between(nodes, to.saturating_sub(1), to) else { return };
    let rect = range.get_bounding_client_rect();
    let Some(document) = web_sys::window().and_then(|w| w.document()) else { return };
    let (Some(body), Ok(mark)) = (document.body(), document.create_element("div")) else { return };
    mark.set_class_name("resume-arrow");
    let _ = mark.set_attribute("aria-hidden", "true");
    let _ = mark.set_attribute(
        "style",
        &format!("left: {}px; top: {}px;", rect.right() + 4.0, rect.top() + rect.height() / 2.0),
    );
    mark.set_inner_html(
        "<svg viewBox=\"0 0 24 24\" width=\"22\" height=\"22\" fill=\"none\" \
         stroke=\"currentColor\" stroke-width=\"2.4\" stroke-linecap=\"round\" \
         stroke-linejoin=\"round\"><path d=\"M20 12H4M10 6l-6 6 6 6\"/></svg>",
    );
    let _ = body.append_child(&mark);
    leptos::task::spawn_local(async move {
        sleep(3600).await;
        mark.remove();
    });
}

/// Write out again what `el` says between `from` and `to`, in no more than
/// `most_ms`, then point at the end. `waiting` is kept out of sight meanwhile,
/// for its own turn. Any key, press or scroll shows it all at once.
pub async fn replay(el: &Element, from: u32, to: u32, most_ms: i32, waiting: Option<&Element>) {
    let mut nodes = Vec::new();
    let mut total = 0;
    texts(el, &mut nodes, &mut total);
    let to = to.min(total);
    if nodes.is_empty() || from >= to {
        return;
    }
    let options = web_sys::ScrollIntoViewOptions::new();
    options.set_block(web_sys::ScrollLogicalPosition::Center);
    el.scroll_into_view_with_scroll_into_view_options(&options);

    let stop = Rc::new(Cell::new(false));
    let heard = {
        let stop = stop.clone();
        Closure::<dyn FnMut()>::new(move || stop.set(true))
    };
    let listener: &js_sys::Function = heard.as_ref().unchecked_ref();
    let events = ["keydown", "mousedown", "wheel"];
    let window = web_sys::window();
    for event in events {
        if let Some(w) = &window {
            let _ = w.add_event_listener_with_callback_and_bool(event, listener, true);
        }
    }

    // A letter a step at least, and never longer than asked.
    let steps = u32::try_from((most_ms / TICK_MS).max(1)).unwrap_or(1);
    let each = (to - from).div_ceil(steps).max(1);
    let mut shown = from;
    while shown < to && !stop.get() && el.is_connected() {
        let Some(rest) = range_between(&nodes, shown, to) else { break };
        let ranges = js_sys::Array::of1(&rest);
        if let Some(later) = waiting.and_then(whole) {
            ranges.push(&later);
        }
        // Where the webview cannot hide words there is nothing to write out.
        if hide(&ranges).is_none() {
            break;
        }
        sleep(TICK_MS).await;
        shown += each;
    }
    unhide();
    for event in events {
        if let Some(w) = &window {
            let _ = w.remove_event_listener_with_callback_and_bool(event, listener, true);
        }
    }
    if el.is_connected() {
        arrow(&nodes, to);
    }
}

/// All of what `el` holds.
fn whole(el: &Element) -> Option<web_sys::Range> {
    let range = web_sys::window()?.document()?.create_range().ok()?;
    range.select_node_contents(el).ok()?;
    Some(range)
}

/// Write out again the last stretch typed on the page `doc`.
pub async fn replay_typed(doc: &Element, typed: &Typed) {
    let wanted: Vec<u16> = typed.text.encode_utf16().collect();
    let mut next = doc.first_element_child();
    let mut elsewhere = None;
    while let Some(block) = next {
        next = block.next_element_sibling();
        let words: Vec<u16> = block.text_content().unwrap_or_default().encode_utf16().collect();
        let own = block.get_attribute(crate::shared::polish::PID_ATTR).as_deref()
            == Some(typed.pid.as_str());
        if let Some((start, end)) = place(&words, typed.start, &wanted) {
            if own {
                let from = widen(&words, start, end);
                replay(&block, from, end, 3000, None).await;
                return;
            }
            elsewhere.get_or_insert((block.clone(), widen(&words, start, end), end));
        }
    }
    if let Some((block, from, end)) = elsewhere {
        replay(&block, from, end, 3000, None).await;
    }
}

/// Write out a whole message again.
pub async fn replay_all(el: &Element, most_ms: i32, waiting: Option<&Element>) {
    let total = el.text_content().unwrap_or_default().encode_utf16().count() as u32;
    replay(el, 0, total, most_ms, waiting).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(s: &str) -> Vec<u16> {
        s.encode_utf16().collect()
    }

    /// Type `words` one letter at a time into a paragraph that read `block`, at
    /// `at`.
    fn keys(mut before: Option<Typed>, block: &mut String, at: usize, words: &str) -> Option<Typed> {
        for (i, c) in words.chars().enumerate() {
            block.insert(at + i, c);
            before = follow(before, 1, "p", &units(block), (at + i + 1) as u32, 1);
        }
        before
    }

    #[test]
    fn typing_on_grows_the_stretch_and_typing_elsewhere_starts_another() {
        let mut block = "Old words. ".to_string();
        let end = block.len();
        let t = keys(None, &mut block, end, "New ones").unwrap();
        assert_eq!((t.start, t.end, t.text.as_str()), (11, 19, "New ones"));
        // A letter put right in the middle of it.
        let t = keys(Some(t), &mut block, 14, "x").unwrap();
        assert_eq!(t.text, "Newx ones");
        let t = keys(Some(t), &mut block, 0, "So. ").unwrap();
        assert_eq!((t.start, t.text.as_str()), (0, "So. "));
    }

    #[test]
    fn deleting_takes_from_the_stretch_and_not_from_elsewhere() {
        let mut block = "Old. ".to_string();
        let t = keys(None, &mut block, 5, "word").unwrap();
        block.pop();
        let t = follow(Some(t), 1, "p", &units(&block), 8, 0).unwrap();
        assert_eq!(t.text, "wor");
        block.remove(0);
        let after = follow(Some(t.clone()), 1, "p", &units(&block), 0, 0).unwrap();
        assert_eq!(after, t, "deleting far from it is not writing");
    }

    #[test]
    fn the_stretch_is_found_where_it_was_or_wherever_it_went() {
        let block = units("one two three two");
        assert_eq!(place(&block, 4, &units("two")), Some((4, 7)));
        assert_eq!(place(&block, 0, &units("three")), Some((8, 13)));
        // The end of it was never saved.
        assert_eq!(place(&units("It was a long"), 0, &units("It was a long day")), Some((0, 12)));
        assert_eq!(place(&block, 0, &units("nothing like it")), None);
    }

    #[test]
    fn a_short_stretch_is_watched_from_the_start_of_its_sentence() {
        let block = units("First one. Then the secnd.");
        assert_eq!(widen(&block, 22, 23), 11);
        assert_eq!(widen(&units("no stop here"), 8, 9), 0);
        let long = units("A. This sentence is long enough to watch alone.");
        assert_eq!(widen(&long, 8, 40), 8);
    }
}
