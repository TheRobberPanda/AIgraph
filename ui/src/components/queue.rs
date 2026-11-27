//! What is waiting to be read, and the moment reading is agreed to. Was
//! `Queue.tsx`.
//!
//! Reading a note costs minutes of a model's time and produces ideas that then
//! have to be dealt with — so it is a thing to confirm, not something that
//! starts the second a note is written. This is that confirmation, and it is
//! also the place to set one aside without reading it.
//!
//! The map is made from notes, so every row here is a note: the words of it not
//! yet mapped, listed under its title. (Behind the row is the note's hidden
//! source session, a log of what was mapped; a conversation is never listed, it
//! waits as the note it became.)
//!
//! Rows start as titles. A click shows how the note starts, a second shows all of
//! what was mapped of it, a third folds it back. The one being read shows what
//! the model has found so far beside it, as it writes.
//!
//! Nothing here is deleted. A note put aside moves to the Archived window.

use std::collections::HashMap;

use leptos::html;
use leptos::prelude::*;

use crate::components::deep::ConversationFile;
use crate::components::definitions::NoIdeas;
use crate::components::kit::{ArmedButton, Sheet};
use crate::components::lists::WindowedList;
use crate::format::{copy_text, long_date, parse_ms};
use crate::icons::{IconArchive, IconBook, IconChevron};
use crate::shared::chat::{list_sessions, set_session_archived, SessionSummary};
use crate::shared::hooks::{interval_scoped, timeout_scoped};
use crate::shared::i18n::{t, tv};
use crate::shared::ideas::{
    extraction_progress, extraction_trouble, pace, pending_sessions, stop_digest, wire_log,
    ExtractionProgress, Stalled, WireRequest, EXTRACTION_PROGRESS,
};
use crate::shared::live_read::parse_live_read;
use crate::shared::notes::archive_note;
use crate::shared::settings::{active_models, ActiveModels};
use crate::shared::views::{conversation_view, ConversationView};
use crate::tauri::listen_scoped;

/// Past this many, a read is worth a word about cost before it starts.
const MANY: usize = 100;
const LOCAL_LABELS: [&str; 3] = ["Ollama", "LM Studio", "In the app"];

/// What a read ends with when Stop was pressed; `STOPPED_READ` in commands.rs.
const STOPPED_READ: &str = "stopped before it finished";

/// How much of a note a row shows: 0 its title, 1 its start, 2 all that was
/// mapped of it.
const DEPTH_TIP: [&str; 3] =
    ["Show how it starts", "Show all that was mapped of it", "Fold it back to the title"];

/// A note's name when it has no title yet: its first line.
fn title_of(s: &SessionSummary) -> String {
    if !s.title.trim().is_empty() {
        return s.title.clone();
    }
    let first: String =
        s.opening.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").chars().take(90).collect();
    if first.is_empty() { format!("Note {}", s.id) } else { first }
}

/// When the note was begun, and how many paragraphs of it are in the log.
fn when_and_turns(s: &SessionSummary) -> String {
    let when = if s.started_at.is_empty() { String::new() } else { long_date(&s.started_at) };
    let n = s.turn_count;
    format!("{when} · {n} paragraph{}", if n == 1 { "" } else { "s" })
}

#[component]
pub fn Queue(
    /// Only this folder's notes; all of them when absent.
    #[prop(optional, into)]
    folder: Option<i64>,
    on_close: Callback<()>,
    on_changed: Callback<()>,
    /// Map the folder's notes and begin reading them, once confirmed.
    on_digest: Callback<()>,
    /// Open the model picker, to read a big backlog with something cheaper.
    #[prop(optional, into)]
    on_pick_model: Option<Callback<()>>,
) -> impl IntoView {
    // "Read these now" pressed over a backlog big enough to warn about.
    let warn_many = RwSignal::new(false);
    let models = RwSignal::new(None::<ActiveModels>);
    let rows = RwSignal::new(None::<Vec<SessionSummary>>);
    let error = RwSignal::new(None::<String>);
    // What went wrong, and what is still going.
    let trouble = RwSignal::new(Vec::<Stalled>::new());
    let progress = RwSignal::new(None::<ExtractionProgress>);
    // Which reason was just copied, so the button can say so briefly.
    let copied = RwSignal::new(None::<i64>);
    let depth = RwSignal::new(HashMap::<i64, u8>::new());
    // Whole conversations, fetched the first time one is opened all the way.
    // `None` while one is on its way.
    let full = RwSignal::new(HashMap::<i64, Option<ConversationView>>::new());
    // The failures, folded away until asked for.
    let errors_open = RwSignal::new(false);
    // The model's reply to the read in flight, as far as it has got.
    let wire = RwSignal::new(None::<WireRequest>);
    // Read already, and nothing came of them: listed from here, not the
    // rail, whose head is the folder's name's room.
    let empty = RwSignal::new(Vec::<SessionSummary>::new());
    let empty_open = RwSignal::new(false);
    let open_file = RwSignal::new(None::<i64>);

    leptos::task::spawn_local(async move {
        if let Ok(m) = active_models().await {
            let _ = models.try_set(Some(m));
        }
    });

    let refresh_empty = move || {
        leptos::task::spawn_local(async move {
            if let Ok(all) = list_sessions(folder).await {
                let none: Vec<SessionSummary> = all
                    .into_iter()
                    .filter(|s| {
                        !s.archived
                            && !s.reread_queued
                            && s.idea_count == 0
                            && s.extract_state != "pending"
                            && s.extract_state != "extracting"
                    })
                    .collect();
                let _ = empty.try_set(none);
            }
        });
    };
    refresh_empty();

    let in_folder = move |all: Vec<SessionSummary>| -> Vec<SessionSummary> {
        match folder {
            Some(f) => all.into_iter().filter(|s| s.folder_id == f).collect(),
            None => all,
        }
    };
    let reload_rows = move |loud: bool| {
        leptos::task::spawn_local(async move {
            match pending_sessions().await {
                Ok(r) => {
                    let _ = rows.try_set(Some(in_folder(r)));
                }
                Err(e) if loud => {
                    let _ = error.try_set(Some(e));
                }
                Err(_) => {}
            }
        });
        leptos::task::spawn_local(async move {
            if let Ok(t) = extraction_trouble().await {
                let _ = trouble.try_set(t);
            }
        });
    };
    let refresh = move || {
        reload_rows(true);
        leptos::task::spawn_local(async move {
            if let Ok(p) = extraction_progress().await {
                let _ = progress.try_set(Some(p));
            }
        });
    };
    refresh();

    // Live, not a snapshot. This panel opened, read the state once and then
    // sat there — so a conversation that failed while it was open never
    // appeared. Every progress event is also the moment something may have
    // changed here.
    let reading_now = StoredValue::new(None::<i64>);
    listen_scoped(EXTRACTION_PROGRESS, move |p: ExtractionProgress| {
        let at = p.running.as_ref().map(|r| r.session_id);
        let _ = progress.try_set(Some(p));
        if reading_now.try_get_value() == Some(at) {
            return;
        }
        let _ = reading_now.try_set_value(at);
        reload_rows(false);
    });

    // The reply is only on the wire log, so while a read runs it is polled.
    // A request from before this read started is not this read's reply.
    let running = Memo::new(move |_| {
        progress.with(|p| {
            let r = p.as_ref()?.running.as_ref()?;
            Some((r.session_id, parse_ms(&r.started_at)))
        })
    });
    let running_id = Memo::new(move |_| running.get().map(|(id, _)| id));
    Effect::new(move |_| {
        let Some((_, since)) = running.get() else {
            wire.set(None);
            return;
        };
        let poll = move || {
            leptos::task::spawn_local(async move {
                if let Ok(w) = wire_log().await {
                    let ours = w.request.filter(|r| since.is_none_or(|s| r.started_ms >= s - 2000.0));
                    let _ = wire.try_set(ours);
                }
            });
        };
        poll();
        interval_scoped(700, poll);
    });

    let cycle = move |id: i64| {
        let next = (depth.with_untracked(|d| d.get(&id).copied().unwrap_or(0)) + 1) % 3;
        if next == 2 && !full.with_untracked(|f| f.contains_key(&id)) {
            full.update(|f| {
                f.insert(id, None);
            });
            leptos::task::spawn_local(async move {
                match conversation_view(id).await {
                    Ok(v) => {
                        let _ = full.try_update(|f| {
                            f.insert(id, Some(v));
                        });
                    }
                    Err(e) => {
                        let _ = error.try_set(Some(e));
                        let _ = full.try_update(|f| {
                            f.remove(&id);
                        });
                    }
                }
            });
        }
        depth.update(|d| {
            d.insert(id, next);
        });
    };

    // Setting a row aside sets its note aside: the log follows the note.
    let archive = move |id: i64| {
        let note = rows.with_untracked(|r| {
            r.iter().flatten().find(|s| s.id == id).and_then(|s| s.note_id)
        });
        leptos::task::spawn_local(async move {
            let done = match note {
                Some(note) => archive_note(note, true).await,
                None => set_session_archived(id, true).await,
            };
            match done {
                Ok(()) => {
                    refresh();
                    on_changed.run(());
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    // The one being read is not part of the queue any more — it is what the
    // page is about while it runs. It is lifted out into its own box above
    // the list rather than sitting at the top of it, where it was one row
    // among hundreds and could be folded, opened out, or scrolled past.
    //
    // The ones that failed stay in the list: a failed read is still waiting,
    // and will be tried again.
    let reading = Memo::new(move |_| {
        let id = running_id.get()?;
        rows.with(|r| r.iter().flatten().find(|s| s.id == id).cloned())
    });
    let shown = move |reread: bool| {
        let at = running_id.get();
        rows.with(|r| {
            r.iter()
                .flatten()
                .filter(|s| Some(s.id) != at && s.reread_queued == reread)
                .cloned()
                .collect::<Vec<_>>()
        })
    };
    // Split so queued re-reads get their own heading. They are already-read
    // conversations, and reading down the list a person should be able to
    // tell which is which.
    let first_reads = Memo::new(move |_| shown(false));
    let rereads = Memo::new(move |_| shown(true));
    let count = move || rows.with(|r| r.as_ref().map(Vec::len));

    // The sheet's own scroller, which the windowed list measures against.
    let scroller = NodeRef::<html::Div>::new();
    // A row opened out is taller than a folded one, and the window is drawn
    // on the assumption that every row is the same height. One opening is
    // rare and deliberate, so the whole list comes back while it is open.
    let any_open = Memo::new(move |_| depth.with(|d| d.values().any(|d| *d > 0)));

    // One waiting conversation.
    let row = move |s: SessionSummary, _last: bool| {
        let id = s.id;
        let opening = StoredValue::new(s.opening.trim().to_string());
        let d = Memo::new(move |_| depth.with(|d| d.get(&id).copied().unwrap_or(0)));
        let failed = Memo::new(move |_| trouble.with(|t| t.iter().find(|t| t.session_id == id).cloned()));
        view! {
            <li class="queue-item">
                <div class="queue-body">
                    <div class="queue-line">
                        <button
                            class="queue-toggle"
                            aria-expanded=move || (d.get() > 0).to_string()
                            data-tip=move || DEPTH_TIP[usize::from(d.get())]
                            on:click=move |_| cycle(id)
                        >
                            <IconChevron attr:class=move || format!("queue-chevron d{}", d.get()) />
                            <span class="queue-title">{title_of(&s)}</span>
                            <span class="row-meta">{when_and_turns(&s)}</span>
                        </button>
                        {move || {
                            failed.get().map(|f| {
                                let said = match f.retry_in_minutes {
                                    Some(m) if m > 0.0 => format!("failed · again in {m} min"),
                                    _ => "failed last time".to_string(),
                                };
                                view! {
                                    <span class="tag warn" data-tip=f.error on:click=move |_| errors_open.set(true)>
                                        {said}
                                    </span>
                                }
                            })
                        }}
                        <span class="chat-actions">
                            <ArmedButton
                                tip="Set it aside without reading it"
                                on_fire=Callback::new(move |()| archive(id))
                            >
                                <IconArchive />
                            </ArmedButton>
                        </span>
                    </div>
                    {move || match d.get() {
                        1 => {
                            let o = opening.get_value();
                            (!o.is_empty()).then(|| view! { <p class="queue-opening">{o}</p> }.into_any())
                        }
                        2 => {
                            Some(
                                match full.with(|f| f.get(&id).cloned().flatten()) {
                                    None => {
                                        let o = opening.get_value();
                                        view! {
                                            <p class="queue-opening full">
                                                {if o.is_empty() { "Loading…".to_string() } else { o }}
                                            </p>
                                        }
                                            .into_any()
                                    }
                                    Some(conv) => {
                                        view! {
                                            <div class="queue-full">
                                                {conv
                                                    .turns
                                                    .iter()
                                                    .map(|turn| {
                                                        let text: String = turn
                                                            .segments
                                                            .iter()
                                                            .map(|g| g.text.as_str())
                                                            .collect();
                                                        view! {
                                                            <p class=format!("queue-turn {}", turn.role)>
                                                                <span class="queue-role">
                                                                    {if turn.role == "user" { "You" } else { "AI" }}
                                                                </span>
                                                                {text}
                                                            </p>
                                                        }
                                                    })
                                                    .collect::<Vec<_>>()}
                                            </div>
                                        }
                                            .into_any()
                                    }
                                },
                            )
                        }
                        _ => None,
                    }}
                </div>
            </li>
        }
    };

    let read_all = move || {
        on_digest.run(());
        on_close.run(());
    };
    let is_running = move || progress.with(|p| p.as_ref().is_some_and(|p| p.running.is_some()));
    let stopping = move || progress.with(|p| p.as_ref().is_some_and(|p| p.stopping));

    view! {
        <Sheet on_close=on_close>
            <div class="pane-inner" node_ref=scroller>
                <header class="head">
                    <button class="btn" on:click=move |_| on_close.run(())>
                        {move || t("back")}
                    </button>
                    <h1>{move || t("queue_title")}</h1>
                    <span class="muted">
                        {move || match count() {
                            None => t("queue_loading"),
                            Some(n) => tv("queue_count", &[("n", &n)]),
                        }}
                    </span>
                    <Show when=move || !empty.with(Vec::is_empty)>
                        <button
                            class="rail-toggle rail-clear"
                            data-tip=move || t("rail_no_ideas_tip")
                            on:click=move |_| empty_open.set(true)
                        >
                            {move || tv("rail_no_ideas", &[("n", &empty.with(Vec::len))])}
                        </button>
                    </Show>
                    // Top right, where the eye ends up after reading down
                    // the header. While a read runs, this is where it is
                    // stopped. The Map ideas button above the map brings you here
                    // rather than stopping on the spot: the thing you press
                    // to start should not also be the thing that throws away
                    // two minutes of a model's work in one slip.
                    {move || {
                        if is_running() {
                            view! {
                                <button
                                    class="btn danger head-end"
                                    disabled=stopping
                                    data-tip="Reading stops after the note it is on — never halfway through one"
                                    on:click=move |_| {
                                        leptos::task::spawn_local(async move {
                                            if let Err(e) = stop_digest().await {
                                                let _ = error.try_set(Some(e));
                                            }
                                        });
                                    }
                                >
                                    {move || if stopping() { t("queue_stopping") } else { t("queue_stop") }}
                                </button>
                            }
                                .into_any()
                        } else if count().is_some_and(|n| n > 0) {
                            view! {
                                <button
                                    class="btn btn-send head-end"
                                    on:click=move |_| {
                                        let n = rows.with_untracked(|r| r.as_ref().map_or(0, Vec::len));
                                        if n >= MANY && !warn_many.get_untracked() {
                                            warn_many.set(true);
                                            return;
                                        }
                                        read_all();
                                    }
                                >
                                    <IconBook />
                                    "Read these now"
                                </button>
                            }
                                .into_any()
                        } else {
                            ().into_any()
                        }
                    }}
                </header>

                {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

                {move || {
                    let n = count().filter(|_| warn_many.get())?;
                    Some(many_warning(
                        n,
                        models.get(),
                        Callback::new(move |()| read_all()),
                        on_pick_model.map(|pick| {
                            Callback::new(move |()| {
                                warn_many.set(false);
                                pick.run(());
                            })
                        }),
                        Callback::new(move |()| warn_many.set(false)),
                    ))
                }}

                // What is happening, in the place people come to when it
                // looks like nothing is. Reading stops between
                // conversations, backs off after a failure, and both are
                // invisible from the button.
                <Show when=move || !is_running()>
                    <div class="state-panel">
                        {move || {
                            let Some(last) = progress.with(|p| p.as_ref().and_then(|p| p.last.clone())) else {
                                return view! { <p class="blurb">{move || t("queue_idle")}</p> }.into_any();
                            };
                            let stopped = last.error.as_deref() == Some(STOPPED_READ);
                            let rest = if stopped {
                                " and was stopped. It is back in the queue.".to_string()
                            } else if last.error.is_some() {
                                // That it failed is said on the status bar
                                // when it happens, and why is said below
                                // under "Would not read" — a third copy here
                                // only repeats the bad news without the
                                // reason.
                                ".".to_string()
                            } else {
                                let rate = last
                                    .wrote_per_second
                                    .map(|w| format!(" · {} tok/s", w.round()))
                                    .unwrap_or_default();
                                format!(
                                    " and found {} {}{rate}.",
                                    last.ideas,
                                    if last.ideas == 1 { "idea" } else { "ideas" },
                                )
                            };
                            view! {
                                <p class="blurb">
                                    "Not reading anything. Last read " {if stopped { "ran" } else { "took" }} " "
                                    {last.seconds} "s" {rest}
                                </p>
                            }
                                .into_any()
                        }}
                    </div>
                </Show>

                // Static on purpose: no chevron to fold it, no opening to
                // cycle through, nothing to set aside. While a conversation
                // is being read there is nothing useful to do to it, and a
                // control that only ever says no is worse than no control.
                {move || {
                    let s = reading.get()?;
                    let opening = s.opening.trim().to_string();
                    Some(view! {
                        <section class="queue-reading" aria-live="polite">
                            <div class="queue-reading-line">
                                <span class="queue-reading-label">{move || t("queue_reading_now")}</span>
                                <span class="queue-title">{title_of(&s)}</span>
                                <span class="row-meta">{when_and_turns(&s)}</span>
                            </div>
                            {(!opening.is_empty()).then(|| view! { <p class="queue-opening">{opening}</p> })}
                            {move || live_panel(wire.get(), progress.get())}
                        </section>
                    })
                }}

                <Show
                    when=move || {
                        !(count().is_some() && first_reads.with(Vec::is_empty) && rereads.with(Vec::is_empty)
                            && trouble.with(Vec::is_empty) && reading.with(Option::is_none))
                    }
                    fallback=move || view! { <p class="empty">{move || t("queue_empty")}</p> }
                >
                    <Show when=move || !first_reads.with(Vec::is_empty)>
                        <h2 class="queue-subhead">
                            "Read for the first time · " {move || first_reads.with(Vec::len)}
                        </h2>
                        <WindowedList scroller=scroller class="queue-list" list=first_reads off=any_open row=row />
                    </Show>
                    <Show when=move || !rereads.with(Vec::is_empty)>
                        <h2 class="queue-subhead">
                            "Read again · " {move || rereads.with(Vec::len)}
                            <span class="queue-subhead-note">"keeps what they found until the new read lands"</span>
                        </h2>
                        <WindowedList scroller=scroller class="queue-list" list=rereads off=any_open row=row />
                    </Show>
                </Show>

                // At the bottom, where the queue puts them: a conversation
                // that failed is read after everything that has not. Folded
                // and greyed, so one stubborn conversation does not take
                // over the page.
                <Show when=move || !trouble.with(Vec::is_empty)>
                    <section class=move || if errors_open.get() { "queue-errors open" } else { "queue-errors" }>
                        <button
                            class="rail-section-head"
                            aria-expanded=move || errors_open.get().to_string()
                            on:click=move |_| errors_open.update(|o| *o = !*o)
                        >
                            <IconChevron attr:class=move || {
                                if errors_open.get() { "queue-chevron d1" } else { "queue-chevron d0" }
                            } />
                            "Would not read · "
                            {move || trouble.with(Vec::len)}
                        </button>
                        <Show when=move || errors_open.get()>
                            <ul class="queue-list">
                                <For each=move || trouble.get() key=|t| (t.session_id, t.error.clone(), t.attempts) let:t>
                                    {
                                        let id = t.session_id;
                                        let name = if t.title.is_empty() {
                                            format!("Note {id}")
                                        } else {
                                            t.title.clone()
                                        };
                                        let report = format!("{name}: {}", t.error);
                                        let when = match t.retry_in_minutes {
                                            Some(m) => format!("trying again in {m} min"),
                                            None => "read last".to_string(),
                                        };
                                        let tries = if t.attempts > 1 {
                                            format!(" · {} attempts", t.attempts)
                                        } else {
                                            String::new()
                                        };
                                        view! {
                                            <li class="queue-item failed">
                                                <div class="queue-body">
                                                    <div class="queue-line">
                                                        <span class="queue-title">{name}</span>
                                                        <span class="row-meta">{when} {tries}</span>
                                                    </div>
                                                    // The whole message, not a
                                                    // summary of it. This is
                                                    // the one place the actual
                                                    // reason is available.
                                                    <p class="path">{t.error.clone()}</p>
                                                    <button
                                                        class="btn subtle"
                                                        on:click=move |_| {
                                                            copy_text(&report);
                                                            copied.set(Some(id));
                                                            timeout_scoped(1400, move || {
                                                                let _ = copied.try_set(None);
                                                            });
                                                        }
                                                    >
                                                        {move || {
                                                            if copied.get() == Some(id) { "Copied" } else { "Copy the reason" }
                                                        }}
                                                    </button>
                                                </div>
                                            </li>
                                        }
                                    }
                                </For>
                            </ul>
                        </Show>
                    </section>
                </Show>
            </div>
            <Show when=move || empty_open.get()>
                <NoIdeas
                    sessions=empty
                    archived=false
                    on_open=Callback::new(move |id| {
                        empty_open.set(false);
                        open_file.set(Some(id));
                    })
                    on_changed=Callback::new(move |()| {
                        refresh_empty();
                        on_changed.run(());
                    })
                    on_close=Callback::new(move |()| empty_open.set(false))
                />
            </Show>
            {move || {
                open_file.get().map(|id| {
                    let shut = Callback::new(move |()| open_file.set(None));
                    view! {
                        <Sheet on_close=shut>
                            <ConversationFile session_id=id on_close=shut />
                        </Sheet>
                    }
                })
            }}
        </Sheet>
    }
}

/// Beside the conversation being read: what the model has written so far,
/// already parsed into the ideas it will become.
fn live_panel(wire: Option<WireRequest>, progress: Option<ExtractionProgress>) -> Option<impl IntoView> {
    let progress = progress?;
    let r = progress.running.as_ref()?;
    let found = parse_live_read(wire.as_ref().map_or("", |w| w.output.as_str()));
    let thinking = wire
        .as_ref()
        .filter(|w| w.output.trim().is_empty())
        .map(|w| w.thinking.trim().to_string())
        .filter(|t| !t.is_empty());
    let mut status = String::new();
    if r.total > 1 {
        status.push_str(&format!("{} of {} · ", r.index, r.total));
    }
    status.push_str(&r.phase);
    if let Some(p) = pace(r) {
        status.push_str(&format!(" · {p}"));
    }
    if progress.stopping {
        status.push_str(" · stopping");
    }
    let terms: Vec<String> = found.definitions.iter().map(|(term, _)| term.clone()).collect();
    Some(view! {
        <aside class="live-read" aria-live="polite">
            <div class="live-head">
                <span class="spinner" aria-hidden="true"></span>
                <span>{status}</span>
            </div>
            {found
                .title
                .map(|title| {
                    view! {
                        <p class="live-title">
                            <span class="live-label">"Title"</span>
                            " "
                            {title}
                        </p>
                    }
                })}
            {if !found.ideas.is_empty() {
                view! {
                    <ol class="live-ideas">
                        {found
                            .ideas
                            .into_iter()
                            .map(|i| {
                                view! {
                                    <li>
                                        {(!i.title.is_empty()).then(|| view! { <strong>{i.title}</strong> })}
                                        {(!i.claim.is_empty()).then(|| view! { <span>{i.claim}</span> })}
                                        {(!i.tag.is_empty()).then(|| view! { <span class="tag">{i.tag}</span> })}
                                    </li>
                                }
                            })
                            .collect::<Vec<_>>()}
                    </ol>
                }
                    .into_any()
            } else if let Some(thinking) = thinking {
                let n = thinking.chars().count();
                let tail: String = thinking.chars().skip(n.saturating_sub(240)).collect();
                view! { <p class="live-thinking">"Thinking… " {tail}</p> }.into_any()
            } else {
                view! {
                    <p class="live-thinking">
                        {if wire.is_some() {
                            "Waiting for the model's first words…"
                        } else {
                            "Waiting for the model…"
                        }}
                    </p>
                }
                    .into_any()
            }}
            {(!terms.is_empty())
                .then(|| {
                    view! {
                        <p class="live-defs">
                            <span class="live-label">"Definitions"</span>
                            " "
                            {terms.join(", ")}
                        </p>
                    }
                })}
        </aside>
    })
}

/// Said once before a read of a hundred or more starts.
///
/// Every note is at least one request. On a cloud model that many in
/// a row hits rate limits and spends real credit; a local or cheap model
/// reads the same backlog for nothing, only slower.
fn many_warning(
    count: usize,
    models: Option<ActiveModels>,
    on_read: Callback<()>,
    on_pick_model: Option<Callback<()>>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    let reader = models.and_then(|m| m.extraction.or(m.chat));
    let local = reader.as_ref().is_some_and(|r| LOCAL_LABELS.contains(&r.label.as_str()));
    let about = match &reader {
        Some(r) if local => format!(
            "{} runs on this machine, so it costs no credit — but expect it to take a long while.",
            r.model
        ),
        other => format!(
            "{} may hit rate limits partway through and will spend credit on every one. For a backlog this size, a cheap model or a local one (Ollama, LM Studio, or one run in the app) is the better pick.",
            other.as_ref().map_or_else(|| "A cloud model".to_string(), |r| format!("{} ({})", r.model, r.label)),
        ),
    };
    let pick = on_pick_model.filter(|_| !local);
    view! {
        <div class="many-warning" role="alert">
            <p>
                <strong>"That is " {count} " notes to read."</strong>
                " Each one is at least one request to the model."
            </p>
            <p class="muted">{about}</p>
            <div class="row many-warning-actions">
                {pick
                    .map(|pick| {
                        view! {
                            <button class="btn btn-send" on:click=move |_| pick.run(())>
                                "Pick a cheaper or local model"
                            </button>
                        }
                    })}
                <button
                    class=if pick.is_none() { "btn btn-send" } else { "btn" }
                    on:click=move |_| on_read.run(())
                >
                    "Read all " {count} " anyway"
                </button>
                <button class="btn subtle" on:click=move |_| on_cancel.run(())>"Not now"</button>
            </div>
        </div>
    }
}
