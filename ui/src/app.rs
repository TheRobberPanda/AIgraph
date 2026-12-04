//! The Rust interface's root.
//!
//! This is `App.tsx`: the window's three layouts, the places each of them puts
//! on screen, the conversation, and every sheet that opens over it. The state
//! they share lives in [`shell`], one pane per file in this module, so that a
//! change to the composer does not have to be read past the top bar.
//!
//! `App` itself is only the shape: which bar goes where, and what the pane
//! holds in the layout that is showing.

mod chat;
mod overlays;
mod places;
mod read_button;
mod resume;
mod shell;
mod topbar;
mod voice;

use leptos::prelude::*;

use crate::components::books::Outputs;
use crate::components::boundary::Boundary;
use crate::components::definitions::Definitions;
use crate::components::ideas::Ideas;
use crate::components::lists::FolderMark;
use crate::components::notes::Notes;
use crate::components::notes_list::ListPrimary;
use crate::components::settings::Settings;
use crate::icons::IconClose;
use crate::shared::folders::folder_color;

use self::places::{note_callback, note_list, render_place, side_panel, MapPlace, Place};
use self::shell::{Layout, Shell, Side, Tab};
use self::topbar::{Ribbon, StatusBar, Topbar};

/// The whole app, mounted once for the life of the window.
#[component]
pub fn App() -> impl IntoView {
    let sh = Shell::new();
    let sh_ribbon = sh.clone();
    let sh_pane = sh.clone();
    let sh_status = sh.clone();
    view! {
        <main class=move || {
            if sh.layout.get() == Layout::Classic { "app classic" } else { "app" }
        }>
            <Topbar sh=sh.clone() />

            // Classic: the places as Obsidian's ribbon, a column of icons down
            // the left edge rather than a group in the top bar.
            {move || {
                (sh_ribbon.layout.get() == Layout::Classic).then(|| view! {
                    <Ribbon sh=sh_ribbon.clone() />
                })
            }}

            <div class="pane">{move || pane(sh_pane.clone())}</div>

            <overlays::Overlays sh=sh.clone() />

            <StatusBar sh=sh_status.clone() />
        </main>
    }
}

/// Everything inside the pane: the scope bar, whichever page the layout has put
/// there, and the workspace.
fn pane(sh: Shell) -> AnyView {
    let sh_scope = sh.clone();
    view! {
        // The folder scopes the map and the ideas as much as it scopes the
        // conversation, and there was no way to see or change it from either.
        //
        // Inside the pane, not beside it: `.app` is a three-row grid and this
        // had no row of its own, so it was auto-placed into the last one and
        // spent its life at the bottom of the window, under the status bar,
        // saying "is what you are looking at" about something a screen away.
        {move || {
            let shows_scope = sh_scope.layout.get() == Layout::Simple
                && matches!(
                    sh_scope.view.get(),
                    Tab::Chat
                        | Tab::Notes
                        | Tab::Map
                        | Tab::Ideas
                        | Tab::Definitions
                        | Tab::Outputs
                );
            if !shows_scope {
                return ().into_any();
            }
            let sh = sh_scope.clone();
            view! {
                <div class="row scope-bar">
                    <button
                        class="btn folder-btn"
                        style=move || {
                            format!("--folder-color: {}", folder_color(&sh.folder_name.get()))
                        }
                        on:click=move |_| {
                            sh.picking_folder.set(true);
                        }
                    >
                        {move || {
                            let sh = sh.clone();
                            let name = sh.folder_name.get();
                            let id = sh.folder_id.get();
                            view! { <FolderMark name=name id=id /> }
                        }}
                        {move || sh.folder_name.get()}
                    </button>
                </div>
            }
                .into_any()
        }}
        {move || page(sh.clone())}
    }
    .into_any()
}

/// Whichever page the layout puts in the pane.
fn page(sh: Shell) -> AnyView {
    match sh.view.get() {
        Tab::Settings => view! {
            <Boundary what="Settings">
                <Settings />
            </Boundary>
        }
        .into_any(),
        // Where the window opens: a page of its own in simple mode, the list
        // beside the editor; the other layouts start with the editor in the
        // middle (`Shell::center_place`) and the list in a side panel.
        Tab::Notes if sh.layout.get() == Layout::Simple => view! {
            <Boundary what="Notes">
                <Notes folder=sh.folder_sig open_note=sh.open_note>
                    {note_list(&sh, ListPrimary::OpenNote)}
                </Notes>
            </Boundary>
        }
        .into_any(),
        Tab::Definitions if sh.layout.get() == Layout::Simple => view! {
            <Boundary what="Definitions">
                <Definitions
                    folder=sh.folder_sig
                    on_open_conversation=sh.open_conversation
                    on_open_note=note_callback(&sh)
                />
            </Boundary>
        }
        .into_any(),
        // The other direction: not what was taken out of the folder, but what
        // the folder can be turned into, kept as a shelf of books with one that
        // makes another. Simple mode gives it the whole page; advanced keeps it
        // as the workspace's left panel.
        Tab::Outputs if sh.layout.get() == Layout::Simple => view! {
            <Boundary what="Outputs">
                <Outputs folder=Some(sh.folder_id.get()) />
            </Boundary>
        }
        .into_any(),
        _ => workspace(sh),
    }
}

/// Everything at once rather than one tab at a time: the map and the
/// conversations to the left, the ideas they produced to the right, and the
/// talking in the middle where the attention is.
fn workspace(sh: Shell) -> AnyView {
    let sh_class = sh.clone();
    let sh_left = sh.clone();
    let sh_map = sh.clone();
    let sh_center = sh.clone();
    let sh_chat = sh.clone();
    let sh_drop = sh.clone();
    let sh_aside = sh.clone();

    view! {
        <div class=move || {
            if sh_class.layout.get() == Layout::Simple {
                let place = match sh_class.view.get() {
                    Tab::Map => "map",
                    Tab::Ideas => "ideas",
                    _ => "chat",
                };
                format!("workspace expanded expanded-{place}")
            } else {
                format!(
                    "workspace{}{}",
                    if sh_class.advanced_swap.get() { " swapped" } else { "" },
                    match sh_class.expanded.get() {
                        Some(side) => format!(" expanded expanded-{}", side_slug(side)),
                        None => String::new(),
                    },
                )
            }
        }>
            // Advanced mode's left panel: what the folder is being turned into,
            // growing beside the thinking. Simple mode reaches Outputs as its own
            // tab, so this panel does not exist there.
            {move || {
                if sh_left.layout.get() == Layout::Simple {
                    return ().into_any();
                }
                let sh = sh_left.clone();
                view! {
                    <section class="ws-panel ws-left" data-side="left">
                        {side_panel(&sh, Side::Left)}
                    </section>
                }
                    .into_any()
            }}

            // Simple mode's map: a full page, reached from the tab bar.
            // Advanced reaches it as a panel instead.
            {move || {
                if sh_map.layout.get() != Layout::Simple {
                    return ().into_any();
                }
                view! {
                    <section class="ws-panel ws-map">
                        <div class="ws-body">
                            <MapPlace sh=sh_map.clone() />
                        </div>
                    </section>
                }
                    .into_any()
            }}

            <div class="ws-center" data-side="center">
                // Advanced mode's way of navigating: the place itself, over the
                // conversation's space, with the toolbar's Chat button (or the
                // X) as the way back. Not a window over everything. The chat's
                // state lives above this, so looking elsewhere loses nothing.
                {move || {
                    let Some(kind) = sh_center.center_place.get() else { return ().into_any() };
                    if sh_center.layout.get() == Layout::Simple {
                        return ().into_any();
                    }
                    let sh = sh_center.clone();
                    // Notes is home, not somewhere visited: its title bar, and
                    // the way "back" to the chat, are hidden by CSS so the page
                    // has the middle to itself.
                    view! {
                        <div class=if kind == Place::Notes { "center-place is-home" } else { "center-place" }>
                            <div class="center-place-head">
                                <h2 class="center-place-title">{kind.name()}</h2>
                                <div class="center-place-actions">
                                    <button
                                        class="center-place-open"
                                        on:click=move |_| sh.toggle_expand(Side::Center)
                                    >
                                        {move || if sh.expanded.get() == Some(Side::Center) {
                                            "Close"
                                        } else {
                                            "Expand"
                                        }}
                                    </button>
                                    <button
                                        class="center-place-x"
                                        data-tip="Back to the chat"
                                        aria-label="Back to the chat"
                                        on:click=move |_| {
                                            sh.center_place.set(None);
                                            if sh.expanded.get_untracked() == Some(Side::Center) {
                                                sh.expanded.set(None);
                                            }
                                        }
                                    >
                                        <IconClose />
                                    </button>
                                </div>
                            </div>
                            <Boundary what=kind.name()>{render_place(&sh, kind, false)}</Boundary>
                        </div>
                    }
                        .into_any()
                }}
                {move || {
                    // A place covers the chat only where it is drawn there: the
                    // simple layout draws none, and must not lose the chat to
                    // the one still named from another layout.
                    if sh_chat.layout.get() != Layout::Simple && sh_chat.center_place.get().is_some()
                    {
                        return ().into_any();
                    }
                    // No panel head here, so the chat carries its own.
                    view! {
                        <div class="chat-bar">
                            <span class="chat-bar-name">"Chat"</span>
                            {places::chat_history(&sh_chat)}
                        </div>
                        <chat::ChatPane sh=sh_chat.clone() />
                    }
                        .into_any()
                }}
                {move || {
                    let drag = sh_drop.panel_drag.get()?;
                    if sh_drop.layout.get() == Layout::Simple {
                        return None;
                    }
                    let over = drag.over == Some(Side::Center);
                    Some(view! {
                        <div
                            class=if over { "ws-drop ws-drop-center over" } else { "ws-drop ws-drop-center" }
                            aria-hidden="true"
                        >
                            {if over {
                                format!("Put {} in the middle", drag.kind.name())
                            } else {
                                "Drop to show in the middle".to_string()
                            }}
                        </div>
                    })
                }}
            </div>

            <aside
                class="ws-panel ws-right"
                data-side=move || (sh_aside.layout.get() != Layout::Simple).then_some("right")
            >
                {move || {
                    let sh = sh_aside.clone();
                    if sh.layout.get() != Layout::Simple {
                        return side_panel(&sh, Side::Right);
                    }
                    let folder = sh.folder_id.get();
                    let current = sh.resumed.get().map(|s| s.id);
                    view! {
                        <div class="ws-body">
                            <Ideas folder=Some(folder) current=current />
                        </div>
                    }
                        .into_any()
                }}
            </aside>
        </div>
    }
    .into_any()
}

fn side_slug(side: Side) -> &'static str {
    match side {
        Side::Left => "left",
        Side::Right => "right",
        Side::Center => "center",
    }
}
