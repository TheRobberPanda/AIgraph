//! What the model changed in a paragraph, told word by word.
//!
//! A rewrite hands back a whole paragraph, but most of its words are the
//! writer's own, said again. Only the words that are new should be drawn as the
//! model's ink; the ones that were there before stay the writer's, and the ones
//! that went are what the "before" view and the struck-through red words show.
//! This is the pure part of that: the diff, the colour an edit is drawn in, and
//! where the removed words sat. The page work (`components/notes.rs`) and the
//! stored form (`ai ai-N` spans, `src-tauri/src/notes`) are elsewhere.

/// How many colours the model's ink comes in. Must equal `AI_HUES` in
/// `src-tauri/src/notes/mod.rs`, which keeps only these.
pub const AI_HUES: u8 = 6;

/// One stretch of a paragraph, read against the paragraph it replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece {
    /// Words that were there before and still are: the writer's.
    Kept(String),
    /// Words that are new: the model's.
    Added(String),
    /// Words that were there and are gone. Not part of the new paragraph.
    Removed(String),
}

impl Piece {
    pub fn text(&self) -> &str {
        match self {
            Piece::Kept(s) | Piece::Added(s) | Piece::Removed(s) => s,
        }
    }
}

/// Past this many comparisons the paragraph is taken as replaced whole: a
/// paragraph is a few hundred words, so this is for the paste that is not one.
const MAX_CELLS: usize = 360_000;

/// A word with the space that follows it, so the pieces put back together are
/// the text exactly as it was written.
fn tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let (mut in_space, mut seen_word) = (false, false);
    for (i, c) in text.char_indices() {
        if c.is_whitespace() {
            in_space = true;
        } else {
            // Space before the first word belongs to it; after a word, to that word.
            if in_space && seen_word {
                out.push(&text[start..i]);
                start = i;
            }
            in_space = false;
            seen_word = true;
        }
    }
    if !text[start..].trim().is_empty() {
        out.push(&text[start..]);
    }
    out
}

/// Words compare without the space after them, and without the difference
/// between "Word" and "word," that a sentence's edge makes.
fn key(token: &str) -> String {
    token
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

fn push(out: &mut Vec<Piece>, piece: Piece) {
    match (out.last_mut(), &piece) {
        (Some(Piece::Kept(a)), Piece::Kept(b))
        | (Some(Piece::Added(a)), Piece::Added(b))
        | (Some(Piece::Removed(a)), Piece::Removed(b)) => a.push_str(b),
        _ => out.push(piece),
    }
}

/// `new` read against `old`: the words they share, the words only `new` has and
/// the words only `old` had, in the order they sit in `new` (a removal stands
/// where the words used to be). Kept and Added put together are `new`, exactly.
///
/// Matching is on whole words by longest common run, so a reworded sentence
/// shows as the few words that really differ and not as one big change.
pub fn word_diff(old: &str, new: &str) -> Vec<Piece> {
    let (a, b) = (tokens(old), tokens(new));
    if a.is_empty() || b.is_empty() || a.len().saturating_mul(b.len()) > MAX_CELLS {
        let mut out = Vec::new();
        if !old.trim().is_empty() {
            push(&mut out, Piece::Removed(old.to_string()));
        }
        if !new.is_empty() {
            push(&mut out, Piece::Added(new.to_string()));
        }
        return out;
    }
    let (ka, kb): (Vec<String>, Vec<String>) =
        (a.iter().map(|t| key(t)).collect(), b.iter().map(|t| key(t)).collect());
    // Length of the longest common run of words of a[i..] and b[j..].
    let width = b.len() + 1;
    let mut table = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i * width + j] = if !ka[i].is_empty() && ka[i] == kb[j] {
                table[(i + 1) * width + j + 1] + 1
            } else {
                table[(i + 1) * width + j].max(table[i * width + j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && !ka[i].is_empty() && ka[i] == kb[j] {
            push(&mut out, Piece::Kept(b[j].to_string()));
            i += 1;
            j += 1;
        } else if i < a.len()
            && (j == b.len() || table[(i + 1) * width + j] >= table[i * width + j + 1])
        {
            // Words that went come before the words that replaced them.
            push(&mut out, Piece::Removed(a[i].to_string()));
            i += 1;
        } else {
            push(&mut out, Piece::Added(b[j].to_string()));
            j += 1;
        }
    }
    out
}

/// The words that went, each with how far into the new text it stood, counted in
/// UTF-16 units: what a page measures its text nodes in.
pub fn removals(pieces: &[Piece]) -> Vec<(usize, String)> {
    let mut at = 0usize;
    let mut out: Vec<(usize, String)> = Vec::new();
    for p in pieces {
        match p {
            Piece::Removed(s) => out.push((at, s.trim_end().to_string())),
            Piece::Kept(s) | Piece::Added(s) => at += s.encode_utf16().count(),
        }
    }
    out
}

/// A quotation mark or bracket that opens: a word comes straight after it.
fn opens(c: char) -> bool {
    "([{“‘«„¿¡".contains(c)
}

/// Removed words as they go back between the characters `before` and `after`,
/// with the spaces they need there.
pub fn put_back(before: Option<char>, words: &str, after: Option<char>) -> String {
    let words = words.trim();
    if words.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    if before.is_some_and(|c| !c.is_whitespace() && !opens(c) && c != '—') {
        out.push(' ');
    }
    out.push_str(words);
    // Not before a space or the punctuation that closes what was said.
    if after.is_some_and(|c| c.is_alphanumeric() || opens(c)) {
        out.push(' ');
    }
    out
}

/// What taking some of the model's words out leaves to tidy.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Gap {
    /// The space left before the place goes.
    pub trim_before: bool,
    /// The space left after it goes.
    pub trim_after: bool,
    /// Two words are left touching, so a space is needed.
    pub join: bool,
}

/// The tidying for `taken` leaving from between `before` and `after`, so that no
/// double space is left, none before a full stop, and no words run together.
pub fn close_gap(before: Option<char>, taken: &str, after: Option<char>) -> Gap {
    let mut gap = Gap::default();
    let closes = |c: char| ".,;:!?)]}”’»…".contains(c);
    if before.map_or(true, char::is_whitespace) && after.is_some_and(char::is_whitespace) {
        gap.trim_after = true;
    } else if before.is_some_and(char::is_whitespace) && after.map_or(true, closes) {
        gap.trim_before = true;
    } else if before.is_some_and(char::is_alphanumeric)
        && after.is_some_and(char::is_alphanumeric)
        && (taken.starts_with(char::is_whitespace) || taken.ends_with(char::is_whitespace))
    {
        gap.join = true;
    }
    gap
}

/// The colour for the next edit on a page whose ink already uses the colours in
/// `used` (a bare `ai` is 0): the one after the highest, wrapping round. A page
/// with none starts at the first.
pub fn next_hue(used: &[u8]) -> u8 {
    match used.iter().max() {
        Some(max) => (max + 1) % AI_HUES,
        None => 0,
    }
}

/// The colour a `class` attribute names: 0 for a bare `ai`, N for `ai-N`.
pub fn hue_of_class(class: &str) -> u8 {
    class
        .split_whitespace()
        .find_map(|c| c.strip_prefix("ai-")?.parse::<u8>().ok())
        .filter(|n| *n < AI_HUES)
        .unwrap_or(0)
}

/// The class of a span of the model's ink in colour `hue`.
pub fn ink_class(hue: u8) -> String {
    match hue % AI_HUES {
        0 => "ai".to_string(),
        n => format!("ai ai-{n}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(s: &str) -> Piece {
        Piece::Kept(s.into())
    }
    fn added(s: &str) -> Piece {
        Piece::Added(s.into())
    }
    fn removed(s: &str) -> Piece {
        Piece::Removed(s.into())
    }

    /// What the new paragraph reads as, from its pieces.
    fn now(pieces: &[Piece]) -> String {
        pieces
            .iter()
            .filter(|p| !matches!(p, Piece::Removed(_)))
            .map(Piece::text)
            .collect()
    }

    #[test]
    fn words_that_were_there_stay_the_writers_and_only_new_ones_are_added() {
        let d = word_diff("the cat sat on the mat", "the dog sat on the mat");
        assert_eq!(d, vec![kept("the "), removed("cat "), added("dog "), kept("sat on the mat")]);
        assert_eq!(now(&d), "the dog sat on the mat");
    }

    #[test]
    fn nothing_changed_is_all_kept() {
        let d = word_diff("same words here", "same words here");
        assert_eq!(d, vec![kept("same words here")]);
    }

    #[test]
    fn an_insertion_and_a_deletion_are_found_apart() {
        let d = word_diff("one two three", "one two extra three");
        assert_eq!(d, vec![kept("one two "), added("extra "), kept("three")]);
        let d = word_diff("one two extra three", "one two three");
        assert_eq!(d, vec![kept("one two "), removed("extra "), kept("three")]);
    }

    #[test]
    fn case_and_the_edge_of_a_sentence_do_not_make_a_change() {
        let d = word_diff("Hello, world.", "hello world");
        assert!(d.iter().all(|p| matches!(p, Piece::Kept(_))), "{d:?}");
        assert_eq!(now(&d), "hello world");
    }

    #[test]
    fn the_new_text_is_always_kept_and_added_put_together() {
        for (old, new) in [
            ("a b c d", "a x c y z"),
            ("", "all new"),
            ("all old", ""),
            ("  spaced   out  ", "spaced out   more"),
            ("ünï cödé wörds", "ünï cödé wörds plus"),
            ("a a a a", "a a"),
        ] {
            assert_eq!(now(&word_diff(old, new)), new, "{old:?} -> {new:?}");
        }
    }

    #[test]
    fn a_paragraph_with_nothing_before_is_all_added() {
        assert_eq!(word_diff("", "fresh start"), vec![added("fresh start")]);
        assert_eq!(word_diff("   ", "fresh start"), vec![added("fresh start")]);
    }

    #[test]
    fn a_paragraph_emptied_is_all_removed() {
        assert_eq!(word_diff("gone now", ""), vec![removed("gone now")]);
    }

    #[test]
    fn a_huge_paragraph_is_taken_as_replaced_whole() {
        let old = "w ".repeat(700);
        let new = "v ".repeat(700);
        let d = word_diff(&old, &new);
        assert_eq!(d.len(), 2);
        assert!(matches!(d[0], Piece::Removed(_)) && matches!(d[1], Piece::Added(_)));
    }

    #[test]
    fn removals_say_how_far_into_the_new_text_they_stood() {
        let d = word_diff("the cat sat on the mat", "the dog sat on the mat");
        assert_eq!(removals(&d), vec![(4, "cat".to_string())]);
        // Counted in the units a page counts in, not bytes.
        let d = word_diff("ünï cat", "ünï");
        assert_eq!(removals(&d), vec![(3, "cat".to_string())]);
        let d = word_diff("é gone x", "é x");
        assert_eq!(removals(&d), vec![(2, "gone".to_string())]);
    }

    #[test]
    fn removed_words_go_back_with_the_spaces_they_need() {
        assert_eq!(put_back(Some(' '), "cat ", Some('s')), "cat ");
        assert_eq!(put_back(Some('e'), "cat", Some(' ')), " cat");
        assert_eq!(put_back(Some('e'), "cat", Some('.')), " cat");
        assert_eq!(put_back(Some('e'), "cat", Some('s')), " cat ");
        assert_eq!(put_back(None, "cat", Some(' ')), "cat");
        assert_eq!(put_back(Some('\u{a0}'), "cat", None), "cat");
        assert_eq!(put_back(Some('('), "see", Some(')')), "see");
        assert_eq!(put_back(Some(' '), "so", Some('(')), "so ");
        assert_eq!(put_back(Some('a'), "  ", Some('b')), "");
    }

    #[test]
    fn words_taken_out_leave_no_double_space_and_join_none() {
        let none = Gap::default();
        let after = Gap { trim_after: true, ..Gap::default() };
        let before = Gap { trim_before: true, ..Gap::default() };
        let join = Gap { join: true, ..Gap::default() };
        // "a [new] b", "[New] b", "a [new]." and "a [new]".
        assert_eq!(close_gap(Some(' '), "new", Some(' ')), after);
        assert_eq!(close_gap(None, "New", Some(' ')), after);
        assert_eq!(close_gap(Some(' '), "new", Some('.')), before);
        assert_eq!(close_gap(Some('\u{a0}'), "new", None), before);
        // "a[ new ]b" would run the two together.
        assert_eq!(close_gap(Some('a'), " new ", Some('b')), join);
        assert_eq!(close_gap(Some('a'), "new", Some('b')), none);
        // The space is already there: "a [new ]b".
        assert_eq!(close_gap(Some(' '), "new ", Some('b')), none);
        assert_eq!(close_gap(None, "all of it", None), none);
    }

    #[test]
    fn the_next_edit_is_drawn_in_the_next_colour_and_it_wraps() {
        assert_eq!(next_hue(&[]), 0);
        assert_eq!(next_hue(&[0]), 1);
        assert_eq!(next_hue(&[0, 3, 1]), 4);
        assert_eq!(next_hue(&[AI_HUES - 1]), 0);
    }

    #[test]
    fn a_class_names_its_colour_and_an_odd_one_is_the_first() {
        assert_eq!(hue_of_class("ai"), 0);
        assert_eq!(hue_of_class("ai ai-4"), 4);
        assert_eq!(hue_of_class("ai-2 ai"), 2);
        for odd in ["ai ai-6", "ai ai-x", "ai ai-", "ai ai--1", "other"] {
            assert_eq!(hue_of_class(odd), 0, "{odd}");
        }
        assert_eq!(ink_class(0), "ai");
        assert_eq!(ink_class(3), "ai ai-3");
        assert_eq!(hue_of_class(&ink_class(5)), 5);
    }
}
