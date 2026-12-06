//! The History button of the editor's toolbar, and the window it opens: every
//! paragraph of the note that has a kept version, with its versions newest first.
//!
//! What is kept, and when, is the backend's (`note_versions`: the writer's
//! `original` before the model's words went over a paragraph, the model's `ai`
//! rewrite, and the writer's `edited` stages of model text still in yellow). This
//! window reads them (`list_note_versions`) each time it opens and after each
//! restore, and sets each paragraph's current words above its versions. A
//! paragraph that has left the page (deleted, or split or joined, which takes its
//! id with it) is under "No longer on the page".
//!
//! **Restore** puts a version back as plain words, the writer's own: the model's
//! yellow is not put back with it. What it replaces is kept first as an `edited`
//! version, so a restore can itself be undone, and nothing is changed if that
//! cannot be kept (the same order as every other write over a paragraph,
//! invariant 11 in the vault). It works on the live editor when the note is on
//! screen and on the stored body when it is not, like the chat's Edit mode
//! (`instruct_note`). A paragraph that is gone comes back as a new one at the end
//! of the page.

use leptos::prelude::*;
use web_sys::Element;

use super::{
    block_by_pid, blocks, comments, decisions, detached, keep_selection, live_editor, page_is_blank, pid_of,
    save, settled, Ed,
};
use crate::components::kit::Sheet;
use crate::format::date_time;
use crate::icons::{IconClock, IconClose};
use crate::shared::history::{group, restore_plan, unwrap_spans, Card, History, Row};
use crate::shared::i18n::t;
use crate::shared::notes::{add_note_version, canonical_html, clip, get_note, list_note_versions};
use crate::shared::notice::{notify, warn};

/// A version longer than this is clipped to a few lines until it is opened.
const LONG_TEXT: usize = 220;
/// How much of a paragraph's current words the card's head shows.
const HEAD_CHARS: usize = 220;

/// The toolbar button. Plain, like the rest of the toolbar: the Editor button
/// beside it is the filled one.
#[component]
pub(super) fn HistoryButton(ed: Ed) -> impl IntoView {
    let open = RwSignal::new(false);
    view! {
        <button
            type="button"
            class="nt-tool"
            aria-haspopup="dialog"
            data-tip=move || t("notes_hist_tip")
            disabled=move || !ed.ready.get()
            on:mousedown=keep_selection
            on:click=move |_| open.set(true)
        >
            <IconClock />
            {move || t("notes_hist")}
        </button>
        {move || open.get().then(|| view! {
            <HistorySheet ed=ed on_close=Callback::new(move |()| open.set(false)) />
        })}
    }
}

#[derive(Clone)]
enum Load {
    Reading,
    Failed(String),
    Ready(History),
}

/// What a restore ended up doing.
enum Restored {
    /// The paragraph's words were replaced.
    InPlace,
    /// A paragraph that had gone was added at the end of the page.
    Appended,
    /// The paragraph is no longer where the list said; nothing was changed.
    Moved,
}

/// The paragraphs as they are now, `(pid, inner html)` in order: the live page
/// once what is pending is saved, or else the stored body.
async fn read_page(id: i64) -> Result<Vec<(String, String)>, String> {
    let doc = match live_editor(id) {
        Some(ed) => {
            ed.flush().await;
            ed.doc_el().ok_or_else(|| t("notes_hist_failed"))?
        }
        None => {
            settled().await;
            detached(&get_note(id).await?.body)?
        }
    };
    Ok(blocks(&doc).iter().filter_map(|b| Some((pid_of(b)?, canonical_html(&b.inner_html())))).collect())
}

async fn read(id: i64) -> Result<History, String> {
    let page = read_page(id).await?;
    let versions = list_note_versions(id).await?;
    Ok(group(&versions, &page))
}

/// Read the history again into `state`.
fn load(state: RwSignal<Load>, id: i64) {
    leptos::task::spawn_local(async move {
        let next = match read(id).await {
            Ok(history) => Load::Ready(history),
            Err(e) => Load::Failed(e),
        };
        let _ = state.try_set(next);
    });
}

/// Put an element at the end of the page, replacing a page that is only an empty
/// paragraph, as the editor does for the first words.
fn append_paragraph(doc: &Element, html: &str) {
    if page_is_blank(doc) {
        doc.set_inner_html("");
    }
    if let Ok(p) = document().create_element("p") {
        p.set_inner_html(html);
        let _ = doc.append_child(&p);
    }
}

/// Put one kept version back. `on_page` says whether its paragraph is still on
/// the page when the list was read: if so its words are replaced, if not the
/// version's words are added as a new paragraph at the end.
async fn restore(id: i64, pid: &str, chosen: &str, on_page: bool) -> Result<Restored, String> {
    let live = live_editor(id);
    let (doc, stored_title) = match live {
        Some(ed) => {
            // What is on the page is what is stored, and what is about to be replaced.
            ed.flush().await;
            (ed.doc_el().ok_or_else(|| t("notes_hist_failed"))?, None)
        }
        None => {
            settled().await;
            let note = get_note(id).await?;
            (detached(&note.body)?, Some(note.title))
        }
    };

    // The page as it is, for Ctrl+Z to put back; nothing for a note that is not open.
    let started = live.and_then(decisions::snapshot);
    if on_page {
        let Some(block) = block_by_pid(&doc, pid) else { return Ok(Restored::Moved) };
        let versions = list_note_versions(id).await?;
        let known: Vec<&str> = versions.iter().filter(|v| v.pid == pid).map(|v| v.html.as_str()).collect();
        let replaced = canonical_html(&block.inner_html());
        let plan = restore_plan(&known, Some(&replaced), chosen);
        // Kept before anything is changed, and nothing is changed if it cannot be.
        for html in plan.keep_replaced.iter().chain(plan.keep_chosen.iter()) {
            add_note_version(id, pid, "edited", html).await?;
        }
        // The page may have moved while they were being kept.
        let Some(block) = block_by_pid(&doc, pid) else { return Ok(Restored::Moved) };
        block.set_inner_html(&plan.put);
    } else {
        append_paragraph(&doc, &unwrap_spans(chosen));
    }

    match live {
        Some(ed) => {
            // Marked changed, and written now: the history is read again at once.
            ed.touch();
            decisions::record(ed, started);
            ed.reposition();
            comments::relayout(ed);
            ed.flush().await;
        }
        None => {
            save(id, &stored_title.unwrap_or_default(), &canonical_html(&doc.inner_html())).await?;
        }
    }
    Ok(if on_page { Restored::InPlace } else { Restored::Appended })
}

/// The window: a card for each paragraph that has versions, then the paragraphs
/// that are no longer on the page.
#[component]
fn HistorySheet(ed: Ed, on_close: Callback<()>) -> impl IntoView {
    let state = RwSignal::new(Load::Reading);
    // The version being restored, so that nothing else is pressed meanwhile.
    let busy = RwSignal::new(None::<i64>);
    load(state, ed.id);

    let on_restore = Callback::new(move |(pid, row, on_page): (String, Row, bool)| {
        if busy.get_untracked().is_some() {
            return;
        }
        busy.set(Some(row.id));
        leptos::task::spawn_local(async move {
            match restore(ed.id, &pid, &row.html, on_page).await {
                Ok(Restored::InPlace) => notify(t("notes_hist_restored")),
                Ok(Restored::Appended) => notify(t("notes_hist_restored_end")),
                Ok(Restored::Moved) => notify(t("notes_hist_moved")),
                Err(e) => warn(e),
            }
            let _ = busy.try_set(None);
            load(state, ed.id);
        });
    });

    view! {
        <Sheet on_close=on_close class="nt-sheet nt-hist">
            <div class="sheet-head">
                <h2 class="sheet-title">{move || t("notes_hist")}</h2>
                <button class="icon-btn" data-tip=move || t("close") on:click=move |_| on_close.run(())>
                    <IconClose />
                </button>
            </div>
            <div class="nt-sheet-body nt-hist-body">
                {move || match state.get() {
                    Load::Reading => view! {
                        <p class="nt-wait" role="status">{t("notes_hist_loading")}</p>
                    }
                    .into_any(),
                    Load::Failed(e) => view! {
                        <p class="nt-load-error" role="alert">{t("notes_hist_failed")} " " {e}</p>
                    }
                    .into_any(),
                    Load::Ready(history) if history.is_empty() => view! {
                        <p class="nt-wait">{t("notes_hist_empty")}</p>
                    }
                    .into_any(),
                    Load::Ready(history) => {
                        let History { cards, gone } = history;
                        view! {
                            {cards
                                .into_iter()
                                .map(|c| view! { <CardView card=c on_page=true busy=busy on_restore=on_restore /> })
                                .collect_view()}
                            {(!gone.is_empty()).then(|| view! {
                                <h3 class="nt-hist-gone">{t("notes_hist_gone")}</h3>
                                <p class="nt-hint">{t("notes_hist_gone_hint")}</p>
                                {gone
                                    .into_iter()
                                    .map(|c| view! { <CardView card=c on_page=false busy=busy on_restore=on_restore /> })
                                    .collect_view()}
                            })}
                        }
                        .into_any()
                    }
                }}
            </div>
        </Sheet>
    }
}

/// One paragraph: what it says now, and its versions.
#[component]
fn CardView(
    card: Card,
    on_page: bool,
    busy: RwSignal<Option<i64>>,
    on_restore: Callback<(String, Row, bool)>,
) -> impl IntoView {
    let Card { pid, now, rows } = card;
    let head = now.map(|text| {
        if text.is_empty() {
            view! { <p class="nt-hist-now blank">{t("notes_hist_blank")}</p> }.into_any()
        } else {
            view! { <p class="nt-hist-now">{clip(&text, HEAD_CHARS)}</p> }.into_any()
        }
    });
    view! {
        <article class="nt-hist-card">
            {head}
            <ul class="nt-hist-list">
                {rows
                    .into_iter()
                    .map(|row| {
                        let pid = pid.clone();
                        let restore = Callback::new(move |row: Row| on_restore.run((pid.clone(), row, on_page)));
                        view! { <VersionView row=row busy=busy on_restore=restore /> }
                    })
                    .collect_view()}
            </ul>
        </article>
    }
}

/// One version: what kind it is, when it was kept, its words, and what can be
/// done with it.
#[component]
fn VersionView(row: Row, busy: RwSignal<Option<i64>>, on_restore: Callback<Row>) -> impl IntoView {
    let open = RwSignal::new(false);
    let long = row.text.chars().count() > LONG_TEXT;
    let mut class = format!("nt-hist-row {}", row.kind.class());
    if row.current {
        class.push_str(" current");
    }
    let (id, label, at, current, text) = (row.id, row.kind.label_key(), date_time(&row.at), row.current, row.text.clone());
    view! {
        <li class=class>
            <div class="nt-hist-meta">
                <span class="nt-hist-kind">{move || t(label)}</span>
                <span class="nt-hist-time">{at}</span>
                {if current {
                    view! { <span class="nt-hist-tag">{t("notes_hist_current")}</span> }.into_any()
                } else {
                    view! {
                        <button
                            type="button"
                            class="btn nt-hist-restore"
                            disabled=move || busy.get().is_some()
                            aria-busy=move || (busy.get() == Some(id)).to_string()
                            on:click={
                                let row = row.clone();
                                move |_| on_restore.run(row.clone())
                            }
                        >
                            {move || t("notes_hist_restore")}
                        </button>
                    }
                    .into_any()
                }}
            </div>
            <p class=move || if long && !open.get() { "nt-hist-text clipped" } else { "nt-hist-text" }>
                {text}
            </p>
            {long.then(|| view! {
                <button type="button" class="nt-hist-more" on:click=move |_| open.update(|o| *o = !*o)>
                    {move || t(if open.get() { "notes_hist_less" } else { "notes_hist_more" })}
                </button>
            })}
        </li>
    }
}
