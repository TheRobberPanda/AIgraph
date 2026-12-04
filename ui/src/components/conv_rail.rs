//! The conversations had about a note, kept current for the Notes list, which
//! draws them as child rows under their note (`notes_list.rs`).
//!
//! New with the "Make note" button, so there is no React file behind it. What
//! counts as "about a note" is `shared::note_convs`; this file only keeps the
//! list current. The chat's own list of conversations is `chat_history.rs`.

use leptos::prelude::*;

use crate::on_bus;
use crate::shared::chat::{Archived, SESSIONS_CHANGED, SESSION_ARCHIVED};
use crate::shared::note_convs::{by_note, note_conversations, NoteConversation};
use crate::shared::notes::NOTES_CHANGED;
use crate::tauri::listen_scoped;

/// Every conversation had about a note, read now and again whenever one is
/// filed, a note changes or a conversation is deleted or set aside. Call it
/// from a component: its listeners go when the component does.
pub fn use_conversations() -> RwSignal<Vec<NoteConversation>> {
    let rows = RwSignal::new(Vec::<NoteConversation>::new());
    let refresh = move || {
        leptos::task::spawn_local(async move {
            if let Ok(list) = note_conversations().await {
                // Only a list that really moved is set: a redraw for nothing
                // would drop a row that is being renamed.
                if rows.try_with_untracked(|r| *r != list) == Some(true) {
                    let _ = rows.try_set(list);
                }
            }
        });
    };
    refresh();
    listen_scoped::<Archived>(SESSION_ARCHIVED, move |_| refresh());
    listen_scoped::<serde_json::Value>(NOTES_CHANGED, move |_| refresh());
    on_bus!(SESSIONS_CHANGED, move |()| refresh());
    rows
}

/// The conversations of each note, most recent first, kept current.
pub fn use_conversations_by_note() -> Memo<std::collections::HashMap<i64, Vec<NoteConversation>>> {
    let all = use_conversations();
    Memo::new(move |_| all.with(|a| by_note(a)))
}
