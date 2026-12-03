//! Provider abstraction.
//!
//! Two traits, deliberately separate:
//!
//! - [`ChatProvider`] carries the user's conversation and nothing else.
//! - [`IdeaExtractor`] runs over an archived transcript, in its own context.
//!
//! They never share a context. See [`chat`](crate::chat) for why that matters.

pub mod anthropic;
pub mod cancel;
pub mod claude_cli;
pub mod detect;
pub mod embedded;
pub mod meter;
pub mod ollama;
pub mod openai_compat;
pub mod pulse;
pub mod types;
pub mod wire;

use async_trait::async_trait;
pub use types::*;

/// A command that opens no console window of its own.
///
/// The release app is a window program with no console, so Windows gives each
/// console program it starts a fresh one: a black window that flashes up, takes
/// the focus and stalls the machine while it is drawn. Anything the app starts
/// on Windows goes through here.
pub(crate) fn quiet_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// What a model that accepts documents is asked to do with one.
///
/// Plain transcription, not summary or extraction: the transcript is archived
/// and quoted from, so it has to be what the document says rather than the
/// model's reading of it. The ideas are drawn from this text afterwards by the
/// ordinary pipeline, which is why nothing here shapes an idea.
pub const DOCUMENT_READ_PROMPT: &str = "\
Transcribe this document's text, preserving its paragraphs and headings. \
Output only the text as it appears, in the document's own words — no summary, \
no commentary, and no preamble. If a passage is unreadable, leave it out \
rather than guessing at it.";

/// What a streamed chunk is.
///
/// Reasoning models emit their scratchpad on a separate channel. The two must
/// not be conflated: reasoning is the model thinking, not the model answering.
/// It is shown live so the user isn't staring at a frozen screen, then dropped —
/// it never enters the reply, the archived transcript, or extraction. The
/// diagram maps the user's thinking; the model's scratchpad has no place in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkKind {
    /// The actual reply.
    Content,
    /// Chain-of-thought. Display-only, never persisted.
    Reasoning,
}

/// A plain conversation with a model.
///
/// Note what [`ChatRequest`] does *not* have: tool definitions, or any slot for
/// app instructions beyond the one `system` string, which `chat::Conversation`
/// builds only from fixed constants. The purity rule is enforced by the type
/// and by `tests/chat_purity.rs`, not by reviewer discipline.
#[async_trait]
pub trait ChatProvider: Send + Sync {
    /// Stream a reply, handing each chunk to `on_chunk` as it arrives.
    ///
    /// The returned `String` is the reply alone — reasoning chunks are streamed
    /// to the callback for display but excluded from it.
    async fn chat_stream(
        &self,
        req: &ChatRequest,
        on_chunk: &(dyn for<'a> Fn(ChunkKind, &'a str) + Send + Sync),
    ) -> Result<String, LlmError>;

    fn model_id(&self) -> String;
}

/// Extraction and reconciliation. Runs against archived text, never live chat.
#[async_trait]
pub trait IdeaExtractor: Send + Sync {
    /// One call over a whole session. Returns raw, *unverified* ideas — the
    /// caller must run them through [`crate::extract::verify`] before trusting
    /// a single quote — plus notes on the conversation as a whole.
    async fn extract(
        &self,
        transcript: &str,
        known_tags: &[String],
    ) -> Result<crate::extract::prompt::Extracted, LlmError>;

    /// A general structured-JSON call, used by reconciliation to adjudicate
    /// whether two claims are the same thought.
    ///
    /// On this trait rather than its own because it shares every property that
    /// matters: reasoning disabled, temperature zero, schema-constrained, and —
    /// most importantly — a context with nothing of the user's chat in it.
    async fn judge(&self, prompt: &str, schema: serde_json::Value) -> Result<String, LlmError>;

    /// Read a document the app cannot decode itself — a PDF — through a model
    /// that accepts one, and hand back what it says as plain text.
    ///
    /// Refused by default. Most models here read text, and a server that has
    /// never heard of a document content block should say so rather than be
    /// sent one and fail in its own vocabulary. Providers with a real
    /// document path override this.
    async fn document_text(
        &self,
        filename: &str,
        media_type: &str,
        bytes: &[u8],
    ) -> Result<String, LlmError> {
        let _ = (filename, media_type, bytes);
        Err(LlmError::Unavailable(
            "this model does not read PDFs — turn the document into Markdown or plain text, \
             or choose a model that accepts PDFs"
                .into(),
        ))
    }

    fn model_id(&self) -> String;
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("transport: {0}")]
    Transport(String),
    #[error("provider unavailable: {0}")]
    Unavailable(String),
    #[error("model returned unparseable output: {0}")]
    BadOutput(String),
}
