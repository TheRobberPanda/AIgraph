//! Making something out of a folder's conversations: the Make tab's commands,
//! the outputs it files, the book writer, and asking a folder questions.
//!
//! The other side of the app: everything else reads the transcripts down into
//! ideas, and this hands them across to a model whole. Nothing here is written
//! back into the record. Was `compose.ts`, `outputs.ts`, `book.ts`, `ask.ts`.

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::tauri::{call, invoke};

type R<T> = Result<T, String>;

/// What actually fitted into the context, so the screen can say so.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct Packed {
    pub conversations: i64,
    /// Left out entirely, oldest first, because the budget ran out.
    pub dropped: i64,
    /// Replies shortened to their first part.
    pub shortened: i64,
    pub characters: f64,
    /// Titles of the conversations actually included, newest first.
    pub titles: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct SelectableIdea {
    pub idea_id: i64,
    pub title: String,
}

/// A conversation and the ideas that came out of it, to tick or not.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Selectable {
    pub session_id: i64,
    pub title: String,
    pub started_at: String,
    /// `pending` or `extracting` means not read for ideas yet.
    pub extract_state: String,
    pub ideas: Vec<SelectableIdea>,
}

pub async fn compose_selectable(folder: Option<i64>) -> R<Vec<Selectable>> {
    invoke("compose_selectable", json!({ "folder": folder })).await
}

/// Narrow the context to what is ticked. Both lists empty means the whole
/// folder — the selector is for cutting down, not for having to opt in.
pub async fn compose_select(folder: Option<i64>, sessions: &[i64], ideas: &[i64]) -> R<Packed> {
    invoke("compose_select", json!({ "folder": folder, "sessions": sessions, "ideas": ideas })).await
}

/// Load a folder's conversations as context. Cheap; no model involved.
pub async fn compose_load(folder: Option<i64>) -> R<Packed> {
    invoke("compose_load", json!({ "folder": folder })).await
}

/// Throw away the exchange, keeping the loaded folder.
pub async fn compose_clear() -> R<()> {
    call("compose_clear").await
}

/// One file a Make answer asked to be written out, and where it went.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ExportedFile {
    pub path: String,
    pub format: String,
    /// The file's name on disk, extension included.
    pub name: String,
}

/// The answer, and the files its export command wrote.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ComposeReply {
    pub reply: String,
    #[serde(default)]
    pub exports: Vec<ExportedFile>,
    /// Why an export the model asked for did not land, if it did not.
    #[serde(default)]
    pub export_error: Option<String>,
}

/// Ask for something. Resolves with the whole answer and any files the
/// model's export line produced; tokens arrive on `COMPOSE_TOKEN` on the way.
pub async fn compose_send(instruction: &str) -> R<ComposeReply> {
    invoke("compose_send", json!({ "instruction": instruction })).await
}

/// A streamed piece of text, as `compose:token`, `ask:token` and
/// `ask:reasoning` carry it.
#[derive(Clone, Debug, Deserialize)]
pub struct Token {
    pub text: String,
}

pub const COMPOSE_TOKEN: &str = "compose:token";

/// Stop whatever the model is writing. Everything in flight, not one named
/// stream. What arrived before the stop is kept.
pub async fn stop_generation() -> R<()> {
    call("stop_generation").await
}

/// Write an answer out as plain text.
pub async fn save_text(path: &str, text: &str) -> R<String> {
    invoke("save_text", json!({ "path": path, "text": text })).await
}

/// Write an answer out in the shape it was asked for. The model wrote
/// markdown either way; turning it into a typeset page, a Word document or a
/// deck happens in the backend, from the same text.
pub async fn save_document(path: &str, text: &str, format: &str, title: &str) -> R<String> {
    invoke("save_document", json!({ "path": path, "text": text, "format": format, "title": title }))
        .await
}

// ── outputs ─────────────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct MakeOutputSource {
    pub session_id: i64,
    pub title: String,
    /// "active" | "archived" | "trashed" | "missing" — what has become of the
    /// conversation since this output was made from it.
    pub status: String,
    /// The bin entry to restore, when the conversation is in the trash.
    pub trash_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct MakeOutput {
    pub id: i64,
    pub folder_id: i64,
    pub title: String,
    /// Cut from the top of the text, not written about it.
    pub summary: String,
    pub content: String,
    pub format: String,
    pub prompt: String,
    pub sessions: Vec<MakeOutputSource>,
    /// Put out of the way without being thrown away.
    #[serde(default)]
    pub archived: bool,
    pub created_at: String,
    pub updated_at: String,
}

/// File a finished Make reply as an output, and get it back.
pub async fn compose_save_output(
    content: &str,
    format: &str,
    prompt: &str,
    folder: Option<i64>,
    sessions: &[i64],
) -> R<MakeOutput> {
    invoke(
        "compose_save_output",
        json!({ "content": content, "format": format, "prompt": prompt, "folder": folder, "sessions": sessions }),
    )
    .await
}

/// Everything a folder has been made into. `None` is all of them.
pub async fn list_make_outputs(folder: Option<i64>) -> R<Vec<MakeOutput>> {
    invoke("make_outputs", json!({ "folder": folder })).await
}

pub async fn get_make_output(id: i64) -> R<MakeOutput> {
    invoke("make_output", json!({ "id": id })).await
}

/// Write the text back after editing it by hand.
pub async fn update_make_output(id: i64, content: &str, title: Option<&str>) -> R<()> {
    invoke("update_make_output", json!({ "id": id, "content": content, "title": title })).await
}

/// Run one export command the model asked for, by hand, from a file's chat.
pub async fn export_composed(content: &str, format: &str, name: &str) -> R<ExportedFile> {
    invoke("export_composed", json!({ "content": content, "format": format, "name": name })).await
}

pub async fn delete_make_output(id: i64) -> R<()> {
    invoke("delete_make_output", json!({ "id": id })).await
}

/// Put an output out of the way, or bring it back.
pub async fn set_make_output_archived(id: i64, archived: bool) -> R<()> {
    invoke("set_make_output_archived", json!({ "id": id, "archived": archived })).await
}

/// What a revision came back with: the document, and any files it exported.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ReviseResult {
    pub output: MakeOutput,
    #[serde(default)]
    pub exports: Vec<ExportedFile>,
    #[serde(default)]
    pub export_error: Option<String>,
}

/// Ask for a revision. The thread is kept per output on the far side, so each
/// instruction builds on the one before.
pub async fn revise_make_output(id: i64, instruction: &str) -> R<ReviseResult> {
    invoke("compose_revise_output", json!({ "id": id, "instruction": instruction })).await
}

/// Forget the revision thread but keep the document.
pub async fn clear_output_thread(id: i64) -> R<()> {
    invoke("clear_output_thread", json!({ "id": id })).await
}

// ── the book writer (beta) ──────────────────────────────────────────────────
//
// An outline first, which the person edits, then one chapter per call — so no
// single reply has to hold the whole book.

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BookChapter {
    pub title: String,
    /// What the chapter argues — the outline's line for it.
    pub plan: String,
    /// Ideas the outline gave it.
    #[serde(default)]
    pub ideas: Vec<i64>,
    /// The written chapter, markdown. Empty until written.
    #[serde(default)]
    pub text: String,
    /// Written after the chapter, and what later chapters are given of it.
    #[serde(default)]
    pub summary: String,
    /// Ideas the chapter actually made use of.
    #[serde(default)]
    pub used: Vec<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BookProject {
    pub title: String,
    /// Under the title on the printed title page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
    /// Whose book it is, on the printed title page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// What the person wants the book to be, in their words.
    pub brief: String,
    pub language: String,
    pub chapters: Vec<BookChapter>,
}

/// Something the final check found: a chapter that drifted from its plan.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct BookNote {
    pub chapter: usize,
    pub note: String,
}

pub async fn book_project(folder: Option<i64>) -> R<BookProject> {
    invoke("book_project", json!({ "folder": folder })).await
}

pub async fn book_save(folder: Option<i64>, project: &BookProject) -> R<()> {
    invoke("book_save", json!({ "folder": folder, "project": project })).await
}

/// `ideas`: only these; `None` is the whole folder.
pub async fn book_outline(
    folder: Option<i64>,
    brief: &str,
    chapters: usize,
    ideas: Option<&[i64]>,
) -> R<BookProject> {
    invoke(
        "book_outline",
        json!({ "folder": folder, "brief": brief, "chapters": chapters, "ideas": ideas }),
    )
    .await
}

pub async fn book_write_chapter(
    folder: Option<i64>,
    index: usize,
    ideas: Option<&[i64]>,
) -> R<BookProject> {
    invoke("book_write_chapter", json!({ "folder": folder, "index": index, "ideas": ideas })).await
}

/// An idea in a thread, and how many conversations brought it up.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ThreadIdea {
    pub id: i64,
    pub title: String,
    pub mentions: i64,
}

/// A line of thought that keeps coming back: ideas mentioned in several
/// conversations, and mentioned together.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct IdeaThread {
    pub title: String,
    pub score: f64,
    pub ideas: Vec<ThreadIdea>,
    pub sessions: Vec<i64>,
}

pub async fn idea_threads(folder: Option<i64>) -> R<Vec<IdeaThread>> {
    invoke("idea_threads", json!({ "folder": folder })).await
}

pub async fn book_check(folder: Option<i64>) -> R<Vec<BookNote>> {
    invoke("book_check", json!({ "folder": folder })).await
}

/// `format` is "pdf" or "markdown".
pub async fn book_export(folder: Option<i64>, path: &str, format: &str) -> R<()> {
    invoke("book_export", json!({ "folder": folder, "path": path, "format": format })).await
}

/// A chapter as it is written, piece by piece.
#[derive(Clone, Debug, Deserialize)]
pub struct BookToken {
    pub index: usize,
    pub text: String,
}

pub const BOOK_TOKEN: &str = "book:token";

// ── asking a folder questions ───────────────────────────────────────────────
//
// The same material Make hands the model, but a question wants an answer to
// read, not a document to file. So it has its own conversation on the backend.

/// Load a folder for asking. `None` is every folder at once.
pub async fn ask_load(folder: Option<i64>) -> R<Packed> {
    invoke("ask_load", json!({ "folder": folder })).await
}

/// Forget the questions asked so far, keeping the folder loaded.
pub async fn ask_clear() -> R<()> {
    call("ask_clear").await
}

/// Ask one question. Resolves with the whole answer; tokens arrive on the way.
pub async fn ask_send(question: &str) -> R<String> {
    invoke("ask_send", json!({ "question": question })).await
}

pub const ASK_TOKEN: &str = "ask:token";
/// The model's scratchpad, never shown — only a sign that something is arriving.
pub const ASK_REASONING: &str = "ask:reasoning";
