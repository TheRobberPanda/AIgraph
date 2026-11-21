//! "Terms from your notes": the model looks across the writer's notes for words
//! they keep reaching for, and proposes each as a term with what the notes seem
//! to mean by it.
//!
//! A proposal is only that. Keeping one files it as a definition, with the first
//! of the quotes that back it; dismissing one only takes it out of this window.
//! Neither changes a note. The words are the writer's own, quoted from the
//! notes, and the meaning is the model's, which is why a term is shown with
//! where it was drawn from before it can be kept.

use leptos::prelude::*;

use crate::components::kit::Sheet;
use crate::icons::IconClose;
use crate::shared::i18n::{t, tv};
use crate::shared::notes::{accept_term, coin_terms, list_notes, note_titles, NoteSummary, TermProposal};
use crate::shared::notice::{notify, warn};

#[component]
pub fn CoinTerms(
    /// The folder whose notes are read; `None` is every folder.
    folder: Option<i64>,
    on_close: Callback<()>,
    /// Open a note named in a proposal, in the editor.
    #[prop(optional_no_strip)]
    on_open_note: Option<Callback<i64>>,
) -> impl IntoView {
    // `None` while the model is reading. The notes beside it are only for
    // naming where each term was drawn from.
    let proposals = RwSignal::new(None::<Vec<TermProposal>>);
    let notes = RwSignal::new(Vec::<NoteSummary>::new());
    // The term being kept, so a second click does not file it twice.
    let keeping = RwSignal::new(None::<String>);
    // How many were proposed, to tell "nothing to propose" from "all dealt with".
    let proposed = RwSignal::new(0usize);

    leptos::task::spawn_local(async move {
        let (found, live, aside) =
            futures::join!(coin_terms(folder), list_notes(folder, false), list_notes(folder, true));
        let mut known = live.unwrap_or_default();
        known.extend(aside.unwrap_or_default());
        let _ = notes.try_set(known);
        match found {
            Ok(list) => {
                let _ = proposed.try_set(list.len());
                let _ = proposals.try_set(Some(list));
            }
            Err(e) => {
                warn(e);
                on_close.try_run(());
            }
        }
    });

    let dismiss = move |term: String| {
        let _ = proposals.try_update(|all| {
            if let Some(all) = all {
                all.retain(|p| p.term != term);
            }
        });
    };
    let keep = move |p: TermProposal| {
        if keeping.get_untracked().is_some() {
            return;
        }
        keeping.set(Some(p.term.clone()));
        leptos::task::spawn_local(async move {
            let quote = p.quotes.first().map(String::as_str);
            match accept_term(&p.term, &p.definition, &p.note_ids, quote).await {
                Ok(()) => {
                    notify(tv("notes_terms_kept", &[("term", &p.term)]));
                    dismiss(p.term.clone());
                }
                Err(e) => warn(e),
            }
            let _ = keeping.try_set(None);
        });
    };
    // Where a term was drawn from is a place to go and read it.
    let open = move |id: i64| {
        if let Some(open) = on_open_note {
            open.run(id);
            on_close.run(());
        }
    };

    view! {
        <Sheet on_close=on_close class="nt-sheet">
            <div class="sheet-head">
                <h2 class="sheet-title">{move || t("notes_terms_title")}</h2>
                <button class="icon-btn" data-tip=move || t("close") on:click=move |_| on_close.run(())>
                    <IconClose />
                </button>
            </div>
            <div class="nt-sheet-body">
                {move || match proposals.get() {
                    None => view! {
                        <p class="nt-wait" role="status">{t("notes_terms_working")}</p>
                    }
                    .into_any(),
                    Some(list) if list.is_empty() => view! {
                        <p class="nt-wait">
                            {if proposed.get_untracked() == 0 {
                                t("notes_terms_none")
                            } else {
                                t("notes_terms_all_done")
                            }}
                        </p>
                    }
                    .into_any(),
                    Some(list) => list
                        .into_iter()
                        .map(|p| {
                            let from = notes.with(|n| note_titles(&p.note_ids, n, &t("notes_untitled")));
                            let for_keep = p.clone();
                            let (kept_term, away_term) = (p.term.clone(), p.term.clone());
                            view! {
                                <article class="nt-term">
                                    <h3 class="nt-term-word">{p.term}</h3>
                                    <p class="nt-term-meaning">{p.definition}</p>
                                    {(!from.is_empty()).then(|| view! {
                                        <p class="nt-term-from">
                                            {t("notes_terms_from")}
                                            ": "
                                            {from
                                                .into_iter()
                                                .enumerate()
                                                .map(|(at, (id, title))| view! {
                                                    {(at > 0).then_some(", ")}
                                                    <button
                                                        type="button"
                                                        class="nt-term-link"
                                                        on:click=move |_| open(id)
                                                    >
                                                        {title}
                                                    </button>
                                                })
                                                .collect_view()}
                                        </p>
                                    })}
                                    <ul class="nt-term-quotes">
                                        {p.quotes
                                            .into_iter()
                                            .map(|q| view! { <li>"“" {q} "”"</li> })
                                            .collect_view()}
                                    </ul>
                                    <div class="nt-term-btns">
                                        <button
                                            type="button"
                                            class="btn"
                                            disabled=move || keeping.with(|k| k.is_some())
                                            aria-busy=move || keeping.with(|k| k.as_deref() == Some(kept_term.as_str())).to_string()
                                            on:click=move |_| keep(for_keep.clone())
                                        >
                                            {move || t("notes_terms_keep")}
                                        </button>
                                        <button
                                            type="button"
                                            class="btn"
                                            on:click=move |_| dismiss(away_term.clone())
                                        >
                                            {move || t("notes_terms_dismiss")}
                                        </button>
                                    </div>
                                </article>
                            }
                        })
                        .collect_view()
                        .into_any(),
                }}
            </div>
        </Sheet>
    }
}
