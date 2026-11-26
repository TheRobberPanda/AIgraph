//! The conversation: the stream of turns, the composer, the folder banner and
//! the rail beside it.
//!
//! Was `chatPane` and everything it draws in `App.tsx`. One pane, rendered
//! wherever the conversation is not: the main area usually, or a side panel
//! when a docked place has been swapped into the middle. Its state lives in the
//! shell, above it, so moving it between the middle and a panel loses nothing
//! that was said or typed.
//!
//! Every reactive closure here starts by cloning the shell: a closure that
//! hands its own copy to a button inside it can only be called once, and the
//! window reads these far more often than that.

use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::ask_card::{self, AskCard};
use crate::components::conv_rail::ConvMiniRail;
use crate::components::definitions::ModeLabels;
use crate::components::folders::FolderMismatch;
use crate::components::folders::MoveTo;
use crate::components::fork_map::ForkMap;
use crate::components::kit::Confirm;
use crate::components::lists::{ContextMenu, FolderMark, MenuItem};
use crate::components::markdown::Markdown;
use crate::components::mic::Mic;
use crate::components::mode_menu::ModeMenu;
use crate::components::notes::instruct_note;
use crate::components::notes_list::ListPrimary;
use crate::components::other_convs::OtherConversations;
use crate::components::quick_tune::QuickTune;
use crate::components::session_menu::{session_menu_items, SessionChange};
use crate::format::{auto_name, copy_text, long_date, time_only};
use crate::icons::{
    IconBranch, IconChevron, IconClose, IconLoading, IconRemake, IconReturn, IconSpeaker, IconStop,
};
use crate::on_bus;
use crate::shared::chat::{record_chat_mode, Turn};
use crate::shared::chat_context::auto_first;
use crate::shared::chat_mode::ChatMode;
use crate::shared::folders::folder_color;
use crate::shared::i18n::{t, tv};
use crate::shared::labels::label_color;
use crate::shared::notes::{
    chat_notes, note_label, set_chat_notes, NoteSummary, CHAT_NOTES_CHANGED,
};
use crate::shared::notice::{notify, warn};
use crate::shared::small::thinking_message;

use super::places::note_list;
use super::shell::{HeadMenu, Layout, Shell, TurnAction, TurnActionKind, TurnMenu};
use super::voice::CallToggle;

/// The conversation, as one element.
#[component]
pub(super) fn ChatPane(sh: Shell) -> impl IntoView {
    let sh_focus = sh.clone();
    Effect::new(move |_| sh_focus.focus_input());

    let sh_open = sh.clone();
    let sh_live = sh.clone();
    let sh_resumed = sh.clone();
    let sh_stream = sh.clone();
    let sh_empty = sh.clone();
    let sh_recovered = sh.clone();
    let sh_rows = sh.clone();
    let sh_menus = sh.clone();
    let sh_fork = sh.clone();
    let sh_composer = sh.clone();
    let sh_rail = sh.clone();

    let each = {
        let turns = sh.turns;
        move || 0..turns.with(|t| t.len())
    };
    let fork_turns = Signal::from(sh.turns);
    let fork_disabled = {
        let sh = sh.clone();
        Signal::derive(move || {
            sh.streaming.get() || sh.answering.get().is_some() || sh.forking.get().is_some()
        })
    };
    let fork_show = {
        let sh = sh.clone();
        Callback::new(move |next: Vec<Turn>| {
            let sh = sh.clone();
            leptos::task::spawn_local(async move { sh.show_branch(next).await });
        })
    };

    // The conversations had about this chat's notes, down its left edge. One
    // click picks one back up, as a row of the big rail does.
    let mini_current = {
        let sh = sh.clone();
        Signal::derive(move || sh.resumed.get().map(|r| r.id))
    };
    let mini_open = {
        let sh = sh.clone();
        Callback::new(move |id: i64| {
            let sh = sh.clone();
            leptos::task::spawn_local(async move { sh.resume(id).await });
        })
    };

    view! {
        <div class=move || if sh.turns.with(|t| t.is_empty()) { "think opening" } else { "think" }>
            <ConvMiniRail
                current=mini_current
                reset=sh.rail_version
                on_open=mini_open
                busy=Signal::from(sh.opening_now)
            />
            <div class="think-main">
                {move || {
                    let sh = sh_open.clone();
                    sh.opening.get().is_some().then(|| view! {
                        <div class="conv-loading" role="status" aria-live="polite">
                            <div class="conv-spinner"></div>
                            <span>"Loading conversation…"</span>
                        </div>
                    })
                }}
                {move || live_head(sh_live.clone())}
                {move || resumed_head(sh_resumed.clone())}
                <div class=move || {
                    let sh = sh_stream.clone();
                    match sh.resumed.get() {
                        Some(r) if sh.is_import(&r.model) => "stream imported",
                        _ => "stream",
                    }
                }>
                    {move || empty_state(sh_empty.clone())}
                    {move || recovered_notice(sh_recovered.clone())}
                    <For each=each key=|i| *i let:i>
                        <TurnRow sh=sh_rows.clone() i=i />
                    </For>
                    {move || head_menu(sh_menus.clone())}
                    {move || head_moving(sh_menus.clone())}
                    {move || turn_menu(sh_menus.clone())}
                    {move || turn_confirmation(sh_menus.clone())}
                    {move || file_warning(sh_menus.clone())}
                    {move || forking_notice(sh_fork.clone())}
                    <div node_ref=sh.end></div>
                </div>

                <ForkMap turns=fork_turns disabled=fork_disabled on_show=fork_show />

                // The answer to a question put to the notes, when the box is
                // in Ask mode: shown here, never a turn of the conversation.
                <AskCard folder=Signal::from(sh.folder_id) local=Signal::from(sh.local_model) />

                {composer(sh_composer)}

                // The other conversations had about the notes this chat is
                // about, one click from being picked back up.
                <OtherConversations
                    current=mini_current
                    reset=sh.rail_version
                    on_open=mini_open
                    busy=Signal::from(sh.opening_now)
                />
            </div>
            // Talking to a folder means its conversations are right here — read
            // one whole, or pick one up and continue it where it left off.
            //
            // The handle lives on the edge the rail comes from, rather than as
            // one more icon in the composer bar: it is about the side of the
            // screen, not about the message being written. Advanced mode keeps
            // this list in its own right-hand panel instead.
            {move || {
                let sh = sh_rail.clone();
                if sh.layout.get() != Layout::Simple {
                    return ().into_any();
                }
                view! {
                    <button
                        class=move || {
                            let sh = sh.clone();
                            if sh.rail_open.get() { "rail-handle open" } else { "rail-handle" }
                        }
                        data-tip=move || {
                            let sh = sh.clone();
                            if sh.rail_open.get() {
                                "Hide this folder's conversations"
                            } else {
                                "Conversations in this folder"
                            }
                        }
                        on:click=move |_| {
                            let sh = sh.clone();
                            sh.rail_open.update(|open| *open = !*open);
                        }
                    >
                        <IconChevron />
                    </button>
                }
                    .into_any()
            }}
            {move || {
                let sh = sh_rail.clone();
                if sh.layout.get() != Layout::Simple || !sh.rail_open.get() {
                    return ().into_any();
                }
                // Here a row picks its conversation back up; a note the writer
                // made has no conversation, so it opens on the Notes page.
                note_list(&sh, ListPrimary::ContinueChat)
            }}
        </div>
    }
}

/// The name and date of a fresh conversation, before it is filed.
fn live_head(sh: Shell) -> AnyView {
    let sh_show = sh.clone();
    let show = move || {
        let sh = sh_show.clone();
        sh.resumed.get().is_none()
            && sh.turns.with(|t| {
                t.iter().any(|x| x.role == "user" && !x.content.trim().is_empty())
            })
    };
    let sh_title = sh.clone();
    let sh_tag = sh.clone();
    view! {
        <Show when=show>
            <div class="chat-file">
                <span class="chat-file-title">
                    <span class="chat-file-title-text">
                        {move || {
                            let sh = sh_title.clone();
                            match sh.annotation.get().and_then(|a| a.title) {
                                Some(title) => title,
                                None => sh.live_title(),
                            }
                        }}
                    </span>
                    {move || {
                        let sh = sh_tag.clone();
                        sh.annotation.get().and_then(|a| a.category).map(|c| view! {
                            <span class="chat-file-tag" style=format!("color: {}", label_color(&c))>
                                {c.clone()}
                            </span>
                        })
                    }}
                </span>
                <span class="chat-file-date">
                    {long_date(&crate::local::now_iso())}
                    <span class="chat-file-time">{time_only(&crate::local::now_iso())}</span>
                </span>
            </div>
        </Show>
    }
    .into_any()
}

/// The conversation picked back up: its own name, its category, and the date it
/// started.
fn resumed_head(sh: Shell) -> AnyView {
    let sh_show = sh.clone();
    let show = move || {
        let sh = sh_show.clone();
        sh.resumed.get().is_some()
    };
    let sh_class = sh.clone();
    let sh_menu = sh.clone();
    let sh_running = sh.clone();

    view! {
        <Show when=show>
            <div
                class=move || {
                    let sh = sh_class.clone();
                    match sh.resumed.get() {
                        Some(r) if sh.is_import(&r.model) => "chat-file imported",
                        _ => "chat-file",
                    }
                }
                on:contextmenu=move |ev: web_sys::MouseEvent| {
                    let sh = sh_menu.clone();
                    ev.prevent_default();
                    let Some(target) = ev.current_target() else { return };
                    let target: web_sys::Element = target.unchecked_into();
                    let box_ = target.get_bounding_client_rect();
                    let under = box_.bottom() + 4.0 <= viewport_height();
                    sh.head_menu.set(Some(HeadMenu {
                        x: box_.left() + box_.width() / 2.0,
                        y: if under { box_.bottom() + 4.0 } else { ev.client_y() as f64 },
                        above: under.then(|| box_.top()),
                    }));
                }
            >
                {move || renamed_or_named(sh_running.clone())}
                {move || {
                    let sh = sh_running.clone();
                    sh.resumed.get().and_then(|r| {
                        let started = r.started_at.clone();
                        (!started.is_empty()).then(|| view! {
                            <span class="chat-file-date">
                                {long_date(&started)}
                                <span class="chat-file-time">{time_only(&started)}</span>
                            </span>
                        })
                    })
                }}
                {move || {
                    let sh = sh_running.clone();
                    sh.resumed.get().map(|r| view! { <ModeLabels modes=r.modes.clone() /> })
                }}
            </div>
        </Show>
    }
    .into_any()
}

/// The head's name, or the box renaming it in place.
fn renamed_or_named(sh: Shell) -> AnyView {
    let sh_name = sh.clone();
    view! {
        {move || {
            let sh = sh_name.clone();
            match sh.head_rename.get() {
                None => view! {
                    <span class="chat-file-title">
                        <span class="chat-file-title-text">
                            {move || {
                                let sh = sh.clone();
                                let Some(r) = sh.resumed.get() else { return String::new() };
                                if !r.title.is_empty() {
                                    r.title
                                } else if !r.opening.is_empty() {
                                    auto_name(&r.opening, 6)
                                } else {
                                    format!("Conversation {}", r.id)
                                }
                            }}
                        </span>
                        {move || {
                            let sh = sh.clone();
                            let cat = sh.resumed_cat.get();
                            (!cat.is_empty()).then(|| view! {
                                <span class="chat-file-tag" style=format!("color: {}", label_color(&cat))>
                                    {cat.clone()}
                                </span>
                            })
                        }}
                    </span>
                }
                    .into_any(),
                Some(name) => {
                    let sh = sh.clone();
                    view! {
                        <input
                            class="field chat-file-rename"
                            prop:value=name
                            on:input=move |ev| {
                                let sh = sh.clone();
                                sh.head_rename.set(Some(event_target_value(&ev)));
                            }
                            on:blur=move |_| {
                                let sh = sh.clone();
                                sh.head_rename.set(None);
                            }
                            on:keydown=move |ev: web_sys::KeyboardEvent| {
                                let sh = sh.clone();
                                if ev.key() == "Escape" {
                                    sh.head_rename.set(None);
                                }
                                if ev.key() != "Enter" {
                                    return;
                                }
                                let current = sh.head_rename.get_untracked().unwrap_or_default();
                                let name = current.trim().to_string();
                                sh.head_rename.set(None);
                                if name.is_empty() {
                                    return;
                                }
                                let Some(id) = sh.resumed.get_untracked().map(|r| r.id) else {
                                    return;
                                };
                                let sh = sh.clone();
                                leptos::task::spawn_local(async move {
                                    match crate::shared::chat::rename_session(id, &name).await {
                                        Ok(()) => sh.resumed.update(|r| {
                                            if let Some(r) = r {
                                                r.title = name.clone();
                                            }
                                        }),
                                        Err(e) => sh.set_error(e),
                                    }
                                });
                            }
                        />
                    }
                        .into_any()
                }
            }
        }}
    }
    .into_any()
}

/// Nothing said yet: an invitation, the call switch, and the quick change of
/// how the model behaves.
fn empty_state(sh: Shell) -> AnyView {
    view! {
        {move || {
            let sh = sh.clone();
            if !sh.turns.with(|t| t.is_empty()) {
                return ().into_any();
            }
            let chat = sh.chat_no.get();
            let sh_toggle = sh.clone();
            view! {
                <div class="empty">
                    <strong>"Think out loud."</strong>
                    <CallToggle
                        on=Signal::from(sh.call_mode)
                        on_toggle=Callback::new(move |next: bool| {
                            let sh = sh_toggle.clone();
                            leptos::task::spawn_local(async move { sh.toggle_call(next).await });
                        })
                    />
                    <QuickTune chat=chat />
                </div>
            }
            .into_any()
        }}
    }
    .into_any()
}

/// A conversation the last run left open. Nothing was lost — say so.
fn recovered_notice(sh: Shell) -> AnyView {
    view! {
        {move || {
            let sh = sh.clone();
            sh.recovered_id.get()?;
            let sh_ok = sh.clone();
            Some(view! {
                <div class="filed">
                    <p class="filed-head">
                        "A conversation was still open when the app last stopped. Nothing was lost — it has been saved with your conversations."
                    </p>
                    <div class="row">
                        <button
                            class="btn on"
                            on:click=move |_| {
                                let sh = sh.clone();
                                let Some(id) = sh.recovered_id.get_untracked() else { return };
                                sh.recovered_id.set(None);
                                let sh = sh.clone();
                                leptos::task::spawn_local(async move { sh.resume(id).await });
                            }
                        >
                            "Continue it"
                        </button>
                        <button
                            class="btn"
                            on:click=move |_| {
                                let sh = sh_ok.clone();
                                sh.recovered_id.set(None);
                            }
                        >
                            "OK"
                        </button>
                    </div>
                </div>
            })
        }}
    }
    .into_any()
}

/// One turn, with everything it carries.
#[component]
fn TurnRow(sh: Shell, i: usize) -> impl IntoView {
    let turns = sh.turns;
    let turn = Memo::new(move |_| turns.get().get(i).cloned());
    let role = Memo::new(move |_| turn.get().map(|t| t.role).unwrap_or_default());
    let content = Memo::new(move |_| turn.get().map(|t| t.content).unwrap_or_default());
    let queued = Memo::new(move |_| turn.get().map(|t| t.queued).unwrap_or(false));
    let is_last = Memo::new(move |_| i + 1 == turns.with(|t| t.len()));

    let sh_read = sh.clone();
    let streaming = sh.streaming;
    let readable = Memo::new(move |_| {
        !content.get().is_empty() && !queued.get() && !(streaming.get() && is_last.get())
    });
    let sh_auto = sh.clone();
    let auto_reading = Memo::new(move |_| {
        sh_auto.voice_setting.get()
            && !sh_auto.call_mode.get()
            && sh_auto.talking.get()
            && sh_auto.reading_turn.get().is_none()
            && role.get() == "assistant"
            && is_last.get()
            && !content.get().is_empty()
    });
    let show_read = move || (readable.get() || auto_reading.get()) && !queued.get();

    // A sent message with no answer after it: the next turn is another message
    // of the user's, an empty reply, or nothing at all.
    let unanswered = {
        let sh = sh.clone();
        move || {
            if role.get() != "user" || queued.get() {
                return false;
            }
            if sh.streaming.get() && i + 2 >= sh.turns.with(|t| t.len()) {
                return false;
            }
            match sh.turns.with(|t| t.get(i + 1).cloned()) {
                None => true,
                Some(after) if after.role == "user" && !after.queued => true,
                Some(after) if after.role == "assistant" && after.content.is_empty() => true,
                _ => false,
            }
        }
    };
    let show_variants = {
        let sh = sh.clone();
        let turns = turns;
        move || {
            if queued.get() || (sh.streaming.get() && is_last.get()) {
                return false;
            }
            if role.get() == "assistant" {
                let before_user = turns.with(|t| {
                    i > 0 && t.get(i - 1).map(|x| x.role == "user").unwrap_or(false)
                });
                turn.with(|t| {
                    t.as_ref()
                        .map(|t| t.variants.is_some() || (!t.content.is_empty() && before_user))
                        .unwrap_or(false)
                })
            } else {
                turn.with(|t| {
                    t.as_ref()
                        .and_then(|t| t.variants.as_ref())
                        .map(|v| v.len() > 1)
                        .unwrap_or(false)
                })
            }
        }
    };
    let read_inline = {
        let show_variants = show_variants.clone();
        move || readable.get() && show_variants() && role.get() == "assistant"
    };
    let visible = {
        let sh = sh.clone();
        move || {
            !(role.get() == "assistant"
                && content.get().is_empty()
                && !(sh.streaming.get() && is_last.get()))
        }
    };
    let sh_row = sh.clone();
    let sh_timing = sh.clone();
    let sh_variants = sh.clone();
    let sh_thinking = sh.clone();
    let sh_missing = sh.clone();
    let sh_class = sh.clone();

    view! {
        <Show when=visible>
            <div
                class=move || {
                    let sh = sh_class.clone();
                    let _ = sh.streaming.get();
                    format!(
                        "turn {}{}{}",
                        role.get(),
                        if queued.get() { " queued" } else { "" },
                        if show_read() && !read_inline() { " has-read" } else { "" },
                    )
                }
                on:contextmenu=move |ev: web_sys::MouseEvent| {
                    let sh = sh_row.clone();
                    // A queued message is not in the conversation yet, and one
                    // being answered is mid-exchange, so deleting or rewinding
                    // either has nothing settled on the backend to act on.
                    // Copying still does.
                    let copy_only = sh.streaming.get_untracked()
                        || queued.get_untracked()
                        || sh.forking.get_untracked().is_some();
                    let text = content.get_untracked();
                    if copy_only && text.is_empty() {
                        return;
                    }
                    ev.prevent_default();
                    let Some(target) = ev.current_target() else { return };
                    let target: web_sys::Element = target.unchecked_into();
                    // Opened under the message rather than at the pointer, so it
                    // reads as belonging to that message. A message taller than
                    // the window has no bottom edge in view; there the pointer
                    // is used.
                    let box_ = target.get_bounding_client_rect();
                    let under = box_.bottom() + 4.0 <= viewport_height();
                    let selected = window().get_selection().ok().flatten().and_then(|sel| {
                        let node = sel.anchor_node()?;
                        if !target.contains(Some(&node)) {
                            return None;
                        }
                        let words = String::from(sel.to_string()).trim().to_string();
                        (!words.is_empty()).then_some(words)
                    });
                    sh.turn_menu.set(Some(TurnMenu {
                        x: if under { box_.left() } else { ev.client_x() as f64 },
                        y: if under { box_.bottom() + 4.0 } else { ev.client_y() as f64 },
                        above: under.then(|| box_.top()),
                        index: i,
                        text,
                        copy_only,
                        selected,
                    }));
                }
            >
                {move || {
                    let sh = sh_read.clone();
                    (show_read() && !read_inline()).then(|| read_button(sh, i))
                }}
                // The user's own words stay verbatim — they are what quotes get
                // matched against, and markdown would render some of them away.
                //
                // Chosen by who said it, not by whether there is anything to
                // say yet: a branch on the text would take the reply apart and
                // put it back together once per streamed chunk.
                {move || {
                    if role.get() == "assistant" {
                        view! { <Markdown text=Signal::derive(move || content.get()) /> }.into_any()
                    } else {
                        view! { {move || content.get()} }.into_any()
                    }
                }}
                {move || {
                    let sh = sh.clone();
                    voice_prompt(sh, i)
                }}
                {move || {
                    let sh = sh.clone();
                    queued.get().then(|| queued_note(sh, i))
                }}
                {move || {
                    let sh = sh_timing.clone();
                    (role.get() == "assistant"
                        && sh.show_timing.get()
                        && turn.with(|t| t.as_ref().map(|t| t.timing.is_some()).unwrap_or(false)))
                        .then(|| view! {
                            <div class="reply-timing">
                                {move || {
                                    let sh = sh.clone();
                                    turn.with(|t| {
                                        t.as_ref().and_then(|t| sh.timing(t)).unwrap_or_default()
                                    })
                                }}
                            </div>
                        })
                }}
                {move || {
                    let sh = sh_variants.clone();
                    show_variants().then(|| variants_row(sh, i))
                }}
                {move || {
                    let sh = sh_thinking.clone();
                    (role.get() == "assistant"
                        && content.get().is_empty()
                        && sh.streaming.get())
                        .then(|| view! {
                            <span class="thinking">
                                {move || {
                                    let sh = sh.clone();
                                    if sh.receiving.get() {
                                        if sh.thinking.get() {
                                            "thinking".to_string()
                                        } else {
                                            thinking_message(sh.wait_tick.get()).to_string()
                                        }
                                    } else {
                                        String::new()
                                    }
                                }}
                                <span class="dots"></span>
                                {move || {
                                    let sh = sh.clone();
                                    (sh.thinking.get() && sh.thought_chars.get() > 0).then(|| view! {
                                        <span class="thought-size">
                                            " · " {sh.thought_chars.get()} " chars"
                                        </span>
                                    })
                                }}
                            </span>
                        })
                }}
            </div>
            {move || {
                let sh = sh_missing.clone();
                unanswered().then(|| missing_reply(sh, i))
            }}
        </Show>
    }
}

/// The sound button: read this reply out, or stop it being read.
fn read_button(sh: Shell, i: usize) -> AnyView {
    let sh_read = sh.clone();
    let sh_click = sh.clone();
    let readable = {
        let sh = sh_read.clone();
        move || {
            sh.turns.with(|list| {
                list.get(i)
                    .map(|t| {
                        !t.content.is_empty()
                            && !t.queued
                            && !(sh.streaming.get() && i + 1 == list.len())
                    })
                    .unwrap_or(false)
            })
        }
    };
    let auto_reading = {
        let sh = sh_read.clone();
        move || {
            sh.voice_setting.get()
                && !sh.call_mode.get()
                && sh.talking.get()
                && sh.reading_turn.get().is_none()
                && i + 1 == sh.turns.with(|t| t.len())
                && sh.turns.with(|t| {
                    t.get(i).map(|x| x.role == "assistant" && !x.content.is_empty()).unwrap_or(false)
                })
        }
    };
    let reading_this = {
        let sh = sh_read.clone();
        let readable = readable;
        let auto_reading = auto_reading;
        move || {
            (readable() && sh.reading_turn.get() == Some(i) && sh.talking.get()) || auto_reading()
        }
    };
    let loading = {
        let sh = sh_read.clone();
        let readable = readable;
        move || {
            readable() && sh.reading_turn.get() == Some(i) && sh.read_loading.get() && !sh.talking.get()
        }
    };
    let inline = {
        let sh = sh_read.clone();
        move || {
            sh.turns.with(|t| {
                t.get(i).map(|t| t.variants.is_some()).unwrap_or(false)
            })
        }
    };
    view! {
        <button
            class=move || {
                format!(
                    "turn-read{}{}",
                    if inline() { " inline" } else { "" },
                    if loading() {
                        " loading"
                    } else if reading_this() {
                        " on"
                    } else {
                        ""
                    },
                )
            }
            data-tip=move || {
                if loading() {
                    "Loading the voice…"
                } else if reading_this() {
                    "Stop reading"
                } else {
                    "Read aloud"
                }
            }
            aria-label=move || {
                if loading() {
                    "Loading the voice — click to cancel"
                } else if reading_this() {
                    "Stop reading"
                } else {
                    "Read aloud"
                }
            }
            on:click=move |_| {
                let sh = sh_click.clone();
                if reading_this() || loading() {
                    // Automatic reading is the setting, so stopping it here
                    // turns the setting off; a manual read is just stopped.
                    if auto_reading() {
                        sh.clone().stop_auto_read();
                    } else {
                        crate::shared::voice::stop_speaking();
                        sh.reading_turn.set(None);
                        sh.read_loading.set(false);
                    }
                } else {
                    let text = sh
                        .turns
                        .with(|t| t.get(i).map(|t| t.content.clone()).unwrap_or_default());
                    sh.read_turn(i, text);
                }
            }
        >
            {move || {
                if loading() {
                    view! { <IconLoading /> }.into_any()
                } else if reading_this() {
                    view! { <IconStop /> }.into_any()
                } else {
                    view! { <IconSpeaker /> }.into_any()
                }
            }}
        </button>
    }
    .into_any()
}

/// The stepper through a turn's answers, "try again", and the read button when
/// it sits in this row.
fn variants_row(sh: Shell, i: usize) -> AnyView {
    let Some(turn) = sh.turns.with(|t| t.get(i).cloned()) else { return ().into_any() };
    let count = turn.variants.as_ref().map(|v| v.len()).unwrap_or(0);
    let at = turn.variant.unwrap_or(0);
    let noun = if turn.role == "assistant" { "answer" } else { "version" };
    let before_user = i > 0
        && sh.turns.with(|t| t.get(i - 1).map(|x| x.role == "user").unwrap_or(false));
    let sh_prev = sh.clone();
    let sh_next = sh.clone();
    let sh_remake = sh.clone();
    let sh_disabled = sh.clone();
    let sh_remake_disabled = sh.clone();
    let sh_streaming = sh.clone();
    let sh_inline = sh.clone();
    let disabled = move || {
        let sh = sh_disabled.clone();
        sh.streaming.get() || sh.answering.get().is_some() || sh.forking.get().is_some()
    };
    let stepper = (count > 1).then(|| {
        let sh_prev = sh_prev.clone();
        let sh_next = sh_next.clone();
        let disabled = disabled.clone();
        view! {
            <button
                type="button"
                class="variant-step"
                aria-label=format!("Previous {noun}")
                data-tip=format!("Previous {noun}")
                disabled=move || disabled() || at == 0
                on:click=move |_| {
                    let sh = sh_prev.clone();
                    leptos::task::spawn_local(async move {
                        sh.pick_variant(i, at.saturating_sub(1)).await;
                    });
                }
            >
                <IconChevron />
            </button>
            <span class="variant-count">{at + 1} " / " {count}</span>
            <button
                type="button"
                class="variant-step next"
                aria-label=format!("Next {noun}")
                data-tip=format!("Next {noun}")
                disabled=move || disabled() || at + 1 == count
                on:click=move |_| {
                    let sh = sh_next.clone();
                    leptos::task::spawn_local(async move {
                        sh.pick_variant(i, at + 1).await;
                    });
                }
            >
                <IconChevron />
            </button>
        }
    });
    view! {
        <div class="turn-variants">
            {stepper}
            {move || {
                let sh = sh_streaming.clone();
                (before_user && !sh.streaming.get()).then(|| {
                    let sh = sh_remake.clone();
                    view! {
                        <button
                            type="button"
                            class="remake"
                            data-tip="Try again — this answer is kept as a fork"
                            aria-label="Try again"
                            disabled=move || {
                                let sh = sh_remake_disabled.clone();
                                sh.answering.get().is_some() || sh.forking.get().is_some()
                            }
                            on:click=move |_| {
                                let sh = sh.clone();
                                let at = i.saturating_sub(1);
                                leptos::task::spawn_local(async move { sh.remake(at).await });
                            }
                        >
                            <IconRemake />
                            <span class="remake-label">"Try again"</span>
                        </button>
                    }
                })
            }}
            // Under a reply the read-aloud button sits in the row with "try
            // again" — the same row a message of the user's never gets.
            {move || {
                let sh = sh_inline.clone();
                let ready = sh.turns.with(|t| {
                    t.get(i)
                        .map(|t| t.role == "assistant" && !t.content.is_empty())
                        .unwrap_or(false)
                });
                (ready && !(sh.streaming.get() && i + 1 == sh.turns.with(|t| t.len())))
                    .then(|| read_button(sh, i))
            }}
        </div>
    }
    .into_any()
}

/// A message that never got an answer.
fn missing_reply(sh: Shell, i: usize) -> AnyView {
    view! {
        <div class="turn assistant missing-reply">
            {move || {
                let sh = sh.clone();
                if sh.answering.get() == Some(i) {
                    view! {
                        <span class="thinking">
                            "Writing the missing reply"
                            <span class="dots"></span>
                        </span>
                    }
                        .into_any()
                } else {
                    let sh_click = sh.clone();
                    let sh_disabled = sh.clone();
                    view! {
                        <>
                            "No reply was generated for this message."
                            <button
                                type="button"
                                class="btn"
                                disabled=move || {
                                    let sh = sh_disabled.clone();
                                    sh.streaming.get() || sh.answering.get().is_some()
                                }
                                on:click=move |_| {
                                    let sh = sh_click.clone();
                                    leptos::task::spawn_local(async move {
                                        sh.generate_missing(i).await;
                                    });
                                }
                            >
                                "Generate reply"
                            </button>
                        </>
                    }
                        .into_any()
                }
            }}
        </div>
    }
    .into_any()
}

/// The offer to download a voice, on the reply that had none.
fn voice_prompt(sh: Shell, i: usize) -> AnyView {
    // Tracked: the offer appears when the voice turns out not to be there, and
    // the closure that called this has to be woken by it.
    let Some(prompt) = sh.voice_prompt.get().filter(|p| p.turn == i) else {
        return ().into_any();
    };
    let mb = prompt.mb as i64;
    view! {
        <span class="queued-note">
            {move || {
                let sh = sh.clone();
                match sh.voice_fetch.get() {
                    Some(percent) => view! {
                        <>"Downloading the voice… " {percent as i64} "%"</>
                    }
                        .into_any(),
                    None => {
                        let sh_download = sh.clone();
                        let sh_no = sh.clone();
                        view! {
                            <>
                                "There is no voice to read this with."
                                <button
                                    class="btn"
                                    on:click=move |_| {
                                        let sh = sh_download.clone();
                                        let text = sh
                                            .turns
                                            .with(|t| {
                                                t.get(i).map(|t| t.content.clone()).unwrap_or_default()
                                            });
                                        sh.download_voice(i, text);
                                    }
                                >
                                    "Download the voice · " {mb} "MB"
                                </button>
                                <button
                                    class="btn"
                                    on:click=move |_| {
                                        let sh = sh_no.clone();
                                        sh.voice_prompt.set(None);
                                    }
                                >
                                    "Not now"
                                </button>
                            </>
                        }
                            .into_any()
                    }
                }
            }}
        </span>
    }
    .into_any()
}

/// The note on a message written with no model yet.
fn queued_note(sh: Shell, i: usize) -> AnyView {
    let last_queued = {
        let turns = sh.turns;
        Memo::new(move |_| {
            turns.with(|t| t.iter().rposition(|x| x.queued).map(|i| i as i64).unwrap_or(-1))
        })
    };
    view! {
        <span class="queued-note">
            {move || {
                let sh = sh.clone();
                (last_queued.get() == i as i64).then(|| view! {
                    <>
                        "Waiting for a model — it sends as soon as one is picked."
                        <button class="btn" on:click=move |_| {
                            let sh = sh.clone();
                            sh.show_models.set(true);
                        }>
                            "Pick a model"
                        </button>
                    </>
                })
            }}
            <button
                class="btn"
                on:click=move |_| {
                    let sh = sh.clone();
                    let text = sh
                        .turns
                        .with(|t| t.get(i).map(|t| t.content.clone()).unwrap_or_default());
                    sh.turns.update(|t| {
                        if i < t.len() {
                            t.remove(i);
                        }
                    });
                    sh.draft.update(|d| {
                        if d.is_empty() {
                            *d = text.clone();
                        }
                    });
                }
            >
                "Unsend"
            </button>
        </span>
    }
    .into_any()
}

/// Where the conversation will be filed: the folder it is talking to, and the
/// way to change it. It is the Notes list's last row (`NotesList`'s footer),
/// where it moved from above the composer; the picker it opens is the shell's
/// (`picking_folder`), so it works the same from wherever the list is shown.
pub(super) fn folder_banner(sh: &Shell) -> AnyView {
    let sh_banner = sh.clone();
    view! {
        <button
            class="folder-banner"
            data-tip=move || t("chat_folder_tip")
            style=move || {
                let sh = sh_banner.clone();
                format!("--folder-color: {}", folder_color(&sh.folder_name.get()))
            }
            on:click=move |ev: web_sys::MouseEvent| {
                let sh = sh_banner.clone();
                let Some(target) = ev.current_target() else { return };
                let target: web_sys::Element = target.unchecked_into();
                let r = target.get_bounding_client_rect();
                sh.folder_anchor.set(Some(crate::components::folders::Anchor {
                    x: r.left(),
                    y: r.top(),
                    w: r.width(),
                }));
                sh.picking_folder.set(true);
            }
        >
            {move || {
                let sh = sh_banner.clone();
                let name = sh.folder_name.get();
                let id = sh.folder_id.get();
                view! { <FolderMark name=name id=id size=20 /> }
            }}
            <span class="folder-banner-text">
                <span class="folder-banner-label">{move || t("chat_folder_label")}</span>
                <span class="folder-banner-name">
                    {move || {
                        let sh = sh_banner.clone();
                        sh.folder_name.get()
                    }}
                </span>
            </span>
            <span class="folder-banner-change">{move || t("chat_folder_change")}</span>
        </button>
    }
    .into_any()
}

/// What Send and Enter do. In the conversation they say the draft. In Edit the
/// draft is an instruction for the open note, and in Ask a question for the
/// notes; neither becomes a turn, so the conversation stays the writer's own
/// words.
fn submit(sh: Shell) {
    match sh.mode.get_untracked() {
        ChatMode::Chat => leptos::task::spawn_local(async move { sh.send().await }),
        ChatMode::Edit => leptos::task::spawn_local(async move { send_edit(sh).await }),
        ChatMode::Ask => send_ask(sh),
    }
}

/// Ask mode's send: put the draft to the notes as a question. The answer comes
/// up in the card above the box. With no model, or the model busy with another
/// answer, nothing is asked: the card says why and the question stays in the
/// box.
fn send_ask(sh: Shell) {
    let question = sh.draft.get_untracked().trim().to_string();
    if question.is_empty() {
        return;
    }
    // An answer still being written is left alone: the question waits in the box.
    if ask_card::is_busy() {
        notify(t("chat_ask_busy"));
        return;
    }
    let chat_busy = sh.streaming.get_untracked() || sh.answering.get_untracked().is_some();
    let has_model = sh.provider.get_untracked().is_some();
    if let Some(why) = ask_card::refusal(has_model, chat_busy) {
        ask_card::refuse(question, why, sh.draft);
        return;
    }
    sh.draft.set(String::new());
    leptos::task::spawn_local(async {
        let _ = record_chat_mode("ask").await;
    });
    ask_card::ask(question, sh.folder_id.get_untracked(), sh.draft);
}

/// Edit mode's send: have the model change the open note as the draft says.
/// The changes come back as tracked changes in the note, which says so in a
/// notice; a draft that could not be carried out is put back in the box.
async fn send_edit(sh: Shell) {
    let instruction = sh.draft.get_untracked().trim().to_string();
    if instruction.is_empty() || sh.editing_note.get_untracked() {
        return;
    }
    let Some(id) = sh.open_note.get_untracked() else {
        notify(t("chat_edit_no_note"));
        return;
    };
    let _ = sh.editing_note.try_set(true);
    let _ = sh.draft.try_set(String::new());
    leptos::task::spawn_local(async {
        let _ = record_chat_mode("edit").await;
    });
    match instruct_note(id, &instruction).await {
        Ok(done) => {
            let title = note_label(&done.title, "", &t("notes_untitled"));
            let mut said = match done.changes {
                0 => tv("chat_edit_none", &[("title", &title)]),
                1 => tv("chat_edit_done_one", &[("title", &title)]),
                n => tv("chat_edit_done", &[("n", &n), ("title", &title)]),
            };
            if done.skipped {
                said = format!("{said} {}", t("chat_edit_moved"));
            }
            notify(said);
        }
        Err(e) => {
            // Back in the box, so a request that failed is not typed twice.
            let _ = sh.draft.try_update(|d| {
                if d.is_empty() {
                    *d = instruction;
                }
            });
            warn(e);
        }
    }
    let _ = sh.editing_note.try_set(false);
}

/// The composer: the box and the buttons, and the mode pill that turns the box
/// from talking to asking the notes or editing the open note.
fn composer(sh: Shell) -> AnyView {
    let sh_value = sh.clone();
    let sh_key = sh.clone();
    let sh_placeholder = sh.clone();
    let sh_ghost = sh.clone();
    let sh_send = sh.clone();
    let sh_stop = sh.clone();
    let sh_new = sh.clone();
    let sh_done = sh.clone();
    let sh_mic = sh.clone();
    let sh_mic_change = sh.clone();

    view! {
        <div class="composer" data-mode=move || sh.mode.get().wire()>
            <ChatNotes reset=sh.rail_version auto=sh.auto_note />
            // In Edit the box changes the open note, and this row says so, or
            // says why it cannot (no note open), or that the model is at it. In
            // Ask it says the answer is shown, not said.
            {move || {
                match sh.mode.get() {
                    ChatMode::Chat => return ().into_any(),
                    ChatMode::Ask => {
                        return view! { <p class="composer-mode" role="status">{t("chat_ask_hint")}</p> }
                            .into_any();
                    }
                    ChatMode::Edit => {}
                }
                if sh.editing_note.get() {
                    return view! {
                        <p class="composer-mode busy" role="status" aria-live="polite">
                            <span class="spinner" aria-hidden="true"></span>
                            {move || t("chat_edit_working")}
                        </p>
                    }
                        .into_any();
                }
                let text = if sh.open_note.get().is_some() {
                    t("chat_edit_hint")
                } else {
                    t("chat_edit_no_note")
                };
                view! { <p class="composer-mode" role="status">{text}</p> }.into_any()
            }}
            <div class="composer-box">
                <div class="composer-field">
                    // Behind the box, in the same metrics, so the grey text wraps
                    // exactly where the typed text would. The typed part is
                    // there but invisible: it is what pushes the guess to the
                    // right place.
                    {move || {
                        let sh = sh_ghost.clone();
                        let rest = sh.ghost();
                        if rest.is_empty() {
                            return ().into_any();
                        }
                        view! {
                            <div class="composer-ghost" aria-hidden="true">
                                <span class="composer-ghost-typed">{sh.draft.get()}</span>
                                {rest}
                                <kbd>"Tab"</kbd>
                            </div>
                        }
                            .into_any()
                    }}
                    <textarea
                        node_ref=sh.input
                        prop:value=move || {
                            let sh = sh_value.clone();
                            sh.draft.get()
                        }
                        on:input=move |ev| {
                            let sh = sh_value.clone();
                            sh.draft.set(event_target_value(&ev));
                        }
                        on:keydown=move |ev: web_sys::KeyboardEvent| {
                            let sh = sh_key.clone();
                            // Undo first: it is the only shortcut here that must
                            // beat everything else, and it is the one people
                            // press without looking.
                            if (sh.undo.get_value())(&ev) {
                                return;
                            }
                            // Tab takes the guess. Only when there is one to
                            // take: otherwise Tab is still Tab, and moves focus
                            // out of the box the way it always has.
                            let guess = sh.ghost();
                            if ev.key() == "Tab" && !guess.is_empty() && !ev.shift_key() {
                                ev.prevent_default();
                                sh.draft.set(sh.suggestion.get_untracked());
                                return;
                            }
                            // Enter sends; Shift+Enter is a newline. This is a
                            // thinking tool — the cost of a stray send is low,
                            // the friction of reaching for a button is not.
                            if ev.key() == "Enter" && !ev.shift_key() {
                                ev.prevent_default();
                                submit(sh);
                            }
                        }
                        placeholder=move || {
                            let sh = sh_placeholder.clone();
                            if !sh.ghost().is_empty() { String::new() } else { sh.placeholder() }
                        }
                        rows="1"
                    ></textarea>
                </div>
                <div class="bar">
                    // Outside a call, dictation fills the box and never sends:
                    // the user edits before anything becomes a turn, which keeps
                    // a misheard word from becoming a quote that looks
                    // authoritative. In a call there is nowhere to edit, so
                    // `heard_phrase` sends after a pause instead.
                    <Mic
                        on_phrase=Callback::new({
                            let sh = sh_mic.clone();
                            move |text: String| sh.clone().heard_phrase(text)
                        })
                        on_speaking=Callback::new({
                            let sh = sh_mic.clone();
                            move |on: bool| sh.hearing.set(on)
                        })
                        disabled=Signal::from(sh.streaming)
                        timeout_seconds=Signal::from(sh.mic_timeout)
                        on_timeout_change=Callback::new(move |secs: f64| {
                            let sh = sh_mic_change.clone();
                            sh.mic_timeout.set(secs);
                            leptos::task::spawn_local(async move {
                                sh.patch(move |s| s.mic_timeout_seconds = secs).await;
                            });
                        })
                    />
                    // What the box does with what is sent: ask the notes, change
                    // the open note, or talk. The pill names the mode; its menu
                    // opens above it.
                    <ModeMenu
                        mode=sh.mode
                        on_chosen=Callback::new(move |()| sh.focus_input())
                    />
                    <span class="spacer"></span>

                    {move || {
                        let sh = sh_send.clone();
                        // Stop belongs to an answer being written, which edit
                        // mode is not part of.
                        if sh.streaming.get() && sh.mode.get() != ChatMode::Edit {
                            let sh = sh_stop.clone();
                            view! {
                                <button
                                    class="btn grow"
                                    data-tip=move || t("chat_stop_tip")
                                    on:click=move |_| {
                                        let sh = sh.clone();
                                        sh.stop_answering();
                                    }
                                >
                                    <IconStop />
                                    <span class="btn-label">{move || t("chat_stop")}</span>
                                </button>
                            }
                                .into_any()
                        } else {
                            let sh_click = sh.clone();
                            view! {
                                <button
                                    class="btn btn-send grow"
                                    on:click=move |_| submit(sh_click)
                                    disabled=move || {
                                        let sh = sh.clone();
                                        sh.draft.with(|d| d.trim().is_empty())
                                            || (sh.mode.get() == ChatMode::Edit
                                                && (sh.editing_note.get() || sh.open_note.get().is_none()))
                                    }
                                    data-tip=move || match sh.mode.get() {
                                        ChatMode::Edit => t("chat_edit_send_tip"),
                                        ChatMode::Ask => t("chat_ask_send_tip"),
                                        ChatMode::Chat => t("chat_send_tip"),
                                    }
                                >
                                    <IconReturn />
                                    <span class="btn-label">"Send"</span>
                                </button>
                            }
                                .into_any()
                        }
                    }}
                    {move || {
                        let sh = sh_new.clone();
                        if sh.turns.with(|t| t.is_empty()) {
                            return ().into_any();
                        }
                        let sh_click = sh.clone();
                        view! {
                            <button
                                class="btn"
                                data-tip="Start a new conversation — this one stays in the rail"
                                on:click=move |_| {
                                    let sh = sh_click.clone();
                                    leptos::task::spawn_local(async move { sh.start_new().await });
                                }
                                disabled=move || {
                                    let sh = sh.clone();
                                    sh.streaming.get() || sh.ending.get()
                                }
                            >
                                "New"
                            </button>
                        }
                            .into_any()
                    }}
                    {move || {
                        let sh = sh_done.clone();
                        if sh.turns.with(|t| t.is_empty()) {
                            return ().into_any();
                        }
                        let sh_click = sh.clone();
                        let sh_busy = sh.clone();
                        let sh_label = sh.clone();
                        let sh_spinner = sh.clone();
                        view! {
                            <button
                                class=move || {
                                    let sh = sh_busy.clone();
                                    if sh.ending.get() { "btn busy" } else { "btn" }
                                }
                                data-tip=move || t("chat_make_note_tip")
                                on:click=move |_| {
                                    let sh = sh_click.clone();
                                    leptos::task::spawn_local(async move { sh.done().await });
                                }
                                disabled=move || {
                                    let sh = sh_busy.clone();
                                    sh.streaming.get() || sh.ending.get()
                                }
                                aria-busy=move || sh_busy.ending.get().to_string()
                            >
                                {move || {
                                    let sh = sh_spinner.clone();
                                    sh.ending.get().then(|| view! {
                                        <span class="spinner" aria-hidden="true"></span>
                                    })
                                }}
                                {move || {
                                    let sh = sh_label.clone();
                                    if sh.ending.get() {
                                        t("chat_making_note")
                                    } else {
                                        t("chat_make_note")
                                    }
                                }}
                            </button>
                        }
                            .into_any()
                    }}
                </div>
            </div>
        </div>
    }
    .into_any()
}

/// A menu, with or without its top edge given.
///
/// `above` is an optional prop on the ported menu, so the two cases are two
/// views rather than one with a value that may not be there.
fn context_menu(
    x: f64,
    y: f64,
    above: Option<f64>,
    items: Vec<MenuItem>,
    on_close: Callback<()>,
    labelled: bool,
    centered: bool,
) -> AnyView {
    match above {
        Some(above) => view! {
            <ContextMenu
                x=x
                y=y
                above=above
                items=items
                on_close=on_close
                labelled=labelled
                centered=centered
            />
        }
        .into_any(),
        None => view! {
            <ContextMenu x=x y=y items=items on_close=on_close labelled=labelled centered=centered />
        }
        .into_any(),
    }
}

fn head_menu(sh: Shell) -> AnyView {
    view! {
        {move || {
            let sh = sh.clone();
            let menu = sh.head_menu.get()?;
            let session = sh.resumed.get()?;
            let archived = session.archived;
            let sh_close = sh.clone();
            let sh_rename = sh.clone();
            let sh_move = sh.clone();
            let sh_changed = sh.clone();
            let sh_error = sh.clone();
            let items = session_menu_items(
                &session,
                Callback::new(move |(_id, current): (i64, String)| {
                    let sh = sh_rename.clone();
                    sh.head_rename.set(Some(current));
                }),
                Callback::new(move |id: i64| {
                    let sh = sh_move.clone();
                    sh.head_moving.set(Some(id));
                }),
                Callback::new(move |change: SessionChange| {
                    // Archived or deleted, it is no longer the conversation
                    // being had, so the chat starts over rather than showing
                    // something that is gone.
                    if change == SessionChange::Read {
                        return;
                    }
                    if change == SessionChange::Archived && archived {
                        return;
                    }
                    let sh = sh_changed.clone();
                    leptos::task::spawn_local(async move { sh.start_new().await });
                }),
                Callback::new(move |e: String| {
                    let sh = sh_error.clone();
                    sh.set_error(e);
                }),
                None,
            );
            let close = Callback::new(move |()| sh_close.head_menu.set(None));
            Some(context_menu(menu.x, menu.y, menu.above, items, close, true, true))
        }}
    }
    .into_any()
}

fn head_moving(sh: Shell) -> AnyView {
    view! {
        {move || {
            let sh = sh.clone();
            let id = sh.head_moving.get()?;
            let sh_close = sh.clone();
            Some(view! {
                <MoveTo
                    session_ids=vec![id]
                    on_done=Callback::new(|_folder| ())
                    on_close=Callback::new(move |()| sh_close.head_moving.set(None))
                />
            })
        }}
    }
    .into_any()
}

fn turn_menu(sh: Shell) -> AnyView {
    view! {
        {move || {
            let sh = sh.clone();
            let menu = sh.turn_menu.get()?;
            let turns = sh.turns.get_untracked();
            let turn = turns.get(menu.index).cloned();
            let after = turns.get(menu.index + 1).cloned();
            let sh_close = sh.clone();
            let mut items = Vec::new();

            // First, and without a confirmation: it is the one thing here that
            // changes nothing.
            let text = menu.text.clone();
            items.push(MenuItem::new("Copy", Callback::new(move |()| copy_text(&text))));

            if !menu.copy_only {
                if turn.as_ref().map(|t| t.role == "assistant").unwrap_or(false)
                    && !menu.text.is_empty()
                {
                    let sh = sh.clone();
                    let text = menu.text.clone();
                    let selected = menu.selected.clone();
                    let index = menu.index;
                    let last = index + 1 == turns.len();
                    items.push(MenuItem::new(
                        if selected.is_some() { "Expand on this part" } else { "Expand on that" },
                        Callback::new(move |()| {
                            let said = match &selected {
                                Some(part) => {
                                    format!("Expand on this part of your answer: \"{part}\"")
                                }
                                None if last => "Expand on that.".to_string(),
                                None => {
                                    format!("Expand on this answer you gave earlier: \"{text}\"")
                                }
                            };
                            let sh = sh.clone();
                            leptos::task::spawn_local(async move {
                                sh.send_text(said, false, None, false, false).await;
                            });
                        }),
                    ));
                }
                // Forking: after an answer, say something else next; at a
                // message of the user's, have it answered again.
                let is_answer = turn.as_ref().map(|t| t.role == "assistant").unwrap_or(false);
                let next_is_user = after.as_ref().map(|t| t.role == "user").unwrap_or(false);
                let is_user = turn.as_ref().map(|t| t.role == "user").unwrap_or(false);
                let next_is_answer = after
                    .as_ref()
                    .map(|t| t.role == "assistant" && !t.content.is_empty())
                    .unwrap_or(false);
                if is_answer && next_is_user {
                    let sh = sh.clone();
                    let index = menu.index;
                    items.push(MenuItem::new(
                        "Fork from here",
                        Callback::new(move |()| {
                            let sh = sh.clone();
                            leptos::task::spawn_local(async move { sh.fork_here(index).await });
                        }),
                    ));
                } else if is_user && next_is_answer {
                    let sh = sh.clone();
                    let index = menu.index;
                    items.push(MenuItem::new(
                        "Fork here — answer again",
                        Callback::new(move |()| {
                            let sh = sh.clone();
                            leptos::task::spawn_local(async move { sh.remake(index).await });
                        }),
                    ));
                }
                // Useful for a long answer half-heard in a call, and the only
                // way to hear one again at all.
                {
                    let sh = sh.clone();
                    let index = menu.index;
                    let text = menu.text.clone();
                    items.push(MenuItem::new(
                        "Read it aloud",
                        Callback::new(move |()| {
                            let sh = sh.clone();
                            sh.read_turn(index, text.clone());
                        }),
                    ));
                }
                {
                    let sh = sh.clone();
                    let index = menu.index;
                    items.push(
                        MenuItem::new(
                            "Delete this message",
                            Callback::new(move |()| {
                                let sh = sh.clone();
                                sh.turn_action
                                    .set(Some(TurnAction { index, kind: TurnActionKind::Delete }));
                            }),
                        )
                        .danger(),
                    );
                }
                if menu.index + 1 < turns.len() {
                    let sh = sh.clone();
                    let index = menu.index;
                    items.push(MenuItem::new(
                        "Go back to before this message",
                        Callback::new(move |()| {
                            let sh = sh.clone();
                            sh.turn_action
                                .set(Some(TurnAction { index, kind: TurnActionKind::Rewind }));
                        }),
                    ));
                }
            }
            let close = Callback::new(move |()| {
                let sh = sh_close.clone();
                sh.turn_menu.set(None);
            });
            Some(context_menu(menu.x, menu.y, menu.above, items, close, false, false))
        }}
    }
    .into_any()
}

fn turn_confirmation(sh: Shell) -> AnyView {
    view! {
        {move || {
            let sh = sh.clone();
            let action = sh.turn_action.get()?;
            let title = if action.kind == TurnActionKind::Delete {
                "Delete this message?"
            } else {
                "Go back to before this message? Everything said after it goes too."
            };
            let sh_confirm = sh.clone();
            let sh_cancel = sh.clone();
            Some(view! {
                <Confirm
                    title=title.to_string()
                    danger=true
                    on_confirm=Callback::new(move |()| {
                        let sh = sh_confirm.clone();
                        leptos::task::spawn_local(async move {
                            sh.confirm_turn_action().await;
                        });
                    })
                    on_cancel=Callback::new(move |()| sh_cancel.turn_action.set(None))
                />
            })
        }}
    }
    .into_any()
}

fn file_warning(sh: Shell) -> AnyView {
    view! {
        {move || {
            let sh = sh.clone();
            let warning = sh.file_warning.get()?;
            let here = sh.folder_name.get();
            let sh_here = sh.clone();
            let sh_in = sh.clone();
            let sh_cancel = sh.clone();
            Some(view! {
                <FolderMismatch
                    folders=warning.folders.clone()
                    here=here
                    on_file_here=Callback::new(move |()| sh_here.clone().file_here_anyway())
                    on_file_in=Callback::new(move |id: i64| sh_in.clone().file_into(id))
                    on_cancel=Callback::new(move |()| sh_cancel.file_warning.set(None))
                />
            })
        }}
    }
    .into_any()
}

fn forking_notice(sh: Shell) -> AnyView {
    view! {
        {move || {
            let sh = sh.clone();
            sh.forking.get()?;
            let sh_cancel = sh.clone();
            Some(view! {
                <div class="fork-point">
                    <IconBranch />
                    <span>
                        "Forking here — what came next is kept as a fork. Say where to go instead."
                    </span>
                    <button
                        class="btn"
                        disabled=move || {
                            let sh = sh_cancel.clone();
                            sh.streaming.get()
                        }
                        on:click=move |_| {
                            let sh = sh_cancel.clone();
                            sh.restore_remade();
                        }
                    >
                        "Cancel"
                    </button>
                </div>
            })
        }}
    }
    .into_any()
}

/// The window's height, in pixels — the bottom edge to flip a menu above.
fn viewport_height() -> f64 {
    js_sys::Reflect::get(&window(), &JsValue::from_str("innerHeight"))
        .ok()
        .and_then(|v| v.as_f64())
        .unwrap_or(0.0)
}

/// A line above the composer naming the notes the chat is talking about, when
/// there are any, with a way to let go of them. The chat is grounded in them
/// only while this shows: the backend lets go itself when a new conversation
/// starts, which is what `reset` — moved by filing one — is here to catch.
///
/// When one of them is attached because it is open in the editor (`auto`), it is
/// named first and the chip says so; taking the chip off detaches it, and it
/// stays off until a different note opens (`shared::chat_context`).
#[component]
fn ChatNotes(reset: RwSignal<usize>, #[prop(into)] auto: Signal<Option<i64>>) -> impl IntoView {
    let attached = RwSignal::new(Vec::<NoteSummary>::new());
    let refresh = move || {
        leptos::task::spawn_local(async move {
            if let Ok(list) = chat_notes().await {
                let _ = attached.try_set(list);
            }
        });
    };
    // Runs once as the pane is built, and again each time a conversation is
    // filed.
    Effect::new(move |_| {
        reset.track();
        refresh();
    });
    on_bus!(CHAT_NOTES_CHANGED, move |()| refresh());
    let clear = move |_| {
        leptos::task::spawn_local(async move {
            if let Err(e) = set_chat_notes(&[]).await {
                warn(e);
            }
        });
    };

    view! {
        {move || {
            let open = auto.get();
            let list = auto_first(attached.get(), |n| n.id, open);
            let first = list.first().map(|n| note_label(&n.title, &n.preview, &t("notes_untitled")))?;
            let is_open = open.is_some_and(|a| list.first().is_some_and(|n| n.id == a));
            let more = list.len() - 1;
            let mut text = tv("notes_chat_about", &[("first", &first)]);
            if more > 0 {
                text.push_str(&format!(" +{more}"));
            }
            Some(view! {
                <div class="nt-chat-line">
                    <div class="nt-chat-chip">
                        <span class="nt-chat-chip-text">{text}</span>
                        {is_open
                            .then(|| view! {
                                <span class="nt-chat-chip-auto">{t("chat_note_auto")}</span>
                            })}
                        <button
                            type="button"
                            class="nt-chat-chip-x"
                            data-tip=t("notes_chat_clear")
                            aria-label=t("notes_chat_clear")
                            on:click=clear
                        >
                            <IconClose />
                        </button>
                    </div>
                </div>
            })
        }}
    }
}
