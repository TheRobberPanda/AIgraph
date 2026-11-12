//! The wording, in front of you, before it is sent. Was `PresetPreview.tsx`.
//!
//! A preset used to fire the moment it was pressed: the whole instruction went
//! to the model unseen, and the only way to find out what a button actually
//! asked for was to open Settings in another tab and read it there. Which is
//! the wrong moment — the moment you want to argue with the wording is the
//! moment you are about to spend a minute of a model's time on it.
//!
//! Edits are kept as you make them. Not a Save button: this is the same
//! instruction the Settings tab edits, and an edit you made here and then
//! decided against sending would otherwise be lost on the way out — which
//! makes the box feel like a scratchpad you cannot trust with anything.

use std::time::Duration;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;

use crate::components::kit::Sheet;
use crate::components::speak_into::SpeakInto;
use crate::local::on_cleanup;
use crate::shared::hooks::use_undoable;
use crate::shared::settings::{get_settings, save_settings, Preset, OUTPUT_FORMATS};

/// A pause this long ends the typing, and the edit is written back.
const SETTLE_MS: u64 = 900;

#[component]
pub fn PresetPreview(
    preset: Preset,
    /// The wording to send, and what it should come out as.
    on_start: Callback<(String, String)>,
    on_close: Callback<()>,
) -> impl IntoView {
    let origin = StoredValue::new((
        preset.prompt.clone(),
        if preset.format.is_empty() { "markdown".to_string() } else { preset.format.clone() },
    ));
    let prompt = RwSignal::new(origin.with_value(|o| o.0.clone()));
    let output = RwSignal::new(origin.with_value(|o| o.1.clone()));
    let saved = RwSignal::new(false);
    let undo = use_undoable(prompt);
    let preset_id = StoredValue::new(preset.id.clone());
    // Copied around the views below, which are re-rendered as one: a plain
    // String moved into one of them would make it run only once.
    let title = StoredValue::new(preset.name.clone());

    // Write this preset's wording back into settings, leaving the rest alone.
    let keep = StoredValue::new(move || {
        // Also run from the cleanup and a timer, so every read may find the
        // box already gone.
        let Some((was_prompt, was_format)) = origin.try_get_value() else { return };
        let (Some(p), Some(f)) = (prompt.try_get_untracked(), output.try_get_untracked()) else { return };
        if p == was_prompt && f == was_format {
            return;
        }
        let Some(id) = preset_id.try_get_value() else { return };
        leptos::task::spawn_local(async move {
            let Ok(mut current) = get_settings().await else { return };
            let mut found = false;
            for one in current.presets.iter_mut() {
                if one.id == id {
                    one.prompt = p.clone();
                    one.format = f.clone();
                    found = true;
                }
            }
            if !found {
                return;
            }
            if save_settings(&current).await.is_ok() {
                let _ = saved.try_set(true);
            }
        });
    });

    // A second after typing stops, not on every keystroke: this writes a file
    // and tells every window about it, and doing that per character would
    // fight the person typing. The pending write is cancelled rather than
    // queued, so one pause is one write.
    let pending = StoredValue::new(None::<TimeoutHandle>);
    let settle = StoredValue::new(move || {
        keep.try_with_value(|k| k());
    });
    Effect::new(move |_| {
        let (was_prompt, was_format) = origin.get_value();
        if prompt.get() == was_prompt && output.get() == was_format {
            return;
        }
        saved.set(false);
        if let Some(Some(t)) = pending.try_get_value() {
            t.clear();
        }
        let _ = pending.try_set_value(
            set_timeout_with_handle(
                move || {
                    settle.try_with_value(|s| s());
                },
                Duration::from_millis(SETTLE_MS),
            )
            .ok(),
        );
    });
    // Closing within the debounce window must not throw the edit away — that
    // is the whole promise this box makes.
    on_cleanup(move || {
        if let Some(Some(t)) = pending.try_get_value() {
            t.clear();
        }
        keep.try_with_value(|k| k());
    });

    let chosen = Memo::new(move |_| {
        let f = output.get();
        OUTPUT_FORMATS.iter().find(|x| x.value == f).map(|x| x.blurb)
    });
    let on_phrase = Callback::new(move |text: String| {
        prompt.update(|wording| {
            if wording.is_empty() {
                *wording = text.clone();
            } else {
                *wording = format!("{} {}", wording.trim_end(), text);
            }
        });
    });
    let send = move |_| {
        on_start.run((
            prompt.with_untracked(|p| p.trim().to_string()),
            output.get_untracked(),
        ));
    };
    // The wording is what this sheet is for: the caret belongs in it on open.
    let wording_box = NodeRef::<html::Textarea>::new();
    Effect::new(move |_| {
        if let Some(box_) = wording_box.get() {
            let _ = box_.focus();
        }
    });

    view! {
        <Sheet size="mid" on_close=on_close>
            <div class="sheet-head">
                <h2 class="sheet-title">{move || title.get_value()}</h2>
            </div>
            <div class="sheet-body">
                <div class="pane-inner preset-preview">
                    <label class="section" for="preset-preview-prompt">"The instruction"</label>
                    <div class="dispute-box">
                        <textarea
                            node_ref=wording_box
                            id="preset-preview-prompt"
                            class="field preset-prompt"
                            rows=9
                            autofocus
                            prop:value=move || prompt.get()
                            on:input=move |e| prompt.set(event_target_value(&e))
                            on:keydown=move |e: ev::KeyboardEvent| {
                                undo(&e);
                            }
                        ></textarea>
                        <SpeakInto on_phrase=on_phrase />
                    </div>

                    <label class="section">"What it should come out as"</label>
                    <div class="row">
                        {OUTPUT_FORMATS
                            .iter()
                            .map(|f| {
                                let value = f.value.to_string();
                                let picked = value.clone();
                                view! {
                                    <button
                                        class=move || {
                                            if output.get() == picked { "btn on" } else { "btn" }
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
                    {move || chosen.get().map(|blurb| view! { <p class="blurb">{blurb}</p> })}

                    <div class="row preset-preview-bar">
                        // The two decisions this sheet exists for, said in
                        // colour and sitting apart at the bottom centre:
                        // everything above is what will be sent, these are
                        // what happens to it.
                        <button
                            class="btn yes"
                            disabled=move || prompt.with(|p| p.trim().is_empty())
                            on:click=send
                        >
                            "Send it"
                        </button>
                        <button class="btn no" on:click=move |_| on_close.run(())>
                            "Not yet"
                        </button>
                        // Said rather than implied. An edit box with no save
                        // button is only trustworthy if it says so.
                        <span class="row-meta">
                            {move || {
                                if saved.get() {
                                    "Kept — this is the wording from now on."
                                } else {
                                    "Edits are kept as you make them."
                                }
                            }}
                        </span>
                    </div>
                </div>
            </div>
        </Sheet>
    }
}
