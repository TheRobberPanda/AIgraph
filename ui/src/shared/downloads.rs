//! Every download the app has going, as the backend lists them: command
//! wrappers and the event the list arrives on. The backend half is
//! `src-tauri/src/downloads.rs`.
//!
//! The older per-kind progress channels (`model:download`, `speech:download`,
//! `voice:download`, `server:download`) still exist and still drive the
//! progress bar beside the thing that asked for the file. This list is the one
//! place all of them can be seen, held and stopped.

use serde::Deserialize;
use serde_json::json;

use crate::tauri::{call, invoke};

type R<T> = Result<T, String>;

/// Sent with the whole list each time it changes.
pub const DOWNLOADS_CHANGED: &str = "downloads:changed";

/// What the backend says to whoever was waiting for a file the person
/// cancelled. Matched by text because it crosses the command boundary as an
/// error string.
const CANCELLED: &str = "download cancelled";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadState {
    Running,
    Paused,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct DownloadItem {
    /// Names the row: where the finished file will be.
    pub id: String,
    pub what: String,
    pub received: f64,
    /// Zero when not known.
    pub total: f64,
    pub state: DownloadState,
    #[serde(default)]
    pub error: Option<String>,
}

pub async fn list_downloads() -> R<Vec<DownloadItem>> {
    call("list_downloads").await
}

pub async fn pause_download(id: &str) -> R<()> {
    invoke("pause_download", json!({ "id": id })).await
}

pub async fn resume_download(id: &str) -> R<()> {
    invoke("resume_download", json!({ "id": id })).await
}

pub async fn cancel_download(id: &str) -> R<()> {
    invoke("cancel_download", json!({ "id": id })).await
}

/// Whether an error from a download command is only the person's own cancel,
/// which wants no error line.
pub fn is_cancelled(error: &str) -> bool {
    error.contains(CANCELLED)
}

/// How far along, 0 to 1, or `None` when the size is not known.
pub fn share(item: &DownloadItem) -> Option<f64> {
    (item.total > 0.0).then(|| (item.received / item.total).clamp(0.0, 1.0))
}

/// Bytes in the unit that reads best: "412 MB", "1.20 GB".
pub fn size_label(bytes: f64) -> String {
    if bytes >= 1e9 {
        format!("{:.2} GB", bytes / 1e9)
    } else {
        format!("{:.0} MB", bytes / 1e6)
    }
}

/// Of the downloads that are still moving or waiting, how many. A failed one
/// has stopped, so it does not count towards the badge.
pub fn active(items: &[DownloadItem]) -> usize {
    items.iter().filter(|i| i.state != DownloadState::Failed).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(received: f64, total: f64, state: DownloadState) -> DownloadItem {
        DownloadItem { id: "x".into(), what: "x".into(), received, total, state, error: None }
    }

    #[test]
    fn share_is_none_without_a_size_and_never_passes_one() {
        assert_eq!(share(&item(5.0, 0.0, DownloadState::Running)), None);
        assert_eq!(share(&item(50.0, 200.0, DownloadState::Running)), Some(0.25));
        assert_eq!(share(&item(300.0, 200.0, DownloadState::Running)), Some(1.0));
    }

    #[test]
    fn sizes_read_in_megabytes_until_they_are_gigabytes() {
        assert_eq!(size_label(412_000_000.0), "412 MB");
        assert_eq!(size_label(1_200_000_000.0), "1.20 GB");
    }

    #[test]
    fn a_failed_download_is_not_counted_as_active() {
        let items = [
            item(1.0, 2.0, DownloadState::Running),
            item(1.0, 2.0, DownloadState::Paused),
            item(1.0, 2.0, DownloadState::Failed),
        ];
        assert_eq!(active(&items), 2);
    }

    #[test]
    fn the_cancel_text_is_recognised_inside_a_longer_message() {
        assert!(is_cancelled("download cancelled"));
        assert!(is_cancelled("Error: download cancelled"));
        assert!(!is_cancelled("network: connection reset"));
    }

    #[test]
    fn the_backend_list_deserialises() {
        let json = r#"[{"id":"a","what":"a.gguf","received":1,"total":2,"state":"paused","error":null},
                       {"id":"b","what":"b","received":0,"total":0,"state":"failed","error":"network: gone"}]"#;
        let items: Vec<DownloadItem> = serde_json::from_str(json).unwrap();
        assert_eq!(items[0].state, DownloadState::Paused);
        assert_eq!(items[1].error.as_deref(), Some("network: gone"));
    }
}
