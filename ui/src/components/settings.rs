//! Settings, sorted by the question you arrive with. Was `Settings.tsx`.
//!
//! One list of categories on the left, one pane at a time on the right. Every
//! setting is a row: its name and a brief description on the left, its control
//! on the right — a switch for anything that is simply on or off, a small
//! segmented choice where there are a few answers. The control never carries
//! the label, so the eye reads down one edge for names and one edge for
//! switches.

use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};

use crate::components::category_manager::CategoryManager;
use crate::components::engine::Engine;
use crate::components::import_batches::ImportBatches;
use crate::components::kit::{ArmedButton, Confirm, Mark, Section};
use crate::icons::IconTrash;
use crate::on_bus;
use crate::shared::categories::{take_category_manager_request, OPEN_CATEGORY_MANAGER};
use crate::shared::downloads::is_cancelled;
use crate::shared::hooks::use_no_wheel;
use crate::shared::i18n::t;
use crate::shared::imports::{learn_document, remember_import};
use crate::shared::note_questions;
use crate::shared::settings::{
    apply_accent, apply_ai_tint, apply_markers, apply_theme, apply_ui_scale, embedded_status, get_settings,
    install_voice, reset_presets, reextract_all, save_settings, set_transcripts_dir,
    transcripts_dir, voice_list, Download, EmbeddedStatus, Settings as S, VoiceEntry, ACCENTS,
    ANSWER_STYLES, LANGUAGES, OUTPUT_FORMATS, SERVER_DOWNLOAD, VOICE_DOWNLOAD,
};
use crate::shared::small::{
    categories_in_rows, download_speech_model, set_categories_in_rows, speech_model_status,
    DownloadProgress, SpeechModelStatus, RAIL_CAT_CHANGED, SPEECH_DOWNLOAD,
};
use crate::tauri::{listen_scoped, pick_paths};

const THEMES: [(&str, &str); 10] = [
    ("auto", "System"),
    ("dark", "Dark"),
    ("ember", "Ember"),
    ("ink", "Ink"),
    ("purpura", "Purpura"),
    ("volcanic", "Volcanic rock"),
    ("slate", "Slate"),
    ("conifer", "Coniferous forest"),
    ("light", "Light"),
    ("paper", "Paper"),
];

const STANCES: [(&str, &str); 4] = [
    ("neutral", "Default"),
    ("challenge", "Push back"),
    // Renamed in the interface only. The stored value stays "organize" — it is
    // in everyone's settings file already.
    ("organize", "Lay it out"),
    ("connect", "Connect"),
];

const QUIET_MINUTES: [(f64, &str); 4] = [(10.0, "10 min"), (30.0, "30 min"), (60.0, "1 hr"), (120.0, "2 hr")];

const RECENT_COUNTS: [(f64, &str); 5] =
    [(0.0, "Off"), (5.0, "5"), (8.0, "8"), (15.0, "15"), (25.0, "25")];

/// How many conversations show under each note. "All" is stored as a number no
/// note will reach.
const CONVS_PER_NOTE: [(f64, &str); 5] =
    [(0.0, "Off"), (2.0, "2"), (4.0, "4"), (8.0, "8"), (1000.0, "All")];

/// The questions the pane is sorted by.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Conversation,
    Appearance,
    Layout,
    Voice,
    Engine,
    Make,
    Categories,
    Files,
    General,
    About,
}

impl Category {
    /// Core first: how the model answers, then how the app looks and is laid
    /// out, then voice, then what runs the model, then what the app writes and
    /// reads in, then the odds and ends, then the standing note on AI.
    const ALL: [Category; 10] = [
        Category::Conversation,
        Category::Appearance,
        Category::Layout,
        Category::Voice,
        Category::Engine,
        Category::Make,
        Category::Categories,
        Category::Files,
        Category::General,
        Category::About,
    ];

    fn title(self) -> &'static str {
        match self {
            Category::Conversation => "Conversation",
            Category::Appearance => "Appearance",
            Category::Layout => "Layout",
            Category::Voice => "Voice & dictation",
            Category::Engine => "Engine",
            Category::Make => "Make",
            Category::Categories => "Categories",
            Category::Files => "Files & import",
            Category::General => "General",
            Category::About => "How this app uses AI",
        }
    }

    fn blurb(self) -> &'static str {
        match self {
            Category::Conversation => {
                "How the model answers, when a conversation ends, and how notes are named."
            }
            Category::Appearance => "Colours and size.",
            Category::Layout => "The conversations rail and the map.",
            Category::Voice => "Replies read aloud, and speech typed for you.",
            Category::Engine => "What runs a model on this computer.",
            Category::Make => {
                "Buttons on the Create new page of Outputs. Each sends its instruction to the model with the current folder."
            }
            Category::Categories => {
                "What your talks are filed under. The model only files a talk under one of these."
            }
            Category::Files => "Where transcripts are saved, and documents brought in.",
            Category::General => "The helper, hints, and diagnostics.",
            Category::About => "What the model does, and what leaves this computer.",
        }
    }
}

/// Change a setting on screen without writing it yet — for the boxes that save
/// on leaving rather than on every keystroke.
fn edit(s: RwSignal<Option<S>>, f: impl FnOnce(&mut S)) {
    if let Some(mut next) = s.get_untracked() {
        f(&mut next);
        s.set(Some(next));
    }
}

/// Write the settings as they stand.
fn save(s: RwSignal<Option<S>>, error: RwSignal<Option<String>>) {
    let Some(next) = s.get_untracked() else { return };
    leptos::task::spawn_local(async move {
        if let Err(e) = save_settings(&next).await {
            let _ = error.try_set(Some(e));
        }
    });
}

/// The one write path for a setting: change it, show it, save it.
fn update(s: RwSignal<Option<S>>, error: RwSignal<Option<String>>, f: impl FnOnce(&mut S)) {
    edit(s, f);
    save(s, error);
}

/// One field of the settings being edited, read reactively — a pane is drawn
/// once, so nothing inside it may hold a copy of a value that later changes.
fn field<T: Clone + PartialEq + Send + Sync + Default + 'static>(
    s: RwSignal<Option<S>>,
    pick: fn(&S) -> T,
) -> Signal<T> {
    Signal::derive(move || s.with(|st| st.as_ref().map(pick).unwrap_or_default()))
}

/// A number as the page says it: "100", not "100.0".
fn num(v: f64) -> String {
    if v.fract() == 0.0 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

/// A part of a whole as a whole percentage, for a download under way.
fn percent(received: f64, total: f64) -> String {
    format!("{}%", (received / if total > 0.0 { total } else { 1.0 } * 100.0).round())
}

fn voice_label(s: RwSignal<Option<S>>) -> String {
    s.with(|st| {
        let Some(x) = st else { return String::new() };
        if x.call_mode {
            "Call mode".to_string()
        } else if x.voice == "off" {
            "Silent".to_string()
        } else if x.voice == "neural" {
            "Downloaded".to_string()
        } else {
            "System".to_string()
        }
    })
}

/// The one line under a section's name, where a glance at it says something
/// the name does not.
fn summary(
    category: Category,
    s: RwSignal<Option<S>>,
    server: RwSignal<Option<EmbeddedStatus>>,
    importing: RwSignal<bool>,
) -> Option<String> {
    match category {
        Category::Conversation => s.with(|st| {
            let stance = st.as_ref()?.chat_stance.clone();
            STANCES.iter().find(|(v, _)| *v == stance).map(|(_, l)| (*l).to_string())
        }),
        Category::Appearance => s.with(|st| {
            let theme = st.as_ref()?.theme.clone();
            THEMES.iter().find(|(v, _)| *v == theme).map(|(_, l)| (*l).to_string())
        }),
        Category::Voice => Some(voice_label(s)),
        Category::Engine => server.with(|sv| {
            sv.as_ref().map(|x| {
                if x.server_ready {
                    x.server_build.clone().unwrap_or_else(|| "Installed".to_string())
                } else {
                    "Not installed".to_string()
                }
            })
        }),
        Category::Make => s.with(|st| {
            let n = st.as_ref()?.presets.len();
            Some(format!("{n} button{}", if n == 1 { "" } else { "s" }))
        }),
        Category::Files => importing.get().then(|| "Importing…".to_string()),
        _ => None,
    }
}

/// A recorded sample for a voice, so it can be heard before it is downloaded.
///
/// `Audio` is not among the element types this crate is built against, so the
/// element is made by name and driven through `Element`; every listener is a
/// once-closure, so nothing is left behind after it has played.
fn play_sample(id: &str, done: Callback<()>) {
    let Ok(el) = document().create_element("audio") else { return };
    let _ = el.set_attribute("src", &format!("/voices/{id}.wav"));
    let target: &web_sys::EventTarget = el.unchecked_ref();
    let ended = Closure::once_into_js(move |_: JsValue| done.run(()));
    let _ = target.add_event_listener_with_callback("ended", ended.unchecked_ref());
    let _ = target.add_event_listener_with_callback("error", ended.unchecked_ref());
    let Ok(play) = js_sys::Reflect::get(&el, &JsValue::from_str("play")) else { return };
    let Some(play) = play.dyn_ref::<js_sys::Function>() else { return };
    let Ok(started) = play.call0(&el) else { return };
    // A refused play (no gesture, no such file) says so by rejecting, and the
    // button must stop claiming to be playing.
    let Ok(catch) = js_sys::Reflect::get(&started, &JsValue::from_str("catch")) else { return };
    let Some(catch) = catch.dyn_ref::<js_sys::Function>() else { return };
    let failed = Closure::once_into_js(move |_: JsValue| done.run(()));
    let _ = catch.call1(&started, &failed);
}

#[component]
pub fn Settings() -> impl IntoView {
    let scale_ref = use_no_wheel();
    let silence_ref = use_no_wheel();
    let s = RwSignal::new(None::<S>);
    let dir = RwSignal::new(String::new());
    let offer_redigest = RwSignal::new(None::<String>);
    let redigesting = RwSignal::new(false);
    let redigest_note = RwSignal::new(None::<String>);
    let dir_error = RwSignal::new(String::new());
    // The rail's category picker sends the person here for New and Edit. Each
    // request opens the table fresh, so Edit never finds a stale add row.
    let category = RwSignal::new(Category::Conversation);
    let cat_open = RwSignal::new((false, 0u32));
    let open_categories = move |adding: bool| {
        let _ = category.try_set(Category::Categories);
        let _ = cat_open.try_update(|o| {
            o.0 = adding;
            o.1 += 1;
        });
    };
    // A request made before this pane mounted — the usual case, since the app
    // switches here in answer to it.
    if let Some(adding) = take_category_manager_request() {
        open_categories(adding);
    }
    on_bus!(OPEN_CATEGORY_MANAGER, move |adding: bool| {
        take_category_manager_request();
        open_categories(adding);
    });
    // A document being read in from the Import page, and how it went.
    let importing = RwSignal::new(false);
    let import_note = RwSignal::new(None::<String>);
    // Whether the rail draws a category as a word or a dot.
    let cat_in_rows = RwSignal::new(categories_in_rows());
    on_bus!(RAIL_CAT_CHANGED, move |()| {
        let _ = cat_in_rows.try_set(categories_in_rows());
    });

    let speech = RwSignal::new(None::<SpeechModelStatus>);
    let voices = RwSignal::new(None::<Vec<VoiceEntry>>);
    // The voice being downloaded right now, so its own row can say so.
    let busy_voice = RwSignal::new(None::<String>);
    // The voice whose sample is playing, so its button can say so.
    let previewing = RwSignal::new(None::<String>);
    let server = RwSignal::new(None::<EmbeddedStatus>);
    let fetching = RwSignal::new(None::<Download>);
    let downloading = RwSignal::new(None::<DownloadProgress>);
    let error = RwSignal::new(None::<String>);

    // Everything this pane needs, asked for once and filled in as it arrives.
    // The server and voice downloads share one progress slot: they both say
    // how far along the thing being fetched is.
    leptos::task::spawn_local(async move {
        if let Ok(v) = get_settings().await {
            let _ = s.try_set(Some(v));
        }
        if let Ok(d) = transcripts_dir().await {
            let _ = dir.try_set(d);
        }
        if let Ok(x) = speech_model_status().await {
            let _ = speech.try_set(Some(x));
        }
        if let Ok(v) = voice_list().await {
            let _ = voices.try_set(Some(v));
        }
        if let Ok(v) = embedded_status().await {
            let _ = server.try_set(Some(v));
        }
    });
    listen_scoped::<DownloadProgress>(SPEECH_DOWNLOAD, move |p| {
        let _ = downloading.try_set(Some(p));
    });
    listen_scoped::<Download>(SERVER_DOWNLOAD, move |p| {
        let _ = fetching.try_set(Some(p));
    });
    listen_scoped::<Download>(VOICE_DOWNLOAD, move |p| {
        let _ = fetching.try_set(Some(p));
    });

    // Ask the OS for a folder, and only keep it if it can actually be used.
    let move_transcripts = move |path: String| {
        leptos::task::spawn_local(async move {
            match set_transcripts_dir(&path).await {
                Ok(d) => {
                    let _ = dir.try_set(d);
                }
                Err(e) => {
                    let _ = dir_error.try_set(e);
                }
            }
        });
    };
    let choose_dir = move |_| {
        let start = dir.get_untracked();
        leptos::task::spawn_local(async move {
            let _ = dir_error.try_set(String::new());
            let picked = pick_paths(json!({
                "directory": true,
                "multiple": false,
                "defaultPath": start,
            }))
            .await;
            let Some(path) = picked.into_iter().next() else { return };
            match set_transcripts_dir(&path).await {
                Ok(d) => {
                    let _ = dir.try_set(d);
                }
                Err(e) => {
                    let _ = dir_error.try_set(e);
                }
            }
        });
    };
    let use_default_dir = move |_| {
        dir_error.set(String::new());
        move_transcripts(String::new());
    };

    // Add a finished document to the current folder and read the ideas back
    // out. PDFs go through a model that accepts documents, and the backend
    // says so plainly when this one cannot.
    let import_document = move |_| {
        leptos::task::spawn_local(async move {
            let _ = import_note.try_set(None);
            let picked = pick_paths(json!({
                "multiple": false,
                "title": "Choose a document to read",
                "filters": [{
                    "name": "Documents",
                    "extensions": ["md", "markdown", "txt", "text", "rst", "org", "pdf"],
                }],
            }))
            .await;
            let Some(path) = picked.into_iter().next() else { return };
            let _ = importing.try_set(true);
            let name = path.rsplit(['\\', '/']).next().unwrap_or("a document").to_string();
            let outcome = match learn_document(&path).await {
                Ok(id) => {
                    remember_import(&name, vec![id]);
                    "Imported. It waits in this folder's conversations until you press Read.".to_string()
                }
                Err(e) => e,
            };
            let _ = import_note.try_set(Some(outcome));
            let _ = importing.try_set(false);
        });
    };

    // Kept as signals so the panes below are drawn once and read them later.
    let theme = field(s, |x| x.theme.clone());
    let language = field(s, |x| x.language.clone());
    let chat_stance = field(s, |x| x.chat_stance.clone());
    let answer_styles = field(s, |x| x.answer_styles.clone());
    let recall = field(s, |x| x.recall);
    let auto_file = field(s, |x| x.auto_file);
    let idle_minutes = field(s, |x| x.idle_minutes);
    let accent = field(s, |x| x.accent.clone());
    let ai_tint = field(s, |x| x.ai_tint_kept);
    // Drawn unless switched off, so a page still loading does not read as off.
    let markers = Signal::derive(move || s.with(|st| st.as_ref().map_or(true, |x| x.show_markers)));
    let ui_scale = field(s, |x| x.ui_scale);
    let layout = field(s, |x| x.layout.clone());
    let advanced_swap = field(s, |x| x.advanced_swap);
    let rail_recent_count = field(s, |x| x.rail_recent_count);
    let rail_convs_per_note = field(s, |x| x.rail_convs_per_note);
    let map_lock_nodes = field(s, |x| x.map_lock_nodes);
    let voice = field(s, |x| x.voice.clone());
    let voice_id = field(s, |x| x.voice_id.clone());
    let call_mode = field(s, |x| x.call_mode);
    let call_silence = field(s, |x| x.call_silence_seconds);
    let presets = field(s, |x| x.presets.clone());
    let show_explanations = field(s, |x| x.show_explanations);
    let quick_tune = field(s, |x| x.quick_tune);
    let show_timing = field(s, |x| x.show_timing);
    let digest_talks = field(s, |x| x.digest_talks);
    // The helper is on unless switched off, so a settings file from before it
    // existed keeps him.
    let helper = Signal::derive(move || s.with(|st| st.as_ref().map_or(true, |x| x.helper)));
    let helper_asks_first =
        Signal::derive(move || s.with(|st| st.as_ref().map_or(true, |x| x.helper_asks_first)));
    let crash_notice =
        Signal::derive(move || s.with(|st| st.as_ref().map_or(true, |x| x.show_crash_notice)));
    let auto_title = Signal::derive(move || s.with(|st| st.as_ref().map_or(true, |x| x.auto_title)));

    view! {
        <Show when=move || s.with(Option::is_some) fallback=|| view! { <div class="pane-inner"></div> }>
            <div class="pane-inner settings-wrap">
                <nav class="settings-nav" aria-label="Settings sections">
                    <div class="settings-nav-head">"Settings"</div>
                    <For each=|| Category::ALL key=|c| *c as u8 let:c>
                        {
                            let on = Signal::derive(move || category.get() == c);
                            view! {
                                <button
                                    class=move || if on.get() { "settings-cat on" } else { "settings-cat" }
                                    aria-current=move || on.get().then_some("true")
                                    on:click=move |_| category.set(c)
                                >
                                    <span class="settings-cat-title">{c.title()}</span>
                                    {move || {
                                        summary(c, s, server, importing)
                                            .map(|t| view! { <span class="settings-cat-summary">{t}</span> })
                                    }}
                                </button>
                            }
                        }
                    </For>
                </nav>

                <div class="settings-pane">
                    <header class="settings-pane-head">
                        <h1>{move || category.get().title()}</h1>
                        <p>{move || category.get().blurb()}</p>
                    </header>
                    {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

                    <Show when=move || category.get() == Category::Conversation>
                        <SetRow
                            name="Language"
                            desc="What the model replies in and what new notes and ideas are written in. Past ideas are not rewritten."
                        >
                            <Seg
                                value=language
                                options=Signal::derive(|| {
                                    LANGUAGES
                                        .iter()
                                        .map(|(v, l)| SegOption::new(*v, *l))
                                        .collect::<Vec<_>>()
                                })
                                on_change=Callback::new(move |v: String| {
                                    // Nothing already read gets rewritten on its
                                    // own — the switch changes what happens from
                                    // here forward, and whether to go back and
                                    // redo the rest is a real question, not a
                                    // side effect of picking a language.
                                    let was = language.get_untracked();
                                    update(s, error, |st| st.language = v.clone());
                                    if v != was {
                                        let label = LANGUAGES
                                            .iter()
                                            .find(|(k, _)| *k == v)
                                            .map(|(_, l)| (*l).to_string())
                                            .unwrap_or_default();
                                        offer_redigest.set(Some(label));
                                    }
                                })
                            />
                        </SetRow>

                        <Section>"Replies"</Section>
                        <SetRow
                            name="Stance"
                            desc="Push back: looks for the weak spot in what you said. Lay it out: sorts and clarifies without arguing. Connect: says how it relates to other things you've said. Default: just answers."
                        >
                            <Seg
                                value=chat_stance
                                options=Signal::derive(|| {
                                    STANCES.iter().map(|(v, l)| SegOption::new(*v, *l)).collect::<Vec<_>>()
                                })
                                on_change=Callback::new(move |v: String| {
                                    update(s, error, |st| st.chat_stance = v)
                                })
                            />
                        </SetRow>
                        <SetRow
                            name="Also"
                            desc="Extra instructions on top of the stance. Each is a fixed line of text sent to the model."
                        >
                            <div class="choice wrap">
                                <For each=|| ANSWER_STYLES key=|st| st.0 let:st>
                                    {
                                        let (id, label, hint) = st;
                                        let mine = Signal::derive(move || {
                                            answer_styles.get().iter().any(|x| x == id)
                                        });
                                        view! {
                                            <button
                                                type="button"
                                                class=move || {
                                                    if mine.get() { "choice-btn on" } else { "choice-btn" }
                                                }
                                                data-tip=hint
                                                aria-pressed=move || mine.get().to_string()
                                                on:click=move |_| {
                                                    let on = mine.get_untracked();
                                                    update(s, error, |settings| {
                                                        if on {
                                                            settings.answer_styles.retain(|x| x != id);
                                                        } else {
                                                            settings.answer_styles.push(id.to_string());
                                                        }
                                                    });
                                                }
                                            >
                                                {label}
                                            </button>
                                        }
                                    }
                                </For>
                            </div>
                        </SetRow>
                        <SwitchRow
                            name="Recall earlier ideas"
                            desc="Sends the titles of your closest recorded ideas with each message, so replies can link to them. Only titles, never quotes or transcripts."
                            on=recall
                            on_change=Callback::new(move |v| update(s, error, |st| st.recall = v))
                        />

                        <Section>"Ending"</Section>
                        <SwitchRow
                            name="File when quiet"
                            desc="Make note always files a conversation. With this on, it also files itself after a stretch of silence."
                            on=auto_file
                            on_change=Callback::new(move |v| update(s, error, |st| st.auto_file = v))
                        />
                        <Show when=move || auto_file.get()>
                            <SetRow name="Quiet for">
                                <Seg
                                    value=Signal::derive(move || num(idle_minutes.get()))
                                    options=Signal::derive(|| {
                                        QUIET_MINUTES
                                            .iter()
                                            .map(|(v, l)| SegOption::new(num(*v), *l))
                                            .collect::<Vec<_>>()
                                    })
                                    on_change=Callback::new(move |v: String| {
                                        let minutes = v.parse::<f64>().unwrap_or(30.0);
                                        update(s, error, move |st| st.idle_minutes = minutes)
                                    })
                                />
                            </SetRow>
                        </Show>

                        <Section>"Notes"</Section>
                        <SwitchRow
                            name=t("settings_auto_title")
                            desc=t("settings_auto_title_desc")
                            on=auto_title
                            on_change=Callback::new(move |v| update(s, error, |st| st.auto_title = v))
                        />
                        <NoteQuestions />
                    </Show>

                    <Show when=move || category.get() == Category::Appearance>
                        <SetRow name="Theme" desc="System follows your computer's light or dark setting.">
                            <Seg
                                value=theme
                                options=Signal::derive(|| {
                                    THEMES.iter().map(|(v, l)| SegOption::new(*v, *l)).collect::<Vec<_>>()
                                })
                                on_change=Callback::new(move |v: String| {
                                    apply_theme(&v);
                                    update(s, error, move |st| st.theme = v)
                                })
                            />
                        </SetRow>
                        <SetRow name="Accent" desc="The highlight colour for links, selections and the current model.">
                            <div class="row accent-row">
                                <For each=|| ACCENTS key=|a| a.0 let:a>
                                    {
                                        let (id, label, hex) = a;
                                        let chosen = Signal::derive(move || accent.get() == id);
                                        view! {
                                            <button
                                                class=move || {
                                                    if chosen.get() { "accent-swatch on" } else { "accent-swatch" }
                                                }
                                                data-tip=label
                                                aria-label=label
                                                style=if hex.is_empty() {
                                                    None
                                                } else {
                                                    Some(format!("--swatch: {hex}"))
                                                }
                                                on:click=move |_| {
                                                    apply_accent(id);
                                                    update(s, error, move |st| st.accent = id.to_string());
                                                }
                                            ></button>
                                        }
                                    }
                                </For>
                            </div>
                        </SetRow>
                        <SwitchRow
                            name=t("settings_ai_tint")
                            desc=t("settings_ai_tint_desc")
                            on=ai_tint
                            on_change=Callback::new(move |v| {
                                apply_ai_tint(v);
                                update(s, error, move |st| st.ai_tint_kept = v)
                            })
                        />
                        <SwitchRow
                            name=t("settings_markers")
                            desc=t("settings_markers_desc")
                            on=markers
                            on_change=Callback::new(move |v| {
                                apply_markers(v);
                                update(s, error, move |st| st.show_markers = v)
                            })
                        />
                        <SetRow name="Interface size" desc="Scales text and controls together. Applies when you let go.">
                            <div class="row scale-row">
                                <input
                                    node_ref=scale_ref
                                    type="range"
                                    class="scale-slider"
                                    min="70"
                                    max="130"
                                    step="5"
                                    prop:value=move || num(ui_scale.get())
                                    // The number moves with the hand; the
                                    // interface does not. Rescaling the whole app
                                    // on every step of the drag moves the slider
                                    // out from under the cursor as you use it,
                                    // which makes the setting fight the person
                                    // changing it.
                                    on:input=move |e| {
                                        let v = event_target_value(&e).parse::<f64>().unwrap_or(100.0);
                                        edit(s, move |st| st.ui_scale = v);
                                    }
                                    on:mouseup=move |_| {
                                        let v = ui_scale.get_untracked();
                                        apply_ui_scale(v);
                                        save(s, error);
                                    }
                                    on:keyup=move |_| {
                                        let v = ui_scale.get_untracked();
                                        apply_ui_scale(v);
                                        save(s, error);
                                    }
                                />
                                <span class="scale-value">{move || format!("{}%", num(ui_scale.get()))}</span>
                                <Show when=move || ui_scale.get() != 100.0>
                                    <button
                                        class="btn"
                                        on:click=move |_| {
                                            apply_ui_scale(100.0);
                                            update(s, error, |st| st.ui_scale = 100.0);
                                        }
                                    >
                                        "Reset"
                                    </button>
                                </Show>
                            </div>
                        </SetRow>
                    </Show>

                    <Show when=move || category.get() == Category::Layout>
                        <Section>"Conversations rail"</Section>
                        // Nothing to choose in Simple, which has no side panels.
                        <Show when=move || layout.get() != "simple">
                            <SetRow name="Side" desc="Which side the rail sits on in the Tryptich layout. Outputs takes the other.">
                                <Seg
                                    value=Signal::derive(move || advanced_swap.get().to_string())
                                    options=Signal::derive(|| {
                                        vec![
                                            SegOption::new("true", "Left"),
                                            SegOption::new("false", "Right"),
                                        ]
                                    })
                                    on_change=Callback::new(move |v: String| {
                                        let left = v == "true";
                                        update(s, error, move |st| st.advanced_swap = left)
                                    })
                                />
                            </SetRow>
                        </Show>
                        <SetRow name="Recently opened" desc="How many recent conversations to list at the top of the rail.">
                            <Seg
                                value=Signal::derive(move || num(rail_recent_count.get()))
                                options=Signal::derive(|| {
                                    RECENT_COUNTS
                                        .iter()
                                        .map(|(v, l)| SegOption::new(num(*v), *l))
                                        .collect::<Vec<_>>()
                                })
                                on_change=Callback::new(move |v: String| {
                                    let count = v.parse::<f64>().unwrap_or(8.0);
                                    update(s, error, move |st| st.rail_recent_count = count)
                                })
                            />
                        </SetRow>
                        <SetRow name="Conversations under a note" desc="How many show under each note before “more”.">
                            <Seg
                                value=Signal::derive(move || num(rail_convs_per_note.get()))
                                options=Signal::derive(|| {
                                    CONVS_PER_NOTE
                                        .iter()
                                        .map(|(v, l)| SegOption::new(num(*v), *l))
                                        .collect::<Vec<_>>()
                                })
                                on_change=Callback::new(move |v: String| {
                                    let count = v.parse::<f64>().unwrap_or(2.0);
                                    update(s, error, move |st| st.rail_convs_per_note = count)
                                })
                            />
                        </SetRow>
                        <SwitchRow
                            name="Categories as words"
                            desc="Off shows a coloured dot instead, with the word on hover."
                            on=Signal::derive(move || cat_in_rows.get())
                            on_change=Callback::new(move |v| set_categories_in_rows(v))
                        />

                        <Section>"Map"</Section>
                        <SwitchRow
                            name="Lock node positions"
                            desc="Off lets you drag nodes around. Clicking still opens them."
                            on=map_lock_nodes
                            on_change=Callback::new(move |v| update(s, error, |st| st.map_lock_nodes = v))
                        />
                    </Show>

                    <Show when=move || category.get() == Category::Voice>
                        <Section>"Replies aloud"</Section>
                        <SetRow
                            name="Voice"
                            desc="System uses your computer's built-in voice. A downloaded voice sounds more natural and works offline."
                        >
                            <Seg
                                value=voice
                                options=Signal::derive(move || {
                                    let downloaded = voices
                                        .get()
                                        .unwrap_or_default()
                                        .iter()
                                        .any(|v| v.installed);
                                    vec![
                                        SegOption::new("off", "Silent"),
                                        SegOption::new("system", "System"),
                                        SegOption::new("neural", "Downloaded").disabling(!downloaded),
                                    ]
                                })
                                on_change=Callback::new(move |v: String| {
                                    update(s, error, |st| st.voice = v)
                                })
                            />
                        </SetRow>
                        // Only a call sends on its own, so the pause means
                        // nothing outside call mode.
                        <Show when=move || call_mode.get()>
                            <SetRow
                                name="Pause before sending"
                                desc="In a call, how long after you stop talking before it sends. At zero, nothing sends until you press Send."
                            >
                                <div class="row scale-row">
                                    <input
                                        node_ref=silence_ref
                                        type="range"
                                        class="scale-slider"
                                        min="0"
                                        max="5"
                                        step="0.1"
                                        prop:value=move || num(call_silence.get())
                                        on:input=move |e| {
                                            let v = event_target_value(&e).parse::<f64>().unwrap_or(0.0);
                                            edit(s, move |st| st.call_silence_seconds = v);
                                        }
                                        on:mouseup=move |_| save(s, error)
                                        on:keyup=move |_| save(s, error)
                                    />
                                    <span class="scale-value">
                                        {move || {
                                            let secs = call_silence.get();
                                            if secs > 0.0 {
                                                format!("{secs:.1}s")
                                            } else {
                                                "off".to_string()
                                            }
                                        }}
                                    </span>
                                </div>
                            </SetRow>
                        </Show>

                        <Section>"Voices"</Section>
                        <For each=move || voices.get().unwrap_or_default() key=|v| (v.id.clone(), v.installed) let:v>
                            {
                                let vid = StoredValue::new(v.id);
                                let name = v.name;
                                let mb = v.download_mb;
                                let installed = v.installed;
                                let selected = Signal::derive(move || voice_id.get() == vid.get_value());
                                let here = Signal::derive(move || {
                                    voices
                                        .get()
                                        .unwrap_or_default()
                                        .iter()
                                        .find(|x| x.id == vid.get_value())
                                        .is_some_and(|x| x.installed)
                                });
                                let busy_here =
                                    Signal::derive(move || busy_voice.get() == Some(vid.get_value()));
                                let playing =
                                    Signal::derive(move || previewing.get() == Some(vid.get_value()));
                                view! {
                                    <div class=move || {
                                        if selected.get() { "voice-row on" } else { "voice-row" }
                                    }>
                                        <button
                                            type="button"
                                            class="voice-pick"
                                            disabled=move || !installed
                                            data-tip=move || {
                                                if installed { "Use this voice" } else { "Download it first" }
                                            }
                                            on:click=move |_| {
                                                let id = vid.get_value();
                                                update(s, error, move |st| st.voice_id = id);
                                            }
                                        >
                                            <span class="voice-name">{name.clone()}</span>
                                            <span class="voice-meta">
                                                {move || {
                                                    if here.get() {
                                                        "Downloaded".to_string()
                                                    } else {
                                                        format!("{mb}MB")
                                                    }
                                                }}
                                                {move || if selected.get() { " · in use" } else { "" }}
                                            </span>
                                        </button>
                                        <div class="voice-actions">
                                            // A recorded sample (examples/voice-previews.rs), so a
                                            // voice can be heard before it is downloaded.
                                            <button
                                                class="btn"
                                                disabled=move || previewing.get().is_some()
                                                data-tip="Hear a sample of this voice"
                                                on:click=move |_| {
                                                    let id = vid.get_value();
                                                    previewing.set(Some(id.clone()));
                                                    play_sample(
                                                        &id,
                                                        Callback::new(move |()| {
                                                            let _ = previewing.try_set(None);
                                                        }),
                                                    );
                                                }
                                            >
                                                {move || if playing.get() { "Playing…" } else { "Preview" }}
                                            </button>
                                            <Show when=move || !here.get()>
                                                <button
                                                    class=move || {
                                                        if busy_here.get() { "btn busy" } else { "btn" }
                                                    }
                                                    disabled=move || busy_voice.get().is_some()
                                                    on:click=move |_| {
                                                        let id = vid.get_value();
                                                        busy_voice.set(Some(id.clone()));
                                                        error.set(None);
                                                        leptos::task::spawn_local(async move {
                                                            match install_voice(&id).await {
                                                                Ok(()) => {
                                                                    if let Ok(list) = voice_list().await {
                                                                        let _ = voices.try_set(Some(list));
                                                                    }
                                                                }
                                                                Err(e) if is_cancelled(&e) => {}
                                                                Err(e) => {
                                                                    let _ = error.try_set(Some(e));
                                                                }
                                                            }
                                                            let _ = busy_voice.try_set(None);
                                                        });
                                                    }
                                                >
                                                    {move || {
                                                        busy_here
                                                            .get()
                                                            .then(|| view! { <span class="spinner" aria-hidden="true"></span> })
                                                    }}
                                                    {move || {
                                                        if !busy_here.get() {
                                                            "Download".to_string()
                                                        } else if let Some(p) = fetching.get() {
                                                            format!("Downloading… {}", percent(p.received, p.total))
                                                        } else {
                                                            "Downloading…".to_string()
                                                        }
                                                    }}
                                                </button>
                                            </Show>
                                        </div>
                                    </div>
                                }
                            }
                        </For>
                        <Show when=move || voices.with(Option::is_none)>
                            <p class="blurb">"Loading voices…"</p>
                        </Show>
                        <Show when=move || voices.with(|v| v.as_ref().is_some_and(Vec::is_empty))>
                            <p class="blurb">"No voices available."</p>
                        </Show>

                        <Section>"Dictation"</Section>
                        <SetRow
                            name="Speech model"
                            desc="Turns what you say into text, on this computer. Runs on the CPU, works offline."
                        >
                            {
                                let installed = Signal::derive(move || {
                                    speech.with(|x| x.as_ref().is_some_and(|x| x.installed))
                                });
                                view! {
                                    <Show
                                        when=move || installed.get()
                                        fallback=move || {
                                            view! {
                                                <Show
                                                    when=move || downloading.get().is_some()
                                                    fallback=move || {
                                                        let mb = speech
                                                            .with(|x| x.as_ref().map(|x| x.download_mb))
                                                            .unwrap_or(488.0);
                                                        view! {
                                                            <button
                                                                class="btn"
                                                                on:click=move |_| {
                                                                    leptos::task::spawn_local(async move {
                                                                        match download_speech_model().await {
                                                                            Err(e) if !is_cancelled(&e) => {
                                                                                let _ = error.try_set(Some(e));
                                                                            }
                                                                            _ => {}
                                                                        }
                                                                    });
                                                                }
                                                            >
                                                                "Download · " {num(mb)} "MB"
                                                            </button>
                                                        }
                                                    }
                                                >
                                                    <span class="set-desc">
                                                        {move || {
                                                            downloading
                                                                .get()
                                                                .map(|p| format!("Downloading… {}", percent(p.received, p.total)))
                                                                .unwrap_or_default()
                                                        }}
                                                    </span>
                                                </Show>
                                            }
                                        }
                                    >
                                        <span class="set-desc">"Installed"</span>
                                    </Show>
                                }
                            }
                        </SetRow>
                    </Show>

                    <Show when=move || category.get() == Category::Engine>
                        <Engine on_changed=Callback::new(move |()| {
                            leptos::task::spawn_local(async move {
                                if let Ok(st) = embedded_status().await {
                                    let _ = server.try_set(Some(st));
                                }
                            });
                        }) />
                    </Show>

                    <Show when=move || category.get() == Category::Categories>
                        // A new request draws the table again, so Edit never
                        // finds the add row from last time.
                        {move || {
                            let (adding, _) = cat_open.get();
                            view! { <CategoryManager start_adding=adding /> }
                        }}
                    </Show>

                    <Show when=move || category.get() == Category::Make>
                        <For each=move || presets.get() key=|p| p.id.clone() let:preset>
                            {
                                let pid = StoredValue::new(preset.id);
                                let name = Signal::derive({
                                    let preset = preset.name.clone();
                                    move || {
                                        presets.with(|all| {
                                            all.iter()
                                                .find(|p| p.id == pid.get_value())
                                                .map_or_else(|| preset.clone(), |p| p.name.clone())
                                        })
                                    }
                                });
                                let prompt = Signal::derive({
                                    let preset = preset.prompt.clone();
                                    move || {
                                        presets.with(|all| {
                                            all.iter()
                                                .find(|p| p.id == pid.get_value())
                                                .map_or_else(|| preset.clone(), |p| p.prompt.clone())
                                        })
                                    }
                                });
                                view! {
                                    <div class="preset">
                                        // The name and its way out on one line.
                                        // "Remove" was a full-width button under
                                        // the wording, the same size and weight
                                        // as everything else on the page — the
                                        // largest thing in the block was the one
                                        // that destroys it.
                                        <div class="preset-top">
                                            <input
                                                class="field preset-name"
                                                prop:value=move || name.get()
                                                on:input=move |e| {
                                                    let v = event_target_value(&e);
                                                    edit(s, move |st| {
                                                        if let Some(p) = st.presets.iter_mut().find(|p| p.id == pid.get_value()) {
                                                            p.name = v;
                                                        }
                                                    });
                                                }
                                                on:blur=move |_| save(s, error)
                                            />
                                            <ArmedButton
                                                tip=Signal::derive({
                                                    let name = name.clone();
                                                    move || format!("Remove “{}”", name.get())
                                                })
                                                danger=true
                                                on_fire=Callback::new(move |()| {
                                                    update(s, error, move |st| {
                                                        st.presets.retain(|p| p.id != pid.get_value())
                                                    });
                                                })
                                            >
                                                <IconTrash />
                                            </ArmedButton>
                                        </div>
                                        <textarea
                                            class="field preset-prompt"
                                            rows="4"
                                            prop:value=move || prompt.get()
                                            on:input=move |e| {
                                                let v = event_target_value(&e);
                                                edit(s, move |st| {
                                                    if let Some(p) = st.presets.iter_mut().find(|p| p.id == pid.get_value()) {
                                                        p.prompt = v;
                                                    }
                                                });
                                            }
                                            // Saved on leaving the box rather than
                                            // on every keystroke: this writes a
                                            // file and emits to every window, and
                                            // doing that per character would fight
                                            // the person typing.
                                            on:blur=move |_| save(s, error)
                                        ></textarea>
                                        // What it is asking to be made, beside
                                        // the wording that asks for it. The shape
                                        // reaches the model — a deck and an essay
                                        // are not the same text in two wrappers —
                                        // so it belongs with the instruction
                                        // rather than on the Save button.
                                        <div class="row preset-formats">
                                            <For each=|| OUTPUT_FORMATS key=|f| f.value let:f>
                                                {
                                                    let chosen = Signal::derive(move || {
                                                        presets.with(|all| {
                                                            all.iter()
                                                                .find(|p| p.id == pid.get_value())
                                                                .map(|p| {
                                                                    if p.format.is_empty() {
                                                                        "markdown".to_string()
                                                                    } else {
                                                                        p.format.clone()
                                                                    }
                                                                })
                                                                .unwrap_or_default()
                                                                .as_str()
                                                                == f.value
                                                        })
                                                    });
                                                    view! {
                                                        <button
                                                            class=move || {
                                                                if chosen.get() { "btn on" } else { "btn" }
                                                            }
                                                            data-tip=f.blurb
                                                            on:click=move |_| {
                                                                let want = f.value;
                                                                update(s, error, move |st| {
                                                                    if let Some(p) = st.presets.iter_mut().find(|p| p.id == pid.get_value()) {
                                                                        p.format = want.to_string();
                                                                    }
                                                                });
                                                            }
                                                        >
                                                            {f.label}
                                                        </button>
                                                    }
                                                }
                                            </For>
                                        </div>
                                    </div>
                                }
                            }
                        </For>
                        <div class="row">
                            <button
                                class="btn"
                                on:click=move |_| {
                                    leptos::task::spawn_local(async move {
                                        match reset_presets().await {
                                            Ok(next) => {
                                                let _ = s.try_set(Some(next));
                                            }
                                            Err(e) => {
                                                let _ = error.try_set(Some(e));
                                            }
                                        }
                                    });
                                }
                            >
                                "Restore defaults"
                            </button>
                            <span class="set-desc">"Brings back the built-in buttons. Yours are kept."</span>
                        </div>
                    </Show>

                    <Show when=move || category.get() == Category::Files>
                        <Section>"Transcripts"</Section>
                        <SetRow
                            name="Markdown folder"
                            desc="Every conversation is also saved here as a plain Markdown file, so you keep it even without this app."
                        >
                            <div class="path-col">
                                <p class="path">{move || dir.get()}</p>
                                {move || {
                                    (!dir_error.with(String::is_empty))
                                        .then(|| view! { <p class="blurb warn">{dir_error.get()}</p> })
                                }}
                                <div class="row">
                                    <button class="btn" on:click=choose_dir>"Choose…"</button>
                                    <button class="btn" on:click=use_default_dir>"Use default"</button>
                                </div>
                            </div>
                        </SetRow>

                        <Section>"Import"</Section>
                        <SetRow
                            name="Import a document"
                            desc="Notes, an essay or a PDF. It is added to the current folder like a conversation, then read for ideas."
                        >
                            <button class="btn" disabled=move || importing.get() on:click=import_document>
                                {move || {
                                    importing
                                        .get()
                                        .then(|| view! { <span class="spinner" aria-hidden="true"></span> })
                                }}
                                {move || if importing.get() { "Reading…" } else { "Choose…" }}
                            </button>
                        </SetRow>
                        {move || import_note.get().map(|n| view! { <p class="blurb">{n}</p> })}
                        <Section hint=|| "Each import is its own batch, so you can move it to another folder later.">
                            "Past imports"
                        </Section>
                        <ImportBatches />
                    </Show>

                    <Show when=move || category.get() == Category::General>
                        <Section>"Helper"</Section>
                        <SwitchRow
                            name="Bubik"
                            desc="The tree at the top left. Answers questions and does small jobs in the app."
                            on=helper
                            on_change=Callback::new(move |v| update(s, error, |st| st.helper = v))
                        />
                        <Show when=move || helper.get()>
                            <SwitchRow
                                name="Bubik asks first"
                                desc="Sometimes, when you open him, he starts with a question about one of your ideas."
                                on=helper_asks_first
                                on_change=Callback::new(move |v| {
                                    update(s, error, |st| st.helper_asks_first = v)
                                })
                            />
                            // Only meaningful while Bubik is on: nothing else
                            // makes a talk with him for the digest to read.
                            <SwitchRow
                                name="Read talks with Bubik for ideas"
                                desc="Off keeps chats with the helper out of the digest."
                                on=digest_talks
                                on_change=Callback::new(move |v| update(s, error, |st| st.digest_talks = v))
                            />
                        </Show>

                        <Section>"Hints"</Section>
                        <SwitchRow
                            name="Show explanations"
                            desc="Show these descriptions under each setting instead of behind the ?."
                            on=show_explanations
                            on_change=Callback::new(move |v| update(s, error, |st| st.show_explanations = v))
                        />
                        <SwitchRow
                            name="Quick suggestions"
                            desc="Every other new chat, offer one quick change to how the model replies."
                            on=quick_tune
                            on_change=Callback::new(move |v| update(s, error, |st| st.quick_tune = v))
                        />

                        <Section>"Diagnostics"</Section>
                        <SwitchRow
                            name="Reply timing"
                            desc="A line under each reply showing time spent on recall, reading the prompt, and writing."
                            on=show_timing
                            on_change=Callback::new(move |v| update(s, error, |st| st.show_timing = v))
                        />
                        <SwitchRow
                            name="Saved-work reminder"
                            desc="After a sudden closure, say your work was saved and offer to pick up where you left off."
                            on=crash_notice
                            on_change=Callback::new(move |v| update(s, error, |st| st.show_crash_notice = v))
                        />
                    </Show>

                    <Show when=move || category.get() == Category::About>
                        // Stated in the app, not only in a README. Someone using
                        // this to think through something that matters deserves
                        // to know what is machine-made without going looking for
                        // it.
                        <ul class="plain-list">
                            <li>"Ideas are pulled out by a model. It can misread, so every idea links to the exact words it came from."</li>
                            <li>"If the model can't quote where an idea came from, the idea is dropped. The Ideas page shows how often."</li>
                            <li>"Margin notes are the model's, marked " <b>"AI"</b> ". They never become ideas."</li>
                            <li>
                                "The chat gets one fixed instruction, set by the stance in " <i>"Conversation"</i>
                                ". It is the same for every model. The app adds nothing else."
                            </li>
                            <li>
                                "With Recall on, the chat also gets the " <i>"titles"</i>
                                " of ideas in the current folder. Nothing else of yours."
                            </li>
                            <li>"Nothing leaves this computer unless you choose a cloud model."</li>
                        </ul>
                    </Show>

                    <Show when=move || redigesting.get()>
                        <p class="blurb">"Queuing conversations…"</p>
                    </Show>
                    {move || redigest_note.get().map(|n| view! { <p class="blurb">{n}</p> })}
                </div>

                {move || {
                    offer_redigest.get().map(|label| {
                        view! {
                            <Confirm
                                title=format!(
                                    "Queue all conversations to be read again in {label}? Existing ideas stay as they are. Nothing runs until you press Read.",
                                )
                                on_cancel=Callback::new(move |()| offer_redigest.set(None))
                                on_confirm=Callback::new(move |()| {
                                    offer_redigest.set(None);
                                    redigesting.set(true);
                                    redigest_note.set(None);
                                    leptos::task::spawn_local(async move {
                                        match reextract_all(None).await {
                                            Ok(n) => {
                                                let _ = redigest_note.try_set(Some(if n > 0 {
                                                    format!("Queued {n} conversation{}. Press Read to start.", if n == 1 { "" } else { "s" })
                                                } else {
                                                    "Nothing to queue.".to_string()
                                                }));
                                            }
                                            Err(e) => {
                                                let _ = redigest_note.try_set(Some(e));
                                            }
                                        }
                                        let _ = redigesting.try_set(false);
                                    });
                                })
                            />
                        }
                    })
                }}
            </div>
        </Show>
    }
}

/// The two questions the selection menu in a note offers first, worded here. They
/// live in the window's own storage (`shared::note_questions`) and are saved as
/// they are typed.
#[component]
fn NoteQuestions() -> impl IntoView {
    let words = RwSignal::new(note_questions::custom());
    let edit = move |i: usize, v: String| {
        words.update(|w| w[i] = v);
        note_questions::save(&words.get_untracked());
    };
    view! {
        <SetRow name=t("notes_questions_title") desc=t("notes_questions_hint")>
            <div class="note-questions">
                <input
                    class="field"
                    placeholder=t("notes_ask_me")
                    aria-label=t("notes_question_1")
                    prop:value=move || words.with(|w| w[0].clone())
                    on:input=move |e| edit(0, event_target_value(&e))
                />
                <input
                    class="field"
                    placeholder=t("notes_reorganise")
                    aria-label=t("notes_question_2")
                    prop:value=move || words.with(|w| w[1].clone())
                    on:input=move |e| edit(1, event_target_value(&e))
                />
            </div>
        </SetRow>
    }
}

/// One setting: what it is on the left, its control on the right. What it does
/// sits under the ? beside the name — on the page instead, when explanations
/// are turned on. The control carries no label of its own.
#[component]
fn SetRow(
    #[prop(into)] name: String,
    /// Empty where the name is the whole explanation.
    #[prop(optional, into)]
    desc: String,
    children: ChildrenFn,
) -> impl IntoView {
    let inline = crate::components::kit::use_inline_explanations();
    let has = !desc.is_empty();
    let under = desc.clone();
    let marked = desc;
    view! {
        <div class="set-row">
            <div class="set-text">
                <span class="set-name">
                    {name}
                    {move || {
                        let desc = marked.clone();
                        (has && inline.get() == Some(false))
                            .then(|| view! { <Mark>{desc}</Mark> })
                    }}
                </span>
                {move || {
                    let desc = under.clone();
                    (has && inline.get() == Some(true))
                        .then(|| view! { <span class="set-desc">{desc}</span> })
                }}
            </div>
            <div class="set-control">{children()}</div>
        </div>
    }
}

/// An on/off switch, for the right of a setting row.
#[component]
fn Toggle(
    #[prop(into)] on: Signal<bool>,
    on_change: Callback<bool>,
    #[prop(optional)] disabled: bool,
    #[prop(into)] label: String,
) -> impl IntoView {
    view! {
        <button
            type="button"
            role="switch"
            aria-checked=move || on.get().to_string()
            aria-label=label
            disabled=disabled
            class=move || if on.get() { "switch on" } else { "switch" }
            on:click=move |_| on_change.run(!on.get_untracked())
        >
            <span class="switch-knob"></span>
        </button>
    }
}

/// The common setting: a name, a brief description, and a switch.
#[component]
fn SwitchRow(
    #[prop(into)] name: String,
    #[prop(optional, into)] desc: String,
    #[prop(into)] on: Signal<bool>,
    on_change: Callback<bool>,
    #[prop(optional)] disabled: bool,
) -> impl IntoView {
    let label = name.clone();
    view! {
        <SetRow name=name.clone() desc=desc.clone()>
            <Toggle on=on on_change=on_change disabled=disabled label=label.clone() />
        </SetRow>
    }
}

/// One choice in a [`Seg`].
#[derive(Clone, Debug, PartialEq)]
struct SegOption {
    value: String,
    label: String,
    disabled: bool,
}

impl SegOption {
    fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self { value: value.into(), label: label.into(), disabled: false }
    }

    /// Offered but not choosable yet — a voice that has to be downloaded first.
    fn disabling(mut self, off: bool) -> Self {
        self.disabled = off;
        self
    }
}

/// A row of small buttons where one answer is chosen.
#[component]
fn Seg(
    #[prop(into)] value: Signal<String>,
    #[prop(into)] options: Signal<Vec<SegOption>>,
    on_change: Callback<String>,
) -> impl IntoView {
    view! {
        <div class="choice">
            <For each=move || options.get() key=|o| o.value.clone() let:o>
                {
                    let mine = StoredValue::new(o.value);
                    // Read through the options rather than from the item: a
                    // voice is only choosable once it has been downloaded, and
                    // that arrives after the row was drawn.
                    let off = Signal::derive(move || {
                        options.with(|all| all.iter().any(|x| x.value == mine.get_value() && x.disabled))
                    });
                    let on = Signal::derive(move || value.get() == mine.get_value());
                    view! {
                        <button
                            type="button"
                            class=move || if on.get() { "choice-btn on" } else { "choice-btn" }
                            disabled=move || off.get()
                            aria-pressed=move || on.get().to_string()
                            on:click=move |_| {
                                let picked = mine.get_value();
                                on_change.run(picked);
                            }
                        >
                            {o.label}
                        </button>
                    }
                }
            </For>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_lose_a_pointless_decimal() {
        assert_eq!(num(100.0), "100");
        assert_eq!(num(0.3), "0.3");
    }

    #[test]
    fn progress_is_a_whole_percent_of_a_whole() {
        assert_eq!(percent(1.0, 4.0), "25%");
        assert_eq!(percent(1.0, 0.0), "100%");
    }
}
