//! Says a conversation was imported — brought in, not lived — wherever it is
//! listed. Was `ImportNote.tsx`.

use leptos::prelude::*;

use crate::icons::IconDownload;

/// The same words wherever the mark appears, so the icon never has to explain
/// itself twice.
const TIP: &str = "Imported — a document or transcript brought in, not a conversation that was lived";

/// The mark itself. `compact` is the icon alone, for a row that has no space
/// for the word.
#[component]
pub fn ImportNote(#[prop(optional)] compact: bool) -> impl IntoView {
    if compact {
        return view! {
            <span class="import-note compact" data-tip=TIP aria-label="Imported">
                <IconDownload />
            </span>
        }
        .into_any();
    }
    view! {
        <span class="import-note" data-tip=TIP>
            <IconDownload />
            "imported"
        </span>
    }
    .into_any()
}
