use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
}

/// The complete outgoing chat payload.
///
/// No `tools` field and no `instructions` field. `system` is the one deliberate
/// slot — see `chat::style` — and it is only ever built from fixed constants
/// chosen by the person's settings, never from the user's words or from
/// extraction. What recall or attached notes add rides on the latest message,
/// not here.
#[derive(Debug, Clone, Serialize)]
pub struct ChatRequest {
    pub model: String,
    pub messages: Vec<Message>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    /// Whether the model may think out loud first. Off means the answer starts
    /// arriving immediately rather than after a page of deliberation nobody
    /// reads.
    #[serde(default)]
    pub reasoning: bool,
}

/// One idea as the model reported it — before verification.
///
/// `quote` is a claim by the model that this text appears verbatim in the
/// transcript. It is not trusted until [`crate::extract::verify`] locates it by
/// exact string search. Deliberately no offset fields: models are unreliable at
/// reporting them, so we never give ourselves the option of believing one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawIdea {
    pub claim: String,
    /// A short, glanceable name for this idea, written from what it means in
    /// context rather than sliced out of the claim's own wording.
    #[serde(default)]
    pub title: String,
    pub quote: String,
    /// Why this passage yields this claim. Shown on hover in a conversation's
    /// deep dive, so the extraction is inspectable rather than magic.
    ///
    /// Asked for while the model is already reading the passage — it cannot be
    /// reconstructed afterwards without a second, worse-informed call.
    #[serde(default)]
    pub reasoning: String,
    /// A short label for what this idea is *about* — "moral philosophy",
    /// "latency", "my sister". Groups the map by subject rather than by which
    /// conversation happened to produce it. May span several words.
    #[serde(default)]
    pub tag: String,
}
