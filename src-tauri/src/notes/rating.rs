//! Rating how good a note is, so the writer can find their strongest pages.
//!
//! Rated against four plain questions, in batches. The score is the model's
//! opinion and is shown as one, never used to change a note. A note the model
//! does not answer for is simply left unrated, which is not the same as rated
//! badly.

use super::text;

/// Notes sent in one request. More and a small model starts mixing them up.
pub const BATCH: usize = 6;

/// Most notes `rate_notes` will rate in one call.
pub const PER_CALL: usize = 40;

/// A note shorter than this is not rated unless it is asked for by name: there
/// is not enough in it to judge.
pub const MIN_WORDS: usize = 20;

/// How much of one note the model is shown.
const NOTE_CHARS: usize = 2_000;

const WHY_CHARS: usize = 240;

/// A note to rate, as the model sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rateable {
    pub id: i64,
    pub title: String,
    /// Plain text.
    pub text: String,
}

/// The model's rating of one note.
#[derive(Debug, Clone, PartialEq)]
pub struct Rating {
    pub id: i64,
    /// 0..1.
    pub score: f64,
    pub why: String,
}

const BRIEF: &str = "\
You rate pieces of private writing so that their author can find their \
strongest work. You are not here to be kind: a vague or obvious note should \
score low, an ordinary one in the middle, and only a note that earns it high.

Score each note from 0 to 10 on four questions:
- Is there a clear claim?
- Is it specific rather than generic?
- Does it say something that is not already obvious?
- Does it build toward a larger idea, rather than restate one?
Roughly: 0-2 nothing there yet, 3-4 vague or obvious, 5-6 something in it, \
7-8 strong, 9-10 unusually sharp. Use the whole range.

Give one short sentence of reason for each (under twenty words) naming what is \
strong or missing in that note in particular. No flattery.

Reply with one line per note and nothing else, in the form:
id | score | reason
where id is the number given before the note and score is a whole number.";

pub fn system() -> String {
    format!("{BRIEF}{}", crate::settings::language_instruction())
}

/// The user turn: each note in a fenced block under its id.
pub fn request(batch: &[Rateable]) -> String {
    let mut out = String::new();
    for n in batch {
        let title = if n.title.trim().is_empty() { "untitled" } else { n.title.trim() };
        out.push_str(&format!(
            "NOTE {} ({title}):\n\"\"\"\n{}\n\"\"\"\n\n",
            n.id,
            text::clip(n.text.trim(), NOTE_CHARS)
        ));
    }
    out.push_str("Now give one `id | score | reason` line for each note.");
    out
}

/// The first number in `s`, as the model wrote it: `7`, `7.5`, `7/10`,
/// `score: 8` and `8 out of 10` all give the first figure.
fn first_number(s: &str) -> Option<f64> {
    let start = s.find(|c: char| c.is_ascii_digit())?;
    let rest = &s[start..];
    let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(rest.len());
    rest[..end].trim_end_matches('.').parse().ok()
}

/// Read the model's lines. Only ids that were asked about are kept, the first
/// line for an id wins, and a score is clamped to 0..10 before it becomes 0..1.
/// A line with no readable score is skipped, and so leaves its note unrated.
pub fn parse(raw: &str, asked: &[i64]) -> Vec<Rating> {
    let mut out: Vec<Rating> = Vec::new();
    for line in raw.lines() {
        let line = text::strip_bullet(line);
        let mut parts = line.splitn(3, '|');
        let (Some(id), Some(score)) = (parts.next(), parts.next()) else { continue };
        let Some(id) = first_number(id).filter(|n| n.fract() == 0.0).map(|n| n as i64) else {
            continue;
        };
        if !asked.contains(&id) || out.iter().any(|r| r.id == id) {
            continue;
        }
        let Some(score) = first_number(score).filter(|s| s.is_finite()) else { continue };
        let why = text::collapse(text::unquote(parts.next().unwrap_or("")));
        out.push(Rating {
            id,
            score: score.clamp(0.0, 10.0) / 10.0,
            why: text::clip(&why, WHY_CHARS),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(id: i64, score: f64, why: &str) -> Rating {
        Rating { id, score, why: why.into() }
    }

    #[test]
    fn the_request_labels_each_note_with_its_id() {
        let q = request(&[
            Rateable { id: 14, title: "Kings".into(), text: "A king is a story.".into() },
            Rateable { id: 9, title: " ".into(), text: "Bread.".into() },
        ]);
        assert!(q.contains("NOTE 14 (Kings):\n\"\"\"\nA king is a story.\n\"\"\""));
        assert!(q.contains("NOTE 9 (untitled):"));
    }

    #[test]
    fn a_long_note_is_cut_for_the_model() {
        let q = request(&[Rateable { id: 1, title: String::new(), text: "word ".repeat(2_000) }]);
        assert!(q.chars().count() < NOTE_CHARS + 200);
    }

    #[test]
    fn the_prompt_says_not_to_be_kind_and_names_the_four_questions() {
        let s = system();
        for needle in ["not here to be kind", "clear claim", "specific", "obvious", "larger idea"] {
            assert!(s.contains(needle), "{needle}");
        }
    }

    #[test]
    fn clean_lines_become_ratings_out_of_one() {
        let got = parse("12 | 8 | Names a specific claim.\n7 | 3 | Generic.", &[7, 12]);
        assert_eq!(got, vec![r(12, 0.8, "Names a specific claim."), r(7, 0.3, "Generic.")]);
    }

    #[test]
    fn scores_are_clamped_and_unreadable_ones_are_skipped() {
        let got =
            parse("1 | 14 | Too keen.\n3 | n/a | No score.\n4 | 7.5 | Half points.", &[1, 3, 4]);
        assert_eq!(got, vec![r(1, 1.0, "Too keen."), r(4, 0.75, "Half points.")]);
    }

    #[test]
    fn a_dash_is_not_a_minus_sign() {
        // Skipped for want of a digit, not read as negative.
        assert!(parse("1 | - | nothing", &[1]).is_empty());
    }

    #[test]
    fn ids_that_were_not_asked_and_repeats_are_dropped() {
        let got = parse("99 | 9 | Not asked.\n5 | 6 | First.\n5 | 2 | Second.", &[5]);
        assert_eq!(got, vec![r(5, 0.6, "First.")]);
    }

    #[test]
    fn a_note_the_model_skipped_is_left_out() {
        let got = parse("5 | 6 | Fine.", &[5, 6]);
        assert_eq!(got.len(), 1);
        assert!(got.iter().all(|x| x.id == 5));
    }

    #[test]
    fn labels_bullets_brackets_and_fractions_are_tolerated() {
        let got = parse(
            "Ratings:\n\
             - [5] | 7/10 | \"Clear, if familiar.\"\n\
             * Note 6 | score: 8 out of 10 | Sharp.\n\
             #7 | 4. | Vague.",
            &[5, 6, 7],
        );
        assert_eq!(
            got,
            vec![r(5, 0.7, "Clear, if familiar."), r(6, 0.8, "Sharp."), r(7, 0.4, "Vague.")]
        );
    }

    #[test]
    fn a_missing_reason_still_rates_and_a_long_one_is_cut() {
        let got = parse(&format!("1 | 5 |\n2 | 5 | {}", "reason ".repeat(100)), &[1, 2]);
        assert_eq!(got[0].why, "");
        assert!(got[1].why.chars().count() <= WHY_CHARS + 1);
        assert!(got[1].why.ends_with('\u{2026}'));
    }

    #[test]
    fn a_reason_with_bars_in_it_is_kept_whole() {
        let got = parse("3 | 6 | Strong | but short.", &[3]);
        assert_eq!(got, vec![r(3, 0.6, "Strong | but short.")]);
    }

    #[test]
    fn garbage_never_panics() {
        for raw in [
            "|",
            "||",
            "|||",
            "1 |",
            "1.5 | 5 | x",
            "\u{0}",
            "99999999999999999999 | 5 | x",
            "5 | 1e999 | x",
        ] {
            let _ = parse(raw, &[1, 5]);
        }
        assert!(parse("1.5 | 5 | fractional id", &[1, 5]).is_empty());
    }
}
