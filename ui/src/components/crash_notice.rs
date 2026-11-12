//! The last run closed without shutting down. Was `CrashNotice.tsx`.
//!
//! Said in the window rather than as an OS dialog — the same words, with the
//! same offer to open the folder, and a third answer for anyone who would
//! rather not be told again.

use leptos::ev;
use leptos::html;
use leptos::prelude::*;

use crate::shared::escape::use_escape_layer;
use crate::tauri::open_path;

#[component]
pub fn CrashNotice(
    /// Where every conversation is kept as a plain file.
    #[prop(into)]
    folder: String,
    on_close: Callback<()>,
    /// Close, and stop showing this at the next launch.
    on_dismiss_forever: Callback<()>,
) -> impl IntoView {
    use_escape_layer(move || on_close.run(()));
    let folder = StoredValue::new(folder);
    // The attribute is what the markup says; a box inserted rather than
    // parsed does not always take it, so the focus is also asked for.
    let open_btn = NodeRef::<html::Button>::new();
    Effect::new(move |_| {
        if let Some(b) = open_btn.get() {
            let _ = b.focus();
        }
    });
    view! {
        <div class="modal-overlay clear" on:click=move |_| on_close.run(())>
            <div
                class="modal crash-notice"
                role="alertdialog"
                aria-label="AIgraph closed unexpectedly"
                on:click=|e: ev::MouseEvent| e.stop_propagation()
            >
                <h2 class="crash-notice-title">"AIgraph closed unexpectedly"</h2>
                <p>
                    "The app did not get to close properly last time. Every conversation is
                    saved as it happens, in:"
                </p>
                <p class="crash-notice-path">{move || folder.get_value()}</p>
                <p>"Anything still open has also been filed with your conversations."</p>
                <div class="modal-actions">
                    <button class="btn" on:click=move |_| on_dismiss_forever.run(())>
                        "Don't show again"
                    </button>
                    <button
                        node_ref=open_btn
                        class="btn on"
                        autofocus
                        on:click=move |_| {
                            let path = folder.get_value();
                            leptos::task::spawn_local(async move {
                                // A refusal leaves the notice open rather than
                                // pretending something happened.
                                let _ = open_path(&path).await;
                                on_close.run(());
                            });
                        }
                    >
                        "Open folder"
                    </button>
                    <button class="btn" on:click=move |_| on_close.run(())>
                        "Close"
                    </button>
                </div>
            </div>
        </div>
    }
}
