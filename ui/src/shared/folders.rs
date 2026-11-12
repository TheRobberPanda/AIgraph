//! Folders: where conversations are filed.

use serde::Deserialize;
use serde_json::json;

use crate::format::name_hash;
use crate::tauri::{call, invoke};

type R<T> = Result<T, String>;

/// Root always exists and cannot be removed — unsorted thinking lands here.
pub const ROOT_FOLDER: i64 = 1;

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Folder {
    pub id: i64,
    pub name: String,
    /// How many conversations are filed here.
    pub session_count: i64,
}

// A folder's colour and mark, from its name — so a folder looks the same
// everywhere without storing anything extra.
const FOLDER_COLORS: [&str; 8] =
    ["#e08659", "#7ead6f", "#9fb8d4", "#dba53f", "#c9899f", "#8fbfae", "#a396c4", "#c98d6b"];
const FOLDER_MARKS: [&str; 8] = ["◆", "●", "▲", "■", "★", "✦", "◇", "▬"];

pub fn folder_color(name: &str) -> &'static str {
    FOLDER_COLORS[name_hash(name) % FOLDER_COLORS.len()]
}

pub fn folder_mark(name: &str) -> &'static str {
    FOLDER_MARKS[name_hash(name) % FOLDER_MARKS.len()]
}

pub async fn list_folders() -> R<Vec<Folder>> {
    call("folders").await
}

pub async fn create_folder(name: &str) -> R<i64> {
    invoke("create_folder", json!({ "name": name })).await
}

pub async fn rename_folder(folder_id: i64, name: &str) -> R<()> {
    invoke("rename_folder", json!({ "folderId": folder_id, "name": name })).await
}

/// Remove a folder. Whatever was filed in it goes back to Root.
pub async fn delete_folder(folder_id: i64) -> R<()> {
    invoke("delete_folder", json!({ "folderId": folder_id })).await
}

/// Fold one folder into another: everything it holds moves across, then it is
/// gone. Nothing is destroyed.
pub async fn merge_folders(from: i64, into: i64) -> R<()> {
    invoke("merge_folders", json!({ "from": from, "into": into })).await
}

/// One folder folded into another, remembered for good so it can be undone.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct FolderMerge {
    pub id: i64,
    pub from_id: i64,
    pub from_name: String,
    pub into_id: i64,
    pub into_name: String,
    pub session_ids: Vec<i64>,
    pub output_ids: Vec<i64>,
    pub merged_at: String,
    pub undone_at: Option<String>,
}

/// Every folder merge ever made, newest first.
pub async fn folder_merges() -> R<Vec<FolderMerge>> {
    call("folder_merges").await
}

/// Take a merge apart. Resolves with the restored folder's id.
pub async fn unmerge_folders(merge_id: i64) -> R<i64> {
    invoke("unmerge_folders", json!({ "mergeId": merge_id })).await
}

/// Which folder the conversation being had now will be filed into.
pub async fn current_folder() -> R<i64> {
    call("current_folder").await
}

/// A folder holding ideas the live conversation recalled that `folder` does
/// not, and how many of them.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ForeignReference {
    pub folder_id: i64,
    pub name: String,
    pub count: i64,
}

/// Folders the live conversation points back at beyond the one it is about to
/// be filed into, most-referenced first.
pub async fn foreign_recall_folders(folder: i64) -> R<Vec<ForeignReference>> {
    invoke("foreign_recall_folders", json!({ "folder": folder })).await
}

pub async fn set_current_folder(folder_id: i64) -> R<()> {
    invoke("set_current_folder", json!({ "folderId": folder_id })).await
}

/// Move a conversation, and the ideas it produced, to another folder.
pub async fn move_session(session_id: i64, folder_id: i64) -> R<()> {
    invoke("move_session", json!({ "sessionId": session_id, "folderId": folder_id })).await
}
