//! Renders a model reply, and the hover card on a sentence that drew on
//! something recorded earlier. Was `Markdown.tsx` and `RecallHighlight.tsx`.
//!
//! Models write markdown whether or not you ask them to — headings, bold,
//! lists, tables. Showing the raw asterisks made replies noticeably harder
//! to read.
//!
//! Only the assistant's text goes through this. The user's own turns are
//! rendered verbatim: their exact characters are what quotes are matched
//! against, and markdown would render some of them away.

use std::time::Duration;

use leptos::ev;
use leptos::portal::Portal;
use leptos::prelude::*;
use pulldown_cmark::{html, CowStr, Event, Options, Parser, Tag, TagEnd};
use wasm_bindgen::JsCast;

use crate::format::long_date;
use crate::local::Bus;
use crate::shared::recall::{
    idea_titles, mark_echoed_ideas, mark_named_ideas, mark_recall, with_kept_markers, RECALL_SCHEME,
};
use crate::shared::views::idea_view;

thread_local! {
    /// Asks the app to open a conversation, at the words an idea came from:
    /// (session id, the idea to flash).
    pub static OPEN_CONVERSATION: Bus<(i64, Option<i64>)> = const { Bus::new() };
}

/// Whether a link may be followed: the web, mail and chat schemes, or an
/// address with no scheme at all. Anything else — `javascript:` above all —
/// is dropped.
fn safe_url(url: &str) -> bool {
    let end = url.find(['/', '?', '#']).unwrap_or(url.len());
    match url[..end].find(':') {
        None => true,
        Some(colon) => matches!(
            url[..colon].to_lowercase().as_str(),
            "http" | "https" | "irc" | "ircs" | "mailto" | "xmpp"
        ),
    }
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Markdown as HTML. Anything the model wrote as raw HTML is shown as the
/// text it is, never run; a `recall:` link becomes the highlight span the
/// hover card listens for.
pub fn render_markdown(text: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    // Which open links are highlights, innermost last.
    let mut recall: Vec<bool> = Vec::new();
    let events = Parser::new_ext(text, options).map(|event| match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
            let idea = dest_url
                .strip_prefix(RECALL_SCHEME)
                .and_then(|n| n.parse::<i64>().ok());
            recall.push(idea.is_some());
            match idea {
                Some(idea) => Event::Html(CowStr::from(format!(
                    "<span class=\"recall-hit\" data-recall=\"{idea}\">"
                ))),
                None => {
                    let dest_url = if safe_url(&dest_url) { dest_url } else { CowStr::from("") };
                    Event::Start(Tag::Link { link_type, dest_url, title, id })
                }
            }
        }
        Event::End(TagEnd::Link) if recall.pop() == Some(true) => {
            Event::Html(CowStr::from("</span>"))
        }
        Event::Start(Tag::Image { link_type, dest_url, title, id }) if !safe_url(&dest_url) => {
            Event::Start(Tag::Image { link_type, dest_url: CowStr::from(""), title, id })
        }
        other => other,
    });
    let mut out = String::with_capacity(text.len() * 3 / 2);
    html::push_html(&mut out, events);
    out
}

/// How much of the text either side of the quote the card keeps. The
/// backend sends up to 220 bytes a side, which pushed a long quote below the
/// frame's crop.
const CONTEXT_CHARS: usize = 90;

/// The end of `text` nearest the quote, cut back to a whole word. Shared
/// with the settling view, which shows the same cropped-screenshot frame.
pub fn near_end(text: &str, before: bool) -> String {
    let t = text.trim();
    let n = t.chars().count();
    if n <= CONTEXT_CHARS {
        return t.to_string();
    }
    if before {
        let cut: String = t.chars().skip(n - CONTEXT_CHARS).collect();
        let whole = match cut.find(char::is_whitespace) {
            Some(at) => &cut[at + cut[at..].chars().next().map_or(1, char::len_utf8)..],
            None => &cut[..],
        };
        return format!("…{}", whole.strip_prefix('…').unwrap_or(whole));
    }
    let cut: String = t.chars().take(CONTEXT_CHARS).collect();
    let whole = match cut.rfind(' ') {
        Some(at) if at > 0 => &cut[..at],
        _ => &cut[..],
    };
    format!("{}…", whole.strip_suffix('…').unwrap_or(whole))
}

/// What the card shows: the quote the idea was taken from, and its
/// surroundings.
#[derive(Clone, PartialEq)]
struct Source {
    title: String,
    session_id: i64,
    session_title: String,
    when: String,
    before: String,
    quote: String,
    after: String,
}

#[derive(Clone, PartialEq)]
enum Found {
    Loading,
    Missing,
    Here(Source),
}

/// Where the card goes, in window coordinates.
#[derive(Clone, Copy, PartialEq)]
struct Place {
    left: f64,
    top: Option<f64>,
    bottom: Option<f64>,
}

const CARD_WIDTH: f64 = 416.0;

fn hit_of(e: &ev::MouseEvent) -> Option<web_sys::Element> {
    e.target()?.dyn_into::<web_sys::Element>().ok()?.closest(".recall-hit").ok().flatten()
}

/// Render a model reply.
///
/// `plain` renders the text exactly as it was written, skipping the recall
/// post-processing. That machinery is for chat replies — the model is told
/// to mark a sentence that draws on an earlier idea, and the marker becomes
/// an inline highlight. Everywhere else the model was never told to write
/// markers, and guessing them from a title or an "earlier" phrase mangles
/// the reply. The answer card in Ask mode answers questions, so it wants its own words left
/// alone.
///
/// A highlighted sentence gets a hover card built to look like a cropped
/// screenshot of the conversation it came from: the words that produced the
/// idea are in focus, the words either side are dimmed and cut off at the
/// edge of the frame. It shows the idea's own evidence — the quote as it was
/// verified against the transcript. Drawn in a portal with fixed
/// coordinates, so the chat's scroll region can never cut it off.
#[component]
pub fn Markdown(#[prop(into)] text: Signal<String>, #[prop(optional)] plain: bool) -> impl IntoView {
    // Kept in a memo: a reply's text does not change while the surrounding
    // panel does, and re-parsing a long document on every change around it
    // was the lag felt when selecting part of one.
    let rendered = Memo::new(move |_| {
        text.with(|t| {
            if plain {
                return render_markdown(t);
            }
            let titles = idea_titles(t);
            let named = mark_named_ideas(&with_kept_markers(t), &titles);
            render_markdown(&mark_recall(&mark_echoed_ideas(&named, &titles)))
        })
    });

    let place = RwSignal::new(None::<Place>);
    let found = RwSignal::new(Found::Loading);
    let shown_idea = RwSignal::new(None::<i64>);
    let close_timer = StoredValue::new(None::<TimeoutHandle>);
    let hold_open = move || {
        // Also the cleanup, and a timer's callback, so it must survive disposal.
        if let Some(Some(t)) = close_timer.try_get_value() {
            t.clear();
            let _ = close_timer.try_set_value(None);
        }
    };
    on_cleanup(hold_open);

    // Fetched on first hover — most highlights are never hovered.
    let load = move |idea: i64| {
        if shown_idea.get_untracked() == Some(idea) {
            return;
        }
        shown_idea.set(Some(idea));
        found.set(Found::Loading);
        leptos::task::spawn_local(async move {
            let source = idea_view(idea).await.ok().and_then(|view| {
                let ev = view.evidence.into_iter().next()?;
                Some(Source {
                    title: if view.title.is_empty() { view.claim } else { view.title },
                    session_id: ev.session_id,
                    session_title: ev.session_title,
                    when: ev.started_at,
                    before: near_end(&ev.before, true),
                    quote: ev.quote,
                    after: near_end(&ev.after, false),
                })
            });
            // Another highlight may have been hovered since.
            if shown_idea.try_get_untracked() == Some(Some(idea)) {
                let _ = found.try_set(source.map_or(Found::Missing, Found::Here));
            }
        });
    };

    let open = move |hit: web_sys::Element| {
        let Some(idea) = hit.get_attribute("data-recall").and_then(|n| n.parse::<i64>().ok())
        else {
            return;
        };
        hold_open();
        let r = hit.get_bounding_client_rect();
        let w = window();
        let win_w = w.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
        let win_h = w.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
        let width = CARD_WIDTH.min(win_w * 0.8);
        // Inside Bubik's bubble the card goes to the RIGHT of the chat,
        // level with the words hovered. His bubble is narrow and pinned to
        // the window's left corner: a card opening above or below a
        // highlight landed on top of the conversation being read. The
        // bubble's own edge is the anchor, so the card never covers the
        // reply it belongs to.
        if let Some(bubble) = hit.closest(".helper-bubble").ok().flatten() {
            let left = (bubble.get_bounding_client_rect().right() + 8.0)
                .min(win_w - width - 8.0)
                .max(8.0);
            place.set(Some(if r.top() + r.height() / 2.0 < win_h / 2.0 {
                Place { left, top: Some(r.top()), bottom: None }
            } else {
                Place { left, top: None, bottom: Some(win_h - r.bottom()) }
            }));
        } else {
            let left = r.left().min(win_w - width - 8.0).max(8.0);
            // Near the top of the window a card opening upwards has nowhere
            // to go.
            place.set(Some(if r.top() < 220.0 {
                Place { left, top: Some(r.bottom() + 6.0), bottom: None }
            } else {
                Place { left, top: None, bottom: Some(win_h - r.top() + 6.0) }
            }));
        }
        load(idea);
    };

    // A beat before closing, so the pointer can cross the gap onto the card.
    let close = move || {
        hold_open();
        let _ = close_timer.try_set_value(
            set_timeout_with_handle(
                move || {
                    let _ = place.try_set(None);
                },
                Duration::from_millis(140),
            )
            .ok(),
        );
    };

    view! {
        <div
            class="md"
            inner_html=move || rendered.get()
            on:mouseover=move |e: ev::MouseEvent| {
                if let Some(hit) = hit_of(&e) {
                    open(hit);
                }
            }
            on:mouseout=move |e: ev::MouseEvent| {
                let Some(hit) = hit_of(&e) else { return };
                // Moving between the words of one highlight is not leaving it.
                let to = e.related_target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
                if !hit.contains(to.as_ref()) {
                    close();
                }
            }
        ></div>
        <Show when=move || place.get().is_some()>
            <Portal>
                <div
                    class="recall-card"
                    style:left=move || place.get().map(|p| format!("{}px", p.left))
                    style:top=move || place.get().and_then(|p| p.top).map(|t| format!("{t}px"))
                    style:bottom=move || place.get().and_then(|p| p.bottom).map(|b| format!("{b}px"))
                    on:mouseenter=move |_| hold_open()
                    on:mouseleave=move |_| close()
                >
                    <div class="recall-card-head">
                        {move || match found.get() {
                            Found::Here(s) => format!("You said this {}", long_date(&s.when)),
                            _ => "Finding where this was said…".to_string(),
                        }}
                    </div>
                    {move || match found.get() {
                        Found::Here(s) => {
                            let session = s.session_id;
                            let name = if s.session_title.is_empty() {
                                "Untitled conversation".to_string()
                            } else {
                                s.session_title
                            };
                            Some(view! {
                                <button
                                    class="recall-card-session"
                                    data-tip="Open this conversation"
                                    on:click=move |_| {
                                        place.set(None);
                                        let flash = shown_idea.get_untracked();
                                        OPEN_CONVERSATION.with(|b| b.emit((session, flash)));
                                    }
                                >
                                    {name}
                                    " ↗"
                                </button>
                                <div class="recall-card-title">{s.title}</div>
                            })
                        }
                        _ => None,
                    }}
                    <div class="recall-card-frame">
                        {move || match found.get() {
                            Found::Loading => view! { <div class="recall-card-loading"></div> }.into_any(),
                            Found::Missing => {
                                view! {
                                    <div class="recall-card-miss">
                                        "Can't find it — it may have been edited since."
                                    </div>
                                }
                                    .into_any()
                            }
                            Found::Here(s) => {
                                view! {
                                    {(!s.before.is_empty())
                                        .then(|| view! { <span class="recall-blur">{s.before} " "</span> })}
                                    <span class="recall-focus">{s.quote}</span>
                                    {(!s.after.is_empty())
                                        .then(|| view! { <span class="recall-blur">" " {s.after}</span> })}
                                }
                                    .into_any()
                            }
                        }}
                    </div>
                </div>
            </Portal>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recall_link_becomes_a_highlight_and_a_real_link_stays() {
        let out = render_markdown("[It ties back.](recall:7) See [docs](https://x.y).");
        assert!(out.contains("<span class=\"recall-hit\" data-recall=\"7\">It ties back.</span>"));
        assert!(out.contains("<a href=\"https://x.y\">docs</a>"));
    }

    #[test]
    fn raw_html_and_script_links_are_defused() {
        let out = render_markdown("<img src=x onerror=alert(1)> [x](javascript:alert(1))");
        assert!(!out.contains("<img"));
        assert!(out.contains("&lt;img"));
        assert!(!out.contains("javascript:"));
    }

    #[test]
    fn context_is_cut_to_whole_words_nearest_the_quote() {
        let long = "word ".repeat(40);
        let before = near_end(&long, true);
        assert!(before.starts_with('…') && before.ends_with("word"));
        assert!(before.chars().count() <= CONTEXT_CHARS + 1);
        let after = near_end(&long, false);
        assert!(after.starts_with("word") && after.ends_with('…'));
        assert_eq!(near_end(" short ", true), "short");
    }
}
