//! Call mode, and the read-aloud button beside it.
//!
//! Was `CallToggle` in `App.tsx`. Framed as a call rather than a switch: a
//! handset beside what it does. It sits quietly in the middle of the
//! conversation — someone who did not come for it should not have to step over
//! it, and someone who did can find it without hunting the composer bar.

use leptos::prelude::*;

use crate::icons::IconCall;
use crate::shared::i18n::t;

/// Pressing it opens the microphone and reads replies aloud for as long as the
/// call lasts.
#[component]
pub(super) fn CallToggle(on: Signal<bool>, on_toggle: Callback<bool>) -> impl IntoView {
    let sh = on;
    view! {
        <button
            type="button"
            class=move || if sh.get() { "learn-switch call-switch on" } else { "learn-switch call-switch" }
            role="switch"
            aria-checked=move || sh.get().to_string()
            data-tip=move || if sh.get() { t("call_button_on") } else { t("call_button_off") }
            on:click=move |_| on_toggle.run(!sh.get())
        >
            <span class="learn-switch-icon" aria-hidden="true">
                <IconCall />
            </span>
            <span class="learn-switch-copy">
                <span class="learn-switch-label">"Call mode"</span>
                <span class="learn-switch-hint">
                    "Like a call with your ideas — short answers, read aloud"
                </span>
            </span>
        </button>
    }
}
