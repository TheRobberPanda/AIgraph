//! Proposing a look for a page from what it says: which paragraph is a title,
//! a heading or a quotation, and which few words deserve emphasis.
//!
//! The model only proposes. The page is not touched here, and what comes back is
//! checked the way an extraction quote is: a phrase to emphasise must be in the
//! paragraph word for word, or it is dropped. Nothing the model says can add,
//! change or remove the person's words.

use serde::Serialize;

use super::text;

/// A longer page is styled for its first this many paragraphs.
pub const MAX_PARAGRAPHS: usize = 80;

/// How much of one paragraph the model is shown. Phrases are still checked
/// against the whole of it.
const PARAGRAPH_CHARS: usize = 600;

const MAX_PHRASES: usize = 3;

const ROLES: [&str; 4] = ["title", "heading", "quote", "text"];

/// What to do with one paragraph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StyleHint {
    /// The paragraph's position in the page, from 0.
    pub para: usize,
    /// `title`, `heading`, `quote` or `text`.
    pub block: String,
    /// Phrases to put in italics, each exactly as written in the paragraph.
    pub italic: Vec<String>,
}

const BRIEF: &str = "\
You propose light styling for a page of someone's private notes. The page is \
given as numbered paragraphs. For each paragraph that needs it, give a role and \
a few phrases to put in italics.

Roles:
title: only the very first paragraph, and only when it is a short line that \
names the whole page.
heading: a short line that introduces what follows it.
quote: words the writer is quoting from someone or something else.
text: anything else.

Phrases: up to three per paragraph, copied exactly from the paragraph (the same \
letters, the same case, the same punctuation), each a few words long, the words \
that carry the claim. Emphasise sparingly; most paragraphs need none. Never \
rewrite, add or remove a word.

Leave out every paragraph that should stay plain text with nothing in italics. \
Reply with one line per paragraph that changes, and nothing else, in the form:
N | role | phrase ; phrase
where N is the paragraph's number as given, and the third part is empty when \
there are no phrases.";

pub fn system() -> String {
    BRIEF.to_string()
}

/// The paragraphs the model is shown, each as `[N] text` on one line. Blank
/// paragraphs keep their number and are not listed.
pub fn request(paragraphs: &[String]) -> String {
    let mut out = String::from("THE PAGE:\n");
    for (n, p) in paragraphs.iter().take(MAX_PARAGRAPHS).enumerate() {
        let one_line = text::collapse(p);
        if !one_line.is_empty() {
            out.push_str(&format!("[{n}] {}\n", text::clip(&one_line, PARAGRAPH_CHARS)));
        }
    }
    out.push_str("\nNow give the lines.");
    out
}

/// Whether there is anything to ask about.
pub fn has_text(paragraphs: &[String]) -> bool {
    paragraphs.iter().take(MAX_PARAGRAPHS).any(|p| !p.trim().is_empty())
}

/// The paragraph number in the first part of a line: `3`, `[3]`, `P3`, `3.` or
/// `#3`. Whatever surrounds it is ignored; the role and phrases are what are
/// checked.
pub(super) fn paragraph_number(field: &str) -> Option<usize> {
    let from = field.find(|c: char| c.is_ascii_digit())?;
    field[from..].chars().take_while(char::is_ascii_digit).collect::<String>().parse().ok()
}

fn role(field: &str) -> Option<&'static str> {
    let word = text::unquote(field).trim_end_matches(['.', ':', ',']).to_lowercase();
    ROLES.into_iter().find(|r| *r == word)
}

/// Words a model writes for "none".
fn is_nothing(phrase: &str) -> bool {
    matches!(phrase.to_lowercase().as_str(), "none" | "n/a" | "no phrases" | "-" | "\u{2014}")
}

/// Check a model's lines against the page it was shown.
///
/// A line is kept only if its paragraph exists and is not blank, its role is one
/// of the four, and at least one of: the role is not `text`, or a phrase
/// survives. A phrase survives only if it is in the paragraph exactly as
/// written, is shorter than the paragraph, and is not a repeat; three are kept
/// at most. A paragraph named twice keeps its first line. Hints come back in
/// page order.
pub fn parse(raw: &str, paragraphs: &[String]) -> Vec<StyleHint> {
    let mut out: Vec<StyleHint> = Vec::new();
    for line in raw.lines() {
        let line = text::strip_bullet(line);
        let mut parts = line.splitn(3, '|');
        let (Some(n), Some(block)) = (parts.next(), parts.next()) else { continue };
        let Some(para) = paragraph_number(n).filter(|&n| n < MAX_PARAGRAPHS) else { continue };
        let Some(paragraph) = paragraphs.get(para).filter(|p| !p.trim().is_empty()) else {
            continue;
        };
        let Some(block) = role(block) else { continue };
        if out.iter().any(|h| h.para == para) {
            continue;
        }

        let mut italic: Vec<String> = Vec::new();
        for phrase in parts.next().unwrap_or("").split(';') {
            if italic.len() == MAX_PHRASES {
                break;
            }
            if is_nothing(text::unquote(phrase)) {
                continue;
            }
            let found = |c: &str| c.len() < paragraph.len() && paragraph.contains(c);
            if let Some(kept) = text::verbatim(phrase, found) {
                if !italic.iter().any(|p| p == kept) {
                    italic.push(kept.to_string());
                }
            }
        }
        if block == "text" && italic.is_empty() {
            continue;
        }
        out.push(StyleHint { para, block: block.to_string(), italic });
    }
    out.sort_by_key(|h| h.para);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page() -> Vec<String> {
        [
            "Kings and bread",
            "A king is only as old as the last story told about him.",
            "",
            "\"The price of bread is a prayer.\"",
            "The tailor was evil because he was patient.",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect()
    }

    fn hint(para: usize, block: &str, italic: &[&str]) -> StyleHint {
        StyleHint {
            para,
            block: block.into(),
            italic: italic.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn the_request_numbers_paragraphs_and_skips_blank_ones() {
        let r = request(&page());
        assert!(r.contains("[0] Kings and bread\n"));
        assert!(r.contains("[3] \"The price of bread is a prayer.\"\n"));
        assert!(!r.contains("[2]"), "blank paragraphs are not listed");
    }

    #[test]
    fn a_long_paragraph_is_cut_for_the_model_and_a_long_page_is_cut_to_eighty() {
        let mut paras: Vec<String> = (0..120).map(|i| format!("Paragraph {i}")).collect();
        paras[1] = "word ".repeat(400);
        let r = request(&paras);
        assert!(r.contains("[79] Paragraph 79"));
        assert!(!r.contains("[80]"));
        let line = r.lines().find(|l| l.starts_with("[1] ")).unwrap();
        assert!(line.chars().count() < 640, "{}", line.chars().count());
        assert!(line.ends_with('\u{2026}'));
    }

    #[test]
    fn has_text_looks_only_at_the_paragraphs_that_would_be_sent() {
        assert!(!has_text(&[]));
        assert!(!has_text(&["  ".to_string(), String::new()]));
        assert!(has_text(&page()));
        let mut late = vec![String::new(); 90];
        late[85] = "too late".into();
        assert!(!has_text(&late));
    }

    #[test]
    fn a_clean_reply_gives_roles_and_phrases() {
        let hints = parse(
            "0 | title |\n\
             1 | text | only as old as the last story\n\
             3 | quote | price of bread ; a prayer\n\
             4 | text | evil because he was patient",
            &page(),
        );
        assert_eq!(
            hints,
            vec![
                hint(0, "title", &[]),
                hint(1, "text", &["only as old as the last story"]),
                hint(3, "quote", &["price of bread", "a prayer"]),
                hint(4, "text", &["evil because he was patient"]),
            ]
        );
    }

    #[test]
    fn a_phrase_that_is_not_in_the_paragraph_word_for_word_is_dropped() {
        let hints = parse(
            "1 | text | Only As Old ; as old as the last story told ; the first story\n\
             4 | text | the tailor was evil",
            &page(),
        );
        assert_eq!(hints, vec![hint(1, "text", &["as old as the last story told"])]);
    }

    #[test]
    fn a_phrase_must_be_shorter_than_the_paragraph() {
        let whole = "Kings and bread";
        let hints = parse(&format!("0 | heading | {whole}"), &page());
        assert_eq!(hints, vec![hint(0, "heading", &[])], "the heading stands, the phrase does not");
    }

    #[test]
    fn plain_text_with_nothing_to_emphasise_changes_nothing_and_is_dropped() {
        assert!(parse("1 | text |\n4 | text | not in it\n3 | text | none", &page()).is_empty());
    }

    #[test]
    fn at_most_three_phrases_a_paragraph() {
        let paras = vec!["alpha beta gamma delta epsilon zeta".to_string()];
        let hints = parse("0 | text | alpha ; beta ; gamma ; delta ; epsilon", &paras);
        assert_eq!(hints, vec![hint(0, "text", &["alpha", "beta", "gamma"])]);
    }

    #[test]
    fn out_of_range_blank_unknown_role_and_repeated_paragraphs_are_dropped() {
        let hints = parse(
            "9 | heading | x\n\
             2 | heading |\n\
             1 | bold | story\n\
             1 | text | story told\n\
             1 | quote | last story\n\
             nonsense\n\
             | heading |\n\
             x | heading |",
            &page(),
        );
        assert_eq!(hints, vec![hint(1, "text", &["story told"])]);
    }

    #[test]
    fn numbering_bullets_and_brackets_are_tolerated() {
        let hints = parse(
            "Here you go:\n\
             - [0] | Heading | \n\
             * P4 | TEXT | \"evil\" ; `patient`\n\
             #3 | quote.|",
            &page(),
        );
        assert_eq!(
            hints,
            vec![
                hint(0, "heading", &[]),
                hint(3, "quote", &[]),
                hint(4, "text", &["evil", "patient"])
            ]
        );
    }

    #[test]
    fn no_phrase_is_a_dash_or_the_word_none() {
        let paras = vec!["there is none - none at all".to_string()];
        assert!(parse("0 | text | none", &paras).is_empty());
        assert!(parse("0 | text | -", &paras).is_empty());
        assert!(parse("0 | text | n/a", &paras).is_empty());
    }

    #[test]
    fn a_phrase_is_checked_against_the_whole_paragraph_not_the_part_shown() {
        let mut long = "start ".repeat(200);
        long.push_str("the hidden claim at the end");
        let hints = parse("0 | text | the hidden claim", &[long]);
        assert_eq!(hints, vec![hint(0, "text", &["the hidden claim"])]);
    }

    #[test]
    fn a_paragraph_past_eighty_is_never_styled() {
        let paras: Vec<String> = (0..100).map(|i| format!("paragraph number {i}")).collect();
        let hints = parse("85 | heading |\n3 | heading |", &paras);
        assert_eq!(hints, vec![hint(3, "heading", &[])]);
    }

    #[test]
    fn hints_come_back_in_page_order_and_garbage_never_panics() {
        let hints = parse("4 | heading |\n0 | title |", &page());
        assert_eq!(hints.iter().map(|h| h.para).collect::<Vec<_>>(), vec![0, 4]);
        for raw in [
            "|",
            "||",
            "|||",
            "0 |",
            "0 | | ",
            "\u{0}",
            "99999999999999999999 | text | x",
            "-1 | text | y",
        ] {
            let _ = parse(raw, &page());
        }
    }
}
