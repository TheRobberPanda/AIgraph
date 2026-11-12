//! One question about how the AI is behaving, under the call toggle.
//! Was `QuickTune.tsx`.
//!
//! Only on every second new chat, and only about settings that change what the
//! model does — how it responds, whether it thinks first, whether it recalls,
//! how it answers. Settings are somewhere people go when something is already
//! wrong; this asks at the moment it is easiest to change, before the
//! conversation starts, and then gets out of the way.

use std::cell::Cell;

use leptos::prelude::*;

use crate::local::{now_ms, store, stored};
use crate::shared::settings::{get_settings, save_settings, Settings};

/// One question, and the setting change it offers.
///
/// React gave each of these an `id`; nothing read it — the list is not drawn
/// as a list and the keys went unused — so the order is the identity here.
struct Question {
    ask: &'static str,
    answer: &'static str,
    /// Whether the question is still open: a setting that already says what
    /// the answer would say is not worth asking about.
    applies: fn(&Settings) -> bool,
    patch: fn(&mut Settings),
}

/// Add one way of answering, to the end, once.
fn with_style(s: &mut Settings, style: &str) {
    s.answer_styles.retain(|x| x != style);
    s.answer_styles.push(style.to_string());
}

fn has(s: &Settings, style: &str) -> bool {
    s.answer_styles.iter().any(|x| x == style)
}

const QUESTIONS: [Question; 9] = [
    Question {
        ask: "Is the AI being too agreeable?",
        answer: "Have it push back",
        applies: |s| s.chat_stance != "challenge",
        patch: |s| s.chat_stance = "challenge".to_string(),
    },
    Question {
        ask: "Is the AI arguing with you too much?",
        answer: "Just help lay it out",
        applies: |s| s.chat_stance == "challenge",
        patch: |s| s.chat_stance = "organize".to_string(),
    },
    Question {
        ask: "Are answers slow to start?",
        answer: "Stop it thinking first",
        applies: |s| s.reasoning,
        patch: |s| s.reasoning = false,
    },
    Question {
        ask: "Are answers too shallow?",
        answer: "Let it think first",
        applies: |s| !s.reasoning,
        patch: |s| s.reasoning = true,
    },
    Question {
        ask: "Are replies too long?",
        answer: "Keep them brief",
        applies: |s| !has(s, "brief"),
        patch: |s| with_style(s, "brief"),
    },
    Question {
        ask: "Still wordy or too abstract?",
        answer: "Talk to me like a layman",
        applies: |s| !has(s, "layman"),
        patch: |s| with_style(s, "layman"),
    },
    Question {
        ask: "Is the AI too abstract?",
        answer: "Ask for examples",
        applies: |s| !has(s, "examples"),
        patch: |s| with_style(s, "examples"),
    },
    Question {
        ask: "Too much jargon?",
        answer: "Use plain words",
        applies: |s| !has(s, "plain"),
        patch: |s| with_style(s, "plain"),
    },
    Question {
        ask: "Should it connect this to what you said before?",
        answer: "Turn on recall",
        applies: |s| !s.recall,
        patch: |s| s.recall = true,
    },
];

const COUNT_KEY: &str = "quick-tune-chats";

thread_local! {
    /// When the count was last advanced, so a second mount of the same chat
    /// does not count as a second chat.
    static COUNTED_AT: Cell<f64> = const { Cell::new(0.0) };
}

/// Advance the count of new chats, and return it. Called by the app when one
/// actually starts — at launch, and whenever a conversation is filed — not when
/// the empty chat is merely shown again after visiting another tab.
pub fn next_chat_number() -> i64 {
    let n = stored(COUNT_KEY).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    let now = now_ms();
    // A development build mounts twice; a new chat is not two chats.
    if now - COUNTED_AT.with(Cell::get) < 1500.0 {
        return n;
    }
    COUNTED_AT.with(|c| c.set(now));
    store(COUNT_KEY, &(n + 1).to_string());
    n + 1
}

#[component]
pub fn QuickTune(chat: i64) -> impl IntoView {
    let settings = RwSignal::new(None::<Settings>);
    // "asking" | "done" | "gone".
    let state = RwSignal::new("asking");

    if chat % 2 == 0 {
        leptos::task::spawn_local(async move {
            if let Ok(s) = get_settings().await {
                settings.try_set(Some(s));
            }
        });
    }

    move || {
        if chat % 2 != 0 {
            return ().into_any();
        }
        let Some(s) = settings.get() else { return ().into_any() };
        if !s.quick_tune || state.get() == "gone" {
            return ().into_any();
        }
        let open = QUESTIONS.iter().filter(|q| (q.applies)(&s)).collect::<Vec<_>>();
        if open.is_empty() {
            return ().into_any();
        }
        // A different question each time it is shown, rather than the same one.
        let q = open[(chat / 2) as usize % open.len()];

        if state.get() == "done" {
            return view! {
                <div class="quick-tune">
                    <span class="quick-tune-done">
                        "Changed — it's under Settings › Conversation too."
                    </span>
                </div>
            }
                .into_any();
        }

        let answer = {
            let now = s.clone();
            move |_| {
                let mut next = now.clone();
                (q.patch)(&mut next);
                leptos::task::spawn_local(async move {
                    let kept = save_settings(&next).await.is_ok();
                    state.try_set(if kept { "done" } else { "gone" });
                });
            }
        };
        let fine = move |_| state.set("gone");
        // Off for good, not just for this chat. Settings › General is where it
        // comes back, which the tooltip says so it isn't a trapdoor.
        let off = {
            let now = s.clone();
            move |_| {
                let mut next = now.clone();
                next.quick_tune = false;
                leptos::task::spawn_local(async move {
                    let _ = save_settings(&next).await;
                    state.try_set("gone");
                });
            }
        };

        view! {
            <div class="quick-tune">
                <span class="quick-tune-ask">{q.ask}</span>
                // Plain, not `on`: the tint is what a setting already switched
                // on looks like, and this is only offering to switch it.
                <button class="btn" on:click=answer>
                    {q.answer}
                </button>
                <button class="btn" on:click=fine>
                    "It's fine"
                </button>
                <button
                    type="button"
                    class="quick-tune-switch"
                    role="switch"
                    aria-checked="true"
                    data-tip="Stop suggesting these — turn them back on in Settings › General"
                    on:click=off
                >
                    <span class="quick-tune-track" aria-hidden="true">
                        <span class="quick-tune-knob"></span>
                    </span>
                    "Suggestions"
                </button>
            </div>
        }
            .into_any()
    }
}
