//! The idea hierarchy: what the model is asked when the person wants their
//! ideas gathered under main ideas, and when they want the strong ones found.
//!
//! A main idea is the larger truth that several ideas point at. It has no
//! quote and no evidence, only the ideas that sparked it, so it can never be
//! read out of a conversation: it exists because a person wrote it, or because
//! the model proposed it and the person accepted. This module only asks and
//! parses. A proposal is returned for the person to accept and nothing here
//! stores it; a rating is a number beside an idea, never part of its claim.
//!
//! Nothing the model says is trusted beyond what can be checked. A proposal
//! may only name ideas that were actually sent, and a reply that does not
//! parse yields no proposals rather than a guess.

use serde::Serialize;

use crate::notes::text;

/// Most ideas sent to the model in one request to group them.
pub const MAX_IDEAS: usize = 150;

/// How much of one claim the model is shown when grouping.
pub const CLAIM_CHARS: usize = 300;

/// Most main ideas asked for, and the most that are kept of the reply.
pub const MAX_PROPOSALS: usize = 6;

/// Longest title a main idea may have.
pub const TITLE_CHARS: usize = 120;

/// Ideas sent in one request to rate them.
pub const RATE_BATCH: usize = 8;

/// Most ideas `rate_ideas` will rate in one call.
pub const RATE_PER_CALL: usize = 60;

/// How much of one idea the model is shown when rating.
const RATE_CLAIM_CHARS: usize = 600;

/// Sparks listed under a main idea when it is rated; the rest are counted.
const RATE_SPARKS: usize = 8;

const WHY_CHARS: usize = 240;

/// An idea as the model sees it when asked to group ideas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: i64,
    pub title: String,
    pub claim: String,
}

/// A grouping the model proposed. Not stored: the person accepts it with
/// `create_main_idea`, which is the only thing that makes it an idea.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MainProposal {
    pub title: String,
    pub claim: String,
    pub child_ids: Vec<i64>,
    pub why: String,
}

// ----------------------------------------------------------- grouping

const SUGGEST_BRIEF: &str = "\
You help a person who thinks out loud about many subjects at once. Below are \
ideas they have had, each as `id | title | claim`. Some of them are pointers \
to one larger truth. That larger truth is a main idea.

A main idea is the larger truth that several of these ideas are pointers to. \
Ideas on very different subjects (kings, the price of bread, an evil tailor) \
can point at the same truth, so do NOT group ideas merely because they share \
a topic or a wording. Group them only when each one, taken seriously, says \
part of the same thing, and say what that thing is.

Write each main idea as one claim in the person's own voice, in plain words, \
and give it a short title of a few words.

If the person gave a suggestion, follow it.

Propose at most 6 main ideas. Each one gathers at least 2 of the ideas, and an \
idea may sit under more than one main idea. Leave out ideas that belong with \
none. Do not flatter the person or their ideas.

Reply with one line per main idea and nothing else, in the form:
MAIN: title | claim | ids: 3,7,12 | why: one sentence on what these ideas share
where the ids are the numbers given before the ideas.";

pub fn suggest_system() -> String {
    format!("{SUGGEST_BRIEF}{}", crate::settings::language_instruction())
}

/// The user turn: the ideas, one to a line, and the person's suggestion if
/// they gave one.
pub fn suggest_request(ideas: &[Candidate], hint: Option<&str>) -> String {
    let mut out = String::from("IDEAS:\n");
    for i in ideas {
        let title = text::collapse(&i.title);
        let claim = text::clip(&text::collapse(&i.claim), CLAIM_CHARS);
        let title = if title.is_empty() { claim.clone() } else { title };
        out.push_str(&format!("{} | {title} | {claim}\n", i.id));
    }
    if let Some(hint) = hint.map(str::trim).filter(|h| !h.is_empty()) {
        out.push_str(&format!(
            "\nThe person's suggestion: \"\"\"\n{}\n\"\"\"\n",
            text::clip(hint, 600)
        ));
    }
    out.push_str("\nNow give the MAIN lines.");
    out
}

/// Whether `line` is a `MAIN:` line, and what follows the label. Numbering,
/// bullets, bold and quote marks around the label are tolerated.
fn after_label(line: &str) -> Option<&str> {
    let wrapped = |c: char| "\"'`*_\u{201c}\u{201d}\u{2018}\u{2019}\u{00ab}\u{00bb}".contains(c);
    let s = text::strip_marker(line).trim_start_matches(wrapped);
    let head = s.get(..4)?;
    if !head.eq_ignore_ascii_case("main") {
        return None;
    }
    // `MAIN 2:` is as good as `MAIN:`.
    let rest = s[4..].trim_start_matches(|c: char| wrapped(c) || c.is_whitespace());
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = rest.trim_start_matches(|c: char| wrapped(c) || c.is_whitespace());
    let rest = rest.strip_prefix(':')?;
    Some(rest.trim_start_matches(|c: char| wrapped(c) || c.is_whitespace()))
}

/// What a `key: value` field holds, if it is that field.
fn value_of<'a>(field: &'a str, key: &str) -> Option<&'a str> {
    let wrapped = |c: char| "\"'`*_\u{201c}\u{201d}".contains(c) || c.is_whitespace();
    let s = field.trim_start_matches(wrapped);
    let head = s.get(..key.len())?;
    if !head.eq_ignore_ascii_case(key) {
        return None;
    }
    let rest = s[key.len()..].trim_start_matches(wrapped).strip_prefix(':')?;
    Some(rest.trim_start_matches(wrapped))
}

/// Every whole number in `s`, once each, in the order written: `3,7, 12`,
/// `[3, 7]`, `#3 and #7` all read the same.
fn numbers(s: &str) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::new();
    let mut digits = String::new();
    for c in s.chars().chain(std::iter::once(' ')) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            if let Ok(n) = digits.parse::<i64>() {
                if !out.contains(&n) {
                    out.push(n);
                }
            }
            digits.clear();
        }
    }
    out
}

/// At most `n` characters, with no ellipsis: a title that is too long is cut,
/// not annotated.
fn clamp(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        None => s.to_string(),
        Some((i, _)) => s[..i].trim_end().to_string(),
    }
}

fn clean(s: &str) -> String {
    text::collapse(text::unquote(s))
}

fn proposal(body: &str, sent: &[i64]) -> Option<MainProposal> {
    let fields: Vec<&str> = body.split('|').collect();
    let at = fields.iter().position(|f| value_of(f, "ids").is_some())?;
    // A title and a claim must come before the ids.
    if at < 2 {
        return None;
    }
    let title = clamp(&clean(fields[0]), TITLE_CHARS);
    let claim = clean(&fields[1..at].join(" | "));
    if !text::has_word(&title) || !text::has_word(&claim) {
        return None;
    }
    let ids = numbers(value_of(fields[at], "ids")?);
    // Every id must be one that was sent. A proposal naming an idea the model
    // was never shown is dropped whole: a spark that is not there would be a
    // claim about the person's thinking that nothing supports.
    if ids.len() < 2 || ids.iter().any(|id| !sent.contains(id)) {
        return None;
    }
    let why = fields[at + 1..].join(" | ");
    let why = value_of(&why, "why").unwrap_or(&why);
    Some(MainProposal { title, claim, child_ids: ids, why: text::clip(&clean(why), WHY_CHARS) })
}

/// Read the model's `MAIN:` lines. Only ideas that were sent may be named, a
/// group needs at least two, a group that names the same ideas as an earlier
/// one is dropped, and at most [`MAX_PROPOSALS`] are kept. Anything that does
/// not parse is skipped.
pub fn parse_proposals(raw: &str, sent: &[i64]) -> Vec<MainProposal> {
    let mut out: Vec<MainProposal> = Vec::new();
    let mut seen: Vec<Vec<i64>> = Vec::new();
    for line in raw.lines() {
        let Some(body) = after_label(line) else { continue };
        let Some(p) = proposal(body, sent) else { continue };
        let mut key = p.child_ids.clone();
        key.sort_unstable();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push(p);
        if out.len() == MAX_PROPOSALS {
            break;
        }
    }
    out
}

// ------------------------------------------------------------- rating

/// An idea to rate, as the model sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rateable {
    pub id: i64,
    pub title: String,
    pub claim: String,
    /// A main idea: rated on how well it covers its sparks.
    pub main: bool,
    /// How many conversations an extracted idea was said in.
    pub sessions: i64,
    /// What sparked a main idea, by title.
    pub sparks: Vec<String>,
    /// The idea's `updated_at` when it was read, written back with the rating
    /// so an edit made while the model was thinking is noticed.
    pub updated_at: String,
}

const RATE_BRIEF: &str = "\
You rate a person's ideas so that they can find their strongest thinking. You \
are not here to be kind: a vague or obvious idea should score low, an ordinary \
one in the middle, and only an idea that earns it high.

Score each idea from 0 to 10 on four questions:
- Is the claim clear and specific?
- Does it say something that is not already obvious?
- Is it supported? An idea said in more than one conversation counts for more. \
A main idea (marked MAIN, with the ideas that sparked it listed) is judged on \
how well it covers what its sparks say.
- Could it be used as a building block for a larger idea?
Roughly: 0-2 nothing there yet, 3-4 vague or obvious, 5-6 something in it, \
7-8 strong, 9-10 unusually sharp. Use the whole range.

Give one short sentence of reason for each (under twenty words), in the \
language the idea is written in, naming what is strong or missing in that \
idea in particular. No flattery.

Reply with one line per idea and nothing else, in the form:
id | score | reason
where id is the number given before the idea and score is a whole number.";

pub fn rate_system() -> String {
    format!("{RATE_BRIEF}{}", crate::settings::language_instruction())
}

/// The user turn: each idea in a fenced block under its id.
pub fn rate_request(batch: &[Rateable]) -> String {
    let mut out = String::new();
    for i in batch {
        let claim = text::clip(&text::collapse(&i.claim), RATE_CLAIM_CHARS);
        let title = text::collapse(&i.title);
        let title = if title.is_empty() { "untitled".to_string() } else { title };
        let how = if i.main {
            format!("MAIN, sparked by {} ideas", i.sparks.len())
        } else if i.sessions > 1 {
            format!("said in {} conversations", i.sessions)
        } else {
            "said in 1 conversation".to_string()
        };
        out.push_str(&format!("IDEA {} ({how}):\ntitle: {title}\nclaim: {claim}\n", i.id));
        if i.main && !i.sparks.is_empty() {
            out.push_str("sparks:\n");
            for s in i.sparks.iter().take(RATE_SPARKS) {
                out.push_str(&format!("- {}\n", text::clip(&text::collapse(s), 160)));
            }
            if i.sparks.len() > RATE_SPARKS {
                out.push_str(&format!("- and {} more\n", i.sparks.len() - RATE_SPARKS));
            }
        }
        out.push('\n');
    }
    out.push_str("Now give one `id | score | reason` line for each idea.");
    out
}

/// Read the model's rating lines. The same shape as for notes, so the same
/// reader: ids that were not asked about and repeats are dropped, a score is
/// clamped to 0..10 and an unreadable line leaves its idea unrated.
pub use crate::notes::rating::{parse as parse_ratings, Rating};

#[cfg(test)]
mod tests {
    use super::*;

    fn sent() -> Vec<i64> {
        vec![3, 7, 12, 20, 21]
    }

    fn p(title: &str, claim: &str, ids: &[i64], why: &str) -> MainProposal {
        MainProposal {
            title: title.into(),
            claim: claim.into(),
            child_ids: ids.to_vec(),
            why: why.into(),
        }
    }

    // ---- grouping: the request

    fn cand(id: i64, title: &str, claim: &str) -> Candidate {
        Candidate { id, title: title.into(), claim: claim.into() }
    }

    #[test]
    fn the_request_lists_each_idea_as_id_title_claim() {
        let q =
            suggest_request(&[cand(3, "Kings", "A king is a story."), cand(7, "", "Bread.")], None);
        assert!(q.contains("3 | Kings | A king is a story.\n"));
        assert!(q.contains("7 | Bread. | Bread.\n"), "no title: the claim stands in");
        assert!(!q.contains("suggestion"));
    }

    #[test]
    fn a_claim_is_cut_at_three_hundred_characters_and_whitespace_is_folded() {
        let q = suggest_request(&[cand(1, "T", &format!("a\n\nb {}", "word ".repeat(200)))], None);
        let line = q.lines().find(|l| l.starts_with("1 |")).unwrap();
        assert!(line.contains("a b word"), "line breaks inside a claim would break the list");
        assert!(line.chars().count() < CLAIM_CHARS + 20);
        assert!(line.ends_with('\u{2026}'));
    }

    #[test]
    fn the_persons_suggestion_is_passed_on_when_there_is_one() {
        let q = suggest_request(&[cand(1, "T", "C")], Some("  group the ones about money  "));
        assert!(q.contains("group the ones about money"));
        let none = suggest_request(&[cand(1, "T", "C")], Some("   "));
        assert!(!none.contains("suggestion"));
    }

    #[test]
    fn the_prompt_says_not_to_group_by_topic_and_to_follow_the_suggestion() {
        let s = suggest_system();
        for needle in [
            "do NOT group",
            "merely because they share",
            "kings, the price of bread",
            "own voice",
            "follow it",
            "at most 6",
            "Do not flatter",
            "MAIN: title | claim | ids:",
        ] {
            assert!(s.contains(needle), "{needle}");
        }
    }

    // ---- grouping: the reply

    #[test]
    fn a_clean_line_becomes_a_proposal() {
        let got = parse_proposals(
            "MAIN: Power is a story | Every king rules by being believed. | ids: 3,7,12 | why: Each is about belief.",
            &sent(),
        );
        assert_eq!(
            got,
            vec![p(
                "Power is a story",
                "Every king rules by being believed.",
                &[3, 7, 12],
                "Each is about belief."
            )]
        );
    }

    #[test]
    fn numbering_bullets_bold_quotes_and_stray_prose_are_tolerated() {
        let raw = "Here are my groups:\n\
                   1. MAIN: One | First claim. | ids: 3, 7 | why: Same thing.\n\
                   - **MAIN:** Two | Second claim. | **ids:** [12, 20] | **why:** Also same.\n\
                   * \"MAIN: Three | Third claim. | ids: #21 and #3 | why: Third.\"\n\
                   MAIN 4: Four | Fourth claim. | IDS: 7 and 12 | WHY: Fourth.\n\
                   Hope that helps!";
        let got = parse_proposals(raw, &sent());
        let titles: Vec<&str> = got.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(titles, ["One", "Two", "Three", "Four"]);
        assert_eq!(got[1].child_ids, vec![12, 20]);
        assert_eq!(got[1].why, "Also same.");
        assert_eq!(got[2].child_ids, vec![21, 3]);
        assert_eq!(got[3].why, "Fourth.");
    }

    #[test]
    fn a_missing_why_is_not_fatal_but_missing_ids_title_or_claim_are() {
        let got = parse_proposals("MAIN: T | C. | ids: 3,7", &sent());
        assert_eq!(got, vec![p("T", "C.", &[3, 7], "")]);
        for bad in [
            "MAIN: T | C.",
            "MAIN: T | ids: 3,7",
            "MAIN: | C. | ids: 3,7",
            "MAIN: T |  | ids: 3,7",
            "MAIN: ... | ... | ids: 3,7",
            "MAIN:",
            "MAIN: ids: 3,7",
        ] {
            assert!(parse_proposals(bad, &sent()).is_empty(), "{bad}");
        }
    }

    #[test]
    fn ids_must_have_been_sent_and_a_group_needs_two() {
        assert!(parse_proposals("MAIN: T | C. | ids: 3,99 | why: x", &sent()).is_empty());
        assert!(parse_proposals("MAIN: T | C. | ids: 3 | why: x", &sent()).is_empty());
        assert!(
            parse_proposals("MAIN: T | C. | ids: 3,3 | why: x", &sent()).is_empty(),
            "one idea twice is one idea"
        );
        assert!(parse_proposals("MAIN: T | C. | ids: none | why: x", &sent()).is_empty());
        assert!(parse_proposals("MAIN: T | C. | ids: 3,7", &[]).is_empty());
    }

    #[test]
    fn a_group_with_the_same_ideas_as_an_earlier_one_is_dropped() {
        let raw = "MAIN: First | One. | ids: 3,7 | why: a\n\
                   MAIN: Second | Two. | ids: 7,3 | why: b\n\
                   MAIN: Third | Three. | ids: 3,7,12 | why: c";
        let got = parse_proposals(raw, &sent());
        assert_eq!(got.iter().map(|g| g.title.as_str()).collect::<Vec<_>>(), ["First", "Third"]);
    }

    #[test]
    fn a_title_is_clamped_and_a_reply_is_capped_at_six() {
        let long = "w".repeat(300);
        let got = parse_proposals(&format!("MAIN: {long} | C. | ids: 3,7 | why: x"), &sent());
        assert_eq!(got[0].title.chars().count(), TITLE_CHARS);

        let many: String = (0..10)
            .map(|n| format!("MAIN: T{n} | C{n}. | ids: 3,7,{} | why: x\n", 100 + n))
            .collect();
        let ids: Vec<i64> = [3, 7].into_iter().chain(100..110).collect();
        assert_eq!(parse_proposals(&many, &ids).len(), MAX_PROPOSALS);
    }

    #[test]
    fn a_claim_or_reason_with_bars_in_it_is_kept_whole() {
        let got = parse_proposals("MAIN: T | A | B claim. | ids: 3,7 | why: x | y", &sent());
        assert_eq!(got[0].claim, "A | B claim.");
        assert_eq!(got[0].why, "x | y");
    }

    #[test]
    fn garbage_never_panics() {
        for raw in [
            "",
            "|",
            "MAIN",
            "MAIN:",
            "MAIN:|",
            "MAIN: | | | ids:",
            "\u{0}",
            "MAIN: a | b | ids: 99999999999999999999999,3,7",
            "MAIN: \u{201c}\u{015b}wi\u{0119}ty\u{201d} | \u{0142}\u{0142} | ids: 3,7",
            "\u{017c}ADNE: x",
            "M\u{0105}IN: x | y | ids: 3,7",
        ] {
            let _ = parse_proposals(raw, &sent());
        }
        let got = parse_proposals(
            "MAIN: \u{201c}\u{015b}wi\u{0119}ty\u{201d} | \u{0142}\u{0142} | ids: 3,7",
            &sent(),
        );
        assert_eq!(got[0].title, "\u{015b}wi\u{0119}ty");
    }

    // ---- rating

    fn rateable(id: i64, main: bool, sessions: i64, sparks: &[&str]) -> Rateable {
        Rateable {
            id,
            title: format!("Title {id}"),
            claim: format!("Claim {id}."),
            main,
            sessions,
            sparks: sparks.iter().map(|s| s.to_string()).collect(),
            updated_at: String::new(),
        }
    }

    #[test]
    fn the_rating_request_says_how_well_supported_each_idea_is() {
        let q = rate_request(&[
            rateable(4, false, 3, &[]),
            rateable(5, false, 1, &[]),
            rateable(6, true, 0, &["Kings", "Bread"]),
        ]);
        assert!(q.contains("IDEA 4 (said in 3 conversations):\ntitle: Title 4\nclaim: Claim 4."));
        assert!(q.contains("IDEA 5 (said in 1 conversation):"));
        assert!(q.contains("IDEA 6 (MAIN, sparked by 2 ideas):"));
        assert!(q.contains("sparks:\n- Kings\n- Bread\n"));
    }

    #[test]
    fn many_sparks_are_listed_up_to_a_limit_and_the_rest_counted() {
        let sparks: Vec<String> = (0..12).map(|n| format!("spark {n}")).collect();
        let refs: Vec<&str> = sparks.iter().map(String::as_str).collect();
        let q = rate_request(&[rateable(1, true, 0, &refs)]);
        assert!(q.contains("- spark 7\n"));
        assert!(!q.contains("- spark 8\n"));
        assert!(q.contains("- and 4 more\n"));
    }

    #[test]
    fn the_rating_prompt_names_the_criteria_and_says_not_to_be_kind() {
        let s = rate_system();
        for needle in [
            "not here to be kind",
            "clear and specific",
            "not already obvious",
            "more than one conversation",
            "how well it covers what its sparks say",
            "building block",
        ] {
            assert!(s.contains(needle), "{needle}");
        }
    }

    #[test]
    fn rating_lines_are_read_by_the_notes_reader() {
        let got =
            parse_ratings("12 | 8 | Specific.\n7 | 3 | Vague.\n99 | 9 | Not asked.", &[7, 12]);
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].id, got[0].score), (12, 0.8));
    }
}
