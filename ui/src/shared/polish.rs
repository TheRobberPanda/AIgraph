//! The Editor menu's logic, with no drawing and no browser in it: what can be
//! asked of the model, which paragraphs a run takes, how paragraphs are told apart
//! (`data-pid`), how a split paragraph is cut and held together (`data-split`)
//! and what a run did.
//!
//! `components/notes/editor_menu.rs` reads the page into the plain shapes here,
//! asks these functions what to do, and does it. Keeping the decisions apart from
//! the DOM is what lets them be tested.

use std::collections::HashSet;

/// The attribute that gives a block its stable id. The backend reads and writes
/// it on save (`notes::assign_pids`); versions and comments are tied to it.
pub const PID_ATTR: &str = "data-pid";

/// The attribute on a paragraph the editor split off another, while the writer
/// has not accepted or denied the split: the id of the one it came from. The
/// backend keeps it on save.
pub const SPLIT_ATTR: &str = "data-split";

/// The attribute that makes a paragraph a list item. The backend keeps it on save
/// (`notes::Kind::Item`) and writes `- ` for it in Markdown.
pub const ITEM_ATTR: &str = "data-li";

/// A paragraph with fewer words than this is left alone (the backend refuses it
/// too: `notes::polish::MIN_WORDS`).
pub const MIN_WORDS: usize = 3;

/// What the editor can be asked to do. The names are the backend's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Punctuation,
    Simplify,
    Repetition,
    Split,
    Inductive,
    Deductive,
    Notes,
}

impl Task {
    /// In menu order.
    pub const ALL: [Task; 7] = [
        Task::Punctuation,
        Task::Simplify,
        Task::Repetition,
        Task::Split,
        Task::Inductive,
        Task::Deductive,
        Task::Notes,
    ];

    /// The two reasoning orders: one at most is ticked, since each undoes the
    /// other (the backend refuses both).
    pub const ORDERS: [Task; 2] = [Task::Inductive, Task::Deductive];

    pub fn is_order(self) -> bool {
        Task::ORDERS.contains(&self)
    }

    pub fn name(self) -> &'static str {
        match self {
            Task::Punctuation => "punctuation",
            Task::Simplify => "simplify",
            Task::Repetition => "repetition",
            Task::Split => "split",
            Task::Inductive => "inductive",
            Task::Deductive => "deductive",
            Task::Notes => "notes",
        }
    }

    pub fn from_name(name: &str) -> Option<Task> {
        Task::ALL.into_iter().find(|t| t.name() == name.trim())
    }

    /// The i18n key of the task's name in the menu.
    pub fn label_key(self) -> &'static str {
        match self {
            Task::Punctuation => "notes_ed_punct",
            Task::Simplify => "notes_ed_simplify",
            Task::Repetition => "notes_ed_repeat",
            Task::Split => "notes_ed_split",
            Task::Inductive => "notes_ed_inductive",
            Task::Deductive => "notes_ed_deductive",
            Task::Notes => "notes_ed_notes",
        }
    }

    /// The i18n key of the line that says what it does. Split's is not a line in
    /// the menu but the hint on hovering its row.
    pub fn hint_key(self) -> &'static str {
        match self {
            Task::Punctuation => "notes_ed_punct_hint",
            Task::Simplify => "notes_ed_simplify_hint",
            Task::Repetition => "notes_ed_repeat_hint",
            Task::Split => "notes_ed_split_tip",
            Task::Inductive => "notes_ed_inductive_hint",
            Task::Deductive => "notes_ed_deductive_hint",
            Task::Notes => "notes_ed_notes_hint",
        }
    }
}

/// The ticked tasks as the waves of a run, in the order they go in: punctuation
/// first, then the plainer wording, then what is repeated, then the reasoning
/// order, then the split (once what a paragraph says is settled, it is cut where
/// it breaks), and the editor's notes last, since they say what is left to say
/// about the paragraph as it now reads. Not the menu's order, which has the split
/// before the reasoning order. Each task once, even if it was ticked twice.
pub fn wave_order(ticked: &[Task]) -> Vec<Task> {
    const WAVES: [Task; 7] = [
        Task::Punctuation,
        Task::Simplify,
        Task::Repetition,
        Task::Inductive,
        Task::Deductive,
        Task::Split,
        Task::Notes,
    ];
    WAVES.into_iter().filter(|t| ticked.contains(t)).collect()
}

/// Tick or untick one thing. Ticking a reasoning order unticks the other.
pub fn set_task(ticked: &mut Vec<Task>, task: Task, on: bool) {
    ticked.retain(|t| *t != task && !(on && task.is_order() && t.is_order()));
    if on {
        ticked.push(task);
    }
}

/// The ticks as they are remembered: the names, comma between, in menu order.
pub fn tasks_to_stored(ticked: &[Task]) -> String {
    Task::ALL
        .into_iter()
        .filter(|t| ticked.contains(t))
        .map(Task::name)
        .collect::<Vec<_>>()
        .join(",")
}

/// The ticks read back. Nothing remembered means the default, punctuation; what
/// was remembered is taken as it is, so that unticking everything stays unticked.
/// Only a stored set with both reasoning orders is cut to the first of them.
pub fn tasks_from_stored(stored: Option<&str>) -> Vec<Task> {
    let Some(s) = stored else { return vec![Task::Punctuation] };
    let mut out: Vec<Task> = Vec::new();
    for task in Task::ALL {
        let named = s.split(',').any(|n| Task::from_name(n) == Some(task));
        if named && !(task.is_order() && out.iter().any(|t| t.is_order())) {
            out.push(task);
        }
    }
    out
}

// ── which paragraphs ────────────────────────────────────────────────────────

/// One top-level block of the page, as a run sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockInfo {
    /// The tag, in lower case: `p`, `h1`, `blockquote`…
    pub tag: String,
    pub text: String,
    /// Something in it still waits for the writer: pending AI text (yellow), or
    /// it is part of a split.
    pub pending: bool,
}

/// How many words a text has, the way the backend counts them: stretches of text
/// with a letter or a digit in them.
pub fn word_count(text: &str) -> usize {
    text.split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

/// What a run will do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Indices into the blocks, in page order.
    pub jobs: Vec<usize>,
    /// Paragraphs that would have been worked on but are pending already: left
    /// alone, so changes do not stack, and counted for the final notice.
    pub yellow: usize,
}

/// The paragraphs a run takes: only `p` blocks (headings and quotations are left
/// alone) with at least [`MIN_WORDS`] words, inside `scope` when there is one
/// (the first and last block, inclusive), and with nothing pending.
pub fn plan(blocks: &[BlockInfo], scope: Option<(usize, usize)>) -> Plan {
    let (first, last) = scope.unwrap_or((0, usize::MAX));
    let mut out = Plan { jobs: Vec::new(), yellow: 0 };
    for (i, b) in blocks.iter().enumerate() {
        if i < first || i > last || b.tag != "p" || word_count(&b.text) < MIN_WORDS {
            continue;
        }
        if b.pending {
            out.yellow += 1;
        } else {
            out.jobs.push(i);
        }
    }
    out
}

/// The blocks a selection touches, from the block its start is in to the one its
/// end is in. `None` when nothing is selected (a caret), which is the whole note.
pub fn selection_scope(start: Option<usize>, end: Option<usize>, blocks: usize) -> Option<(usize, usize)> {
    let (a, b) = (start?, end?);
    if blocks == 0 {
        return None;
    }
    let (first, last) = (a.min(b), a.max(b));
    Some((first.min(blocks - 1), last.min(blocks - 1)))
}

/// How many paragraphs a scope covers, for the menu's line.
pub fn scope_len(scope: (usize, usize)) -> usize {
    scope.1 - scope.0 + 1
}

/// The words either side of block `at`, for the model to read and not change:
/// the block before and the block after, whatever they are.
pub fn neighbours(blocks: &[BlockInfo], at: usize) -> (String, String) {
    let text = |i: Option<usize>| i.and_then(|i| blocks.get(i)).map(|b| b.text.clone()).unwrap_or_default();
    (text(at.checked_sub(1)), text(at.checked_add(1)))
}

// ── paragraph ids ───────────────────────────────────────────────────────────

/// An id is lowercase letters and digits, six to sixteen: the backend's rule
/// (`notes::valid_pid`), which is also what is safe in a CSS attribute selector.
pub fn valid_pid(pid: &str) -> bool {
    (6..=16).contains(&pid.len()) && pid.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

/// Which blocks need an id of their own, and what it should be. `have` is each
/// block's `data-pid` as the page holds it. A block with none, with one that is
/// not valid, or with one an earlier block holds (pressing Enter copies a
/// paragraph's attributes onto the new one) gets `Some(fresh)`; the rest are
/// `None`, which means they are left as they are. The first holder keeps its id.
pub fn fix_pids(have: &[Option<String>], mut fresh: impl FnMut() -> String) -> Vec<Option<String>> {
    let mut used: HashSet<String> = HashSet::new();
    let mut needs: Vec<bool> = Vec::with_capacity(have.len());
    for pid in have {
        match pid {
            Some(p) if valid_pid(p) && !used.contains(p) => {
                used.insert(p.clone());
                needs.push(false);
            }
            _ => needs.push(true),
        }
    }
    needs
        .into_iter()
        .map(|need| {
            need.then(|| {
                // A generator that repeats itself must not hang the page.
                for _ in 0..8 {
                    let p = fresh();
                    if valid_pid(&p) && !used.contains(&p) {
                        used.insert(p.clone());
                        return p;
                    }
                }
                let mut n = used.len();
                loop {
                    let p = format!("pid{n:06}");
                    if used.insert(p.clone()) {
                        return p;
                    }
                    n += 1;
                }
            })
        })
        .collect()
}

// ── split paragraphs ────────────────────────────────────────────────────────

/// A reply's paragraphs, one a line. A reply that is not a split is one.
pub fn reply_parts(text: &str) -> Vec<&str> {
    text.split('\n').map(str::trim).filter(|p| !p.is_empty()).collect()
}

/// Do `texts`, read one after another, say the words of `other`, however either
/// is spaced? Asked of a split to tell whether it only moved the breaks.
pub fn same_words<S: AsRef<str>>(texts: &[S], other: &str) -> bool {
    texts.iter().flat_map(|t| t.as_ref().split_whitespace()).eq(other.split_whitespace())
}

/// Where each part after the first begins in `text`, in UTF-16 units (what a
/// page measures its text nodes in), going by how many words each part has.
/// `None` when `text` does not hold exactly as many words as the parts, so that a
/// paragraph is never cut in a place that was only guessed.
pub fn part_starts(text: &str, parts: &[&str]) -> Option<Vec<u32>> {
    let mut words = Vec::new();
    let (mut at, mut in_word) = (0u32, false);
    for c in text.chars() {
        if !c.is_whitespace() && !in_word {
            words.push(at);
        }
        in_word = !c.is_whitespace();
        at += c.len_utf16() as u32;
    }
    let counts: Vec<usize> = parts.iter().map(|p| p.split_whitespace().count()).collect();
    if counts.contains(&0) || counts.iter().sum::<usize>() != words.len() {
        return None;
    }
    let mut before = 0;
    Some(
        counts
            .iter()
            .take(counts.len().saturating_sub(1))
            .map(|n| {
                before += n;
                words[before]
            })
            .collect(),
    )
}

/// What a block says about splits: its own id, and the id it was split off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SplitMark {
    pub pid: Option<String>,
    pub from: Option<String>,
}

/// One split waiting for the writer, by block index: the paragraph that was split
/// and the ones split off it that directly follow it. The writer settles it as
/// one change. `head` is `None` for a split-off paragraph whose head is gone, or
/// has had something put between them: it stands alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitGroup {
    pub head: Option<usize>,
    pub followers: Vec<usize>,
}

/// The pending splits of a page, in page order.
pub fn split_groups(marks: &[SplitMark]) -> Vec<SplitGroup> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < marks.len() {
        if marks[i].from.is_some() {
            out.push(SplitGroup { head: None, followers: vec![i] });
            i += 1;
            continue;
        }
        let mut end = i + 1;
        if let Some(pid) = &marks[i].pid {
            while marks.get(end).is_some_and(|m| m.from.as_ref() == Some(pid)) {
                end += 1;
            }
        }
        if end > i + 1 {
            out.push(SplitGroup { head: Some(i), followers: (i + 1..end).collect() });
        }
        i = end;
    }
    out
}

/// Is block `at` any side of a split not yet settled? Also true of a head that has
/// had something put between it and what was split off: its kept original still
/// holds the whole paragraph, so nothing may be kept over it.
pub fn in_split(marks: &[SplitMark], at: usize) -> bool {
    let Some(mark) = marks.get(at) else { return false };
    mark.from.is_some() || (mark.pid.is_some() && marks.iter().any(|m| m.from == mark.pid))
}

// ── what a run did ──────────────────────────────────────────────────────────

/// What became of one paragraph's request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The words went over, and/or a note was added.
    Applied { rewrote: bool, commented: bool },
    /// The model had nothing to change and nothing to say.
    Unchanged,
    /// The reply was refused, the request failed, the paragraph had been edited
    /// meanwhile, or its original could not be kept.
    Skipped,
    /// Stopped before it was asked.
    NotSent,
}

/// A run's tally, for its final notice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub rewrote: usize,
    pub commented: usize,
    pub unchanged: usize,
    pub skipped: usize,
}

impl Outcome {
    /// What became of a paragraph that was asked about more than once, in the
    /// waves of a run: changed or commented if any of them did, else left as it
    /// was because the model had nothing to change, else left out.
    pub fn merge(self, other: Outcome) -> Outcome {
        use Outcome::*;
        match (self, other) {
            (Applied { rewrote: r1, commented: c1 }, Applied { rewrote: r2, commented: c2 }) => {
                Applied { rewrote: r1 || r2, commented: c1 || c2 }
            }
            (Applied { .. }, _) => self,
            (_, Applied { .. }) => other,
            (Unchanged, _) | (_, Unchanged) => Unchanged,
            (Skipped, _) | (_, Skipped) => Skipped,
            (NotSent, NotSent) => NotSent,
        }
    }
}

impl Tally {
    pub fn add(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Applied { rewrote, commented } => {
                self.rewrote += usize::from(rewrote);
                self.commented += usize::from(commented);
            }
            Outcome::Unchanged => self.unchanged += 1,
            Outcome::Skipped => self.skipped += 1,
            Outcome::NotSent => {}
        }
    }

    /// Everything that was left as it was for a reason: the yellow paragraphs a
    /// run passed over and the ones that were skipped.
    pub fn left_out(&self, yellow: usize) -> usize {
        self.skipped + yellow
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(tag: &str, text: &str, pending: bool) -> BlockInfo {
        BlockInfo { tag: tag.into(), text: text.into(), pending }
    }

    fn p(text: &str) -> BlockInfo {
        block("p", text, false)
    }

    #[test]
    fn the_ticks_are_remembered_in_menu_order_and_come_back() {
        assert_eq!(tasks_to_stored(&[Task::Notes, Task::Punctuation]), "punctuation,notes");
        assert_eq!(tasks_to_stored(&[]), "");
        assert_eq!(tasks_from_stored(Some("simplify,notes")), vec![Task::Simplify, Task::Notes]);
        assert_eq!(tasks_from_stored(Some("notes,punctuation")), vec![Task::Punctuation, Task::Notes]);
        // Everything that can be ticked at once: one order of the two.
        let most: Vec<Task> = Task::ALL.into_iter().filter(|t| *t != Task::Deductive).collect();
        for set in [vec![], vec![Task::Repetition], most] {
            assert_eq!(tasks_from_stored(Some(&tasks_to_stored(&set))), set);
        }
    }

    #[test]
    fn with_nothing_remembered_punctuation_is_ticked_and_with_nothing_ticked_it_stays_so() {
        assert_eq!(tasks_from_stored(None), vec![Task::Punctuation]);
        assert_eq!(tasks_from_stored(Some("")), Vec::<Task>::new());
        assert_eq!(tasks_from_stored(Some("polish,,x")), Vec::<Task>::new(), "unknown names are dropped");
    }

    #[test]
    fn the_names_are_the_backends_and_each_task_has_its_own_words() {
        let names: Vec<&str> = Task::ALL.iter().map(|t| t.name()).collect();
        assert_eq!(
            names,
            vec!["punctuation", "simplify", "repetition", "split", "inductive", "deductive", "notes"]
        );
        for t in Task::ALL {
            assert_eq!(Task::from_name(t.name()), Some(t));
        }
        assert_eq!(Task::from_name(" notes "), Some(Task::Notes));
        assert_eq!(Task::from_name("polish"), None);
        let mut keys: Vec<&str> = Task::ALL.iter().flat_map(|t| [t.label_key(), t.hint_key()]).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 14);
    }

    #[test]
    fn one_reasoning_order_at_most_is_ticked() {
        let mut ticked = vec![Task::Punctuation];
        set_task(&mut ticked, Task::Inductive, true);
        set_task(&mut ticked, Task::Split, true);
        set_task(&mut ticked, Task::Deductive, true);
        assert_eq!(ticked, vec![Task::Punctuation, Task::Split, Task::Deductive]);
        set_task(&mut ticked, Task::Inductive, true);
        assert_eq!(ticked, vec![Task::Punctuation, Task::Split, Task::Inductive]);
        // Unticking leaves none, and touches nothing else.
        set_task(&mut ticked, Task::Inductive, false);
        assert_eq!(ticked, vec![Task::Punctuation, Task::Split]);
        set_task(&mut ticked, Task::Deductive, false);
        set_task(&mut ticked, Task::Split, true);
        assert_eq!(ticked, vec![Task::Punctuation, Task::Split], "none twice");
    }

    #[test]
    fn a_stored_set_with_both_orders_keeps_one() {
        assert_eq!(
            tasks_from_stored(Some("deductive,punctuation,inductive,notes")),
            vec![Task::Punctuation, Task::Inductive, Task::Notes]
        );
        assert_eq!(tasks_from_stored(Some("split,deductive")), vec![Task::Split, Task::Deductive]);
    }

    // ── split paragraphs ────────────────────────────────────────────────────

    #[test]
    fn a_split_reply_is_one_paragraph_a_line() {
        assert_eq!(reply_parts("one two.\nthree four."), vec!["one two.", "three four."]);
        assert_eq!(reply_parts("just one paragraph"), vec!["just one paragraph"]);
        assert_eq!(reply_parts("a\n\n b \n"), vec!["a", "b"]);
        assert!(reply_parts("").is_empty());
    }

    #[test]
    fn words_are_the_same_however_they_are_spaced_or_cut_up() {
        assert!(same_words(&["one two", " three\u{a0}four "], "one  two three four"));
        assert!(same_words(&["one", "two"], "one two"), "a break counts as a space");
        assert!(!same_words(&["onetwo"], "one two"));
        assert!(!same_words(&["one two", "three more"], "one two three"));
        assert!(!same_words(&["one two"], "one two three"));
        assert!(!same_words(&["One two."], "one two"), "case and punctuation are changes");
    }

    #[test]
    fn each_part_after_the_first_begins_where_its_first_word_does() {
        let text = "The harvest was late. The mill is old.  Buy a belt.";
        let parts = ["The harvest was late.", "The mill is old.", "Buy a belt."];
        assert_eq!(part_starts(text, &parts), Some(vec![22, 40]));
        assert_eq!(&text[22..25], "The");
        assert_eq!(&text[40..43], "Buy");
        assert_eq!(part_starts(text, &[text]), Some(vec![]), "one part is not cut");
        // Counted in UTF-16 units, where an emoji is two.
        assert_eq!(part_starts("a\u{1f600}b c d", &["a\u{1f600}b", "c d"]), Some(vec![5]));
        assert_eq!(part_starts("\u{017c}\u{00f3} c d", &["\u{017c}\u{00f3}", "c d"]), Some(vec![3]));
    }

    #[test]
    fn a_paragraph_is_not_cut_when_the_words_do_not_add_up() {
        assert_eq!(part_starts("one two three", &["one two", "three four"]), None);
        assert_eq!(part_starts("one two three", &["one", "two"]), None);
        assert_eq!(part_starts("one two", &["one two", ""]), None);
        assert_eq!(part_starts("", &[]), Some(vec![]));
    }

    fn mark(pid: &str, from: &str) -> SplitMark {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        SplitMark { pid: some(pid), from: some(from) }
    }

    fn group(head: Option<usize>, followers: &[usize]) -> SplitGroup {
        SplitGroup { head, followers: followers.to_vec() }
    }

    #[test]
    fn a_split_is_the_head_and_what_directly_follows_it() {
        let page = [
            mark("before", ""),
            mark("head01", ""),
            mark("tail01", "head01"),
            mark("tail02", "head01"),
            mark("after1", ""),
            mark("head02", ""),
            mark("tail03", "head02"),
        ];
        assert_eq!(split_groups(&page), vec![group(Some(1), &[2, 3]), group(Some(5), &[6])]);
        let member: Vec<bool> = (0..page.len()).map(|i| in_split(&page, i)).collect();
        assert_eq!(member, vec![false, true, true, true, false, true, true]);
        assert!(!in_split(&page, 99));
    }

    #[test]
    fn a_split_off_paragraph_without_its_head_just_before_it_stands_alone() {
        // The head was deleted.
        let gone = [mark("before", ""), mark("tail01", "head01"), mark("tail02", "head01")];
        assert_eq!(split_groups(&gone), vec![group(None, &[1]), group(None, &[2])]);
        // Something was put between them: the head is still not to be written over.
        let apart = [mark("head01", ""), mark("new001", ""), mark("tail01", "head01")];
        assert_eq!(split_groups(&apart), vec![group(None, &[2])]);
        assert!(in_split(&apart, 0));
        assert!(!in_split(&apart, 1));
        // A block with no id yet heads nothing, and an id that nothing names is
        // not a split.
        let none = [mark("", ""), mark("lonely", "")];
        assert!(split_groups(&none).is_empty());
        assert!(!in_split(&none, 0) && !in_split(&none, 1));
    }

    #[test]
    fn words_are_counted_as_the_backend_counts_them() {
        assert_eq!(word_count("one two three"), 3);
        assert_eq!(word_count("  one -- two ... "), 2, "punctuation alone is not a word");
        assert_eq!(word_count(""), 0);
        assert_eq!(word_count("\u{017c}\u{00f3}\u{0142}\u{0107} 42"), 2);
    }

    // ── which paragraphs ────────────────────────────────────────────────────

    #[test]
    fn only_paragraphs_of_three_words_or_more_are_taken_in_page_order() {
        let page = [
            block("h1", "A title with words", false),
            p("one two three"),
            p("two words"),
            block("blockquote", "a quoted line of words", false),
            p("four words are enough here"),
            p(""),
        ];
        assert_eq!(plan(&page, None), Plan { jobs: vec![1, 4], yellow: 0 });
    }

    #[test]
    fn a_paragraph_that_is_wholly_yellow_is_passed_over_and_counted() {
        let page = [p("one two three"), block("p", "all model words here", true), p("more of mine here")];
        assert_eq!(plan(&page, None), Plan { jobs: vec![0, 2], yellow: 1 });
        // A short yellow one is not "passed over": it would not have been taken.
        let short = [block("p", "two words", true)];
        assert_eq!(plan(&short, None), Plan { jobs: vec![], yellow: 0 });
        // Nor a yellow heading.
        let head = [block("h2", "model heading words here", true)];
        assert_eq!(plan(&head, None), Plan { jobs: vec![], yellow: 0 });
    }

    #[test]
    fn a_selection_limits_the_run_to_the_paragraphs_it_touches() {
        let page = [p("a b c"), p("d e f"), p("g h i"), p("j k l"), p("m n o")];
        assert_eq!(plan(&page, Some((1, 3))).jobs, vec![1, 2, 3]);
        assert_eq!(plan(&page, Some((2, 2))).jobs, vec![2]);
        assert_eq!(plan(&page, Some((4, 9))).jobs, vec![4], "past the end");
        assert!(plan(&[], None).jobs.is_empty());
    }

    #[test]
    fn the_scope_runs_from_where_the_selection_starts_to_where_it_ends() {
        assert_eq!(selection_scope(Some(1), Some(3), 5), Some((1, 3)));
        assert_eq!(selection_scope(Some(3), Some(1), 5), Some((1, 3)), "made backwards");
        assert_eq!(selection_scope(Some(2), Some(2), 5), Some((2, 2)));
        assert_eq!(selection_scope(Some(2), Some(9), 5), Some((2, 4)));
        assert_eq!(selection_scope(None, Some(1), 5), None);
        assert_eq!(selection_scope(Some(1), None, 5), None);
        assert_eq!(selection_scope(Some(0), Some(0), 0), None);
        assert_eq!(scope_len((1, 3)), 3);
        assert_eq!(scope_len((2, 2)), 1);
    }

    #[test]
    fn the_model_is_shown_the_blocks_either_side_and_nothing_further() {
        let page = [p("first"), block("h2", "middle heading", false), p("third")];
        assert_eq!(neighbours(&page, 1), ("first".to_string(), "third".to_string()));
        assert_eq!(neighbours(&page, 0), (String::new(), "middle heading".to_string()));
        assert_eq!(neighbours(&page, 2), ("middle heading".to_string(), String::new()));
        assert_eq!(neighbours(&[], 0), (String::new(), String::new()));
    }

    // ── paragraph ids ───────────────────────────────────────────────────────

    /// Hands out `a00001`, `a00002`, …
    fn counting() -> impl FnMut() -> String {
        let mut n = 0;
        move || {
            n += 1;
            format!("a{n:05}")
        }
    }

    fn some(ids: &[&str]) -> Vec<Option<String>> {
        ids.iter().map(|i| (!i.is_empty()).then(|| i.to_string())).collect()
    }

    #[test]
    fn the_same_ids_are_valid_here_as_in_the_backend() {
        for good in ["abc123", "a1b2c3d4e5f6g7h8", "000000"] {
            assert!(valid_pid(good), "{good}");
        }
        for bad in ["", "abc12", "abcdefghijklmnopq", "ABC123", "abc-12", "abc 123", "abcdé1"] {
            assert!(!valid_pid(bad), "{bad}");
        }
    }

    #[test]
    fn blocks_with_ids_are_left_alone_and_the_rest_are_given_one() {
        let fix = fix_pids(&some(&["keep01", "", "keep02", ""]), counting());
        assert_eq!(fix, vec![None, Some("a00001".into()), None, Some("a00002".into())]);
        assert!(fix_pids(&[], counting()).is_empty());
        assert_eq!(fix_pids(&some(&["keep01", "keep02"]), counting()), vec![None, None]);
    }

    #[test]
    fn a_copied_id_is_given_to_the_first_block_only() {
        // Enter in the middle of a paragraph: both halves hold the id.
        let fix = fix_pids(&some(&["same01", "same01", "same01"]), counting());
        assert_eq!(fix, vec![None, Some("a00001".into()), Some("a00002".into())]);
    }

    #[test]
    fn an_invalid_id_is_replaced_and_a_fresh_one_never_takes_one_in_use() {
        let mut offers = vec!["keep01".to_string(), "no way!".to_string(), "fresh1".to_string()].into_iter();
        let fix = fix_pids(&some(&["keep01", "BAD"]), move || offers.next().unwrap());
        assert_eq!(fix, vec![None, Some("fresh1".into())]);
    }

    #[test]
    fn a_generator_that_never_varies_cannot_hang_the_page() {
        let fix = fix_pids(&some(&["", "", ""]), || "samesame".to_string());
        let ids: Vec<String> = fix.into_iter().map(Option::unwrap).collect();
        assert_eq!(ids[0], "samesame");
        let mut unique = ids.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 3, "{ids:?}");
        assert!(ids.iter().all(|i| valid_pid(i)));
    }

    // ── a run's tally ───────────────────────────────────────────────────────

    #[test]
    fn a_run_counts_rewrites_notes_unchanged_and_skipped_apart() {
        let mut t = Tally::default();
        for o in [
            Outcome::Applied { rewrote: true, commented: false },
            Outcome::Applied { rewrote: true, commented: true },
            Outcome::Applied { rewrote: false, commented: true },
            Outcome::Unchanged,
            Outcome::Skipped,
            Outcome::Skipped,
            Outcome::NotSent,
        ] {
            t.add(o);
        }
        assert_eq!(t, Tally { rewrote: 2, commented: 2, unchanged: 1, skipped: 2 });
        assert_eq!(t.left_out(3), 5, "the yellow ones count as left out");
    }

    #[test]
    fn a_paragraph_asked_about_in_several_waves_is_counted_once() {
        use Outcome::*;
        let changed = Applied { rewrote: true, commented: false };
        let noted = Applied { rewrote: false, commented: true };
        assert_eq!(changed.merge(Unchanged), changed);
        assert_eq!(Skipped.merge(changed), changed);
        assert_eq!(changed.merge(noted), Applied { rewrote: true, commented: true });
        assert_eq!(Skipped.merge(Unchanged), Unchanged, "one answer is more than none");
        assert_eq!(Skipped.merge(NotSent), Skipped);
        assert_eq!(NotSent.merge(NotSent), NotSent);
    }

    // ── the waves of a run ──────────────────────────────────────────────────

    #[test]
    fn the_waves_go_from_punctuation_to_the_notes_whatever_the_ticks_say() {
        assert_eq!(
            wave_order(&[Task::Notes, Task::Split, Task::Deductive, Task::Repetition, Task::Simplify, Task::Punctuation]),
            vec![
                Task::Punctuation,
                Task::Simplify,
                Task::Repetition,
                Task::Deductive,
                Task::Split,
                Task::Notes
            ]
        );
        assert_eq!(wave_order(&[Task::Notes]), vec![Task::Notes]);
        assert_eq!(wave_order(&[Task::Inductive, Task::Punctuation, Task::Punctuation]), vec![Task::Punctuation, Task::Inductive]);
        assert!(wave_order(&[]).is_empty());
    }
}
