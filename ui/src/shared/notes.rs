//! Notes: the document editor's side of the backend. The types the backend
//! sends, one wrapper per command, and the small pure functions the editor
//! and the Notes list lean on — how a note is named in the list, how the list
//! is joined to the conversations behind it, sorted, searched and sectioned,
//! and how plain text becomes the HTML a note's body is kept in.
//!
//! A body is a sanitised subset of HTML: the blocks `p`, `h1`, `h2`, `h3` and
//! `blockquote`, the inline `em`, `strong` and `br`, and `<span class="ai">`
//! around words a model wrote. The backend enforces it on save; the editor
//! writes and reads exactly that subset, so what goes out and what comes back
//! are the same page.

use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Deserialize;
use serde_json::json;

use crate::format::auto_name;
use crate::local::Bus;
use crate::shared::chat::SessionSummary;
use crate::tauri::{call, invoke};

type R<T> = Result<T, String>;

/// Emitted after a note is created, saved, set aside or made from a
/// conversation.
pub const NOTES_CHANGED: &str = "notes:changed";

/// What was done to a note, for an editor that has it open to hear of: the
/// list renames and sets notes aside while the page is showing one, and an
/// editor that did not hear would save its own, stale, title over the new one.
#[derive(Clone, Debug, PartialEq)]
pub enum NoteChange {
    Renamed(i64, String),
    Archived(i64, bool),
}

thread_local! {
    pub static NOTE_CHANGED: Bus<NoteChange> = const { Bus::new() };
}

/// How many characters of a note's opening stand in for a title it has not
/// got.
pub const LABEL_CHARS: usize = 40;

// ── the backend's shapes ────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Note {
    pub id: i64,
    pub folder_id: i64,
    pub title: String,
    pub body: String,
    /// The conversation this note was made from, when it was.
    pub source_session_id: Option<i64>,
    pub quality: Option<f64>,
    pub quality_why: String,
    pub archived: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// A note as the list shows it: no body, a plain-text opening instead.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct NoteSummary {
    pub id: i64,
    pub folder_id: i64,
    pub title: String,
    pub preview: String,
    pub source_session_id: Option<i64>,
    pub quality: Option<f64>,
    pub words: usize,
    pub archived: bool,
    pub updated_at: String,
}

/// What the model wrote, as plain text with a blank line between paragraphs.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct NoteAiReply {
    pub text: String,
}

/// What the model is asked to do with the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AiAction {
    /// Write what comes next after the words so far.
    Continue,
    /// Ask the writer a question about the selection.
    Ask,
    /// Offer the selection in a better order.
    Reorganise,
    /// Whatever the writer typed or picked.
    Custom,
}

impl AiAction {
    /// The word the backend knows it by.
    pub fn as_str(self) -> &'static str {
        match self {
            AiAction::Continue => "continue",
            AiAction::Ask => "ask",
            AiAction::Reorganise => "reorganise",
            AiAction::Custom => "custom",
        }
    }
}

// ── commands ────────────────────────────────────────────────────────────────

/// Notes in one folder, or every folder when `None`; newest edit first.
pub async fn list_notes(folder: Option<i64>, archived: bool) -> R<Vec<NoteSummary>> {
    invoke("list_notes", json!({ "folder": folder, "archived": archived })).await
}

pub async fn get_note(note_id: i64) -> R<Note> {
    invoke("get_note", json!({ "noteId": note_id })).await
}

/// A new, empty note, in `folder` when one is given.
pub async fn create_note(folder: Option<i64>) -> R<Note> {
    invoke("create_note", json!({ "folder": folder })).await
}

pub async fn save_note(note_id: i64, title: &str, body: &str) -> R<NoteSummary> {
    invoke("save_note", json!({ "noteId": note_id, "title": title, "body": body })).await
}

/// Set a note aside, or put it back.
pub async fn archive_note(note_id: i64, archived: bool) -> R<()> {
    let done = invoke("archive_note", json!({ "noteId": note_id, "archived": archived })).await;
    if done.is_ok() {
        NOTE_CHANGED.with(|b| b.emit(NoteChange::Archived(note_id, archived)));
    }
    done
}

/// Give a note a new title, without touching its body.
pub async fn rename_note(note_id: i64, title: &str) -> R<NoteSummary> {
    let done: R<NoteSummary> = invoke("rename_note", json!({ "noteId": note_id, "title": title })).await;
    if let Ok(note) = &done {
        NOTE_CHANGED.with(|b| b.emit(NoteChange::Renamed(note_id, note.title.clone())));
    }
    done
}

/// File a note in another folder. A note with a live conversation behind it
/// takes the conversation along.
pub async fn move_note(note_id: i64, folder: i64) -> R<()> {
    invoke("move_note", json!({ "noteId": note_id, "folder": folder })).await
}

/// Send a note to the bin, where it can be restored. Only for a note with no
/// conversation behind it: a conversation is deleted through its own command,
/// which takes its note along.
pub async fn delete_note(note_id: i64) -> R<()> {
    invoke("delete_note", json!({ "noteId": note_id })).await
}

/// Make a note for every finished conversation that has none. Safe to call as
/// often as is wanted; returns how many were made.
pub async fn sync_session_notes() -> R<usize> {
    call("sync_session_notes").await
}

/// Ask the model to write. `before` and `after` are the plain text either
/// side of the place being written for; `selection` is what is being worked
/// on, when something is.
pub async fn note_ai(
    action: AiAction,
    before: &str,
    selection: Option<&str>,
    after: Option<&str>,
    prompt: Option<&str>,
) -> R<NoteAiReply> {
    invoke(
        "note_ai",
        json!({
            "action": action.as_str(),
            "before": before,
            "selection": selection,
            "after": after,
            "prompt": prompt,
        }),
    )
    .await
}

/// Three or four short things to ask about a selection.
pub async fn note_suggest_prompts(selection: &str, context: &str) -> R<Vec<String>> {
    invoke("note_suggest_prompts", json!({ "selection": selection, "context": context })).await
}

// ── the list ────────────────────────────────────────────────────────────────

/// `text` cut to `max` characters, with an ellipsis when something was cut.
pub fn clip(text: &str, max: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max).collect();
    if chars.next().is_none() {
        return head;
    }
    format!("{}…", head.trim_end())
}

/// What a note is called in the list: its title, else the first words of what
/// it says, else `untitled`.
pub fn note_label(title: &str, preview: &str, untitled: &str) -> String {
    let title = title.trim();
    if !title.is_empty() {
        return title.to_string();
    }
    let opening = preview.split_whitespace().collect::<Vec<_>>().join(" ");
    if opening.is_empty() {
        return untitled.to_string();
    }
    clip(&opening, LABEL_CHARS)
}

/// Does the search text appear in the title or the preview, in any case?
pub fn matches_query(note: &NoteSummary, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    q.is_empty()
        || note.title.to_lowercase().contains(&q)
        || note.preview.to_lowercase().contains(&q)
}

pub fn filter_notes(notes: &[NoteSummary], query: &str) -> Vec<NoteSummary> {
    notes.iter().filter(|n| matches_query(n, query)).cloned().collect()
}

// ── one list, notes and chats together ──────────────────────────────────────
//
// A finished conversation has exactly one note (`source_session_id`), so the
// Notes list shows one row per note and lays the conversation's own marks over
// the ones that have one. Everything the list decides — which row is which,
// what order, what a search finds, which section a row falls in — is here and
// plain, so it can be tested without a window.

/// A conversation not yet read for ideas. One queued for a re-read is not: it
/// was read, and its ideas are still there while it waits to be read again.
pub fn is_unread(s: &SessionSummary) -> bool {
    !s.reread_queued && !s.archived && (s.extract_state == "pending" || s.extract_state == "extracting")
}

/// Read once, then picked back up: the new turns wait for the next read, which
/// adds to what the first one found rather than starting over.
pub fn is_continued(s: &SessionSummary) -> bool {
    is_unread(s) && s.digested_turns > 0 && s.turn_count > s.digested_turns
}

/// One row of the Notes list. A note that came from a conversation carries the
/// conversation too ("a chat row"); one the writer made has none. A
/// conversation that has no note yet is a row of its own, so nothing is ever
/// hidden for want of one — the list asks the backend to make the missing
/// notes, but does not depend on it having done so.
#[derive(Clone, Debug, PartialEq)]
pub struct NoteRow {
    pub note: Option<NoteSummary>,
    pub session: Option<SessionSummary>,
}

impl NoteRow {
    /// One number per row, for telling rows apart in lists and signals: the
    /// note's id, or the conversation's id made negative when there is no
    /// note, so the two id spaces cannot collide.
    pub fn key(&self) -> i64 {
        match (&self.note, &self.session) {
            (Some(n), _) => n.id,
            (None, Some(s)) => -s.id,
            (None, None) => 0,
        }
    }

    pub fn note_id(&self) -> Option<i64> {
        self.note.as_ref().map(|n| n.id)
    }

    pub fn session_id(&self) -> Option<i64> {
        self.session.as_ref().map(|s| s.id)
    }

    /// Made from a conversation, and so carrying everything a conversation has.
    pub fn is_chat(&self) -> bool {
        self.session.is_some()
    }

    /// Set aside. The note is the authority — the backend keeps it equal to
    /// the conversation's — and the conversation answers only when there is no
    /// note.
    pub fn archived(&self) -> bool {
        match (&self.note, &self.session) {
            (Some(n), _) => n.archived,
            (None, Some(s)) => s.archived,
            (None, None) => false,
        }
    }

    /// What a note the writer made holds: none. They sort last under "Most
    /// ideas", tied with conversations that yielded nothing.
    pub fn ideas(&self) -> i64 {
        self.session.as_ref().map_or(0, |s| s.idea_count)
    }

    pub fn unread(&self) -> bool {
        self.session.as_ref().is_some_and(is_unread)
    }

    /// The date a row is aged by: when its conversation began, as the rail
    /// always ordered them, else when the note last changed.
    pub fn age_text(&self) -> &str {
        match (&self.session, &self.note) {
            (Some(s), _) => &s.started_at,
            (None, Some(n)) => &n.updated_at,
            (None, None) => "",
        }
    }
}

/// What a row is called. The note's own title leads, because it is what the
/// editor shows and what Rename sets; a conversation's own title and then its
/// opening words stand in when the note has none, and `untitled` when there is
/// nothing at all.
pub fn row_name(row: &NoteRow, untitled: &str) -> String {
    if let Some(n) = &row.note {
        let title = n.title.trim();
        if !title.is_empty() {
            return title.to_string();
        }
    }
    if let Some(s) = &row.session {
        if !s.title.is_empty() {
            return s.title.clone();
        }
        let auto = auto_name(&s.opening, 6);
        if !auto.is_empty() {
            return auto;
        }
    }
    if let Some(n) = &row.note {
        let opening = note_label("", &n.preview, "");
        if !opening.is_empty() {
            return opening;
        }
    }
    untitled.to_string()
}

/// The notes, each with the conversation it came from when `sessions` has it,
/// then every conversation that has no note. `notes` must hold both the live
/// and the set-aside ones, or a set-aside note's conversation would turn up a
/// second time as a row of its own.
pub fn join_rows(notes: Vec<NoteSummary>, sessions: &[SessionSummary]) -> Vec<NoteRow> {
    let by_id: HashMap<i64, &SessionSummary> = sessions.iter().map(|s| (s.id, s)).collect();
    let noted: HashSet<i64> = notes.iter().filter_map(|n| n.source_session_id).collect();
    let mut rows: Vec<NoteRow> = notes
        .into_iter()
        .map(|note| {
            let session = note.source_session_id.and_then(|id| by_id.get(&id)).map(|s| (*s).clone());
            NoteRow { note: Some(note), session }
        })
        .collect();
    rows.extend(
        sessions
            .iter()
            .filter(|s| !noted.contains(&s.id))
            .map(|s| NoteRow { note: None, session: Some(s.clone()) }),
    );
    rows
}

/// The rows of one view: the current ones, or the ones set aside.
pub fn rows_in_view(rows: &[NoteRow], archived: bool) -> Vec<NoteRow> {
    rows.iter().filter(|r| r.archived() == archived).cloned().collect()
}

/// What an ordering rule orders by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Age,
    Ideas,
}

/// Order `rows` by the rules, each `(metric, ascending)`. Rules stack: the
/// first decides, the next breaks its ties, and the newest row settles the
/// rest, so a list never jumps oldest-first. `age` turns a row's date into
/// milliseconds; it is handed in because reading a date needs the browser.
pub fn sort_rows(rows: &mut [NoteRow], rules: &[(Metric, bool)], age: &dyn Fn(&NoteRow) -> f64) {
    if rules.is_empty() {
        return;
    }
    let metric = |m: Metric, r: &NoteRow| match m {
        Metric::Age => age(r),
        Metric::Ideas => r.ideas() as f64,
    };
    rows.sort_by(|a, b| {
        for &(m, asc) in rules {
            let ord = metric(m, a).total_cmp(&metric(m, b));
            if ord != Ordering::Equal {
                return if asc { ord } else { ord.reverse() };
            }
        }
        age(b).total_cmp(&age(a))
    });
}

/// The text a row is searched in, lowercased once per list rather than once
/// per keystroke: the note's title and opening, and for a chat the
/// conversation's title, its opening and its category.
pub fn row_haystack(row: &NoteRow, category: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if let Some(n) = &row.note {
        parts.push(&n.title);
        parts.push(&n.preview);
    }
    if let Some(s) = &row.session {
        parts.push(&s.title);
        parts.push(&s.opening);
    }
    parts.push(category);
    parts.join(" ").to_lowercase()
}

/// Every word has to be in the text somewhere, in any order: "tax march"
/// finds "March, and the tax thing". `hay` is each row's text by key. A
/// category filter narrows to the chats wearing it; a note the writer made
/// wears none, so it is hidden while one is chosen.
pub fn find_rows(
    rows: Vec<NoteRow>,
    hay: &HashMap<i64, String>,
    words: &[String],
    cats: &BTreeMap<i64, String>,
    category: &str,
) -> Vec<NoteRow> {
    if words.is_empty() && category.is_empty() {
        return rows;
    }
    rows.into_iter()
        .filter(|r| {
            let text = hay.get(&r.key()).map(String::as_str).unwrap_or("");
            words.iter().all(|w| text.contains(w.as_str()))
                && (category.is_empty()
                    || r.session_id().and_then(|id| cats.get(&id)).is_some_and(|c| c == category))
        })
        .collect()
}

/// The folding sections a found list falls into, besides Recent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sections {
    pub unread: Vec<NoteRow>,
    pub rest: Vec<NoteRow>,
    /// Chats that likely say again what an earlier one said. A copy: each of
    /// them stays in its own place as well.
    pub repeats: Vec<NoteRow>,
}

/// `repeats` is keyed by conversation. The set-aside view is one list, so it
/// has no unread section.
pub fn sections(found: &[NoteRow], archived_view: bool, repeats: &BTreeMap<i64, i64>) -> Sections {
    let (unread, rest) = if archived_view {
        (Vec::new(), found.to_vec())
    } else {
        (
            found.iter().filter(|r| r.unread()).cloned().collect(),
            found.iter().filter(|r| !r.unread()).cloned().collect(),
        )
    };
    let repeated = found
        .iter()
        .filter(|r| r.session_id().is_some_and(|id| repeats.contains_key(&id)))
        .cloned()
        .collect();
    Sections { unread, rest, repeats: repeated }
}

/// The chats opened most recently, newest first, at most `keep`: `order` is
/// conversation ids, most recent first.
pub fn recent_rows(found: &[NoteRow], order: &[i64], keep: usize, archived_view: bool) -> Vec<NoteRow> {
    if archived_view || keep == 0 {
        return Vec::new();
    }
    let by_session: HashMap<i64, &NoteRow> =
        found.iter().filter_map(|r| r.session_id().map(|id| (id, r))).collect();
    order.iter().filter_map(|id| by_session.get(id).map(|r| (*r).clone())).take(keep).collect()
}

thread_local! {
    /// The note just made, so the editor that opens it puts the caret in its
    /// title. The list and the editor each make notes, and neither is the
    /// other's parent.
    static FRESH: Cell<Option<i64>> = const { Cell::new(None) };
}

/// Say that `id` was made just now.
pub fn mark_fresh(id: i64) {
    FRESH.with(|f| f.set(Some(id)));
}

/// Was `id` made just now? True once: the editor takes the mark.
pub fn take_fresh(id: i64) -> bool {
    FRESH.with(|f| {
        let is = f.get() == Some(id);
        if is {
            f.set(None);
        }
        is
    })
}

// ── text and HTML ───────────────────────────────────────────────────────────

pub fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// Plain text as paragraphs: a blank line (one holding only spaces counts)
/// ends one. Line breaks inside a paragraph are kept as `\n`.
pub fn paragraphs(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut lines: Vec<&str> = Vec::new();
    let mut flush = |lines: &mut Vec<&str>| {
        if !lines.is_empty() {
            out.push(lines.join("\n"));
            lines.clear();
        }
    };
    for line in text.lines() {
        if line.trim().is_empty() {
            flush(&mut lines);
        } else {
            lines.push(line.trim());
        }
    }
    flush(&mut lines);
    out
}

/// One paragraph's words, escaped, with its line breaks as `<br>`.
pub fn inline_html(paragraph: &str) -> String {
    escape_html(paragraph).replace('\n', "<br>")
}

/// What the model wrote, as paragraphs of AI ink. Empty when it wrote nothing.
pub fn ai_html(text: &str) -> String {
    paragraphs(text)
        .iter()
        .map(|p| format!("<p><span class=\"ai\">{}</span></p>", inline_html(p)))
        .collect()
}

/// What goes into the page when plain text is pasted: the words themselves
/// when it is one paragraph, so a paste does not split the line it lands in,
/// and paragraphs when it is several.
pub fn paste_html(text: &str) -> String {
    let all = paragraphs(text);
    match all.as_slice() {
        [] => String::new(),
        [one] => inline_html(one),
        many => many.iter().map(|p| format!("<p>{}</p>", inline_html(p))).collect(),
    }
}

/// Paragraphs of plain text, joined by a blank line, with the empty ones left
/// out — what the model is given as the words before or after a place.
pub fn join_blocks(blocks: &[String]) -> String {
    blocks.iter().map(|b| b.trim()).filter(|b| !b.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// The page's HTML as it should be kept. Bold and italic arrive from the
/// browser as `<b>` and `<i>`; the body's subset has `<strong>` and `<em>`.
pub fn canonical_html(html: &str) -> String {
    html.replace("<b>", "<strong>")
        .replace("</b>", "</strong>")
        .replace("<i>", "<em>")
        .replace("</i>", "</em>")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(title: &str, preview: &str) -> NoteSummary {
        NoteSummary {
            id: 1,
            folder_id: 1,
            title: title.into(),
            preview: preview.into(),
            source_session_id: None,
            quality: None,
            words: 0,
            archived: false,
            updated_at: String::new(),
        }
    }

    #[test]
    fn a_title_names_the_note() {
        assert_eq!(note_label("  On rest ", "Something else", "Untitled note"), "On rest");
    }

    #[test]
    fn without_a_title_the_opening_stands_in() {
        let long = "I keep thinking that rest is part of the work, not a break from it";
        assert_eq!(note_label("", long, "Untitled note"), "I keep thinking that rest is part of the…");
        assert_eq!(note_label(" ", "Short\n  opening", "Untitled note"), "Short opening");
    }

    #[test]
    fn with_neither_it_is_untitled() {
        assert_eq!(note_label("", "  \n ", "Untitled note"), "Untitled note");
    }

    #[test]
    fn clipping_counts_characters_not_bytes() {
        assert_eq!(clip("żółć żółć", 4), "żółć…");
        assert_eq!(clip("żółć", 4), "żółć");
    }

    #[test]
    fn search_reads_title_and_preview_in_any_case() {
        let notes = vec![summary("Rest", "a note"), summary("", "About HABITS"), summary("Other", "none")];
        assert_eq!(filter_notes(&notes, "habit").len(), 1);
        assert_eq!(filter_notes(&notes, "REST").len(), 1);
        assert_eq!(filter_notes(&notes, "  ").len(), 3);
        assert!(filter_notes(&notes, "zzz").is_empty());
    }

    #[test]
    fn html_is_escaped() {
        assert_eq!(escape_html("a < b & \"c\" > d"), "a &lt; b &amp; &quot;c&quot; &gt; d");
    }

    #[test]
    fn blank_lines_make_paragraphs() {
        assert_eq!(paragraphs("one\ntwo\n\n  \nthree\r\n\r\nfour"), vec!["one\ntwo", "three", "four"]);
        assert!(paragraphs(" \n\n ").is_empty());
    }

    #[test]
    fn what_the_model_wrote_is_ai_ink() {
        assert_eq!(
            ai_html("First <b>line</b>\nsecond\n\nNext"),
            "<p><span class=\"ai\">First &lt;b&gt;line&lt;/b&gt;<br>second</span></p>\
             <p><span class=\"ai\">Next</span></p>"
        );
        assert_eq!(ai_html("  "), "");
    }

    #[test]
    fn a_pasted_line_stays_inline() {
        assert_eq!(paste_html("just <this>"), "just &lt;this&gt;");
        assert_eq!(paste_html("a\n\nb"), "<p>a</p><p>b</p>");
        assert_eq!(paste_html(""), "");
    }

    #[test]
    fn blocks_are_joined_with_a_blank_line() {
        let blocks = vec!["one".to_string(), "  ".to_string(), " two ".to_string()];
        assert_eq!(join_blocks(&blocks), "one\n\ntwo");
        assert_eq!(join_blocks(&[]), "");
    }

    #[test]
    fn bold_and_italic_are_kept_as_the_subset_spells_them() {
        assert_eq!(
            canonical_html("<p><b>a</b> <i>b</i> <strong>c</strong></p>"),
            "<p><strong>a</strong> <em>b</em> <strong>c</strong></p>"
        );
    }

    fn note(id: i64, title: &str, source: Option<i64>) -> NoteSummary {
        NoteSummary {
            id,
            source_session_id: source,
            updated_at: format!("2026-11-{id:02}"),
            ..summary(title, "")
        }
    }

    fn chat(id: i64, title: &str, ideas: i64) -> SessionSummary {
        SessionSummary {
            id,
            title: title.into(),
            idea_count: ideas,
            started_at: format!("2026-10-{id:02}"),
            extract_state: "done".into(),
            ..Default::default()
        }
    }

    /// Dates are read by the browser; a test has only the day number.
    fn day(row: &NoteRow) -> f64 {
        row.age_text().rsplit('-').next().and_then(|d| d.parse().ok()).unwrap_or(0.0)
    }

    fn keys(rows: &[NoteRow]) -> Vec<i64> {
        rows.iter().map(NoteRow::key).collect()
    }

    #[test]
    fn a_note_takes_its_conversation_and_an_unnoted_conversation_is_still_a_row() {
        let notes = vec![note(1, "Plain", None), note(2, "On rest", Some(9)), note(3, "Gone", Some(77))];
        let sessions = vec![chat(9, "On rest", 2), chat(10, "Habits", 0)];
        let rows = join_rows(notes, &sessions);
        assert_eq!(rows.len(), 4);
        assert!(!rows[0].is_chat());
        assert_eq!(rows[1].session_id(), Some(9));
        // Its conversation is not in the list: it reads as the plain note it is.
        assert!(!rows[2].is_chat());
        // No note yet: the conversation stands alone, under a key that cannot
        // be a note's.
        assert_eq!((rows[3].note_id(), rows[3].session_id(), rows[3].key()), (None, Some(10), -10));
        assert_eq!(keys(&rows), vec![1, 2, 3, -10]);
    }

    #[test]
    fn a_set_aside_note_does_not_bring_its_conversation_back_as_a_second_row() {
        let mut aside = note(2, "On rest", Some(9));
        aside.archived = true;
        let rows = join_rows(vec![note(1, "Plain", None), aside], &[chat(9, "On rest", 2)]);
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn the_notes_say_what_is_set_aside_and_the_conversation_only_without_one() {
        let mut aside = note(2, "On rest", Some(9));
        aside.archived = true;
        let mut quiet = chat(10, "Habits", 0);
        quiet.archived = true;
        let rows = join_rows(vec![note(1, "Plain", None), aside], &[chat(9, "On rest", 2), quiet]);
        assert_eq!(keys(&rows_in_view(&rows, false)), vec![1]);
        assert_eq!(keys(&rows_in_view(&rows, true)), vec![2, -10]);
    }

    #[test]
    fn a_row_is_named_by_its_note_then_its_conversation_then_what_is_left() {
        let rows = join_rows(
            vec![note(1, "  Mine ", Some(9)), note(2, "", Some(10)), note(3, "", Some(11))],
            &[chat(9, "Theirs", 0), chat(10, "Habits", 0), SessionSummary { id: 11, opening: "Some words said aloud".into(), ..Default::default() }],
        );
        assert_eq!(row_name(&rows[0], "x"), "Mine");
        assert_eq!(row_name(&rows[1], "x"), "Habits");
        assert_eq!(row_name(&rows[2], "x"), "Some words said aloud");
        let bare = NoteRow { note: Some(summary("", "  ")), session: None };
        assert_eq!(row_name(&bare, "Untitled note"), "Untitled note");
        let opening = NoteRow { note: Some(summary("", "A line from the page")), session: None };
        assert_eq!(row_name(&opening, "Untitled note"), "A line from the page");
    }

    #[test]
    fn plain_notes_sort_last_by_ideas_and_ties_go_to_the_newest() {
        let mut rows = join_rows(
            vec![note(5, "Plain", None), note(6, "Few", Some(1)), note(7, "Many", Some(2))],
            &[chat(1, "Few", 1), chat(2, "Many", 4)],
        );
        sort_rows(&mut rows, &[(Metric::Ideas, false)], &day);
        // Many, Few, then the plain note.
        assert_eq!(keys(&rows), vec![7, 6, 5]);
        sort_rows(&mut rows, &[(Metric::Ideas, true)], &day);
        assert_eq!(keys(&rows), vec![5, 6, 7]);
    }

    #[test]
    fn rules_stack_and_age_breaks_what_they_leave_tied() {
        let mut rows = join_rows(
            vec![],
            &[chat(1, "a", 2), chat(2, "b", 2), chat(3, "c", 0), chat(4, "d", 2)],
        );
        sort_rows(&mut rows, &[(Metric::Ideas, false)], &day);
        // Ideas first; the newest of the tied three first.
        assert_eq!(keys(&rows), vec![-4, -2, -1, -3]);
        sort_rows(&mut rows, &[(Metric::Age, true)], &day);
        assert_eq!(keys(&rows), vec![-1, -2, -3, -4]);
        let before = keys(&rows);
        sort_rows(&mut rows, &[], &day);
        assert_eq!(keys(&rows), before);
    }

    fn hay_of(rows: &[NoteRow], cats: &BTreeMap<i64, String>) -> HashMap<i64, String> {
        rows.iter()
            .map(|r| {
                let cat = r.session_id().and_then(|id| cats.get(&id)).map_or("", String::as_str);
                (r.key(), row_haystack(r, cat))
            })
            .collect()
    }

    #[test]
    fn find_reads_the_note_and_the_conversation_and_wants_every_word() {
        let mut plain = note(1, "Tax thing", None);
        plain.preview = "the March return".into();
        let rows = join_rows(
            vec![plain, note(2, "", Some(9))],
            &[SessionSummary { id: 9, opening: "Thinking about Habits again".into(), ..Default::default() }],
        );
        let cats = BTreeMap::new();
        let hay = hay_of(&rows, &cats);
        // The list lowercases what is typed; the text it searches is lowercase.
        let words = |q: &str| q.to_lowercase().split_whitespace().map(str::to_string).collect::<Vec<_>>();
        assert_eq!(keys(&find_rows(rows.clone(), &hay, &words("march tax"), &cats, "")), vec![1]);
        assert_eq!(keys(&find_rows(rows.clone(), &hay, &words("HABITS"), &cats, "")), vec![2]);
        assert!(find_rows(rows.clone(), &hay, &words("march habits"), &cats, "").is_empty());
        assert_eq!(find_rows(rows.clone(), &hay, &[], &cats, "").len(), 2);
    }

    #[test]
    fn a_category_filter_keeps_only_chats_wearing_it() {
        let rows = join_rows(vec![note(1, "Plain", None), note(2, "Rest", Some(9))], &[chat(9, "Rest", 1)]);
        let mut cats = BTreeMap::new();
        cats.insert(9, "work".to_string());
        let hay = hay_of(&rows, &cats);
        assert_eq!(keys(&find_rows(rows.clone(), &hay, &[], &cats, "work")), vec![2]);
        assert!(find_rows(rows.clone(), &hay, &[], &cats, "play").is_empty());
        // The category is part of what a word finds, too.
        assert_eq!(keys(&find_rows(rows, &hay, &["work".to_string()], &cats, "")), vec![2]);
    }

    #[test]
    fn rows_fall_into_their_sections_by_their_conversation() {
        let mut waiting = chat(10, "Not read", 0);
        waiting.extract_state = "pending".into();
        let rows = join_rows(
            vec![note(1, "Plain", None), note(2, "Rest", Some(9)), note(3, "Not read", Some(10))],
            &[chat(9, "Rest", 1), waiting],
        );
        let mut repeats = BTreeMap::new();
        repeats.insert(9, 8);
        let s = sections(&rows, false, &repeats);
        assert_eq!(keys(&s.unread), vec![3]);
        assert_eq!(keys(&s.rest), vec![1, 2]);
        assert_eq!(keys(&s.repeats), vec![2]);
        // Set aside is one list.
        let s = sections(&rows, true, &repeats);
        assert!(s.unread.is_empty());
        assert_eq!(s.rest.len(), 3);
    }

    #[test]
    fn recent_is_the_chats_opened_lately_in_that_order() {
        let rows = join_rows(
            vec![note(1, "Plain", None), note(2, "a", Some(9)), note(3, "b", Some(10))],
            &[chat(9, "a", 1), chat(10, "b", 1)],
        );
        assert_eq!(keys(&recent_rows(&rows, &[10, 99, 9], 5, false)), vec![3, 2]);
        assert_eq!(keys(&recent_rows(&rows, &[10, 99, 9], 1, false)), vec![3]);
        assert!(recent_rows(&rows, &[10], 5, true).is_empty());
        assert!(recent_rows(&rows, &[10], 0, false).is_empty());
    }

    #[test]
    fn a_queued_reread_is_not_unread() {
        let waiting = |state: &str, turns: i64, digested: i64| SessionSummary {
            extract_state: state.into(),
            turn_count: turns,
            digested_turns: digested,
            ..Default::default()
        };
        assert!(is_unread(&waiting("pending", 2, 0)));
        assert!(!is_unread(&waiting("done", 2, 2)));
        let mut queued = waiting("pending", 2, 0);
        queued.reread_queued = true;
        assert!(!is_unread(&queued));
        // Read once, then carried on: the new part waits, the ideas stay.
        assert!(is_continued(&waiting("pending", 5, 3)));
        assert!(!is_continued(&waiting("pending", 3, 3)));
    }

    #[test]
    fn the_fresh_mark_is_taken_once_and_only_by_its_note() {
        mark_fresh(4);
        assert!(!take_fresh(5));
        assert!(take_fresh(4));
        assert!(!take_fresh(4));
    }

    #[test]
    fn actions_go_by_the_backends_names() {
        let names: Vec<_> =
            [AiAction::Continue, AiAction::Ask, AiAction::Reorganise, AiAction::Custom]
                .iter()
                .map(|a| a.as_str())
                .collect();
        assert_eq!(names, vec!["continue", "ask", "reorganise", "custom"]);
    }
}
