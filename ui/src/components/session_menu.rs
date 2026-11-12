//! The actions a conversation has, wherever it is right-clicked.
//! Was `SessionMenu.tsx`.
//!
//! The rail was the only place with them for a while, so opening one meant
//! losing the way to rename, move or file it — the same object with a different
//! set of verbs depending on where you were looking at it from. One list,
//! shared, so the two cannot drift apart.

use leptos::prelude::*;

use crate::components::lists::MenuItem;
use crate::shared::chat::{delete_session, set_session_archived, SessionSummary};
use crate::shared::ideas::reextract_session;

/// What the menu just did, for callers that have to react differently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionChange {
    Read,
    Archived,
    Deleted,
}

/// The menu itself. `on_rename` starts renaming in place, handing over the
/// current name to edit. `on_delete` takes over deleting where a caller has
/// somewhere better to put it, e.g. behind a restore notice; without it, the
/// delete here asks first.
pub fn session_menu_items(
    session: &SessionSummary,
    on_rename: Callback<(i64, String)>,
    on_move: Callback<i64>,
    on_changed: Callback<SessionChange>,
    on_error: Callback<String>,
    on_delete: Option<Callback<i64>>,
) -> Vec<MenuItem> {
    let id = session.id;
    let name = if session.title.is_empty() { session.opening.clone() } else { session.title.clone() };
    let archived = session.archived;
    let fail = move |e: String| on_error.run(e);

    let rename = MenuItem::new("Rename", Callback::new(move |()| on_rename.run((id, name.clone()))))
        .group("work");

    // Put it back in the digest for a full re-read, useful when the extraction
    // prompt has changed or a read went badly. Nothing is cleared now: its
    // ideas stay exactly as they are until the new read succeeds, and the
    // reading starts when the queue is run.
    let read = MenuItem::new(
        "Read it again",
        Callback::new(move |()| {
            leptos::task::spawn_local(async move {
                match reextract_session(id).await {
                    Ok(_) => on_changed.run(SessionChange::Read),
                    Err(e) => fail(e),
                }
            });
        }),
    )
    .group("work");

    let mut archive = MenuItem::new(
        if archived { "Unarchive" } else { "Archive" },
        Callback::new(move |()| {
            leptos::task::spawn_local(async move {
                match set_session_archived(id, !archived).await {
                    Ok(()) => on_changed.run(SessionChange::Archived),
                    Err(e) => fail(e),
                }
            });
        }),
    )
    .group("file");
    // Filing something away is easily done by mistake, so it asks once — but
    // taking it back out is not.
    if !archived {
        archive = archive.confirm("Yes, archive it");
    }

    // File it in another folder, or a new one made on the spot.
    let file = MenuItem::new("Move to folder…", Callback::new(move |()| on_move.run(id))).group("file");

    let mut delete = MenuItem::new(
        "Delete",
        Callback::new(move |()| match on_delete {
            Some(take_over) => take_over.run(id),
            None => {
                leptos::task::spawn_local(async move {
                    match delete_session(id).await {
                        Ok(()) => on_changed.run(SessionChange::Deleted),
                        Err(e) => fail(e),
                    }
                });
            }
        }),
    )
    .group("danger")
    .danger();
    // With a restore notice to catch a slip, asking first is one step too many.
    if on_delete.is_none() {
        delete = delete.confirm("Yes, delete it");
    }

    vec![rename, read, archive, file, delete]
}
