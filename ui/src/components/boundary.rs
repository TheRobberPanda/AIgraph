//! Keeps one broken panel from taking the window with it. Was `Boundary.tsx`.
//!
//! React unmounts the whole tree when a render throws, and with nothing to
//! catch it the app goes black — which is what "it crashed" looks like from
//! the outside, whatever actually went wrong. In a thinking tool that is worse
//! than it sounds: the composer goes too, and with it whatever was half
//! written.
//!
//! So each panel gets one of these. The rest of the app stays up, the thing
//! that failed says what it was, and there is a way back that does not involve
//! restarting.
//!
//! What it catches is narrower than React's version: a Leptos render only
//! reports an error through an `ErrorBoundary` when it renders a `Result`, so
//! a panic inside a view still reaches the webview. Everything the app's own
//! fallible drawing reports goes through here; catching panics is the shell's
//! job, not a panel's.

use leptos::prelude::*;

/// One panel's own guard. `what` names the panel in the sentence that says it
/// could not be drawn.
#[component]
pub fn Boundary(#[prop(into)] what: String, children: ChildrenFn) -> impl IntoView {
    let what = StoredValue::new(what);
    let fallback = move |errors: ArcRwSignal<Errors>| {
        // The message on screen is deliberately short; the console gets the
        // whole of it, which is the part worth having when someone reports
        // this.
        let message = errors
            .with(|e| e.iter().next().map(|(_, error)| error.to_string()).unwrap_or_default());
        let name = what.get_value();
        leptos::logging::error!("panel failed: {name}: {message}");
        let clear = {
            let errors = errors.clone();
            move || {
                let ids: Vec<ErrorId> =
                    errors.with(|e| e.iter().map(|(id, _)| id.clone()).collect());
                errors.update(|e| {
                    for id in &ids {
                        e.remove(id);
                    }
                });
            }
        };
        view! {
            <div class="pane-inner">
                <p class="error">
                    <strong>{format!("{name} could not be drawn.")}</strong>
                </p>
                <p class="blurb">
                    "The rest of the app is still running — whatever you were writing is
                    where you left it. The full error is in the developer console."
                </p>
                <p class="path">{message}</p>
                <div class="row">
                    <button class="btn" on:click=move |_| clear()>
                        "Try again"
                    </button>
                </div>
            </div>
        }
    };
    view! {
        <ErrorBoundary fallback=fallback>{children()}</ErrorBoundary>
    }
}
