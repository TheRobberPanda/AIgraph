//! The History window's logic, with no drawing in it: which kept versions belong
//! to which paragraph, which paragraphs are still on the page, which version is
//! what the page says now, and what a Restore has to keep before it changes
//! anything. The window itself is `components/notes/history.rs`; the rows are the
//! backend's `note_versions` ([`NoteVersion`]), and what each kind means is in
//! the vault (`notes-subsystem`, "Version history").

use std::collections::{HashMap, HashSet};

use crate::shared::notes::NoteVersion;

/// The three stages of a paragraph that are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The writer's paragraph just before the model's words went over it.
    Original,
    /// What the model wrote into it.
    Ai,
    /// The paragraph after the writer changed model text that was still yellow.
    Edited,
}

impl Kind {
    fn from_wire(kind: &str) -> Option<Kind> {
        match kind {
            "original" => Some(Kind::Original),
            "ai" => Some(Kind::Ai),
            "edited" => Some(Kind::Edited),
            _ => None,
        }
    }

    /// The CSS class a row of this kind wears (`nt-hist-row`).
    pub fn class(self) -> &'static str {
        match self {
            Kind::Original => "k-original",
            Kind::Ai => "k-ai",
            Kind::Edited => "k-edited",
        }
    }

    /// The text key of the row's label.
    pub fn label_key(self) -> &'static str {
        match self {
            Kind::Original => "notes_hist_original",
            Kind::Ai => "notes_hist_ai",
            Kind::Edited => "notes_hist_edited",
        }
    }
}

/// One kept version, ready to show.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: i64,
    pub kind: Kind,
    /// The inside of the paragraph, as kept.
    pub html: String,
    /// The same, as words.
    pub text: String,
    pub at: String,
    /// It says what the page says now, so there is nothing to restore.
    pub current: bool,
}

/// A paragraph and what has been kept of it, newest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub pid: String,
    /// What the paragraph says now; `None` for one that has left the page.
    pub now: Option<String>,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    /// Paragraphs still on the page that have versions, in page order.
    pub cards: Vec<Card>,
    /// Paragraphs that have versions and are not on the page, the one most
    /// recently touched first.
    pub gone: Vec<Card>,
}

impl History {
    pub fn is_empty(&self) -> bool {
        self.cards.is_empty() && self.gone.is_empty()
    }
}

/// The words of a paragraph's inner html: tags off, `<br>` as a line break, the
/// entities the body allows decoded. Leading and trailing white space is cut.
pub fn plain(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut tag = String::new();
    let mut in_tag = false;
    for c in html.chars() {
        if in_tag {
            if c == '>' {
                in_tag = false;
                let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next();
                if name.is_some_and(|n| n.eq_ignore_ascii_case("br")) {
                    out.push('\n');
                }
                tag.clear();
            } else {
                tag.push(c);
            }
        } else if c == '<' {
            in_tag = true;
        } else {
            out.push(c);
        }
    }
    decode(&out).trim().to_string()
}

/// One pass over the entities, so `&amp;lt;` comes out as `&lt;` and not `<`.
fn decode(s: &str) -> String {
    const ENTITIES: [(&str, char); 7] =
        [("&amp;", '&'), ("&lt;", '<'), ("&gt;", '>'), ("&quot;", '"'), ("&#39;", '\''), ("&apos;", '\''), ("&nbsp;", ' ')];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        match ENTITIES.iter().find(|(e, _)| rest.starts_with(e)) {
            Some((e, c)) => {
                out.push(*c);
                rest = &rest[e.len()..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Words with runs of white space as one space: two paragraphs that differ only
/// there say the same thing.
fn squash(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A paragraph's html with its spans taken off and their words kept: the model's
/// yellow (`span.ai`) and the old tracked changes. What a Restore puts into the
/// page, because it is text the writer has chosen and not text waiting to be
/// taken.
pub fn unwrap_spans(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let Some(end) = tail.find('>').map(|e| e + 1) else {
            out.push_str(tail);
            return out;
        };
        let tag = tail[..end].to_ascii_lowercase();
        let opens = tag.starts_with("<span") && matches!(tag.as_bytes().get(5), Some(b'>' | b' ' | b'/'));
        let closes = tag.starts_with("</span") && matches!(tag.as_bytes().get(6), Some(b'>' | b' '));
        if !(opens || closes) {
            out.push_str(&tail[..end]);
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

/// Group what has been kept by paragraph. `page` is the paragraphs as they are
/// now, `(pid, inner html)` in page order; the versions are the backend's, oldest
/// first or in any order.
pub fn group(versions: &[NoteVersion], page: &[(String, String)]) -> History {
    let mut by_pid: HashMap<&str, Vec<&NoteVersion>> = HashMap::new();
    for v in versions.iter().filter(|v| Kind::from_wire(&v.kind).is_some()) {
        by_pid.entry(v.pid.as_str()).or_default().push(v);
    }
    for list in by_pid.values_mut() {
        list.sort_by_key(|v| std::cmp::Reverse(v.id));
    }
    let card = |pid: &str, now: Option<&str>, list: &[&NoteVersion]| {
        let now_text = now.map(|html| plain(html));
        let squashed = now_text.as_deref().map(squash);
        let rows = list
            .iter()
            .filter_map(|v| {
                let text = plain(&v.html);
                let current = squashed.as_deref().is_some_and(|n| !n.is_empty() && n == squash(&text));
                Some(Row {
                    id: v.id,
                    kind: Kind::from_wire(&v.kind)?,
                    html: v.html.clone(),
                    text,
                    at: v.created_at.clone(),
                    current,
                })
            })
            .collect();
        Card { pid: pid.to_string(), now: now_text, rows }
    };

    let mut seen: HashSet<&str> = HashSet::new();
    let mut cards = Vec::new();
    for (pid, html) in page {
        if let Some(list) = by_pid.get(pid.as_str()).filter(|_| seen.insert(pid.as_str())) {
            cards.push(card(pid, Some(html), list));
        }
    }
    let mut gone: Vec<(&str, &Vec<&NoteVersion>)> =
        by_pid.iter().filter(|(pid, _)| !seen.contains(*pid) && !page.iter().any(|(p, _)| p == **pid)).map(|(p, l)| (*p, l)).collect();
    gone.sort_by_key(|(_, list)| std::cmp::Reverse(list.first().map_or(0, |v| v.id)));
    History { cards, gone: gone.into_iter().map(|(pid, list)| card(pid, None, list)).collect() }
}

/// What a Restore does, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// What the paragraph says now, to be kept as an `edited` version before it
    /// is replaced, so that the restore can itself be undone. `None` when it is
    /// already kept (or says nothing).
    pub keep_replaced: Option<String>,
    /// What goes in, to be kept as an `edited` version before the save, so that
    /// the save does not fold it into the row above and the history says what the
    /// writer chose. `None` when the paragraph already has a version of it.
    pub keep_chosen: Option<String>,
    /// What the paragraph's content becomes: the chosen version without its yellow.
    pub put: String,
}

/// Plan the restore of `chosen` (a version's html) over a paragraph that now holds
/// `replaced` (`None` when it is not on the page). `known` is the html of every
/// version already kept for the paragraph.
pub fn restore_plan(known: &[&str], replaced: Option<&str>, chosen: &str) -> Plan {
    let put = unwrap_spans(chosen);
    let keep_replaced = replaced
        .filter(|html| !plain(html).is_empty() && !known.contains(html))
        .map(str::to_string);
    let keep_chosen = (!plain(&put).is_empty() && !known.contains(&put.as_str())).then(|| put.clone());
    Plan { keep_replaced, keep_chosen, put }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(id: i64, pid: &str, kind: &str, html: &str) -> NoteVersion {
        NoteVersion { id, pid: pid.into(), kind: kind.into(), html: html.into(), created_at: format!("t{id}") }
    }

    fn page(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items.iter().map(|(p, h)| (p.to_string(), h.to_string())).collect()
    }

    #[test]
    fn plain_text_has_no_tags_and_decoded_entities() {
        assert_eq!(plain("one <em>two</em> &amp; <span class=\"ai\">three</span>"), "one two & three");
        assert_eq!(plain("a<br>b"), "a\nb");
        assert_eq!(plain("&lt;b&gt; &amp;lt; &quot;x&quot;"), "<b> &lt; \"x\"");
        assert_eq!(plain("  <br> "), "");
    }

    #[test]
    fn spans_come_off_and_their_words_stay() {
        assert_eq!(unwrap_spans("a <span class=\"ai\">b <em>c</em></span> d"), "a b <em>c</em> d");
        assert_eq!(unwrap_spans("<span class=\"chg-x\" data-was=\"w\">n</span>"), "n");
        assert_eq!(unwrap_spans("<strong>keep</strong><br>"), "<strong>keep</strong><br>");
        // Not a span, and a tag that never closes.
        assert_eq!(unwrap_spans("<spanner>x</spanner>"), "<spanner>x</spanner>");
        assert_eq!(unwrap_spans("a <span"), "a <span");
    }

    #[test]
    fn versions_are_grouped_by_paragraph_newest_first_in_page_order() {
        let versions = vec![
            version(1, "bbbbbb", "original", "Two."),
            version(2, "aaaaaa", "original", "One."),
            version(3, "bbbbbb", "ai", "<span class=\"ai\">Two!</span>"),
            version(4, "bbbbbb", "edited", "Two? Yes."),
        ];
        let h = group(&versions, &page(&[("aaaaaa", "One."), ("cccccc", "Three."), ("bbbbbb", "Two? Yes.")]));
        let pids: Vec<&str> = h.cards.iter().map(|c| c.pid.as_str()).collect();
        assert_eq!(pids, ["aaaaaa", "bbbbbb"], "page order, and only paragraphs with versions");
        let ids: Vec<i64> = h.cards[1].rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, [4, 3, 1], "newest first");
        assert_eq!(h.cards[1].now.as_deref(), Some("Two? Yes."));
        assert!(h.gone.is_empty());
    }

    #[test]
    fn paragraphs_that_left_the_page_are_set_apart_most_recent_first() {
        let versions = vec![
            version(1, "oldold", "original", "Old."),
            version(2, "aaaaaa", "original", "One."),
            version(5, "newnew", "original", "New."),
            version(3, "oldold", "ai", "<span class=\"ai\">Older.</span>"),
        ];
        let h = group(&versions, &page(&[("aaaaaa", "One.")]));
        assert_eq!(h.cards.len(), 1);
        let gone: Vec<&str> = h.gone.iter().map(|c| c.pid.as_str()).collect();
        assert_eq!(gone, ["newnew", "oldold"]);
        assert!(h.gone.iter().all(|c| c.now.is_none() && c.rows.iter().all(|r| !r.current)));
        assert_eq!(h.gone[1].rows.iter().map(|r| r.id).collect::<Vec<_>>(), [3, 1]);
    }

    #[test]
    fn the_version_that_says_what_the_page_says_is_current() {
        let versions = vec![
            version(1, "aaaaaa", "original", "My  words."),
            version(2, "aaaaaa", "ai", "<span class=\"ai\">Their words.</span>"),
        ];
        // Yellow on the page: the model's version is what it says.
        let h = group(&versions, &page(&[("aaaaaa", "<span class=\"ai\">Their words.</span>")]));
        assert_eq!(h.cards[0].rows.iter().map(|r| r.current).collect::<Vec<_>>(), [true, false]);
        // Taken as the writer's own (no yellow): still the same words.
        let h = group(&versions, &page(&[("aaaaaa", "Their words.")]));
        assert_eq!(h.cards[0].rows.iter().map(|r| r.current).collect::<Vec<_>>(), [true, false]);
        // Back to the original, whatever the spacing.
        let h = group(&versions, &page(&[("aaaaaa", "My words.")]));
        assert_eq!(h.cards[0].rows.iter().map(|r| r.current).collect::<Vec<_>>(), [false, true]);
        // Something else entirely: nothing is current.
        let h = group(&versions, &page(&[("aaaaaa", "Neither.")]));
        assert!(h.cards[0].rows.iter().all(|r| !r.current));
    }

    #[test]
    fn a_blank_paragraph_is_not_current_for_anything() {
        let versions = vec![version(1, "aaaaaa", "edited", "")];
        let h = group(&versions, &page(&[("aaaaaa", "<br>")]));
        assert!(!h.cards[0].rows[0].current);
    }

    #[test]
    fn a_kind_the_window_does_not_know_is_left_out() {
        let versions = vec![version(1, "aaaaaa", "mine", "x"), version(2, "aaaaaa", "original", "y")];
        let h = group(&versions, &page(&[("aaaaaa", "z")]));
        assert_eq!(h.cards[0].rows.len(), 1);
        assert!(group(&[], &page(&[("aaaaaa", "z")])).is_empty());
    }

    #[test]
    fn a_pid_twice_on_the_page_makes_one_card() {
        let versions = vec![version(1, "aaaaaa", "original", "y")];
        let h = group(&versions, &page(&[("aaaaaa", "z"), ("aaaaaa", "w")]));
        assert_eq!(h.cards.len(), 1);
        assert!(h.gone.is_empty());
    }

    #[test]
    fn a_restore_keeps_what_it_replaces_and_puts_in_plain_words() {
        let known = ["Mine.", "<span class=\"ai\">Theirs.</span>"];
        // The page holds the writer's edit of the yellow, which is not kept yet.
        let plan = restore_plan(&known, Some("<span class=\"ai\">Theirs, edited.</span>"), "Mine.");
        assert_eq!(plan.keep_replaced.as_deref(), Some("<span class=\"ai\">Theirs, edited.</span>"));
        assert_eq!(plan.keep_chosen, None, "already kept as it is");
        assert_eq!(plan.put, "Mine.");

        // The model's version goes in without its yellow, and that wording is new.
        let plan = restore_plan(&known, Some("Mine."), "<span class=\"ai\">Theirs.</span>");
        assert_eq!(plan.keep_replaced, None, "the page says what a version says already");
        assert_eq!(plan.keep_chosen.as_deref(), Some("Theirs."));
        assert_eq!(plan.put, "Theirs.");
    }

    #[test]
    fn a_restore_over_nothing_or_a_blank_keeps_nothing_to_replace() {
        assert_eq!(restore_plan(&[], None, "Mine.").keep_replaced, None);
        assert_eq!(restore_plan(&[], Some("<br>"), "Mine.").keep_replaced, None);
        assert_eq!(restore_plan(&[], Some(""), "<br>").keep_chosen, None, "nothing to keep of a blank");
    }
}
