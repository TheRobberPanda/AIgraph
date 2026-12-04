//! Writing down where the window is, and putting it back after a sudden
//! closure. What is written down and the writing out again are in
//! `components::resume`; this is the part that moves the window.

use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::Element;

use crate::components::resume::{self, Workspace};
use crate::local::sleep;
use crate::shared::chat::list_sessions;

use super::places::Place;
use super::shell::{Layout, Shell, Side, Sides, Tab};

fn find(selector: &str) -> Option<Element> {
    document().query_selector(selector).ok().flatten()
}

/// The last element that answers to `selector`.
fn last(selector: &str) -> Option<Element> {
    let all = document().query_selector_all(selector).ok()?;
    all.item(all.length().checked_sub(1)?)?.dyn_into::<Element>().ok()
}

/// Wait for the screen to draw something, a few seconds at most.
async fn drawn(selector: &str) -> Option<Element> {
    for _ in 0..80 {
        if let Some(el) = find(selector) {
            return Some(el);
        }
        sleep(50).await;
    }
    None
}

impl Shell {
    /// Every change to where things are is written down as it is made.
    pub(super) fn keep_window(self) {
        Effect::new(move |_| {
            let sides = self.sides.get();
            resume::keep_window(&Workspace {
                view: self.view.get().slug().to_string(),
                center: self.center_place.get().map(|p| p.slug().to_string()),
                left: sides.left.slug().to_string(),
                right: sides.right.slug().to_string(),
                expanded: self.expanded.get().and_then(|side| match side {
                    Side::Left => Some("left".to_string()),
                    Side::Right => Some("right".to_string()),
                    Side::Center => None,
                }),
                note: self.open_note.get(),
                conversation: self.resumed.get().map(|s| s.id),
            });
        });
    }

    /// "Resume" on the reminder: the windows as they were, the note at the
    /// words last typed into it, the conversation last had, and those written
    /// out again.
    pub(super) async fn pick_up(self) {
        let left = self.left_behind.get_value();
        let window = left.window.unwrap_or_default();
        let conversation = match self.recovered.get_value().or(window.conversation) {
            Some(id) => Some(id),
            None => list_sessions(None).await.ok().and_then(|all| all.iter().map(|s| s.id).max()),
        };
        // The conversation first: loading it moves the window about.
        if let Some(id) = conversation {
            if self.resumed.get_untracked().map(|s| s.id) != Some(id) {
                self.resume(id).await;
            }
        }
        let note = window.note.or(left.typed.as_ref().map(|t| t.note));
        self.put_window_back(&window, note);
        let simple = self.layout.get_untracked() == Layout::Simple;
        // The chat is wanted on screen for its half, where a window of its own
        // can be given to it without taking the note's.
        if !simple && conversation.is_some() {
            self.show_resumed_chat();
        }

        if let Some(note) = note {
            let page = format!(".nt-doc[data-note=\"{note}\"][contenteditable=\"true\"]");
            if let Some(doc) = drawn(&page).await {
                // The kept originals and the margin buttons settle just after.
                sleep(300).await;
                match left.typed.filter(|t| t.note == note) {
                    Some(typed) => resume::replay_typed(&doc, &typed).await,
                    None => {
                        let scroller = doc.closest(".nt-page").ok().flatten();
                        let scroller = scroller.and_then(|page| page.parent_element());
                        if let (Some(el), Some(at)) = (scroller, left.scroll) {
                            if at.note == note {
                                el.set_scroll_top(at.top as i32);
                            }
                        }
                    }
                }
            }
        }

        if conversation.is_some() && drawn(".stream .turn.user").await.is_some() {
            sleep(200).await;
            let mine = last(".stream .turn.user");
            let reply = last(".stream .turn.assistant");
            match (mine, reply) {
                // The reply stays out of sight while the message is written.
                (Some(mine), reply) => {
                    resume::replay_all(&mine, 1500, reply.as_ref()).await;
                    if let Some(reply) = reply {
                        resume::replay_all(&reply, 3500, None).await;
                    }
                }
                (None, Some(reply)) => resume::replay_all(&reply, 3500, None).await,
                (None, None) => {}
            }
        }
    }

    fn put_window_back(self, window: &Workspace, note: Option<i64>) {
        if let (Some(left), Some(right)) =
            (Place::from_slug(&window.left), Place::from_slug(&window.right))
        {
            if left != right {
                // Only what differs: setting a place, even to itself, draws it
                // all again.
                let center = window.center.as_deref().and_then(Place::from_slug);
                let center = center.filter(|p| *p != Place::Chat);
                let expanded = match window.expanded.as_deref() {
                    Some("left") => Some(Side::Left),
                    Some("right") => Some(Side::Right),
                    _ => None,
                };
                let sides = self.sides.get_untracked();
                if sides.left != left || sides.right != right {
                    self.sides.set(Sides { left, right });
                }
                if self.center_place.get_untracked() != center {
                    self.center_place.set(center);
                }
                if self.expanded.get_untracked() != expanded {
                    self.expanded.set(expanded);
                }
            }
        }
        if let Some(tab) = Tab::from_slug(&window.view) {
            if self.view.get_untracked() != tab {
                self.view.set(tab);
            }
        }
        if note.is_some() && self.open_note.get_untracked() != note {
            self.open_note.set(note);
        }
    }
}
