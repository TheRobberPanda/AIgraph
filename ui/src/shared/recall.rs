//! Pulling recall markers out of a reply.
//!
//! The model is told to end the one sentence that connects to an earlier idea
//! with `[[recall:N]]`, right after its full stop. The marker never reaches
//! the screen, but the sentence in front of it is turned into an inline
//! highlight the UI can show the idea's source on.
//!
//! Only that sentence. Highlighting the whole paragraph it sat in painted
//! everything around the connection as though all of it rested on the old
//! idea, when usually one sentence did.
//!
//! Models follow the shape loosely: `[[Recall: 3]]`, or the marker alone on
//! the line after its paragraph. Both are accepted.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

use fancy_regex::{Captures, Regex};
use leptos::prelude::*;

use crate::local::{now_ms, store, stored};
use crate::shared::graph::load_graph;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid pattern")
}

static MARKER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\[\[\s*recall\s*:\s*(\d+)\s*\]\]"));

/// `[633]` in the prose: the model copying the number off the block's
/// `- [633] title` line instead of writing the marker. Not a markdown link,
/// not part of `[[…]]`, and taken with the rest of its sentence, so the marker
/// can go where it was meant to — after the full stop.
static BARE: LazyLock<Regex> =
    LazyLock::new(|| re(r"\s?(?<!\[)\[(\d+)\](?![(\]])([^.!?…\n]*[.!?…]?)"));

static LEAD: LazyLock<Regex> =
    LazyLock::new(|| re(r"^\s*(?:(?:[-*+]|\d+[.)]|#{1,6}|>)\s+)*"));
static LINKED: LazyLock<Regex> = LazyLock::new(|| re(r"\[([^\]]+)\]\(recall:(\d+)\)"));
static OPEN_MARKER: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\[\[\s*open\s*:[^\]]*\]\]"));
static BOLD: LazyLock<Regex> = LazyLock::new(|| re(r"\*\*([^*\n]+)\*\*"));
static BOLD_SENTENCE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?m)(?:[^.!?…\n*]|\*(?!\*))*\*\*([^*\n]+)\*\*[^\n]*?(?:[.!?…](?=\s|$)|$)")
});
static SENTENCE: LazyLock<Regex> =
    LazyLock::new(|| re(r"(?m)[^.!?…\n]+(?:[.!?…](?=\s|$)|$)"));
static HAS_RECALL: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\[\[\s*recall"));
static NEXT_IS_MARK: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*(?:\[\[|\[\d)"));
static ECHO_CUE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)\b(?:earlier|before|previously|last time|already (?:said|wrote|recorded)|you recorded|you wrote|you said|your own|connects? to|connects with|extend(?:s|ed)?|echo(?:es|ed)?|aligns? with|relates? to|builds? on|consistent with)\b")
});
static POINTS_BACK: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?i)\b(?:earlier|before|previously|you recorded|you wrote|you said)\b")
});

fn is_match(re: &Regex, text: &str) -> bool {
    re.is_match(text).unwrap_or(false)
}

/// Turn every bare `[N]` into the marker it should have been.
fn normalise(text: &str) -> String {
    BARE.replace_all(text, |c: &Captures| format!("{}[[recall:{}]]", &c[2], &c[1])).into_owned()
}

/// The scheme the highlight travels under through the markdown renderer.
pub const RECALL_SCHEME: &str = "recall:";

/// Drop a marker still arriving at the very end of a streamed reply, so
/// `[[reca` is not typed out and then snatched away a token later.
fn drop_partial(text: &str) -> &str {
    let Some(mut at) = text.rfind('[') else { return text };
    if at > 0 && text.as_bytes()[at - 1] == b'[' {
        at -= 1;
    }
    let tail: String = text[at..].to_lowercase().split_whitespace().collect();
    let digits_then = |rest: &str, close: bool| {
        let digits = rest.trim_end_matches(']');
        let closers = rest.len() - digits.len();
        !digits.is_empty()
            && digits.bytes().all(|b| b.is_ascii_digit())
            && closers <= usize::from(close)
    };
    let partial = "[[recall:".starts_with(&tail)
        || tail.strip_prefix("[[recall:").is_some_and(|r| digits_then(r, true))
        || (!tail.starts_with("[[") && tail.strip_prefix('[').is_some_and(|r| digits_then(r, false)));
    if partial {
        &text[..at]
    } else {
        text
    }
}

/// How many `**`, lone `*` and backticks a span holds.
fn inline_counts(span: &str) -> (usize, usize, usize) {
    let b = span.as_bytes();
    let (mut bold, mut lone, mut code) = (0, 0, 0);
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'`' => code += 1,
            b'*' if b.get(i + 1) == Some(&b'*') => {
                bold += 1;
                // A third star in a row is neither a pair nor alone.
                i += 2;
                while b.get(i) == Some(&b'*') && b.get(i + 1) != Some(&b'*') {
                    i += 1;
                }
                continue;
            }
            b'*' => lone += 1,
            _ => {}
        }
        i += 1;
    }
    (bold, lone, code)
}

/// Whether `at` sits inside an emphasis or code run still open at that point.
fn inside_inline(body: &str, at: usize) -> bool {
    let (bold, lone, code) = inline_counts(&body[..at]);
    bold % 2 == 1 || lone % 2 == 1 || code % 2 == 1
}

fn ends_sentence(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | '…')
}

/// Where the sentence ending at the end of `body` begins.
fn sentence_start(body: &str) -> usize {
    // From the character before the closing punctuation, back to the previous
    // sentence end or line break. A full stop inside an emphasis run is not a
    // sentence end: an idea's title is set in bold and often holds two
    // sentences of its own, and cutting at one left an unclosed `**`.
    let chars: Vec<(usize, char)> = body.char_indices().collect();
    if chars.len() < 2 {
        return 0;
    }
    for j in (0..=chars.len() - 2).rev() {
        let (_, c) = chars[j];
        let (next_at, next) = chars[j + 1];
        if c == '\n' {
            return next_at;
        }
        if ends_sentence(c) && next.is_whitespace() && !inside_inline(body, next_at) {
            return next_at;
        }
    }
    0
}

/// Whether a span can be wrapped in a link without breaking the markdown
/// around it — an emphasis or code run opened outside it and closed inside,
/// or a link of its own.
fn wrappable(span: &str) -> bool {
    if span.contains(['[', ']']) {
        return false;
    }
    let (bold, lone, code) = inline_counts(span);
    bold % 2 == 0 && code % 2 == 0 && lone % 2 == 0
}

/// Rewrite a reply so each marked sentence becomes `[sentence](recall:N)`,
/// and every marker is gone.
///
/// A link, because it is the one inline span markdown already has: the
/// renderer then hands it to a component that draws the highlight, and the
/// rest of the reply renders exactly as it would without recall in it.
pub fn mark_recall(text: &str) -> String {
    let src = normalise(drop_partial(text));
    let mut out = String::new();
    let mut from = 0;
    for m in MARKER.captures_iter(&src).flatten() {
        let whole = m.get(0).expect("a match");
        let seg = &src[from..whole.start()];
        from = whole.end();
        let body = seg.trim_end();
        let trailing = &seg[body.len()..];
        let mut start = sentence_start(body);
        // A list bullet, a heading mark or a quote mark belongs to the line,
        // not to the sentence.
        if let Ok(Some(lead)) = LEAD.find(&body[start..]) {
            start += lead.end();
        }
        let sentence = &body[start..];
        if !sentence.trim().is_empty() && wrappable(sentence) {
            out.push_str(&body[..start]);
            out.push_str(&format!("[{sentence}]({RECALL_SCHEME}{})", &m[1]));
            out.push_str(trailing);
        } else {
            out.push_str(seg);
        }
    }
    out.push_str(&src[from..]);
    out
}

/// The marked sentences on their own, with the idea each draws on — for a
/// place that shows a reply's short version.
pub fn recall_sentences(text: &str) -> Vec<(i64, String)> {
    let marked = mark_recall(&with_kept_markers(text));
    LINKED
        .captures_iter(&marked)
        .flatten()
        .filter_map(|m| {
            let sentence = m[1].replace("**", "").replace("__", "").replace('`', "");
            let sentence = sentence.trim();
            (!sentence.is_empty()).then(|| Some((m[2].parse().ok()?, sentence.to_string())))?
        })
        .collect()
}

/// A reply with every marker removed, for anywhere that cannot highlight.
pub fn strip_recall(text: &str) -> String {
    MARKER.replace_all(&normalise(drop_partial(text)), "").into_owned()
}

// Replies are stored with their markers taken out (see `strip_markers` in
// chat/mod.rs), so a conversation opened again came back with no highlights.
// The marked text is kept here, keyed by what the stored text will look like,
// and put back when that text is shown again.
const KEPT_KEY: &str = "aigraph:recall-marked";
const KEPT_MAX: usize = 400;

fn key_of(text: &str) -> String {
    OPEN_MARKER.replace_all(&strip_recall(text), "").split_whitespace().collect()
}

thread_local! {
    /// In insertion order, oldest first.
    static KEPT: RefCell<Option<Vec<(String, String)>>> = const { RefCell::new(None) };
}

fn with_kept<T>(f: impl FnOnce(&mut Vec<(String, String)>) -> T) -> T {
    KEPT.with(|k| {
        let mut k = k.borrow_mut();
        f(k.get_or_insert_with(|| {
            stored(KEPT_KEY).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
        }))
    })
}

/// The reply with its markers, if it had any — remembering or restoring them.
pub fn with_kept_markers(text: &str) -> String {
    let key = key_of(text);
    with_kept(|map| {
        if !is_match(&MARKER, text) && !is_match(&BARE, text) {
            return map
                .iter()
                .find(|(k, _)| *k == key)
                .map_or_else(|| text.to_string(), |(_, v)| v.clone());
        }
        if map.iter().any(|(k, v)| *k == key && v == text) {
            return text.to_string();
        }
        // Mid-stream the reply grows a token at a time: the version before
        // this one is a prefix of it, and goes.
        if map.last().is_some_and(|(last, _)| key.starts_with(last.as_str())) {
            map.pop();
        }
        map.retain(|(k, _)| *k != key);
        map.push((key, text.to_string()));
        if map.len() > KEPT_MAX {
            let extra = map.len() - KEPT_MAX;
            map.drain(..extra);
        }
        if let Ok(s) = serde_json::to_string(map) {
            store(KEPT_KEY, &s);
        }
        text.to_string()
    })
}

fn marked_ids(text: &str) -> HashSet<i64> {
    MARKER.captures_iter(&normalise(text)).flatten().filter_map(|m| m[1].parse().ok()).collect()
}

/// Put back marks the model left out.
///
/// It is told to name the idea in bold and mark the sentence, and sometimes
/// does only the first. A sentence that names a known idea's full title in
/// bold, when that idea is not marked anywhere in the reply, gets the mark it
/// should have had.
///
/// The title is matched exactly first. When the model rewords it, the bold
/// span is also scored against the known titles, and marked only when one of
/// them clearly wins. Under-merge: a wrong highlight ties a sentence to an
/// idea it never drew on, which is worse than no highlight at all.
pub fn mark_named_ideas(text: &str, titles: &HashMap<String, i64>) -> String {
    if titles.is_empty() || !text.contains("**") {
        return text.to_string();
    }
    let mut marked = marked_ids(text);
    let known = known_titles(titles);
    BOLD_SENTENCE
        .replace_all(text, |c: &Captures| {
            let whole = c.get(0).expect("a match");
            let sentence = whole.as_str();
            if is_match(&HAS_RECALL, sentence) || is_match(&NEXT_IS_MARK, &text[whole.end()..]) {
                return sentence.to_string();
            }
            for b in BOLD.captures_iter(sentence).flatten() {
                let name = title_key(&b[1]);
                let id =
                    titles.get(&name).copied().or_else(|| best_match(&stems(&name), &known, &marked));
                if let Some(id) = id.filter(|id| !marked.contains(id)) {
                    marked.insert(id);
                    return format!("{sentence}[[recall:{id}]]");
                }
            }
            sentence.to_string()
        })
        .into_owned()
}

/// Put back marks for ideas the model paraphrased.
///
/// Just as often it names the old idea in its own words, with neither bold
/// nor a mark. A sentence that points back ("earlier", "before", "you
/// recorded", "this connects to") and carries most of a known title's words
/// gets that idea's mark.
pub fn mark_echoed_ideas(text: &str, titles: &HashMap<String, i64>) -> String {
    if titles.is_empty() || !is_match(&ECHO_CUE, text) {
        return text.to_string();
    }
    let mut marked = marked_ids(text);
    let known = known_titles(titles);
    SENTENCE
        .replace_all(text, |c: &Captures| {
            let whole = c.get(0).expect("a match");
            let sentence = whole.as_str();
            if !is_match(&ECHO_CUE, sentence)
                || is_match(&HAS_RECALL, sentence)
                || is_match(&NEXT_IS_MARK, &text[whole.end()..])
            {
                return sentence.to_string();
            }
            match best_match(&stems(sentence), &known, &marked) {
                Some(id) => {
                    marked.insert(id);
                    format!("{sentence}[[recall:{id}]]")
                }
                None => sentence.to_string(),
            }
        })
        .into_owned()
}

const STOP: &[&str] = &[
    "a", "an", "the", "of", "to", "in", "is", "are", "be", "it", "that", "this", "and", "or",
    "for", "on", "with", "as", "by", "not", "no", "your", "you", "what", "their", "them", "they",
    "its", "from", "at", "was", "were", "has", "have", "who", "which", "but", "into", "than",
];

/// Content words, cut to a stem so "requires" meets "require".
fn stems(s: &str) -> HashSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_ascii_lowercase())
        .filter(|w| w.len() > 2 && !STOP.contains(w))
        .map(|w| w[..w.len().min(5)].to_string())
        .collect()
}

/// Every known title's stems, once, for the paraphrase match to score against.
fn known_titles(titles: &HashMap<String, i64>) -> Vec<(i64, HashSet<String>)> {
    titles.iter().map(|(key, id)| (*id, stems(key))).filter(|(_, w)| w.len() >= 2).collect()
}

/// The one known idea `said` clearly restates, if any.
///
/// Needs most of a title's content words (60%) and at least two of them, and
/// only a single winner: a tie means two ideas fit equally, and guessing
/// between them would over-merge.
fn best_match(
    said: &HashSet<String>,
    known: &[(i64, HashSet<String>)],
    marked: &HashSet<i64>,
) -> Option<i64> {
    let mut best: Option<(i64, f64)> = None;
    let mut ties = 0;
    for (id, words) in known {
        if marked.contains(id) {
            continue;
        }
        let hit = words.iter().filter(|w| said.contains(*w)).count();
        let score = hit as f64 / words.len() as f64;
        if hit >= 2 && score >= 0.6 {
            match best {
                Some((_, top)) if score < top => {}
                Some((_, top)) if score == top => ties += 1,
                _ => {
                    best = Some((*id, score));
                    ties = 1;
                }
            }
        }
    }
    best.filter(|_| ties == 1).map(|(id, _)| id)
}

/// A title as matched against bold text: case, quotes and end punctuation
/// aside.
pub fn title_key(title: &str) -> String {
    let stripped: String = title
        .to_lowercase()
        .chars()
        .filter(|c| !"“”\"‘’'.!?…:;,".contains(*c))
        .collect();
    stripped.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ── every idea's title, for matching bold text in a reply ───────────────────
//
// Loaded once, and again at most once a minute when a reply names something
// not in it yet (an idea recorded since).

thread_local! {
    static TITLES: ArcRwSignal<Arc<HashMap<String, i64>>> = ArcRwSignal::new(Arc::default());
    static LOADED_AT: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    static LOADING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn refresh_titles() {
    if LOADING.get() || now_ms() - LOADED_AT.get() < 60_000.0 {
        return;
    }
    LOADING.set(true);
    leptos::task::spawn_local(async {
        if let Ok(g) = load_graph(None).await {
            let next: HashMap<String, i64> = g
                .nodes
                .iter()
                .filter(|n| n.kind == "idea" && !n.label.trim().is_empty())
                .filter_map(|n| Some((title_key(&n.label), n.idea_id?)))
                .collect();
            TITLES.with(|t| t.set(Arc::new(next)));
        }
        LOADED_AT.set(now_ms());
        LOADING.set(false);
    });
}

/// The titles, refreshed when `text` names something in bold they lack. Read
/// inside a reactive closure: it re-runs when the titles arrive.
pub fn idea_titles(text: &str) -> Arc<HashMap<String, i64>> {
    let titles = TITLES.with(|t| t.get());
    let never = LOADED_AT.get() == 0.0;
    // A paraphrased idea has no bold to go by, so a reply that points back at
    // all is reason enough to load them the first time.
    if never && is_match(&POINTS_BACK, text) {
        refresh_titles();
    } else {
        let mut bold = BOLD.captures_iter(text).flatten().peekable();
        if bold.peek().is_some() && (never || bold.any(|b| !titles.contains_key(&title_key(&b[1])))) {
            refresh_titles();
        }
    }
    titles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marked_sentence_becomes_a_link_and_only_it() {
        let out = mark_recall("First thing. This ties back to it.[[recall:7]] After.");
        assert_eq!(out, "First thing. [This ties back to it.](recall:7) After.");
    }

    #[test]
    fn a_bullet_stays_outside_the_link() {
        let out = mark_recall("- It connects. [[Recall: 3]]");
        assert_eq!(out, "- [It connects.](recall:3) ");
    }

    #[test]
    fn a_bare_number_is_taken_as_the_marker() {
        assert_eq!(strip_recall("You said so [12] before. Next."), "You said so before. Next.");
        assert_eq!(mark_recall("You said so [12] before. Next."), "[You said so before.](recall:12) Next.");
    }

    #[test]
    fn a_marker_still_arriving_is_held_back() {
        assert_eq!(drop_partial("So far. [[reca"), "So far. ");
        assert_eq!(drop_partial("So far. [[recall:12"), "So far. ");
        assert_eq!(drop_partial("So far. [3"), "So far. ");
        assert_eq!(drop_partial("A [link](x) stays"), "A [link](x) stays");
    }

    #[test]
    fn a_full_stop_inside_bold_does_not_end_the_sentence() {
        let out = mark_recall("See **One. Two** here.[[recall:1]]");
        assert_eq!(out, "[See **One. Two** here.](recall:1)");
    }

    #[test]
    fn a_named_idea_gets_the_mark_it_lacked() {
        let titles: HashMap<String, i64> = [("discipline beats mood".to_string(), 4)].into();
        let out = mark_named_ideas("That is **Discipline beats mood** again. More.", &titles);
        assert_eq!(out, "That is **Discipline beats mood** again.[[recall:4]] More.");
        assert_eq!(title_key("“Discipline beats mood.”"), "discipline beats mood");
    }

    #[test]
    fn a_paraphrase_that_points_back_is_marked_once() {
        let titles: HashMap<String, i64> = [("morality needs belief".to_string(), 9)].into();
        let text = "Earlier you said morality without belief is nothing. Unrelated belief.";
        let out = mark_echoed_ideas(text, &titles);
        assert_eq!(out.matches("[[recall:9]]").count(), 1);
    }
}
