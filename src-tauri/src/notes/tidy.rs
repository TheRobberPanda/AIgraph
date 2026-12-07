//! The punctuation task's own work, apart from the model's.
//!
//! A small model going through a paragraph once leaves mistakes in it, often the
//! plainest ones: a lowercase "i", a sentence with no capital, "dont" with no
//! apostrophe, "the the". Those a rule fixes every time, so [`mechanical`] fixes
//! them before the model is asked and again on what it gives back, and the model
//! is left the part that needs reading: spelling, grammar, where a run-on ends.
//!
//! [`fair_corrections`] is the check that a proofread is only a proofread. A
//! correction changes words (a spelling, a verb form, "there" for "their"), so the
//! words cannot be required to stay as they were; instead the two texts are lined
//! up word against word, and the changes must be small and of a kind a proofread
//! makes: a word spelt nearly the same, a swap inside a family of words people
//! confuse, a small word (an article, an auxiliary, a preposition) added, dropped
//! or doubled. A word of the writer's own swapped for another one is a rewrite,
//! and so is a paragraph where more than about two words in five changed.

use super::text;

/// A word that, followed by a full stop, does not end a sentence.
const ABBREVIATIONS: [&str; 18] = [
    "e.g", "i.e", "etc", "vs", "cf", "approx", "mr", "mrs", "ms", "dr", "prof", "st", "sr", "jr",
    "fig", "inc", "ltd", "co",
];

/// Words that are only ever these with the apostrophe left out. "its", "well",
/// "were", "ill" and "lets" are words as they stand and are not here.
const CONTRACTIONS: [(&str, &str); 45] = [
    ("dont", "don't"),
    ("cant", "can't"),
    ("wont", "won't"),
    ("isnt", "isn't"),
    ("arent", "aren't"),
    ("wasnt", "wasn't"),
    ("werent", "weren't"),
    ("doesnt", "doesn't"),
    ("didnt", "didn't"),
    ("hasnt", "hasn't"),
    ("havent", "haven't"),
    ("hadnt", "hadn't"),
    ("couldnt", "couldn't"),
    ("wouldnt", "wouldn't"),
    ("shouldnt", "shouldn't"),
    ("mustnt", "mustn't"),
    ("im", "I'm"),
    ("ive", "I've"),
    ("youre", "you're"),
    ("youve", "you've"),
    ("youll", "you'll"),
    ("theyre", "they're"),
    ("theyve", "they've"),
    ("theyll", "they'll"),
    ("weve", "we've"),
    ("thats", "that's"),
    ("whats", "what's"),
    ("hes", "he's"),
    ("shes", "she's"),
    ("theres", "there's"),
    ("heres", "here's"),
    ("wheres", "where's"),
    ("wouldve", "would've"),
    ("couldve", "could've"),
    ("shouldve", "should've"),
    ("itll", "it'll"),
    // Misspelt ways of writing one.
    ("dident", "didn't"),
    ("doesent", "doesn't"),
    ("dosent", "doesn't"),
    ("dosnt", "doesn't"),
    ("wasent", "wasn't"),
    ("isent", "isn't"),
    ("hasent", "hasn't"),
    ("couldent", "couldn't"),
    ("wouldent", "wouldn't"),
];

/// A contraction, and the words it stands for, so that "didn't", "did not" and
/// "didnt" are one thing when two texts are lined up.
const EXPANSIONS: [(&str, &str); 39] = [
    ("dont", "do not"),
    ("cant", "can not"),
    ("cannot", "can not"),
    ("wont", "will not"),
    ("isnt", "is not"),
    ("arent", "are not"),
    ("wasnt", "was not"),
    ("werent", "were not"),
    ("doesnt", "does not"),
    ("didnt", "did not"),
    ("hasnt", "has not"),
    ("havent", "have not"),
    ("hadnt", "had not"),
    ("couldnt", "could not"),
    ("wouldnt", "would not"),
    ("shouldnt", "should not"),
    ("mustnt", "must not"),
    ("im", "i am"),
    ("ive", "i have"),
    ("ill", "i will"),
    ("youre", "you are"),
    ("youve", "you have"),
    ("youll", "you will"),
    ("theyre", "they are"),
    ("theyve", "they have"),
    ("theyll", "they will"),
    ("weve", "we have"),
    ("thats", "that is"),
    ("whats", "what is"),
    ("hes", "he is"),
    ("shes", "she is"),
    ("theres", "there is"),
    ("heres", "here is"),
    ("wheres", "where is"),
    ("wouldve", "would have"),
    ("couldve", "could have"),
    ("shouldve", "should have"),
    ("itll", "it will"),
    ("its", "it is"),
];

/// Words that are never meant twice in a row ("the the"). "that that" and
/// "had had" are not here: they can be right.
const NEVER_TWICE: [&str; 24] = [
    "the", "a", "an", "of", "to", "in", "on", "at", "for", "and", "or", "but", "are", "was",
    "were", "with", "from", "by", "this", "my", "your", "we", "they", "she",
];

/// The mistakes a rule can fix: spacing around punctuation, "i" for "I", the
/// apostrophe left out of a contraction, a word said twice, a sentence that does
/// not begin with a capital, and a last sentence with no full stop when the
/// paragraph has full stops before it. Links, paths, file names and anything with
/// a digit in it are left as they were written.
pub fn mechanical(paragraph: &str) -> String {
    let spaced = spacing(&text::collapse(paragraph));
    let mut out: Vec<String> = Vec::new();
    // `opens`: the next word begins a sentence. `ended_inside`: a sentence has
    // ended with a word still to come. `last_open`: the last word has no mark after it.
    let (mut opens, mut ended_inside, mut last_open) = (true, false, false);
    let mut before = String::new();
    for token in spaced.split(' ').filter(|t| !t.is_empty()) {
        let (lead, core, trail) = split_token(token);
        let word_before = !out.is_empty();
        if core.is_empty() || kept_as_written(token, core) {
            out.push(token.to_string());
            last_open = false;
            before.clear();
            if !core.is_empty() {
                // A link or a file name is a word, and not the end of a sentence.
                ended_inside |= opens && word_before;
                opens = false;
            }
            continue;
        }
        ended_inside |= opens && word_before;
        let lower = core.to_lowercase();
        // Said twice: the second is dropped, and its punctuation is the first's.
        if before == lower && NEVER_TWICE.contains(&lower.as_str()) {
            if let Some(last) = out.last_mut() {
                let had = last.trim_end_matches(|c: char| !c.is_alphanumeric()).len();
                last.truncate(had);
                last.push_str(trail);
            }
            opens = ends_sentence(core, trail);
            last_open = trail.is_empty();
            continue;
        }
        let mut word = repaired(core, &lower);
        if opens && !has_inner_capital(&word) {
            word = capitalised(&word);
        }
        out.push(format!("{lead}{word}{trail}"));
        opens = ends_sentence(core, trail);
        last_open = trail.is_empty();
        before = if trail.is_empty() { lower } else { String::new() };
    }
    let mut done = out.join(" ");
    if ended_inside && last_open {
        done.push('.');
    }
    done
}

/// A word with its own mistake mended: "i" and its contractions, and a
/// contraction written without its apostrophe. The case of its first letter is kept.
fn repaired(core: &str, lower: &str) -> String {
    let straight = lower.replace('\u{2019}', "'");
    if straight == "i" {
        return "I".into();
    }
    if let Some(rest) = straight.strip_prefix("i'") {
        if matches!(rest, "m" | "ll" | "ve" | "d") {
            return format!("I'{rest}");
        }
    }
    let shouting = core.chars().count() > 1 && core.chars().all(char::is_uppercase);
    if !shouting {
        if let Some((_, with)) = CONTRACTIONS.iter().find(|(bare, _)| *bare == straight) {
            return if core.chars().next().is_some_and(char::is_uppercase) {
                capitalised(with)
            } else {
                (*with).to_string()
            };
        }
    }
    core.to_string()
}

fn capitalised(word: &str) -> String {
    let mut chars = word.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A capital inside a word after its first letter: "iPhone", "eBay", "macOS".
/// Such a word is spelt that way on purpose, so it is not capitalised.
fn has_inner_capital(word: &str) -> bool {
    word.chars().skip(1).any(char::is_uppercase)
}

/// The leading marks, the word, and the trailing marks of a whitespace-free piece.
fn split_token(token: &str) -> (&str, &str, &str) {
    let Some(start) = token.find(char::is_alphanumeric) else {
        return (token, "", "");
    };
    let end = token
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_alphanumeric())
        .map_or(start, |(i, c)| i + c.len_utf8());
    (&token[..start], &token[start..end], &token[end..])
}

/// Links, paths, addresses, file names, code and anything with a digit are not
/// prose, and a rule that corrects prose would break them.
fn kept_as_written(token: &str, core: &str) -> bool {
    token.contains(['/', '\\', '@', '_', '`', '#', '<', '>', '=', '~', '*'])
        || core.contains('.')
        || core.chars().any(|c| c.is_ascii_digit())
}

/// Does this word, with these marks after it, end a sentence? A question mark or
/// an exclamation mark does; a full stop does not after an abbreviation, an
/// initial, a number, or when it is an ellipsis.
fn ends_sentence(core: &str, trail: &str) -> bool {
    if trail.contains(['!', '?']) {
        return true;
    }
    if !trail.contains('.') || trail.contains("..") || trail.contains('\u{2026}') {
        return false;
    }
    let lower = core.to_lowercase();
    let initial = core.chars().count() == 1 && core.chars().all(char::is_uppercase);
    !(ABBREVIATIONS.contains(&lower.as_str()) || initial)
}

/// A paragraph's sentences, each with its own end mark, in order. A full stop after
/// an abbreviation, an initial or in an ellipsis does not end one, and neither does
/// a link, a file name or a number.
pub fn sentences(paragraph: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let collapsed = text::collapse(paragraph);
    for token in collapsed.split(' ').filter(|t| !t.is_empty()) {
        current.push(token);
        let (_, core, trail) = split_token(token);
        if !core.is_empty() && !kept_as_written(token, core) && ends_sentence(core, trail) {
            out.push(current.join(" "));
            current.clear();
        }
    }
    if !current.is_empty() {
        out.push(current.join(" "));
    }
    out
}

/// Spaces where there should be one and none where there should not: nothing
/// before a comma, a semicolon, a question or exclamation mark or a closing full
/// stop; one after a comma, semicolon, question or exclamation mark that runs into
/// the next word, and after a full stop that runs into a capital.
fn spacing(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len() + 8);
    let in_link = |out: &str| {
        out.rsplit(' ')
            .next()
            .is_some_and(|t| t.contains(['/', '\\', '@', '=']) || t.contains("www."))
    };
    for (i, &c) in chars.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| chars[j]);
        let next = chars.get(i + 1).copied();
        if c == ' ' {
            let mark = match next {
                Some(',' | ';' | '!' | '?') => true,
                Some('.') => matches!(chars.get(i + 2), None | Some(' ')),
                _ => false,
            };
            if mark
                && prev.is_some_and(|p| p.is_alphanumeric() || matches!(p, ')' | '"' | '\u{201d}'))
            {
                continue;
            }
        }
        out.push(c);
        let runs_in = next.is_some_and(char::is_alphabetic) && !in_link(&out);
        match c {
            ',' | ';' | '!' if runs_in && prev.is_some_and(char::is_alphanumeric) => out.push(' '),
            '?' if runs_in && next.is_some_and(char::is_uppercase) => out.push(' '),
            '.' if runs_in
                && prev.is_some_and(char::is_lowercase)
                && next.is_some_and(char::is_uppercase)
                && chars.get(i + 2).is_some_and(|n| n.is_lowercase())
                && !out.rsplit(' ').next().is_some_and(|t| t[..t.len() - 1].contains('.')) =>
            {
                out.push(' ')
            }
            _ => {}
        }
    }
    out
}

/// A paragraph's words, as a proofread compares them: lowercased, with
/// apostrophes and every other mark dropped, hyphens and slashes read as spaces and
/// a contraction as the words it stands for. Said twice in a row is said once.
fn tokens(s: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for raw in
        s.split(|c: char| c.is_whitespace() || matches!(c, '-' | '\u{2013}' | '\u{2014}' | '/'))
    {
        let word: String =
            raw.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
        match EXPANSIONS.iter().find(|(short, _)| *short == word) {
            Some((_, long)) => words.extend(long.split(' ').map(str::to_string)),
            None if !word.is_empty() => words.push(word),
            None => {}
        }
    }
    words.dedup();
    words
}

/// Words people confuse: swapping one for another in its family is a correction.
const FAMILIES: [&[&str]; 18] = [
    &["is", "are", "am", "was", "were", "be", "been", "being"],
    &["has", "have", "had", "having"],
    &["do", "does", "did", "done", "doing"],
    &["a", "an", "the"],
    &["their", "there", "theyre", "they", "them"],
    &["its", "it", "itll"],
    &["your", "youre", "you"],
    &["then", "than"],
    &["to", "too", "two"],
    &["who", "whom", "whose", "whos"],
    &["fewer", "less"],
    &["of", "have", "off", "ve"],
    &["me", "my", "i", "mine", "im"],
    &["he", "she", "him", "his", "her", "hes", "shes"],
    &["we", "us", "our", "were", "weve"],
    &["this", "these", "that", "those", "thats"],
    &["affect", "effect", "accept", "except", "lose", "loose"],
    &["where", "were", "wear", "whether", "weather"],
];

/// Small words that may be put in, left out or said again without the sense
/// changing. "not" and "no" are not here.
const SMALL: [&str; 38] = [
    "a", "an", "the", "of", "to", "in", "on", "at", "for", "with", "by", "from", "as", "and", "or",
    "but", "so", "that", "is", "are", "was", "were", "be", "been", "am", "has", "have", "had",
    "do", "does", "did", "will", "would", "can", "could", "should", "it", "there",
];

const NOT_A_PROOFREAD: u32 = 1_000;

/// What putting `a` in for `b` costs: nothing if they are the same, one if it is
/// a correction, and [`NOT_A_PROOFREAD`] if it is another word altogether.
fn swap(a: &str, b: &str) -> u32 {
    if a == b {
        return 0;
    }
    if FAMILIES.iter().any(|family| family.contains(&a) && family.contains(&b)) {
        return 1;
    }
    let (la, lb) = (a.chars().count(), b.chars().count());
    if la.abs_diff(lb) > 2 {
        return NOT_A_PROOFREAD;
    }
    let longest = la.max(lb);
    let apart = distance(a, b);
    if apart <= 1 || (longest >= 4 && apart <= 2) || transposed(a, b) {
        1
    } else {
        NOT_A_PROOFREAD
    }
}

fn edge(word: &str) -> u32 {
    if SMALL.contains(&word) {
        1
    } else {
        NOT_A_PROOFREAD
    }
}

fn transposed(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    a.len() == b.len()
        && (0..a.len().saturating_sub(1)).any(|i| {
            a[i] == b[i + 1] && a[i + 1] == b[i] && a[..i] == b[..i] && a[i + 2..] == b[i + 2..]
        })
}

/// Letters that have to be put in, taken out or replaced to turn `a` into `b`.
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = (up + 1).min(row[j] + 1).min(diagonal + usize::from(ca != cb));
            diagonal = up;
        }
    }
    row[b.len()]
}

/// The least that has to change to turn the words of `was` into those of `now`,
/// counting a correction as one and anything else as [`NOT_A_PROOFREAD`].
fn cheapest(was: &[String], now: &[String]) -> u32 {
    let mut row: Vec<u32> = std::iter::once(0)
        .chain(now.iter().scan(0u32, |sum, w| {
            *sum = sum.saturating_add(edge(w));
            Some(*sum)
        }))
        .collect();
    for a in was {
        let mut diagonal = row[0];
        row[0] = row[0].saturating_add(edge(a));
        for (j, b) in now.iter().enumerate() {
            let up = row[j + 1];
            row[j + 1] = up
                .saturating_add(edge(a))
                .min(row[j].saturating_add(edge(b)))
                .min(diagonal.saturating_add(swap(a, b)));
            diagonal = up;
        }
    }
    row[now.len()]
}

/// Is `now` a proofread of `was`: the same paragraph with its mistakes mended? An
/// error is the reason, in a sentence that can be shown.
pub fn fair_corrections(was: &str, now: &str) -> Result<(), String> {
    let (was, now) = (tokens(was), tokens(now));
    if now.is_empty() {
        return Err("The editor's rewrite had no words in it.".into());
    }
    let cost = cheapest(&was, &now);
    if cost >= NOT_A_PROOFREAD {
        return Err("The editor changed the words themselves, so it was left out.".into());
    }
    // Two words in five, and never fewer than four.
    if cost as usize > (was.len() * 2 / 5).max(4) {
        return Err(
            "The editor changed too many of the words for a proofread, so it was left out.".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed(s: &str) -> String {
        mechanical(s)
    }

    #[test]
    fn a_lowercase_i_and_a_sentence_without_a_capital_are_mended() {
        assert_eq!(
            fixed("i went home. then i slept! was it late? yes"),
            "I went home. Then I slept! Was it late? Yes."
        );
        assert_eq!(fixed("i'm sure i'll go and i've time"), "I'm sure I'll go and I've time");
    }

    #[test]
    fn a_contraction_gets_its_apostrophe_and_keeps_its_capital() {
        assert_eq!(
            fixed("we dont know and cant say. Wont it rain"),
            "We don't know and can't say. Won't it rain."
        );
        assert_eq!(fixed("im here and theyre not"), "I'm here and they're not");
        assert_eq!(
            fixed("i dident see it and she dosent care"),
            "I didn't see it and she doesn't care"
        );
        // Words that are words as they stand are left.
        assert_eq!(fixed("its well past ill say"), "Its well past ill say");
    }

    #[test]
    fn a_word_said_twice_is_said_once_but_a_possible_repeat_stays() {
        assert_eq!(fixed("we met to discuss the the budget"), "We met to discuss the budget");
        assert_eq!(fixed("she said that that was wrong"), "She said that that was wrong");
        assert_eq!(fixed("it was a a good day, and and then"), "It was a good day, and then");
    }

    #[test]
    fn spacing_around_punctuation_is_mended() {
        assert_eq!(fixed("well , yes ; maybe !"), "Well, yes; maybe!");
        assert_eq!(fixed("one,two and three.Then four"), "One, two and three. Then four.");
        assert_eq!(fixed("it costs 3,5 euro"), "It costs 3,5 euro");
    }

    #[test]
    fn abbreviations_initials_and_ellipses_do_not_end_a_sentence() {
        assert_eq!(
            fixed("see e.g. the page, etc. and Dr. smith said so"),
            "See e.g. the page, etc. and Dr. smith said so"
        );
        assert_eq!(fixed("it was J. smith who came"), "It was J. smith who came");
        assert_eq!(fixed("well... maybe so"), "Well... maybe so");
    }

    #[test]
    fn links_paths_file_names_and_numbers_are_left_alone() {
        let s = "see https://example.com/page?id=3 and notes.md and C:\\temp and v2 and 3 pm.";
        assert_eq!(
            fixed(s),
            "See https://example.com/page?id=3 and notes.md and C:\\temp and v2 and 3 pm."
        );
        assert_eq!(
            fixed("the iPhone and eBay. iPhone sales"),
            "The iPhone and eBay. iPhone sales."
        );
    }

    #[test]
    fn a_last_sentence_gets_its_full_stop_only_when_the_paragraph_has_full_stops() {
        assert_eq!(fixed("It was late. We went home"), "It was late. We went home.");
        assert_eq!(fixed("buy milk and eggs"), "Buy milk and eggs");
        assert_eq!(fixed("It was late. He said \"go home\""), "It was late. He said \"go home\"");
    }

    #[test]
    fn a_paragraph_is_cut_into_its_sentences() {
        assert_eq!(
            sentences("Dr. Smith came at 3 p.m. today. Was it late? Yes... very! see e.g. this"),
            vec![
                "Dr. Smith came at 3 p.m. today.",
                "Was it late?",
                "Yes... very!",
                "see e.g. this"
            ]
        );
        assert_eq!(sentences("one sentence only"), vec!["one sentence only"]);
        assert!(sentences("  ").is_empty());
    }

    #[test]
    fn a_correct_paragraph_comes_back_as_it_was() {
        let s = "The new bridge opens next month, and the council expects traffic to improve. Separately, the library is changing its hours.";
        assert_eq!(fixed(s), s);
    }

    #[test]
    fn a_proofread_may_mend_spelling_verbs_and_small_words() {
        let was = "we was going too the lake on sunday and it were cold but nobody minded their was lots of people there i think its the best day of the year";
        let now = "We were going to the lake on Sunday, and it was cold, but nobody minded. There were lots of people there. I think it's the best day of the year.";
        assert_eq!(fair_corrections(was, now), Ok(()));
        let was = "john and i was talking about the project yesterday he dont think we should of started it so early its to risky";
        let now = "John and I were talking about the project yesterday. He doesn't think we should have started it so early. It's too risky.";
        assert_eq!(fair_corrections(was, now), Ok(()));
        assert_eq!(fair_corrections("a the the cat", "a the cat"), Ok(()));
        assert_eq!(fair_corrections("well known fact", "well-known fact"), Ok(()));
        // A contraction written out is no change of words, nor is the other way round.
        let was = "that i didn't make, so i need to call until it's sorted and i'll write";
        let now = "that I did not make, so I need to call until it is sorted and I will write";
        assert_eq!(fair_corrections(was, now), Ok(()));
        assert_eq!(fair_corrections(now, was), Ok(()));
    }

    #[test]
    fn a_proofread_may_not_swap_the_writers_words_or_change_a_third_of_them() {
        let was = "the garden needs more water because it is dry";
        assert!(fair_corrections(was, "the garden wants extra water because it is dry").is_err());
        assert!(fair_corrections(was, "the garden needs more water").is_err());
        assert!(fair_corrections(was, "the garden needs more water because it is not dry").is_err());
        assert!(fair_corrections(was, "").is_err());
        assert_eq!(fair_corrections(was, was), Ok(()));
        // Each is a correction, but half the words of a sentence is too many.
        let was = "teh cat sitt on the mat wich was very old";
        assert!(fair_corrections(was, "the cat sit on the mat which was very old").is_ok());
        let was = "teh cat sitt on teh mat wich was verry old";
        assert!(fair_corrections(was, "the cat sit on the mat which was very old").is_err());
    }
}
