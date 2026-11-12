//! Short warnings the app raises on its own, and the import intake that
//! raises most of them. Was `notice.ts` and `intake.ts`.

use std::cell::RefCell;

use serde::Deserialize;
use serde_json::json;

use crate::local::{now_iso, Bus};
use crate::shared::chat::wants_reasoning;
use crate::shared::helper::{nudge, record_undo};
use crate::shared::imports::remember_import;
use crate::shared::settings::{get_settings, save_settings};
use crate::tauri::{invoke, listen, pick_paths, pick_save};

#[derive(Clone, Debug, PartialEq)]
pub struct NoticeDetail {
    pub text: String,
    pub sticky: bool,
}

thread_local! {
    pub static NOTICE: Bus<NoticeDetail> = const { Bus::new() };
    pub static INTAKE: Bus<IntakeState> = const { Bus::new() };
    static INTAKE_STATE: RefCell<IntakeState> = RefCell::new(IntakeState::default());
}

/// A short warning that shows and fades on its own. For things the app did on
/// someone's behalf that they should know about but do not need to act on.
pub fn notify(text: impl Into<String>) {
    NOTICE.with(|b| b.emit(NoticeDetail { text: text.into(), sticky: false }));
}

/// A warning that stays until it is clicked away. For something that went
/// wrong and will not fix itself by being retried.
pub fn warn(text: impl Into<String>) {
    NOTICE.with(|b| b.emit(NoticeDetail { text: text.into(), sticky: true }));
}

pub const REASONING_TURNED_ON: &str =
    "This model only answers with reasoning on, so reasoning was turned on.";

/// The backend's wording when a provider refuses a transcript outright
/// (`explain_opaque_refusal` in openai_compat.rs). Matched to raise `warn`.
pub const CONTENT_REFUSED: &str = "refused this conversation's text";

/// Turn reasoning on when a model refused to answer without it. Returns
/// whether it was that refusal and the switch is now on, so the caller can ask
/// again.
pub async fn enable_reasoning_for(error: &str) -> bool {
    if !wants_reasoning(error) {
        return false;
    }
    let Ok(mut current) = get_settings().await else { return false };
    if current.reasoning {
        return false;
    }
    current.reasoning = true;
    current.reasoning_auto = true;
    if save_settings(&current).await.is_err() {
        return false;
    }
    notify(REASONING_TURNED_ON);
    true
}

// ── import intake ───────────────────────────────────────────────────────────

/// What a set of dropped paths turned out to hold.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct IntakeSummary {
    pub total: i64,
    pub origins: Vec<(String, i64)>,
    pub skipped: i64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct IntakeReport {
    pub imported: i64,
    pub duplicates: i64,
    pub failed: i64,
    pub skipped: i64,
    pub origins: Vec<(String, i64)>,
    /// Every conversation this import filed, so the batch can be moved as one.
    #[serde(default)]
    pub session_ids: Vec<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct IntakeProgress {
    pub done: i64,
    pub total: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IntakeState {
    /// Something is being dragged over the window.
    pub hovering: bool,
    /// What the hovered paths hold, once the scan comes back.
    pub preview: Option<IntakeSummary>,
    /// An import running: how far along.
    pub progress: Option<IntakeProgress>,
    /// The import that just finished, offered a folder of its own.
    pub just_imported: Option<String>,
}

fn origin_name(origin: &str) -> &str {
    match origin {
        "chatgpt" => "ChatGPT",
        "claude.ai" => "Claude.ai",
        "claude" => "Claude Code",
        "gemini" => "Gemini",
        "obsidian" => "Obsidian",
        "drive" => "Google Drive",
        "file" => "files",
        other => other,
    }
}

pub fn describe_origins(origins: &[(String, i64)]) -> String {
    origins.iter().map(|(o, n)| format!("{n} from {}", origin_name(o))).collect::<Vec<_>>().join(", ")
}

pub fn intake_state() -> IntakeState {
    INTAKE_STATE.with(|s| s.borrow().clone())
}

pub fn set_intake(change: impl FnOnce(&mut IntakeState)) {
    let now = INTAKE_STATE.with(|s| {
        let mut s = s.borrow_mut();
        change(&mut s);
        s.clone()
    });
    INTAKE.with(|b| b.emit(now));
}

pub async fn scan_import(paths: &[String]) -> Result<IntakeSummary, String> {
    invoke("scan_import", json!({ "paths": paths })).await
}

/// Import whatever these paths are — files, folders, vaults, export zips —
/// and say what came of it. Only one import runs at a time.
pub async fn import_paths(paths: Vec<String>) {
    if paths.is_empty() || intake_state().progress.is_some() {
        return;
    }
    set_intake(|s| s.progress = Some(IntakeProgress { done: 0, total: 0 }));
    let progress = listen("intake:progress", |p: IntakeProgress| {
        set_intake(|s| s.progress = Some(p));
    })
    .await;
    match invoke::<IntakeReport>("import_paths", json!({ "paths": paths })).await {
        Ok(r) => {
            let mut parts = Vec::new();
            if r.imported > 0 {
                parts.push(format!("Imported {} ({})", r.imported, describe_origins(&r.origins)));
            }
            if r.duplicates > 0 {
                parts.push(format!("{} already here", r.duplicates));
            }
            if r.failed > 0 {
                parts.push(format!("{} could not be read", r.failed));
            }
            if r.imported == 0 && r.duplicates == 0 {
                warn("Nothing in that could be imported.");
            } else {
                notify(format!("{}. They wait in Read.", parts.join(" · ")));
            }
            if let Some(batch) = remember_import(&describe_origins(&r.origins), r.session_ids) {
                set_intake(|s| s.just_imported = Some(batch.id.clone()));
                let n = batch.session_ids.len();
                record_undo(
                    &format!("Import of {}", batch.what),
                    vec![json!({ "do": "delete_conversations", "session_ids": batch.session_ids })],
                );
                if n >= 3 {
                    // "12 from ChatGPT, 3 from files" -> "ChatGPT".
                    let first = batch.what.split(',').next().unwrap_or("");
                    let name = first
                        .trim_start_matches(|c: char| c.is_ascii_digit())
                        .trim_start()
                        .strip_prefix("from")
                        .map_or(first, str::trim_start)
                        .trim();
                    let name = if name.is_empty() { "Imported" } else { name };
                    nudge(
                        &format!(
                            "That was {n} conversations ({}), all dropped into the folder you're in. Do you need a hand moving them into their own folder?",
                            batch.what
                        ),
                        vec![json!({ "do": "move_import", "batch_id": batch.id, "new_folder": name })],
                        None,
                    );
                }
            }
        }
        Err(e) => warn(format!("Import failed: {e}")),
    }
    drop(progress);
    set_intake(|s| s.progress = None);
}

/// The import button: pick files (zips included) and import them.
pub async fn pick_and_import(folder: bool) {
    let title = if folder {
        "Choose folders or a vault to import"
    } else {
        "Choose files or export zips to import"
    };
    let picked = pick_paths(json!({ "multiple": true, "directory": folder, "title": title })).await;
    if !picked.is_empty() {
        import_paths(picked).await;
    }
}

/// Everything out, as one zip.
pub async fn pick_and_export() {
    let date: String = now_iso().chars().take(10).collect();
    let Some(path) = pick_save(json!({
        "title": "Export everything",
        "defaultPath": format!("aigraph-export-{date}.zip"),
        "filters": [{ "name": "Zip", "extensions": ["zip"] }],
    }))
    .await
    else {
        return;
    };
    match invoke::<i64>("export_everything", json!({ "path": path })).await {
        Ok(n) => notify(format!(
            "Exported {n} conversation{} and every idea.",
            if n == 1 { "" } else { "s" }
        )),
        Err(e) => warn(format!("Export failed: {e}")),
    }
}
