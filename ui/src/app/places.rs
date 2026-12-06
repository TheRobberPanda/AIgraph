//! The places the window can show, and what each one draws.
//!
//! Was the `PanelKind` half of `App.tsx`: the four layouts all show the same
//! ten things, and what differs is only where a place is put — a tab, a side
//! panel, the middle, or a sheet over everything.
//!
//! A place's icon and name are properties of the place rather than of the
//! button that reaches it, because three different bars reach the same set and
//! they used to be able to disagree about what a place was called.
//!
//! There is no Ask place any more (asking about the open note is a mode of the
//! chat's box): an old layout that names "ask" opens the Chat.
//! Make became Outputs, a shelf of books whose first book makes a new one.

use leptos::prelude::*;

use crate::components::bin::{Archive, Trash};
use crate::components::books::Outputs;
use crate::components::boundary::Boundary;
use crate::components::chat_history::ChatHistory;
use crate::components::definitions::Definitions;
use crate::components::graph::Graph;
use crate::components::ideas::Ideas;
use crate::components::notes::NoteEditor;
use crate::components::notes_list::{ListPrimary, NotesList};
use crate::icons::{
    IconArchive, IconBook, IconChats, IconCopy, IconDefinitions, IconIdeas, IconMap, IconPencil,
    IconTrash,
};
use crate::local::cb;
use crate::on_bus;
use crate::shared::chat::{list_note_sessions, SESSIONS_CHANGED};
use crate::shared::ideas::{extraction_progress, on_ideas_changed};
use crate::shared::notes::{list_notes, unread_count, NOTES_CHANGED};
use crate::tauri::listen_scoped;

use super::read_button::ReadButton;
use super::shell::{Deep, Shell, Side};

/// A `MaybeProp` from one of the shell's memos — the ported components take
/// that older shape for a prop that may be absent.
pub(super) fn maybe_prop<T: Clone + Send + Sync + 'static>(m: Memo<Option<T>>) -> MaybeProp<T> {
    MaybeProp::from(m)
}

/// A place the workspace can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// The editor: the note that is open, on its own.
    Notes,
    /// The notes, and the conversations among them, as a list. It was the
    /// Conversations place until the two lists became one.
    NoteList,
    Chat,
    /// What the folder has been made into, as a shelf of books, and the
    /// composer that makes another. Was Make.
    Outputs,
    Map,
    Ideas,
    Definitions,
    Archive,
    Trash,
}

/// The places advanced mode can show, in toolbar order.
pub(super) const PLACES: [Place; 7] = [
    Place::Notes,
    Place::NoteList,
    Place::Chat,
    Place::Outputs,
    Place::Map,
    Place::Ideas,
    Place::Definitions,
];

/// Also placeable, but kept in their own pair in the bar.
pub(super) const BINS: [Place; 2] = [Place::Archive, Place::Trash];

/// Classic's ribbon puts Outputs last.
pub(super) const RIBBON_PLACES: [Place; 7] = [
    Place::Notes,
    Place::NoteList,
    Place::Chat,
    Place::Map,
    Place::Ideas,
    Place::Definitions,
    Place::Outputs,
];

impl Place {
    /// The name in the window's own words — a place is called the same thing
    /// in every layout, so this is not translated.
    pub(super) fn name(self) -> &'static str {
        match self {
            Place::Notes => "Notes",
            Place::NoteList => "Notes list",
            Place::Chat => "Chat",
            Place::Outputs => "Outputs",
            Place::Map => "Map",
            Place::Ideas => "Ideas",
            Place::Definitions => "Definitions",
            Place::Archive => "Archived",
            Place::Trash => "Trash bin",
        }
    }

    /// The word the layout file and the hash use for it.
    pub(super) fn slug(self) -> &'static str {
        match self {
            Place::Notes => "notes",
            Place::NoteList => "note-list",
            Place::Chat => "chat",
            Place::Outputs => "outputs",
            Place::Map => "map",
            Place::Ideas => "ideas",
            Place::Definitions => "definitions",
            Place::Archive => "archive",
            Place::Trash => "trash",
        }
    }

    pub(super) fn from_slug(slug: &str) -> Option<Self> {
        Some(match slug {
            "notes" => Place::Notes,
            // Saved layouts, and replies that ask to open it, still say what
            // Outputs was called before it became a shelf.
            "outputs" | "make" => Place::Outputs,
            // Asking the notes moved into the chat's box, so a layout that kept
            // the old place opens the chat.
            "chat" | "ask" => Place::Chat,
            // Saved layouts, and replies that ask to open it, still say what
            // the place was called before the lists became one.
            "note-list" | "conversations" => Place::NoteList,
            "map" => Place::Map,
            "ideas" => Place::Ideas,
            "definitions" => Place::Definitions,
            "archive" => Place::Archive,
            "trash" => Place::Trash,
            _ => return None,
        })
    }

    /// One icon per place, so it can be told apart at a glance rather than by
    /// reading its label — the label stays too, since an icon alone is
    /// ambiguous until it has been memorised.
    pub(super) fn icon(self) -> AnyView {
        match self {
            Place::Notes => view! { <IconPencil /> }.into_any(),
            Place::NoteList => view! { <IconCopy /> }.into_any(),
            Place::Chat => view! { <IconChats /> }.into_any(),
            Place::Outputs => view! { <IconBook /> }.into_any(),
            Place::Map => view! { <IconMap /> }.into_any(),
            Place::Ideas => view! { <IconIdeas /> }.into_any(),
            Place::Definitions => view! { <IconDefinitions /> }.into_any(),
            Place::Archive => view! { <IconArchive /> }.into_any(),
            Place::Trash => view! { <IconTrash /> }.into_any(),
        }
    }
}

/// What a note named in the Definitions page does: open it in the editor.
pub(super) fn note_callback(sh: &Shell) -> Callback<i64> {
    let sh = sh.clone();
    cb(move |id: i64| sh.show_note(id))
}

/// Draw one place. `compact` says it is going in a narrow side panel, where
/// titles fold away.
pub(super) fn render_place(sh: &Shell, kind: Place, compact: bool) -> AnyView {
    let sh = sh.clone();
    match kind {
        // The chat itself, when a swap has moved it into a panel.
        Place::Chat => view! { <super::chat::ChatPane sh=sh.clone() /> }.into_any(),
        Place::Notes => view! {
            <NoteEditor
                folder=sh.folder_sig
                open_note=sh.open_note
                compact=compact
            />
        }
        .into_any(),
        Place::Outputs => {
            // `folder` is a plain value on the ported component, so the panel
            // is rebuilt when the folder moves rather than reading it again.
            let folder = sh.folder_id;
            view! {
                {move || view! { <Outputs folder=Some(folder.get()) compact=compact /> }}
            }
            .into_any()
        }
        Place::NoteList => note_list(&sh, ListPrimary::OpenNote),
        Place::Map => {
            let shell = sh.clone();
            let open_file = cb(move |(what, id): (String, i64)| {
                sh.deep.set(Some(if what == "idea" {
                    Deep::Idea(id)
                } else {
                    Deep::Conversation { id, flash: None, quote: None }
                }));
            });
            view! { <MapPlace sh=shell on_open_file=open_file /> }.into_any()
        }
        Place::Ideas => view! { <Ideas folder=sh.folder_sig current=sh.resumed_id /> }.into_any(),
        Place::Definitions => view! {
            <Definitions
                folder=sh.folder_sig
                on_open_conversation=sh.open_conversation
                on_open_note=note_callback(&sh)
            />
        }
        .into_any(),
        Place::Archive | Place::Trash => {
            let digesting = sh.digesting;
            let set_popup = sh.popup;
            let changed = cb(move |()| {
                leptos::task::spawn_local(async move {
                    if let Ok(p) = extraction_progress().await {
                        digesting.set(Some(p));
                    }
                });
            });
            let close = cb(move |()| set_popup.set(None));
            match kind {
                Place::Archive => view! {
                    <Archive inline=compact on_close=close on_changed=changed />
                }
                .into_any(),
                _ => {
                    view! { <Trash inline=compact on_close=close on_changed=changed /> }.into_any()
                }
            }
        }
    }
}

/// The Notes list, wired to the shell. Wherever it sits it is the same list;
/// what a click on a row does is the one thing that differs (`ListPrimary`),
/// and a note opened from it brings the editor on screen.
pub(super) fn note_list(sh: &Shell, primary: ListPrimary) -> AnyView {
    let sh = sh.clone();
    // Which folder the conversation will be filed in is a fact about the chat,
    // and the list is where its folder is chosen from: it sits at the bottom.
    let footer = Callback::new(move |()| super::chat::folder_banner(&sh));
    view! {
        <NotesList
            folder=maybe_prop(sh.folder_sig)
            footer=footer
            version=Signal::from(sh.rail_version)
            on_continue=cb(move |id: i64| {
                let sh = sh.clone();
                leptos::task::spawn_local(async move { sh.resume(id).await });
            })
            open_id=maybe_prop(sh.open_id)
            busy=Signal::from(sh.opening_now)
            on_gone=cb(move |id: i64| sh.let_go(id))
            open_note=sh.open_note
            primary=primary
            on_open_note=cb(move |_: i64| sh.show_notes())
        />
    }
    .into_any()
}

/// Which place a side panel holds.
fn place_at(sh: &Shell, side: Side) -> Place {
    let sides = sh.sides.get();
    match side {
        Side::Left => sides.left,
        Side::Right => sides.right,
        Side::Center => Place::Chat,
    }
}

/// The chat's list of conversations, wired to the shell. It sits in the head of
/// whatever holds the chat.
pub(super) fn chat_history(sh: &Shell) -> AnyView {
    let sh = sh.clone();
    let current = sh.resumed_id;
    let folder = sh.folder_sig;
    let busy = Signal::from(sh.opening_now);
    let sh_new = sh.clone();
    view! {
        <ChatHistory
            folder=folder
            current=current
            busy=busy
            on_new=cb(move |()| {
                let sh = sh_new.clone();
                leptos::task::spawn_local(async move { sh.start_new().await });
            })
            on_open=cb(move |id: i64| {
                let sh = sh.clone();
                leptos::task::spawn_local(async move { sh.resume(id).await });
            })
        />
    }
    .into_any()
}

/// A side panel: its head, its body, and the zone it accepts a drag on.
///
/// The three are drawn separately rather than as one block so that a drag
/// across the window redraws only the drop zone. Rebuilding the head would
/// restart the place inside — a map in the middle of a drag is not worth the
/// pointer's position.
pub(super) fn side_panel(sh: &Shell, side: Side) -> AnyView {
    let sh2 = sh.clone();
    let head = view! {
        {move || {
            let sh = sh2.clone();
            let kind = place_at(&sh, side);
            let history = (kind == Place::Chat).then(|| chat_history(&sh));
            let sh_name = sh.clone();
            let sh_grow = sh.clone();
            view! {
                <div class="ws-head">
                    <button
                        type="button"
                        class="ws-head-name"
                        on:click=move |_| sh_name.toggle_expand(side)
                    >
                        {kind.icon()}
                        {kind.name()}
                    </button>
                    {history}
                    <button
                        type="button"
                        class="ws-grow"
                        on:click=move |_| sh_grow.toggle_expand(side)
                    >
                        {move || {
                            if sh.expanded.get() == Some(side) { "Close" } else { "Expand" }
                        }}
                    </button>
                </div>
            }
        }}
    };
    let sh3 = sh.clone();
    let body = view! {
        <div class="ws-body">
            {move || {
                let kind = place_at(&sh3, side);
                view! {
                    <Boundary what=kind.name()>{render_place(&sh3, kind, true)}</Boundary>
                }
            }}
        </div>
    };
    let sh4 = sh.clone();
    let drop_zone = view! {
        {move || {
            let drag = sh4.panel_drag.get()?;
            let hover = drag.over == Some(side);
            Some(view! {
                <div class=if hover { "ws-drop over" } else { "ws-drop" } aria-hidden="true">
                    {if hover {
                        format!("Put {} here", drag.kind.name())
                    } else {
                        "Drop to show here".to_string()
                    }}
                </div>
            })
        }}
    };
    view! { {head} {body} {drop_zone} }.into_any()
}

/// The Map place: a slim strip with the Map ideas button above the map itself.
///
/// One component for every layout that shows the map, so the button is there
/// wherever the map is: the Simple layout's page and the advanced layouts'
/// panels both draw this. `on_open_file` is the map's own (see `Graph`).
#[component]
pub(super) fn MapPlace(
    sh: Shell,
    #[prop(optional, into)] on_open_file: Option<Callback<(String, i64)>>,
) -> impl IntoView {
    let folder = sh.folder_id;
    view! {
        <div class="map-place">
            <MapStrip sh=sh />
            // `folder` is a plain value on the map, so it is rebuilt when the
            // folder moves rather than reading it again.
            {move || match on_open_file {
                Some(open) => view! { <Graph folder=Some(folder.get()) on_open_file=open /> }.into_any(),
                None => view! { <Graph folder=Some(folder.get()) /> }.into_any(),
            }}
        </div>
    }
}

/// The Map ideas button, told how many notes here are waiting.
///
/// The button is rebuilt inside a reactive closure: its props are plain values
/// — the ported component asks to be re-made rather than told — so the queue's
/// own count has to be read where the answer is drawn. The map is made from
/// notes, so the count for this folder is read from its notes (words not on the
/// map yet) and from their source sessions (words on the list, not yet read),
/// again whenever the folder, the notes or the queue change.
#[component]
fn MapStrip(sh: Shell) -> impl IntoView {
    let pending = sh.pending_read;
    let busy = sh.digest_busy;
    let running = sh.digest_running;
    let on_open = sh.open_queue;
    let folder = sh.folder_id;
    let filed = sh.rail_version;
    let waiting = RwSignal::new(0usize);
    let recount = move || {
        let which = folder.get_untracked();
        leptos::task::spawn_local(async move {
            let notes = list_notes(Some(which), false).await.unwrap_or_default();
            let logs = list_note_sessions(Some(which)).await.unwrap_or_default();
            let _ = waiting.try_set(unread_count(&notes, &logs));
        });
    };
    Effect::new(move |_| {
        let _ = (folder.get(), filed.get(), pending.get());
        recount();
    });
    on_bus!(SESSIONS_CHANGED, move |()| recount());
    // Written, mapped, set aside: a note's words moved.
    listen_scoped::<serde_json::Value>(NOTES_CHANGED, move |_| recount());
    on_ideas_changed(recount);
    view! {
        <div class="map-strip">
            {move || view! {
                <ReadButton
                    folder_unread=waiting.get()
                    pending=pending.get()
                    busy=busy.get()
                    running=running.get()
                    on_open=on_open
                />
            }}
        </div>
    }
}
