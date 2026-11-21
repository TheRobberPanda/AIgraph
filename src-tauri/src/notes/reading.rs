//! Reading a few notes together: what they seem to be about, where they seem to
//! be heading, and what the writer might be asked to finish the idea.
//!
//! The fragments a person keeps are usually pointers to one larger thing they
//! have not said outright. Nothing here is stored and nothing is written into a
//! note: the reading is shown for the person to take or leave.

use serde::Serialize;

use super::text;

/// Most notes that can be read at once. Past this the model is skimming.
pub const MAX_NOTES: usize = 12;

/// All the text sent, between the notes. A page of prose is a few thousand
/// characters; this is room for a dozen fragments and a couple of long pages.
const TOTAL_CHARS: usize = 14_000;

const MAX_QUESTIONS: usize = 5;
const THESIS_CHARS: usize = 700;
const CONCLUSION_CHARS: usize = 500;
const QUESTION_CHARS: usize = 300;

/// What the notes seem to point at.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Probe {
    /// The underlying topic or truth, tentatively put.
    pub thesis: String,
    /// Where the notes seem to be heading. May say it cannot tell yet.
    pub conclusion: String,
    /// What would help the writer finish the idea.
    pub questions: Vec<String>,
}

/// One note as the model sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fragment {
    pub title: String,
    pub text: String,
}

/// Refuse a selection that is empty or too large, before anything is read.
pub fn check_count(n: usize) -> Result<(), String> {
    match n {
        0 => Err("Pick at least one note to read.".into()),
        n if n > MAX_NOTES => Err(format!("Pick at most {MAX_NOTES} notes to read together.")),
        _ => Ok(()),
    }
}

/// The notes worth sending, given as (title, plain text): blank ones are left
/// out, and what is left is cut to fit [`TOTAL_CHARS`], the longest first.
pub fn fragments(
    notes: impl IntoIterator<Item = (String, String)>,
) -> Result<Vec<Fragment>, String> {
    let mut out: Vec<Fragment> = notes
        .into_iter()
        .map(|(title, body)| Fragment {
            title: title.trim().to_string(),
            text: body.trim().to_string(),
        })
        .filter(|f| !f.text.is_empty())
        .collect();
    if out.is_empty() {
        return Err("None of those notes has anything written in it yet.".into());
    }
    let lens: Vec<usize> = out.iter().map(|f| f.text.chars().count()).collect();
    for (f, keep) in out.iter_mut().zip(text::fit(&lens, TOTAL_CHARS)) {
        f.text = text::clip(&f.text, keep);
    }
    Ok(out)
}

const BRIEF: &str = "\
You are reading a few loose fragments from someone's private notebook. They \
wrote them at different times, and they are probably pointers to one larger \
thing they have not yet said outright.

Say what that larger thing seems to be, where the fragments seem to be heading, \
and what you would ask the writer to help them finish the idea. Do not flatter \
the writer or the notes, and do not go through the fragments one by one. Be \
tentative where they do not settle it (\"seems\", \"may be\"); if they do not \
point anywhere yet, say so instead of inventing a topic.

Reply in exactly this form and nothing else, keeping the labels THESIS:, \
CONCLUSION: and Q: in English whatever language you write in:
THESIS: one to three sentences on the underlying topic or truth the fragments \
seem to point at.
CONCLUSION: one or two sentences on the conclusion they seem to be heading \
toward; you may say you cannot tell yet.
Q: a question
Q: a question
(three to five Q lines). Each question is one sentence, concrete, and about \
the things the notes themselves name. A question anyone could ask of any \
notes (\"what do you mean?\", \"why does this matter?\") is not one.";

pub fn system() -> String {
    format!("{BRIEF}{}", crate::settings::language_instruction())
}

/// The user turn: every note in its own fenced block, numbered, with its title.
pub fn request(fragments: &[Fragment]) -> String {
    let mut out = String::new();
    for (i, f) in fragments.iter().enumerate() {
        let title = if f.title.is_empty() { "untitled" } else { f.title.as_str() };
        out.push_str(&format!("NOTE {} ({title}):\n\"\"\"\n{}\n\"\"\"\n\n", i + 1, f.text));
    }
    out.push_str("Now give the THESIS, CONCLUSION and Q lines.");
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Thesis,
    Conclusion,
    Questions,
}

/// The label a line opens with, and what follows it. `Q`, `Q2` and `Question 3`
/// all mean a question; `Questions:` alone opens a list of them.
fn label(line: &str) -> Option<(Field, &str)> {
    let (head, rest) = line.split_once(':')?;
    let head = head.trim().to_ascii_lowercase();
    let field = match head.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ') {
        "thesis" => Field::Thesis,
        "conclusion" => Field::Conclusion,
        "q" | "question" | "questions" => Field::Questions,
        _ => return None,
    };
    Some((field, rest.trim()))
}

fn join(into: &mut String, more: &str) {
    if !into.is_empty() {
        into.push(' ');
    }
    into.push_str(more);
}

/// Read the model's labelled reply.
///
/// Bullets, numbering, bold labels, wrapped lines and a closing "hope this
/// helps" are all tolerated; none of them is kept. An empty thesis is an error
/// because nothing else here means anything without it.
pub fn parse(raw: &str) -> Result<Probe, String> {
    let mut thesis = String::new();
    let mut conclusion = String::new();
    let mut questions: Vec<String> = Vec::new();
    let mut current: Option<Field> = None;

    for line in raw.lines() {
        let line = text::strip_marker(line).replace("**", "").replace("__", "");
        let line = line.trim();
        if line.is_empty() {
            // A blank line ends a wrapped sentence, so a sign-off below it is
            // not read as more of the thesis. A list of questions carries on.
            if current != Some(Field::Questions) {
                current = None;
            }
            continue;
        }
        let (field, value) = match label(line) {
            Some((field, value)) => (Some(field), text::strip_marker(value)),
            None => (current, line),
        };
        match field {
            Some(Field::Thesis) => join(&mut thesis, value),
            Some(Field::Conclusion) => join(&mut conclusion, value),
            // Only a line that is a question counts in a list that was not
            // labelled line by line: the rest is the model talking to us.
            Some(Field::Questions) => {
                let labelled = label(line).is_some();
                let q = text::collapse(text::unquote(value));
                if (labelled || q.ends_with('?')) && text::has_word(&q) {
                    let q = text::clip(&q, QUESTION_CHARS);
                    if !questions.iter().any(|x| x.eq_ignore_ascii_case(&q)) {
                        questions.push(q);
                    }
                }
            }
            None => {}
        }
        current = field;
    }

    let thesis = text::clip(&text::collapse(&thesis), THESIS_CHARS);
    if !text::has_word(&thesis) {
        return Err("The model came back with nothing. Try again.".into());
    }
    questions.truncate(MAX_QUESTIONS);
    Ok(Probe {
        thesis,
        conclusion: text::clip(&text::collapse(&conclusion), CONCLUSION_CHARS),
        questions,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_must_be_between_one_and_twelve_notes() {
        assert!(check_count(0).is_err());
        assert!(check_count(1).is_ok());
        assert!(check_count(MAX_NOTES).is_ok());
        assert!(check_count(MAX_NOTES + 1).unwrap_err().contains("12"));
    }

    #[test]
    fn blank_notes_are_skipped_and_all_blank_is_an_error() {
        let kept = fragments(vec![
            ("Kings".to_string(), "  A king is a story.  ".to_string()),
            ("Empty".to_string(), "   \n ".to_string()),
            ("".to_string(), "Bread.".to_string()),
        ])
        .unwrap();
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0], Fragment { title: "Kings".into(), text: "A king is a story.".into() });
        assert!(fragments(vec![("T".to_string(), " ".to_string())]).is_err());
        assert!(fragments(Vec::new()).is_err());
    }

    #[test]
    fn too_much_text_is_cut_from_the_longest_note_first() {
        let long = "word ".repeat(20_000);
        let kept = fragments(vec![
            ("Short".to_string(), "A short thought about kings.".to_string()),
            ("Long".to_string(), long),
        ])
        .unwrap();
        assert_eq!(kept[0].text, "A short thought about kings.");
        let total: usize = kept.iter().map(|f| f.text.chars().count()).sum();
        assert!(total <= TOTAL_CHARS + 2, "{total}");
        assert!(kept[1].text.ends_with('\u{2026}'));
    }

    #[test]
    fn the_request_numbers_the_notes_and_names_the_untitled() {
        let r = request(&[
            Fragment { title: "Kings".into(), text: "one".into() },
            Fragment { title: String::new(), text: "two".into() },
        ]);
        assert!(r.contains("NOTE 1 (Kings):"));
        assert!(r.contains("NOTE 2 (untitled):"));
        assert!(r.contains("\"\"\"\ntwo\n\"\"\""));
    }

    #[test]
    fn the_system_prompt_asks_for_no_flattery_and_the_three_labels() {
        let s = system();
        for needle in ["THESIS:", "CONCLUSION:", "Q:", "flatter"] {
            assert!(s.contains(needle), "{needle}");
        }
    }

    #[test]
    fn a_clean_reply_is_read() {
        let p = parse(
            "THESIS: The notes seem to circle how a crown outlives the person who wears it.\n\
             CONCLUSION: They may be heading toward the idea that authority is borrowed.\n\
             Q: Who lends the king his authority?\n\
             Q: Why does the tailor matter to the price of bread?\n\
             Q: What would make the tailor evil rather than merely poor?",
        )
        .unwrap();
        assert!(p.thesis.starts_with("The notes seem to circle"));
        assert!(p.conclusion.contains("authority is borrowed"));
        assert_eq!(p.questions.len(), 3);
        assert_eq!(p.questions[0], "Who lends the king his authority?");
    }

    #[test]
    fn bullets_bold_labels_and_numbering_are_tolerated() {
        let p = parse(
            "Here is my reading:\n\n\
             - **THESIS:** Power seems to be a debt.\n\
             - **Conclusion:** Unclear yet.\n\n\
             **Questions:**\n\
             1. Who owes whom?\n\
             2) What does the bread stand for?\n\
             - Is the tailor in the debt too?\n\n\
             Hope this helps!",
        )
        .unwrap();
        assert_eq!(p.thesis, "Power seems to be a debt.");
        assert_eq!(p.conclusion, "Unclear yet.");
        assert_eq!(
            p.questions,
            vec![
                "Who owes whom?",
                "What does the bread stand for?",
                "Is the tailor in the debt too?"
            ]
        );
    }

    #[test]
    fn numbered_question_labels_and_wrapped_lines_are_joined() {
        let p = parse(
            "THESIS: Prices seem to be\nthe way a society says what it fears.\n\
             Q1: Which fear?\nQ2: Whose?\nQuestion 3: Since when?",
        )
        .unwrap();
        assert_eq!(p.thesis, "Prices seem to be the way a society says what it fears.");
        assert_eq!(p.questions, vec!["Which fear?", "Whose?", "Since when?"]);
    }

    #[test]
    fn a_sign_off_after_the_thesis_is_not_part_of_it() {
        let p = parse("THESIS: One thing.\n\nLet me know if you want more.").unwrap();
        assert_eq!(p.thesis, "One thing.");
        assert!(p.questions.is_empty());
        assert_eq!(p.conclusion, "");
    }

    #[test]
    fn only_five_distinct_questions_are_kept() {
        let mut raw = String::from("THESIS: x.\n");
        for i in 0..9 {
            raw.push_str(&format!(
                "Q: Question number {}?\nQ: question number {}?\n",
                i % 7,
                i % 7
            ));
        }
        let p = parse(&raw).unwrap();
        assert_eq!(p.questions.len(), MAX_QUESTIONS);
        let mut seen = std::collections::HashSet::new();
        assert!(p.questions.iter().all(|q| seen.insert(q.to_lowercase())));
    }

    #[test]
    fn an_empty_or_unlabelled_reply_is_an_error() {
        let nothing = "The model came back with nothing. Try again.";
        assert_eq!(parse("").unwrap_err(), nothing);
        assert_eq!(parse("THESIS:\nCONCLUSION: soon.").unwrap_err(), nothing);
        assert_eq!(parse("I think these notes are about kings.").unwrap_err(), nothing);
        assert_eq!(parse("THESIS: ---").unwrap_err(), nothing);
    }

    #[test]
    fn garbage_never_panics() {
        for raw in
            [":", "Q:", "THESIS::::", "\u{0}\u{1}", "Q: \u{201c}\u{201d}", "1.", "- - -", "**:**"]
        {
            let _ = parse(raw);
        }
    }
}
