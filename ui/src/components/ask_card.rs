//! The answer to a question put to the notes, shown above the chat's box.
//!
//! This is what the Ask place did, moved into the chat as one of its modes. A
//! question asked here is not a turn: it is not journaled, not sent to the chat
//! model and not in the transcript (invariants 1 and 12 in the vault). It goes to the
//! folder's own question conversation on the backend (`ask_load`, `ask_send`),
//! which answers from what was actually said, and the answer is read here and
//! not filed.
//!
//! There is one card at a time; asking again replaces it. A question still
//! being answered outlives the pane it was asked from — leaving for another tab
//! unmounts the chat, and coming back shows the answer where it has got to —
//! which is why the state is outside the component, in `Arc` signals that live
//! as long as the window, and why the token listener is started once and never
//! let go (the same reasoning the Ask page had).

use std::cell::{Cell, RefCell};
use std::time::Duration;

use leptos::prelude::*;

use crate::components::markdown::Markdown;
use crate::format::copy_text;
use crate::icons::{IconClose, IconCopy, IconStop};
use crate::local::{now_ms, on_cleanup};
use crate::shared::chat::{wants_reasoning, REASONING_REFUSED};
use crate::shared::compose::{
    ask_clear, ask_load, ask_send, stop_generation, Token, ASK_REASONING, ASK_TOKEN,
};
use crate::shared::i18n::t;
use crate::shared::notice::{enable_reasoning_for, notify};
use crate::shared::small::STALL_MS;
use crate::tauri::listen;

/// What the card is showing.
#[derive(Clone)]
struct Kept {
    /// The question, as the card's heading. Empty means there is no card.
    asked: ArcRwSignal<String>,
    answer: ArcRwSignal<String>,
    busy: ArcRwSignal<bool>,
    error: ArcRwSignal<Option<String>>,
}

thread_local! {
    static KEPT: RefCell<Option<Kept>> = const { RefCell::new(None) };
    /// When anything last came back, for noticing a model that has gone quiet.
    static LAST_CHUNK: Cell<f64> = const { Cell::new(0.0) };
    /// Whether this question has had anything back yet. A local model reading a
    /// long folder sends nothing for minutes while it prefills, and is not
    /// stalled.
    static FIRST_CHUNK: Cell<bool> = const { Cell::new(false) };
    /// Bumped per question, and on giving up: a request let go of can still
    /// settle later, and must not touch the card when it does.
    static EXCHANGE: Cell<u64> = const { Cell::new(0) };
    /// The folder the backend's question conversation holds. The outer `None`
    /// is "nothing loaded yet".
    static LOADED_FOR: Cell<Option<i64>> = const { Cell::new(None) };
    /// Streamed text lands in the card whether or not the pane is shown, so the
    /// listener is started once and kept for the window's life.
    static LISTENING: Cell<bool> = const { Cell::new(false) };
}

fn kept() -> Kept {
    KEPT.with(|slot| {
        slot.borrow_mut()
            .get_or_insert_with(|| Kept {
                asked: ArcRwSignal::new(String::new()),
                answer: ArcRwSignal::new(String::new()),
                busy: ArcRwSignal::new(false),
                error: ArcRwSignal::new(None),
            })
            .clone()
    })
}

fn stamp_chunk() {
    LAST_CHUNK.with(|c| c.set(now_ms()));
    FIRST_CHUNK.with(|c| c.set(true));
}

/// Bump the exchange count and return the question it now belongs to.
fn next_exchange() -> u64 {
    EXCHANGE.with(|c| {
        let n = c.get() + 1;
        c.set(n);
        n
    })
}

fn exchange() -> u64 {
    EXCHANGE.with(Cell::get)
}

fn listen_for_tokens() {
    if LISTENING.replace(true) {
        return;
    }
    let text = listen::<Token>(ASK_TOKEN, |t| {
        stamp_chunk();
        let card = kept();
        // Words that arrive after the card was dismissed, or the wait called
        // off, belong to nothing.
        if card.busy.get_untracked() {
            card.answer.update(|a| a.push_str(&t.text));
        }
    });
    leptos::task::spawn_local(async move {
        if let Ok(sub) = text.await {
            // Never let go: words arriving while another tab is open are still
            // this card's answer.
            std::mem::forget(sub);
        }
    });
    let thinking = listen::<Token>(ASK_REASONING, |_| stamp_chunk());
    leptos::task::spawn_local(async move {
        if let Ok(sub) = thinking.await {
            std::mem::forget(sub);
        }
    });
}

/// Whether a question can be put now, and if not, the string-table key of why.
/// Nothing is asked of a model that is not there or is busy answering the chat:
/// the question goes back in the box instead.
pub fn refusal(has_model: bool, chat_busy: bool) -> Option<&'static str> {
    if !has_model {
        Some("chat_ask_no_model")
    } else if chat_busy {
        Some("chat_ask_busy")
    } else {
        None
    }
}

/// Whether an answer is still being written into the card. Another question
/// waits for it (asking again replaces the card, not an answer half written).
pub fn is_busy() -> bool {
    kept().busy.get_untracked()
}

/// Put the question back in the box, unless something was typed there since.
fn give_back(draft: RwSignal<String>, question: &str) {
    let _ = draft.try_update(|d| {
        if d.trim().is_empty() {
            *d = question.to_string();
        }
    });
}

/// Show why a question was not asked, under its own words, and put it back in
/// the box.
pub fn refuse(question: String, key: &'static str, draft: RwSignal<String>) {
    next_exchange();
    let card = kept();
    card.asked.set(question.clone());
    card.answer.set(String::new());
    card.busy.set(false);
    card.error.set(Some(t(key)));
    give_back(draft, &question);
}

/// Put one question to the folder's conversations and keep what streams back.
/// A failure leaves the card showing why and puts the question back in `draft`.
pub fn ask(question: String, folder: i64, draft: RwSignal<String>) {
    let text = question.trim().to_string();
    if text.is_empty() {
        return;
    }
    listen_for_tokens();
    let mine = next_exchange();
    LAST_CHUNK.with(|c| c.set(now_ms()));
    FIRST_CHUNK.with(|c| c.set(false));
    let card = kept();
    card.asked.set(text.clone());
    card.answer.set(String::new());
    card.error.set(None);
    card.busy.set(true);

    leptos::task::spawn_local(async move {
        // The folder is packed once: the backend keeps the conversation of
        // questions while the folder stays the same, so a follow-up is read
        // with what came before it.
        if LOADED_FOR.with(Cell::get) != Some(folder) {
            match ask_load(Some(folder)).await {
                Ok(_) => LOADED_FOR.with(|c| c.set(Some(folder))),
                Err(e) => {
                    fail(mine, &text, e, draft);
                    return;
                }
            }
        }
        match ask_send(&text).await {
            Ok(reply) => {
                if exchange() != mine {
                    return;
                }
                // The whole reply, in place of what streamed: a stop keeps what
                // had arrived, and this is that, exactly.
                let card = kept();
                card.answer.set(reply);
                card.busy.set(false);
            }
            Err(e) => {
                if exchange() != mine {
                    return;
                }
                // A model that only answers with reasoning on: switch it on and
                // ask again, once.
                if enable_reasoning_for(&e).await {
                    ask(text, folder, draft);
                    return;
                }
                fail(mine, &text, e, draft);
            }
        }
    });
}

fn fail(mine: u64, question: &str, error: String, draft: RwSignal<String>) {
    if exchange() != mine {
        return;
    }
    let shown = if wants_reasoning(&error) { REASONING_REFUSED.to_string() } else { error };
    let card = kept();
    card.error.set(Some(shown));
    card.busy.set(false);
    give_back(draft, question);
}

/// Take the card away. An answer still being written is let go of, and the next
/// question packs the folder afresh.
fn dismiss() {
    let card = kept();
    if card.busy.get_untracked() {
        leptos::task::spawn_local(async {
            let _ = stop_generation().await;
        });
    }
    next_exchange();
    card.asked.set(String::new());
    card.answer.set(String::new());
    card.error.set(None);
    card.busy.set(false);
    LOADED_FOR.with(|c| c.set(None));
    leptos::task::spawn_local(async {
        let _ = ask_clear().await;
    });
}

/// A reader for one of the kept signals, as a `Signal` that is `Copy` and so
/// can go into as many closures as the view wants.
fn read<T: Clone + Send + Sync + 'static>(kept: &ArcRwSignal<T>) -> Signal<T> {
    let kept = kept.clone();
    Signal::derive(move || kept.get())
}

/// The card, when there is one. `folder` is the folder a question is put to: a
/// card left over from another folder goes when the folder changes, since an
/// answer about one folder under another's name would mislead. `local` says the
/// model runs on this computer, which may be quiet for a long while before its
/// first word.
#[component]
pub fn AskCard(#[prop(into)] folder: Signal<i64>, #[prop(into)] local: Signal<bool>) -> impl IntoView {
    let card = kept();
    let asked = read(&card.asked);
    let answer = read(&card.answer);
    let busy = read(&card.busy);
    let error = read(&card.error);

    // A different folder is different material.
    Effect::new(move |_| {
        let now = folder.get();
        if LOADED_FOR.with(Cell::get).is_some_and(|had| had != now) {
            dismiss();
        }
    });

    // A model that has gone silent (a local server that died, a request lost on
    // the way) would otherwise leave the card waiting for ever. Leaving the pane
    // puts the watchdog down with the rest of it; coming back starts it again,
    // and the clock it reads has not been reset.
    let ticker = StoredValue::new(None::<IntervalHandle>);
    on_cleanup(move || {
        if let Some(handle) = ticker.try_get_value().flatten() {
            handle.clear();
        }
    });
    Effect::new(move |_| {
        // One ticker at a time.
        if let Some(previous) = ticker.get_value() {
            previous.clear();
            ticker.set_value(None);
        }
        if !busy.get() {
            return;
        }
        let handle = set_interval_with_handle(
            move || {
                if now_ms() - LAST_CHUNK.with(Cell::get) < STALL_MS {
                    return;
                }
                if local.get_untracked() && !FIRST_CHUNK.with(Cell::get) {
                    return;
                }
                next_exchange();
                let card = kept();
                let _ = card.busy.try_set(false);
                let _ = card.error.try_set(Some(t("chat_ask_stalled")));
                leptos::task::spawn_local(async {
                    let _ = stop_generation().await;
                });
            },
            Duration::from_millis(1000),
        )
        .ok();
        ticker.set_value(handle);
    });

    let has_card = move || asked.with(|a| !a.is_empty());
    let has_words = move || answer.with(|a| !a.trim().is_empty());
    let waiting = move || answer.with(String::is_empty) && error.with(Option::is_none) && busy.get();

    view! {
        <Show when=has_card>
            <section class="ask-card" aria-label=move || t("chat_ask_card_label")>
                <header class="ask-card-head">
                    <h3 class="ask-card-q">{move || asked.get()}</h3>
                    <div class="ask-card-actions">
                        <Show when=move || busy.get()>
                            <button
                                type="button"
                                class="btn subtle"
                                data-tip=move || t("chat_stop_tip")
                                on:click=move |_| {
                                    leptos::task::spawn_local(async {
                                        let _ = stop_generation().await;
                                    });
                                }
                            >
                                <IconStop />
                                <span class="btn-label">{move || t("chat_ask_stop")}</span>
                            </button>
                        </Show>
                        <Show when=move || !busy.get() && has_words()>
                            <button
                                type="button"
                                class="btn subtle"
                                data-tip=move || t("chat_ask_copy_tip")
                                on:click=move |_| {
                                    copy_text(&answer.get_untracked());
                                    notify(t("chat_ask_copied"));
                                }
                            >
                                <IconCopy />
                                <span class="btn-label">{move || t("chat_ask_copy")}</span>
                            </button>
                        </Show>
                        <button
                            type="button"
                            class="btn subtle ask-card-x"
                            aria-label=move || t("chat_ask_dismiss")
                            data-tip=move || t("chat_ask_dismiss")
                            on:click=move |_| dismiss()
                        >
                            <IconClose />
                        </button>
                    </div>
                </header>
                <div class="ask-card-body">
                    <Show when=waiting>
                        <p class="ask-card-wait" role="status" aria-live="polite">
                            <span class="spinner" aria-hidden="true"></span>
                            {move || t("chat_ask_working")}
                        </p>
                    </Show>
                    // The words stay put while they stream: only the text moves.
                    // A card that failed after some arrived keeps them above the
                    // reason.
                    <Show when=has_words>
                        <Markdown plain=true text=answer />
                    </Show>
                    {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
                </div>
            </section>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_asked_of_a_model_that_is_missing_or_busy() {
        assert_eq!(refusal(false, false), Some("chat_ask_no_model"));
        assert_eq!(refusal(false, true), Some("chat_ask_no_model"), "no model comes first");
        assert_eq!(refusal(true, true), Some("chat_ask_busy"));
        assert_eq!(refusal(true, false), None);
    }
}
