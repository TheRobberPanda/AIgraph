//! The forks of a conversation, drawn small. Was `ForkMinimap.tsx`.
//!
//! One node per turn: a lane across says which branch, a row down says where in
//! it. Each answer keeps its lane, and the branch on screen is lit; every other
//! answer runs beside the first from the turn it forked at. Clicking a node puts
//! its branch on screen, and Delete on an unused branch end drops it. No words:
//! what was said is read in the conversation, the map is only for picking.

use leptos::ev;
use leptos::prelude::*;

use crate::shared::chat::Turn;
use crate::shared::forks::{apply_choices, remove_leaf, Leaf};
use crate::shared::minimap::{MapLayout, MapNode};

/// Lane spacing when there is room; lanes squeeze toward `MIN_LANE` before the
/// drawing runs past the popup.
const LANE: f32 = 17.0;
const MIN_LANE: f32 = 7.0;
/// Width the popup has for the drawing, in drawing units (22rem at `SCALE`).
const FIT: f32 = 165.0;
/// A row holds one turn's dots.
const ROW: f32 = 10.0;
const PAD: f32 = 6.0;
/// Drawn at twice its units, so the dots are easy to press.
const SCALE: f64 = 2.0;

/// How the drawing measures itself against one layout.
///
/// The lanes are the only thing that moves: a conversation that forks often has
/// many of them, so they close up until the drawing fits rather than making the
/// popup scroll sideways.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    lane: f32,
    width: f32,
    height: f32,
}

impl Frame {
    fn of(layout: &MapLayout) -> Self {
        let lane = ((FIT - PAD * 2.0) / layout.lanes.max(1) as f32).clamp(MIN_LANE, LANE);
        Self {
            lane,
            width: PAD * 2.0 + (layout.lanes as f32 - 1.0) * lane,
            height: PAD * 2.0 + (layout.rows as f32 - 1.0) * ROW,
        }
    }

    /// A node's dot: across by lane, down by row.
    fn dot(&self, n: &MapNode) -> (f32, f32) {
        (PAD + n.x as f32 * self.lane, PAD + n.y as f32 * ROW)
    }

    /// The line from a node to the one below it.
    ///
    /// Within one lane it is straight. A branch's line rides its own lane down
    /// to half a row above the turn it forked at, then curves out into the
    /// answer's lane — the bend sits where the eye expects the fork to have
    /// happened.
    fn place(&self, from: &MapNode, to: &MapNode) -> String {
        let (x1, y1) = self.dot(from);
        let (x2, y2) = self.dot(to);
        if from.x == to.x {
            return format!("M {x1} {y1} L {x2} {y2}");
        }
        let bend = y2 - ROW / 2.0 + 2.0;
        format!("M {x1} {y1} L {x1} {bend} C {x1} {y2}, {x2} {bend}, {x2} {y2}")
    }
}

/// How a node names itself to a screen reader: the pick that reaches it, or
/// the message when it is already on the branch on screen.
fn spoken(n: &MapNode) -> String {
    match n.choices.last() {
        Some(last) => format!("Branch {} at message {}", last.pick + 1, last.at + 1),
        None => format!("Message {}", n.y + 1),
    }
}

#[component]
pub fn ForkMinimap(
    /// The turns on screen and the shape they make. Both are read, neither is
    /// changed: picking a branch hands the whole next conversation back.
    turns: Signal<Vec<Turn>>,
    layout: Signal<MapLayout>,
    /// Nothing is pickable while an answer is on its way.
    disabled: Signal<bool>,
    on_show: Callback<Vec<Turn>>,
) -> impl IntoView {
    // The branch end Delete has been pressed on once. Dropping a branch is the
    // only thing here that loses anything, so it is asked for twice.
    let confirming = RwSignal::new(None::<usize>);
    let frame = Memo::new(move |_| Frame::of(&layout.get()));

    let choose = Callback::new(move |n: MapNode| {
        if disabled.get_untracked() || n.active {
            return;
        }
        on_show.run(apply_choices(&turns.get_untracked(), &n.choices));
    });

    let drop_branch = Callback::new(move |n: MapNode| {
        if disabled.get_untracked() {
            return;
        }
        if confirming.get_untracked() != Some(n.id) {
            confirming.set(Some(n.id));
            return;
        }
        confirming.set(None);
        // Only the end's picks matter here: the turns behind them are the ones
        // those picks would put back, and dropping reads none of them.
        let leaf = Leaf { choices: n.choices.clone(), turns: Vec::new(), current: false };
        on_show.run(remove_leaf(&turns.get_untracked(), &leaf));
    });

    view! {
        <svg
            class="fork-minimap"
            viewBox=move || {
                let f = frame.get();
                format!("0 0 {} {}", f.width, f.height)
            }
            width=move || (f64::from(frame.get().width) * SCALE).to_string()
            height=move || (f64::from(frame.get().height) * SCALE).to_string()
            preserveAspectRatio="xMidYMid meet"
            role="group"
            aria-label="Forks of this conversation"
        >
            // Branches off the screen first, so their thin grey line — which
            // rides the spine down to its bend — runs under the green, not
            // over it.
            {move || {
                let l = layout.get();
                let f = frame.get();
                let mut edges = l.edges.clone();
                edges.sort_by_key(|e| e.active);
                edges
                    .into_iter()
                    .filter_map(|e| {
                        let (from, to) = (l.nodes.get(e.from)?, l.nodes.get(e.to)?);
                        Some(
                            view! {
                                <path
                                    class=if e.active { "fm-edge active" } else { "fm-edge" }
                                    d=f.place(from, to)
                                />
                            },
                        )
                    })
                    .collect::<Vec<_>>()
            }}

            // One node per turn. Everything that can change under a pointer —
            // which branch is lit, whether this one is armed for dropping — is
            // reactive, so the element is kept and keeps its focus; only a new
            // layout redraws the drawing.
            {move || {
                let l = layout.get();
                let f = frame.get();
                l.nodes
                    .iter()
                    .map(|n| {
                        // A copy per handler: the node goes back to the
                        // caller as the pick that reaches it.
                        let clicked = n.clone();
                        let pressed = n.clone();
                        let active = n.active;
                        let leaf = n.leaf;
                        let role = n.role.clone();
                        let id = n.id;
                        let deletable = leaf && !n.choices.is_empty() && !active;
                        let (x, y) = f.dot(n);
                        let (left, top) = ((x - 4.0).to_string(), (y - 4.0).to_string());
                        let (cx, cy) = (x.to_string(), y.to_string());
                        view! {
                            <g
                                class=move || {
                                    let mut c = String::from("fm-node");
                                    if active {
                                        c.push_str(" active");
                                    }
                                    if leaf {
                                        c.push_str(" leaf");
                                    }
                                    c.push(' ');
                                    c.push_str(&role);
                                    if confirming.get() == Some(id) {
                                        c.push_str(" confirming");
                                    }
                                    c
                                }
                                role="button"
                                tabindex=move || if disabled.get() || active { "-1" } else { "0" }
                                aria-label=spoken(n)
                                aria-current=active.then_some("true")
                                on:click=move |_| choose.run(clicked.clone())
                                on:keydown=move |ev: ev::KeyboardEvent| {
                                    if ev.key() == "Delete" || ev.key() == "Backspace" {
                                        if deletable {
                                            ev.prevent_default();
                                            drop_branch.run(pressed.clone());
                                        }
                                        return;
                                    }
                                    if ev.key() == "Enter" || ev.key() == " " {
                                        ev.prevent_default();
                                        choose.run(pressed.clone());
                                    }
                                }
                            >
                                // A generous hit target, so a dot two units
                                // across is still easy to press.
                                <rect x=left y=top width="8" height="8" class="fm-hit" />
                                <circle cx=cx cy=cy r=if active { "2.8" } else { "2.2" } class="fm-mark" />
                            </g>
                        }
                    })
                    .collect::<Vec<_>>()
            }}
        </svg>
    }
}
