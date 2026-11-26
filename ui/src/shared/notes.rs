//! Notes: the document editor's side of the backend. The types the backend
//! sends, one wrapper per command, and the small pure functions the editor
//! and the Notes list lean on — how a note is named in the list, how the list
//! is joined to the conversations behind it, sorted, searched and sectioned,
//! and how plain text becomes the HTML a note's body is kept in.
//!
//! A body is a sanitised subset of HTML: the blocks `p`, `h1`, `h2`, `h3` and
//! `blockquote`, the inline `em`, `strong` and `br`, `<span class="ai">` around
//! words a model wrote, and `<span class="chg-KIND" data-was="…">` around words
//! that replaced the writer's own and wait for them to accept or revert the
//! change. The backend enforces it on save; the editor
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
    /// Ratings were handed out in bulk, so an open note's own may have moved.
    Rated,
}

thread_local! {
    pub static NOTE_CHANGED: Bus<NoteChange> = const { Bus::new() };
    /// The notes the chat is talking about were set or cleared, so the chip
    /// above the composer reads them again.
    pub static CHAT_NOTES_CHANGED: Bus<()> = const { Bus::new() };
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
    /// Why the model rated it as it did; empty until it has.
    #[serde(default)]
    pub quality_why: String,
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

// ── what the model makes of the notes ───────────────────────────────────────
//
// None of this is written into a note. A reading, a style, a rating and a
// coined term are each shown for the writer to take or leave, or are marked as
// the model's own when they do go onto the page.

/// What a few notes seem to describe together: the larger thing the fragments
/// point at, where they seem to be heading, and what the writer might ask next.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Probe {
    #[serde(default)]
    pub thesis: String,
    #[serde(default)]
    pub conclusion: String,
    #[serde(default)]
    pub questions: Vec<String>,
}

/// One proposal for how a paragraph of the page should look. `para` counts the
/// page's blocks that have words in them, from nought; `block` is one of
/// "title", "heading", "quote" and "text"; `italic` names phrases inside it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct StyleHint {
    pub para: usize,
    #[serde(default)]
    pub block: String,
    #[serde(default)]
    pub italic: Vec<String>,
}

/// A word the writer's notes keep reaching for, with what they seem to mean by
/// it and the notes and words it was drawn from.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct TermProposal {
    pub term: String,
    #[serde(default)]
    pub definition: String,
    #[serde(default)]
    pub note_ids: Vec<i64>,
    #[serde(default)]
    pub quotes: Vec<String>,
}

/// What the notes seem to be about. One to twelve notes.
pub async fn note_probe(note_ids: &[i64]) -> R<Probe> {
    invoke("note_probe", json!({ "noteIds": note_ids })).await
}

/// Propose styles for a page. `paragraphs` are the plain texts of its blocks
/// that have words in them, in order; each hint's `para` indexes that list.
pub async fn note_styles(paragraphs: &[String]) -> R<Vec<StyleHint>> {
    invoke("note_styles", json!({ "paragraphs": paragraphs })).await
}

// ── the Editor: changes to a page's words ───────────────────────────────────

/// What a change to the words is for. Each has its own colour on the page
/// (`chg-fix`, `chg-clear`, `chg-tighten`, `chg-polish` in `styles/notes.css`);
/// yellow is the notebook's own and none of them uses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Fix,
    Clear,
    Tighten,
    Polish,
}

impl EditKind {
    pub const ALL: [EditKind; 4] = [EditKind::Fix, EditKind::Clear, EditKind::Tighten, EditKind::Polish];

    /// The backend's word for it, in any case; `None` for one it should not
    /// have sent.
    pub fn parse(name: &str) -> Option<EditKind> {
        let name = name.trim().to_lowercase();
        EditKind::ALL.into_iter().find(|k| k.name() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            EditKind::Fix => "fix",
            EditKind::Clear => "clear",
            EditKind::Tighten => "tighten",
            EditKind::Polish => "polish",
        }
    }

    /// The class a change of this kind wears on the page.
    pub fn class(self) -> &'static str {
        match self {
            EditKind::Fix => "chg-fix",
            EditKind::Clear => "chg-clear",
            EditKind::Tighten => "chg-tighten",
            EditKind::Polish => "chg-polish",
        }
    }

    /// The kind a class names, among others.
    pub fn from_class(class: &str) -> Option<EditKind> {
        EditKind::ALL.into_iter().find(|k| k.class() == class)
    }

    /// The i18n key of the kind's name.
    pub fn label_key(self) -> &'static str {
        match self {
            EditKind::Fix => "notes_edit_fix",
            EditKind::Clear => "notes_edit_clear",
            EditKind::Tighten => "notes_edit_tighten",
            EditKind::Polish => "notes_edit_polish",
        }
    }

    /// The i18n key of what the kind is for.
    pub fn tip_key(self) -> &'static str {
        match self {
            EditKind::Fix => "notes_edit_fix_tip",
            EditKind::Clear => "notes_edit_clear_tip",
            EditKind::Tighten => "notes_edit_tighten_tip",
            EditKind::Polish => "notes_edit_polish_tip",
        }
    }
}

/// What a tracked change keeps of the words it replaced, as an attribute of its
/// span. The backend reads this one and `class`, and no other.
pub const WAS_ATTR: &str = "data-was";

/// One proposed replacement, as the backend sends it. `para` counts the page's
/// blocks that have words in them, from nought, as for a style.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct EditHint {
    pub para: usize,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub was: String,
    #[serde(default)]
    pub now: String,
}

/// One row of the Editor's window: a phrase and what would stand in its place.
#[derive(Clone, Debug, PartialEq)]
pub struct EditRow {
    /// The row's place in the list, which is what the ticks are kept by.
    pub id: usize,
    pub para: usize,
    pub kind: EditKind,
    pub was: String,
    pub now: String,
}

/// The backend's hints as rows, in the order they came. A hint for a paragraph
/// the page does not have (the model counted wrong), of a kind not known, that
/// replaces a phrase the paragraph does not hold or with itself would each do
/// nothing, so they are left out, and so is a phrase that is already a row.
pub fn edit_rows(hints: &[EditHint], blocks: &[StyleBlock]) -> Vec<EditRow> {
    let mut rows: Vec<EditRow> = Vec::new();
    for hint in hints {
        let Some(block) = blocks.get(hint.para) else { continue };
        let Some(kind) = EditKind::parse(&hint.kind) else { continue };
        let (was, now) = (hint.was.trim(), hint.now.trim());
        if was.is_empty()
            || now.is_empty()
            || was == now
            || !block.text.contains(was)
            || rows.iter().any(|r| r.para == hint.para && r.was == was)
        {
            continue;
        }
        rows.push(EditRow {
            id: rows.len(),
            para: hint.para,
            kind,
            was: was.to_string(),
            now: now.to_string(),
        });
    }
    rows
}

/// Where `phrase` first stands in `text`, as the start and end the browser
/// counts in: UTF-16 units, not bytes.
pub fn utf16_span(text: &str, phrase: &str) -> Option<(u32, u32)> {
    let at = text.find(phrase)?;
    let start = u32::try_from(text[..at].encode_utf16().count()).ok()?;
    let len = u32::try_from(phrase.encode_utf16().count()).ok()?;
    Some((start, start + len))
}

/// Propose changes to the words of a page. `paragraphs` are the plain texts of
/// its blocks that have words in them, in order; each hint's `para` indexes that
/// list, and each `was` is in its paragraph word for word.
pub async fn note_edits(paragraphs: &[String]) -> R<Vec<EditHint>> {
    invoke("note_edits", json!({ "paragraphs": paragraphs })).await
}

/// Plainer wording for one paragraph of the page, as `tighten` hints whose `para`
/// is the `para` given. The model is shown this paragraph and no other, so a page
/// is simplified by one call for each paragraph, never by one call for the page.
pub async fn note_simplify(para: usize, paragraph: &str) -> R<Vec<EditHint>> {
    invoke("note_simplify", json!({ "para": para, "paragraph": paragraph })).await
}

/// How long an instruction to the model about a note may be; the backend
/// refuses longer (`MAX_INSTRUCTION_CHARS`).
pub const MAX_INSTRUCTION_CHARS: usize = 1_000;

/// Changes to the page as the writer asked, from the chat's edit mode:
/// `polish` hints over the same paragraphs `note_edits` takes, each phrase in
/// its paragraph word for word. Nothing is applied here.
pub async fn note_instruct(paragraphs: &[String], instruction: &str) -> R<Vec<EditHint>> {
    invoke("note_instruct", json!({ "paragraphs": paragraphs, "instruction": instruction })).await
}

/// Another replacement for the phrase of a change: `was` is the phrase as the
/// writer wrote it, `now` what stands there, `before` and `after` the page
/// round it.
pub async fn note_edit_other(
    kind: EditKind,
    was: &str,
    now: &str,
    before: &str,
    after: &str,
) -> R<String> {
    invoke(
        "note_edit_other",
        json!({ "kind": kind.name(), "was": was, "now": now, "before": before, "after": after }),
    )
    .await
}

/// Rate one note. The page has to be saved first: it is the stored body that
/// is read.
pub async fn rate_note(note_id: i64) -> R<NoteSummary> {
    invoke("rate_note", json!({ "noteId": note_id })).await
}

/// Rate the notes that have no rating, in `folder` or everywhere. Slow: it
/// reads each note. Returns how many it rated.
pub async fn rate_notes(folder: Option<i64>) -> R<usize> {
    let done = invoke("rate_notes", json!({ "folder": folder })).await;
    if done.is_ok() {
        NOTE_CHANGED.with(|b| b.emit(NoteChange::Rated));
    }
    done
}

/// Look across the notes for terms worth coining. Slow.
pub async fn coin_terms(folder: Option<i64>) -> R<Vec<TermProposal>> {
    invoke("coin_terms", json!({ "folder": folder })).await
}

/// Keep a proposed term as a definition, with one of the quotes that backs it.
pub async fn accept_term(
    term: &str,
    definition: &str,
    note_ids: &[i64],
    quote: Option<&str>,
) -> R<()> {
    invoke(
        "accept_term",
        json!({ "term": term, "definition": definition, "noteIds": note_ids, "quote": quote }),
    )
    .await
}

/// Ground the live chat in these notes; none clears it. The backend lets go of
/// them itself when a new conversation starts.
pub async fn set_chat_notes(note_ids: &[i64]) -> R<()> {
    let done = invoke("set_chat_notes", json!({ "noteIds": note_ids })).await;
    if done.is_ok() {
        CHAT_NOTES_CHANGED.with(|b| b.emit(()));
    }
    done
}

/// The notes the live chat is talking about now.
pub async fn chat_notes() -> R<Vec<NoteSummary>> {
    call("chat_notes").await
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

    /// The model's rating of the note, when it has given one. Only a note has
    /// one: a conversation with no note yet is not rated.
    pub fn quality(&self) -> Option<f64> {
        self.note.as_ref().and_then(|n| n.quality)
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

/// The words under a row's name: the opening of its note on one line, less
/// whatever the name has already said. An untitled note is named by its own
/// first words, and showing them twice would waste the line. A conversation
/// with no note has nothing to preview.
pub fn row_preview(row: &NoteRow, name: &str) -> String {
    let Some(note) = &row.note else { return String::new() };
    let text = note.preview.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut = name.ends_with('…');
    let said = name.trim_end_matches('…').trim_end();
    let rest = match text.strip_prefix(said) {
        // A clipped name can end mid-word; the rest of that word goes with it.
        Some(r) if !said.is_empty() && cut => r.trim_start_matches(char::is_alphanumeric),
        // Otherwise the name only counts as said when it ends where a word does,
        // so "A" does not eat the front of "Apple".
        Some(r) if !said.is_empty() && !r.starts_with(char::is_alphanumeric) => r,
        _ => text.as_str(),
    };
    rest.trim_start_matches(|c: char| c.is_whitespace() || ":–—-".contains(c)).to_string()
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
    /// The model's rating. Ascending is worst first.
    Quality,
}

/// Order `rows` by the rules, each `(metric, ascending)`. Rules stack: the
/// first decides, the next breaks its ties, and the newest row settles the
/// rest, so a list never jumps oldest-first. `age` turns a row's date into
/// milliseconds; it is handed in because reading a date needs the browser.
///
/// A note nobody has rated sorts after every rated one, whichever way the
/// quality rule points: "best first" must not open on notes that were never
/// judged, and "worst first" must not call them the worst.
pub fn sort_rows(rows: &mut [NoteRow], rules: &[(Metric, bool)], age: &dyn Fn(&NoteRow) -> f64) {
    if rules.is_empty() {
        return;
    }
    rows.sort_by(|a, b| {
        for &(m, asc) in rules {
            let ord = match m {
                Metric::Age => age(a).total_cmp(&age(b)),
                Metric::Ideas => a.ideas().cmp(&b.ideas()),
                Metric::Quality => match (a.quality(), b.quality()) {
                    (Some(x), Some(y)) => x.total_cmp(&y),
                    (None, None) => Ordering::Equal,
                    (Some(_), None) => return Ordering::Less,
                    (None, Some(_)) => return Ordering::Greater,
                },
            };
            if ord != Ordering::Equal {
                return if asc { ord } else { ord.reverse() };
            }
        }
        age(b).total_cmp(&age(a))
    });
}

/// How many of the newest notes "what is all this about?" reads together. The
/// backend takes up to a dozen.
pub const READING_NOTES: usize = 12;

/// The ids of the `keep` most recently edited notes that are not set aside,
/// newest first. Dates are the backend's own, which sort as text.
pub fn newest_note_ids(rows: &[NoteRow], keep: usize) -> Vec<i64> {
    let mut live: Vec<&NoteSummary> =
        rows.iter().filter(|r| !r.archived()).filter_map(|r| r.note.as_ref()).collect();
    live.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    live.into_iter().take(keep).map(|n| n.id).collect()
}

// ── ratings ─────────────────────────────────────────────────────────────────

/// A rating at or above this makes a note "strong": it is marked in the list.
pub const STRONG_QUALITY: f64 = 0.7;

pub fn is_strong(quality: Option<f64>) -> bool {
    quality.is_some_and(|q| q >= STRONG_QUALITY)
}

/// A rating, between nought and one, as the writer reads it: "7/10".
pub fn quality_score(quality: f64) -> String {
    let tenths = (quality * 10.0).round().clamp(0.0, 10.0) as u32;
    format!("{tenths}/10")
}

/// What a rating says when it is pointed at: the model's reason, led by the
/// word for "strong" when the note is. `strong` is that word, in the language
/// in use. A rating with no reason falls back on the score.
pub fn quality_tip(quality: f64, why: &str, strong: &str) -> String {
    let why = why.trim();
    match (is_strong(Some(quality)), why.is_empty()) {
        (true, true) => strong.to_string(),
        (true, false) => format!("{strong}: {why}"),
        (false, true) => quality_score(quality),
        (false, false) => why.to_string(),
    }
}

// ── styles ──────────────────────────────────────────────────────────────────

/// The four kinds of block the Styles window can ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StyleRole {
    Title,
    Heading,
    Quote,
    Text,
}

impl StyleRole {
    /// The model's word for it, in any case; `None` for a word it should not
    /// have used.
    pub fn parse(name: &str) -> Option<StyleRole> {
        match name.trim().to_lowercase().as_str() {
            "title" => Some(StyleRole::Title),
            "heading" => Some(StyleRole::Heading),
            "quote" => Some(StyleRole::Quote),
            "text" => Some(StyleRole::Text),
            _ => None,
        }
    }

    /// The tag the page keeps the block in, and the toolbar's `formatBlock`
    /// asks for: a title is the page's `h1`, a heading its `h2`.
    pub fn tag(self) -> &'static str {
        match self {
            StyleRole::Title => "h1",
            StyleRole::Heading => "h2",
            StyleRole::Quote => "blockquote",
            StyleRole::Text => "p",
        }
    }

    /// The role a tag already plays. A third-level heading is none of the four.
    pub fn of_tag(tag: &str) -> Option<StyleRole> {
        match tag.to_lowercase().as_str() {
            "h1" => Some(StyleRole::Title),
            "h2" => Some(StyleRole::Heading),
            "blockquote" => Some(StyleRole::Quote),
            "p" => Some(StyleRole::Text),
            _ => None,
        }
    }
}

/// One block of the page as the Styles window sees it: its words, and the role
/// it plays now.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleBlock {
    pub text: String,
    pub role: Option<StyleRole>,
}

/// One row of the Styles window: a paragraph, and what is proposed for it.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleRow {
    pub para: usize,
    /// The paragraph's opening, to know it by.
    pub excerpt: String,
    /// The role proposed, when it is not the one the block has already.
    pub role: Option<StyleRole>,
    /// Phrases to set in italics; every one is in the paragraph's words.
    pub italic: Vec<String>,
}

/// How many characters of a paragraph stand for it in the Styles window.
const EXCERPT_CHARS: usize = 60;

/// The model's hints as rows, one per paragraph, in page order. A hint for a
/// paragraph the page does not have (the model counted wrong), a role that
/// is already the block's, and a phrase the paragraph does not hold would each
/// do nothing, so they are left out; a paragraph left with nothing to change
/// is not a row. Two hints for one paragraph are one row, the later role
/// winning.
pub fn style_rows(hints: &[StyleHint], blocks: &[StyleBlock]) -> Vec<StyleRow> {
    let mut by_para: BTreeMap<usize, (Option<StyleRole>, Vec<String>)> = BTreeMap::new();
    for hint in hints {
        let Some(block) = blocks.get(hint.para) else { continue };
        let entry = by_para.entry(hint.para).or_default();
        if let Some(role) = StyleRole::parse(&hint.block) {
            entry.0 = Some(role);
        }
        for phrase in &hint.italic {
            let phrase = phrase.trim();
            if !phrase.is_empty()
                && block.text.contains(phrase)
                && !entry.1.iter().any(|p| p == phrase)
            {
                entry.1.push(phrase.to_string());
            }
        }
    }
    by_para
        .into_iter()
        .filter_map(|(para, (role, italic))| {
            let block = &blocks[para];
            let role = role.filter(|r| Some(*r) != block.role);
            if role.is_none() && italic.is_empty() {
                return None;
            }
            let opening = block.text.split_whitespace().collect::<Vec<_>>().join(" ");
            Some(StyleRow { para, excerpt: clip(&opening, EXCERPT_CHARS), role, italic })
        })
        .collect()
}

/// What a proposal was drawn from: the titles of its notes, in the order the
/// model named them. A note that is not in `notes` (set aside since, or in
/// another folder) is left out rather than shown as a number.
pub fn note_titles(ids: &[i64], notes: &[NoteSummary], untitled: &str) -> Vec<(i64, String)> {
    let mut out: Vec<(i64, String)> = Vec::new();
    for id in ids {
        if out.iter().any(|(seen, _)| seen == id) {
            continue;
        }
        if let Some(n) = notes.iter().find(|n| n.id == *id) {
            out.push((*id, note_label(&n.title, &n.preview, untitled)));
        }
    }
    out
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
            quality_why: String::new(),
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

    fn edit(para: usize, kind: &str, was: &str, now: &str) -> EditHint {
        EditHint { para, kind: kind.into(), was: was.into(), now: now.into() }
    }

    #[test]
    fn the_four_kinds_are_named_and_classed_once_each() {
        for k in EditKind::ALL {
            assert_eq!(EditKind::parse(k.name()), Some(k));
            assert_eq!(EditKind::from_class(k.class()), Some(k));
            assert_eq!(k.class(), format!("chg-{}", k.name()));
        }
        assert_eq!(EditKind::parse(" Clear "), Some(EditKind::Clear));
        assert_eq!(EditKind::parse("style"), None);
        assert_eq!(EditKind::from_class("ai"), None);
        assert_eq!(EditKind::from_class("chg-yellow"), None);
    }

    #[test]
    fn a_hint_that_would_do_nothing_is_not_a_row() {
        let page = [
            block("i think rest is kinda part of the work", StyleRole::Text),
            block("Other words here", StyleRole::Text),
        ];
        let rows = edit_rows(
            &[
                edit(0, "fix", "i think", "I think"),
                edit(0, "clear", "kinda part", "part"),
                edit(0, "fix", "i think", "I believe"),
                edit(0, "nonsense", "rest", "sleep"),
                edit(0, "fix", "not here", "x"),
                edit(0, "fix", "rest", "rest"),
                edit(0, "fix", "rest", " "),
                edit(5, "fix", "rest", "sleep"),
                edit(1, "polish", "Other words", "Further words"),
            ],
            &page,
        );
        let seen: Vec<(usize, EditKind, &str)> =
            rows.iter().map(|r| (r.para, r.kind, r.was.as_str())).collect();
        assert_eq!(
            seen,
            vec![
                (0, EditKind::Fix, "i think"),
                (0, EditKind::Clear, "kinda part"),
                (1, EditKind::Polish, "Other words"),
            ]
        );
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![0, 1, 2]);
    }

    #[test]
    fn a_phrase_is_placed_in_the_units_the_browser_counts_in() {
        assert_eq!(utf16_span("a kinda b", "kinda"), Some((2, 7)));
        // One UTF-16 unit each for the accented letters, two for the emoji.
        assert_eq!(utf16_span("żółć 😀 kinda", "kinda"), Some((8, 13)));
        assert_eq!(utf16_span("abc", "d"), None);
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
    fn a_preview_is_the_note_less_what_its_name_said() {
        let row = |title: &str, preview: &str| NoteRow { note: Some(summary(title, preview)), session: None };
        // A title the page does not repeat leaves the page whole, on one line.
        assert_eq!(row_preview(&row("On rest", "Rest is\n part of work"), "On rest"), "Rest is part of work");
        // An untitled note is named by its opening; the preview carries on from there.
        let long = "I keep thinking that rest is part of the work, not a break from it";
        assert_eq!(
            row_preview(&row("", long), "I keep thinking that rest is part of the…"),
            "work, not a break from it"
        );
        // A name cut mid-word takes the rest of that word with it.
        assert_eq!(row_preview(&row("", "Thinking about rest"), "Thinkin…"), "about rest");
        // A name is only said where a word ends: "A" does not eat "Apple".
        assert_eq!(row_preview(&row("A", "Apple pie"), "A"), "Apple pie");
        // A title repeated as the page's first line, with a dash after it.
        assert_eq!(row_preview(&row("Habits", "Habits — small, daily"), "Habits"), "small, daily");
        // No note, nothing to preview.
        let chat_only = NoteRow { note: None, session: Some(SessionSummary::default()) };
        assert_eq!(row_preview(&chat_only, "Habits"), "");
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

    fn rated(id: i64, quality: Option<f64>) -> NoteSummary {
        NoteSummary { quality, ..note(id, "", None) }
    }

    #[test]
    fn a_rating_of_seven_tenths_is_strong_and_nothing_below_it_is() {
        assert!(is_strong(Some(0.7)));
        assert!(is_strong(Some(0.82)));
        assert!(!is_strong(Some(0.69)));
        assert!(!is_strong(None));
    }

    #[test]
    fn a_rating_reads_as_a_score_out_of_ten() {
        assert_eq!(quality_score(0.82), "8/10");
        assert_eq!(quality_score(0.4), "4/10");
        assert_eq!(quality_score(0.0), "0/10");
        // A model that overshoots is held to the scale.
        assert_eq!(quality_score(1.3), "10/10");
        assert_eq!(quality_score(-0.2), "0/10");
    }

    #[test]
    fn the_tip_gives_the_reason_and_names_strength() {
        assert_eq!(quality_tip(0.82, " Clear claims. ", "Strong"), "Strong: Clear claims.");
        assert_eq!(quality_tip(0.82, "", "Strong"), "Strong");
        assert_eq!(quality_tip(0.4, "Mostly a list.", "Strong"), "Mostly a list.");
        assert_eq!(quality_tip(0.4, "  ", "Strong"), "4/10");
    }

    #[test]
    fn an_older_backend_that_sends_no_reason_still_reads() {
        let sent = r#"{"id":1,"folder_id":1,"title":"a","preview":"","source_session_id":null,
            "quality":0.5,"words":2,"archived":false,"updated_at":""}"#;
        let note: NoteSummary = serde_json::from_str(sent).unwrap();
        assert_eq!(note.quality_why, "");
        let hint: StyleHint = serde_json::from_str(r#"{"para":2,"block":"quote"}"#).unwrap();
        assert!(hint.italic.is_empty());
    }

    fn rated_rows(list: Vec<NoteSummary>) -> Vec<NoteRow> {
        join_rows(list, &[])
    }

    #[test]
    fn quality_sorts_best_or_worst_first_with_unrated_notes_always_last() {
        let mut rows = rated_rows(vec![
            rated(1, None),
            rated(2, Some(0.4)),
            rated(3, Some(0.9)),
            rated(4, Some(0.4)),
            rated(5, None),
        ]);
        sort_rows(&mut rows, &[(Metric::Quality, false)], &day);
        // Best first; the two 0.4s by newest; the unrated last, newest first.
        assert_eq!(keys(&rows), vec![3, 4, 2, 5, 1]);
        sort_rows(&mut rows, &[(Metric::Quality, true)], &day);
        assert_eq!(keys(&rows), vec![4, 2, 3, 5, 1]);
    }

    #[test]
    fn quality_stacks_under_another_rule() {
        let mut rows = join_rows(
            vec![
                NoteSummary { quality: Some(0.9), ..note(1, "", Some(1)) },
                NoteSummary { quality: Some(0.2), ..note(2, "", Some(2)) },
                NoteSummary { quality: Some(0.5), ..note(3, "", Some(3)) },
            ],
            &[chat(1, "a", 2), chat(2, "b", 2), chat(3, "c", 5)],
        );
        sort_rows(&mut rows, &[(Metric::Ideas, false), (Metric::Quality, false)], &day);
        // Three ideas first, then the tie on two ideas goes to the better note.
        assert_eq!(keys(&rows), vec![3, 1, 2]);
    }

    #[test]
    fn the_newest_dozen_leave_out_what_is_set_aside() {
        let mut aside = note(3, "Old", None);
        aside.archived = true;
        let rows = rated_rows(vec![note(1, "a", None), note(9, "b", None), aside, note(5, "c", None)]);
        assert_eq!(newest_note_ids(&rows, 12), vec![9, 5, 1]);
        assert_eq!(newest_note_ids(&rows, 2), vec![9, 5]);
        assert!(newest_note_ids(&[], 12).is_empty());
    }

    #[test]
    fn a_proposal_is_drawn_from_titles_in_the_order_named_without_repeats() {
        let notes = vec![note(1, "On rest", None), note(2, "", None), note(3, "Habits", None)];
        let named = note_titles(&[3, 1, 3, 99], &notes, "Untitled note");
        assert_eq!(named, vec![(3, "Habits".to_string()), (1, "On rest".to_string())]);
        // A note with no title is named by its opening, or by nothing.
        assert_eq!(note_titles(&[2], &notes, "Untitled note")[0].1, "Untitled note");
    }

    #[test]
    fn roles_go_by_the_models_words_and_the_pages_tags() {
        assert_eq!(StyleRole::parse(" Quote "), Some(StyleRole::Quote));
        assert_eq!(StyleRole::parse("subtitle"), None);
        assert_eq!(StyleRole::Title.tag(), "h1");
        assert_eq!(StyleRole::Heading.tag(), "h2");
        assert_eq!(StyleRole::of_tag("BLOCKQUOTE"), Some(StyleRole::Quote));
        assert_eq!(StyleRole::of_tag("h3"), None);
    }

    fn block(text: &str, role: StyleRole) -> StyleBlock {
        StyleBlock { text: text.into(), role: Some(role) }
    }

    fn hint(para: usize, role: &str, italic: &[&str]) -> StyleHint {
        StyleHint { para, block: role.into(), italic: italic.iter().map(|s| s.to_string()).collect() }
    }

    #[test]
    fn hints_become_rows_in_page_order_one_per_paragraph() {
        let blocks = vec![
            block("On rest", StyleRole::Text),
            block("Rest is part of the work, not a break from it.", StyleRole::Text),
            block("Plan the rest days.", StyleRole::Text),
        ];
        let rows = style_rows(
            &[hint(2, "quote", &[]), hint(1, "text", &["not a break"]), hint(0, "title", &[]), hint(2, "heading", &[])],
            &blocks,
        );
        assert_eq!(rows.iter().map(|r| r.para).collect::<Vec<_>>(), vec![0, 1, 2]);
        assert_eq!(rows[0].role, Some(StyleRole::Title));
        // Already text: the role is not a change, the phrase is.
        assert_eq!((rows[1].role, rows[1].italic.clone()), (None, vec!["not a break".to_string()]));
        // The later of two hints for a paragraph wins.
        assert_eq!(rows[2].role, Some(StyleRole::Heading));
    }

    #[test]
    fn a_hint_that_could_change_nothing_is_not_a_row() {
        let blocks = vec![block("On rest", StyleRole::Heading), block("Some words here.", StyleRole::Text)];
        let rows = style_rows(
            &[
                // Already a heading.
                hint(0, "heading", &[]),
                // A phrase the paragraph does not hold, and a made-up role.
                hint(1, "banner", &["words elsewhere", "  "]),
                // A paragraph the page does not have.
                hint(7, "title", &["x"]),
            ],
            &blocks,
        );
        assert!(rows.is_empty());
        assert!(style_rows(&[], &blocks).is_empty());
    }

    #[test]
    fn a_phrase_is_listed_once_and_the_row_is_named_by_the_paragraphs_opening() {
        let long = "word ".repeat(30);
        let blocks = vec![block(&format!("  {long}"), StyleRole::Text)];
        let rows = style_rows(&[hint(0, "text", &["word word", "word word"])], &blocks);
        assert_eq!(rows[0].italic, vec!["word word".to_string()]);
        assert!(rows[0].excerpt.ends_with('…'));
        assert!(rows[0].excerpt.starts_with("word word"));
        assert!(rows[0].excerpt.chars().count() <= EXCERPT_CHARS + 1);
    }
}
