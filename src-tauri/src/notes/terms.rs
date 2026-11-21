//! Coining terms: a short name for an idea that comes back across several notes
//! without the writer ever having named it, like "imaginary self-martyrdom".
//!
//! The model proposes and the person decides; nothing here is stored. What is
//! checked is what can be: a proposal has to rest on at least two of the notes
//! it was shown, and every quotation it offers has to be in one of those notes
//! word for word. A term whose support does not hold up is not shown at all.

use serde::Serialize;

use super::text;

/// Newest notes read in one go.
pub const MAX_NOTES: usize = 30;

/// How much of one note is read. Fragments are short; a long page is cut so one
/// does not crowd out the rest.
const NOTE_CHARS: usize = 1_500;

const MAX_TERMS: usize = 8;
const MAX_QUOTES: usize = 3;
const MAX_TERM_WORDS: usize = 6;
const TERM_CHARS: usize = 60;
const DEFINITION_CHARS: usize = 400;

/// A quotation shorter than this proves nothing: "the" is in every note.
const MIN_QUOTE_CHARS: usize = 6;

/// A note as the model sees it, and as quotations are checked against it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TermNote {
    pub id: i64,
    pub title: String,
    pub text: String,
}

/// A term the model suggests, with what it rests on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TermProposal {
    pub term: String,
    pub definition: String,
    /// Ids of the notes it draws on, at least two.
    pub note_ids: Vec<i64>,
    /// Words copied from those notes, one to three.
    pub quotes: Vec<String>,
}

/// The notes worth reading, given as (id, title, plain text) newest first:
/// blank ones are left out, each is cut to [`NOTE_CHARS`], and no more than
/// [`MAX_NOTES`] are kept.
pub fn prepare(items: impl IntoIterator<Item = (i64, String, String)>) -> Vec<TermNote> {
    items
        .into_iter()
        .filter(|(_, _, body)| !body.trim().is_empty())
        .take(MAX_NOTES)
        .map(|(id, title, body)| TermNote {
            id,
            title: title.trim().to_string(),
            text: text::clip(body.trim(), NOTE_CHARS),
        })
        .collect()
}

/// One note recurring nowhere is nothing to coin: say so before asking.
pub fn check(notes: &[TermNote]) -> Result<(), String> {
    if notes.len() < 2 {
        return Err(
            "Coining a term needs at least two notes with something written in them.".into()
        );
    }
    Ok(())
}

const BRIEF: &str = "\
You are reading someone's private notes, written at different times. Some ideas \
come back in several of them under different words without the writer ever \
having named them. Your job is to coin short names for those recurring ideas.

Coin at most eight terms. A term is a short name (two to five words) for one \
idea that recurs across SEVERAL different notes, in the writer's own register, \
like \"imaginary self-martyrdom\". Do not coin a term for a subject that is \
merely mentioned (a country, a person, an object), or for something that is in \
one note only. Define each in one sentence, in the writer's own terms: what the \
idea says, not what a dictionary would. No flattery.

For each term write exactly these lines, with a blank line between terms, \
keeping the labels in English:
TERM: the name
MEANS: one sentence
NOTES: the numbers of the notes it draws on, separated by commas (at least two)
QUOTE: words copied exactly from one of those notes
QUOTE: (one to three QUOTE lines)

A quotation is copied character for character from the note, in the language \
it was written in, never shortened or tidied. If you cannot find at least two \
notes and a real quotation for a term, leave the term out. Write nothing else.";

pub fn system() -> String {
    format!("{BRIEF}{}", crate::settings::language_instruction())
}

/// The user turn: each note fenced and numbered with its id, in the order given.
pub fn request(notes: &[TermNote]) -> String {
    let mut out = String::new();
    for n in notes {
        let title = if n.title.is_empty() { "untitled" } else { n.title.as_str() };
        out.push_str(&format!("NOTE {} ({title}):\n\"\"\"\n{}\n\"\"\"\n\n", n.id, n.text));
    }
    out.push_str("Now give the terms.");
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Label {
    Term,
    Means,
    Notes,
    Quote,
}

fn read_label(line: &str) -> Option<(Label, &str)> {
    let (head, rest) = line.split_once(':')?;
    let head = head.trim().to_ascii_lowercase();
    let label = match head.as_str() {
        "term" | "name" => Label::Term,
        "means" | "meaning" | "definition" => Label::Means,
        "notes" | "note" | "ids" | "from" => Label::Notes,
        "quote" | "quotes" => Label::Quote,
        _ => return None,
    };
    Some((label, rest.trim()))
}

#[derive(Default)]
struct Draft {
    term: String,
    means: String,
    ids: Vec<i64>,
    quotes: Vec<String>,
}

/// Every whole number in `s`: `3, 7 and 12`, `[3] [7]` and `note 3, note 7`.
fn numbers(s: &str) -> Vec<i64> {
    s.split(|c: char| !c.is_ascii_digit()).filter_map(|d| d.parse().ok()).collect()
}

/// Judge a finished draft against the notes it was given.
fn accept(draft: Draft, notes: &[TermNote], taken: &[String]) -> Option<TermProposal> {
    let term = text::collapse(text::unquote(&draft.term));
    let words = term.split_whitespace().count();
    if !text::has_word(&term)
        || words > MAX_TERM_WORDS
        || term.chars().count() > TERM_CHARS
        || taken.iter().any(|t| t.to_lowercase() == term.to_lowercase())
    {
        return None;
    }
    let definition = text::collapse(&draft.means);
    if !text::has_word(&definition) {
        return None;
    }

    // Only notes that were shown, each once.
    let mut note_ids: Vec<i64> = Vec::new();
    for id in draft.ids {
        if notes.iter().any(|n| n.id == id) && !note_ids.contains(&id) {
            note_ids.push(id);
        }
    }
    if note_ids.len() < 2 {
        return None;
    }

    // A quotation has to be in one of the notes the term claims.
    let cited: Vec<&str> =
        notes.iter().filter(|n| note_ids.contains(&n.id)).map(|n| n.text.as_str()).collect();
    let found =
        |c: &str| c.chars().count() >= MIN_QUOTE_CHARS && cited.iter().any(|t| t.contains(c));
    let mut quotes: Vec<String> = Vec::new();
    for q in &draft.quotes {
        if quotes.len() == MAX_QUOTES {
            break;
        }
        if let Some(kept) = text::verbatim(q, found) {
            if !quotes.iter().any(|x| x == kept) {
                quotes.push(kept.to_string());
            }
        }
    }
    if quotes.is_empty() {
        return None;
    }
    Some(TermProposal {
        term,
        definition: text::clip(&definition, DEFINITION_CHARS),
        note_ids,
        quotes,
    })
}

/// Read the model's terms and keep the ones that stand up.
///
/// `taken` is every term already in use, which is never proposed again, and
/// neither is one proposed twice. At most eight come back, in the order given.
pub fn parse(raw: &str, notes: &[TermNote], taken: &[String]) -> Vec<TermProposal> {
    let mut drafts: Vec<Draft> = Vec::new();
    let mut last: Option<Label> = None;
    for line in raw.lines() {
        let line = text::strip_marker(line).replace("**", "").replace("__", "");
        let line = line.trim();
        if line.is_empty() {
            last = None;
            continue;
        }
        let Some((label, value)) = read_label(line) else {
            // A definition wrapped on to a second line; anything else loose is
            // the model talking to us.
            if let (Some(Label::Means), Some(d)) = (last, drafts.last_mut()) {
                d.means.push(' ');
                d.means.push_str(line);
            }
            continue;
        };
        last = Some(label);
        if label == Label::Term {
            drafts.push(Draft { term: value.to_string(), ..Draft::default() });
            continue;
        }
        // Lines before the first TERM belong to nothing.
        let Some(d) = drafts.last_mut() else { continue };
        match label {
            Label::Means => d.means = value.to_string(),
            Label::Notes => d.ids.extend(numbers(value)),
            Label::Quote => d.quotes.push(value.to_string()),
            Label::Term => {}
        }
    }

    let mut taken: Vec<String> = taken.to_vec();
    let mut out = Vec::new();
    for d in drafts {
        if out.len() == MAX_TERMS {
            break;
        }
        if let Some(p) = accept(d, notes, &taken) {
            taken.push(p.term.clone());
            out.push(p);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: i64, title: &str, text: &str) -> TermNote {
        TermNote { id, title: title.into(), text: text.into() }
    }

    fn notes() -> Vec<TermNote> {
        vec![
            note(
                10,
                "The tailor",
                "The tailor sewed the crown in the dark, and blamed himself for the cold.",
            ),
            note(
                11,
                "Bread",
                "The price of bread is what the king forgets. I suffer so that nobody has to.",
            ),
            note(12, "", "Kings are stories. Nobody needs me to suffer, but I do it anyway."),
        ]
    }

    const GOOD: &str = "\
TERM: imaginary self-martyrdom
MEANS: Suffering on behalf of people who never asked for it.
NOTES: 11, 12
QUOTE: I suffer so that nobody has to
QUOTE: Nobody needs me to suffer";

    fn term_names(p: &[TermProposal]) -> Vec<&str> {
        p.iter().map(|t| t.term.as_str()).collect()
    }

    #[test]
    fn blank_notes_are_skipped_long_ones_cut_and_thirty_kept() {
        let mut items = vec![(1, "Blank".to_string(), "  ".to_string())];
        items.extend((2..60).map(|i| (i, format!("N{i}"), "word ".repeat(1_000))));
        let got = prepare(items);
        assert_eq!(got.len(), MAX_NOTES);
        assert_eq!(got[0].id, 2, "the blank one is gone and the order is kept");
        assert!(got[0].text.chars().count() <= NOTE_CHARS + 1);
        assert!(got[0].text.ends_with('\u{2026}'));
    }

    #[test]
    fn fewer_than_two_notes_is_refused_before_asking() {
        assert!(check(&[]).is_err());
        assert!(check(&notes()[..1]).is_err());
        assert!(check(&notes()[..2]).is_ok());
    }

    #[test]
    fn the_request_numbers_each_note_by_its_id() {
        let q = request(&notes());
        assert!(q.contains("NOTE 10 (The tailor):"));
        assert!(q.contains("NOTE 12 (untitled):"));
    }

    #[test]
    fn the_prompt_wants_terms_across_several_notes_and_exact_quotes() {
        let s = system();
        for needle in ["SEVERAL", "TERM:", "MEANS:", "NOTES:", "QUOTE:", "character for character"]
        {
            assert!(s.contains(needle), "{needle}");
        }
    }

    #[test]
    fn a_clean_block_becomes_a_proposal() {
        let got = parse(GOOD, &notes(), &[]);
        assert_eq!(
            got,
            vec![TermProposal {
                term: "imaginary self-martyrdom".into(),
                definition: "Suffering on behalf of people who never asked for it.".into(),
                note_ids: vec![11, 12],
                quotes: vec![
                    "I suffer so that nobody has to".into(),
                    "Nobody needs me to suffer".into()
                ],
            }]
        );
    }

    #[test]
    fn bullets_bold_quote_marks_and_wrapped_definitions_are_tolerated() {
        let got = parse(
            "Here are the terms:\n\n\
             1. **TERM:** \"Imaginary self-martyrdom\"\n\
             **MEANS:** Suffering for people\n\
             who never asked for it.\n\
             **NOTES:** [11], [12] and note 10\n\
             - QUOTE: \u{201c}I suffer so that nobody has to\u{201d}\n\
             - QUOTE: Nobody needs me to suffer...\n\n\
             Hope that helps!",
            &notes(),
            &[],
        );
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].term, "Imaginary self-martyrdom");
        assert_eq!(got[0].definition, "Suffering for people who never asked for it.");
        assert_eq!(got[0].note_ids, vec![11, 12, 10]);
        assert_eq!(
            got[0].quotes,
            vec!["I suffer so that nobody has to", "Nobody needs me to suffer"]
        );
    }

    #[test]
    fn a_proposal_needs_two_distinct_notes_that_were_shown() {
        let one = GOOD.replace("NOTES: 11, 12", "NOTES: 11");
        assert!(parse(&one, &notes(), &[]).is_empty());
        let twice = GOOD.replace("NOTES: 11, 12", "NOTES: 11, 11");
        assert!(parse(&twice, &notes(), &[]).is_empty());
        let stranger = GOOD.replace("NOTES: 11, 12", "NOTES: 11, 999");
        assert!(parse(&stranger, &notes(), &[]).is_empty(), "999 was never sent");
        let two = GOOD.replace("NOTES: 11, 12", "NOTES: 11, 999, 12");
        assert_eq!(parse(&two, &notes(), &[])[0].note_ids, vec![11, 12]);
    }

    #[test]
    fn a_quote_that_is_not_in_the_notes_word_for_word_is_dropped() {
        let got = parse(
            "TERM: borrowed crown\nMEANS: Authority lent, not owned.\nNOTES: 10, 11\n\
             QUOTE: the tailor sewed the crown\n\
             QUOTE: The tailor sewed the crown in the dark\n\
             QUOTE: what the king always forgets",
            &notes(),
            &[],
        );
        assert_eq!(got[0].quotes, vec!["The tailor sewed the crown in the dark"]);
    }

    #[test]
    fn a_quote_from_a_note_the_term_does_not_name_does_not_count() {
        // The wording is in note 12, which this term does not draw on.
        let got = parse(
            "TERM: borrowed crown\nMEANS: Authority lent.\nNOTES: 10, 11\nQUOTE: Kings are stories.",
            &notes(),
            &[],
        );
        assert!(got.is_empty());
    }

    #[test]
    fn with_no_quote_left_the_term_is_dropped() {
        let got = parse(
            "TERM: borrowed crown\nMEANS: Authority lent.\nNOTES: 10, 11\nQUOTE: invented words here",
            &notes(),
            &[],
        );
        assert!(got.is_empty());
    }

    #[test]
    fn a_quote_too_short_to_prove_anything_is_dropped() {
        let got = parse(
            "TERM: borrowed crown\nMEANS: Authority lent.\nNOTES: 10, 11\nQUOTE: The\nQUOTE: crown",
            &notes(),
            &[],
        );
        assert!(got.is_empty());
    }

    #[test]
    fn at_most_three_quotes_are_kept() {
        let got = parse(
            "TERM: borrowed crown\nMEANS: x.\nNOTES: 10, 11, 12\n\
             QUOTE: The tailor sewed\nQUOTE: Kings are stories\nQUOTE: The price of bread\n\
             QUOTE: I suffer so that",
            &notes(),
            &[],
        );
        assert_eq!(got[0].quotes.len(), MAX_QUOTES);
    }

    #[test]
    fn a_term_already_in_use_is_skipped_whatever_its_case() {
        let taken = vec!["Imaginary Self-Martyrdom".to_string()];
        assert!(parse(GOOD, &notes(), &taken).is_empty());
    }

    #[test]
    fn a_term_proposed_twice_is_proposed_once() {
        let two = format!("{GOOD}\n\n{}", GOOD.replace("self-martyrdom", "Self-Martyrdom"));
        assert_eq!(parse(&two, &notes(), &[]).len(), 1);
    }

    #[test]
    fn an_over_long_or_empty_term_and_a_missing_definition_are_dropped() {
        let long =
            GOOD.replace("imaginary self-martyrdom", "a name that goes on for far too many words");
        assert!(parse(&long, &notes(), &[]).is_empty());
        let nameless = GOOD.replace("imaginary self-martyrdom", "");
        assert!(parse(&nameless, &notes(), &[]).is_empty());
        let undefined =
            GOOD.replace("MEANS: Suffering on behalf of people who never asked for it.", "MEANS:");
        assert!(parse(&undefined, &notes(), &[]).is_empty());
    }

    #[test]
    fn eight_terms_at_most_and_lines_before_the_first_term_belong_to_nothing() {
        let mut raw = String::from("QUOTE: orphan\nNOTES: 10, 11\n\n");
        for i in 0..12 {
            raw.push_str(&format!(
                "{}\n\n",
                GOOD.replace("imaginary self-martyrdom", &format!("term {i}"))
            ));
        }
        let got = parse(&raw, &notes(), &[]);
        assert_eq!(got.len(), MAX_TERMS);
        assert_eq!(term_names(&got)[0], "term 0");
    }

    #[test]
    fn garbage_never_panics() {
        for raw in [
            ":",
            "TERM:",
            "TERM: x\nNOTES: 99999999999999999999999",
            "\u{0}",
            "QUOTE:\nMEANS:",
            "**:**",
        ] {
            let _ = parse(raw, &notes(), &[]);
        }
        assert!(parse("", &[], &[]).is_empty());
    }
}
