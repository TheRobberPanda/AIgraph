//! The map as the backend sends it.

use serde::Deserialize;
use serde_json::json;

use crate::tauri::invoke;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct GraphNode {
    pub id: String,
    /// "conversation" | "idea" | "bridge" | "main". A conversation is a sun, an
    /// idea a planet, and a bridge the statement that let two ideas disagree and
    /// both stand — it sits between them. A main idea is a larger idea that
    /// others point at: its `weight` is how many sparked it, plus one.
    pub kind: String,
    pub label: String,
    pub weight: f64,
    pub session_id: Option<i64>,
    /// An idea's id. None for conversations and bridges.
    pub idea_id: Option<i64>,
    /// Retained in the node shape; the app no longer draws answers.
    #[serde(default)]
    pub answer_id: Option<i64>,
    /// Bridges only: the two ideas whose contradiction this statement settled.
    #[serde(default)]
    pub between: Option<(i64, i64)>,
    /// The idea's tag. Empty for conversations.
    #[serde(default)]
    pub tag: String,
    /// When a conversation happened. Empty for ideas.
    #[serde(default)]
    pub date: String,
    /// Supported by more than one conversation — these connect the map.
    #[serde(default)]
    pub shared: bool,
    /// Rewritten in the last few minutes.
    #[serde(default)]
    pub just_revised: bool,
    /// Conversations only: brought in from outside rather than lived here.
    #[serde(default)]
    pub imported: bool,
    /// How strong the model rated an idea, between nought and one. `None` if
    /// unrated, and for everything that is not an idea.
    #[serde(default)]
    pub quality: Option<f64>,
    /// Conversations only: the note this is the log of, when the "conversation"
    /// is a note's source session. Its menu opens the note.
    #[serde(default)]
    pub note_id: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct GraphEdge {
    /// The stored link this came from, where there is one. Structural edges
    /// are computed rather than stored, so they have none.
    #[serde(default)]
    pub id: Option<i64>,
    pub source: String,
    pub target: String,
    /// "from" | "related" | "recall" | "contradicts" | "walkback" | "tag" |
    /// "bridges" | "holds". A "holds" edge runs from a spark (source) to the
    /// main idea it sits under (target).
    pub kind: String,
    pub weight: f64,
    /// Why the two relate, where reconciliation said so.
    #[serde(default)]
    pub reasoning: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct GraphData {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
}

/// The map for one folder, or every folder when `None`.
pub async fn load_graph(folder: Option<i64>) -> Result<GraphData, String> {
    invoke("graph", json!({ "folder": folder })).await
}
