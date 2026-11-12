//! Past imports, one row each, each movable to a folder as a whole.
//! Was `ImportBatches.tsx`.
//!
//! `only` narrows it to one batch — the card shown right after an import,
//! while it is still obvious which conversations "these" are.

use leptos::prelude::*;

use crate::components::folders::MoveTo;
use crate::format::long_date;
use crate::on_bus;
use crate::shared::folders::Folder;
use crate::shared::imports::{
    forget_import, import_batches, set_import_moved, ImportBatch, IMPORTS_CHANGED,
};

#[component]
pub fn ImportBatches(
    #[prop(optional, into)] only: Option<String>,
    #[prop(optional, into)] on_dismiss: Option<Callback<()>>,
) -> impl IntoView {
    let list = RwSignal::new(import_batches());
    let moving = RwSignal::new(None::<ImportBatch>);
    on_bus!(IMPORTS_CHANGED, move |()| {
        let _ = list.try_set(import_batches());
    });

    let one_batch = only.is_some();
    let shown = move || match &only {
        Some(id) => list.with(|all| all.iter().filter(|b| &b.id == id).cloned().collect::<Vec<_>>()),
        None => list.get(),
    };

    view! {
        {move || {
            let rows = shown();
            if rows.is_empty() {
                // Asking about one batch that is gone says nothing rather than
                // claiming nothing was ever imported.
                return (!one_batch)
                    .then(|| view! { <p class="muted">"Nothing imported yet."</p> })
                    .into_any();
            }
            view! {
                <ul class="import-batches">
                    <For each=move || rows.clone() key=|b| b.id.clone() let:b>
                        {
                            let row = b.clone();
                            let moved = b.moved_to.clone();
                            let id = b.id.clone();
                            view! {
                                <li class="import-batch">
                                    <span class="import-batch-main">
                                        <span>
                                            {b.session_ids.len()} " imported"
                                            {(!b.what.is_empty()).then(|| format!(" — {}", b.what))}
                                        </span>
                                        <span class="row-meta">
                                            {long_date(&b.at)}
                                            {moved.map(|m| format!(" · moved to {m}"))}
                                        </span>
                                    </span>
                                    <button class="btn" on:click=move |_| moving.set(Some(row.clone()))>
                                        {if one_batch { "Move them to a folder…" } else { "Move to folder…" }}
                                    </button>
                                    {if one_batch {
                                        view! {
                                            <button
                                                class="btn subtle"
                                                on:click=move |_| {
                                                    if let Some(dismiss) = on_dismiss {
                                                        dismiss.run(());
                                                    }
                                                }
                                            >
                                                "Leave them here"
                                            </button>
                                        }
                                            .into_any()
                                    } else {
                                        view! {
                                            <button
                                                class="btn subtle"
                                                data-tip="Forget this import. The conversations stay."
                                                on:click=move |_| forget_import(&id)
                                            >
                                                "Forget"
                                            </button>
                                        }
                                            .into_any()
                                    }}
                                </li>
                            }
                        }
                    </For>
                </ul>
            }
                .into_any()
        }}

        {move || {
            moving.get().map(|b| {
                let id = b.id.clone();
                let n = b.session_ids.len();
                view! {
                    <MoveTo
                        session_ids=b.session_ids.clone()
                        title=format!("Move these {n} imported conversations to")
                        on_done=Callback::new(move |folder: Folder| {
                            set_import_moved(&id, &folder.name);
                            if let Some(dismiss) = on_dismiss {
                                dismiss.run(());
                            }
                        })
                        on_close=Callback::new(move |()| moving.set(None))
                    />
                }
            })
        }}
    }
}
