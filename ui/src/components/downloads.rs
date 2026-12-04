//! Everything the app is downloading, in one list: each row can be paused,
//! resumed, or cancelled.
//!
//! The list itself lives in the shell (`Shell::downloads`), because the top bar
//! needs to know whether anything is going on without this sheet being open.
//! The backend sends the whole list on every change, so a row is found again by
//! its id rather than redrawn from the event: rows keep their buttons under the
//! pointer while the bytes tick up behind them.

use leptos::prelude::*;

use crate::components::kit::{ArmedButton, Sheet};
use crate::icons::{IconClose, IconPause, IconPlay};
use crate::shared::downloads::{
    cancel_download, pause_download, resume_download, share, size_label, DownloadItem,
    DownloadState,
};
use crate::shared::i18n::t;

/// How a row says where it has got to.
fn status_line(item: &DownloadItem) -> String {
    let progress = if item.received <= 0.0 {
        t("downloads_starting")
    } else if item.total > 0.0 {
        format!("{} {} {}", size_label(item.received), t("downloads_of"), size_label(item.total))
    } else {
        size_label(item.received)
    };
    match item.state {
        DownloadState::Running => progress,
        DownloadState::Paused => format!("{} · {progress}", t("downloads_paused")),
        DownloadState::Failed => match &item.error {
            Some(e) => format!("{e} — {}", t("downloads_retry_hint")),
            None => t("downloads_retry_hint"),
        },
    }
}

fn row(items: RwSignal<Vec<DownloadItem>>, first: DownloadItem) -> impl IntoView {
    let id = first.id.clone();
    // The row for an id that has left the list is dropped by the `For`, so
    // this only ever falls back to the first snapshot for an instant.
    let current = {
        let id = id.clone();
        Memo::new(move |_| items.with(|list| list.iter().find(|i| i.id == id).cloned()))
    };
    let item = Signal::derive(move || current.get().unwrap_or_else(|| first.clone()));

    let id_pause = id.clone();
    let id_resume = id.clone();
    let id_cancel = id.clone();

    view! {
        <li class="dl-row">
            <div class="dl-main">
                <span class="dl-name">{move || item.get().what}</span>
                <span
                    class=move || match item.get().state {
                        DownloadState::Failed => "dl-status failed",
                        _ => "dl-status",
                    }
                >
                    {move || status_line(&item.get())}
                </span>
            </div>
            <div class="dl-actions">
                {move || {
                    let id_pause = id_pause.clone();
                    let id_resume = id_resume.clone();
                    match item.get().state {
                        DownloadState::Running => view! {
                            <button
                                class="icon-btn"
                                data-tip=move || t("downloads_pause")
                                on:click=move |_| {
                                    let id = id_pause.clone();
                                    leptos::task::spawn_local(async move {
                                        let _ = pause_download(&id).await;
                                    });
                                }
                            >
                                <IconPause />
                            </button>
                        }
                            .into_any(),
                        DownloadState::Paused => view! {
                            <button
                                class="icon-btn"
                                data-tip=move || t("downloads_resume")
                                on:click=move |_| {
                                    let id = id_resume.clone();
                                    leptos::task::spawn_local(async move {
                                        let _ = resume_download(&id).await;
                                    });
                                }
                            >
                                <IconPlay />
                            </button>
                        }
                            .into_any(),
                        // Nothing is running to pause or resume: the way back
                        // is to ask for the file again, which carries on from
                        // what was saved.
                        DownloadState::Failed => ().into_any(),
                    }
                }}
                <ArmedButton
                    danger=true
                    tip=Signal::derive(move || {
                        if item.get().state == DownloadState::Failed {
                            t("downloads_remove")
                        } else {
                            t("downloads_cancel")
                        }
                    })
                    on_fire=Callback::new(move |()| {
                        let id = id_cancel.clone();
                        leptos::task::spawn_local(async move {
                            let _ = cancel_download(&id).await;
                        });
                    })
                >
                    <IconClose />
                </ArmedButton>
            </div>
            {move || {
                let it = item.get();
                share(&it).map(|share| {
                    let class = match it.state {
                        DownloadState::Running => "dl-fill",
                        DownloadState::Paused => "dl-fill paused",
                        DownloadState::Failed => "dl-fill failed",
                    };
                    view! {
                        <div
                            class="pulling-bar dl-bar"
                            role="progressbar"
                            aria-valuemin="0"
                            aria-valuemax="100"
                            aria-valuenow=(share * 100.0).round().to_string()
                        >
                            <div class=class style=format!("width: {}%", share * 100.0)></div>
                        </div>
                    }
                })
            }}
        </li>
    }
}

#[component]
pub fn Downloads(items: RwSignal<Vec<DownloadItem>>, on_close: Callback<()>) -> impl IntoView {
    view! {
        <Sheet on_close=on_close class="dl-sheet">
            <div class="sheet-head">
                <h2 class="sheet-title">{move || t("downloads_title")}</h2>
                <button class="icon-btn" data-tip=move || t("close") on:click=move |_| on_close.run(())>
                    <IconClose />
                </button>
            </div>
            <div class="dl-body">
                <Show
                    when=move || !items.with(|list| list.is_empty())
                    fallback=move || view! { <p class="empty">{move || t("downloads_empty")}</p> }
                >
                    <ul class="dl-list">
                        <For
                            each=move || items.get()
                            key=|item| item.id.clone()
                            children=move |item| row(items, item)
                        />
                    </ul>
                </Show>
            </div>
        </Sheet>
    }
}
