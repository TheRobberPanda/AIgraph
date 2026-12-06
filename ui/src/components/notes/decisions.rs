//! Undo and redo for what changed the page from code: what the writer decided
//! about the model's words, and what the editor wrote, a rewrite, a list, a
//! restored version or the model's words put in after a paragraph.
//!
//! The browser's own undo knows nothing of what code does, so each such change is
//! remembered here as the page just before and just after it. A run that takes
//! a while (the Editor menu, Edit mode) is one change, taken from the page it
//! started on to the page it left, so one press takes the whole run back. Ctrl+Z puts the earlier page back only while
//! the page still reads exactly as the decision left it: whatever was typed
//! since is the browser's to take back first. The kept originals travel with the
//! page, or a decision taken back would be read wrongly when the note is next
//! opened.

use std::collections::{HashMap, HashSet};

use leptos::prelude::*;

use super::{changes, ensure_pids, Ed};
use crate::shared::notes::add_note_version;
use crate::shared::notice::warn;

/// How many decisions can be taken back. Each holds the page twice.
const KEPT: usize = 40;

/// The page, and what is known beside it, at one moment.
#[derive(Clone, Default)]
pub(super) struct Page {
    html: String,
    originals: HashMap<String, String>,
    /// The paragraphs being shown as they were.
    as_before: HashSet<String>,
}

#[derive(Clone)]
struct Step {
    before: Page,
    after: Page,
}

#[derive(Default)]
pub(super) struct Decisions {
    done: Vec<Step>,
    undone: Vec<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Way {
    Back,
    Forward,
}

impl Decisions {
    fn remember(&mut self, before: Page, after: Page) {
        if before.html == after.html {
            return;
        }
        self.undone.clear();
        self.done.push(Step { before, after });
        if self.done.len() > KEPT {
            self.done.remove(0);
        }
    }

    /// The page as it is and the page to put in its place, going `way`: only if
    /// `now` is exactly where the decision next in line left it.
    fn travel(&mut self, now: &str, way: Way) -> Option<(Page, Page)> {
        let (from, to) = match way {
            Way::Back => (&mut self.done, &mut self.undone),
            Way::Forward => (&mut self.undone, &mut self.done),
        };
        let step = from.last()?;
        let (here, there) = match way {
            Way::Back => (&step.after, &step.before),
            Way::Forward => (&step.before, &step.after),
        };
        if here.html != now {
            return None;
        }
        let pages = (here.clone(), there.clone());
        let step = from.pop()?;
        to.push(step);
        Some(pages)
    }
}

/// What a key press asks of the page, if it asks for undo or redo. Alt is left
/// alone: with Ctrl it is how some keyboards write letters.
pub(super) fn asked(key: &str, command: bool, shift: bool, alt: bool) -> Option<Way> {
    if !command || alt {
        return None;
    }
    match key.to_ascii_lowercase().as_str() {
        "z" if shift => Some(Way::Forward),
        "z" => Some(Way::Back),
        "y" if !shift => Some(Way::Forward),
        _ => None,
    }
}

fn page(ed: Ed) -> Option<Page> {
    let doc = ed.doc_el()?;
    ensure_pids(&doc);
    Some(Page {
        html: doc.inner_html(),
        originals: ed.originals.try_get_value()?,
        as_before: ed.before.try_get_untracked()?,
    })
}

/// Do `act`, a decision about the model's words, and remember the page either
/// side of it.
pub(super) fn decide(ed: Ed, act: impl FnOnce()) {
    let before = page(ed);
    act();
    if let (Some(before), Some(after)) = (before, page(ed)) {
        ed.decisions.try_update_value(|d| d.remember(before, after));
    }
}

/// The page as it stands, to be set against the page after a change that takes
/// a while: see `record`.
pub(super) fn snapshot(ed: Ed) -> Option<Page> {
    page(ed)
}

/// Remember the change that took the page from `before` (a `snapshot`) to what it
/// is now. Nothing is remembered if the page reads the same.
pub(super) fn record(ed: Ed, before: Option<Page>) {
    if let (Some(before), Some(after)) = (before, page(ed)) {
        ed.decisions.try_update_value(|d| d.remember(before, after));
    }
}

/// Take the last decision back, or make it again. False when there is none the
/// page stands at, so the key is the browser's.
pub(super) fn travel(ed: Ed, way: Way) -> bool {
    let Some(doc) = ed.doc_el() else { return false };
    let now = doc.inner_html();
    let Some((from, to)) = ed.decisions.try_update_value(|d| d.travel(&now, way)).flatten() else {
        return false;
    };
    doc.set_inner_html(&to.html);
    // An original that moved with the decision moves back: the latest row of a
    // paragraph is the one read when the note is opened again.
    for (pid, html) in &to.originals {
        if from.originals.get(pid) != Some(html) {
            let (id, pid, html) = (ed.id, pid.clone(), html.clone());
            leptos::task::spawn_local(async move {
                if let Err(e) = add_note_version(id, &pid, "original", &html).await {
                    warn(e);
                }
            });
        }
    }
    ed.originals.set_value(to.originals);
    let _ = ed.before.try_set(to.as_before);
    changes::settle(ed);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(html: &str) -> Page {
        Page { html: html.into(), ..Default::default() }
    }

    #[test]
    fn a_decision_is_taken_back_and_made_again() {
        let mut d = Decisions::default();
        d.remember(at("waiting"), at("accepted"));
        let (_, to) = d.travel("accepted", Way::Back).expect("the page stands where it was left");
        assert_eq!(to.html, "waiting");
        assert!(d.travel("waiting", Way::Back).is_none(), "nothing before it");
        let (_, to) = d.travel("waiting", Way::Forward).expect("and forward again");
        assert_eq!(to.html, "accepted");
    }

    #[test]
    fn what_was_typed_since_is_the_browsers_to_undo() {
        let mut d = Decisions::default();
        d.remember(at("waiting"), at("accepted"));
        assert!(d.travel("accepted and more", Way::Back).is_none());
        assert!(d.travel("accepted", Way::Back).is_some(), "still there once the typing is undone");
    }

    #[test]
    fn a_new_decision_forgets_what_was_taken_back() {
        let mut d = Decisions::default();
        d.remember(at("a"), at("b"));
        d.travel("b", Way::Back);
        d.remember(at("a"), at("c"));
        assert!(d.travel("a", Way::Forward).is_none());
        d.remember(at("c"), at("c"));
        assert_eq!(d.done.len(), 1, "a press that changed nothing is not one");
    }

    #[test]
    fn the_keys() {
        assert_eq!(asked("z", true, false, false), Some(Way::Back));
        assert_eq!(asked("Z", true, true, false), Some(Way::Forward));
        assert_eq!(asked("y", true, false, false), Some(Way::Forward));
        assert_eq!(asked("z", false, false, false), None);
        assert_eq!(asked("z", true, false, true), None);
    }
}
