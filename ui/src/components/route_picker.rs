//! Which of OpenRouter's providers serves the current model. Was
//! `RoutePicker.tsx`.
//!
//! One model id on OpenRouter is served by several companies at different
//! prices, precisions and speeds. The router picks one per request unless told
//! otherwise; this is where it is told — from the status bar, because that is
//! where the model is named and the question comes up.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use leptos::prelude::*;
use serde::Deserialize;

use crate::components::kit::Sheet;
use crate::format::{dollars, model_name};
use crate::icons::IconClose;
use crate::local::{now_ms, store, stored};
use crate::shared::settings::{
    get_settings, measure_route, openrouter_credits, openrouter_endpoints, save_settings,
    RouteMeasure, RouterCredits, RouterEndpoint,
};

/// Letting the router rank providers, rather than naming one.
const SORTS: [(&str, &str, &str); 4] = [
    ("", "Auto", "OpenRouter's own choice, balancing price and uptime"),
    ("sort:price", "Cheapest", "Always the lowest price available"),
    ("sort:throughput", "Fastest output", "The most tokens per second"),
    ("sort:latency", "Quickest start", "The shortest wait for the first token"),
];

/// A measurement kept from an earlier visit, and when it was taken.
#[derive(Clone, Debug, Deserialize)]
struct Kept {
    m: RouteMeasure,
    at: f64,
}

/// Speeds from earlier measurements, by model and then provider tag.
///
/// Kept in the browser rather than settings: they are a convenience for this
/// machine, go stale on their own, and nothing is lost if they vanish.
const SPEEDS_KEY: &str = "aigraph-route-speeds";

fn load_kept(model: &str) -> BTreeMap<String, Kept> {
    stored(SPEEDS_KEY)
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|all| all.get(model).cloned())
        .and_then(|routes| serde_json::from_value(routes).ok())
        .unwrap_or_default()
}

/// Written field by field: `RouteMeasure` arrives from the backend and is not
/// serialisable as it stands, so the shape is spelled out here instead.
fn keep(model: &str, tag: &str, m: &RouteMeasure) {
    let mut all: serde_json::Map<String, serde_json::Value> = stored(SPEEDS_KEY)
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|v| match v {
            serde_json::Value::Object(map) => Some(map),
            _ => None,
        })
        .unwrap_or_default();
    let mut routes = match all.remove(model) {
        Some(serde_json::Value::Object(map)) => map,
        _ => serde_json::Map::new(),
    };
    routes.insert(
        tag.to_string(),
        serde_json::json!({
            "m": {
                "ok": m.ok,
                "first_token_ms": m.first_token_ms,
                "tokens_per_s": m.tokens_per_s,
                "error": m.error,
            },
            "at": now_ms(),
        }),
    );
    all.insert(model.to_string(), serde_json::Value::Object(routes));
    // Storage can refuse — a private window, a full quota. The measurement
    // still shows until the sheet closes.
    store(SPEEDS_KEY, &serde_json::Value::Object(all).to_string());
}

/// "3 hours ago", roughly. The app's own short form reads "3h ago"; under a
/// table of figures the unit is worth spelling out.
fn ago(at: f64) -> String {
    let minutes = ((now_ms() - at) / 60_000.0).round();
    if minutes < 1.0 {
        return "just now".to_string();
    }
    if minutes < 60.0 {
        return format!("{minutes} min ago");
    }
    let hours = (minutes / 60.0).round();
    if hours < 48.0 {
        return format!("{hours} {} ago", if hours == 1.0 { "hour" } else { "hours" });
    }
    let days = (hours / 24.0).round();
    format!("{days} days ago")
}

/// "$1.24 spent · $8.76 left", or just what was spent where there is no total.
fn credit_line(c: &RouterCredits) -> String {
    match c.total {
        None => format!("{} spent", dollars(c.used)),
        Some(total) => format!(
            "{} spent · {} left",
            dollars(c.used),
            dollars((total - c.used).max(0.0))
        ),
    }
}

fn route_label(route: &str) -> String {
    SORTS
        .iter()
        .find(|(value, ..)| *value == route)
        .map(|(_, label, _)| (*label).to_string())
        .unwrap_or_else(|| route.split('/').next().unwrap_or(route).to_string())
}

/// A measurement taken since the sheet opened.
#[derive(Clone, Debug, PartialEq)]
enum Measured {
    Running,
    Done(RouteMeasure),
}

/// Which column the table is sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Col {
    Provider,
    Prompt,
    Completion,
    Context,
    Uptime,
    Latency,
    Speed,
}

/// What a column sorts on. Mixed because the provider column sorts by name and
/// the rest by number; a figure a provider does not publish is missing.
enum Cell {
    Name(String),
    Number(f64),
    Missing,
}

/// A measurement taken on an earlier visit and not yet taken again.
fn old<'a>(
    tag: &str,
    measured: &BTreeMap<String, Measured>,
    kept: &'a BTreeMap<String, Kept>,
) -> Option<&'a Kept> {
    if measured.contains_key(tag) {
        None
    } else {
        kept.get(tag)
    }
}

/// The measurement to show for a provider: one taken since the sheet opened,
/// or one kept from an earlier visit. A failure is worth nothing.
fn done(
    tag: &str,
    measured: &BTreeMap<String, Measured>,
    kept: &BTreeMap<String, Kept>,
) -> Option<RouteMeasure> {
    match measured.get(tag) {
        Some(Measured::Done(m)) => m.ok.then(|| m.clone()),
        Some(Measured::Running) => None,
        None => kept.get(tag).map(|k| k.m.clone()),
    }
}

/// Wait before the reply starts: measured here where it was measured, and
/// OpenRouter's own figure otherwise.
fn latency(
    e: &RouterEndpoint,
    measured: &BTreeMap<String, Measured>,
    kept: &BTreeMap<String, Kept>,
) -> Option<f64> {
    done(&e.tag, measured, kept).and_then(|m| m.first_token_ms).or(e.latency_ms)
}

/// Reply tokens per second, the same way.
fn speed(
    e: &RouterEndpoint,
    measured: &BTreeMap<String, Measured>,
    kept: &BTreeMap<String, Kept>,
) -> Option<f64> {
    done(&e.tag, measured, kept).and_then(|m| m.tokens_per_s).or(e.throughput)
}

fn cell(
    e: &RouterEndpoint,
    col: Col,
    measured: &BTreeMap<String, Measured>,
    kept: &BTreeMap<String, Kept>,
) -> Cell {
    match col {
        Col::Provider => Cell::Name(e.provider.to_lowercase()),
        Col::Prompt => Cell::Number(e.prompt_price),
        Col::Completion => Cell::Number(e.completion_price),
        Col::Context => Cell::Number(e.context),
        Col::Uptime => e.uptime.map_or(Cell::Missing, Cell::Number),
        Col::Latency => latency(e, measured, kept).map_or(Cell::Missing, Cell::Number),
        Col::Speed => speed(e, measured, kept).map_or(Cell::Missing, Cell::Number),
    }
}

/// Missing figures sort last whichever way the column is turned.
fn compare(a: &Cell, b: &Cell, asc: bool) -> Ordering {
    let order = match (a, b) {
        (Cell::Missing, Cell::Missing) => return Ordering::Equal,
        (Cell::Missing, _) => return Ordering::Greater,
        (_, Cell::Missing) => return Ordering::Less,
        (Cell::Name(x), Cell::Name(y)) => x.cmp(y),
        (Cell::Number(x), Cell::Number(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        _ => Ordering::Equal,
    };
    if asc {
        order
    } else {
        order.reverse()
    }
}

/// The oldest kept figure actually on screen, for the warning under the table.
fn oldest_shown(
    endpoints: &[RouterEndpoint],
    measured: &BTreeMap<String, Measured>,
    kept: &BTreeMap<String, Kept>,
) -> Option<f64> {
    endpoints
        .iter()
        .filter_map(|e| old(&e.tag, measured, kept))
        .map(|k| k.at)
        .reduce(f64::min)
}

/// Why a measurement failed, where one did.
fn failed(measured: &BTreeMap<String, Measured>, tag: &str) -> Option<String> {
    match measured.get(tag) {
        Some(Measured::Done(m)) if !m.ok => m.error.clone(),
        _ => None,
    }
}

/// The latency cell: still measuring, failed, a figure from this visit, or one
/// from an earlier one, starred so the note underneath explains it.
fn latency_cell(
    e: &RouterEndpoint,
    measured: &BTreeMap<String, Measured>,
    kept: &BTreeMap<String, Kept>,
) -> impl IntoView {
    let before = old(&e.tag, measured, kept);
    let old_tip = before.map(|k| format!("Measured {} — may be out of date", ago(k.at)));
    let star = if before.is_some() { "*" } else { "" };
    let why = failed(measured, &e.tag);
    let body = if measured.get(&e.tag) == Some(&Measured::Running) {
        view! { <span class="dim">"…"</span> }.into_any()
    } else if let Some(why) = why {
        view! { <span class="warn" data-tip=why>"failed"</span> }.into_any()
    } else if let Some(ms) = latency(e, measured, kept) {
        view! { {format!("{:.2}s{star}", ms / 1000.0)} }.into_any()
    } else {
        view! { <span class="dim">"—"</span> }.into_any()
    };
    view! {
        <td class=if before.is_some() { "num route-old" } else { "num" } data-tip=old_tip>
            {body}
        </td>
    }
}

/// The speed cell, as the latency one.
fn speed_cell(
    e: &RouterEndpoint,
    measured: &BTreeMap<String, Measured>,
    kept: &BTreeMap<String, Kept>,
) -> impl IntoView {
    let before = old(&e.tag, measured, kept);
    let old_tip = before.map(|k| format!("Measured {} — may be out of date", ago(k.at)));
    let star = if before.is_some() { "*" } else { "" };
    let running = measured.get(&e.tag) == Some(&Measured::Running);
    let why = failed(measured, &e.tag);
    let kept_speed = speed(e, measured, kept);
    let body = if !running && why.is_none() {
        kept_speed
            .map(|sp| view! { {format!("{} tok/s{star}", sp.round())} }.into_any())
            .unwrap_or_else(|| view! { <span class="dim">"—"</span> }.into_any())
    } else {
        view! { <span class="dim">"—"</span> }.into_any()
    };
    view! {
        <td class=if before.is_some() { "num route-old" } else { "num" } data-tip=old_tip>
            {body}
        </td>
    }
}

/// One column heading. Pressed when already sorting by it, it turns around.
#[component]
fn Th(
    #[prop(into)] label: String,
    col: Col,
    /// Right-aligned figures; the provider's name is not one.
    #[prop(default = true)]
    num: bool,
    #[prop(optional, into)] tip: Option<String>,
    sort: RwSignal<(Col, bool)>,
) -> impl IntoView {
    let on = Signal::derive(move || sort.with(|(by, _)| *by == col));
    view! {
        <th
            class=move || {
                format!(
                    "{}{}",
                    if num { "num" } else { "" },
                    if on.get() { " on" } else { "" },
                )
            }
            data-tip=tip
            on:click=move |_| {
                sort.update(|(by, asc)| {
                    if *by == col {
                        *asc = !*asc;
                    } else {
                        *by = col;
                        // Uptime, speed and context are read high-to-low.
                        *asc = !matches!(col, Col::Uptime | Col::Speed | Col::Context);
                    }
                });
            }
        >
            {label}
            {move || {
                if !on.get() {
                    ""
                } else if sort.with(|(_, asc)| *asc) {
                    " ↑"
                } else {
                    " ↓"
                }
            }}
        </th>
    }
}

/// Which provider serves this model, from the button in the status bar.
#[component]
pub fn RoutePicker(#[prop(into)] model: String) -> impl IntoView {
    let open = RwSignal::new(false);
    let route = RwSignal::new(String::new());
    let credits = RwSignal::new(None::<RouterCredits>);

    let asked = model.clone();
    leptos::task::spawn_local(async move {
        if let Ok(s) = get_settings().await {
            let saved = s.router_routes.get(&asked).cloned().unwrap_or_default();
            let _ = route.try_set(saved);
        }
    });
    // Read when the sheet opens: the price of a provider means something next
    // to it.
    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        leptos::task::spawn_local(async move {
            if let Ok(found) = openrouter_credits().await {
                let _ = credits.try_set(found);
            }
        });
    });

    let shown = model.clone();
    view! {
        <button
            class="btn"
            data-tip="Which OpenRouter provider serves this model — compare price and speed"
            on:click=move |_| open.set(true)
        >
            "route · " {move || route_label(&route.get())}
        </button>
        {move || {
            open
                .get()
                .then(|| {
                    view! {
                        <RouteSheet
                            model=shown.clone()
                            route=route
                            credits=credits
                            on_route=Callback::new(move |value| route.set(value))
                            on_close=Callback::new(move |()| open.set(false))
                        />
                    }
                })
        }}
    }
}

/// The providers on offer, what each costs and how fast it is from here.
#[component]
fn RouteSheet(
    #[prop(into)] model: String,
    #[prop(into)] route: Signal<String>,
    #[prop(into)] credits: Signal<Option<RouterCredits>>,
    on_route: Callback<String>,
    on_close: Callback<()>,
) -> impl IntoView {
    let endpoints = RwSignal::new(None::<Vec<RouterEndpoint>>);
    let error = RwSignal::new(None::<String>);
    // Measured since the sheet opened.
    let measured = RwSignal::new(BTreeMap::<String, Measured>::new());
    // Measured on an earlier visit, shown until measured again.
    let kept = StoredValue::new(load_kept(&model));
    let sort = RwSignal::new((Col::Prompt, true));

    let card = StoredValue::new(model.clone());
    let asked = model.clone();
    leptos::task::spawn_local(async move {
        match openrouter_endpoints(&asked).await {
            Ok(all) => {
                let _ = endpoints.try_set(Some(all));
            }
            Err(e) => {
                let _ = error.try_set(Some(e));
            }
        }
    });

    // Saving the choice re-reads the settings rather than working from a copy:
    // another screen may have changed something else in the meantime.
    let choose = move |value: String| {
        error.set(None);
        let id = card.get_value();
        leptos::task::spawn_local(async move {
            let saved = async {
                let mut next = get_settings().await?;
                if value.is_empty() {
                    next.router_routes.remove(&id);
                } else {
                    next.router_routes.insert(id, value.clone());
                }
                save_settings(&next).await.map(|_| ())
            }
            .await;
            match saved {
                Ok(()) => {
                    // Closed while it was saving: nothing left to tell.
                    let _ = on_route.try_run(value);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    let measure_all = move |_| {
        for e in endpoints.get_untracked().unwrap_or_default() {
            let tag = e.tag.clone();
            let _ = measured.try_update(|m| {
                m.insert(tag.clone(), Measured::Running);
            });
            let id = card.get_value();
            leptos::task::spawn_local(async move {
                let result = measure_route(&id, &tag).await;
                let taken = match result {
                    Ok(r) => {
                        // Only a success is worth keeping: a failure says the
                        // provider was down just now, which is exactly what
                        // goes stale fastest.
                        if r.ok {
                            keep(&id, &tag, &r);
                        }
                        Measured::Done(r)
                    }
                    Err(e) => Measured::Done(RouteMeasure {
                        ok: false,
                        first_token_ms: None,
                        tokens_per_s: None,
                        error: Some(e),
                    }),
                };
                let _ = measured.try_update(|m| {
                    m.insert(tag, taken);
                });
            });
        }
    };

    // Missing figures sort last whichever way the column is turned.
    let rows = Memo::new(move |_| {
        let mut all = endpoints.get().unwrap_or_default();
        let (col, asc) = sort.get();
        let taken = measured.get();
        let before = kept.get_value();
        all.sort_by(|a, b| {
            compare(&cell(a, col, &taken, &before), &cell(b, col, &taken, &before), asc)
        });
        all
    });

    let price = |n: f64| if n == 0.0 { "free".to_string() } else { dollars(n) };
    let running = move || measured.with(|m| m.values().any(|v| *v == Measured::Running));
    let oldest = move || {
        endpoints
            .with(|all| {
                all
                    .as_ref()
                    .and_then(|all| oldest_shown(all, &measured.get(), &kept.get_value()))
            })
    };

    view! {
        <Sheet size="mid" on_close=on_close>
            <div class="route-sheet">
                <div class="route-head">
                    <h2>"Providers for " {model_name(&model)}</h2>
                    <span class="row-meta">{model.clone()}</span>
                    <button class="icon-btn" data-tip="Close" on:click=move |_| on_close.run(())>
                        <IconClose />
                    </button>
                </div>

                {move || {
                    credits
                        .get()
                        .map(|c| {
                            let line = credit_line(&c);
                            let tail = c.total.map(|total| format!(" of {}", dollars(total)));
                            view! {
                                <p class="row-meta route-credit">
                                    "OpenRouter credit: " {line} {tail}
                                </p>
                            }
                        })
                }}

                <div class="route-sorts">
                    {SORTS
                        .iter()
                        .map(|(value, label, tip)| {
                            let v = *value;
                            view! {
                                <button
                                    class=move || if route.get() == v { "btn on" } else { "btn" }
                                    data-tip=*tip
                                    on:click=move |_| choose(v.to_string())
                                >
                                    {*label}
                                </button>
                            }
                        })
                        .collect::<Vec<_>>()}
                    <span class="spacer"></span>
                    <button
                        class="btn"
                        disabled=move || {
                            endpoints.with(|e| e.as_ref().map_or(true, |e| e.is_empty()))
                                || running()
                        }
                        data-tip="Sends one short request through each provider — a fraction of a cent each — and times it from here"
                        on:click=measure_all
                    >
                        {move || {
                            if running() {
                                "Measuring…".to_string()
                            } else if oldest().is_some() {
                                "Measure again".to_string()
                            } else {
                                "Measure speed".to_string()
                            }
                        }}
                    </button>
                </div>

                {move || error.get().map(|e| view! { <p class="route-error">{e}</p> })}
                {move || {
                    (endpoints.with(|e| e.is_none()) && error.with(|e| e.is_none()))
                        .then(|| {
                            view! {
                                <p class="dim">"Asking OpenRouter who serves this model…"</p>
                            }
                        })
                }}

                {move || {
                    endpoints
                        .with(|e| e.is_some())
                        .then(|| {
                            let all = rows.get();
                            let taken = measured.get();
                            let before = kept.get_value();
                            let picked = route.get();
                            let body: Vec<_> = all
                                .into_iter()
                                .map(|e| {
                                    let tag = e.tag.clone();
                                    let chosen = picked == tag;
                                    let quantised = !e.quantization.is_empty()
                                        && e.quantization != "unknown";
                                    let uptime = e.uptime;
                                    view! {
                                        <tr
                                            class=chosen.then_some("chosen")
                                            data-tip="Prefer this provider — others still stand in if it fails"
                                            on:click=move |_| choose(tag.clone())
                                        >
                                            <td>
                                                {(picked == e.tag)
                                                    .then(|| {
                                                        view! { <span class="route-check">"✓ "</span> }
                                                    })}
                                                {e.provider.clone()}
                                                {quantised
                                                    .then(|| {
                                                        view! {
                                                            <span class="quant">{e.quantization.clone()}</span>
                                                        }
                                                    })}
                                                {e.tools.then(|| view! { <span class="tag">"tools"</span> })}
                                                {e.structured
                                                    .then(|| view! { <span class="tag">"json"</span> })}
                                            </td>
                                            <td class="num">{price(e.prompt_price)}</td>
                                            <td class="num">{price(e.completion_price)}</td>
                                            {latency_cell(&e, &taken, &before)}
                                            {speed_cell(&e, &taken, &before)}
                                            <td
                                                class=if uptime.is_some_and(|u| u < 95.0) {
                                                    "num warn"
                                                } else {
                                                    "num"
                                                }
                                            >
                                                {match uptime {
                                                    Some(u) => view! { {format!("{:.1}%", u)} }.into_any(),
                                                    None => view! { <span class="dim">"—"</span> }.into_any(),
                                                }}
                                            </td>
                                            <td class="num">
                                                {format!("{}k", (e.context / 1000.0).round())}
                                                {e.max_output
                                                    .filter(|n| *n != 0.0)
                                                    .map(|n| {
                                                        view! {
                                                            <span class="dim">
                                                                " / " {format!("{}k out", (n / 1000.0).round())}
                                                            </span>
                                                        }
                                                    })}
                                            </td>
                                        </tr>
                                    }
                                })
                                .collect();
                            view! {
                                <div class="route-table-wrap">
                                    <table class="route-table">
                                        <thead>
                                            <tr>
                                                <Th label="Provider" col=Col::Provider num=false sort=sort />
                                                <Th
                                                    label="In $/M"
                                                    col=Col::Prompt
                                                    tip="US dollars per million prompt tokens"
                                                    sort=sort
                                                />
                                                <Th
                                                    label="Out $/M"
                                                    col=Col::Completion
                                                    tip="US dollars per million reply tokens"
                                                    sort=sort
                                                />
                                                <Th
                                                    label="First token"
                                                    col=Col::Latency
                                                    tip="Wait before the reply starts — measured from here"
                                                    sort=sort
                                                />
                                                <Th
                                                    label="Speed"
                                                    col=Col::Speed
                                                    tip="Reply tokens per second — measured from here"
                                                    sort=sort
                                                />
                                                <Th
                                                    label="Uptime"
                                                    col=Col::Uptime
                                                    tip="Requests answered over the last 30 minutes"
                                                    sort=sort
                                                />
                                                <Th label="Context" col=Col::Context sort=sort />
                                            </tr>
                                        </thead>
                                        <tbody>{body}</tbody>
                                    </table>
                                </div>
                            }
                        })
                }}

                {move || {
                    oldest()
                        .map(|at| {
                            view! {
                                <p class="route-note route-stale-note">
                                    "* Measured earlier — the oldest " {ago(at)}
                                    ". Providers change hardware, load and routing all the time, so these speeds may be out of date. Measure again for current figures."
                                </p>
                            }
                        })
                }}

                <p class="dim route-note">
                    "A chosen provider is preferred, not required: if it is down, OpenRouter falls back to another rather than the reply failing. OpenRouter doesn't publish speed for most providers, so it is measured from this machine."
                </p>
            </div>
        </Sheet>
    }
}
