//! Finding thinking that was repeated.
//!
//! A light lexical reading, not a semantic one: two claims that use largely
//! the same words are almost certainly the same claim said twice. It
//! deliberately over-matches rather than under: the notice is a nudge, not a
//! verdict, and a nudge that is wrong costs one click while a miss leaves the
//! repetition hidden. Was `similarity.ts` and `repeats.ts`.

use std::collections::{BTreeMap, HashSet};

use crate::local::{store, stored, Bus};
use crate::shared::chat::SessionSummary;
use crate::shared::imports::is_import_conversation;

const STOP: &[&str] = &[
    "the", "and", "for", "that", "this", "with", "from", "have", "has", "had", "are", "was",
    "were", "not", "but", "you", "your", "they", "them", "their", "its", "it's", "into", "over",
    "than", "then", "when", "what", "which", "who", "whom", "will", "would", "could", "should",
    "can", "cant", "can't", "about", "there", "here", "just", "like", "also", "more", "most",
    "some", "any", "all", "one", "two", "get", "got", "make", "made", "because", "been", "being",
    "does", "did", "doing", "how", "why", "where", "out", "our",
];

fn is_word_char(c: char) -> bool {
    c.is_ascii_lowercase() || c.is_ascii_digit() || c == '\''
}

/// The words that carry meaning, lowercased and de-punctuated.
pub fn tokens(text: &str) -> HashSet<String> {
    text.to_lowercase()
        .split(|c: char| !is_word_char(c))
        .map(|raw| raw.trim_matches('\''))
        .filter(|w| w.len() >= 4 && !STOP.contains(w))
        .map(str::to_string)
        .collect()
}

/// How alike two pieces of text are, from 0 to 1.
pub fn text_similarity(a: &str, b: &str) -> f64 {
    token_similarity(&tokens(a), &tokens(b))
}

fn token_similarity(ta: &HashSet<String>, tb: &HashSet<String>) -> f64 {
    // Too few words to say anything: two untitled imports ("New chat") share
    // their one word completely, and containment scored that as a repeat.
    if ta.len().min(tb.len()) < 4 {
        return 0.0;
    }
    let (small, large) = if ta.len() <= tb.len() { (ta, tb) } else { (tb, ta) };
    let shared = small.iter().filter(|t| large.contains(*t)).count() as f64;
    let jaccard = shared / (ta.len() as f64 + tb.len() as f64 - shared);
    // Containment, so a short idea fully said inside a longer one still
    // counts. Damped when one side is far longer: a one-line note's few common
    // words all turn up somewhere in a long talk by chance.
    let contain = shared / small.len() as f64;
    let lopsided = (3.0 * small.len() as f64 / large.len() as f64).sqrt().min(1.0);
    jaccard.max(contain * 0.88 * lopsided)
}

/// The most similar item to each one, when it is similar enough to mention.
///
/// Returns a map from an item's id to the id of its closest match. An item
/// with no close neighbour is simply absent.
///
/// `group_of`: items in the same group are never each other's repeat — two
/// ideas from one conversation are that conversation, not something said
/// again. `flags`: when given, only `a` of a pair where `flags(a, b)` is true
/// is marked — the newer of two conversations is the repeat.
pub fn repeated_among<T>(
    items: &[T],
    id_of: impl Fn(&T) -> i64,
    text_of: impl Fn(&T) -> String,
    floor: f64,
    group_of: Option<&dyn Fn(&T) -> Option<i64>>,
    flags: Option<&dyn Fn(&T, &T) -> bool>,
) -> BTreeMap<i64, i64> {
    let mut matches = BTreeMap::new();
    // Split each text once, not once per pair.
    let toks: Vec<HashSet<String>> = items.iter().map(|i| tokens(&text_of(i))).collect();
    let groups: Vec<Option<i64>> = items.iter().map(|i| group_of.and_then(|g| g(i))).collect();
    let ids: Vec<i64> = items.iter().map(&id_of).collect();
    for i in 0..items.len() {
        if toks[i].len() < 4 {
            continue;
        }
        for j in i + 1..items.len() {
            if groups[i].is_some() && groups[i] == groups[j] {
                continue;
            }
            if token_similarity(&toks[i], &toks[j]) < floor {
                continue;
            }
            let (a, b) = (ids[i], ids[j]);
            if !matches.contains_key(&a) && flags.is_none_or(|f| f(&items[i], &items[j])) {
                matches.insert(a, b);
            }
            if !matches.contains_key(&b) && flags.is_none_or(|f| f(&items[j], &items[i])) {
                matches.insert(b, a);
            }
        }
    }
    matches
}

fn is_terminator(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '\n')
}

/// A text cut the way `/[^.!?\n]+[.!?\n]*\s*|\s+/g` cuts it: sentences with
/// their closing punctuation and the space after, and runs of bare space.
fn split_sentences(text: &str) -> Vec<&str> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let end_of = |i: usize| chars.get(i).map_or(text.len(), |(b, _)| *b);
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let start = i;
        if !is_terminator(chars[i].1) {
            while i < chars.len() && !is_terminator(chars[i].1) {
                i += 1;
            }
            while i < chars.len() && is_terminator(chars[i].1) {
                i += 1;
            }
            while i < chars.len() && chars[i].1.is_whitespace() {
                i += 1;
            }
        } else if chars[i].1.is_whitespace() {
            while i < chars.len() && chars[i].1.is_whitespace() {
                i += 1;
            }
        } else {
            // Punctuation with no sentence in front of it belongs to neither.
            i += 1;
            continue;
        }
        out.push(&text[end_of(start)..end_of(i)]);
    }
    out
}

/// A text cut into sentences, each marked when it is said again in `other` —
/// a sentence close to one of the other's, or whose words mostly sit there.
pub fn repeated_sentences(text: &str, other: &str) -> Vec<(String, bool)> {
    let theirs: Vec<HashSet<String>> =
        split_sentences(other).into_iter().map(tokens).filter(|t| t.len() >= 4).collect();
    let whole = tokens(other);
    split_sentences(text)
        .into_iter()
        .map(|sentence| {
            let mine = tokens(sentence);
            let contained =
                || mine.iter().filter(|t| whole.contains(*t)).count() as f64 / mine.len() as f64;
            let repeated = mine.len() >= 4
                && (theirs.iter().any(|t| token_similarity(&mine, t) >= 0.5) || contained() >= 0.8);
            (sentence.to_string(), repeated)
        })
        .collect()
}

/// Why two texts were matched: the meaning-carrying words they share.
pub fn shared_words(a: &str, b: &str) -> HashSet<String> {
    let tb = tokens(b);
    tokens(a).into_iter().filter(|t| tb.contains(t)).collect()
}

/// A piece of text cut into words, each marked when it is one of `words`.
pub fn mark_words(text: &str, words: &HashSet<String>) -> Vec<(String, bool)> {
    let wordish = |c: char| c.is_ascii_alphanumeric() || c == '\'';
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut run = String::new();
    let mut run_is_word = false;
    let mut flush = |run: &mut String, is_word: bool| {
        if !run.is_empty() {
            let hit = is_word && words.contains(run.to_lowercase().trim_matches('\''));
            out.push((std::mem::take(run), hit));
        }
    };
    for c in text.chars() {
        if wordish(c) != run_is_word {
            flush(&mut run, run_is_word);
            run_is_word = wordish(c);
        }
        run.push(c);
    }
    flush(&mut run, run_is_word);
    out
}

// ── which conversations likely say again what an earlier one said ───────────
//
// Only the later of the two carries the warning: the first time something was
// said is the original, and flagging it too sent people to delete the wrong
// one. A warning waved off stays off — it is kept here, per conversation.

const DISMISSED_KEY: &str = "repeats.dismissed";

thread_local! {
    pub static REPEATS_CHANGED: Bus<()> = const { Bus::new() };
}

pub fn dismissed_repeats() -> HashSet<i64> {
    stored(DISMISSED_KEY)
        .and_then(|s| serde_json::from_str::<Vec<serde_json::Value>>(&s).ok())
        .map(|v| v.iter().filter_map(|x| x.as_i64()).collect())
        .unwrap_or_default()
}

/// "Not a repeat": the warning on this conversation goes away for good.
pub fn dismiss_repeat(id: i64) {
    let mut now: Vec<i64> = dismissed_repeats().into_iter().collect();
    if !now.contains(&id) {
        now.push(id);
    }
    if let Ok(s) = serde_json::to_string(&now) {
        store(DISMISSED_KEY, &s);
    }
    REPEATS_CHANGED.with(|b| b.emit(()));
}

fn newer(a: &SessionSummary, b: &SessionSummary) -> bool {
    if !a.started_at.is_empty() && !b.started_at.is_empty() && a.started_at != b.started_at {
        return a.started_at > b.started_at;
    }
    a.id > b.id
}

/// From each later conversation to the earlier one it likely repeats.
pub fn later_repeats(sessions: &[SessionSummary], dismissed: &HashSet<i64>) -> BTreeMap<i64, i64> {
    // Imports are not thinking said twice: an export shares its framing
    // across every conversation in it, which flagged all of them.
    let lived: Vec<&SessionSummary> =
        sessions.iter().filter(|s| !is_import_conversation(&s.model)).collect();
    let mut found = repeated_among(
        &lived,
        |s| s.id,
        |s| format!("{} {}", s.title, s.opening),
        0.6,
        None,
        Some(&|a: &&SessionSummary, b: &&SessionSummary| newer(a, b)),
    );
    // Still in the pool above: a waved-off one can be the original of another.
    for id in dismissed {
        found.remove(id);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_claim_said_twice_is_alike() {
        let a = "Discipline means doing the work on days when motivation fails completely";
        let b = "Discipline means doing work on the days motivation completely fails";
        assert!(text_similarity(a, b) > 0.8);
        assert_eq!(text_similarity("New chat", "New chat"), 0.0);
    }

    #[test]
    fn sentences_keep_their_punctuation_and_space() {
        assert_eq!(split_sentences("One. Two!\n\nThree"), ["One. ", "Two!\n\n", "Three"]);
        assert_eq!(split_sentences("  lead"), ["  lead"]);
    }

    #[test]
    fn words_are_marked_in_place() {
        let words: HashSet<String> = ["system".to_string()].into();
        let marked = mark_words("The System, again", &words);
        assert_eq!(marked.iter().map(|(t, _)| t.as_str()).collect::<String>(), "The System, again");
        assert_eq!(marked.iter().filter(|(_, hit)| *hit).count(), 1);
    }
}
