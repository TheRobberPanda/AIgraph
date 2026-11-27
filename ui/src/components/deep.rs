//! A conversation's file and an idea's file: the record, read closely. Was
//! `Deep.tsx`.

use std::collections::HashSet;
use std::time::Duration;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::definitions::{Addenda, ModeLabels};
use crate::components::kit::Sheet;
use crate::components::main_idea::{attach, detach, EditClaimSheet, IdeaPicker};
use crate::components::markdown::Markdown;
use crate::components::resolve::{Resolve, Side};
use crate::format::{date_time, plain_date};
use crate::icons::IconChevron;
use crate::on_bus;
use crate::shared::categories::{category_of, CATEGORIES_CHANGED};
use crate::shared::chat::list_all_sessions;
use crate::shared::hierarchy::{is_strong, parent_choices, refs_for, spark_choices, Forest, IdeaRef};
use crate::shared::ideas::{
    extract_session, extraction_progress, list_ideas, on_ideas_changed, rate_idea, unresolve_relation,
    ExtractionProgress, Idea, EXTRACTION_PROGRESS,
};
use crate::shared::imports::is_import_conversation;
use crate::shared::i18n::t;
use crate::shared::labels::label_color;
use crate::shared::notes::{quality_score, quality_tip, OPEN_NOTE};
use crate::shared::notice::warn;
use crate::shared::recall::recall_sentences;
use crate::shared::similarity::{mark_words, repeated_sentences};
use crate::shared::views::{
    conversation_view, idea_view, locate, ConversationView, IdeaView, Segment, ViewTurn,
};
use crate::tauri::listen_scoped;

/// Group a turn's runs into paragraphs.
///
/// A long turn was one block with newlines preserved by CSS, which is to say
/// a wall — and a wall is not reread. The breaks come from the record rather
/// than from the text, so grouping is the only thing left to do here.
fn paragraphs(segments: &[Segment]) -> Vec<Vec<&Segment>> {
    let mut out: Vec<Vec<&Segment>> = Vec::new();
    for seg in segments {
        if out.is_empty() || seg.paragraph_start {
            out.push(Vec::new());
        }
        if let Some(last) = out.last_mut() {
            last.push(seg);
        }
    }
    out
}

fn turn_text(turn: &ViewTurn) -> String {
    turn.segments.iter().map(|s| s.text.as_str()).collect()
}

/// A segment's text, with the part inside `hit` wrapped so it can be
/// flashed. `from` is where the segment starts in its turn, in bytes.
fn with_hit(text: &str, from: usize, hit: Option<(usize, usize)>) -> AnyView {
    let Some((start, end)) = hit else { return text.to_string().into_any() };
    let a = start.saturating_sub(from);
    let b = end.saturating_sub(from).min(text.len());
    if a >= b || !text.is_char_boundary(a) || !text.is_char_boundary(b) {
        return text.to_string().into_any();
    }
    view! {
        {text[..a].to_string()}
        <span class="quote-hit">{text[a..b].to_string()}</span>
        {text[b..].to_string()}
    }
    .into_any()
}

/// One relation shown on a file: a contradiction, or a walk-back.
///
/// `a` is the side the file belongs to, `b` the other, and `label` is how
/// the row names it. A shared shape because an idea's file and a
/// conversation's show the same relation from the two sides.
#[derive(Clone, Debug, PartialEq)]
struct Clash {
    relation_id: i64,
    a: Side,
    b: Side,
    label: String,
    reasoning: Option<String>,
    resolved: bool,
    resolution: Option<String>,
}

fn or_else<'a>(first: &'a str, second: &'a str) -> &'a str {
    if first.is_empty() { second } else { first }
}

/// The contradictions involving this file, and the sheet that settles them.
///
/// Unsettled first: a tension you cannot act on is just a complaint. Settled
/// ones stay below, quieter, so a decision taken in haste can be taken back.
#[component]
fn Contradictions(clashes: Vec<Clash>, on_changed: Callback<()>, on_error: Callback<String>) -> impl IntoView {
    let settling = RwSignal::new(None::<Clash>);
    let busy = RwSignal::new(None::<i64>);
    let (open, settled): (Vec<Clash>, Vec<Clash>) = clashes.into_iter().partition(|c| !c.resolved);

    view! {
        {open
            .into_iter()
            .map(|c| {
                let pick = c.clone();
                view! {
                    <div class="at-odds">
                        <p class="at-odds-head">"This sits badly with"</p>
                        <p class="at-odds-claim">{c.label}</p>
                        {c.reasoning.filter(|r| !r.is_empty()).map(|r| view! { <p class="blurb">{r}</p> })}
                        <button class="btn subtle" on:click=move |_| settling.set(Some(pick.clone()))>
                            "Resolve it"
                        </button>
                    </div>
                }
            })
            .collect::<Vec<_>>()}

        {settled
            .into_iter()
            .map(|c| {
                let id = c.relation_id;
                view! {
                    <div class="at-odds settled">
                        <p class="at-odds-head">"Settled with"</p>
                        <p class="at-odds-claim">{c.label}</p>
                        {c
                            .resolution
                            .filter(|r| !r.is_empty())
                            .map(|r| {
                                view! {
                                    <p class="at-odds-stand">
                                        <span class="muted">"Both stand because "</span>
                                        {r}
                                    </p>
                                }
                            })}
                        <button
                            class="btn subtle"
                            disabled=move || busy.get() == Some(id)
                            data-tip="Argue it again — the line comes back on the map"
                            on:click=move |_| {
                                busy.set(Some(id));
                                leptos::task::spawn_local(async move {
                                    match unresolve_relation(id).await {
                                        Ok(()) => on_changed.run(()),
                                        Err(e) => on_error.run(e),
                                    }
                                    let _ = busy.try_set(None);
                                });
                            }
                        >
                            "Resolve it again"
                        </button>
                    </div>
                }
            })
            .collect::<Vec<_>>()}

        {move || {
            settling.get().map(|c| {
                view! {
                    <Resolve
                        a=c.a
                        b=c.b
                        relation_id=c.relation_id
                        reasoning=c.reasoning.unwrap_or_default()
                        resolution=c.resolution.unwrap_or_default()
                        on_close=Callback::new(move |()| settling.set(None))
                        on_changed=on_changed
                    />
                }
            })
        }}
    }
}

/// Where an idea was softened and both sides were kept: (claims, reasoning).
///
/// Marked apart from a contradiction: nothing here is unsettled, and there
/// is nothing to resolve. The muted line says why it is not a clash.
fn walkbacks(rows: Vec<(String, Option<String>)>) -> impl IntoView {
    (!rows.is_empty()).then(|| {
        view! {
            <h2 class="section">"Walk-backs"</h2>
            {rows
                .into_iter()
                .map(|(claims, reasoning)| {
                    view! {
                        <div class="at-odds walkback">
                            <p class="at-odds-claim">{claims}</p>
                            {reasoning.filter(|r| !r.is_empty()).map(|r| view! { <p class="blurb">{r}</p> })}
                            <p class="muted">"You were unsure — both ideas are kept."</p>
                        </div>
                    }
                })
                .collect::<Vec<_>>()}
        }
    })
}

/// Bring a mark into the middle of its column.
///
/// The transcript's own column is the scroller, not the whole file. It used
/// to be the pane: running the pointer down the list of extracted ideas
/// scrolled the entire page, so the list you were reading slid out from
/// under the pointer as each row answered it.
fn centre(mark: &web_sys::Element) {
    let Some(scroller) = mark.closest(".deep-main").ok().flatten() else { return };
    let top = mark.get_bounding_client_rect().top() - scroller.get_bounding_client_rect().top()
        + f64::from(scroller.scroll_top())
        - f64::from(scroller.client_height()) / 2.0;
    let to = web_sys::ScrollToOptions::new();
    to.set_top(top.max(0.0));
    to.set_behavior(web_sys::ScrollBehavior::Smooth);
    scroller.scroll_to_with_scroll_to_options(&to);
}

/// Pulse some marks a few times, then leave them as they were.
///
/// The class is removed afterwards rather than left on: a permanent marker
/// would still be there the next time this file is opened for another
/// reason, pointing at something nobody asked about.
fn flash(marks: Vec<web_sys::Element>) {
    for m in &marks {
        let _ = m.class_list().add_1("flashing");
    }
    set_timeout(
        move || {
            for m in &marks {
                let _ = m.class_list().remove_1("flashing");
            }
        },
        Duration::from_millis(2600),
    );
}

/// How a recorded AI setting reads on screen. An unknown value is simply not
/// named, which is better than inventing a label for it.
fn stance_word(stance: &str) -> Option<&'static str> {
    match stance {
        "neutral" => Some("default"),
        "challenge" => Some("pushed back"),
        "organize" => Some("laid out"),
        "connect" => Some("connected"),
        _ => None,
    }
}

/// One entry in the list of what was taken from a conversation.
#[derive(Clone, PartialEq)]
struct Taken {
    idea_id: i64,
    title: String,
    quote: String,
    reasoning: String,
}

/// A conversation's file.
///
/// The transcript as it happened, with the words that produced ideas
/// highlighted in place — only ever the human's words. Hovering a highlight
/// shows *why* the model read those words as that claim, which is what makes
/// the extraction inspectable rather than something you have to take on
/// faith.
#[component]
pub fn ConversationFile(
    session_id: i64,
    /// An idea whose words to go straight to and flash — set when this file
    /// was opened by clicking that idea's quote somewhere else. A citation
    /// that drops you at the top of a transcript has not taken you anywhere.
    #[prop(optional, into)]
    highlight_idea: Option<i64>,
    /// Words to go to and flash that are not an idea's — a definition's
    /// quote, when the file was opened from the list of definitions.
    #[prop(optional, into)]
    flash_quote: Option<String>,
    /// Pointing at one of these picks it out on the map behind the panel.
    #[prop(optional, into)]
    on_trace: Option<Callback<Option<i64>>>,
    /// Without it there is no Back button — the side by side view closes as
    /// one.
    #[prop(optional, into)]
    on_close: Option<Callback<()>>,
    /// Opened from the repeat warning: tint it, so it is clear this file is
    /// being shown as a suspected duplicate rather than as the one you picked.
    #[prop(optional)]
    repeat_warning: bool,
    /// Not read for ideas yet: its empty list is covered by a button that
    /// reads it, since "nothing was recorded" there would be a verdict nobody
    /// has reached.
    #[prop(optional, into)]
    unread: Signal<bool>,
    /// Told once a read started from here has finished.
    #[prop(optional, into)]
    on_read: Option<Callback<()>>,
    /// Read beside a conversation it likely repeats: the other one's words.
    /// Set, the file drops its idea marks, tag and extracted list, and marks
    /// instead the sentences said in both.
    #[prop(optional, into)]
    compare_with: Option<Signal<String>>,
    /// The words the repeat was flagged on, marked lightly wherever they sit.
    #[prop(optional, into)]
    shared_words: Option<Signal<HashSet<String>>>,
    /// Told this conversation's own words once loaded, for the other side.
    #[prop(optional, into)]
    on_user_text: Option<Callback<String>>,
    /// Buttons for the head, beside the title.
    #[prop(optional, into)]
    actions: Option<ViewFn>,
    /// A mark after the title, such as the repeat tag when compared.
    #[prop(optional, into)]
    title_mark: Option<ViewFn>,
    /// Extra class on the file's root.
    #[prop(optional, into)]
    class: String,
) -> impl IntoView {
    let view_ = RwSignal::new(None::<ConversationView>);
    let error = RwSignal::new(None::<String>);
    // Which recorded idea is being pointed at, so its source can be shown.
    let trace = RwSignal::new(None::<i64>);
    let transcript = NodeRef::<html::Div>::new();
    // An idea opened over this file rather than instead of it. Reading an
    // idea and reading the conversation it came from is one act, and
    // swapping the panel's contents made it two.
    let open_idea = RwSignal::new(None::<i64>);
    // Read from here during this visit, so the cover can go.
    let read_here = RwSignal::new(false);
    // Whichever conversation is being read right now, anywhere — reading is
    // one at a time, so this one waits on it.
    let running_id = RwSignal::new(None::<i64>);
    let covered = Memo::new(move |_| unread.get() && !read_here.get());
    let category = RwSignal::new(category_of(Some(session_id)));
    on_bus!(CATEGORIES_CHANGED, move |()| {
        let _ = category.try_set(category_of(Some(session_id)));
    });
    let comparing = compare_with.is_some();

    let load = move || {
        leptos::task::spawn_local(async move {
            match conversation_view(session_id).await {
                Ok(v) => {
                    let _ = view_.try_set(Some(v));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    load();

    Effect::new(move |_| {
        if !covered.get() {
            return;
        }
        let running = |p: ExtractionProgress| p.running.map(|r| r.session_id);
        leptos::task::spawn_local(async move {
            if let Ok(p) = extraction_progress().await {
                let _ = running_id.try_set(running(p));
            }
        });
        listen_scoped(EXTRACTION_PROGRESS, move |p: ExtractionProgress| {
            let _ = running_id.try_set(running(p));
        });
    });

    let read_now = move |_| {
        running_id.set(Some(session_id));
        leptos::task::spawn_local(async move {
            match extract_session(session_id).await {
                Ok(_) => {
                    let _ = read_here.try_set(true);
                    load();
                    if let Some(cb) = on_read {
                        cb.run(());
                    }
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = running_id.try_set(None);
        });
    };

    // One entry per idea, with the words it came from.
    let taken = Memo::new(move |_| {
        let mut out: Vec<Taken> = Vec::new();
        view_.with(|v| {
            for s in v.iter().flat_map(|v| &v.turns).flat_map(|t| &t.segments) {
                let Some(idea_id) = s.idea_id else { continue };
                if out.iter().any(|t| t.idea_id == idea_id) {
                    continue;
                }
                let title = s.title.clone().filter(|t| !t.is_empty()).or_else(|| s.claim.clone());
                out.push(Taken {
                    idea_id,
                    title: title.unwrap_or_default(),
                    quote: s.text.clone(),
                    reasoning: s.reasoning.clone().unwrap_or_default(),
                });
            }
        });
        out
    });

    // Bring the words an idea came from into view, in the middle of the
    // pane. Pointing at an entry is asking "where did this come from";
    // answering with a highlight somewhere off-screen is not an answer.
    // Centred rather than merely scrolled into view, because a span that
    // lands hard against the top edge has no surrounding sentence to read it
    // against.
    let show = move |idea: i64| -> Option<web_sys::Element> {
        let found = transcript
            .try_get_untracked()
            .flatten()?
            .query_selector(&format!("mark[data-idea=\"{idea}\"]"))
            .ok()
            .flatten()?;
        centre(&found);
        Some(found)
    };
    let show_and_flash = move |idea: i64| {
        if let Some(mark) = show(idea) {
            let _ = trace.try_set(Some(idea));
            flash(vec![mark]);
        }
    };

    // Go to an idea's words and flash them. Arriving from a citation, the
    // highlight is already one of several on the page and looks like all the
    // others — so it pulses a few times, which is the only thing on a page
    // of static text that the eye goes to on its own.
    if let Some(idea) = highlight_idea {
        Effect::new(move |_| {
            if view_.with(Option::is_none) {
                return;
            }
            // After paint: the marks do not exist until the transcript has
            // rendered.
            crate::local::frame(move || show_and_flash(idea));
        });
    }

    // A definition's words, found in whichever of the person's turns holds
    // them: (turn id, byte range).
    let quote_hit = Memo::new(move |_| {
        let quote = flash_quote.as_deref()?;
        view_.with(|v| {
            v.iter()
                .flat_map(|v| &v.turns)
                .filter(|t| t.role == "user")
                .find_map(|t| Some((t.id, locate(&turn_text(t), quote)?)))
        })
    });
    // Gone to and flashed the same way an idea's words are. The words can
    // run across several segments, so every piece of them flashes together.
    Effect::new(move |_| {
        if quote_hit.get().is_none() {
            return;
        }
        crate::local::frame(move || {
            let Some(found) =
                transcript.try_get_untracked().flatten().and_then(|b| b.query_selector_all(".quote-hit").ok())
            else {
                return;
            };
            let hits: Vec<web_sys::Element> =
                (0..found.length()).filter_map(|i| found.item(i)?.dyn_into().ok()).collect();
            if let Some(first) = hits.first() {
                centre(first);
                flash(hits);
            }
        });
    });

    if let Some(cb) = on_user_text {
        Effect::new(move |_| {
            view_.with(|v| {
                if let Some(v) = v {
                    let said: Vec<String> =
                        v.turns.iter().filter(|t| t.role == "user").map(turn_text).collect();
                    cb.run(said.join("\n"));
                }
            });
        });
    }

    // Read somewhere else while open — the queue, or a read started on an
    // earlier visit that was still going when this one began. The transcript
    // was loaded before any ideas existed, so it had no highlights to show
    // and never got them.
    Effect::new(move |was: Option<bool>| {
        let now = unread.get();
        if was == Some(true) && !now {
            load();
        }
        now
    });
    Effect::new(move |last: Option<Option<i64>>| {
        let now = running_id.get();
        if last == Some(Some(session_id)) && now != Some(session_id) {
            load();
        }
        now
    });

    // Closing the file must not leave a node lit on the map behind it.
    if let Some(cb) = on_trace {
        on_cleanup(move || cb.run(None));
    }
    let tell_trace = move |idea: Option<i64>| {
        if let Some(cb) = on_trace {
            cb.run(idea);
        }
    };

    // The list of what was taken from this one. Shared by the transcript
    // view and the document view — an import is read back as a document, but
    // what came out of it is the same list either way.
    let aside = move || {
        view! {
            <aside class=move || if covered.get() { "deep-aside covered" } else { "deep-aside" }>
                <h2 class="taken-head">"Extracted ideas"</h2>
                <Show when=move || covered.get()>
                    <div class="read-cover">
                        <button class="read-now" disabled=move || running_id.get().is_some() on:click=read_now>
                            {move || match running_id.get() {
                                Some(id) if id == session_id => "Reading…",
                                Some(_) => "Another is being read…",
                                None => "Read for ideas",
                            }}
                        </button>
                        <span class="read-cover-note">"Not read yet — nothing has been taken from it."</span>
                    </div>
                </Show>
                <Show
                    when=move || !taken.with(Vec::is_empty)
                    fallback=move || {
                        view! {
                            <p class="blurb">
                                {move || {
                                    if covered.get() {
                                        "Not read for ideas yet."
                                    } else {
                                        "Nothing was recorded from this one."
                                    }
                                }}
                            </p>
                        }
                    }
                >
                    <ul class="list" on:mouseleave=move |_| tell_trace(None)>
                        <For each=move || taken.get() key=|t| t.idea_id let:t>
                            {
                                let id = t.idea_id;
                                let (reasoning, quote) = (t.reasoning.clone(), t.quote.clone());
                                view! {
                                    <li>
                                        <button
                                            class="row-btn"
                                            on:click=move |_| open_idea.set(Some(id))
                                            on:mouseenter=move |_| {
                                                trace.set(Some(id));
                                                tell_trace(Some(id));
                                                show(id);
                                            }
                                            on:mouseleave=move |_| {
                                                trace.set(None);
                                                tell_trace(None);
                                            }
                                        >
                                            <span class="dot"></span>
                                            <span class="row-main">
                                                {t.title.clone()}
                                                // The quote alone rarely says
                                                // why it was recorded — the
                                                // crystallisation is the part
                                                // that does. Two blocks, not
                                                // two inline spans.
                                                <Show when=move || trace.get() == Some(id)>
                                                    <span class="trace">
                                                        {(!reasoning.is_empty())
                                                            .then(|| view! { <em class="trace-why">{reasoning.clone()}</em> })}
                                                        <span class="trace-quote">"“" {quote.clone()} "”"</span>
                                                    </span>
                                                </Show>
                                            </span>
                                        </button>
                                    </li>
                                }
                            }
                        </For>
                    </ul>
                </Show>

                {move || {
                    view_.with(|v| {
                        let v = v.as_ref()?;
                        let clashes: Vec<Clash> = v
                            .contradictions
                            .iter()
                            .map(|c| Clash {
                                relation_id: c.relation_id,
                                a: Side { idea_id: c.idea_id, claim: c.idea_claim.clone() },
                                b: Side { idea_id: c.other_id, claim: c.other_claim.clone() },
                                label: format!(
                                    "{} ⟷ {}",
                                    or_else(&c.idea_title, &c.idea_claim),
                                    or_else(&c.other_title, &c.other_claim),
                                ),
                                reasoning: c.reasoning.clone(),
                                resolved: c.resolved,
                                resolution: c.resolution.clone(),
                            })
                            .collect();
                        let softened = v
                            .walkbacks
                            .iter()
                            .map(|w| (format!("{} ⟷ {}", w.idea_claim, w.other_claim), w.reasoning.clone()))
                            .collect();
                        Some(view! {
                            {(!clashes.is_empty()).then(|| view! { <h2 class="section">"Contradictions"</h2> })}
                            <Contradictions
                                clashes=clashes
                                on_changed=Callback::new(move |()| load())
                                on_error=Callback::new(move |e| error.set(Some(e)))
                            />
                            {walkbacks(softened)}
                        })
                    })
                }}
            </aside>
        }
    };

    // The person's turn, as written, with what was taken from it marked.
    let user_turn = move |turn: &ViewTurn| {
        if let Some(other) = compare_with {
            let text = turn_text(turn);
            return view! {
                <div class="turn user">
                    <p class="turn-para">
                        {move || {
                            let words = shared_words.map(|w| w.get()).unwrap_or_default();
                            repeated_sentences(&text, &other.get())
                                .into_iter()
                                .map(|(part, repeated)| {
                                    if repeated {
                                        view! { <mark class="repeated-part">{part}</mark> }.into_any()
                                    } else if words.is_empty() {
                                        view! { <span>{part}</span> }.into_any()
                                    } else {
                                        view! {
                                            <span>
                                                {mark_words(&part, &words)
                                                    .into_iter()
                                                    .map(|(w, hit)| {
                                                        if hit {
                                                            view! { <mark class="repeated-word">{w}</mark> }.into_any()
                                                        } else {
                                                            w.into_any()
                                                        }
                                                    })
                                                    .collect::<Vec<_>>()}
                                            </span>
                                        }
                                            .into_any()
                                    }
                                })
                                .collect::<Vec<_>>()
                        }}
                    </p>
                </div>
            }
            .into_any();
        }
        let hit = quote_hit.get_untracked().filter(|(id, _)| *id == turn.id).map(|(_, range)| range);
        let paras = paragraphs(&turn.segments);
        let many = paras.len() > 1;
        let mut offset = 0;
        let body: Vec<_> = paras
            .into_iter()
            .enumerate()
            .map(|(p, para)| {
                let runs: Vec<AnyView> = para
                    .into_iter()
                    .map(|seg| {
                        let from = offset;
                        offset += seg.text.len();
                        let Some(idea) = seg.idea_id else {
                            return view! { <span>{with_hit(&seg.text, from, hit)}</span> }.into_any();
                        };
                        let reasoning = seg.reasoning.clone().filter(|r| !r.is_empty());
                        view! {
                            <mark
                                class=move || if trace.get() == Some(idea) { "extracted lit" } else { "extracted" }
                                data-idea=idea.to_string()
                                style=format!("--tag-color: {}", label_color(seg.tag.as_deref().unwrap_or("")))
                                on:mouseenter=move |e: ev::MouseEvent| {
                                    // Whether the why-hint opens right or
                                    // left is decided at the moment it is
                                    // asked for: opening right from a mark
                                    // near the transcript's edge would run
                                    // the hint across the boundary where the
                                    // extracted-ideas panel sits.
                                    let Some(mark) = e
                                        .current_target()
                                        .and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
                                    let Some(column) = mark.closest(".deep-main").ok().flatten() else { return };
                                    let root = document()
                                        .document_element()
                                        .and_then(|r| window().get_computed_style(&r).ok().flatten())
                                        .and_then(|s| s.get_property_value("font-size").ok())
                                        .and_then(|s| s.trim_end_matches("px").parse::<f64>().ok())
                                        .unwrap_or(16.0);
                                    let flip = mark.get_bounding_client_rect().left() + root * 28.0
                                        > column.get_bounding_client_rect().right();
                                    let _ = mark.class_list().toggle_with_force("flip", flip);
                                }
                                on:click=move |_| open_idea.set(Some(idea))
                            >
                                {with_hit(&seg.text, from, hit)}
                                {reasoning
                                    .map(|r| {
                                        view! {
                                            <span class="why">
                                                <em>{r}</em>
                                            </span>
                                        }
                                    })}
                            </mark>
                        }
                        .into_any()
                    })
                    .collect();
                view! {
                    <p class="turn-para">
                        // Numbered only where there is more than one: a lone
                        // "1" beside a single paragraph is a label for
                        // nothing. They exist so a long turn can be pointed
                        // at — "the third paragraph".
                        {many.then(|| view! { <span class="para-n">{p + 1}</span> })}
                        {runs}
                    </p>
                }
            })
            .collect();
        view! { <div class="turn user">{body}</div> }.into_any()
    };

    let root_class = {
        let mut c = String::from("pane-inner deep-file");
        if repeat_warning {
            c.push_str(" repeat-file");
        }
        if !class.is_empty() {
            c.push(' ');
            c.push_str(&class);
        }
        c
    };

    // Its own scroll regions rather than one for the whole file: the
    // transcript and the list of what came out of it are two things read
    // against each other, and moving one must not move the other.
    view! {
        <div class=root_class>
            <header class="head">
                {on_close.map(|cb| view! { <button class="btn" on:click=move |_| cb.run(())>"← Back"</button> })}
                {move || {
                    view_.with(|v| {
                        let v = v.as_ref()?;
                        let name = if v.title.is_empty() { date_time(&v.started_at) } else { v.title.clone() };
                        Some(view! {
                            <span class="deep-title">
                                <span class="muted">{name}</span>
                                <ModeLabels modes=v.modes.clone() />
                                // The group rides as a dot in its colour, as
                                // in the rail — not a word chip. The dot
                                // names itself on hover.
                                {move || {
                                    let c = category.get();
                                    (!c.is_empty() && !comparing)
                                        .then(|| {
                                            view! {
                                                <span
                                                    class="group-dot"
                                                    data-tip=c.clone()
                                                    aria-label=format!("Category: {c}")
                                                >
                                                    <i style=format!("background: {}", label_color(&c))></i>
                                                </span>
                                            }
                                        })
                                }}
                                {title_mark.as_ref().map(|m| m.run())}
                            </span>
                        })
                    })
                }}
                // The log of what was mapped of a note reads as a transcript, as
                // it is. The words themselves are in the note, so it says so.
                {move || {
                    view_.with(|v| {
                        let v = v.as_ref()?;
                        let id = v.note_id.filter(|_| v.kind == "note")?;
                        Some(view! {
                            <button
                                class="btn open-note"
                                data-tip=t("note_source_tip")
                                on:click=move |_| OPEN_NOTE.with(|b| b.emit(id))
                            >
                                {t("note_open_source")}
                            </button>
                        })
                    })
                }}
                {actions.map(|a| view! { <span class="deep-actions">{a.run()}</span> })}
            </header>

            {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
            {move || {
                view_.with(|v| {
                    let Some(v) = v else { return view! { <p class="muted">"Loading…"</p> }.into_any() };
                    if is_import_conversation(&v.model) {
                        // An import reads as the document it came from, not
                        // as a transcript of a conversation that never
                        // happened — markdown, in one column, with what was
                        // read out of it beside it.
                        return view! {
                            <div class="deep-split">
                                <div class="deep-main">
                                    <div class="deep-doc">
                                        {v.turns.iter().map(|t| view! { <Markdown text=turn_text(t) /> }).collect::<Vec<_>>()}
                                    </div>
                                </div>
                                {aside()}
                            </div>
                        }
                        .into_any();
                    }
                    let stance = v.ai_profile.get("stance").cloned().flatten().and_then(|s| stance_word(&s));
                    // The conversation first, as it happened. What was taken
                    // from it sits beside it — the record is the thing, and
                    // the notes are notes on it, not a replacement for it.
                    view! {
                        <div class="deep-split">
                            <div class="deep-main">
                                <div class="deep-transcript" node_ref=transcript>
                                    {v
                                        .turns
                                        .iter()
                                        .map(|turn| {
                                            if turn.role == "user" {
                                                user_turn(turn)
                                            } else {
                                                view! {
                                                    <Reply text=turn_text(turn) digest=turn.digest.clone() stance=stance />
                                                }
                                                    .into_any()
                                            }
                                        })
                                        .collect::<Vec<_>>()}
                                </div>
                            </div>
                            {(!comparing).then(aside)}
                        </div>
                    }
                    .into_any()
                })
            }}

            // Stacked over this file, not in place of it — closing it puts
            // you back exactly where you were reading.
            {move || {
                open_idea.get().map(|idea| {
                    let shut = Callback::new(move |()| open_idea.set(None));
                    view! {
                        <Sheet depth=1 on_close=shut>
                            <IdeaFile
                                idea_id=idea
                                // Already reading the conversation this quote
                                // came from: going "to" it means closing the
                                // idea and flashing the words, not opening a
                                // second copy of the file underneath.
                                on_open_conversation=Callback::new(move |(_, at): (i64, Option<i64>)| {
                                    open_idea.set(None);
                                    if let Some(at) = at {
                                        show_and_flash(at);
                                    }
                                })
                                on_close=shut
                            />
                        </Sheet>
                    }
                })
            }}
        </div>
    }
}

/// Where a reply shown in part stops: (what is shown, whether it was cut).
///
/// A hard character count cut wherever it landed — usually a few words into
/// the next paragraph, which then sat there visible under the ellipsis. So
/// the cut looks for the last paragraph break inside the budget and ends the
/// preview there; a reply with no paragraph in reach ends at the last whole
/// sentence instead. What is shown is always whole.
fn clip_reply(text: &str, limit: usize) -> (String, bool) {
    if text.chars().count() <= limit {
        return (text.to_string(), false);
    }
    let head: String = text.chars().take(limit).collect();
    if let Some(paragraph) = head.rfind("\n\n").filter(|p| *p > 0) {
        return (head[..paragraph].to_string(), true);
    }
    let sentence = [". ", "! ", "? "].iter().filter_map(|end| head.rfind(end)).max();
    if let Some(at) = sentence.filter(|s| *s > 0) {
        return (head[..=at].to_string(), true);
    }
    (head.trim_end().to_string(), true)
}

/// The sentences of a reply that drew on something said before, each with
/// its hover card.
fn recall_note(items: Vec<(i64, String)>) -> impl IntoView {
    (!items.is_empty()).then(|| {
        view! {
            <div class="reply-recall">
                <span class="reply-recall-head">"Drew on what you said before"</span>
                {items
                    .into_iter()
                    .map(|(idea, sentence)| view! { <Markdown text=format!("[{sentence}](recall:{idea})") plain=true /> })
                    .collect::<Vec<_>>()}
            </div>
        }
    })
}

/// One answer, shown short.
///
/// Nothing is injected into the conversation to make the assistant terser —
/// it answers at whatever length it likes. The condensing happens
/// afterwards, on the record, and the answer itself is always one click
/// below. Left in full, two or three thousand characters of reply against a
/// sentence of thinking turns the page into somewhere the machine does all
/// the talking.
#[component]
fn Reply(text: String, digest: Option<String>, stance: Option<&'static str>) -> impl IntoView {
    let full = RwSignal::new(false);
    let (shown, long) = clip_reply(&text, 420);
    let length = text.chars().count();
    let digest = digest.filter(|d| !d.is_empty());
    let has_digest = digest.is_some();

    // The sentences that drew on something said before. The short version is
    // written afresh and carries no markers, so without these the recall the
    // chat showed was gone from the record of it.
    let recalls = recall_sentences(&text);
    let shown_ids: HashSet<i64> = recall_sentences(&shown).into_iter().map(|(id, _)| id).collect();
    let past_cut: Vec<(i64, String)> =
        recalls.iter().filter(|(id, _)| !shown_ids.contains(id)).cloned().collect();
    let text = StoredValue::new(text);
    let shown = StoredValue::new(format!("{shown}…"));
    let recalls = StoredValue::new(recalls);
    let past_cut = StoredValue::new(past_cut);
    let digest = StoredValue::new(digest);

    move || {
        if let (Some(short), false) = (digest.get_value(), full.get()) {
            return view! {
                <div class="turn assistant">
                    // Which settings this answer was given under. Two
                    // conversations that read very differently otherwise
                    // look like the same thing happening twice.
                    {stance.map(|s| view! { <span class="stance-tag">{s}</span> })}
                    <div class="digest">{short}</div>
                    {recall_note(recalls.get_value())}
                    <button
                        class="icon-btn expand-toggle"
                        data-tip="Read the answer in full"
                        on:click=move |_| full.set(true)
                    >
                        <IconChevron />
                    </button>
                </div>
            }
            .into_any();
        }
        let is_full = full.get();
        let clipped = !has_digest && long && !is_full;
        view! {
            <div class=if clipped { "turn assistant clipped" } else { "turn assistant" }>
                <Markdown text=if clipped { shown.get_value() } else { text.get_value() } />
                // Cut short, a recalled sentence past the cut would go unseen.
                {clipped.then(|| recall_note(past_cut.get_value()))}
                {(has_digest || long)
                    .then(|| {
                        view! {
                            <button
                                class=if has_digest || is_full {
                                    "icon-btn expand-toggle flip"
                                } else {
                                    "icon-btn expand-toggle"
                                }
                                data-tip=if has_digest {
                                    "Show the short version".to_string()
                                } else if is_full {
                                    "Show less".to_string()
                                } else {
                                    format!("Show all {length} characters")
                                }
                                on:click=move |_| full.set(!is_full && !has_digest)
                            >
                                <IconChevron />
                            </button>
                        }
                    })}
            </div>
        }
        .into_any()
    }
}

/// An idea's file: everything supporting it, and how it has changed.
///
/// A main idea has no quotes to show, so its file is a different page (see
/// `MainIdeaFile`) whose sparks and parents are links to other ideas' files. Those
/// open in place, and Back walks the way you came before it closes the file.
#[component]
pub fn IdeaFile(
    idea_id: i64,
    /// Go to the conversation a quote came from. The idea comes with it so
    /// the transcript can go straight to those words and flash them, rather
    /// than opening at the top and leaving them to be found.
    on_open_conversation: Callback<(i64, Option<i64>)>,
    on_close: Callback<()>,
) -> impl IntoView {
    let shown = RwSignal::new(idea_id);
    let trail = RwSignal::new(Vec::<i64>::new());
    let go = Callback::new(move |next: i64| {
        trail.update(|t| t.push(shown.get_untracked()));
        shown.set(next);
    });
    let back = Callback::new(move |()| match trail.try_update(Vec::pop).flatten() {
        Some(previous) => shown.set(previous),
        None => on_close.run(()),
    });
    view! {
        {move || {
            let id = shown.get();
            view! {
                <IdeaFileBody
                    idea_id=id
                    on_open_conversation=on_open_conversation
                    on_open_idea=go
                    on_close=back
                />
            }
        }}
    }
}

#[component]
fn IdeaFileBody(
    idea_id: i64,
    on_open_conversation: Callback<(i64, Option<i64>)>,
    on_open_idea: Callback<i64>,
    on_close: Callback<()>,
) -> impl IntoView {
    let view_ = RwSignal::new(None::<IdeaView>);
    let error = RwSignal::new(None::<String>);
    // Which of its sources are a note's log, once the sessions are known: an
    // idea read from a note says "note", one read before notes were mapped
    // still says "conversation". (A conversation's own tags are not shown.)
    let note_logs = RwSignal::new(None::<HashSet<i64>>);

    let load = move || {
        leptos::task::spawn_local(async move {
            match idea_view(idea_id).await {
                Ok(v) => {
                    let _ = view_.try_set(Some(v));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    load();

    Effect::new(move |_| {
        let Some(from) =
            view_.with(|v| v.as_ref().map(|v| v.evidence.iter().map(|e| e.session_id).collect::<HashSet<_>>()))
        else {
            return;
        };
        leptos::task::spawn_local(async move {
            let logs: HashSet<i64> = list_all_sessions(None)
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|s| s.is_note_log() && from.contains(&s.id))
                .map(|s| s.id)
                .collect();
            let _ = note_logs.try_set(Some(logs));
        });
    });

    // Every idea, asked for only when this one might be a main idea: one read
    // out of a conversation always has a quote, and a main idea never does.
    let all = RwSignal::new(Vec::<Idea>::new());
    let asked = RwSignal::new(false);
    let load_all = move || {
        leptos::task::spawn_local(async move {
            if let Ok(list) = list_ideas(None).await {
                let _ = all.try_set(list);
            }
        });
    };
    Effect::new(move |_| {
        let bare = view_.with(|v| v.as_ref().is_some_and(|v| v.evidence.is_empty()))
            || error.with(Option::is_some);
        if bare && !asked.get_untracked() {
            asked.set(true);
            load_all();
        }
    });
    let is_main = Memo::new(move |_| all.with(|l| l.iter().any(|i| i.id == idea_id && i.kind == "main")));
    // Putting ideas under it and taking them away both announce themselves.
    on_ideas_changed(move || {
        // The event can arrive as the file is being swapped for another.
        if is_main.try_get_untracked() == Some(true) {
            load_all();
        }
    });

    view! {
        {move || {
            if is_main.get() {
                return view! {
                    <MainIdeaFile
                        idea_id=idea_id
                        all=all
                        reload=Callback::new(move |()| load_all())
                        on_open_idea=on_open_idea
                        on_close=on_close
                    />
                }
                .into_any();
            }
            view! {
        <div class="pane-inner">
            <header class="head">
                <button class="btn" on:click=move |_| on_close.run(())>"← Back"</button>
                {move || {
                    view_.with(|v| {
                        let v = v.as_ref().filter(|v| v.evidence.len() > 1)?;
                        let from = v.evidence.iter().map(|e| e.session_id).collect::<HashSet<_>>();
                        // Said once the sessions are known, rather than guessed.
                        let logs = note_logs.get()?;
                        let n = from.len();
                        let notes = from.iter().filter(|id| logs.contains(id)).count();
                        Some(view! { <span class="muted">"across " {n} " " {sources_word(n, notes)}</span> })
                    })
                }}
            </header>

            {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
            {move || {
                let Some(v) = view_.get() else { return view! { <p class="muted">"Loading…"</p> }.into_any() };
                let id = v.id;
                let clashes: Vec<Clash> = v
                    .contradictions
                    .iter()
                    .map(|c| Clash {
                        relation_id: c.relation_id,
                        a: Side { idea_id: id, claim: v.claim.clone() },
                        b: Side { idea_id: c.other_id, claim: c.other_claim.clone() },
                        label: c.other_claim.clone(),
                        reasoning: c.reasoning.clone(),
                        resolved: c.resolved,
                        resolution: c.resolution.clone(),
                    })
                    .collect();
                let softened = v
                    .walkbacks
                    .iter()
                    .map(|w| (format!("{} ⟷ {}", v.claim, w.other_claim), w.reasoning.clone()))
                    .collect();
                view! {
                    // The title, and nothing under it. The claim used to sit
                    // here as a second line, and it is the same sentence
                    // said at greater length — two headings for one idea.
                    <h2 class="deep-claim">
                        {v.title.clone()}
                        // What settling a contradiction added. Beside the
                        // title rather than inside the claim: the claim is
                        // what the quotes below were checked against.
                        <Addenda addenda=v.addenda.clone() />
                    </h2>

                    // The words this rests on, first. Each is the whole
                    // citation: what was said, when, and in which
                    // conversation, and clicking it goes there.
                    {v
                        .evidence
                        .iter()
                        .map(|e| {
                            let session = e.session_id;
                            let go = move || on_open_conversation.run((session, Some(id)));
                            view! {
                                <div class="quote-source">
                                    // Only the quote goes anywhere. The whole
                                    // card used to be one button, so reading
                                    // the date lit up as though the words
                                    // were about to be left behind.
                                    <blockquote
                                        role="link"
                                        tabindex="0"
                                        data-tip=move || match note_logs.get() {
                                            Some(logs) if logs.contains(&session) => "Go to this in the note",
                                            Some(_) => "Go to this in the conversation",
                                            None => "Go to these words",
                                        }
                                        on:click=move |_| go()
                                        on:keydown=move |ev: ev::KeyboardEvent| {
                                            if ev.key() == "Enter" || ev.key() == " " {
                                                ev.prevent_default();
                                                go();
                                            }
                                        }
                                    >
                                        // The words either side, smaller and
                                        // dimmer. A quote on its own is the
                                        // one sentence the model chose, which
                                        // is exactly the sentence you cannot
                                        // check it against.
                                        {(!e.before.is_empty())
                                            .then(|| view! { <span class="quote-context">{e.before.clone()}</span> })}
                                        <span class="quote-said">"“" {e.quote.clone()} "”"</span>
                                        {(!e.after.is_empty())
                                            .then(|| view! { <span class="quote-context">{e.after.clone()}</span> })}
                                    </blockquote>
                                    // The footing of the citation: when on
                                    // the left, where on the right.
                                    <div class="quote-foot">
                                        <span class="quote-date">{plain_date(&e.started_at)}</span>
                                        {e
                                            .normalized
                                            .then(|| {
                                                view! {
                                                    <span
                                                        class="tag"
                                                        data-tip="The words were found with small differences — punctuation or a substituted word."
                                                    >
                                                        "loose match"
                                                    </span>
                                                }
                                            })}
                                        {(!e.session_title.is_empty())
                                            .then(|| view! { <span class="quote-where">{e.session_title.clone()}</span> })}
                                    </div>
                                </div>
                            }
                        })
                        .collect::<Vec<_>>()}

                    {v
                        .evidence
                        .iter()
                        .map(|e| {
                            view! {
                                <div class="evidence">
                                    {(!e.reasoning.is_empty())
                                        .then(|| view! { <p class="why-inline">{e.reasoning.clone()}</p> })}
                                </div>
                            }
                        })
                        .collect::<Vec<_>>()}

                    // Here, and actionable, because a tension you cannot act
                    // on is just a complaint. Settled ones stay listed below
                    // the open ones: a decision you cannot see is a decision
                    // you cannot take back.
                    <Contradictions
                        clashes=clashes
                        on_changed=Callback::new(move |()| load())
                        on_error=Callback::new(move |e| error.set(Some(e)))
                    />

                    // Where this idea was later softened. Kept beside the
                    // contradictions, but with no action — both sides were
                    // kept, so there is nothing to settle.
                    {walkbacks(softened)}
                }
                .into_any()
            }}
        </div>
            }
            .into_any()
        }}
    }
}

/// What `n` sources of an idea are called, `notes` of them being a note's log:
/// notes where they all are, conversations (ideas read before notes were
/// mapped) where none is, and both words where they are mixed.
fn sources_word(n: usize, notes: usize) -> &'static str {
    match (notes, n - notes) {
        (_, 0) if n == 1 => "note",
        (_, 0) => "notes",
        (0, 1) => "conversation",
        (0, _) => "conversations",
        _ => "notes and conversations",
    }
}

/// Which list a main idea's picker offers.
#[derive(Clone, Copy, PartialEq)]
enum Pick {
    /// Main ideas this one could sit under.
    Parent,
    /// Ideas that could become sparks of this one.
    Spark,
}

/// One row of a main idea's sparks or parents: the idea, as a link to its own
/// file, and a button that takes it out of the relation.
fn relation_rows(
    list: Vec<IdeaRef>,
    open: Callback<i64>,
    detach_one: impl Fn(i64) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    view! {
        <ul class="hy-rel">
            {list
                .into_iter()
                .map(|r| {
                    let id = r.id;
                    view! {
                        <li>
                            <button type="button" class="hy-link" on:click=move |_| open.run(id)>
                                {r.title}
                            </button>
                            <button type="button" class="btn" on:click=move |_| detach_one(id)>
                                {move || t("main_idea_file_detach")}
                            </button>
                        </li>
                    }
                })
                .collect_view()}
        </ul>
    }
}

/// A main idea's file. It has no quote and no evidence, only a claim, a rating,
/// the ideas that sparked it and the larger ones it is part of; each of those is
/// a link to that idea's own file, and each can be taken apart or added to here.
#[component]
fn MainIdeaFile(
    idea_id: i64,
    /// Every idea, so its relatives can be named.
    all: RwSignal<Vec<Idea>>,
    /// Read `all` again after a change made in a window.
    reload: Callback<()>,
    on_open_idea: Callback<i64>,
    on_close: Callback<()>,
) -> impl IntoView {
    let me = Memo::new(move |_| all.with(|l| l.iter().find(|i| i.id == idea_id).cloned()));
    let relatives = Memo::new(move |_| {
        all.with(|l| {
            let forest = Forest::of(l);
            (refs_for(forest.kids(idea_id), l), refs_for(forest.parents(idea_id), l))
        })
    });
    let picking = RwSignal::new(None::<Pick>);
    let editing = RwSignal::new(false);
    let rating = RwSignal::new(false);

    let rate = move |_| {
        if rating.get_untracked() {
            return;
        }
        rating.set(true);
        leptos::task::spawn_local(async move {
            match rate_idea(idea_id).await {
                Ok(()) => {
                    reload.try_run(());
                }
                Err(e) => warn(e),
            }
            let _ = rating.try_set(false);
        });
    };

    view! {
        <div class="pane-inner hy-file">
            <header class="head">
                <button class="btn" on:click=move |_| on_close.run(())>{move || t("back")}</button>
                <button class="btn" on:click=move |_| editing.set(true)>
                    {move || t("ideas_tree_edit_claim")}
                </button>
            </header>

            {move || {
                me.get()
                    .map(|idea| {
                        let you = idea.made_by == "person";
                        let name = crate::shared::hierarchy::idea_title(&idea);
                        let claim_apart = idea.title.trim() != idea.claim.trim()
                            && !idea.title.trim().is_empty();
                        let quality = idea.quality;
                        let why = idea.quality_why.clone();
                        view! {
                            <h2 class="deep-claim">
                                <span class="hy-ring" aria-hidden="true"></span>
                                {name}
                            </h2>
                            <p class=if you { "hy-by you" } else { "hy-by" }>
                                {move || {
                                    if you { t("main_idea_file_made_you") } else { t("main_idea_file_made_model") }
                                }}
                            </p>
                            {claim_apart
                                .then(|| view! {
                                    <section class="hy-sec">
                                        <h3 class="hy-label">{move || t("main_idea_file_claim")}</h3>
                                        <p class="hy-claim">{idea.claim.clone()}</p>
                                    </section>
                                })}
                            <section class="hy-sec">
                                <h3 class="hy-label">{move || t("main_idea_file_rating")}</h3>
                                {match quality {
                                    Some(q) => {
                                        let tip = quality_tip(q, &why, &t("notes_rate_strong"));
                                        view! {
                                            <p class="hy-rating">
                                                {is_strong(Some(q))
                                                    .then(|| view! {
                                                        <span class="hy-star" data-tip=tip.clone()>"★"</span>
                                                    })}
                                                <strong>{quality_score(q)}</strong>
                                                {(!why.trim().is_empty())
                                                    .then(|| view! { <span class="hy-why">{why.clone()}</span> })}
                                            </p>
                                        }
                                            .into_any()
                                    }
                                    None => view! {
                                        <p class="muted">{move || t("main_idea_file_unrated")}</p>
                                    }
                                        .into_any(),
                                }}
                                <button
                                    type="button"
                                    class="btn"
                                    disabled=move || rating.get()
                                    on:click=rate
                                >
                                    {move || t("main_idea_file_rate")}
                                </button>
                            </section>
                        }
                    })
            }}

            <section class="hy-sec">
                <h3 class="hy-label">{move || t("main_idea_file_sparks")}</h3>
                {move || {
                    let (sparks, _) = relatives.get();
                    if sparks.is_empty() {
                        view! { <p class="muted">{t("main_idea_file_sparks_none")}</p> }.into_any()
                    } else {
                        relation_rows(sparks, on_open_idea, move |child| detach(idea_id, child)).into_any()
                    }
                }}
                <button type="button" class="btn" on:click=move |_| picking.set(Some(Pick::Spark))>
                    {move || t("main_idea_file_add_spark")}
                </button>
            </section>

            <section class="hy-sec">
                <h3 class="hy-label">{move || t("main_idea_file_parents")}</h3>
                {move || {
                    let (_, parents) = relatives.get();
                    if parents.is_empty() {
                        view! { <p class="muted">{t("main_idea_file_parents_none")}</p> }.into_any()
                    } else {
                        relation_rows(parents, on_open_idea, move |parent| detach(parent, idea_id)).into_any()
                    }
                }}
                <button type="button" class="btn" on:click=move |_| picking.set(Some(Pick::Parent))>
                    {move || t("main_idea_file_add_under")}
                </button>
            </section>
        </div>

        {move || {
            picking
                .get()
                .map(|which| {
                    let close = Callback::new(move |()| picking.set(None));
                    match which {
                        Pick::Parent => {
                            let choices = all.with_untracked(|l| parent_choices(l, idea_id));
                            view! {
                                <IdeaPicker
                                    title="main_idea_pick_parent"
                                    choices=choices
                                    depth=1
                                    on_pick=Callback::new(move |parent: i64| {
                                        picking.set(None);
                                        attach(parent, idea_id);
                                    })
                                    on_close=close
                                />
                            }
                                .into_any()
                        }
                        Pick::Spark => {
                            let choices = all.with_untracked(|l| spark_choices(l, idea_id));
                            view! {
                                <IdeaPicker
                                    title="main_idea_pick_spark"
                                    choices=choices
                                    depth=1
                                    on_pick=Callback::new(move |child: i64| {
                                        picking.set(None);
                                        attach(idea_id, child);
                                    })
                                    on_close=close
                                />
                            }
                                .into_any()
                        }
                    }
                })
        }}

        {move || {
            editing
                .get()
                .then(|| me.get_untracked())
                .flatten()
                .map(|idea| {
                    view! {
                        <EditClaimSheet
                            idea_id=idea_id
                            title=idea.title.clone()
                            claim=idea.claim.clone()
                            depth=1
                            on_close=Callback::new(move |()| {
                                editing.set(false);
                                reload.run(());
                            })
                        />
                    }
                })
        }}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clipped_reply_ends_on_something_whole() {
        let para = format!("{}\n\n{}", "a".repeat(100), "b".repeat(500));
        assert_eq!(clip_reply(&para, 420), ("a".repeat(100), true));
        let sentences = format!("{}. {}", "a".repeat(100), "b".repeat(500));
        assert_eq!(clip_reply(&sentences, 420).0, format!("{}.", "a".repeat(100)));
        assert_eq!(clip_reply("short", 420), ("short".to_string(), false));
    }

    #[test]
    fn an_idea_says_note_where_its_sources_are_notes() {
        assert_eq!(sources_word(1, 1), "note");
        assert_eq!(sources_word(3, 3), "notes");
        assert_eq!(sources_word(1, 0), "conversation");
        assert_eq!(sources_word(2, 0), "conversations");
        assert_eq!(sources_word(3, 1), "notes and conversations");
    }
}
