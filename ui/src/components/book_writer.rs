//! The book writer (beta). Was `BookWriter.tsx`.
//!
//! A folder's ideas, written up as a book in the person's own voice. One reply
//! cannot hold a book, so it is written the way a person writes one: an outline
//! first — edited here before anything else is written — then a chapter at a
//! time, each carrying summaries of the ones before it, the ideas and quotes
//! recall finds for it, and samples of how the person talks.
//!
//! Everything is kept per folder and saved as it changes, so a book can be
//! written over days, a chapter at a sitting.

use std::collections::HashSet;
use std::time::Duration;

use leptos::prelude::*;

use crate::components::kit::{Select, SelectOption};
use crate::components::markdown::Markdown;
use crate::components::mic::Mic;
use crate::icons::{IconChevron, IconDownload, IconStop};
use crate::shared::compose::{
    book_check, book_export, book_outline, book_project, book_save, book_write_chapter,
    stop_generation, BookChapter, BookNote, BookProject, BookToken, BOOK_TOKEN,
};
use crate::shared::hooks::use_remembered_text;
use crate::shared::settings::{get_settings, save_settings};
use crate::tauri::{listen_scoped, pick_save};

/// The lengths of book on offer, in chapters.
const LENGTHS: [usize; 6] = [4, 6, 8, 10, 12, 16];

fn words(text: &str) -> usize {
    text.split_whitespace().count()
}

/// One more phrase, dictated onto the end of what is there.
fn join_phrase(have: &str, heard: &str) -> String {
    if have.trim().is_empty() {
        heard.to_string()
    } else {
        format!("{} {heard}", have.trim_end())
    }
}

/// What the model is doing, so the buttons that started it can say so.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Outline,
    Check,
    Chapter(usize),
}

/// The signals the async half of the writer needs, gathered so a chapter can be
/// written by an `async fn` rather than by a chain of nested spawns.
#[derive(Clone, Copy)]
struct Writer {
    folder: Option<i64>,
    /// The ideas ticked in the Make tab's picker; None is the whole folder.
    ideas: Option<Signal<Option<Vec<i64>>>>,
    project: RwSignal<Option<BookProject>>,
    busy: RwSignal<Option<Stage>>,
    live: RwSignal<Option<(usize, String)>>,
    open: RwSignal<HashSet<usize>>,
    notes: RwSignal<Option<Vec<BookNote>>>,
    error: RwSignal<Option<String>>,
    done: RwSignal<Option<String>>,
    /// Set by Stop, read between chapters of "write the rest".
    stop_rest: StoredValue<bool>,
    /// An edit waiting on the debounce, so the backend reads what is on screen.
    pending: StoredValue<Option<BookProject>>,
    timer: StoredValue<Option<TimeoutHandle>>,
}

impl Writer {
    /// Save now what is waiting — before anything the backend reads the file
    /// for.
    async fn flush(&self) {
        // The writer's signals can be gone by the time the debounce fires.
        if let Some(t) = self.timer.try_get_value().flatten() {
            t.clear();
            let _ = self.timer.try_set_value(None);
        }
        let waiting = self.pending.try_update_value(Option::take).flatten();
        if let Some(p) = waiting {
            if let Err(e) = book_save(self.folder, &p).await {
                let _ = self.error.try_set(Some(e));
            }
        }
    }

    fn idea_ids(&self) -> Option<Vec<i64>> {
        self.ideas.and_then(|ideas| ideas.try_get_untracked().flatten())
    }

    async fn outline(&self, brief: &str, chapters: usize) {
        self.flush().await;
        let _ = self.busy.try_set(Some(Stage::Outline));
        let _ = self.error.try_set(None);
        let ids = self.idea_ids();
        match book_outline(self.folder, brief, chapters, ids.as_deref()).await {
            Ok(p) => {
                let _ = self.project.try_set(Some(p));
            }
            Err(e) => {
                let _ = self.error.try_set(Some(e));
            }
        }
        let _ = self.busy.try_set(None);
    }

    /// Write one chapter. True when it landed.
    async fn write_one(&self, i: usize) -> bool {
        self.flush().await;
        let _ = self.busy.try_set(Some(Stage::Chapter(i)));
        let _ = self.live.try_set(Some((i, String::new())));
        let _ = self.error.try_set(None);
        let _ = self.done.try_set(None);
        let ids = self.idea_ids();
        let landed = match book_write_chapter(self.folder, i, ids.as_deref()).await {
            Ok(p) => {
                let _ = self.project.try_set(Some(p));
                let _ = self.open.try_update(|o| {
                    o.insert(i);
                });
                true
            }
            Err(e) => {
                if self.stop_rest.try_get_value() == Some(false) {
                    let _ = self.error.try_set(Some(e));
                }
                false
            }
        };
        let _ = self.busy.try_set(None);
        let _ = self.live.try_set(None);
        landed
    }

    /// Every chapter not yet written, in order, until done or stopped.
    async fn write_rest(&self) {
        let Some(p) = self.project.try_get_untracked().flatten() else { return };
        let _ = self.stop_rest.try_set_value(false);
        for i in 0..p.chapters.len() {
            if self.stop_rest.try_get_value() != Some(false) {
                break;
            }
            let Some(already) = self.project.try_with_untracked(|p| {
                p.as_ref().is_some_and(|p| p.chapters.get(i).is_some_and(|c| !c.text.trim().is_empty()))
            }) else {
                break;
            };
            if already {
                continue;
            }
            if !self.write_one(i).await {
                break;
            }
        }
    }

    async fn check(&self) {
        self.flush().await;
        let _ = self.busy.try_set(Some(Stage::Check));
        let _ = self.error.try_set(None);
        match book_check(self.folder).await {
            Ok(n) => {
                let _ = self.notes.try_set(Some(n));
            }
            Err(e) => {
                let _ = self.error.try_set(Some(e));
            }
        }
        let _ = self.busy.try_set(None);
    }

    async fn export(&self, shown: &BookProject, format: &str) {
        self.flush().await;
        let stem = {
            let name = if shown.title.is_empty() { "book".to_string() } else { shown.title.clone() };
            let cleaned: String =
                name.chars().filter(|c| !matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')).collect();
            let cleaned = cleaned.trim().to_string();
            if cleaned.is_empty() { "book".to_string() } else { cleaned }
        };
        let ext = if format == "pdf" { "pdf" } else { "md" };
        let Some(path) = pick_save(serde_json::json!({
            "defaultPath": format!("{stem}.{ext}"),
            "filters": [{ "name": if format == "pdf" { "PDF" } else { "Markdown" }, "extensions": [ext] }],
        }))
        .await
        else {
            return;
        };
        match book_export(self.folder, &path, format).await {
            Ok(()) => {
                let _ = self.done.try_set(Some(format!("Saved to {path}")));
            }
            Err(e) => {
                let _ = self.error.try_set(Some(e));
            }
        }
    }
}

#[component]
pub fn BookWriter(
    folder: Option<i64>,
    /// The ideas ticked in the Make tab's picker; None is the whole folder.
    #[prop(optional)]
    ideas: Option<Signal<Option<Vec<i64>>>>,
) -> impl IntoView {
    let project = RwSignal::new(None::<BookProject>);
    let brief = use_remembered_text(Signal::derive(move || {
        format!("draft.book.{}", folder.map_or_else(|| "all".to_string(), |f| f.to_string()))
    }));
    let count = RwSignal::new(8usize);
    let busy = RwSignal::new(None::<Stage>);
    // The chapter being written, as far as it has got.
    let live = RwSignal::new(None::<(usize, String)>);
    let open = RwSignal::new(HashSet::<usize>::new());
    let editing = RwSignal::new(None::<usize>);
    let notes = RwSignal::new(None::<Vec<BookNote>>);
    let error = RwSignal::new(None::<String>);
    let done = RwSignal::new(None::<String>);
    // Redrafting over written chapters asks twice.
    let confirm_redo = RwSignal::new(false);
    let mic_timeout = RwSignal::new(0.0f64);
    let stop_rest = StoredValue::new(false);
    let pending = StoredValue::new(None::<BookProject>);
    let timer = StoredValue::new(None::<TimeoutHandle>);

    let writer = Writer {
        folder,
        ideas,
        project,
        busy,
        live,
        open,
        notes,
        error,
        done,
        stop_rest,
        pending,
        timer,
    };

    // A project that comes back misshapen opens as no book, not as a crash.
    leptos::task::spawn_local(async move {
        match book_project(folder).await {
            Ok(p) => {
                let _ = project.try_set(Some(p.clone()));
                let _ = brief.try_set(p.brief);
            }
            Err(e) => {
                let _ = error.try_set(Some(e));
            }
        }
    });

    leptos::task::spawn_local(async move {
        if let Ok(s) = get_settings().await {
            let _ = mic_timeout.try_set(s.mic_timeout_seconds);
        }
    });

    listen_scoped::<BookToken>(BOOK_TOKEN, move |t| {
        let _ = live.try_update(|l| {
            let held = l.take().unwrap_or((t.index, String::new()));
            let mut text = if held.0 == t.index { held.1 } else { String::new() };
            text.push_str(&t.text);
            *l = Some((t.index, text));
        });
    });

    // Keep an edit: shown at once, saved after a pause in typing.
    let edit = move |next: BookProject| {
        project.set(Some(next.clone()));
        pending.set_value(Some(next));
        if let Some(t) = timer.get_value() {
            t.clear();
        }
        let handle = set_timeout_with_handle(
            move || {
                leptos::task::spawn_local(async move { writer.flush().await });
            },
            Duration::from_millis(600),
        )
        .ok();
        timer.set_value(handle);
    };

    let set_title = move |i: usize, value: String| {
        let Some(mut p) = project.get_untracked() else { return };
        if let Some(c) = p.chapters.get_mut(i) {
            c.title = value;
        }
        edit(p);
    };
    let set_plan = move |i: usize, value: String| {
        let Some(mut p) = project.get_untracked() else { return };
        if let Some(c) = p.chapters.get_mut(i) {
            c.plan = value;
        }
        edit(p);
    };
    let set_text = move |i: usize, value: String| {
        let Some(mut p) = project.get_untracked() else { return };
        if let Some(c) = p.chapters.get_mut(i) {
            c.text = value;
        }
        edit(p);
    };

    let move_chapter = move |i: usize, by: i64| {
        let Some(mut p) = project.get_untracked() else { return };
        let j = i as i64 + by;
        if j < 0 || j as usize >= p.chapters.len() {
            return;
        }
        p.chapters.swap(i, j as usize);
        open.set(HashSet::new());
        edit(p);
    };

    let remove_chapter = move |i: usize| {
        let Some(mut p) = project.get_untracked() else { return };
        if i >= p.chapters.len() {
            return;
        }
        p.chapters.remove(i);
        open.set(HashSet::new());
        edit(p);
    };

    let add_chapter = move |_| {
        let Some(mut p) = project.get_untracked() else { return };
        p.chapters.push(BookChapter { title: "New chapter".to_string(), ..Default::default() });
        edit(p);
    };

    let written = Memo::new(move |_| {
        project.with(|p| {
            p.as_ref().map_or(0, |p| p.chapters.iter().filter(|c| !c.text.trim().is_empty()).count())
        })
    });
    let locked = Signal::derive(move || busy.get().is_some());
    let chapter_count = Memo::new(move |_| project.with(|p| p.as_ref().map_or(0, |p| p.chapters.len())));
    // Whether there is a book at all — not the book itself. A closure that read
    // the project to decide would rebuild the title field on every keystroke and
    // take the caret with it.
    let has_chapters =
        Memo::new(move |_| project.with(|p| p.as_ref().is_some_and(|p| !p.chapters.is_empty())));

    let draft_outline = move |_| {
        if written.get_untracked() > 0 && !confirm_redo.get_untracked() {
            confirm_redo.set(true);
            return;
        }
        confirm_redo.set(false);
        let said = brief.get_untracked();
        let length = count.get_untracked();
        leptos::task::spawn_local(async move { writer.outline(&said, length).await });
    };

    let write_one = move |i: usize| {
        leptos::task::spawn_local(async move {
            writer.write_one(i).await;
        });
    };

    let write_rest_now = move |_| {
        leptos::task::spawn_local(async move { writer.write_rest().await });
    };

    let stop = move |_| {
        stop_rest.set_value(true);
        leptos::task::spawn_local(async move {
            let _ = stop_generation().await;
        });
    };

    let check = move |_| {
        leptos::task::spawn_local(async move { writer.check().await });
    };

    let export_book = move |format: &'static str| {
        let Some(shown) = project.get_untracked() else { return };
        leptos::task::spawn_local(async move { writer.export(&shown, format).await });
    };

    // One chapter, read fresh every time: an input whose value came from the
    // clone captured when the row was built would go blank on the next edit
    // somewhere else in the book.
    let chapter = move |i: usize| {
        project.with(|p| p.as_ref().and_then(|p| p.chapters.get(i)).cloned())
    };

    view! {
        <div class="pane-inner book">
            <header class="head">
                <h1>"Book"</h1>
                <span class="tag beta" data-tip="New, and still changing — keep a copy of anything you care about">
                    "beta"
                </span>
                <span class="muted">
                    {move || {
                        if chapter_count.get() > 0 {
                            format!("{} of {} chapters written", written.get(), chapter_count.get())
                        } else {
                            "Your ideas, written up in your own voice".to_string()
                        }
                    }}
                </span>
            </header>

            {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
            {move || done.get().map(|d| view! { <p class="blurb">{d}</p> })}

            <section class="book-brief">
                <textarea
                    class="field book-brief-text"
                    rows="3"
                    prop:value=move || brief.get()
                    disabled=move || locked.get()
                    placeholder="What should the book be? Who it's for, what it argues, what it must include or leave out. Leave it empty and it's built from the ideas alone."
                    on:input=move |e| brief.set(event_target_value(&e))
                ></textarea>
                <div class="bar">
                    <Mic
                        on_phrase=Callback::new(move |text: String| {
                            brief.update(|b| *b = join_phrase(b, &text));
                        })
                        disabled=Signal::stored(false)
                        timeout_seconds=Signal::derive(move || mic_timeout.get())
                        on_timeout_change=Callback::new(move |secs: f64| {
                            mic_timeout.set(secs);
                            leptos::task::spawn_local(async move {
                                if let Ok(s) = get_settings().await {
                                    let mut next = s;
                                    next.mic_timeout_seconds = secs;
                                    let _ = save_settings(&next).await;
                                }
                            });
                        })
                    />
                    <Select
                        value=Signal::derive(move || count.get().to_string())
                        disabled=locked
                        label="Chapters"
                        on_change=Callback::new(move |v: String| {
                            if let Ok(n) = v.parse::<usize>() {
                                count.set(n);
                            }
                        })
                        options=Signal::derive(|| {
                            LENGTHS
                                .iter()
                                .map(|n| SelectOption::new(n.to_string(), format!("about {n} chapters")))
                                .collect::<Vec<_>>()
                        })
                    />
                    <button
                        class=move || if confirm_redo.get() { "btn danger" } else { "btn btn-send" }
                        disabled=move || locked.get()
                        on:click=draft_outline
                        data-tip="Plan the chapters from this folder's ideas. Nothing is written yet."
                    >
                        {move || {
                            if busy.get() == Some(Stage::Outline) {
                                return view! {
                                    <span class="spinner" aria-hidden="true"></span>
                                    " Planning…"
                                }
                                    .into_any();
                            }
                            let words = if confirm_redo.get() {
                                "Redraft? Chapters whose title changes lose their text"
                            } else if chapter_count.get() > 0 {
                                "Redraft the outline"
                            } else {
                                "Draft the outline"
                            };
                            words.into_any()
                        }}
                    </button>
                    <Show when=move || confirm_redo.get()>
                        <button class="btn subtle" on:click=move |_| confirm_redo.set(false)>
                            "Keep it"
                        </button>
                    </Show>
                </div>
            </section>

            {move || {
                if !has_chapters.get() {
                    return view! {
                        {project
                            .get()
                            .map(|_| {
                                view! {
                                    <p class="empty">
                                        <strong>"No outline yet."</strong>
                                        <span class="empty-hint">
                                            "Say what the book should be — or say nothing — and draft the \
                                             outline. You edit it before a single chapter is written."
                                        </span>
                                    </p>
                                }
                            })}
                    }
                        .into_any();
                }
                view! {
                    <input
                        class="field book-title"
                        prop:value=move || project.with(|p| p.as_ref().map(|p| p.title.clone()).unwrap_or_default())
                        disabled=move || locked.get()
                        aria-label="Book title"
                        on:input=move |e| {
                            let value = event_target_value(&e);
                            let Some(mut p) = project.get_untracked() else { return };
                            p.title = value;
                            edit(p);
                        }
                    />
                    <div class="row book-byline">
                        <input
                            class="field"
                            prop:value=move || {
                                project.with(|p| p.as_ref().and_then(|p| p.subtitle.clone()).unwrap_or_default())
                            }
                            disabled=move || locked.get()
                            placeholder="Subtitle, for the title page"
                            aria-label="Subtitle"
                            on:input=move |e| {
                                let value = event_target_value(&e);
                                let Some(mut p) = project.get_untracked() else { return };
                                p.subtitle = (!value.is_empty()).then_some(value);
                                edit(p);
                            }
                        />
                        <input
                            class="field"
                            prop:value=move || {
                                project.with(|p| p.as_ref().and_then(|p| p.author.clone()).unwrap_or_default())
                            }
                            disabled=move || locked.get()
                            placeholder="Author"
                            aria-label="Author"
                            on:input=move |e| {
                                let value = event_target_value(&e);
                                let Some(mut p) = project.get_untracked() else { return };
                                p.author = (!value.is_empty()).then_some(value);
                                edit(p);
                            }
                        />
                    </div>

                    <div class="row book-actions">
                        {move || {
                            let writing = matches!(busy.get(), Some(Stage::Chapter(_)));
                            if writing {
                                return view! {
                                    <button
                                        class="btn"
                                        on:click=stop
                                        data-tip="Stop writing; nothing half-written is kept"
                                    >
                                        <IconStop />
                                        " Stop"
                                    </button>
                                }
                                    .into_any();
                            }
                            view! {
                                <button
                                    class="btn btn-send"
                                    disabled=move || locked.get() || written.get() == chapter_count.get()
                                    on:click=write_rest_now
                                    data-tip="Write every chapter not written yet, in order"
                                >
                                    "Write the rest"
                                </button>
                            }
                                .into_any()
                        }}
                        <button
                            class="btn"
                            disabled=move || locked.get() || written.get() == 0
                            on:click=check
                            data-tip="Read the book against its outline and point out where it drifted"
                        >
                            {move || {
                                if busy.get() == Some(Stage::Check) {
                                    view! { <span class="spinner" aria-hidden="true"></span> }.into_any()
                                } else {
                                    "Check against the outline".into_any()
                                }
                            }}
                        </button>
                        <button
                            class="btn"
                            disabled=move || locked.get() || written.get() == 0
                            on:click=move |_| export_book("pdf")
                            data-tip="Typeset the written chapters as a printed book: title page, contents, page numbers"
                        >
                            <IconDownload />
                            " PDF"
                        </button>
                        <button
                            class="btn"
                            disabled=move || locked.get() || written.get() == 0
                            on:click=move |_| export_book("markdown")
                        >
                            <IconDownload />
                            " Markdown"
                        </button>
                    </div>

                    {move || {
                        notes.get()
                            .map(|n| {
                                if n.is_empty() {
                                    return view! {
                                        <div class="book-notes">
                                            <p class="blurb">
                                                "Nothing found — the chapters do what the outline says."
                                            </p>
                                        </div>
                                    }
                                        .into_any();
                                }
                                view! {
                                    <div class="book-notes">
                                        <ul>
                                            {n
                                                .into_iter()
                                                .map(|note| {
                                                    view! {
                                                        <li>
                                                            <b>{note.chapter} "."</b>
                                                            " " {note.note}
                                                        </li>
                                                    }
                                                })
                                                .collect::<Vec<_>>()}
                                        </ul>
                                    </div>
                                }
                                    .into_any()
                            })
                    }}

                    <ol class="book-chapters">
                        <For
                            each=move || {
                                project
                                    .with(|p| {
                                        p.as_ref()
                                            .map(|p| (0..p.chapters.len()).collect::<Vec<_>>())
                                            .unwrap_or_default()
                                    })
                            }
                            key=|i| *i
                            let:i
                        >
                            {
                                let writing = move || busy.get() == Some(Stage::Chapter(i));
                                let is_open = move || open.get().contains(&i);
                                let has_text = move || chapter(i).is_some_and(|c| !c.text.trim().is_empty());
                                view! {
                                    <li class=move || {
                                        if writing() { "book-chapter writing" } else { "book-chapter" }
                                    }>
                                        <div class="book-ch-head">
                                            <span class="book-ch-no">{i + 1}</span>
                                            <input
                                                class="field book-ch-title"
                                                prop:value=move || {
                                                    chapter(i).map(|c| c.title).unwrap_or_default()
                                                }
                                                disabled=move || locked.get()
                                                aria-label=format!("Chapter {} title", i + 1)
                                                on:input=move |e| set_title(i, event_target_value(&e))
                                            />
                                            <span class=move || if has_text() { "tag ready" } else { "tag" }>
                                                {move || {
                                                    if writing() {
                                                        "writing…".to_string()
                                                    } else {
                                                        match chapter(i) {
                                                            Some(c) if !c.text.trim().is_empty() => {
                                                                format!("{} words", words(&c.text))
                                                            }
                                                            _ => "not written".to_string(),
                                                        }
                                                    }
                                                }}
                                            </span>
                                            <button
                                                class="btn"
                                                disabled=move || locked.get()
                                                on:click=move |_| write_one(i)
                                            >
                                                {move || {
                                                    if writing() {
                                                        view! {
                                                            <span class="spinner" aria-hidden="true"></span>
                                                        }
                                                            .into_any()
                                                    } else if has_text() {
                                                        "Rewrite".into_any()
                                                    } else {
                                                        "Write".into_any()
                                                    }
                                                }}
                                            </button>
                                            <Show when=move || has_text() && !writing()>
                                                <button
                                                    class="icon-btn"
                                                    data-tip=move || {
                                                        if is_open() { "Fold it away" } else { "Read it" }
                                                    }
                                                    on:click=move |_| {
                                                        open.update(|o| {
                                                            if !o.remove(&i) {
                                                                o.insert(i);
                                                            }
                                                        });
                                                    }
                                                >
                                                    <IconChevron />
                                                </button>
                                            </Show>
                                        </div>
                                        <textarea
                                            class="field book-ch-plan"
                                            rows="2"
                                            prop:value=move || chapter(i).map(|c| c.plan).unwrap_or_default()
                                            disabled=move || locked.get()
                                            placeholder="What this chapter argues"
                                            on:input=move |e| set_plan(i, event_target_value(&e))
                                        ></textarea>
                                        <div class="book-ch-tools">
                                            <button
                                                class="btn subtle"
                                                disabled=move || locked.get() || i == 0
                                                on:click=move |_| move_chapter(i, -1)
                                            >
                                                "Up"
                                            </button>
                                            <button
                                                class="btn subtle"
                                                disabled=move || locked.get() || i + 1 == chapter_count.get()
                                                on:click=move |_| move_chapter(i, 1)
                                            >
                                                "Down"
                                            </button>
                                            <button
                                                class="btn subtle"
                                                disabled=move || locked.get()
                                                on:click=move |_| remove_chapter(i)
                                            >
                                                "Remove"
                                            </button>
                                        </div>

                                        {move || {
                                            live.get()
                                                .filter(|(at, _)| *at == i && writing())
                                                .map(|(_, text)| {
                                                    view! {
                                                        <div class="book-ch-text live">
                                                            {if text.is_empty() {
                                                                view! { <p class="blurb">"Starting…"</p> }.into_any()
                                                            } else {
                                                                view! { <Markdown text=text /> }.into_any()
                                                            }}
                                                        </div>
                                                    }
                                                })
                                        }}
                                        // Whether the chapter is unfolded, and whether it
                                        // is the one being typed into, are their own
                                        // questions: asked inside the branch that holds
                                        // the field, the answer would change on every
                                        // keystroke and rebuild it.
                                        <Show
                                            when=move || {
                                                open.get().contains(&i)
                                                    && !busy.get().eq(&Some(Stage::Chapter(i)))
                                                    && project
                                                        .with(|p| {
                                                            p.as_ref()
                                                                .and_then(|p| p.chapters.get(i))
                                                                .is_some_and(|c| !c.text.trim().is_empty())
                                                        })
                                            }
                                        >
                                            {move || {
                                                if editing.get() == Some(i) {
                                                    view! {
                                                        <textarea
                                                            class="field book-ch-edit"
                                                            prop:value=move || {
                                                                project
                                                                    .with(|p| {
                                                                        p.as_ref()
                                                                            .and_then(|p| p.chapters.get(i))
                                                                            .map(|c| c.text.clone())
                                                                            .unwrap_or_default()
                                                                    })
                                                            }
                                                            on:input=move |e| set_text(i, event_target_value(&e))
                                                        ></textarea>
                                                        <div class="book-ch-tools">
                                                            <button
                                                                class="btn"
                                                                on:click=move |_| editing.set(None)
                                                            >
                                                                "Done editing"
                                                            </button>
                                                        </div>
                                                    }
                                                        .into_any()
                                                } else {
                                                    view! {
                                                        <div class="book-ch-text">
                                                            <Markdown text=Signal::derive(move || {
                                                                chapter(i).map(|c| c.text).unwrap_or_default()
                                                            }) />
                                                        </div>
                                                        <div class="book-ch-tools">
                                                            <button
                                                                class="btn subtle"
                                                                disabled=move || locked.get()
                                                                on:click=move |_| editing.set(Some(i))
                                                            >
                                                                "Edit the text"
                                                            </button>
                                                        </div>
                                                    }
                                                        .into_any()
                                                }
                                            }}
                                        </Show>
                                    </li>
                                }
                            }
                        </For>
                    </ol>
                    <button class="btn subtle book-add" disabled=move || locked.get() on:click=add_chapter>
                        "Add a chapter"
                    </button>
                }
                    .into_any()
            }}
        </div>
    }
}
