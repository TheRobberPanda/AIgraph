//! The last run ended without closing: say the work is safe, and offer to put
//! the window back as it was (`components::resume`).

use leptos::ev;
use leptos::html;
use leptos::prelude::*;

use crate::shared::escape::use_escape_layer;
use crate::shared::i18n::t;

#[component]
pub fn CrashNotice(
    /// "Okay": nothing more. The flag is whether not to be reminded again.
    on_close: Callback<bool>,
    /// "Resume": put the window back. The flag is the same.
    on_resume: Callback<bool>,
) -> impl IntoView {
    let never = RwSignal::new(false);
    use_escape_layer(move || on_close.run(never.get_untracked()));
    // The attribute is what the markup says; a box inserted rather than
    // parsed does not always take it, so the focus is also asked for.
    let resume = NodeRef::<html::Button>::new();
    Effect::new(move |_| {
        if let Some(b) = resume.get() {
            let _ = b.focus();
        }
    });
    view! {
        <div class="modal-overlay clear" on:click=move |_| on_close.run(never.get_untracked())>
            <div
                class="modal crash-notice"
                role="alertdialog"
                aria-label=move || t("saved_title")
                on:click=|e: ev::MouseEvent| e.stop_propagation()
            >
                <h2 class="crash-notice-title">{move || t("saved_title")}</h2>
                <p>{move || t("saved_body")}</p>
                <label class="crash-notice-never">
                    <input
                        type="checkbox"
                        prop:checked=move || never.get()
                        on:change=move |e| never.set(event_target_checked(&e))
                    />
                    <span>{move || t("saved_never")}</span>
                </label>
                <div class="modal-actions">
                    <button class="btn" on:click=move |_| on_close.run(never.get_untracked())>
                        {move || t("saved_ok")}
                    </button>
                    <button
                        node_ref=resume
                        class="btn on"
                        autofocus
                        on:click=move |_| on_resume.run(never.get_untracked())
                    >
                        {move || t("saved_resume")}
                    </button>
                </div>
            </div>
        </div>
    }
}
