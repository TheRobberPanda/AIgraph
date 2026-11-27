//! Click-to-source: the conversation as it happened, with the quote
//! highlighted in place. Was `Source.tsx`.
//!
//! This is what makes the ideas checkable rather than merely plausible. A model
//! can restate you badly; seeing the surrounding conversation is how you catch
//! it.

use leptos::ev;
use leptos::html;
use leptos::prelude::*;

use crate::format::date_time;
use crate::shared::escape::use_escape_layer;
use crate::shared::i18n::t;
use crate::shared::ideas::{source_view, Evidence, SourceView};
use crate::shared::notes::OPEN_NOTE;

/// A conversation around one quote, opened over the idea that cites it.
#[component]
pub fn Source(evidence: Evidence, claim: String, on_close: Callback<()>) -> impl IntoView {
    let view = RwSignal::new(None::<SourceView>);
    let error = RwSignal::new(None::<String>);
    // Only a press that started on the wash closes it; releasing a drag or a
    // text selection out there does not.
    let down_on_wash = StoredValue::new(false);
    let mark = NodeRef::<html::Mark>::new();

    use_escape_layer(move || on_close.run(()));

    // Loaded once on mount: the evidence identifies the quote, and a sheet is
    // closed and reopened rather than pointed at different words in place.
    leptos::task::spawn_local(async move {
        match source_view(evidence.id).await {
            Ok(v) => {
                let _ = view.try_set(Some(v));
            }
            Err(e) => {
                let _ = error.try_set(Some(e));
            }
        }
    });

    // Land on the quote rather than at the top of a long transcript. Waited
    // for a frame, because the transcript is only on the page once the view
    // has been patched in — the mark has no box before that.
    Effect::new(move |_| {
        if view.get().is_none() {
            return;
        }
        crate::local::frame(move || {
            let Some(el) = mark.try_get_untracked().flatten() else { return };
            let opts = web_sys::ScrollIntoViewOptions::new();
            opts.set_block(web_sys::ScrollLogicalPosition::Center);
            el.scroll_into_view_with_scroll_into_view_options(&opts);
        });
    });

    view! {
        <div
            class="source-backdrop"
            on:mousedown=move |e: ev::MouseEvent| {
                down_on_wash.set_value(e.target() == e.current_target());
            }
            on:click=move |e: ev::MouseEvent| {
                if e.target() == e.current_target() && down_on_wash.get_value() {
                    on_close.run(());
                }
            }
        >
            <div class="source" on:click=|e: ev::MouseEvent| e.stop_propagation()>
                <header>
                    <div>
                        <div class="source-claim">{claim}</div>
                        {move || {
                            view.get()
                                .map(|v| {
                                    view! {
                                        <div class="muted">
                                            "Session " {v.session_id} " · " {date_time(&v.started_at)}
                                        </div>
                                    }
                                })
                        }}
                    </div>
                    <span class="source-actions">
                        // Read from a note, the words are in the note: this is
                        // the log of what was mapped of it.
                        {move || {
                            view.get()
                                .and_then(|v| v.note_id)
                                .map(|id| {
                                    view! {
                                        <button
                                            class="btn open-note"
                                            data-tip=t("note_source_tip")
                                            on:click=move |_| {
                                                on_close.run(());
                                                OPEN_NOTE.with(|b| b.emit(id));
                                            }
                                        >
                                            {t("note_open_source")}
                                        </button>
                                    }
                                })
                        }}
                        <button class="btn" on:click=move |_| on_close.run(())>
                            "Close"
                        </button>
                    </span>
                </header>

                {move || {
                    if let Some(e) = error.get() {
                        // A wrong highlight would be worse than none, so this
                        // says so plainly rather than rendering something
                        // approximate.
                        view! {
                            <p class="error">
                                "This idea’s source could not be located in the transcript, so nothing is shown rather than risk highlighting the wrong words."
                                <br />
                                <span class="muted">{e}</span>
                            </p>
                        }
                            .into_any()
                    } else {
                        match view.get() {
                            None => view! { <p class="muted">"Loading…"</p> }.into_any(),
                            Some(v) => {
                                view! {
                                    <pre class="transcript">{v.before}<mark node_ref=mark>{v.highlight}</mark>{v.after}</pre>
                                }
                                    .into_any()
                            }
                        }
                    }
                }}
            </div>
        </div>
    }
}
