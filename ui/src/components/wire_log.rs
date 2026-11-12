//! What is coming back from the model, as it arrives. Was `WireLog.tsx`.
//!
//! The queue can only say a read is still running. This says what the
//! running looks like: pings with no tokens is a router waiting on its
//! provider, reasoning with no answer is a model thinking, a trickle of
//! answer is a slow model. Polled rather than pushed — it only matters while
//! someone is looking.
//!
//! The numbers sit on the left and the words themselves on the right, so a
//! slow stretch can be read as well as measured.

use std::collections::HashMap;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::format::{clock, copy_text, grouped};
use crate::shared::hooks::{interval_scoped, timeout_scoped};
use crate::shared::ideas::{wire_log, WireLog as Log, WireRequest, WireSecond};

/// How many seconds the chart shows.
const WINDOW: usize = 120;

fn secs(ms: f64) -> String {
    format!("{:.1}s", ms / 1000.0)
}

/// The log as plain lines, oldest first, the way it reads in a paste.
fn log_text(log: &Log) -> String {
    log.events.iter().map(|e| format!("{} {}", clock(e.at_ms), e.text)).collect::<Vec<_>>().join("\n")
}

/// A failure's own words, out of the JSON a router wraps them in.
///
/// "failed (provider unavailable: 404 Not Found: {"error":{"message":"No
/// endpoints found…"}})" squeezed into a table cell was unreadable; the
/// message is the part worth reading, and the rest is kept behind a
/// disclosure.
fn failure(outcome: &str) -> Option<String> {
    if !outcome.starts_with("failed") {
        return None;
    }
    if let Some(at) = outcome.find("\"message\"") {
        let rest = outcome[at + 9..].trim_start();
        if let Some(body) = rest.strip_prefix(':').map(str::trim_start).and_then(|r| r.strip_prefix('"')) {
            let mut end = None;
            let mut escaped = false;
            for (i, c) in body.char_indices() {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    end = Some(i);
                    break;
                }
            }
            if let Some(end) = end {
                return Some(body[..end].replace("\\\"", "\""));
            }
        }
    }
    let inner = outcome.strip_prefix("failed (").and_then(|o| o.strip_suffix(')'));
    Some(inner.unwrap_or(outcome).to_string())
}

/// Whether a scrolling box is at its end, near enough to keep following it.
fn at_end(el: &web_sys::Element) -> bool {
    el.scroll_height() - el.scroll_top() - el.client_height() < 24
}

#[component]
fn Stat(label: &'static str, #[prop(into)] value: Signal<String>) -> impl IntoView {
    view! {
        <div class="wire-stat">
            <span class="wire-stat-value">{value}</span>
            <span class="wire-stat-label">{label}</span>
        </div>
    }
}

/// The request in flight, or the last one, in numbers.
fn request_view(r: &WireRequest, now: f64) -> impl IntoView {
    let end = r.ended_ms.unwrap_or(now);
    let writing = r.first_token_ms.map_or(0.0, |t| (end - t) / 1000.0);
    let failed = r.outcome.as_deref().and_then(failure);
    let state = if failed.is_some() {
        "failed".to_string()
    } else {
        r.outcome.clone().unwrap_or_else(|| {
            if r.streamed { "running" } else { "running — not streamed, silent until done" }.to_string()
        })
    };
    let rows: Vec<(&str, String)> = vec![
        ("model", r.model.clone()),
        ("state", state),
        ("prompt", format!("{} chars", grouped(r.prompt_chars))),
        ("elapsed", secs(end - r.started_ms)),
        ("first byte", r.first_byte_ms.map_or("—".into(), |t| format!("after {}", secs(t - r.started_ms)))),
        (
            "first token",
            r.first_token_ms.map_or("none yet".into(), |t| format!("after {}", secs(t - r.started_ms))),
        ),
        (
            "silent for",
            if r.outcome.is_some() { "—".into() } else { secs(now - r.last_token_ms.unwrap_or(r.started_ms)) },
        ),
        ("answer", format!("{} chars", grouped(r.content))),
        ("reasoning", format!("{} chars", grouped(r.reasoning))),
        (
            "average",
            if writing > 0.0 {
                format!("{} ch/s since first token", ((r.content + r.reasoning) / writing).round())
            } else {
                "—".into()
            },
        ),
        ("keep-alives", r.pings.to_string()),
        ("bytes", grouped(r.bytes)),
    ];
    let outcome = r.outcome.clone();
    view! {
        <h3 class="section">{if r.outcome.is_some() { "Last request" } else { "Request in flight" }}</h3>
        {failed
            .zip(outcome)
            .map(|(said, whole)| {
                view! {
                    <div class="wire-failure">
                        <p>{said}</p>
                        <details>
                            <summary>"Full error"</summary>
                            <pre>{whole}</pre>
                        </details>
                    </div>
                }
            })}
        <dl class="wire-request">
            {rows
                .into_iter()
                .map(|(k, v)| {
                    view! {
                        <div>
                            <dt>{k}</dt>
                            <dd>{v}</dd>
                        </div>
                    }
                })
                .collect::<Vec<_>>()}
        </dl>
    }
}

#[component]
pub fn WireLog() -> impl IntoView {
    let log = RwSignal::new(None::<Log>);
    let error = RwSignal::new(None::<String>);
    // What a right-click just copied, said briefly beside the heading.
    let copied = RwSignal::new(None::<&'static str>);
    // The log reads oldest first and opens at its end: the last action is
    // what is wanted.
    let events = NodeRef::<html::Ul>::new();
    let events_pinned = StoredValue::new(true);
    let opened = StoredValue::new(false);
    let output = NodeRef::<html::Div>::new();
    let output_pinned = StoredValue::new(true);

    let tick = move || {
        leptos::task::spawn_local(async move {
            // The panel may have closed while this was on its way.
            match wire_log().await {
                Ok(l) => { let _ = log.try_set(Some(l)); },
                Err(e) => { let _ = error.try_set(Some(e)); },
            }
        });
    };
    tick();
    interval_scoped(500, tick);

    let copy = move |text: String, what: &'static str| {
        copy_text(&text);
        copied.set(Some(what));
        timeout_scoped(1400, move || {
            let _ = copied.try_set(None);
        });
    };

    // Follow the end while at the end; stay put once scrolled up to read.
    let count = Memo::new(move |_| log.with(|l| l.as_ref().map_or(0, |l| l.events.len())));
    Effect::new(move |_| {
        count.track();
        crate::local::frame(move || {
            let Some(el) = events.try_get_untracked().flatten() else { return };
            if events_pinned.try_get_value() == Some(true) {
                el.set_scroll_top(el.scroll_height());
            }
            if opened.try_get_value() == Some(false) {
                let _ = opened.try_set_value(true);
                if let Some(sheet) = el.closest(".wire-sheet").ok().flatten() {
                    sheet.set_scroll_top(sheet.scroll_height());
                }
            }
        });
    });
    let written = Memo::new(move |_| {
        log.with(|l| {
            l.as_ref()
                .and_then(|l| l.request.as_ref())
                .map_or((0, 0.0), |r| (r.thinking.len() + r.output.len(), r.started_ms))
        })
    });
    Effect::new(move |_| {
        written.track();
        crate::local::frame(move || {
            if let Some(el) = output.try_get_untracked().flatten() {
                if output_pinned.try_get_value() == Some(true) {
                    el.set_scroll_top(el.scroll_height());
                }
            }
        });
    });

    let bars = Memo::new(move |_| {
        log.with(|l| {
            let Some(l) = l else { return Vec::new() };
            let now_sec = (l.now_ms / 1000.0).floor();
            let by_sec: HashMap<i64, &WireSecond> = l.seconds.iter().map(|s| (s.at as i64, s)).collect();
            (0..WINDOW)
                .map(|i| {
                    let at = now_sec - WINDOW as f64 + 1.0 + i as f64;
                    by_sec.get(&(at as i64)).map(|s| (*s).clone()).unwrap_or(WireSecond {
                        at,
                        bytes: 0.0,
                        content: 0.0,
                        reasoning: 0.0,
                        pings: 0.0,
                    })
                })
                .collect::<Vec<_>>()
        })
    });
    let peak = Memo::new(move |_| {
        bars.with(|b| b.iter().map(|b| b.content + b.reasoning).fold(1.0_f64, f64::max))
    });
    let rate = move |pick: fn(&WireSecond) -> f64| {
        Signal::derive(move || {
            bars.with(|b| {
                let recent = &b[b.len().saturating_sub(5)..];
                if recent.is_empty() { 0.0 } else { recent.iter().map(pick).sum::<f64>() / recent.len() as f64 }
            })
        })
    };
    let (answer, reasoning, bytes) = (rate(|b| b.content), rate(|b| b.reasoning), rate(|b| b.bytes));
    let request = move || log.with(|l| l.as_ref().and_then(|l| l.request.clone()));

    view! {
        {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
        <Show when=move || error.with(Option::is_none) && log.with(Option::is_some)>
            <div class="wire">
                <div class="wire-main">
                    <div class="wire-now">
                        <Stat label="answer" value=Signal::derive(move || format!("{} ch/s", answer.get().round())) />
                        <Stat
                            label="reasoning"
                            value=Signal::derive(move || format!("{} ch/s", reasoning.get().round()))
                        />
                        <Stat label="on the wire" value=Signal::derive(move || format!("{} B/s", bytes.get().round())) />
                    </div>

                    <div class="wire-chart" aria-label="Characters received per second, last two minutes">
                        {move || {
                            let peak = peak.get();
                            bars.get()
                                .into_iter()
                                .map(|b| {
                                    let tip = format!(
                                        "{} — {} answer, {} reasoning, {} B, {} pings",
                                        clock(b.at * 1000.0), b.content, b.reasoning, b.bytes, b.pings,
                                    );
                                    view! {
                                        <div class="wire-col" title=tip>
                                            <div
                                                class="wire-bar reasoning"
                                                style:height=format!("{}%", b.reasoning / peak * 100.0)
                                            ></div>
                                            <div
                                                class="wire-bar content"
                                                style:height=format!("{}%", b.content / peak * 100.0)
                                            ></div>
                                            {(b.pings > 0.0 && b.content + b.reasoning == 0.0)
                                                .then(|| view! { <div class="wire-ping"></div> })}
                                        </div>
                                    }
                                })
                                .collect::<Vec<_>>()
                        }}
                    </div>
                    <p class="wire-legend">
                        <span class="key content"></span>
                        " answer "
                        <span class="key reasoning"></span>
                        " reasoning "
                        <span class="key ping"></span>
                        {move || format!(" keep-alive only · last {WINDOW}s, peak {} ch/s", peak.get())}
                    </p>

                    {move || {
                        request()
                            .filter(|r| r.reasoning_forced)
                            .map(|r| {
                                view! {
                                    <p class="wire-forced">
                                        "Reasoning is on for this request — " {r.model}
                                        " will not answer with it off, so it is asked to think as little as it allows. The wait before the answer is that thinking."
                                    </p>
                                }
                            })
                    }}

                    {move || match request() {
                        Some(r) => {
                            let now = log.with(|l| l.as_ref().map_or(0.0, |l| l.now_ms));
                            request_view(&r, now).into_any()
                        }
                        None => {
                            view! { <p class="blurb">"No model request yet since the app started."</p> }.into_any()
                        }
                    }}

                    <h3 class="section">
                        "Log"
                        <span class="wire-copied">
                            {move || match copied.get() {
                                Some(what) => format!("Copied {what}"),
                                None => {
                                    "right-click a line to copy it, or the space around to copy all".to_string()
                                }
                            }}
                        </span>
                    </h3>
                    // Right-click copies: a line on its own, or the whole log
                    // from anywhere else in it — it is mostly wanted pasted
                    // into a bug report.
                    <ul
                        node_ref=events
                        class="wire-events"
                        on:scroll=move |_| {
                            if let Some(el) = events.get_untracked() {
                                events_pinned.set_value(at_end(&el));
                            }
                        }
                        on:contextmenu=move |e: ev::MouseEvent| {
                            e.prevent_default();
                            let line = e
                                .target()
                                .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                                .and_then(|t| t.closest("li").ok().flatten());
                            match line {
                                Some(line) => copy(line.text_content().unwrap_or_default(), "the line"),
                                None => {
                                    copy(log.with_untracked(|l| l.as_ref().map(log_text).unwrap_or_default()), "the whole log")
                                }
                            }
                        }
                    >
                        {move || {
                            log.with(|l| {
                                l.iter()
                                    .flat_map(|l| &l.events)
                                    .map(|e| {
                                        view! {
                                            <li>
                                                <span class="wire-time">{clock(e.at_ms)}</span>
                                                " "
                                                {e.text.clone()}
                                            </li>
                                        }
                                    })
                                    .collect::<Vec<_>>()
                            })
                        }}
                    </ul>
                </div>

                // What the model has actually written: its reasoning, dimmed,
                // then the answer.
                <aside class="wire-output">
                    <h3 class="section">"Output"</h3>
                    <div
                        node_ref=output
                        class="wire-output-body"
                        on:contextmenu=move |e: ev::MouseEvent| {
                            let Some(r) = request() else { return };
                            e.prevent_default();
                            let mut parts = Vec::new();
                            if !r.thinking.is_empty() {
                                parts.push(format!("reasoning:\n{}", r.thinking));
                            }
                            if !r.output.is_empty() {
                                parts.push(format!("answer:\n{}", r.output));
                            }
                            copy(parts.join("\n\n"), "the output");
                        }
                        on:scroll=move |_| {
                            if let Some(el) = output.get_untracked() {
                                output_pinned.set_value(at_end(&el));
                            }
                        }
                    >
                        {move || match request() {
                            Some(r) if !r.thinking.is_empty() || !r.output.is_empty() => {
                                view! {
                                    {(!r.thinking.is_empty())
                                        .then(|| {
                                            view! {
                                                <pre class="wire-thinking">
                                                    <span class="wire-output-label">"reasoning"</span>
                                                    {r.thinking.clone()}
                                                </pre>
                                            }
                                        })}
                                    {(!r.output.is_empty())
                                        .then(|| {
                                            view! {
                                                <pre class="wire-answer">
                                                    <span class="wire-output-label">"answer"</span>
                                                    {r.output.clone()}
                                                </pre>
                                            }
                                        })}
                                }
                                    .into_any()
                            }
                            r => {
                                let waiting = r.is_some_and(|r| r.outcome.is_none());
                                view! {
                                    <p class="dim">
                                        {if waiting { "Nothing written yet." } else { "Nothing to show." }}
                                    </p>
                                }
                                    .into_any()
                            }
                        }}
                    </div>
                </aside>
            </div>
        </Show>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_read_out_of_its_wrapping() {
        let wrapped = r#"failed (provider unavailable: 404: {"error":{"message":"No \"endpoints\" found","code":404}})"#;
        assert_eq!(failure(wrapped).as_deref(), Some("No \"endpoints\" found"));
        assert_eq!(failure("failed (timed out)").as_deref(), Some("timed out"));
        assert_eq!(failure("done"), None);
    }
}
