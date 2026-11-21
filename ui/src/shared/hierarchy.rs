//! The idea hierarchy as plain logic: which ideas sit under which main idea,
//! and the rows the Ideas tab draws from that.
//!
//! A main idea is a larger idea the ideas beneath it ("sparks") point at, so
//! the structure runs the other way from a tree of headings: many branches
//! merge upward. It is a graph rather than a strict tree. An idea may sit under
//! several main ideas, and shows under each. The backend refuses a cycle, but
//! everything here still walks with a visited set and a depth cap, so a list
//! that somehow holds one draws a finite picture instead of hanging the window.
//!
//! Nothing here draws or calls the backend: the components feed it the ideas
//! `list_ideas` sent and draw the rows it returns.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

pub use crate::shared::notes::is_strong;

use crate::shared::ideas::Idea;

/// How deep a branch is followed. A thought that stacks twelve larger thoughts
/// on top of each other is a loop in disguise, and an indent that deep is
/// unreadable anyway.
pub const MAX_DEPTH: usize = 12;

/// An idea named by its id and what to call it, for lists that offer it.
#[derive(Clone, Debug, PartialEq)]
pub struct IdeaRef {
    pub id: i64,
    pub title: String,
}

pub fn is_main(idea: &Idea) -> bool {
    idea.kind == "main"
}

/// What an idea is called in a list: its short title, or its claim when it has
/// none.
pub fn idea_title(idea: &Idea) -> String {
    let title = idea.title.trim();
    if title.is_empty() {
        idea.claim.trim().to_string()
    } else {
        title.to_string()
    }
}

/// Strong ones first, then the newest (a later id is a later idea).
fn rank(idea: &Idea) -> (bool, i64) {
    (is_strong(idea.quality), idea.id)
}

/// Which main ideas are open or shut, where the person has said so. An id that
/// is not here is open if it is a main idea at the top, and shut otherwise.
pub type Folds = HashMap<i64, bool>;

pub fn is_open(folds: &Folds, id: i64, depth: usize, main: bool) -> bool {
    folds.get(&id).copied().unwrap_or(depth == 0 && main)
}

/// The ideas and the links between them, read from whichever end named the link.
///
/// Both ends are checked against the list: a link to an idea that was not sent
/// (set aside, or filtered out) does not exist as far as the picture goes.
pub struct Forest<'a> {
    by_id: HashMap<i64, &'a Idea>,
    kids: HashMap<i64, Vec<i64>>,
    parents: HashMap<i64, Vec<i64>>,
}

impl<'a> Forest<'a> {
    pub fn of(ideas: &'a [Idea]) -> Self {
        let by_id: HashMap<i64, &Idea> = ideas.iter().map(|i| (i.id, i)).collect();
        let mut seen: HashSet<(i64, i64)> = HashSet::new();
        let mut kids: HashMap<i64, Vec<i64>> = HashMap::new();
        let mut parents: HashMap<i64, Vec<i64>> = HashMap::new();
        let mut add = |parent: i64, child: i64| {
            if parent == child
                || !by_id.contains_key(&parent)
                || !by_id.contains_key(&child)
                || !seen.insert((parent, child))
            {
                return;
            }
            kids.entry(parent).or_default().push(child);
            parents.entry(child).or_default().push(parent);
        };
        for idea in ideas {
            for &child in &idea.children {
                add(idea.id, child);
            }
            for &parent in &idea.parents {
                add(parent, idea.id);
            }
        }
        // Ordered once, so every level reads the same way.
        for list in kids.values_mut().chain(parents.values_mut()) {
            sort_best_first(list, &by_id);
        }
        Self { by_id, kids, parents }
    }

    pub fn idea(&self, id: i64) -> Option<&'a Idea> {
        self.by_id.get(&id).copied()
    }

    /// The ideas directly under `id`, best first.
    pub fn kids(&self, id: i64) -> &[i64] {
        self.kids.get(&id).map_or(&[], Vec::as_slice)
    }

    /// The main ideas directly above `id`.
    pub fn parents(&self, id: i64) -> &[i64] {
        self.parents.get(&id).map_or(&[], Vec::as_slice)
    }

    /// Every distinct idea beneath `id`, however deep. Never counts `id` itself.
    pub fn beneath(&self, id: i64) -> HashSet<i64> {
        let mut seen: HashSet<i64> = HashSet::new();
        let mut stack: Vec<i64> = self.kids(id).to_vec();
        while let Some(next) = stack.pop() {
            if next == id || !seen.insert(next) {
                continue;
            }
            stack.extend_from_slice(self.kids(next));
        }
        seen
    }

    /// Whether `to` is somewhere beneath `from`.
    pub fn reaches(&self, from: i64, to: i64) -> bool {
        self.beneath(from).contains(&to)
    }

    /// Main ideas that sit under nothing: the tops of the branches.
    pub fn roots(&self) -> Vec<i64> {
        let mut ids: Vec<i64> = self
            .by_id
            .values()
            .filter(|i| is_main(i) && self.parents(i.id).is_empty())
            .map(|i| i.id)
            .collect();
        self.sort(&mut ids);
        ids
    }

    /// Extracted ideas that sit under nothing yet.
    pub fn ungathered(&self) -> Vec<i64> {
        let mut ids: Vec<i64> = self
            .by_id
            .values()
            .filter(|i| !is_main(i) && self.parents(i.id).is_empty())
            .map(|i| i.id)
            .collect();
        self.sort(&mut ids);
        ids
    }

    fn sort(&self, ids: &mut [i64]) {
        sort_best_first(ids, &self.by_id);
    }
}

fn sort_best_first(ids: &mut [i64], by_id: &HashMap<i64, &Idea>) {
    ids.sort_by_key(|id| Reverse(by_id.get(id).map_or((false, *id), |i| rank(i))));
}

/// One idea as the hierarchy draws it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Unique to this place in the tree: an idea under two main ideas is two
    /// rows with two keys.
    pub key: String,
    pub id: i64,
    pub depth: usize,
    /// The main idea this row hangs under. `None` at the top, and in the list
    /// of ideas not yet gathered.
    pub under: Option<i64>,
    pub main: bool,
    pub title: String,
    /// The subject colour of an extracted idea.
    pub tag: String,
    pub made_by: String,
    pub quality: Option<f64>,
    pub quality_why: String,
    /// How many ideas sit directly under it.
    pub sparks: usize,
    /// How many distinct ideas sit anywhere beneath it.
    pub beneath: usize,
    /// How many other main ideas it also sits under.
    pub also_under: usize,
    /// Every main idea directly above it, for "detach from".
    pub parents: Vec<i64>,
    /// Its sparks are drawn below it.
    pub open: bool,
    /// It has sparks that are not drawn, because the branch hit `MAX_DEPTH`.
    pub capped: bool,
}

/// What a line of the Ideas hierarchy is: an idea, or the heading over the
/// ideas not yet gathered under anything.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Row(Row),
    Ungathered { count: usize, open: bool },
}

/// The visible lines, top to bottom: the tops of the branches with whatever is
/// open beneath them, then the heading over the ideas not yet gathered and, if
/// that is open, those ideas.
pub fn flatten(ideas: &[Idea], folds: &Folds, ungathered_open: bool) -> Vec<Line> {
    let forest = Forest::of(ideas);
    let mut out: Vec<Line> = Vec::new();
    let mut path: Vec<i64> = Vec::new();
    for id in forest.roots() {
        walk(&forest, folds, id, 0, None, "", &mut path, &mut out);
    }
    let loose = forest.ungathered();
    if !loose.is_empty() {
        out.push(Line::Ungathered { count: loose.len(), open: ungathered_open });
        if ungathered_open {
            for id in loose {
                walk(&forest, folds, id, 0, None, "u", &mut path, &mut out);
            }
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn walk(
    forest: &Forest,
    folds: &Folds,
    id: i64,
    depth: usize,
    under: Option<i64>,
    prefix: &str,
    path: &mut Vec<i64>,
    out: &mut Vec<Line>,
) {
    let Some(idea) = forest.idea(id) else { return };
    let main = is_main(idea);
    // A spark already on this path would be an idea above itself.
    let kids: Vec<i64> = forest.kids(id).iter().copied().filter(|k| !path.contains(k) && *k != id).collect();
    let capped = depth >= MAX_DEPTH && !kids.is_empty();
    let open = main && !kids.is_empty() && !capped && is_open(folds, id, depth, main);
    let key = format!("{prefix}/{id}");
    out.push(Line::Row(Row {
        key: key.clone(),
        id,
        depth,
        under,
        main,
        title: idea_title(idea),
        tag: idea.tag.clone(),
        made_by: idea.made_by.clone(),
        quality: idea.quality,
        quality_why: idea.quality_why.clone(),
        sparks: kids.len(),
        beneath: if main { forest.beneath(id).len() } else { 0 },
        also_under: forest.parents(id).len().saturating_sub(1),
        parents: forest.parents(id).to_vec(),
        open,
        capped,
    }));
    if open {
        path.push(id);
        for kid in kids {
            walk(forest, folds, kid, depth + 1, Some(id), &key, path, out);
        }
        path.pop();
    }
}

/// How many ideas sit under no main idea.
pub fn ungathered_count(ideas: &[Idea]) -> usize {
    Forest::of(ideas).ungathered().len()
}

/// The main ideas `child` could be put under: not itself, not one it is already
/// under, and not one of its own sparks (that would make a loop). By title.
pub fn parent_choices(ideas: &[Idea], child: i64) -> Vec<IdeaRef> {
    let forest = Forest::of(ideas);
    let beneath = forest.beneath(child);
    let mut out: Vec<IdeaRef> = ideas
        .iter()
        .filter(|i| {
            is_main(i)
                && i.id != child
                && !forest.parents(child).contains(&i.id)
                && !beneath.contains(&i.id)
        })
        .map(|i| IdeaRef { id: i.id, title: idea_title(i) })
        .collect();
    by_title(&mut out);
    out
}

/// The ideas that could become sparks of the main idea `parent`: not itself,
/// not one already beneath it, and not one it sits under (a loop). By title.
pub fn spark_choices(ideas: &[Idea], parent: i64) -> Vec<IdeaRef> {
    let forest = Forest::of(ideas);
    let mut out: Vec<IdeaRef> = ideas
        .iter()
        .filter(|i| {
            i.id != parent && !forest.kids(parent).contains(&i.id) && !forest.reaches(i.id, parent)
        })
        .map(|i| IdeaRef { id: i.id, title: idea_title(i) })
        .collect();
    by_title(&mut out);
    out
}

fn by_title(refs: &mut [IdeaRef]) {
    refs.sort_by_cached_key(|r| (r.title.to_lowercase(), r.id));
}

/// Name these ideas, keeping their order. One that is not in the list is still
/// named, plainly, so a count never loses a member.
pub fn refs_for(ids: &[i64], ideas: &[Idea]) -> Vec<IdeaRef> {
    let known: HashMap<i64, &Idea> = ideas.iter().map(|i| (i.id, i)).collect();
    ids.iter()
        .map(|id| IdeaRef {
            id: *id,
            title: known.get(id).map_or_else(|| format!("Idea {id}"), |i| idea_title(i)),
        })
        .collect()
}

/// Every idea in the list, named, for a window that looks titles up.
pub fn all_refs(ideas: &[Idea]) -> Vec<IdeaRef> {
    ideas.iter().map(|i| IdeaRef { id: i.id, title: idea_title(i) }).collect()
}

/// Add `id` to the selection, or take it out if it is already there. The order
/// ideas were picked in is kept.
pub fn toggle_selected(selected: &mut Vec<i64>, id: i64) {
    match selected.iter().position(|s| *s == id) {
        Some(at) => {
            selected.remove(at);
        }
        None => selected.push(id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idea(id: i64, kind: &str, parents: &[i64], children: &[i64], quality: Option<f64>) -> Idea {
        Idea {
            id,
            claim: format!("claim {id}"),
            title: format!("idea {id}"),
            tag: String::new(),
            evidence: Vec::new(),
            addenda: Vec::new(),
            kind: kind.to_string(),
            made_by: if kind == "main" { "person" } else { "model" }.to_string(),
            parents: parents.to_vec(),
            children: children.to_vec(),
            quality,
            quality_why: String::new(),
        }
    }

    fn rows(lines: &[Line]) -> Vec<&Row> {
        lines
            .iter()
            .filter_map(|l| match l {
                Line::Row(r) => Some(r),
                Line::Ungathered { .. } => None,
            })
            .collect()
    }

    fn ids(lines: &[Line]) -> Vec<i64> {
        rows(lines).iter().map(|r| r.id).collect()
    }

    #[test]
    fn strong_means_seven_tenths_and_up() {
        assert!(is_strong(Some(0.7)));
        assert!(is_strong(Some(0.93)));
        assert!(!is_strong(Some(0.69)));
        assert!(!is_strong(None));
    }

    #[test]
    fn a_level_reads_strong_first_then_newest() {
        let ideas = vec![
            idea(10, "main", &[], &[1, 2, 3, 4], None),
            idea(1, "extracted", &[10], &[], None),
            idea(2, "extracted", &[10], &[], Some(0.9)),
            idea(3, "extracted", &[10], &[], Some(0.4)),
            idea(4, "extracted", &[10], &[], Some(0.8)),
        ];
        // 4 and 2 are strong, the newer first; then 3 and 1, the newer first.
        assert_eq!(ids(&flatten(&ideas, &Folds::new(), false)), [10, 4, 2, 3, 1]);
    }

    #[test]
    fn top_mains_are_open_and_lower_ones_shut_until_asked() {
        let ideas = vec![
            idea(20, "main", &[], &[10], None),
            idea(10, "main", &[20], &[1], None),
            idea(1, "extracted", &[10], &[], None),
        ];
        let shut = flatten(&ideas, &Folds::new(), false);
        assert_eq!(ids(&shut), [20, 10]);
        let (top, mid) = (rows(&shut)[0].clone(), rows(&shut)[1].clone());
        assert!(top.open && !mid.open);
        assert_eq!((top.sparks, top.beneath), (1, 2));
        assert_eq!((mid.sparks, mid.beneath, mid.depth), (1, 1, 1));

        let mut folds = Folds::new();
        folds.insert(10, true);
        assert_eq!(ids(&flatten(&ideas, &folds, false)), [20, 10, 1]);
        folds.insert(20, false);
        assert_eq!(ids(&flatten(&ideas, &folds, false)), [20]);
    }

    #[test]
    fn an_idea_under_two_mains_shows_under_both_and_counts_the_other() {
        let ideas = vec![
            idea(10, "main", &[], &[1], None),
            idea(11, "main", &[], &[1, 2], None),
            idea(1, "extracted", &[10, 11], &[], None),
            idea(2, "extracted", &[11], &[], None),
        ];
        let lines = flatten(&ideas, &Folds::new(), false);
        let shared: Vec<&Row> = rows(&lines).into_iter().filter(|r| r.id == 1).collect();
        assert_eq!(shared.len(), 2);
        assert!(shared.iter().all(|r| r.also_under == 1));
        assert_ne!(shared[0].key, shared[1].key);
        let mut unders: Vec<Option<i64>> = shared.iter().map(|r| r.under).collect();
        unders.sort();
        assert_eq!(unders, [Some(10), Some(11)]);
        let single = rows(&lines).into_iter().find(|r| r.id == 2).unwrap().clone();
        assert_eq!(single.also_under, 0);
    }

    #[test]
    fn a_link_is_read_from_either_end() {
        // Only the child names the link; the parent's list is empty.
        let ideas = vec![idea(10, "main", &[], &[], None), idea(1, "extracted", &[10], &[], None)];
        assert_eq!(ids(&flatten(&ideas, &Folds::new(), false)), [10, 1]);
        // And only the parent names it.
        let ideas = vec![idea(10, "main", &[], &[1], None), idea(1, "extracted", &[], &[], None)];
        assert_eq!(ids(&flatten(&ideas, &Folds::new(), false)), [10, 1]);
    }

    #[test]
    fn a_loop_is_walked_once_and_does_not_hang() {
        // 20 sits over 10 and 11; 10 and 11 name each other as sparks.
        let ideas = vec![
            idea(20, "main", &[], &[10], None),
            idea(10, "main", &[20, 11], &[11], None),
            idea(11, "main", &[10], &[10], None),
        ];
        let mut folds = Folds::new();
        folds.insert(10, true);
        folds.insert(11, true);
        let lines = flatten(&ideas, &folds, false);
        assert_eq!(ids(&lines), [20, 10, 11]);
        let forest = Forest::of(&ideas);
        assert!(forest.reaches(10, 11) && forest.reaches(11, 10));
        // Never counts itself, though its spark names it back.
        assert_eq!(forest.beneath(10), HashSet::from([11]));
    }

    #[test]
    fn a_link_to_itself_or_to_nothing_is_ignored() {
        let ideas = vec![idea(10, "main", &[], &[10, 99], None)];
        let lines = flatten(&ideas, &Folds::new(), false);
        assert_eq!(ids(&lines), [10]);
        assert_eq!(rows(&lines)[0].sparks, 0);
    }

    #[test]
    fn a_branch_stops_at_the_depth_cap() {
        // 1 over 2 over 3 ... over 15, everything open.
        let n = 15;
        let ideas: Vec<Idea> = (1..=n)
            .map(|i| {
                let parents = if i > 1 { vec![i - 1] } else { Vec::new() };
                let children = if i < n { vec![i + 1] } else { Vec::new() };
                idea(i, "main", &parents, &children, None)
            })
            .collect();
        let folds: Folds = (1..=n).map(|i| (i, true)).collect();
        let lines = flatten(&ideas, &folds, false);
        let drawn = rows(&lines);
        assert_eq!(drawn.len(), MAX_DEPTH + 1);
        let last = drawn.last().unwrap();
        assert_eq!(last.depth, MAX_DEPTH);
        assert!(last.capped && !last.open);
        assert!(drawn.iter().take(MAX_DEPTH).all(|r| !r.capped));
    }

    #[test]
    fn ideas_under_nothing_wait_under_a_heading_that_can_be_shut() {
        let ideas = vec![
            idea(10, "main", &[], &[1], None),
            idea(1, "extracted", &[10], &[], None),
            idea(2, "extracted", &[], &[], None),
            idea(3, "extracted", &[], &[], Some(0.8)),
        ];
        let shut = flatten(&ideas, &Folds::new(), false);
        assert_eq!(shut.last(), Some(&Line::Ungathered { count: 2, open: false }));
        assert_eq!(ids(&shut), [10, 1]);

        let open = flatten(&ideas, &Folds::new(), true);
        assert_eq!(open[open.len() - 3], Line::Ungathered { count: 2, open: true });
        // Strong first.
        assert_eq!(ids(&open), [10, 1, 3, 2]);
        let loose = rows(&open).into_iter().find(|r| r.id == 3).unwrap().clone();
        assert!(loose.under.is_none() && loose.depth == 0 && !loose.main);
        assert_eq!(ungathered_count(&ideas), 2);
    }

    #[test]
    fn with_no_main_ideas_everything_is_ungathered() {
        let ideas = vec![idea(1, "extracted", &[], &[], None), idea(2, "extracted", &[], &[], None)];
        assert_eq!(flatten(&ideas, &Folds::new(), false), [Line::Ungathered { count: 2, open: false }]);
        assert!(flatten(&[], &Folds::new(), true).is_empty());
    }

    #[test]
    fn a_main_idea_whose_parent_is_not_in_the_list_is_a_top() {
        let ideas = vec![idea(10, "main", &[77], &[], None)];
        let lines = flatten(&ideas, &Folds::new(), false);
        assert_eq!(ids(&lines), [10]);
        assert_eq!(rows(&lines)[0].also_under, 0);
    }

    #[test]
    fn the_picker_for_a_parent_leaves_out_loops_and_what_is_already_so() {
        let ideas = vec![
            idea(30, "main", &[], &[20], None),
            idea(20, "main", &[30], &[10], None),
            idea(10, "main", &[20], &[1], None),
            idea(11, "main", &[], &[], None),
            idea(1, "extracted", &[10], &[], None),
        ];
        // For 20: not itself, not 30 (already over it), not 10 (beneath it).
        assert_eq!(parent_choices(&ideas, 20).iter().map(|r| r.id).collect::<Vec<_>>(), [11]);
        // For the spark 1: 10 is already its parent; 30, 20 and 11 are free.
        assert_eq!(parent_choices(&ideas, 1).iter().map(|r| r.id).collect::<Vec<_>>(), [11, 20, 30]);
    }

    #[test]
    fn the_picker_for_a_spark_leaves_out_ancestors_and_members() {
        let ideas = vec![
            idea(30, "main", &[], &[20], None),
            idea(20, "main", &[30], &[10], None),
            idea(10, "main", &[20], &[1], None),
            idea(1, "extracted", &[10], &[], None),
            idea(2, "extracted", &[], &[], None),
        ];
        // For 20: not itself, not 10 (a spark already), not 1 under it (that
        // is its spark's spark, which may still be added), not 30 (over it).
        let free: Vec<i64> = spark_choices(&ideas, 20).iter().map(|r| r.id).collect();
        assert!(free.contains(&1) && free.contains(&2));
        assert!(!free.contains(&20) && !free.contains(&10) && !free.contains(&30));
    }

    #[test]
    fn choices_are_listed_by_title_without_regard_to_case() {
        let mut a = idea(1, "main", &[], &[], None);
        a.title = "banana".to_string();
        let mut b = idea(2, "main", &[], &[], None);
        b.title = "Apple".to_string();
        let mut c = idea(3, "extracted", &[], &[], None);
        c.title = String::new();
        c.claim = "cherry pie".to_string();
        let ideas = vec![a, b, c];
        let titles: Vec<String> = spark_choices(&ideas, 99).into_iter().map(|r| r.title).collect();
        assert_eq!(titles, ["Apple", "banana", "cherry pie"]);
    }

    #[test]
    fn named_refs_keep_their_order_and_never_lose_a_member() {
        let ideas = vec![idea(1, "extracted", &[], &[], None), idea(2, "extracted", &[], &[], None)];
        let named = refs_for(&[2, 9, 1], &ideas);
        assert_eq!(named.iter().map(|r| r.title.as_str()).collect::<Vec<_>>(), ["idea 2", "Idea 9", "idea 1"]);
        assert_eq!(all_refs(&ideas).len(), 2);
    }

    #[test]
    fn selecting_twice_unselects_and_keeps_the_order_picked() {
        let mut picked: Vec<i64> = Vec::new();
        for id in [5, 3, 8, 3, 1] {
            toggle_selected(&mut picked, id);
        }
        assert_eq!(picked, [5, 8, 1]);
    }
}
