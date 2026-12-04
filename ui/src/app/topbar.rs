//! The three bars the window wears: the top bar, classic's ribbon, and the
//! status bar along the bottom.
//!
//! Was the `topbar`, `ribbon` and `statusbar` blocks of `App.tsx`. They are one
//! file because they are one decision — what the window offers without opening
//! anything — seen from three layouts.

use leptos::prelude::*;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::helper::Helper;
use crate::components::models::{side_of, Source};
use crate::components::vitals::Vitals;
use crate::format::{dollars, model_name};
use crate::icons::{
    IconBrain, IconClose, IconCloud, IconComputer, IconDollar, IconDownload, IconDownloads,
    IconMaximize, IconMinimize, IconModels, IconPlug, IconPulse, IconReview, IconUpload,
    IconWarning,
};
use crate::local::cb;
use crate::shared::downloads::active as downloads_active;
use crate::shared::i18n::t;
use crate::shared::notice::{pick_and_export, pick_and_import};

use super::places::{Place, BINS, RIBBON_PLACES};
use super::shell::{reasoning_refusal, reasoning_refused, Layout, Shell, Tab, SETUP};

/// The window as Tauri's own API returns it.
#[wasm_bindgen(module = "@tauri-apps/api/window")]
extern "C" {
    #[wasm_bindgen(js_name = getCurrentWindow)]
    fn current_window() -> JsValue;
}

/// Minimise, maximise or close — the window has no frame of its own.
///
/// Called through the object rather than bound as a method: `wasm_bindgen`
/// cannot add an inherent method to a foreign type, and a handful of
/// promise-returning calls are not worth a wrapper type.
fn window_call(method: &str) {
    let win = current_window();
    let Ok(function) = js_sys::Reflect::get(&win, &JsValue::from_str(method)) else { return };
    let Ok(function) = function.dyn_into::<js_sys::Function>() else { return };
    let _ = function.call0(&win);
}

#[component]
fn WindowControls() -> impl IntoView {
    view! {
        <div class="window-controls">
            <button class="window-btn" data-tip="Minimize" on:click=|_| window_call("minimize")>
                <IconMinimize />
            </button>
            <button
                class="window-btn"
                data-tip="Maximize"
                on:click=|_| window_call("toggleMaximize")
            >
                <IconMaximize />
            </button>
            <button class="window-btn close" data-tip="Close" on:click=|_| window_call("close")>
                <IconClose />
            </button>
        </div>
    }
}

/// Import and export, then the downloads list: the same buttons in every
/// layout.
fn transfer_buttons(sh: Shell) -> AnyView {
    let sh_downloads = sh.clone();
    view! {
        <>
            <button
                class="icon-btn topbar-quiet"
                data-tip="Import — files, folders, export zips (ChatGPT, Claude, Takeout, Obsidian). Or just drop them on the window. Right-click for folders."
                on:click=|ev: web_sys::MouseEvent| {
                    let folders = ev.shift_key();
                    leptos::task::spawn_local(async move { pick_and_import(folders).await });
                }
                on:contextmenu=|ev: web_sys::MouseEvent| {
                    ev.prevent_default();
                    leptos::task::spawn_local(async move { pick_and_import(true).await });
                }
            >
                <IconDownload />
            </button>
            <button
                class="icon-btn topbar-quiet"
                data-tip="Export everything as a zip"
                on:click=|_| {
                    leptos::task::spawn_local(async move { pick_and_export().await });
                }
            >
                <IconUpload />
            </button>
            <button
                class="icon-btn topbar-quiet dl-btn"
                data-tip=move || t("downloads_tip")
                on:click=move |_| {
                    let sh = sh_downloads.clone();
                    sh.show_downloads.update(|open| *open = !*open);
                }
            >
                <IconDownloads />
                {move || {
                    let sh = sh_downloads.clone();
                    let busy = sh.downloads.with(|list| downloads_active(list));
                    (busy > 0).then(|| view! { <span class="review-badge">{busy}</span> })
                }}
            </button>
        </>
    }
    .into_any()
}

#[component]
pub(super) fn Topbar(sh: Shell) -> impl IntoView {
    let sh_brand = sh.clone();
    let sh_places = sh.clone();
    let sh_model = sh.clone();
    let sh_reasoning = sh.clone();
    let sh_making = sh.clone();
    let sh_right = sh.clone();

    view! {
        <nav class="topbar" data-tauri-drag-region="">
            <div class="topbar-left" data-tauri-drag-region="">
                <Helper />
                {move || {
                    let sh = sh_brand.clone();
                    if sh.away_from_main() {
                        view! {
                            <button
                                class="brand back"
                                data-tip="Back to the conversation"
                                on:click=move |_| {
                                    let sh = sh.clone();
                                    sh.back_to_main();
                                }
                            >
                                "AIgraph"
                            </button>
                        }
                            .into_any()
                    } else {
                        view! {
                            <div class="brand" data-tauri-drag-region="">
                                "AIgraph"
                            </div>
                        }
                            .into_any()
                    }
                }}
                {move || {
                    let sh = sh_places.clone();
                    if sh.layout.get() == Layout::Classic {
                        return ().into_any();
                    }
                    let places = RIBBON_PLACES
                        .into_iter()
                        .map(|kind| place_button(sh.clone(), kind))
                        .collect::<Vec<_>>();
                    view! { <span class="row place-group topbar-places">{places}</span> }.into_any()
                }}
            </div>

            // In the bar's own centre column: centred whatever the sides hold,
            // and — unlike the absolute positioning it replaces — never sliding
            // under the tabs when the bar gets crowded. Still where you reach
            // for it while thinking: after a bad answer, usually, and a settings
            // tab for it means leaving the thing that prompted the question.
            <div class="topbar-center">
                // In classic mode the ribbon's brain button is the way to this;
                // the chip would be a second door to the same room.
                {move || {
                    let sh = sh_model.clone();
                    if sh.layout.get() == Layout::Classic {
                        return ().into_any();
                    }
                    view! {
                        <button
                            class=move || {
                                let sh = sh.clone();
                                let tail = if sh.show_models.get() {
                                    " on"
                                } else if sh.provider.get().is_some() {
                                    ""
                                } else {
                                    " missing"
                                };
                                format!("model-chip topbar-model{tail}")
                            }
                            data-tip=move || {
                                let sh = sh.clone();
                                if sh.provider.get().is_some() {
                                    "Which model is answering"
                                } else {
                                    "Nothing to talk to yet — pick a model"
                                }
                            }
                            on:click=move |_| {
                                let sh = sh.clone();
                                sh.show_models.update(|open| *open = !*open);
                            }
                        >
                            <IconModels attr:class="nav-icon" />
                            <span>{move || {
                                let sh = sh.clone();
                                match sh.provider.get() {
                                    Some(p) => model_name(&p.model),
                                    None if sh.waiting_mcp.get() => "Waiting for MCP…".to_string(),
                                    None => "No model — pick one".to_string(),
                                }
                            }}</span>
                        </button>
                    }
                        .into_any()
                }}
                {move || {
                    let sh = sh_reasoning.clone();
                    (sh.reasoning_on.get() && sh.reasoning_auto.get()).then(|| view! {
                        <span
                            class="reasoning-auto-warn"
                            data-tip="This model only answers with reasoning on, so the app turned reasoning on. It goes back off when you pick another model."
                            aria-label="Reasoning was turned on automatically"
                        >
                            <IconWarning />
                        </span>
                    })
                }}
            </div>

            <div class="topbar-right" data-tauri-drag-region="">
                {move || {
                    let sh = sh_making.clone();
                    making_chip(sh)
                }}
                // The classic ribbon's order laid on its side: places, import
                // and export, the bins, then settings. Simple's places are its
                // tabs.
                {move || {
                    let sh = sh_right.clone();
                    if sh.layout.get() == Layout::Classic {
                        return ().into_any();
                    }
                    let bins = BINS
                        .into_iter()
                        .map(|kind| bin_button(sh.clone(), kind))
                        .collect::<Vec<_>>();
                    let setup = SETUP
                        .into_iter()
                        .map(|tab| setup_button(sh.clone(), tab))
                        .collect::<Vec<_>>();
                    let sh_review = sh.clone();
                    view! {
                        <span class="row digest-group">
                            // One set of buttons for both: Simple opens a tab
                            // where Tryptich opens a panel, and only that
                            // differs.
                            <span class="topbar-pair">{transfer_buttons(sh.clone())}</span>
                            <span class="topbar-divider" aria-hidden="true"></span>
                            <button
                                class="icon-btn topbar-quiet place-btn"
                                data-tip="Review — possible repeats and contradictions"
                                on:click=move |_| {
                                    let sh = sh_review.clone();
                                    sh.show_review.set(true);
                                }
                            >
                                <IconReview />
                                {move || {
                                    let sh = sh_review.clone();
                                    (sh.review_count.get() > 0).then(|| view! {
                                        <span class="review-badge">{sh.review_count.get()}</span>
                                    })
                                }}
                            </button>
                            <span class="topbar-pair">{bins}</span>
                            <div class="topbar-tabs topbar-setup">{setup}</div>
                        </span>
                    }
                        .into_any()
                }}

                <WindowControls />
            </div>
        </nav>
    }
}

/// The chip that says what the Outputs place is making, wherever you are.
fn making_chip(sh: Shell) -> AnyView {
    let Some(making) = sh.making.get() else { return ().into_any() };
    let status = making.status;
    let class = format!(
        "making-chip{}{}{}",
        if status == "working" { " working" } else { "" },
        if status == "done" { " done" } else { "" },
        if status == "failed" { " failed" } else { "" },
    );
    let tip = match status {
        "failed" => making.error.clone().unwrap_or_else(|| "It failed".into()),
        "done" => "Open what was made".to_string(),
        _ => "Making something in Outputs".to_string(),
    };
    let label = match status {
        "working" => format!("Making {}…", making.name),
        "done" => format!("Made {} — open", making.name),
        _ => format!("{} failed", making.name),
    };
    let output = making.output_id;
    view! {
        <button
            class=class
            data-tip=tip
            on:click=move |_| {
                let sh = sh.clone();
                sh.deep.set(None);
                if sh.layout.get_untracked() == Layout::Simple {
                    sh.view.set(Tab::Outputs);
                } else {
                    sh.open_place(Place::Outputs);
                }
                if status == "done" {
                    if let Some(id) = output {
                        crate::shared::small::request_open_make_output(id);
                    }
                }
                if status != "working" {
                    crate::shared::small::clear_making();
                }
            }
        >
            {status
                .eq("working")
                .then(|| view! { <span class="spinner" aria-hidden="true"></span> })}
            {label}
        </button>
    }
    .into_any()
}

/// The tab a place is called in the simple layout — the notes and their list
/// are one page there, and the chat shows the same list beside itself.
fn tab_for_place(kind: Place) -> Tab {
    match kind {
        Place::Notes | Place::NoteList => Tab::Notes,
        Place::Archive | Place::Trash | Place::Chat => Tab::Chat,
        Place::Outputs => Tab::Outputs,
        Place::Map => Tab::Map,
        Place::Ideas => Tab::Ideas,
        Place::Definitions => Tab::Definitions,
    }
}

fn place_button(sh: Shell, kind: Place) -> AnyView {
    let sh_class = sh.clone();
    let sh_tip = sh.clone();
    let sh_down = sh.clone();
    let sh_click = sh.clone();
    view! {
        <button
            class=move || {
                let sh = sh_class.clone();
                let shown = if sh.layout.get() == Layout::Simple {
                    sh.view.get() == tab_for_place(kind) && sh.deep.get().is_none()
                } else {
                    sh.is_place_shown(kind)
                };
                if shown { "icon-btn place-btn on" } else { "icon-btn place-btn" }
            }
            data-tip=move || {
                let sh = sh_tip.clone();
                if sh.layout.get() == Layout::Simple {
                    tab_for_place(kind).name()
                } else {
                    format!("{} — drag onto a side panel to keep it there", kind.name())
                }
            }
            on:pointerdown=move |ev: web_sys::PointerEvent| {
                let sh = sh_down.clone();
                if sh.layout.get_untracked() != Layout::Simple {
                    sh.panel_button_down(kind, ev);
                }
            }
            on:click=move |_| {
                let sh = sh_click.clone();
                if sh.layout.get_untracked() != Layout::Simple {
                    sh.panel_button_click(kind);
                    return;
                }
                sh.deep.set(None);
                sh.view.set(tab_for_place(kind));
            }
        >
            {kind.icon()}
        </button>
    }
    .into_any()
}

fn bin_button(sh: Shell, kind: Place) -> AnyView {
    let sh_class = sh.clone();
    let sh_tip = sh.clone();
    let sh_down = sh.clone();
    let sh_click = sh.clone();
    view! {
        <button
            class=move || {
                let sh = sh_class.clone();
                let shown = sh.layout.get() != Layout::Simple && sh.bin_docked(kind);
                if shown {
                    "icon-btn topbar-quiet place-btn on"
                } else {
                    "icon-btn topbar-quiet place-btn"
                }
            }
            data-tip=move || {
                let sh = sh_tip.clone();
                if sh.layout.get() != Layout::Simple {
                    format!("{} — drag onto a side panel to keep it there", kind.name())
                } else {
                    kind.name().to_string()
                }
            }
            on:pointerdown=move |ev: web_sys::PointerEvent| {
                let sh = sh_down.clone();
                if sh.layout.get_untracked() != Layout::Simple {
                    sh.panel_button_down(kind, ev);
                }
            }
            on:click=move |_| {
                let sh = sh_click.clone();
                if sh.layout.get_untracked() != Layout::Simple {
                    sh.panel_button_click(kind);
                } else if kind == Place::Archive {
                    sh.show_archive.set(true);
                } else {
                    sh.show_trash.set(true);
                }
            }
        >
            {kind.icon()}
        </button>
    }
    .into_any()
}

fn setup_button(sh: Shell, tab: Tab) -> AnyView {
    let sh_class = sh.clone();
    let sh_click = sh.clone();
    view! {
        <button
            class=move || {
                let sh = sh_class.clone();
                if sh.view.get() == tab && sh.deep.get().is_none() {
                    "nav on"
                } else {
                    "nav"
                }
            }
            data-tip=move || tab.name()
            on:click=move |_| {
                let sh = sh_click.clone();
                sh.deep.set(None);
                sh.view.set(tab);
            }
        >
            {tab_icon(tab)}
        </button>
    }
    .into_any()
}

/// One icon per tab, so a place can be told apart at a glance rather than by
/// reading its label.
fn tab_icon(tab: Tab) -> AnyView {
    use crate::icons::{
        IconBook, IconDefinitions, IconIdeas, IconMap, IconPencil, IconSettings, IconThink,
    };
    match tab {
        Tab::Notes => view! { <IconPencil attr:class="nav-icon" /> }.into_any(),
        Tab::Chat => view! { <IconThink attr:class="nav-icon" /> }.into_any(),
        Tab::Map => view! { <IconMap attr:class="nav-icon" /> }.into_any(),
        Tab::Ideas => view! { <IconIdeas attr:class="nav-icon" /> }.into_any(),
        Tab::Definitions => view! { <IconDefinitions attr:class="nav-icon" /> }.into_any(),
        Tab::Outputs => view! { <IconBook attr:class="nav-icon" /> }.into_any(),
        Tab::Settings => view! { <IconSettings attr:class="nav-icon" /> }.into_any(),
    }
}

/// Classic: the places as Obsidian's ribbon, a column of icons down the left
/// edge rather than a group in the top bar.
#[component]
pub(super) fn Ribbon(sh: Shell) -> impl IntoView {
    let sh_model = sh.clone();
    let sh_places = sh.clone();
    let sh_review = sh.clone();
    let sh_bins = sh.clone();
    let sh_setup = sh.clone();

    view! {
        <nav class="ribbon">
            // The model picker: the brain leads, and a divider keeps it apart
            // from the places.
            <button
                class=move || {
                    let sh = sh_model.clone();
                    if sh.show_models.get() { "ribbon-btn on" } else { "ribbon-btn" }
                }
                data-tip=move || {
                    let sh = sh_model.clone();
                    match sh.provider.get() {
                        Some(p) => format!("Which model is answering — {}", model_name(&p.model)),
                        None => "Nothing to talk to yet — pick a model".to_string(),
                    }
                }
                on:click=move |_| {
                    let sh = sh_model.clone();
                    sh.show_models.update(|open| *open = !*open);
                }
            >
                {move || {
                    let sh = sh_model.clone();
                    let Some(p) = sh.provider.get() else {
                        return view! { <IconBrain /> }.into_any();
                    };
                    match side_of(&p.kind) {
                        Source::Mcp => view! { <IconPlug /> }.into_any(),
                        Source::Cloud => view! { <IconCloud /> }.into_any(),
                        Source::Local | Source::Server => view! { <IconComputer /> }.into_any(),
                    }
                }}
            </button>
            <span class="ribbon-divider" aria-hidden="true"></span>
            {move || {
                let sh = sh_places.clone();
                RIBBON_PLACES
                    .into_iter()
                    .map(|kind| ribbon_place(sh.clone(), kind))
                    .collect::<Vec<_>>()
            }}
            // Import, export and settings too: in this layout the top bar keeps
            // only the name, the model and the window.
            <span class="ribbon-foot">{transfer_buttons(sh.clone())}</span>
            <span class="ribbon-divider" aria-hidden="true"></span>
            <button
                class="ribbon-btn place-btn"
                data-tip="Review — possible repeats and contradictions"
                on:click=move |_| {
                    let sh = sh_review.clone();
                    sh.show_review.set(true);
                }
            >
                <IconReview />
                {move || {
                    let sh = sh_review.clone();
                    (sh.review_count.get() > 0).then(|| view! {
                        <span class="review-badge">{sh.review_count.get()}</span>
                    })
                }}
            </button>
            {move || {
                let sh = sh_bins.clone();
                BINS
                    .into_iter()
                    .map(|kind| ribbon_bin(sh.clone(), kind))
                    .collect::<Vec<_>>()
            }}
            <span class="ribbon-divider" aria-hidden="true"></span>
            {move || {
                let sh = sh_setup.clone();
                SETUP
                    .into_iter()
                    .map(|tab| ribbon_setup(sh.clone(), tab))
                    .collect::<Vec<_>>()
            }}
        </nav>
    }
}

fn ribbon_place(sh: Shell, kind: Place) -> AnyView {
    let sh_class = sh.clone();
    let sh_down = sh.clone();
    let sh_click = sh.clone();
    view! {
        <button
            class=move || {
                let sh = sh_class.clone();
                if sh.is_place_shown(kind) {
                    "ribbon-btn place-btn on"
                } else {
                    "ribbon-btn place-btn"
                }
            }
            data-place=kind.slug()
            data-tip=format!("{} — drag onto a side panel to keep it there", kind.name())
            on:pointerdown=move |ev: web_sys::PointerEvent| {
                let sh = sh_down.clone();
                sh.panel_button_down(kind, ev);
            }
            on:click=move |_| {
                let sh = sh_click.clone();
                sh.panel_button_click(kind);
            }
        >
            {kind.icon()}
        </button>
    }
    .into_any()
}

fn ribbon_bin(sh: Shell, kind: Place) -> AnyView {
    let sh_class = sh.clone();
    let sh_down = sh.clone();
    let sh_click = sh.clone();
    view! {
        <button
            class=move || {
                let sh = sh_class.clone();
                if sh.bin_docked(kind) { "ribbon-btn place-btn on" } else { "ribbon-btn place-btn" }
            }
            data-place=kind.slug()
            data-tip=format!("{} — drag onto a side panel to keep it there", kind.name())
            on:pointerdown=move |ev: web_sys::PointerEvent| {
                let sh = sh_down.clone();
                sh.panel_button_down(kind, ev);
            }
            on:click=move |_| {
                let sh = sh_click.clone();
                sh.panel_button_click(kind);
            }
        >
            {kind.icon()}
        </button>
    }
    .into_any()
}

fn ribbon_setup(sh: Shell, tab: Tab) -> AnyView {
    let sh_class = sh.clone();
    let sh_click = sh.clone();
    view! {
        <button
            class=move || {
                let sh = sh_class.clone();
                if sh.view.get() == tab && sh.deep.get().is_none() {
                    "ribbon-btn on"
                } else {
                    "ribbon-btn"
                }
            }
            data-tip=move || tab.name()
            on:click=move |_| {
                let sh = sh_click.clone();
                // Away from the main screen, the first click only brings you
                // back to it.
                if sh.deep.get_untracked().is_some() || sh.expanded.get_untracked().is_some() {
                    sh.deep.set(None);
                    sh.expanded.set(None);
                    sh.view.set(Tab::Chat);
                    return;
                }
                let next = if sh.view.get_untracked() == tab { Tab::Chat } else { tab };
                sh.view.set(next);
            }
        >
            {tab_icon(tab)}
        </button>
    }
    .into_any()
}

/// The dollar button, which opens the credit sheet.
fn credit_button(sh: Shell, class: &'static str) -> AnyView {
    let sh_tip = sh.clone();
    let sh_hover = sh.clone();
    let sh_click = sh.clone();
    view! {
        <button
            class=class
            data-tip=move || {
                let sh = sh_tip.clone();
                match sh.credits.get() {
                    Some(c) => match c.total {
                        None => format!("{} credit spent", dollars(c.used)),
                        Some(total) => {
                            format!("{} of {} credit spent", dollars(c.used), dollars(total))
                        }
                    },
                    None => "Credit usage — read from an OpenRouter key".to_string(),
                }
            }
            on:pointerenter=move |_| {
                let sh = sh_hover.clone();
                if crate::local::now_ms() - sh.credits_read.get_value() > 60_000.0 {
                    sh.read_credits();
                }
            }
            on:click=move |_| {
                let sh = sh_click.clone();
                if sh.credits.get_untracked().is_some() {
                    sh.show_credits.set(true);
                } else {
                    sh.set_error("No credit to show — usage is read from an OpenRouter key.");
                }
            }
        >
            <IconDollar />
        </button>
    }
    .into_any()
}

#[component]
pub(super) fn StatusBar(sh: Shell) -> impl IntoView {
    let sh_toggle = sh.clone();
    let sh_activity = sh.clone();
    let sh_wire = sh.clone();
    let sh_run = sh.clone();
    let sh_cost = sh.clone();
    let sh_trouble = sh.clone();
    let sh_error = sh.clone();
    let version = env!("CARGO_PKG_VERSION");

    view! {
        <div class="statusbar">
            <button
                class="status-toggle"
                on:click=move |_| {
                    let sh = sh_toggle.clone();
                    let next = sh.layout.get_untracked().next();
                    leptos::task::spawn_local(async move { sh.set_layout_mode(next).await });
                }
                data-tip=move || {
                    let sh = sh_toggle.clone();
                    match sh.layout.get() {
                        Layout::Simple => "One place at a time. Switch to everything at once.",
                        Layout::Advanced => {
                            "Everything at once. Switch to the classic, Obsidian-like look."
                        }
                        Layout::Classic => {
                            "Everything at once, Obsidian-style. Switch to one place at a time."
                        }
                    }
                }
            >
                {move || {
                    let sh = sh_toggle.clone();
                    sh.layout.get().name()
                }}
            </button>
            {move || {
                let sh = sh_activity.clone();
                sh.provider.get().is_some().then(|| view! {
                    <Vitals embedded=false only="activity".to_string() />
                })
            }}
            <button
                class=move || {
                    let sh = sh_wire.clone();
                    if sh.wire_flash.get() { "status-icon flashing" } else { "status-icon" }
                }
                data-tip=move || {
                    let sh = sh_wire.clone();
                    match sh.read_trouble.get() {
                        Some(trouble) => Shell::trouble_line(&trouble),
                        None => "Debug log — what the model is sending back".to_string(),
                    }
                }
                on:click=move |_| {
                    let sh = sh_wire.clone();
                    sh.open_wire();
                }
            >
                <IconPulse />
            </button>
            {credit_button(sh.clone(), "status-icon")}
            {move || {
                let sh = sh_run.clone();
                sh.provider.get().map(|p| {
                    let sh = sh.clone();
                    view! {
                        <Vitals
                            only="run".to_string()
                            embedded=p.kind == "embedded"
                            on_changed=cb(move |()| {
                                let sh = sh.clone();
                                leptos::task::spawn_local(async move {
                                    sh.recheck().await;
                                });
                            })
                        />
                    }
                })
            }}
            {move || {
                let sh = sh_cost.clone();
                sh.read_cost_line().map(|cost| view! {
                    <span
                        class="read-cost"
                        data-tip="What the last read cost, as the provider reported it"
                    >
                        "last read " {cost}
                    </span>
                })
            }}
            <span class="spacer"></span>
            {move || {
                let sh = sh_trouble.clone();
                sh.read_trouble.get().map(|trouble| {
                    let sh = sh.clone();
                    view! {
                        <button
                            class="status-error read-trouble"
                            data-tip="Open the debug log"
                            on:click=move |_| {
                                let sh = sh.clone();
                                sh.open_wire();
                            }
                        >
                            {Shell::trouble_line(&trouble)}
                        </button>
                    }
                })
            }}
            {move || {
                let sh = sh_error.clone();
                sh.error.get().map(|error| {
                    let stuck = reasoning_refusal(&error);
                    let sh_retry = sh.clone();
                    view! {
                        <span class="status-error" style="color: var(--danger)">
                            {if stuck { reasoning_refused().to_string() } else { error.clone() }}
                            {stuck.then(|| {
                                let sh = sh_retry.clone();
                                view! {
                                    <button
                                        class="status-icon"
                                        on:click=move |_| {
                                            let sh = sh.clone();
                                            leptos::task::spawn_local(async move {
                                                sh.retry_with_reasoning().await;
                                            });
                                        }
                                    >
                                        {move || {
                                            let sh = sh.clone();
                                            if sh.failed.get_value().is_some() {
                                                "Turn reasoning on and send again"
                                            } else {
                                                "Turn reasoning on"
                                            }
                                        }}
                                    </button>
                                }
                            })}
                        </span>
                    }
                })
            }}
            <span class="app-version">
                "v" {version}
                // The window says which interface is drawing it. The React one
                // and this one look alike when the whole app is on screen, and
                // the tag is how a look at the status bar settles it.
                <span class="dev-tag" title="Drawn by the Rust interface">
                    "Rust"
                </span>
            </span>
        </div>
    }
}
