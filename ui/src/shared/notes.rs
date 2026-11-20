//! Notes: the document editor's side of the backend. The types the backend
//! sends, one wrapper per command, and the small pure functions the editor
//! leans on — how a note is named in the list, how the list is searched, and
//! how plain text becomes the HTML a note's body is kept in.
//!
//! A body is a sanitised subset of HTML: the blocks `p`, `h1`, `h2`, `h3` and
//! `blockquote`, the inline `em`, `strong` and `br`, and `<span class="ai">`
//! around words a model wrote. The backend enforces it on save; the editor
//! writes and reads exactly that subset, so what goes out and what comes back
//! are the same page.

use serde::Deserialize;
use serde_json::json;

use crate::tauri::{call, invoke};

type R<T> = Result<T, String>;

/// Emitted after a note is created, saved, set aside or made from a
/// conversation.
pub const NOTES_CHANGED: &str = "notes:changed";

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
    invoke("archive_note", json!({ "noteId": note_id, "archived": archived })).await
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
