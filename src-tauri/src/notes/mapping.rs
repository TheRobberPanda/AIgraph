//! What of a note has been put on the map.
//!
//! The map is made from notes, not from conversations: the words of a page are
//! what an extraction reads. A note keeps a hidden *source session*, a log of
//! the paragraphs of it that have been mapped (`store/note_maps.rs`), so the
//! reading pipeline, which hangs on sessions and on a transcript the quotes are
//! checked against, keeps every one of its invariants.
//!
//! This module is the pure half: cutting a body into paragraphs, telling the
//! person's words from the model's, deciding whether a paragraph has been
//! mapped, and what to say about a whole note. A paragraph is **mapped** when
//! the note's `note_map_paras` rows hold its id (`data-pid`) with the same hash
//! of the person's words; one that is new, or whose words changed, is not.
//!
//! Only the person's words count. A paragraph that is wholly the model's
//! (yellow, `span.ai`) is context for the reader and is never counted, and in a
//! mixed paragraph the model's words are left out.

use std::collections::HashMap;

use super::{decode, parse, Mark, Node};

/// At least this share of the person's words mapped is `mapped` ("mapped out"),
/// leaving room for the rounding of a count of words.
const ALL: f64 = 0.999;
/// At least this share is `mostly`.
const MOSTLY: f64 = 0.66;
/// At least this share is `partly`; anything above nothing is `slightly`.
const PARTLY: f64 = 0.33;

/// One block of a note, as the log sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Para {
    /// The block's stable id (`data-pid`).
    pub pid: String,
    /// The person's words, whitespace collapsed. Empty for a block that is
    /// wholly the model's.
    pub person: String,
    /// The model's words, whitespace collapsed. What a wholly-yellow block says.
    pub ai: String,
}

impl Para {
    /// A block with none of the person's words in it but some of the model's: it
    /// goes in the log as context and never counts.
    pub fn is_ai(&self) -> bool {
        self.person.is_empty() && !self.ai.is_empty()
    }

    /// Whether there is anything to put in the log.
    pub fn is_empty(&self) -> bool {
        self.person.is_empty() && self.ai.is_empty()
    }

    /// What goes in the log: the person's words, or for a wholly-yellow block the
    /// model's.
    pub fn text(&self) -> &str {
        if self.person.is_empty() {
            &self.ai
        } else {
            &self.person
        }
    }

    /// The person's words, as a count. Nought for a wholly-yellow block.
    pub fn words(&self) -> usize {
        self.person.split_whitespace().count()
    }

    /// A hash of [`Self::text`], stable across releases (it is stored).
    pub fn hash(&self) -> i64 {
        fnv(self.text())
    }
}

/// FNV-1a, 64 bits. Written out rather than taken from `std`, whose hasher is
/// free to change between releases and the value is kept in the database.
fn fnv(text: &str) -> i64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h as i64
}

fn collect(nodes: &[Node], in_ai: bool, person: &mut String, ai: &mut String) {
    for node in nodes {
        let into = if in_ai { &mut *ai } else { &mut *person };
        match node {
            Node::Text(s) => into.push_str(&decode(s)),
            Node::Br => into.push(' '),
            Node::Mark(m, children) => {
                collect(children, in_ai || matches!(m, Mark::Ai(_)), person, ai)
            }
        }
    }
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The blocks of a body, in page order, each with the person's words and the
/// model's. The log is tied to a block's id, and a body gets its ids when it is
/// saved or opened (`assign_pids`); mapping gives a body its ids before it asks
/// for these. A block that still has none (a page nothing has opened yet, being
/// listed) is named `~N` for its place, which no real id can be: it counts as
/// words not mapped, which is what they are.
pub fn paragraphs(body: &str) -> Vec<Para> {
    parse(body)
        .into_iter()
        .enumerate()
        .map(|(i, block)| {
            let (mut person, mut ai) = (String::new(), String::new());
            collect(&block.nodes, false, &mut person, &mut ai);
            Para {
                pid: block.pid.unwrap_or_else(|| format!("~{i}")),
                person: collapse(&person),
                ai: collapse(&ai),
            }
        })
        .collect()
}

/// A paragraph is mapped when the log holds its id with the hash of what it says
/// now.
fn is_mapped(p: &Para, mapped: &HashMap<String, i64>) -> bool {
    mapped.get(&p.pid) == Some(&p.hash())
}

/// The paragraphs still to put in the log, in page order: new ones and ones
/// whose words changed. Empty blocks are never in it.
pub fn unmapped<'a>(paras: &'a [Para], mapped: &HashMap<String, i64>) -> Vec<&'a Para> {
    paras.iter().filter(|p| !p.is_empty() && !is_mapped(p, mapped)).collect()
}

/// Whether mapping would read anything: some paragraph with the person's words
/// in it is not mapped. A model paragraph alone is not worth a read, so it
/// waits until there is something of the person's to go with it.
pub fn has_work(paras: &[Para], mapped: &HashMap<String, i64>) -> bool {
    unmapped(paras, mapped).iter().any(|p| !p.is_ai())
}

/// What to say of a note: `empty` (none of the person's words, so no label),
/// `none` (never mapped), `mapped`, `mostly`, `partly` or `slightly`.
///
/// `mapped` is the note's `note_map_paras`, paragraph id to hash. A paragraph
/// that was mapped and has been deleted since is not in `paras` and so does not
/// count; an edited one has another hash and counts as not mapped.
pub fn map_state(paras: &[Para], mapped: &HashMap<String, i64>) -> &'static str {
    let total: usize = paras.iter().map(Para::words).sum();
    if total == 0 {
        return "empty";
    }
    if mapped.is_empty() {
        return "none";
    }
    let done: usize = paras.iter().filter(|p| is_mapped(p, mapped)).map(Para::words).sum();
    let ratio = done as f64 / total as f64;
    if ratio >= ALL {
        "mapped"
    } else if ratio >= MOSTLY {
        "mostly"
    } else if ratio >= PARTLY {
        "partly"
    } else if done > 0 {
        "slightly"
    } else {
        "none"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(blocks: &[(&str, &str)]) -> String {
        blocks.iter().map(|(pid, inner)| format!("<p data-pid=\"{pid}\">{inner}</p>")).collect()
    }

    fn index(paras: &[Para], which: &[&str]) -> HashMap<String, i64> {
        paras
            .iter()
            .filter(|p| which.contains(&p.pid.as_str()))
            .map(|p| (p.pid.clone(), p.hash()))
            .collect()
    }

    #[test]
    fn a_paragraph_is_cut_into_the_persons_words_and_the_models() {
        let paras = paragraphs(&body(&[
            ("aaaaaa", "I think <em>this</em> matters"),
            ("bbbbbb", "<span class=\"ai\">A reply the model wrote.</span>"),
            ("cccccc", "Mine <span class=\"ai\">and a model aside</span> and mine again"),
        ]));
        assert_eq!(paras.len(), 3);
        assert_eq!(paras[0].person, "I think this matters");
        assert!(!paras[0].is_ai());
        assert!(paras[1].is_ai(), "wholly yellow");
        assert_eq!(paras[1].text(), "A reply the model wrote.");
        assert_eq!(paras[1].words(), 0, "the model's words are never the person's");
        assert_eq!(paras[2].person, "Mine and mine again", "mixed: the person's words only");
        assert_eq!(paras[2].text(), "Mine and mine again");
        assert_eq!(paras[2].ai, "and a model aside");
    }

    #[test]
    fn an_empty_block_is_never_put_in_the_log_and_one_with_no_id_counts_as_not_mapped() {
        let paras = paragraphs("<p>no id here</p>");
        assert_eq!(paras.len(), 1);
        assert_eq!(paras[0].pid, "~0", "named for its place until the page is given ids");
        assert_eq!(
            map_state(&paras, &HashMap::new()),
            "none",
            "a page with words and no ids is not mapped"
        );

        // A block with no words in it is never put in the log.
        let blank = Para { pid: "dddddd".into(), person: String::new(), ai: String::new() };
        assert!(blank.is_empty());
        assert!(unmapped(&[blank], &HashMap::new()).is_empty());
    }

    #[test]
    fn entities_are_read_as_the_words_they_stand_for() {
        let paras = paragraphs(&body(&[("aaaaaa", "Tom &amp; Jerry &lt;3")]));
        assert_eq!(paras[0].person, "Tom & Jerry <3");
    }

    #[test]
    fn the_hash_is_of_the_words_and_ignores_marks_and_spacing() {
        let a = paragraphs(&body(&[("aaaaaa", "one   two")]));
        let b = paragraphs(&body(&[("aaaaaa", "one <strong>two</strong>")]));
        assert_eq!(a[0].hash(), b[0].hash());
        let c = paragraphs(&body(&[("aaaaaa", "one three")]));
        assert_ne!(a[0].hash(), c[0].hash());
        // The value is stored, so it must not move: this pins the algorithm.
        assert_eq!(fnv("a"), 0xaf63_dc4c_8601_ec8c_u64 as i64);
    }

    #[test]
    fn an_empty_note_says_nothing_and_so_does_one_of_the_models_words_alone() {
        assert_eq!(map_state(&[], &HashMap::new()), "empty");
        let only_ai = paragraphs(&body(&[("aaaaaa", "<span class=\"ai\">All the model.</span>")]));
        assert_eq!(map_state(&only_ai, &HashMap::new()), "empty");
        assert_eq!(map_state(&only_ai, &index(&only_ai, &["aaaaaa"])), "empty");
    }

    #[test]
    fn a_note_never_mapped_is_none_and_a_fully_mapped_one_is_mapped() {
        let paras = paragraphs(&body(&[("aaaaaa", "one two three"), ("bbbbbb", "four five")]));
        assert_eq!(map_state(&paras, &HashMap::new()), "none");
        assert_eq!(map_state(&paras, &index(&paras, &["aaaaaa", "bbbbbb"])), "mapped");
    }

    #[test]
    fn the_share_of_words_mapped_picks_the_wording() {
        // Ten words in each of three paragraphs, and one of three words.
        let ten = "a b c d e f g h i j";
        let paras = paragraphs(&body(&[
            ("aaaaaa", ten),
            ("bbbbbb", ten),
            ("cccccc", ten),
            ("dddddd", ten),
        ]));
        assert_eq!(
            map_state(&paras, &index(&paras, &["aaaaaa", "bbbbbb", "cccccc"])),
            "mostly",
            "75%"
        );
        assert_eq!(map_state(&paras, &index(&paras, &["aaaaaa", "bbbbbb"])), "partly", "50%");
        assert_eq!(map_state(&paras, &index(&paras, &["aaaaaa"])), "slightly", "25%");
        // 66% exactly sits on the line of "mostly" and 33% on the line of "partly".
        let three = paragraphs(&body(&[("aaaaaa", "a b"), ("bbbbbb", "c d"), ("cccccc", "e f")]));
        assert_eq!(map_state(&three, &index(&three, &["aaaaaa", "bbbbbb"])), "mostly");
        assert_eq!(map_state(&three, &index(&three, &["aaaaaa"])), "partly");
    }

    #[test]
    fn rows_that_name_paragraphs_no_longer_there_leave_a_note_unmapped() {
        let paras = paragraphs(&body(&[("aaaaaa", "one two")]));
        let mut gone = HashMap::new();
        gone.insert("zzzzzz".to_string(), 1_i64);
        assert_eq!(map_state(&paras, &gone), "none", "something was mapped once, but not this");
    }

    #[test]
    fn an_edited_paragraph_is_unmapped_until_it_is_mapped_again() {
        let before = paragraphs(&body(&[("aaaaaa", "one two"), ("bbbbbb", "three four")]));
        let mapped = index(&before, &["aaaaaa", "bbbbbb"]);
        assert_eq!(map_state(&before, &mapped), "mapped");

        let after = paragraphs(&body(&[("aaaaaa", "one two"), ("bbbbbb", "three four five six")]));
        assert_eq!(map_state(&after, &mapped), "partly", "2 of 6 words still mapped");
        let todo = unmapped(&after, &mapped);
        assert_eq!(todo.len(), 1);
        assert_eq!(todo[0].pid, "bbbbbb");
    }

    #[test]
    fn a_paragraph_deleted_after_it_was_mapped_does_not_count() {
        let before = paragraphs(&body(&[("aaaaaa", "one two"), ("bbbbbb", "three four")]));
        let mapped = index(&before, &["aaaaaa", "bbbbbb"]);
        let after = paragraphs(&body(&[("aaaaaa", "one two")]));
        assert_eq!(map_state(&after, &mapped), "mapped");
        assert!(unmapped(&after, &mapped).is_empty());
    }

    #[test]
    fn a_new_paragraph_makes_a_mapped_note_mostly_mapped() {
        let before = paragraphs(&body(&[("aaaaaa", "a b c d e f g h"), ("bbbbbb", "i j")]));
        let mapped = index(&before, &["aaaaaa", "bbbbbb"]);
        let after = paragraphs(&body(&[
            ("aaaaaa", "a b c d e f g h"),
            ("bbbbbb", "i j"),
            ("cccccc", "k l m"),
        ]));
        assert_eq!(map_state(&after, &mapped), "mostly");
        assert!(has_work(&after, &mapped));
    }

    #[test]
    fn only_the_persons_words_count_towards_the_state() {
        let paras = paragraphs(&body(&[
            ("aaaaaa", "my two"),
            (
                "bbbbbb",
                "<span class=\"ai\">a very long reply from the model that says a great deal</span>",
            ),
        ]));
        // The model's paragraph is not mapped, and the note is still fully mapped.
        assert_eq!(map_state(&paras, &index(&paras, &["aaaaaa"])), "mapped");
    }

    #[test]
    fn a_model_paragraph_alone_is_not_work_but_comes_along_with_the_persons() {
        let paras = paragraphs(&body(&[
            ("aaaaaa", "my words"),
            ("bbbbbb", "<span class=\"ai\">model reply</span>"),
        ]));
        let mapped = index(&paras, &["aaaaaa"]);
        assert!(!has_work(&paras, &mapped), "only the model's paragraph is left");
        assert_eq!(unmapped(&paras, &mapped).len(), 1, "it is still unmapped");

        let more = paragraphs(&body(&[
            ("aaaaaa", "my words"),
            ("bbbbbb", "<span class=\"ai\">model reply</span>"),
            ("cccccc", "my next words"),
        ]));
        assert!(has_work(&more, &mapped));
        let todo: Vec<&str> = unmapped(&more, &mapped).iter().map(|p| p.pid.as_str()).collect();
        assert_eq!(todo, vec!["bbbbbb", "cccccc"], "page order, the reply before what answers it");
    }
}
