//! Branches of a conversation.
//!
//! An answer asked for again keeps the old one. Each kept answer is a variant
//! of that turn, and carries everything said after it, so picking an older
//! answer brings its whole continuation back — and what was said on the
//! branch being left is kept the same way. The tree lives on the turns
//! themselves; the backend gets a flat copy (see [`Fork`]) for the digest.

use std::cell::RefCell;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::shared::chat::{ReplyTiming, Turn};
use crate::tauri::{call, invoke};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}

/// A backend fork: see `journal::Fork`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fork {
    pub parent: Option<usize>,
    pub from: usize,
    pub messages: Vec<Message>,
}

/// One way a turn went, with what followed it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Variant {
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<ReplyTiming>,
    #[serde(default)]
    pub tail: Vec<Turn>,
}

/// A branch picked at one turn: turn `at` shows variant `pick`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub at: usize,
    pub pick: usize,
}

/// What the model sees: the turns on screen that are part of the conversation.
pub fn path_messages(turns: &[Turn]) -> Vec<Message> {
    turns
        .iter()
        .filter(|t| !t.queued && !(t.role == "assistant" && t.content.is_empty()))
        .map(|t| Message { role: t.role.clone(), content: t.content.clone() })
        .collect()
}

/// Show variant `pick` at turn `at`, keeping the branch being left.
pub fn switch_variant(turns: &[Turn], at: usize, pick: usize) -> Vec<Turn> {
    let Some(t) = turns.get(at) else { return turns.to_vec() };
    let Some(existing) = &t.variants else { return turns.to_vec() };
    if Some(pick) == t.variant || pick >= existing.len() {
        return turns.to_vec();
    }
    let mut variants = existing.clone();
    let current = t.variant.unwrap_or(0);
    if current >= variants.len() {
        variants.resize(current + 1, Variant::default());
    }
    variants[current] = Variant {
        content: t.content.clone(),
        timing: t.timing.clone(),
        tail: turns[at + 1..].to_vec(),
    };
    let v = variants[pick].clone();
    let mut out = turns[..at].to_vec();
    out.push(Turn {
        content: v.content,
        timing: v.timing,
        variants: Some(variants),
        variant: Some(pick),
        ..t.clone()
    });
    out.extend(v.tail);
    out
}

/// Every branch not on screen, flattened for the backend. Parents come first.
///
/// `from` counts messages, not turns: the backend's copy (and `graft_forks`)
/// has no empty answers, so a screen index past one pointed at the wrong turn
/// and the fork was lost. A fork's own first turn is kept even when empty —
/// without it the fork had no messages, was dropped, and every later fork's
/// `parent` pointed one off.
pub fn collect_forks(turns: &[Turn]) -> Vec<Fork> {
    fn walk(out: &mut Vec<Fork>, branch: &[Turn], start: usize, parent: Option<usize>) {
        for i in start..branch.len() {
            let t = &branch[i];
            let Some(variants) = &t.variants else { continue };
            for k in 0..variants.len() {
                if k == t.variant.unwrap_or(0) {
                    continue;
                }
                let other = switch_variant(branch, i, k);
                let head = &other[i];
                let mut messages =
                    vec![Message { role: head.role.clone(), content: head.content.clone() }];
                messages.extend(path_messages(&other[i + 1..]));
                out.push(Fork { parent, from: path_messages(&other[..i]).len(), messages });
                let me = out.len() - 1;
                walk(out, &other, i + 1, Some(me));
            }
        }
    }
    let mut out = Vec::new();
    walk(&mut out, turns, 0, None);
    out
}

// Grafting leans on sharing: a turn's list of variants is one list seen from
// every branch that passes through it, and a variant's tail is the same turns
// the branch built from it holds. These are that shape, while it is built.
type NodeRef = Rc<RefCell<Node>>;
type Tail = Rc<RefCell<Vec<NodeRef>>>;

struct Node {
    turn: Turn,
    variants: Option<Rc<RefCell<Vec<(String, Tail)>>>>,
    variant: Option<usize>,
}

fn node(role: &str, content: &str) -> NodeRef {
    Rc::new(RefCell::new(Node { turn: Turn::new(role, content), variants: None, variant: None }))
}

fn settle(n: &NodeRef) -> Turn {
    let n = n.borrow();
    let mut t = n.turn.clone();
    t.variant = n.variant;
    t.variants = n.variants.as_ref().map(|vs| {
        vs.borrow()
            .iter()
            .map(|(content, tail)| Variant {
                content: content.clone(),
                timing: None,
                tail: tail.borrow().iter().map(settle).collect(),
            })
            .collect()
    });
    t
}

/// Rebuild the tree from the backend's flat forks, onto the main turns.
pub fn graft_forks(main: &[Turn], forks: &[Fork]) -> Vec<Turn> {
    let mut root: Vec<NodeRef> = main
        .iter()
        .map(|t| Rc::new(RefCell::new(Node { turn: t.clone(), variants: None, variant: None })))
        .collect();
    let mut branches: Vec<Vec<NodeRef>> = Vec::new();
    // Each branch's own turns, as its variant holds them.
    let mut tails: Vec<Tail> = Vec::new();

    for f in forks {
        let head = f.messages.first();
        let known = f.parent.is_none_or(|p| p < branches.len());
        let (Some(head), true) = (head, known) else {
            branches.push(Vec::new());
            tails.push(Tail::default());
            continue;
        };
        let parent: &mut Vec<NodeRef> = match f.parent {
            None => &mut root,
            Some(p) => &mut branches[p],
        };
        // An empty answer was never kept, so its forks have nothing to hang
        // on: it comes back empty rather than taking them with it.
        let same_role = parent.get(f.from).is_some_and(|n| n.borrow().turn.role == head.role);
        if !same_role && f.from <= parent.len() {
            let empty = node(&head.role, "");
            parent.insert(f.from, empty.clone());
            if let Some(p) = f.parent {
                let mut tail = tails[p].borrow_mut();
                let at = f.from as i64 - forks[p].from as i64 - 1;
                let at = if at < 0 { (tail.len() as i64 + at).max(0) } else { at };
                let at = (at as usize).min(tail.len());
                tail.insert(at, empty);
            }
        }
        let Some(host) = parent.get(f.from).cloned() else {
            branches.push(Vec::new());
            tails.push(Tail::default());
            continue;
        };
        let tail: Tail = Rc::new(RefCell::new(
            f.messages[1..].iter().map(|m| node(&m.role, &m.content)).collect(),
        ));
        let variants = {
            let mut h = host.borrow_mut();
            if h.variants.is_none() {
                h.variants = Some(Rc::new(RefCell::new(vec![(String::new(), Tail::default())])));
                h.variant = Some(0);
            }
            h.variants.clone().unwrap()
        };
        variants.borrow_mut().push((head.content.clone(), tail.clone()));
        let picked = variants.borrow().len() - 1;
        let turn = Rc::new(RefCell::new(Node {
            turn: Turn::new(&head.role, head.content.clone()),
            variant: Some(picked),
            variants: Some(variants),
        }));
        let mut branch: Vec<NodeRef> = parent[..f.from].to_vec();
        branch.push(turn);
        branch.extend(tail.borrow().iter().cloned());
        branches.push(branch);
        tails.push(tail);
    }
    root.iter().map(settle).collect()
}

/// One end of the tree, as the picks that lead to it from the screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Leaf {
    pub choices: Vec<Choice>,
    pub turns: Vec<Turn>,
    pub current: bool,
}

pub fn leaves(turns: &[Turn]) -> Vec<Leaf> {
    fn walk(out: &mut Vec<Leaf>, branch: Vec<Turn>, start: usize, choices: Vec<Choice>, current: bool) {
        for i in start..branch.len() {
            let t = &branch[i];
            let n = t.variants.as_ref().map_or(0, |v| v.len());
            if n < 2 {
                continue;
            }
            let shown = t.variant.unwrap_or(0);
            for k in 0..n {
                let mut picked = choices.clone();
                picked.push(Choice { at: i, pick: k });
                walk(out, switch_variant(&branch, i, k), i + 1, picked, current && k == shown);
            }
            return;
        }
        out.push(Leaf { choices, turns: branch, current });
    }
    let mut out = Vec::new();
    walk(&mut out, turns.to_vec(), 0, Vec::new(), true);
    out
}

/// Follow a leaf's picks from the screen.
pub fn apply_choices(turns: &[Turn], choices: &[Choice]) -> Vec<Turn> {
    choices.iter().fold(turns.to_vec(), |b, c| switch_variant(&b, c.at, c.pick))
}

/// Remove the branch a leaf ends on — its last pick, which nothing else
/// shares. Returns the screen's turns, on the same branch as before unless
/// that was the one removed.
pub fn remove_leaf(turns: &[Turn], leaf: &Leaf) -> Vec<Turn> {
    let Some(last) = leaf.choices.last().copied() else { return turns.to_vec() };
    // Walk to the fork, drop the variant there, and walk back along the picks
    // the screen was on.
    let before = &leaf.choices[..leaf.choices.len() - 1];
    let restore: Vec<Choice> = before
        .iter()
        .map(|c| Choice { at: c.at, pick: turns.get(c.at).and_then(|t| t.variant).unwrap_or(0) })
        .collect();
    let mut branch = apply_choices(turns, before);
    let Some(host) = branch.get(last.at) else { return turns.to_vec() };
    if host.variants.is_none() {
        return turns.to_vec();
    }
    if host.variant.unwrap_or(0) == last.pick {
        let to = if last.pick == 0 { 1 } else { last.pick - 1 };
        branch = switch_variant(&branch, last.at, to);
    }
    let h = &mut branch[last.at];
    let mut variants = h.variants.take().unwrap_or_default();
    if last.pick < variants.len() {
        variants.remove(last.pick);
    }
    let mut variant = h.variant.unwrap_or(0);
    if variant > last.pick {
        variant -= 1;
    }
    if variants.len() > 1 {
        h.variants = Some(variants);
        h.variant = Some(variant);
    } else {
        h.variants = None;
        h.variant = None;
    }
    // Back to the branch that was on screen: switching back at the first pick
    // where the two parted brings all of it back, its own picks included.
    if let Some(parted) = before.iter().zip(&restore).position(|(c, r)| c.pick != r.pick) {
        branch = switch_variant(&branch, restore[parted].at, restore[parted].pick);
    }
    branch
}

pub async fn set_forks(forks: &[Fork], messages: Option<&[Message]>) -> Result<(), String> {
    invoke("set_forks", json!({ "forks": forks, "messages": messages })).await
}

pub async fn live_forks() -> Result<Vec<Fork>, String> {
    call("live_forks").await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(role: &str, content: &str) -> Turn {
        Turn::new(role, content)
    }

    /// user "q" answered "a1" then "a2" (on screen), with "next" said after a1.
    fn forked() -> Vec<Turn> {
        let mut answer = turn("assistant", "a2");
        answer.variants = Some(vec![
            Variant { content: "a1".into(), timing: None, tail: vec![turn("user", "next")] },
            Variant::default(),
        ]);
        answer.variant = Some(1);
        vec![turn("user", "q"), answer]
    }

    #[test]
    fn switching_brings_the_other_branch_back_and_keeps_this_one() {
        let there = switch_variant(&forked(), 1, 0);
        assert_eq!(there.iter().map(|t| t.content.as_str()).collect::<Vec<_>>(), ["q", "a1", "next"]);
        let back = switch_variant(&there, 1, 1);
        assert_eq!(back.iter().map(|t| t.content.as_str()).collect::<Vec<_>>(), ["q", "a2"]);
    }

    #[test]
    fn forks_survive_a_round_trip_through_the_backend_shape() {
        let turns = forked();
        let forks = collect_forks(&turns);
        assert_eq!(forks.len(), 1);
        assert_eq!(forks[0].from, 1);
        let main = vec![turn("user", "q"), turn("assistant", "a2")];
        let grafted = graft_forks(&main, &forks);
        assert_eq!(collect_forks(&grafted), forks);
    }

    #[test]
    fn each_branch_is_a_leaf_and_one_is_current() {
        let all = leaves(&forked());
        assert_eq!(all.len(), 2);
        assert_eq!(all.iter().filter(|l| l.current).count(), 1);
        let rest = remove_leaf(&forked(), &all[0]);
        assert!(rest[1].variants.is_none());
        assert_eq!(rest[1].content, "a2");
    }
}
