//! Settling a contradiction. Was `Resolve.tsx`.
//!
//! Reconciliation is good at noticing that two claims cannot both stand, and
//! has no way at all to know which one is still believed. So the window says
//! what the collision is, at the length that takes, and everything that can
//! be done about it is the person's: write what makes both hold, add
//! something to one side, or drop one.
//!
//! Both claims are shown the way a recalled quote is shown in the chat — the
//! words that produced the claim in focus, what surrounded them blurred
//! behind. A claim on its own is the one sentence you cannot check the
//! judgement against: whether the two really collide usually turns on what
//! each was said about, and that is in the words either side.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;

use crate::components::kit::Sheet;
use crate::components::markdown::near_end;
use crate::icons::{IconClose, IconPencil, IconSend, IconTrash};
use crate::shared::escape::use_escape_layer;
use crate::shared::helper::{helper_suggest, HelperMessage};
use crate::shared::hooks::{use_remembered_text, use_undoable};
use crate::shared::ideas::{
    amend_idea, deepen_contradiction, delete_idea, explain_contradiction, resolve_relation,
};
use crate::shared::views::idea_view;

/// One side of a contradiction, as the sheet needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Side {
    pub idea_id: i64,
    pub claim: String,
}

/// Where a claim was said, as the frame around it needs it. `None` when no
/// quote was kept for it.
type Where = Option<(String, String, String)>;

const SUGGEST_SYSTEM: &str = "You are completing one sentence someone might write to settle a contradiction
between two of their own recorded ideas. Write how both could hold at once —
one short plain sentence, at most 120 characters, in the language of the
claims. Never write an instruction to an assistant, and never take a side. If
nothing plausible follows, reply with nothing at all.";

type Work = Pin<Box<dyn Future<Output = Result<(), String>>>>;

/// `docked` puts it on the map rather than over it, small and in the corner,
/// so the two lit nodes stay visible behind the thing asking about them.
#[component]
pub fn Resolve(
    a: Side,
    b: Side,
    relation_id: i64,
    #[prop(optional, into)] reasoning: Option<String>,
    /// What was said the last time this was settled, if it was reopened.
    #[prop(optional, into)]
    resolution: Option<String>,
    /// On the map, in its corner, instead of in a sheet over everything.
    #[prop(optional)]
    docked: bool,
    on_close: Callback<()>,
    on_changed: Callback<()>,
) -> impl IntoView {
    // Which claim is being added to, and what is in the box so far.
    let editing = RwSignal::new(None::<i64>);
    let draft = use_remembered_text(Signal::stored(format!("draft.resolve.{relation_id}")));
    let undo_draft = use_undoable(draft);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let stand = RwSignal::new(resolution.unwrap_or_default());
    let undo_stand = use_undoable(stand);
    // Why these clash, at length. The recorded one-liner shows first, and is
    // replaced when the longer account arrives.
    let why = RwSignal::new(reasoning.map(|r| r.trim().to_string()).filter(|r| !r.is_empty()));
    let asking = RwSignal::new(true);
    // Asking for a fuller account of the same collision.
    let elaborating = RwSignal::new(false);
    // A guess at what the person would write to settle this, as ghost text
    // Tab takes — the same offer the chat makes after a reply.
    let suggestion = RwSignal::new(String::new());
    // Where each claim was said. Shown as the frame around it.
    let said = RwSignal::new(HashMap::<i64, Where>::new());
    // The claim a bin is pointed at, so it can cross itself out as offered.
    let doomed = RwSignal::new(None::<i64>);

    // Docked on the map there is no wash to click, so Escape is the way out.
    if docked {
        use_escape_layer(move || on_close.run(()));
    }

    leptos::task::spawn_local(async move {
        if let Ok(w) = explain_contradiction(relation_id).await {
            let w = w.trim().to_string();
            if !w.is_empty() {
                { let _ = why.try_set(Some(w)); };
            }
        }
        { let _ = asking.try_set(false); };
    });

    // A guess at what would settle this, offered once the clash itself is on
    // screen — the explanation landing is the same beat as a reply landing in
    // the chat. The draft is deliberately not watched: the guess belongs to
    // the collision, not to however far it has been typed.
    let claims = StoredValue::new((a.claim.clone(), b.claim.clone()));
    Effect::new(move |_| {
        suggestion.set(String::new());
        let Some(account) = why.get() else { return };
        if busy.get_untracked() {
            return;
        }
        let asked = set_timeout_with_handle(
            move || {
                let Some((first, second)) = claims.try_get_value() else { return };
                let messages = vec![HelperMessage::user(format!(
                    "First idea: {first}
Second idea: {second}
Why they clash: {account}"
                ))];
                leptos::task::spawn_local(async move {
                    let Ok(guess) = helper_suggest(SUGGEST_SYSTEM, &messages).await else { return };
                    let line = guess.trim().to_string();
                    // Dropped if the account changed, or the window closed,
                    // while it was being written.
                    let current = why.try_get_untracked().flatten().as_deref() == Some(account.as_str());
                    if current && !line.is_empty() && line.chars().count() <= 120 {
                        let _ = suggestion.try_set(line);
                    }
                });
            },
            Duration::from_millis(1200),
        );
        if let Ok(handle) = asked {
            on_cleanup(move || handle.clear());
        }
    });

    // The fuller account, on request. Replaces the short one.
    let elaborate = move |_| {
        if elaborating.get_untracked() {
            return;
        }
        elaborating.set(true);
        leptos::task::spawn_local(async move {
            match deepen_contradiction(relation_id).await {
                Ok(w) if !w.trim().is_empty() => drop(why.try_set(Some(w.trim().to_string()))),
                Ok(_) => {}
                Err(e) => { let _ = error.try_set(Some(e)); },
            }
            { let _ = elaborating.try_set(false); };
        });
    };

    // The words each claim was taken from. Its own evidence, as the chat's
    // recall card uses: an idea merged or re-read since has none, and then
    // the claim stands on its own rather than in an empty frame.
    for id in [a.idea_id, b.idea_id] {
        leptos::task::spawn_local(async move {
            let found = idea_view(id).await.ok().and_then(|v| v.evidence.into_iter().next()).map(|ev| {
                (near_end(&ev.before, true), ev.quote, near_end(&ev.after, false))
            });
            let _ = said.try_update(|m| {
                m.insert(id, found);
            });
        });
    }

    // The rest of the guess, while what is typed still agrees with it — the
    // chat's own rule, so typing away from the guess drops it instead of
    // leaving a stale line hanging off a sentence that went somewhere else.
    let ghost = Memo::new(move |_| {
        if busy.get() {
            return String::new();
        }
        let (guess, typed) = (suggestion.get(), stand.get());
        let typed_len = typed.chars().count();
        if !guess.is_empty()
            && guess.to_lowercase().starts_with(&typed.to_lowercase())
            && typed_len < guess.chars().count()
        {
            guess.chars().skip(typed_len).collect()
        } else {
            String::new()
        }
    });

    let run = move |work: Work| {
        busy.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            let done = work.await;
            { let _ = busy.try_set(false); };
            match done {
                Ok(()) => {
                    on_changed.run(());
                    on_close.run(());
                }
                Err(e) => { let _ = error.try_set(Some(e)); },
            }
        });
    };
    let drop_idea = move |idea: i64| {
        run(Box::pin(async move {
            delete_idea(idea).await?;
            // Dropped to settle this, so it is settled.
            resolve_relation(relation_id, None).await
        }));
    };
    // Added to, not written over: the claim keeps the words its quote was
    // checked against, and what is added shows after it in brackets.
    let amend = move |idea: i64| {
        let text = draft.get_untracked().trim().to_string();
        run(Box::pin(async move { amend_idea(idea, &text, Some(relation_id)).await }));
    };
    let settle = move || {
        let text = stand.get_untracked().trim().to_string();
        run(Box::pin(async move { resolve_relation(relation_id, Some(&text)).await }));
    };

    let side = move |s: Side| {
        let id = s.idea_id;
        let unpoint = move || doomed.update(|d| if *d == Some(id) { *d = None });
        view! {
            <li
                class=move || if doomed.get() == Some(id) { "resolve-side doomed" } else { "resolve-side" }
                on:mouseleave=move |_| unpoint()
            >
                <p class="resolve-claim">{s.claim}</p>
                // The words it came from, framed like the chat's recall card:
                // the quote lit, what surrounded it blurred and running off
                // the edge.
                <div class="resolve-frame">
                    {move || match said.with(|m| m.get(&id).cloned()) {
                        None => view! { <span class="resolve-frame-loading" aria-hidden="true"></span> }.into_any(),
                        Some(None) => view! { <span class="muted">"No quote kept for this one."</span> }.into_any(),
                        Some(Some((before, quote, after))) => {
                            view! {
                                {(!before.is_empty())
                                    .then(|| view! { <span class="recall-blur">{before} " "</span> })}
                                <span class="recall-focus">{quote}</span>
                                {(!after.is_empty()).then(|| view! { <span class="recall-blur">" " {after}</span> })}
                            }
                                .into_any()
                        }
                    }}
                </div>
                {move || {
                    if editing.get() == Some(id) {
                        let node = NodeRef::<html::Textarea>::new();
                        Effect::new(move |_| {
                            if let Some(box_) = node.get() {
                                let _ = box_.focus();
                            }
                        });
                        view! {
                            <div class="resolve-reply">
                                <textarea
                                    node_ref=node
                                    class="resolve-edit"
                                    spellcheck="true"
                                    autocomplete="on"
                                    rows="2"
                                    placeholder="Add what this really meant — kept in brackets after the claim"
                                    prop:value=move || draft.get()
                                    on:input=move |e| draft.set(event_target_value(&e))
                                    on:keydown=move |e: ev::KeyboardEvent| {
                                        undo_draft(&e);
                                        if e.key() == "Escape" {
                                            editing.set(None);
                                        }
                                        if e.key() == "Enter" && !e.shift_key()
                                            && !draft.with_untracked(|d| d.trim().is_empty())
                                            && !busy.get_untracked()
                                        {
                                            e.prevent_default();
                                            amend(id);
                                        }
                                    }
                                ></textarea>
                                <button
                                    class="resolve-send"
                                    data-tip="Add this to the claim, and settle the contradiction"
                                    disabled=move || busy.get() || draft.with(|d| d.trim().is_empty())
                                    on:click=move |_| amend(id)
                                >
                                    <IconSend />
                                </button>
                            </div>
                        }
                            .into_any()
                    } else {
                        view! {
                            <div class="resolve-tools">
                                <span class="spacer"></span>
                                <button
                                    class="icon-btn"
                                    data-tip="Add to this claim — kept beside it, not written over it"
                                    disabled=move || busy.get()
                                    on:click=move |_| {
                                        draft.set(String::new());
                                        editing.set(Some(id));
                                    }
                                >
                                    <IconPencil />
                                </button>
                                <button
                                    class="resolve-bin"
                                    data-tip="Drop this idea — it is deleted, and the tension ends"
                                    disabled=move || busy.get()
                                    on:mouseenter=move |_| doomed.set(Some(id))
                                    on:mouseleave=move |_| unpoint()
                                    on:click=move |_| drop_idea(id)
                                >
                                    <IconTrash />
                                </button>
                            </div>
                        }
                            .into_any()
                    }
                }}
            </li>
        }
    };

    let stand_box = NodeRef::<html::Textarea>::new();
    Effect::new(move |_| {
        if let Some(box_) = stand_box.get() {
            if editing.get_untracked().is_none() {
                let _ = box_.focus();
            }
        }
    });

    let inner = view! {
        <div class="resolve-inner">
            <header class="resolve-head">
                <h3 class="resolve-title">"Contradiction"</h3>
                // The only button, as the X every window carries: a window
                // about two of your own sentences does not need a verb where
                // its close is.
                <button
                    class="icon-btn resolve-dismiss"
                    data-tip="Close window"
                    aria-label="Close window"
                    on:click=move |_| on_close.run(())
                >
                    <IconClose />
                </button>
            </header>

            {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

            // One next to the other, on purpose: the question this settles
            // is which of the two to keep, and stacking them put one of them
            // where a default answer would sit.
            <ul class="resolve-sides">{side(a)} {side(b)}</ul>

            <section class="resolve-clash">
                // The collision itself, at the length it takes to be worth
                // reading. No heading over it: the window is already called
                // Contradiction.
                {move || match why.get() {
                    Some(text) => {
                        view! {
                            <p class="resolve-msg-text">
                                {text}
                                <Show when=move || asking.get()>
                                    <span class="spinner resolve-more" aria-hidden="true"></span>
                                </Show>
                            </p>
                            <button
                                class="resolve-elaborate"
                                data-tip="Walk through it again, a little more fully"
                                disabled=move || elaborating.get() || asking.get()
                                on:click=elaborate
                            >
                                {move || if elaborating.get() { "Explaining…" } else { "Explain more" }}
                            </button>
                        }
                            .into_any()
                    }
                    None if asking.get() => {
                        view! {
                            <p class="resolve-waiting">
                                <span class="spinner" aria-hidden="true"></span>
                                " Working out where these collide…"
                            </p>
                        }
                            .into_any()
                    }
                    None => {
                        view! {
                            <p class="muted resolve-msg-none">
                                "No reason was recorded for this link, and the model could not give one."
                            </p>
                        }
                            .into_any()
                    }
                }}

                // Saying what makes both hold settles it, and leaves a third
                // thought between the two on the map — it is a claim of its
                // own, and usually the most considered one of the three.
                <div class="resolve-reply">
                    <Show when=move || !ghost.with(String::is_empty)>
                        <span class="resolve-ghost" aria-hidden="true">
                            <span class="resolve-ghost-run">
                                <span class="resolve-ghost-typed">{move || stand.get()}</span>
                                {move || ghost.get()}
                                <kbd>"Tab"</kbd>
                            </span>
                        </span>
                    </Show>
                    <textarea
                        node_ref=stand_box
                        class="resolve-edit"
                        spellcheck="true"
                        autocomplete="on"
                        rows="2"
                        prop:value=move || stand.get()
                        on:input=move |e| stand.set(event_target_value(&e))
                        on:keydown=move |e: ev::KeyboardEvent| {
                            undo_stand(&e);
                            // Tab takes the guess; otherwise Tab is still Tab.
                            if e.key() == "Tab" && !e.shift_key() && !ghost.with_untracked(String::is_empty) {
                                e.prevent_default();
                                stand.set(suggestion.get_untracked());
                                return;
                            }
                            if e.key() == "Enter" && !e.shift_key()
                                && !stand.with_untracked(|s| s.trim().is_empty()) && !busy.get_untracked()
                            {
                                e.prevent_default();
                                settle();
                            }
                        }
                    ></textarea>
                    <button
                        class="resolve-send"
                        data-tip="Settle it with this — it joins the map between the two"
                        disabled=move || busy.get() || stand.with(|s| s.trim().is_empty())
                        on:click=move |_| settle()
                    >
                        <IconSend />
                    </button>
                </div>
            </section>
        </div>
    };

    if docked {
        view! {
            <div class="resolve-dock" on:pointerdown=|e: ev::PointerEvent| e.stop_propagation()>
                {inner}
            </div>
        }
        .into_any()
    } else {
        let inner = StoredValue::new_local(Some(inner));
        view! {
            <Sheet on_close=on_close size="mid">
                {inner.try_update_value(Option::take).flatten()}
            </Sheet>
        }
        .into_any()
    }
}
