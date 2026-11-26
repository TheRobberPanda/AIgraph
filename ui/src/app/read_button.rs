//! Map ideas, in a slim strip above the map (`places::MapStrip`), where what it
//! makes shows up.
//!
//! It was Read, in the Notes list's head, and it is the same button: pressing it
//! takes you to the waiting page, where a read is agreed to before a model
//! spends minutes on it. It maps the ideas of what is waiting onto the map.
//! Running, it shows how far the queue has got and takes you to the waiting
//! page, which is where a read is now stopped — a stop is a decision, and it was
//! on the same button as the one you press to start, one slip away from throwing
//! away a read in flight.
//!
//! It keeps its own copy of the progress, because that is the part that moves
//! twice a second: held in the app's own state, every tick of a byte counter
//! drew the whole window again, and the app crawled for as long as a digest
//! ran. Was `ReadButton` in `App.tsx`.

use leptos::prelude::*;

use crate::shared::i18n::{t, tv};
use crate::shared::ideas::{
    extraction_progress, on_ideas_changed, pace, ExtractionProgress, EXTRACTION_PROGRESS,
};
use crate::tauri::listen_scoped;

/// What each extraction phase is actually doing, in words.
fn phase_word(phase: &str) -> Option<&'static str> {
    Some(match phase {
        "asking" => "Reading it",
        "verifying" => "Checking quotes",
        "retrying" => "Asking again",
        "saving" => "Saving",
        _ => return None,
    })
}

/// Tokens, briefly: 12.4k rather than 12,431.
fn tokens(n: f64) -> String {
    if n >= 1000.0 {
        format!("{:.1}k", n / 1000.0)
    } else {
        format!("{n:.0}")
    }
}

/// What the last read cost, in the terms the provider gave. A price only where
/// one was reported (OpenRouter); otherwise the tokens it read and wrote, which
/// is what a price would have been made of.
pub(super) fn read_cost(last: &crate::shared::ideas::LastExtraction) -> Option<String> {
    let c = &last.cost;
    let in_tok = if c.usage_in != 0.0 { c.usage_in } else { c.read_tokens };
    let out_tok = if c.usage_out != 0.0 { c.usage_out } else { c.wrote_tokens };
    let size = if in_tok != 0.0 || out_tok != 0.0 {
        format!("{} in / {} out", tokens(in_tok), tokens(out_tok))
    } else {
        String::new()
    };
    if let Some(usd) = c.cost_usd {
        let money = if usd < 0.01 {
            format!("${usd:.4}")
        } else {
            format!("${usd:.2}")
        };
        return Some(if size.is_empty() { money } else { format!("{money} — {size}") });
    }
    (!size.is_empty()).then(|| format!("{size} tokens"))
}

#[component]
pub(super) fn ReadButton(
    folder_unread: usize,
    pending: i64,
    busy: bool,
    /// What the app knows, so the button is right before its first event.
    running: bool,
    on_open: Callback<()>,
) -> impl IntoView {
    let prog = RwSignal::new(None::<ExtractionProgress>);
    Effect::new(move |_| {
        leptos::task::spawn_local(async move {
            if let Ok(p) = extraction_progress().await {
                let _ = prog.try_set(Some(p));
            }
        });
        listen_scoped(EXTRACTION_PROGRESS, move |p: ExtractionProgress| {
            let _ = prog.try_set(Some(p));
        });
        // Deleting or archiving a conversation changes how many are waiting
        // without a read starting or finishing, so no progress event follows.
        on_ideas_changed(move || {
            leptos::task::spawn_local(async move {
                if let Ok(p) = extraction_progress().await {
                    let _ = prog.try_set(Some(p));
                }
            });
        });
    });

    let live = Memo::new(move |_| {
        prog.get().as_ref().and_then(|p| p.running.clone()).is_some()
            || (running && prog.get().is_none())
    });
    // How much of the queue is behind us.
    //
    // Conversations finished, and nothing else. It used to add a quarter for
    // each phase of the one in progress, which put the bar at 25% for the
    // whole of a two-minute read and then jumped — a number that moves when
    // nothing happened and sits still while everything does. How long one
    // takes is not knowable in advance; how many are left is exact.
    let pct = Memo::new(move |_| {
        prog.get()
            .as_ref()
            .and_then(|p| p.running.as_ref())
            .filter(|r| r.total > 0)
            .map(|r| ((r.index - 1).max(0) as f64 / r.total as f64 * 100.0).round() as i64)
    });

    let label = Memo::new(move |_| {
        let Some(p) = prog.get() else { return t("map_ideas_running") };
        let Some(r) = p.running.as_ref() else { return t("map_ideas_running") };
        let mut out = String::new();
        if r.total > 1 {
            out.push_str(&format!("{} of {} — ", r.index, r.total));
        }
        let phase = if p.stopping {
            "stopping—".to_string()
        } else {
            pace(r).or_else(|| phase_word(&r.phase).map(str::to_string)).unwrap_or_else(|| r.phase.clone())
        };
        out.push_str(&phase);
        out
    });

    let tip = Memo::new(move |_| {
        if live.get() {
            t("map_ideas_tip_live")
        } else if folder_unread == 0 && pending > 0 {
            tv("map_ideas_tip_other", &[("n", &pending)])
        } else {
            t("map_ideas_tip")
        }
    });

    view! {
        <button
            class=move || if live.get() { "digest-btn running" } else { "digest-btn" }
            disabled=busy
            data-tip=move || tip.get()
            // Reading is confirmed on the waiting page before a model spends
            // minutes on it, and stopped from the same page once it has.
            on:click=move |_| on_open.run(())
        >
            <Show when=move || live.get() fallback=move || view! {
                // The count is this folder's. The queue reads every folder, but
                // a number beside this folder's name reads as this folder's
                // backlog.
                <span class="digest-label">{
                    if folder_unread > 0 {
                        tv("map_ideas_n", &[("n", &folder_unread)])
                    } else {
                        t("map_ideas")
                    }
                }</span>
            }>
                <span class="digest-label">{move || label.get()}</span>
                <span class="digest-hover">{t("map_ideas_open")}</span>
                {move || pct.get().map(|p| view! {
                    <span class="digest-fill" style=format!("width: {p}%") />
                })}
            </Show>
        </button>
    }
}
