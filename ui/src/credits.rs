//! Where the OpenRouter credit went, opened from the figure in the status bar.
//!
//! The status bar can hold one number. This holds the rest: how much of what
//! was bought is gone, how much of all spending was today, this week and this
//! month, and which models the app itself has spent on since it started.

use leptos::prelude::*;
use serde::Deserialize;

use crate::format::{dollars, model_name, pct};
use crate::icons::IconClose;

/// What the app itself spent on one model since it started.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ModelSpend {
    pub model: String,
    pub usd: f64,
    pub calls: u32,
}

/// What the OpenRouter key has spent, in US dollars.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct RouterCredits {
    pub used: f64,
    /// Credit bought, or the key's own limit. None where neither is set.
    pub total: Option<f64>,
    /// What this key spent today, this week and this month (UTC), where
    /// OpenRouter says.
    pub daily: Option<f64>,
    pub weekly: Option<f64>,
    pub monthly: Option<f64>,
    /// The key's own spending limit and what is left of it.
    pub limit: Option<f64>,
    pub limit_remaining: Option<f64>,
    pub by_model: Vec<ModelSpend>,
}

/// Fixed order, never cycled: past four models the rest fold into "other".
const SERIES: [&str; 4] =
    ["var(--series-1)", "var(--series-2)", "var(--series-3)", "var(--series-4)"];
const OTHER: &str = "var(--faint)";

const R: f64 = 42.0;
const C: f64 = 2.0 * std::f64::consts::PI * R;

struct Part {
    value: f64,
    color: String,
    tip: String,
}

impl Part {
    fn new(value: f64, color: &str, tip: String) -> Self {
        Self { value, color: color.to_string(), tip }
    }
}

/// One ring: a share of a whole, with the figure in the middle.
///
/// Arcs are drawn as dashes on one circle, each starting where the last ended,
/// with a small gap of surface between them so neighbours stay apart.
#[component]
fn Ring(parts: Vec<Part>, whole: f64, value: String, label: String) -> impl IntoView {
    let gap = if parts.len() > 1 { 1.5 } else { 0.0 };
    let mut at = 0.0;
    let arcs: Vec<_> = parts
        .into_iter()
        .filter(|_| whole > 0.0)
        .filter_map(|p| {
            let share = p.value.min(whole) / whole * C;
            let len = (share - gap).max(0.0);
            let offset = -at;
            at += share;
            (len > 0.0).then(|| {
                view! {
                    <circle
                        cx="50"
                        cy="50"
                        r=R.to_string()
                        class="credit-arc"
                        stroke=p.color
                        stroke-dasharray=format!("{len} {C}")
                        stroke-dashoffset=offset.to_string()
                        data-tip=p.tip
                    />
                }
            })
        })
        .collect();

    view! {
        <figure class="credit-ring">
            <svg viewBox="0 0 100 100" role="img" aria-label=format!("{label}: {value}")>
                <circle class="credit-track" cx="50" cy="50" r=R.to_string() />
                {arcs}
            </svg>
            <div class="credit-ring-mid">
                <span class="credit-ring-value">{value}</span>
            </div>
            <figcaption>{label}</figcaption>
        </figure>
    }
}

/// One row of the by-model table, and one arc of its ring.
struct Slice {
    name: String,
    usd: f64,
    calls: u32,
    color: &'static str,
}

#[component]
pub fn Credits(credits: RouterCredits, on_close: Callback<()>) -> impl IntoView {
    let RouterCredits { used, total, limit, limit_remaining, .. } = credits;
    let periods: Vec<(&str, f64)> =
        [("today", credits.daily), ("this week", credits.weekly), ("this month", credits.monthly)]
            .into_iter()
            .filter_map(|(label, v)| v.map(|v| (label, v)))
            .collect();

    let mut models = credits.by_model;
    models.sort_by(|a, b| b.usd.total_cmp(&a.usd));
    let run_total: f64 = models.iter().map(|m| m.usd).sum();
    let rest = models.split_off(models.len().min(SERIES.len()));
    let mut slices: Vec<Slice> = models
        .into_iter()
        .zip(SERIES)
        .map(|(m, color)| Slice { name: model_name(&m.model), usd: m.usd, calls: m.calls, color })
        .collect();
    if !rest.is_empty() {
        slices.push(Slice {
            name: format!("{} other", rest.len()),
            usd: rest.iter().map(|m| m.usd).sum(),
            calls: rest.iter().map(|m| m.calls).sum(),
            color: OTHER,
        });
    }
    let priced_calls: u32 = slices.iter().map(|s| s.calls).sum();

    let balance = match total {
        Some(total) => view! {
            <Ring
                whole=total
                parts=vec![Part::new(used, "var(--accent)", format!("{} spent", dollars(used)))]
                value=pct(used, total)
                label=format!("spent · {} left", dollars((total - used).max(0.0)))
            />
        }
        .into_any(),
        None => view! {
            <p class="dim">
                "This key has no limit and cannot read the account balance — only what it has spent."
            </p>
        }
        .into_any(),
    };
    let key_limit = match (limit, limit_remaining) {
        (Some(limit), Some(remaining)) if Some(limit) != total => {
            let spent = limit - remaining;
            Some(view! {
                <Ring
                    whole=limit
                    parts=vec![Part::new(
                        spent,
                        "var(--gold)",
                        format!("{} of the key's limit", dollars(spent)),
                    )]
                    value=pct(spent, limit)
                    label=format!("of this key's {} limit", dollars(limit))
                />
            })
        }
        _ => None,
    };

    let recent = (!periods.is_empty()).then(|| {
        let rings: Vec<_> = periods
            .into_iter()
            .map(|(label, v)| {
                view! {
                    <Ring
                        whole=used
                        parts=vec![Part::new(
                            v,
                            "var(--accent)",
                            format!("{} {label}", dollars(v)),
                        )]
                        value=dollars(v)
                        label=format!("{label} · {}", pct(v, used))
                    />
                }
            })
            .collect();
        view! {
            <section>
                <h3 class="section">"Recent spending, as a share of everything spent"</h3>
                <div class="credit-rings">{rings}</div>
            </section>
        }
    });

    let by_model = if slices.is_empty() {
        view! { <p class="dim">"Nothing priced yet. Reads report their cost as they finish."</p> }
            .into_any()
    } else {
        let parts = slices
            .iter()
            .map(|s| Part::new(s.usd, s.color, format!("{}: {}", s.name, dollars(s.usd))))
            .collect();
        let rows: Vec<_> = slices
            .into_iter()
            .map(|s| {
                view! {
                    <tr>
                        <td>
                            <span class="credit-key" style:background=s.color></span>
                            {s.name}
                        </td>
                        <td class="num">
                            {if s.usd == 0.0 { "free".to_string() } else { dollars(s.usd) }}
                        </td>
                        <td class="num">{pct(s.usd, run_total)}</td>
                        <td class="num">{s.calls}</td>
                    </tr>
                }
            })
            .collect();
        view! {
            <div class="credit-models">
                <Ring
                    whole=run_total
                    parts=parts
                    value=dollars(run_total)
                    label=format!("{priced_calls} priced calls")
                />
                <table class="credit-table">
                    <thead>
                        <tr>
                            <th>"Model"</th>
                            <th class="num">"Spent"</th>
                            <th class="num">"Share"</th>
                            <th class="num">"Calls"</th>
                        </tr>
                    </thead>
                    <tbody>{rows}</tbody>
                </table>
            </div>
        }
        .into_any()
    };

    view! {
        <div class="credit-sheet">
            <div class="route-head">
                <h2>"OpenRouter credit"</h2>
                <span class="row-meta">
                    {dollars(used)} " spent" {total.map(|t| format!(" of {}", dollars(t)))}
                </span>
                <button
                    class="icon-btn"
                    data-tip="Close"
                    on:click=move |_| on_close.run(())
                >
                    <IconClose />
                </button>
            </div>

            <section>
                <h3 class="section">"Balance"</h3>
                <div class="credit-rings">{balance} {key_limit}</div>
            </section>

            {recent}

            <section>
                <h3 class="section">"By model, since the app started"</h3>
                {by_model}
            </section>

            <p class="dim route-note">
                "Balance and recent spending are OpenRouter's figures for this key. The models are counted here, from the price OpenRouter reports with each read."
            </p>
        </div>
    }
}
