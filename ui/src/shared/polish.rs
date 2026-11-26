//! The Editor menu's logic, with no drawing and no browser in it: what can be
//! asked of the model, which paragraphs a run takes, how paragraphs are told apart
//! (`data-pid`), what a run did, and how the chat's Edit mode groups its changes.
//!
//! `components/notes/editor_menu.rs` reads the page into the plain shapes here,
//! asks these functions what to do, and does it. Keeping the decisions apart from
//! the DOM is what lets them be tested.

use std::collections::{BTreeMap, HashSet};

use crate::shared::notes::EditRow;

/// The attribute that gives a block its stable id. The backend reads and writes
/// it on save (`notes::assign_pids`); versions and comments are tied to it.
pub const PID_ATTR: &str = "data-pid";

/// How many paragraphs are with the model at once. A local model takes them in
/// turn anyway; a hosted one takes a few together.
pub const POLISH_PARALLEL: usize = 3;

/// A paragraph with fewer words than this is left alone (the backend refuses it
/// too: `notes::polish::MIN_WORDS`).
pub const MIN_WORDS: usize = 3;

/// What the editor can be asked to do. The names are the backend's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    Punctuation,
    Simplify,
    Repetition,
    Notes,
}

impl Task {
    pub const ALL: [Task; 4] = [Task::Punctuation, Task::Simplify, Task::Repetition, Task::Notes];

    pub fn name(self) -> &'static str {
        match self {
            Task::Punctuation => "punctuation",
            Task::Simplify => "simplify",
            Task::Repetition => "repetition",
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
            Task::Notes => "notes_ed_notes",
        }
    }

    /// The i18n key of the line that says what it does.
    pub fn hint_key(self) -> &'static str {
        match self {
            Task::Punctuation => "notes_ed_punct_hint",
            Task::Simplify => "notes_ed_simplify_hint",
            Task::Repetition => "notes_ed_repeat_hint",
            Task::Notes => "notes_ed_notes_hint",
        }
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
pub fn tasks_from_stored(stored: Option<&str>) -> Vec<Task> {
    match stored {
        None => vec![Task::Punctuation],
        Some(s) => Task::ALL
            .into_iter()
            .filter(|t| s.split(',').any(|n| Task::from_name(n) == Some(*t)))
            .collect(),
    }
}

// ── which paragraphs ────────────────────────────────────────────────────────

/// One top-level block of the page, as a run sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockInfo {
    /// The tag, in lower case: `p`, `h1`, `blockquote`…
    pub tag: String,
    pub text: String,
    /// Every word in it is already pending AI text (yellow).
    pub all_ai: bool,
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
    /// Paragraphs that would have been worked on but are yellow already: left
    /// alone, so changes do not stack, and counted for the final notice.
    pub yellow: usize,
}

/// The paragraphs a run takes: only `p` blocks (headings and quotations are left
/// alone) with at least [`MIN_WORDS`] words, inside `scope` when there is one
/// (the first and last block, inclusive), and not already wholly yellow.
pub fn plan(blocks: &[BlockInfo], scope: Option<(usize, usize)>) -> Plan {
    let (first, last) = scope.unwrap_or((0, usize::MAX));
    let mut out = Plan { jobs: Vec::new(), yellow: 0 };
    for (i, b) in blocks.iter().enumerate() {
        if i < first || i > last || b.tag != "p" || word_count(&b.text) < MIN_WORDS {
            continue;
        }
        if b.all_ai {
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

// ── the chat's Edit mode ────────────────────────────────────────────────────

/// The changes of the chat's Edit mode by paragraph, in page order, each
/// paragraph's in the order they were given.
pub fn rows_by_para(rows: &[EditRow]) -> Vec<(usize, Vec<EditRow>)> {
    let mut by: BTreeMap<usize, Vec<EditRow>> = BTreeMap::new();
    for row in rows {
        by.entry(row.para).or_default().push(row.clone());
    }
    by.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::notes::EditKind;

    fn block(tag: &str, text: &str, all_ai: bool) -> BlockInfo {
        BlockInfo { tag: tag.into(), text: text.into(), all_ai }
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
        for set in [vec![], vec![Task::Repetition], Task::ALL.to_vec()] {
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
        assert_eq!(names, vec!["punctuation", "simplify", "repetition", "notes"]);
        for t in Task::ALL {
            assert_eq!(Task::from_name(t.name()), Some(t));
        }
        assert_eq!(Task::from_name(" notes "), Some(Task::Notes));
        assert_eq!(Task::from_name("polish"), None);
        let mut keys: Vec<&str> = Task::ALL.iter().flat_map(|t| [t.label_key(), t.hint_key()]).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 8);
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

    // ── the chat's Edit mode ────────────────────────────────────────────────

    fn row(id: usize, para: usize, was: &str) -> EditRow {
        EditRow { id, para, kind: EditKind::Polish, was: was.into(), now: "x".into() }
    }

    #[test]
    fn changes_are_grouped_by_paragraph_in_page_order_keeping_their_own_order() {
        let rows = [row(0, 2, "c"), row(1, 0, "a"), row(2, 2, "d"), row(3, 1, "b")];
        let grouped = rows_by_para(&rows);
        assert_eq!(grouped.iter().map(|(p, _)| *p).collect::<Vec<_>>(), vec![0, 1, 2]);
        assert_eq!(grouped[2].1.iter().map(|r| r.was.as_str()).collect::<Vec<_>>(), vec!["c", "d"]);
        assert!(rows_by_para(&[]).is_empty());
    }
}
