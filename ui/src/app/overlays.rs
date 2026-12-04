//! Everything that opens over the window: the folders picker, the queue, the
//! bins, the call screen, and the sheets.
//!
//! Was the block of `App.tsx` after the pane — one `{x && <Y />}` per thing
//! that can be open. They are gathered here rather than in `App` because what
//! each needs from the shell is a few signals and callbacks, not the shape of
//! the window.

use leptos::prelude::*;

use crate::components::bin::{Archive, Trash};
use crate::components::boundary::Boundary;
use crate::components::call::Call;
use crate::components::classic_tour::ClassicTour;
use crate::components::crash_notice::CrashNotice;
use crate::components::deep::{ConversationFile, IdeaFile};
use crate::components::downloads::Downloads;
use crate::components::drop_import::DropImport;
use crate::components::first_run::FirstRun;
use crate::components::folders::FolderPicker;
use crate::components::kit::{Notice, Sheet, Tooltip};
use crate::components::models::Models;
use crate::components::queue::Queue;
use crate::components::review::Review;
use crate::components::wire_log::WireLog;
use crate::credits::Credits;
use crate::icons::IconClose;
use crate::shared::ideas::{extract_now, extraction_progress};
use crate::shared::notes::map_notes;
use crate::shared::settings::{get_settings, save_settings};
use crate::shared::talks::file_talks_for_digest;

use super::places::render_place;
use super::shell::{Deep, Layout, Shell};

/// A change in the queue: re-read how much is waiting.
fn digest_changed(sh: Shell) -> Callback<()> {
    Callback::new(move |()| {
        let sh = sh.clone();
        leptos::task::spawn_local(async move {
            if let Ok(p) = extraction_progress().await {
                sh.digesting.set(Some(p));
            }
        });
    })
}

#[component]
pub(super) fn Overlays(sh: Shell) -> impl IntoView {
    let sh_picker = sh.clone();
    let sh_queue = sh.clone();
    let sh_popup = sh.clone();
    let sh_archive = sh.clone();
    let sh_review = sh.clone();
    let sh_downloads = sh.clone();
    let sh_trash = sh.clone();
    let sh_call = sh.clone();
    let sh_crash = sh.clone();
    let sh_credits = sh.clone();
    let sh_tour = sh.clone();
    let sh_wire = sh.clone();
    let sh_deep = sh.clone();
    let sh_first = sh.clone();
    let sh_models = sh.clone();
    let sh_ghost = sh.clone();

    view! {
        {move || {
            let sh = sh_picker.clone();
            if !sh.picking_folder.get() {
                return ().into_any();
            }
            let anchor = sh.folder_anchor.get();
            let colour = crate::shared::folders::folder_color(&sh.folder_name.get()).to_string();
            let sh_pick = sh.clone();
            let sh_close = sh.clone();
            let current = Signal::from(sh.folder_id);
            let on_pick = Callback::new(move |id: i64| {
                let sh = sh_pick.clone();
                sh.set_folder(id);
            });
            let on_close = Callback::new(move |()| {
                let sh = sh_close.clone();
                sh.picking_folder.set(false);
                sh.folder_anchor.set(None);
            });
            match anchor {
                Some(anchor) => view! {
                    <FolderPicker
                        current=current
                        anchor=anchor
                        color=colour
                        on_pick=on_pick
                        on_close=on_close
                    />
                }
                    .into_any(),
                None => view! {
                    <FolderPicker
                        current=current
                        color=colour
                        on_pick=on_pick
                        on_close=on_close
                    />
                }
                    .into_any(),
            }
        }}

        {move || {
            let sh = sh_queue.clone();
            if !sh.show_queue.get() {
                return ().into_any();
            }
            let folder = sh.folder_id.get();
            let sh_close = sh.clone();
            let sh_pick_model = sh.clone();
            let sh_digest = sh.clone();
            let changed = digest_changed(sh.clone());
            view! {
                <Boundary what="The wait queue">
                    <Queue
                        folder=folder
                        on_close=Callback::new(move |()| {
                            let sh = sh_close.clone();
                            sh.show_queue.set(false);
                        })
                        on_pick_model=Callback::new(move |()| {
                            let sh = sh_pick_model.clone();
                            sh.show_queue.set(false);
                            sh.show_models.set(true);
                        })
                        on_changed=changed
                        on_digest=Callback::new(move |()| {
                            let sh = sh_digest.clone();
                            leptos::task::spawn_local(async move {
                                sh.digest_busy.set(true);
                                file_talks_for_digest().await;
                                let folder = sh.folder_id.get_untracked();
                                // Words typed while the page was open are mapped too;
                                // mapping again with nothing new adds nothing.
                                let _ = map_notes(Some(folder)).await;
                                let _ = extract_now(Some(folder)).await;
                                sh.digest_busy.set(false);
                            });
                        })
                    />
                </Boundary>
            }
            .into_any()
        }}

        // The bins keep their windows: Archive and Trash are looked into, not
        // worked in, and should not displace the conversation.
        {move || {
            let sh = sh_popup.clone();
            let Some(kind) = sh.popup.get() else { return ().into_any() };
            render_place(&sh, kind, false)
        }}

        {move || {
            let sh = sh_archive.clone();
            if !sh.show_archive.get() {
                return ().into_any();
            }
            let sh_close = sh.clone();
            let changed = digest_changed(sh.clone());
            view! {
                <Archive
                    on_close=Callback::new(move |()| {
                        let sh = sh_close.clone();
                        sh.show_archive.set(false);
                    })
                    on_changed=changed
                />
            }
            .into_any()
        }}

        {move || {
            let sh = sh_review.clone();
            if !sh.show_review.get() {
                return ().into_any();
            }
            let sh_close = sh.clone();
            view! {
                <Review on_close=Callback::new(move |()| {
                    let sh = sh_close.clone();
                    sh.show_review.set(false);
                }) />
            }
            .into_any()
        }}

        {move || {
            let sh = sh_downloads.clone();
            if !sh.show_downloads.get() {
                return ().into_any();
            }
            let items = sh.downloads;
            view! {
                <Downloads
                    items=items
                    on_close=Callback::new(move |()| {
                        let sh = sh.clone();
                        sh.show_downloads.set(false);
                    })
                />
            }
            .into_any()
        }}

        {move || {
            let sh = sh_trash.clone();
            if !sh.show_trash.get() {
                return ().into_any();
            }
            let sh_close = sh.clone();
            let changed = digest_changed(sh.clone());
            view! {
                <Trash
                    on_close=Callback::new(move |()| {
                        let sh = sh_close.clone();
                        sh.show_trash.set(false);
                    })
                    on_changed=changed
                />
            }
            .into_any()
        }}

        {move || {
            let sh = sh_call.clone();
            if !sh.call_mode.get() {
                return ().into_any();
            }
            let sending_in = Signal::derive({
                let sh = sh.clone();
                move || {
                    if sh.streaming.get() || sh.held.get() {
                        None
                    } else {
                        sh.sending_in.get()
                    }
                }
            });
            let status = Signal::derive({
                let sh = sh.clone();
                move || {
                    if sh.streaming.get() {
                        "Thinking…".to_string()
                    } else if sh.held.get() {
                        "Waiting for you — say more, or send".to_string()
                    } else if sh.hearing.get() {
                        "Listening".to_string()
                    } else if sh.call_silence.get() <= 0.0 {
                        "Say something — it sends when you press Send".to_string()
                    } else {
                        "Say something — it sends when you stop".to_string()
                    }
                }
            });
            let sh_hold = sh.clone();
            let sh_send = sh.clone();
            let sh_hang = sh.clone();
            view! {
                <Call
                    speaking=sh.hearing
                    thinking=sh.streaming
                    status=status
                    heard=sh.heard_text
                    sending_in=sending_in
                    silence=sh.call_silence
                    progress=sh.read_progress
                    talking=sh.talking
                    on_stop_talking=Callback::new(|()| crate::shared::voice::stop_speaking())
                    on_hold=Callback::new(move |()| {
                        // Cancels the send without dropping what was heard:
                        // the pause was a thinking pause, and the words are
                        // still wanted.
                        let sh = sh_hold.clone();
                        sh.clear_quiet();
                        sh.sending_in.set(None);
                        sh.held.set(true);
                    })
                    on_send_now=Callback::new(move |()| {
                        let sh = sh_send.clone();
                        sh.flush_call();
                    })
                    on_hang_up=Callback::new(move |()| {
                        let sh = sh_hang.clone();
                        leptos::task::spawn_local(async move { sh.toggle_call(false).await });
                    })
                />
            }
            .into_any()
        }}

        {move || {
            let sh = sh_crash.clone();
            sh.crash_notice.get().then(|| {
                let close = move |never: bool| {
                    sh.crash_notice.set(false);
                    if never {
                        leptos::task::spawn_local(async move {
                            if let Ok(mut current) = get_settings().await {
                                current.show_crash_notice = false;
                                let _ = save_settings(&current).await;
                            }
                        });
                    }
                };
                view! {
                    <CrashNotice
                        on_close=Callback::new(close)
                        on_resume=Callback::new(move |never| {
                            close(never);
                            leptos::task::spawn_local(async move { sh.pick_up().await });
                        })
                    />
                }
            })
        }}

        {move || {
            let sh = sh_credits.clone();
            let Some(credits) = sh.credits.get() else { return ().into_any() };
            if !sh.show_credits.get() {
                return ().into_any();
            }
            let sh_close = sh.clone();
            let close = Callback::new(move |()| {
                let sh = sh_close.clone();
                sh.show_credits.set(false);
            });
            // The sheet's children are asked for more than once, so what they
            // read is a handle rather than the credit itself.
            let held = StoredValue::new(credits);
            view! {
                <Sheet size="mid" on_close=close>
                    {move || view! { <Credits credits=held.get_value() on_close=close /> }}
                </Sheet>
            }
            .into_any()
        }}

        {move || {
            let sh = sh_tour.clone();
            // Read once, at the tour's own build: it is an animation over the
            // panels that are already there, and re-reading the arrangement
            // would start it again on every drag.
            if sh.layout.get() != Layout::Classic || sh.provider.get().is_none() {
                return ().into_any();
            }
            let sides = sh.sides.get_untracked();
            view! {
                <ClassicTour left=sides.left.name() right=sides.right.name() />
            }
            .into_any()
        }}

        {move || {
            let sh = sh_wire.clone();
            if !sh.show_wire.get() {
                return ().into_any();
            }
            let sh_close = sh.clone();
            let close = Callback::new(move |()| {
                let sh = sh_close.clone();
                sh.show_wire.set(false);
            });
            view! {
                <Sheet on_close=close>
                    <div class="sheet-head">
                        <h2 class="sheet-title">"Debug log"</h2>
                        <span class="row-meta">
                            "live model throughput · characters, not tokens"
                        </span>
                        <button class="icon-btn" data-tip="Close" on:click=move |_| close.run(())>
                            <IconClose />
                        </button>
                    </div>
                    <div class="sheet-body wire-sheet">
                        <WireLog />
                    </div>
                </Sheet>
            }
            .into_any()
        }}

        {move || {
            let sh = sh_deep.clone();
            let Some(deep) = sh.deep.get() else { return ().into_any() };
            let sh_close = sh.clone();
            let close = Callback::new(move |()| {
                let sh = sh_close.clone();
                sh.deep.set(None);
            });
            let body = {
                let sh = sh.clone();
                let held = StoredValue::new(deep);
                move || {
                    let sh = sh;
                    match held.get_value() {
                        Deep::Idea(id) => {
                            view! {
                                <IdeaFile
                                    idea_id=id
                                    on_open_conversation=Callback::new(
                                        move |(session, idea): (i64, Option<i64>)| {
                                            sh.deep.set(Some(Deep::Conversation {
                                                id: session,
                                                flash: idea,
                                                quote: None,
                                            }));
                                        },
                                    )
                                    on_close=close
                                />
                            }
                                .into_any()
                        }
                        Deep::Conversation { id, flash, quote } => match (flash, quote) {
                            (Some(flash), Some(quote)) => view! {
                                <ConversationFile
                                    session_id=id
                                    highlight_idea=flash
                                    flash_quote=quote
                                    on_close=close
                                />
                            }
                                .into_any(),
                            (Some(flash), None) => view! {
                                <ConversationFile session_id=id highlight_idea=flash on_close=close />
                            }
                                .into_any(),
                            (None, Some(quote)) => view! {
                                <ConversationFile session_id=id flash_quote=quote on_close=close />
                            }
                                .into_any(),
                            (None, None) => {
                                view! { <ConversationFile session_id=id on_close=close /> }.into_any()
                            }
                        },
                    }
                }
            };
            view! { <Sheet on_close=close>{body}</Sheet> }.into_any()
        }}

        {move || {
            let sh = sh_first.clone();
            if !sh.first_run.get() {
                return ().into_any();
            }
            let sh_done = sh.clone();
            view! {
                <FirstRun
                    on_done=Callback::new(
                        move |source: Option<crate::components::first_run::Source>| {
                            sh_done.first_run.set(false);
                            if let Some(source) = source {
                                sh_done.models_source.set(Some(match source {
                                    crate::components::first_run::Source::Local => {
                                        crate::components::models::Source::Local
                                    }
                                    crate::components::first_run::Source::Cloud => {
                                        crate::components::models::Source::Cloud
                                    }
                                }));
                                sh_done.show_models.set(true);
                            }
                        },
                    )
                />
            }
            .into_any()
        }}

        // The model chooser, over the whole app rather than inside one pane —
        // it used to slide in beside the conversation and could end up behind
        // or cramped in the advanced layout. Whatever was chosen in here is the
        // answer now, so closing it rechecks.
        {move || {
            let sh = sh_models.clone();
            if !sh.show_models.get() {
                return ().into_any();
            }
            let sh_close = sh.clone();
            let close = Callback::new(move |()| {
                let sh = sh_close.clone();
                sh.show_models.set(false);
                leptos::task::spawn_local(async move {
                    sh.recheck().await;
                });
            });
            let source = sh.models_source.get();
            match source {
                Some(source) => view! {
                    <Sheet size="mid" on_close=close>
                        <div class="sheet-head">
                            <h2 class="sheet-title">"Which model is answering"</h2>
                            <button
                                class="icon-btn"
                                data-tip="Close"
                                on:click=move |_| close.run(())
                            >
                                <IconClose />
                            </button>
                        </div>
                        <div class="sheet-body">
                            <Boundary what="The model picker">
                                <Models initial_source=source />
                            </Boundary>
                        </div>
                    </Sheet>
                }
                    .into_any(),
                None => view! {
                    <Sheet size="mid" on_close=close>
                        <div class="sheet-head">
                            <h2 class="sheet-title">"Which model is answering"</h2>
                            <button
                                class="icon-btn"
                                data-tip="Close"
                                on:click=move |_| close.run(())
                            >
                                <IconClose />
                            </button>
                        </div>
                        <div class="sheet-body">
                            <Boundary what="The model picker">
                                <Models />
                            </Boundary>
                        </div>
                    </Sheet>
                }
                    .into_any(),
            }
        }}

        <Tooltip />
        <Notice />

        <DropImport />
        {move || {
            let sh = sh_ghost.clone();
            let drag = sh.panel_drag.get()?;
            Some(view! {
                <div
                    class="panel-ghost"
                    style=format!("left: {}px; top: {}px", drag.x, drag.y)
                    aria-hidden="true"
                >
                    {drag.kind.name()}
                </div>
            })
        }}
    }
}
