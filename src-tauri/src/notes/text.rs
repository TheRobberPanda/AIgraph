//! Small text helpers shared by the parts of the notebook that talk to a model:
//! fitting texts into a budget, and taking a reply apart without trusting it.

/// How many characters to keep of each text so that together they fit `budget`.
///
/// The longest are cut first, to a common length, so a short fragment is never
/// touched while a long page is still above it. Texts already inside the budget
/// come back unchanged.
pub fn fit(lens: &[usize], budget: usize) -> Vec<usize> {
    if lens.iter().sum::<usize>() <= budget {
        return lens.to_vec();
    }
    // The largest common length whose total still fits.
    let (mut lo, mut hi) = (0, lens.iter().copied().max().unwrap_or(0));
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if lens.iter().map(|&l| l.min(mid)).sum::<usize>() <= budget {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lens.iter().map(|&l| l.min(lo)).collect()
}

/// The first `n` characters of `s`, with an ellipsis where it was cut so the
/// reader of the result can tell.
pub fn clip(s: &str, n: usize) -> String {
    match s.char_indices().nth(n) {
        None => s.to_string(),
        Some((i, _)) => format!("{}\u{2026}", s[..i].trim_end()),
    }
}

/// Runs of whitespace, newlines included, as single spaces.
pub fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A line without the bullet, heading hash or quote mark a model put in front
/// of it. Numbers are left alone: a line may open with one on purpose.
pub fn strip_bullet(line: &str) -> &str {
    line.trim_start_matches(|c: char| {
        c.is_whitespace() || "-*#>`\u{2022}\u{2013}\u{2014}".contains(c)
    })
}

/// [`strip_bullet`], and a list number as well (`3.` or `3)`).
pub fn strip_marker(line: &str) -> &str {
    let mut s = strip_bullet(line);
    loop {
        let digits = s.bytes().take_while(u8::is_ascii_digit).count();
        match s[digits..].strip_prefix(['.', ')']) {
            Some(rest) if (1..=2).contains(&digits) => s = strip_bullet(rest),
            _ => return s,
        }
    }
}

/// The text without the quotation marks, backticks or emphasis a model wraps
/// around a whole value.
pub fn unquote(s: &str) -> &str {
    s.trim()
        .trim_matches(|c: char| {
            "\"'`*_\u{201c}\u{201d}\u{2018}\u{2019}\u{00ab}\u{00bb}".contains(c)
        })
        .trim()
}

/// Whether there is a letter or digit in it: a lone dash or full stop is not
/// words someone wrote.
pub fn has_word(s: &str) -> bool {
    s.chars().any(char::is_alphanumeric)
}

/// The first way of reading a model's quotation that is really in the text,
/// as written, without the quote marks round it, or without a trailing ellipsis.
///
/// `found` says whether a candidate occurs where it must. Nothing is ever
/// repaired beyond taking off wrapping: a quotation that is not there word for
/// word is not there.
pub fn verbatim<'a>(raw: &'a str, found: impl Fn(&str) -> bool) -> Option<&'a str> {
    let trimmed = raw.trim();
    let unquoted = unquote(trimmed);
    let bare = unquoted.trim_end_matches(['.', '\u{2026}']).trim();
    [trimmed, unquoted, bare].into_iter().find(|&c| has_word(c) && found(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_budget_that_holds_everything_changes_nothing() {
        assert_eq!(fit(&[10, 20, 30], 60), vec![10, 20, 30]);
        assert_eq!(fit(&[], 5), Vec::<usize>::new());
    }

    #[test]
    fn the_longest_are_cut_first_and_the_short_ones_stay_whole() {
        let kept = fit(&[100, 5, 1000, 8], 120);
        assert_eq!(kept[1], 5);
        assert_eq!(kept[3], 8);
        assert_eq!(kept[0], kept[2], "the two long ones are cut to one length");
        assert!(kept.iter().sum::<usize>() <= 120);
        assert!(kept[0] > 50, "and no further than it takes: {kept:?}");
    }

    #[test]
    fn a_budget_of_nothing_keeps_nothing() {
        assert_eq!(fit(&[4, 9], 0), vec![0, 0]);
    }

    #[test]
    fn clipping_marks_the_cut_and_respects_characters() {
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("exactly", 7), "exactly");
        assert_eq!(clip("the king \u{015b}wi\u{0119}ty", 9), "the king\u{2026}");
        assert_eq!(clip("\u{0142}\u{0142}\u{0142}\u{0142}", 2), "\u{0142}\u{0142}\u{2026}");
    }

    #[test]
    fn bullets_and_numbers_come_off_the_front_only() {
        assert_eq!(strip_marker("- **THESIS:** x"), "THESIS:** x");
        assert_eq!(strip_marker("  3. Q: why?"), "Q: why?");
        assert_eq!(strip_marker("2) - what then?"), "what then?");
        assert_eq!(
            strip_marker("1996 was a year"),
            "1996 was a year",
            "a long number is not a list"
        );
        assert_eq!(strip_bullet("> 7 | text"), "7 | text");
    }

    #[test]
    fn wrapping_is_taken_off_a_value_and_nothing_inside_it() {
        assert_eq!(unquote("  \u{201c}a king\u{2019}s tailor\u{201d} "), "a king\u{2019}s tailor");
        assert_eq!(unquote("**bold**"), "bold");
        assert_eq!(unquote("it's"), "it's");
    }

    #[test]
    fn a_quotation_is_found_as_written_or_unwrapped_and_never_repaired() {
        let text = "he said the price of bread is a prayer";
        let found = |c: &str| text.contains(c);
        assert_eq!(verbatim("\"the price of bread\"", found), Some("the price of bread"));
        assert_eq!(verbatim("the price of bread...", found), Some("the price of bread"));
        assert_eq!(verbatim("The price of bread", found), None, "case counts");
        assert_eq!(verbatim("the price of bred", found), None);
        assert_eq!(verbatim("...", |_| true), None, "no words, no quotation");
    }
}
