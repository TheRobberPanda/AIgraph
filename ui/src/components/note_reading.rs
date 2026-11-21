//! "What am I describing?": the model reads one note, or the newest few, and
//! says what the fragments seem to add up to, where they seem to be heading,
//! and what it would ask the writer next.
//!
//! None of it goes anywhere by itself. A question can be put on the page, where
//! it is set in the model's colour like everything else it writes, or taken to
//! the chat; the chat is told which notes it is about, but the question is left
//! for the writer to send. The host says what those two mean where it sits
//! (`on_insert`, `on_chat`), because this file knows nothing of the editor or
//! the window.

use std::collections::HashSet;

use leptos::prelude::*;

use crate::components::kit::Sheet;
use crate::icons::{IconClose, IconPlus, IconSend};
use crate::shared::i18n::t;
use crate::shared::notes::{note_probe, set_chat_notes, Probe};
use crate::shared::notice::warn;

#[component]
pub fn NoteReading(
    /// The notes read together: one to twelve.
    ids: Vec<i64>,
    on_close: Callback<()>,
    /// Put a question on the page. Given only where there is a page to put it
    /// on, and without it the question has no such button.
    #[prop(optional_no_strip)]
    on_insert: Option<Callback<String>>,
    /// Bring the chat up, with a question to leave in its box when one was
    /// picked. The chat has already been told which notes it is about.
    #[prop(optional_no_strip)]
    on_chat: Option<Callback<Option<String>>>,
) -> impl IntoView {
    let reading = RwSignal::new(None::<Probe>);
    // The questions already put on the page, by position, so one is not added
    // twice by a second click.
    let added = RwSignal::new(HashSet::<usize>::new());
    let talking = RwSignal::new(false);
    let ids = StoredValue::new(ids);

    {
        let asked = ids.get_value();
        leptos::task::spawn_local(async move {
            match note_probe(&asked).await {
                Ok(probe) => {
                    let _ = reading.try_set(Some(probe));
                }
                // There is nothing to show in its place, so the sheet goes.
                Err(e) => {
                    warn(e);
                    on_close.try_run(());
                }
            }
        });
    }

    let talk = move |question: Option<String>| {
        if talking.get_untracked() {
            return;
        }
        talking.set(true);
        let asked = ids.get_value();
        leptos::task::spawn_local(async move {
            match set_chat_notes(&asked).await {
                Ok(()) => {
                    if let Some(go) = on_chat {
                        go.try_run(question);
                    }
                    on_close.try_run(());
                }
                Err(e) => warn(e),
            }
            let _ = talking.try_set(false);
        });
    };

    view! {
        <Sheet on_close=on_close class="nt-sheet">
            <div class="sheet-head">
                <h2 class="sheet-title">{move || t("notes_reading_title")}</h2>
                {on_chat.map(|_| view! {
                    <button
                        type="button"
                        class="btn"
                        data-tip=move || t("notes_reading_talk_tip")
                        disabled=move || talking.get() || reading.with(Option::is_none)
                        on:click=move |_| talk(None)
                    >
                        <IconSend />
                        {move || t("notes_reading_talk")}
                    </button>
                })}
                <button class="icon-btn" data-tip=move || t("close") on:click=move |_| on_close.run(())>
                    <IconClose />
                </button>
            </div>
            <div class="nt-sheet-body">
                {move || match reading.get() {
                    None => view! {
                        <p class="nt-wait" role="status">{t("notes_reading_loading")}</p>
                    }
                    .into_any(),
                    Some(probe) => {
                        let Probe { thesis, conclusion, questions } = probe;
                        view! {
                            <section class="nt-read">
                                <h3 class="nt-read-label">{t("notes_reading_about")}</h3>
                                <p class="nt-read-text">{thesis}</p>
                            </section>
                            <section class="nt-read">
                                <h3 class="nt-read-label">{t("notes_reading_toward")}</h3>
                                <p class="nt-read-text">{conclusion}</p>
                            </section>
                            <section class="nt-read">
                                <h3 class="nt-read-label">{t("notes_reading_questions")}</h3>
                                {questions.is_empty().then(|| view! {
                                    <p class="muted">{t("notes_reading_no_questions")}</p>
                                })}
                                <ul class="nt-questions">
                                    {questions
                                        .into_iter()
                                        .enumerate()
                                        .map(|(at, question)| {
                                            let (for_page, for_chat) = (question.clone(), question.clone());
                                            view! {
                                                <li class="nt-question">
                                                    <p class="nt-question-text">{question}</p>
                                                    <span class="nt-question-btns">
                                                        {on_insert.map(|put| view! {
                                                            <button
                                                                type="button"
                                                                class="btn"
                                                                data-tip=move || t("notes_reading_add_tip")
                                                                disabled=move || added.with(|a| a.contains(&at))
                                                                on:click={
                                                                    let for_page = for_page.clone();
                                                                    move |_| {
                                                                        put.run(for_page.clone());
                                                                        added.update(|a| {
                                                                            a.insert(at);
                                                                        });
                                                                    }
                                                                }
                                                            >
                                                                <IconPlus />
                                                                {move || if added.with(|a| a.contains(&at)) {
                                                                    t("notes_reading_added")
                                                                } else {
                                                                    t("notes_reading_add")
                                                                }}
                                                            </button>
                                                        })}
                                                        {on_chat.map(|_| view! {
                                                            <button
                                                                type="button"
                                                                class="btn"
                                                                data-tip=move || t("notes_reading_chat_tip")
                                                                disabled=move || talking.get()
                                                                on:click={
                                                                    let for_chat = for_chat.clone();
                                                                    move |_| talk(Some(for_chat.clone()))
                                                                }
                                                            >
                                                                <IconSend />
                                                                {move || t("notes_reading_chat")}
                                                            </button>
                                                        })}
                                                    </span>
                                                </li>
                                            }
                                        })
                                        .collect_view()}
                                </ul>
                            </section>
                        }
                        .into_any()
                    }
                }}
            </div>
        </Sheet>
    }
}
