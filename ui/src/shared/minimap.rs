//! The shape of a conversation's forks, laid out for drawing.
//!
//! A lane across and a row down, like `git log --graph`: a row is a turn's
//! place in the conversation, so the answers one turn forked into sit side by
//! side on the same row. A fork's first answer keeps its lane; every other
//! way it went takes the next lane, branching off where the fork did. Lanes
//! don't move when another branch is put on screen. Nothing here decides
//! pixels — this only says how many lanes and rows there are and who connects
//! to whom.

use crate::shared::chat::Turn;
use crate::shared::forks::{switch_variant, Choice};

#[derive(Clone, Debug, PartialEq)]
pub struct MapNode {
    pub id: usize,
    /// Lane across the map: 0 is the first answer all the way down.
    pub x: usize,
    /// Row down the map: the turn's place in the conversation.
    pub y: usize,
    pub role: String,
    pub content: String,
    /// On the branch currently on screen.
    pub active: bool,
    /// A place a branch ends — the answer it ends on, or where it stops.
    pub leaf: bool,
    /// Picks from the screen that reach here.
    pub choices: Vec<Choice>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MapEdge {
    pub from: usize,
    pub to: usize,
    pub active: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MapLayout {
    pub nodes: Vec<MapNode>,
    pub edges: Vec<MapEdge>,
    /// Distinct branch ends.
    pub leaves: usize,
    /// Lanes used, so a drawing knows how wide it is.
    pub lanes: usize,
    /// Rows used, so a drawing knows how tall it is.
    pub rows: usize,
}

#[derive(Default)]
struct Build {
    nodes: Vec<MapNode>,
    edges: Vec<MapEdge>,
    lane: usize,
    rows: usize,
}

impl Build {
    fn emit(
        &mut self,
        t: &Turn,
        x: usize,
        y: usize,
        choices: &[Choice],
        active: bool,
        parent: Option<usize>,
    ) -> usize {
        self.lane = self.lane.max(x);
        self.rows = self.rows.max(y + 1);
        let id = self.nodes.len();
        self.nodes.push(MapNode {
            id,
            x,
            y,
            role: t.role.clone(),
            content: t.content.clone(),
            active,
            leaf: false,
            choices: choices.to_vec(),
        });
        if let Some(from) = parent {
            self.edges.push(MapEdge { from, to: id, active });
        }
        id
    }

    /// Walk one branch, returning the ids of the ends it reaches.
    fn walk(
        &mut self,
        branch: &[Turn],
        start: usize,
        choices: &[Choice],
        active: bool,
        x: usize,
        parent: Option<usize>,
    ) -> Vec<usize> {
        let mut cur = parent;
        for i in start..branch.len() {
            let t = &branch[i];
            let variants = t.variants.as_ref().map_or(0, Vec::len);
            if variants < 2 {
                cur = Some(self.emit(t, x, i, choices, active, cur));
                continue;
            }
            let shown = t.variant.unwrap_or(0);
            let mut ends = Vec::new();
            // Lanes follow the answers' order, not which is on screen: picking
            // a branch lights it where it is instead of swapping it onto the
            // spine.
            for k in 0..variants {
                let current = k == shown;
                let theme = switch_variant(branch, i, k);
                // The first answer keeps this lane; each later one takes the next.
                let cx = if k == 0 {
                    x
                } else {
                    self.lane += 1;
                    self.lane
                };
                let mut pick = choices.to_vec();
                pick.push(Choice { at: i, pick: k });
                let id = self.emit(&theme[i], cx, i, &pick, active && current, cur);
                let tail = self.walk(&theme, i + 1, &pick, active && current, cx, Some(id));
                if tail.is_empty() {
                    ends.push(id);
                } else {
                    ends.extend(tail);
                }
            }
            return ends;
        }
        cur.into_iter().collect()
    }
}

pub fn map_layout(turns: &[Turn]) -> MapLayout {
    let mut b = Build::default();
    let ends = b.walk(turns, 0, &[], true, 0, None);
    for id in &ends {
        if let Some(n) = b.nodes.get_mut(*id) {
            n.leaf = true;
        }
    }
    MapLayout { nodes: b.nodes, edges: b.edges, leaves: ends.len(), lanes: b.lane + 1, rows: b.rows }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::forks::Variant;

    #[test]
    fn a_fork_takes_a_lane_and_shares_its_row() {
        let mut answer = Turn::new("assistant", "a2");
        answer.variants = Some(vec![
            Variant { content: "a1".into(), timing: None, tail: vec![Turn::new("user", "next")] },
            Variant::default(),
        ]);
        answer.variant = Some(1);
        let layout = map_layout(&[Turn::new("user", "q"), answer]);
        assert_eq!((layout.lanes, layout.rows, layout.leaves), (2, 3, 2));
        let a1 = layout.nodes.iter().find(|n| n.content == "a1").unwrap();
        let a2 = layout.nodes.iter().find(|n| n.content == "a2").unwrap();
        assert_eq!((a1.x, a1.y, a1.active), (0, 1, false));
        assert_eq!((a2.x, a2.y, a2.active, a2.leaf), (1, 1, true, true));
    }
}
