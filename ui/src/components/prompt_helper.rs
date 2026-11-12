//! Write a Make instruction by showing rather than describing.
//! Was `PromptHelper.tsx`.
//!
//! Paste text that looks like what you want back, list what it must never do,
//! and the model writes the instruction out in full. It lands in an editable
//! box, not straight into the list: the wording is yours to argue with before
//! it becomes a button.

use leptos::ev;
use leptos::prelude::*;

use crate::components::kit::Section;
use crate::icons::IconTrash;
use crate::local::fresh_id;
use crate::shared::settings::{write_preset_prompt, Preset, OUTPUT_FORMATS};

/// Shown in the rule boxes in turn, as a prompt for what a rule sounds like.
const RULE_HINTS: [&str; 3] = ["sound robotic", "use words that are not mine", "add lists"];

#[component]
pub fn PromptHelper(on_add: Callback<Preset>) -> impl IntoView {
    let sample = RwSignal::new(String::new());
    let avoid = RwSignal::new(vec![String::new()]);
    let written = RwSignal::new(String::new());
    let name = RwSignal::new(String::new());
    let output = RwSignal::new("markdown".to_string());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);

    let write = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        leptos::task::spawn_local(async move {
            let (Some(sample), Some(rules)) = (sample.try_get_untracked(), avoid.try_get_untracked()) else {
                return;
            };
            match write_preset_prompt(&sample, &rules).await {
                Ok(w) => {
                    let _ = written.try_set(w);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = busy.try_set(false);
        });
    };

    let add = move |_| {
        on_add.run(Preset {
            // Named apart from the shipped ones, so resetting them leaves
            // this button alone.
            id: format!("own-{}", fresh_id()),
            name: name.get_untracked().trim().to_string(),
            prompt: written.get_untracked().trim().to_string(),
            format: output.get_untracked(),
        });
        sample.set(String::new());
        avoid.set(vec![String::new()]);
        written.set(String::new());
        name.set(String::new());
    };

    let hint = ViewFn::from(|| {
        view! {
            "Paste something that reads the way you want the result to read, say what it
            must never do, and the model writes the instruction for you."
        }
    });
    // Rows are keyed by position, as React keyed them by index: two blank
    // rules are equal, and the box being typed in has to keep its own node —
    // a row rebuilt on each keystroke would lose the caret mid-word.
    let rows = move || (0..avoid.with(Vec::len)).collect::<Vec<usize>>();

    view! {
        <div class="prompt-helper">
            <Section hint=hint>"Write one from an example"</Section>

            <label class="prompt-helper-label">"What the result should look like"</label>
            <textarea
                class="field preset-prompt"
                rows=6
                placeholder="Paste a passage written the way you want yours written."
                prop:value=move || sample.get()
                on:input=move |e| sample.set(event_target_value(&e))
            ></textarea>

            <label class="prompt-helper-label">"What it must never do"</label>
            <For each=rows key=|i| *i let:i>
                <div class="prompt-helper-avoid">
                    <span class="muted">"Don't"</span>
                    <input
                        class="field"
                        placeholder=RULE_HINTS[i % RULE_HINTS.len()]
                        prop:value=move || avoid.with(|all| all.get(i).cloned().unwrap_or_default())
                        on:input=move |e| {
                            let typed = event_target_value(&e);
                            avoid.update(|all| {
                                if let Some(one) = all.get_mut(i) {
                                    *one = typed;
                                }
                            });
                        }
                        on:keydown=move |e: ev::KeyboardEvent| {
                            let filled =
                                avoid.with(|all| all.get(i).is_some_and(|r| !r.trim().is_empty()));
                            if e.key() == "Enter" && filled {
                                avoid.update(|all| all.push(String::new()));
                            }
                        }
                    />
                    {move || {
                        (avoid.with(Vec::len) > 1)
                            .then(|| {
                                view! {
                                    <button
                                        class="icon-btn preset-remove"
                                        aria-label="Remove this rule"
                                        on:click=move |_| {
                                            avoid.update(|all| {
                                                all.remove(i);
                                            });
                                        }
                                    >
                                        <IconTrash />
                                    </button>
                                }
                            })
                    }}
                </div>
            </For>
            <div class="row">
                <button class="btn" on:click=move |_| avoid.update(|all| all.push(String::new()))>
                    "Add another"
                </button>
                <button
                    class="btn on"
                    disabled=move || busy.get() || sample.with(|s| s.trim().is_empty())
                    on:click=write
                >
                    {move || {
                        if busy.get() {
                            "Writing…"
                        } else if written.with(|w| !w.is_empty()) {
                            "Write it again"
                        } else {
                            "Write the prompt"
                        }
                    }}
                </button>
            </div>
            {move || error.get().map(|e| view! { <div class="error">{e}</div> })}

            {move || {
                written
                    .with(|w| !w.is_empty())
                    .then(|| {
                        view! {
                            <div class="preset">
                                <div class="preset-top">
                                    <input
                                        class="field preset-name"
                                        placeholder="Name the button"
                                        prop:value=move || name.get()
                                        on:input=move |e| name.set(event_target_value(&e))
                                    />
                                </div>
                                <textarea
                                    class="field preset-prompt"
                                    rows=10
                                    prop:value=move || written.get()
                                    on:input=move |e| written.set(event_target_value(&e))
                                ></textarea>
                                <div class="row preset-formats">
                                    {OUTPUT_FORMATS
                                        .iter()
                                        .map(|f| {
                                            let value = f.value.to_string();
                                            let picked = value.clone();
                                            view! {
                                                <button
                                                    class=move || {
                                                        if output.get() == picked {
                                                            "btn on"
                                                        } else {
                                                            "btn"
                                                        }
                                                    }
                                                    data-tip=f.blurb
                                                    on:click=move |_| output.set(value.clone())
                                                >
                                                    {f.label}
                                                </button>
                                            }
                                        })
                                        .collect::<Vec<_>>()}
                                </div>
                                <div class="row">
                                    <button
                                        class="btn on"
                                        disabled=move || {
                                            name.with(|n| n.trim().is_empty())
                                                || written.with(|w| w.trim().is_empty())
                                        }
                                        on:click=add
                                    >
                                        "Add it to Make"
                                    </button>
                                </div>
                            </div>
                        }
                    })
            }}
        </div>
    }
}
