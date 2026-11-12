//! Making something out of a folder, rather than reading something out of it.
//! Was `Make.tsx`.
//!
//! The map and the ideas are what the app *took* from these conversations. This
//! is the conversations themselves, handed whole to a model, so they can become
//! something else — a book, a script, an essay, or whatever gets typed in.
//!
//! The buttons are only saved instructions. Pressing one puts its wording in the
//! box and sends it, so what happened is visible and arguable rather than hidden
//! behind a label — and the wording itself is editable in Settings.

use std::collections::HashSet;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::JsCast;

use crate::components::book_writer::BookWriter;
use crate::components::boundary::Boundary;
use crate::components::kit::Sheet;
use crate::components::markdown::Markdown;
use crate::components::mic::Mic;
use crate::components::outputs::{DocThumb, ExportFiles, MakeOutputs, OutputFile};
use crate::components::preset_preview::PresetPreview;
use crate::components::prompt_helper::PromptHelper;
use crate::icons::{IconBook, IconChevron, IconPlus, IconSend, IconStop};
use crate::local::{fresh_id, listen_dom};
use crate::on_bus;
use crate::shared::chat::{wants_reasoning, REASONING_REFUSED};
use crate::shared::compose::{
    compose_clear, compose_load, compose_save_output, compose_select, compose_selectable, compose_send,
    idea_threads, list_make_outputs, save_document, stop_generation, ComposeReply, ExportedFile,
    IdeaThread, MakeOutput, Packed, Selectable, Token, COMPOSE_TOKEN,
};
use crate::shared::folders::{list_folders, Folder, ROOT_FOLDER};
use crate::shared::hooks::{use_remembered_open, use_remembered_text, use_undoable};
use crate::shared::notice::enable_reasoning_for;
use crate::shared::settings::{
    format_ext, format_label, get_settings, live_settings, save_settings, Preset, OUTPUT_FORMATS,
};
use crate::shared::small::{set_making, take_make_open_request, Making, MAKING_CHANGED};
use crate::tauri::{pick_save, listen_scoped};

/// What each format asks the model to actually write.
///
/// Appended to the instruction rather than put in the system prompt: the system
/// prompt is about the material and is the same for every question asked of a
/// folder, and this is about one question. Markdown in every case — it is the
/// one shape every model writes well — and the difference is what the markdown
/// is *of*. The file writer turns that into the format afterwards.
fn shape(format: &str) -> &'static str {
    match format {
        "pdf" => {
            "\n\nWrite this as a document to be read on a page: a title on the first \
             line as `# Title`, then sections under `## ` headings, then paragraphs. \
             No slide breaks, no speaker notes, and no closing summary of what you \
             just wrote."
        }
        "docx" => {
            "\n\nWrite this as a document somebody will edit afterwards: a title on \
             the first line as `# Title`, then `## ` headings, then paragraphs and \
             bulleted lists where a list is genuinely the right shape."
        }
        "pptx" => {
            "\n\nWrite this as a deck, not as prose. The first line is `# ` and the \
             deck's title. Then one `## ` heading per slide, and under each of them \
             at most five short lines beginning with `- `. A line is a phrase, not a \
             paragraph — if a point needs a paragraph it needs its own slide. Nothing \
             outside that structure: no introduction, no notes, no conclusion slide \
             that only restates the titles."
        }
        _ => "",
    }
}

/// One exchange with the model: what was asked, and what came back.
#[derive(Clone, Debug, PartialEq)]
struct Exchange {
    asked: String,
    format: String,
    /// The button it came from, for naming the file something recognisable.
    name: Option<String>,
    /// The reply, streamed in whole but never shown here.
    ///
    /// A two-thousand-word document pasted into the conversation buried the next
    /// instruction under it and made the thread unreadable. What is shown is the
    /// archive card; the full text lives in the output, one click away.
    answer: String,
    /// Set once the reply has been filed as an output.
    output: Option<MakeOutput>,
    /// Files the reply's own export command wrote.
    exports: Vec<ExportedFile>,
    /// Why one of those exports did not land, when it did not.
    export_error: Option<String>,
    /// Filing the output failed. The raw reply is shown rather than lost.
    raw: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Compose,
    Outputs,
}

/// Not read for ideas yet, so it has none to offer however it is picked.
fn is_unread(c: &Selectable) -> bool {
    c.extract_state == "pending" || c.extract_state == "extracting"
}

/// The signals asking needs, gathered so the attempt — and a retry after the
/// model refuses to answer without reasoning — can live in one `async fn`.
#[derive(Clone, Copy)]
struct Maker {
    folder: Option<i64>,
    packed: RwSignal<Option<Packed>>,
    thread: RwSignal<Vec<Exchange>>,
    busy: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    saved: RwSignal<Option<String>>,
    draft: RwSignal<String>,
    output_count: RwSignal<usize>,
    tree: RwSignal<Vec<Selectable>>,
    picked_sessions: RwSignal<HashSet<i64>>,
    picked_ideas: RwSignal<HashSet<i64>>,
    use_all: RwSignal<bool>,
    /// The ask that just failed, so an error one switch fixes can also ask it
    /// again.
    failed_ask: StoredValue<Option<(String, String, Option<String>)>>,
}

impl Maker {
    /// The conversations this exchange is being made out of, for the record.
    ///
    /// Everything ticks by default, and "everything" means every conversation in
    /// the tree; a narrowed selection is itself, plus the conversations of any
    /// ideas ticked loose of their transcripts.
    fn sources(&self) -> Vec<i64> {
        // Read after an await, so every signal may be gone by now.
        let Some(all) = self.use_all.try_get_untracked() else { return Vec::new() };
        if all {
            return self.tree.try_with_untracked(|t| t.iter().map(|c| c.session_id).collect()).unwrap_or_default();
        }
        let mut ids: HashSet<i64> = self.picked_sessions.try_get_untracked().unwrap_or_default();
        let ideas = self.picked_ideas.try_get_untracked().unwrap_or_default();
        if !ideas.is_empty() {
            let _ = self.tree.try_with_untracked(|t| {
                for c in t {
                    if c.ideas.iter().any(|i| ideas.contains(&i.idea_id)) {
                        ids.insert(c.session_id);
                    }
                }
            });
        }
        ids.into_iter().collect()
    }

    /// Push the current ticks to the backend and take the new context back.
    async fn apply(&self, sessions: HashSet<i64>, ideas: HashSet<i64>) {
        let _ = self.use_all.try_set(false);
        // Nothing ticked is not something the backend can be told: empty lists
        // are how it is asked for the whole folder. So it is simply not asked.
        if sessions.is_empty() && ideas.is_empty() {
            return;
        }
        let sessions: Vec<i64> = sessions.into_iter().collect();
        let ideas: Vec<i64> = ideas.into_iter().collect();
        match compose_select(self.folder, &sessions, &ideas).await {
            Ok(p) => {
                let _ = self.packed.try_set(Some(p));
            }
            Err(e) => {
                let _ = self.error.try_set(Some(e));
            }
        }
    }

    async fn ask(&self, instruction: &str, format: &str, name: Option<&str>) {
        let text = instruction.trim().to_string();
        if text.is_empty() {
            return;
        }
        let _ = self.error.try_set(None);
        let _ = self.saved.try_set(None);
        let _ = self.busy.try_set(true);
        let _ = self.draft.try_set(String::new());
        let label = name
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map_or_else(|| text.clone(), str::to_string);
        let label: String = label.chars().take(60).collect();
        set_making(Some(Making {
            name: label.clone(),
            status: "working",
            output_id: None,
            error: None,
        }));
        let _ = self.thread.try_update(|t| {
            t.push(Exchange {
                asked: text.clone(),
                format: format.to_string(),
                name: name.map(str::to_string),
                answer: String::new(),
                output: None,
                exports: Vec::new(),
                export_error: None,
                raw: false,
            });
        });

        loop {
            // The shape reaches the model, not just the file writer. A deck and
            // an essay are not the same text in two wrappers, and asking for one
            // and then wrapping the other is how you get an essay cut into slides.
            let asked = format!("{text}{}", shape(format));
            let reply: Result<ComposeReply, String> = compose_send(&asked).await;
            match reply {
                Ok(reply) => {
                    // The model may have run its own export line; those files are
                    // the answer's doing, shown under the card as soon as they
                    // land — or the reason one of them did not.
                    if !reply.exports.is_empty() || reply.export_error.is_some() {
                        let exports = reply.exports.clone();
                        let failed = reply.export_error.clone();
                        let _ = self.thread.try_update(|t| {
                            if let Some(last) = t.last_mut() {
                                last.exports = exports;
                                last.export_error = failed;
                            }
                        });
                    }
                    // Filed as an output the moment it lands — that is the point
                    // of the tab. If the filing fails, the reply falls back to
                    // being shown here in full, which is worse than a card but
                    // better than losing it.
                    let sources = self.sources();
                    match compose_save_output(&reply.reply, format, &text, self.folder, &sources).await {
                        Ok(output) => {
                            let made = output.id;
                            let _ = self.output_count.try_update(|n| *n += 1);
                            let _ = self.thread.try_update(|t| {
                                if let Some(last) = t.last_mut() {
                                    last.output = Some(output);
                                }
                            });
                            set_making(Some(Making {
                                name: label.clone(),
                                status: "done",
                                output_id: Some(made),
                                error: None,
                            }));
                        }
                        Err(_) => {
                            let _ = self.thread.try_update(|t| {
                                if let Some(last) = t.last_mut() {
                                    last.answer = reply.reply.clone();
                                    last.raw = true;
                                }
                            });
                            set_making(Some(Making {
                                name: label.clone(),
                                status: "failed",
                                output_id: None,
                                error: Some("It came back but could not be filed.".to_string()),
                            }));
                        }
                    }
                    break;
                }
                Err(e) => {
                    // A model that will not answer with reasoning off: switched
                    // on, with a notice, and asked again once this attempt has
                    // settled.
                    let retry = enable_reasoning_for(&e).await;
                    if !retry {
                        let _ = self.failed_ask.try_set_value(Some((
                            text.clone(),
                            format.to_string(),
                            name.map(str::to_string),
                        )));
                        let _ = self.error.try_set(Some(e.clone()));
                        set_making(Some(Making {
                            name: label.clone(),
                            status: "failed",
                            output_id: None,
                            error: Some(e),
                        }));
                    }
                    // The question goes too — it never reached the model, and
                    // leaving it on screen under an error reads as an answer that
                    // failed rather than one that was never asked.
                    let _ = self.thread.try_update(|t| {
                        t.pop();
                    });
                    if retry {
                        continue;
                    }
                    break;
                }
            }
        }
        let _ = self.busy.try_set(false);
    }
}

/// The instruction as the file is named on disk: no characters a filesystem
/// refuses.
fn safe_name(text: &str) -> String {
    text.replace(['/', '\\', '?', '%', '*', ':', '|', '"', '<', '>'], "-")
}

#[component]
pub fn Make(
    folder: Option<i64>,
    /// In the advanced layout's narrow panel the titles fold away; simple mode
    /// shows them.
    #[prop(optional)]
    compact: bool,
) -> impl IntoView {
    let packed = RwSignal::new(None::<Packed>);
    let presets = RwSignal::new(Vec::<Preset>::new());
    let folders = RwSignal::new(Vec::<Folder>::new());
    let thread = RwSignal::new(Vec::<Exchange>::new());
    // Which page of the tab is on: asking, or what has been made.
    let page = RwSignal::new(Page::Compose);
    // The chat column is the book writer instead. The picker stays beside it.
    let book_mode = RwSignal::new(false);
    // Lines of thought the folder keeps coming back to, offered for a book.
    let threads = RwSignal::new(Vec::<IdeaThread>::new());
    // A document is open over the archive, so the page tabs step out of its way.
    let output_open = RwSignal::new(false);
    // An output the nav bar asked this tab to open.
    let requested_output = RwSignal::new(None::<i64>);
    let draft = use_remembered_text(Signal::derive(move || {
        format!("draft.make.{}", folder.map_or_else(|| "all".to_string(), |f| f.to_string()))
    }));
    let undo_draft = use_undoable(draft);
    // The chat's dictation timeout — one setting, shared by every mic.
    let mic_timeout = RwSignal::new(0.0f64);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let failed_ask = StoredValue::new(None::<(String, String, Option<String>)>);
    let saved = RwSignal::new(None::<String>);
    // An output opened from an archive card, over this tab.
    let opening = RwSignal::new(None::<MakeOutput>);
    // How much this folder has been made into — the number on the tab.
    let output_count = RwSignal::new(0usize);
    // What there is to choose from, and what is ticked.
    let tree = RwSignal::new(Vec::<Selectable>::new());
    let picked_sessions = RwSignal::new(HashSet::<i64>::new());
    let picked_ideas = RwSignal::new(HashSet::<i64>::new());
    let expanded = RwSignal::new(HashSet::<i64>::new());
    // Whether "the whole folder" is the deliberate answer.
    //
    // An empty selection is how the backend has always been told "use
    // everything", which made "nothing chosen" impossible to express and
    // "deselect all" a button that quietly selected everything. So the two are
    // told apart here — emptying the ticks means nothing is chosen, and there is
    // a separate way to ask for the lot.
    let use_all = RwSignal::new(true);
    let picking = RwSignal::new(false);
    // A preset whose wording is being read before it is sent.
    let previewing = RwSignal::new(None::<Preset>);
    // Whether the picker's "Not read yet" group is unfolded.
    let (unread_open, toggle_unread) = use_remembered_open("make.unreadOpen", true);
    let (read_open, toggle_read) = use_remembered_open("make.readOpen", true);
    // Writing a new instruction to sit beside the others.
    let adding = RwSignal::new(false);
    // The prompt helper is open: an instruction written from an example.
    let ai_writing = RwSignal::new(false);
    // The "Preset" dropdown: the saved instructions hide behind it.
    let preset_open = RwSignal::new(false);
    let preset_ref = NodeRef::<html::Div>::new();
    let new_name = RwSignal::new(String::new());
    let new_prompt = use_remembered_text(Signal::derive(|| "draft.make.newPrompt".to_string()));
    let new_format = RwSignal::new("markdown".to_string());
    let end = NodeRef::<html::Div>::new();

    let here = Memo::new(move |_| {
        folders.with(|all| {
            let want = folder.unwrap_or(ROOT_FOLDER);
            all.iter().find(|f| f.id == want).map_or_else(|| "this folder".to_string(), |f| f.name.clone())
        })
    });

    let maker = Maker {
        folder,
        packed,
        thread,
        busy,
        error,
        saved,
        draft,
        output_count,
        tree,
        picked_sessions,
        picked_ideas,
        use_all,
        failed_ask,
    };

    leptos::task::spawn_local(async move {
        if let Ok(all) = list_folders().await {
            let _ = folders.try_set(all);
        }
    });
    leptos::task::spawn_local(async move {
        if let Ok(s) = get_settings().await {
            let _ = mic_timeout.try_set(s.mic_timeout_seconds);
        }
    });

    // The bar can ask for an output to be opened — the result of a make that
    // finished while the person was looking at something else. The request is
    // taken now if it is already waiting, and on every change after that.
    let take_request = move || {
        if let Some(id) = take_make_open_request() {
            let _ = page.try_set(Page::Outputs);
            let _ = requested_output.try_set(Some(id));
        }
    };
    take_request();
    on_bus!(MAKING_CHANGED, move |_: Option<Making>| take_request());

    // The instructions are settings, so they follow edits made in the other tab
    // without needing this one reopened.
    let live = live_settings();
    Effect::new(move |_| {
        live.with(|s| {
            if let Some(s) = s {
                let _ = presets.try_set(s.presets.clone());
            }
        });
    });

    // Changing folder changes the material, so the thread it produced goes with
    // it — answers about one folder sitting under another folder's heading would
    // be worse than losing them.
    leptos::task::spawn_local(async move {
        match compose_load(folder).await {
            Ok(p) => {
                let _ = packed.try_set(Some(p));
            }
            Err(e) => {
                let _ = error.try_set(Some(e));
            }
        }
        match compose_selectable(folder).await {
            Ok(t) => {
                let _ = tree.try_set(t.clone());
                // Ticked on arrival, because everything is what gets used. The
                // ideas under them are ticked too: expanding a conversation that
                // was plainly ticked used to show a list of empty boxes.
                let _ = picked_sessions
                    .try_set(t.iter().map(|c| c.session_id).collect::<HashSet<_>>());
                let _ = picked_ideas
                    .try_set(t.iter().flat_map(|c| c.ideas.iter().map(|i| i.idea_id)).collect::<HashSet<_>>());
            }
            Err(_) => {
                let _ = tree.try_set(Vec::new());
            }
        }
    });
    leptos::task::spawn_local(async move {
        match list_make_outputs(folder).await {
            Ok(os) => {
                let _ = output_count.try_set(os.iter().filter(|o| !o.archived).count());
            }
            Err(_) => {}
        }
    });
    leptos::task::spawn_local(async move {
        match idea_threads(folder).await {
            Ok(t) => {
                let _ = threads.try_set(t);
            }
            Err(_) => {
                let _ = threads.try_set(Vec::new());
            }
        }
    });

    // A preset dropdown closes on a click elsewhere, and on Escape.
    Effect::new(move |_| {
        if !preset_open.get() {
            return;
        }
        let doc: web_sys::EventTarget = document().into();
        listen_dom(&doc, "mousedown", None, move |e| {
            let inside = preset_ref.try_get_untracked().flatten().is_some_and(|r| {
                let target = e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
                r.contains(target.as_ref())
            });
            if !inside {
                let _ = preset_open.try_set(false);
            }
        });
        listen_dom(&doc, "keydown", None, move |e| {
            if e.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|k| k.key() == "Escape") {
                let _ = preset_open.try_set(false);
            }
        });
    });

    // The reply streams in whole, into the exchange that asked for it.
    listen_scoped::<Token>(COMPOSE_TOKEN, move |t| {
        let _ = thread.try_update(|all| {
            if let Some(last) = all.last_mut() {
                last.answer.push_str(&t.text);
            }
        });
    });

    Effect::new(move |_| {
        thread.track();
        if let Some(el) = end.get() {
            let opts = web_sys::ScrollIntoViewOptions::new();
            opts.set_behavior(web_sys::ScrollBehavior::Smooth);
            el.scroll_into_view_with_scroll_into_view_options(&opts);
        }
    });

    // Everything is what an empty selection means to the backend. It just never
    // looked like it: the rows sat unticked while the label said "Everything",
    // so the ticks read as "nothing chosen yet" rather than as the state they
    // describe.
    let everything =
        Memo::new(move |_| use_all.get() && picked_sessions.with(HashSet::is_empty) && picked_ideas.with(HashSet::is_empty));
    // Ticks emptied on purpose. There is nothing to make anything out of.
    let nothing =
        Memo::new(move |_| !use_all.get() && picked_sessions.with(HashSet::is_empty) && picked_ideas.with(HashSet::is_empty));
    // What the ticks say, not what an empty selection happens to mean.
    let all_on = Memo::new(move |_| {
        tree.with(|t| !t.is_empty() && picked_sessions.with(HashSet::len) == t.len())
    });
    // What the book is written from: every idea the ticks reach, or the whole
    // folder while nothing has been narrowed.
    let book_ideas = Memo::new(move |_| {
        if use_all.get() || all_on.get() {
            return None;
        }
        let mut ideas: HashSet<i64> = picked_ideas.get();
        tree.with(|t| {
            for c in t {
                if picked_sessions.with(|p| p.contains(&c.session_id)) {
                    for i in &c.ideas {
                        ideas.insert(i.idea_id);
                    }
                }
            }
        });
        Some(ideas.into_iter().collect::<Vec<_>>())
    });

    // ── the picker ──────────────────────────────────────────────────────────

    let toggle_session = move |c: Selectable| {
        let mut sessions = picked_sessions.get_untracked();
        let mut ideas = picked_ideas.get_untracked();
        // Ticking a conversation ticks everything in it: the transcript already
        // carries those ideas, so the two cannot sensibly disagree.
        if sessions.remove(&c.session_id) {
            for i in &c.ideas {
                ideas.remove(&i.idea_id);
            }
        } else {
            sessions.insert(c.session_id);
            for i in &c.ideas {
                ideas.insert(i.idea_id);
            }
        }
        picked_sessions.set(sessions.clone());
        picked_ideas.set(ideas.clone());
        leptos::task::spawn_local(async move { maker.apply(sessions, ideas).await });
    };

    let toggle_idea = move |c: Selectable, idea_id: i64| {
        let mut ideas = picked_ideas.get_untracked();
        let mut sessions = picked_sessions.get_untracked();
        // Untick one idea out of a whole conversation and what you meant is "all
        // of it except this" — so the rest of it becomes explicit as the
        // conversation stops being whole.
        if sessions.contains(&c.session_id) {
            for i in &c.ideas {
                ideas.insert(i.idea_id);
            }
        }
        if !ideas.remove(&idea_id) {
            ideas.insert(idea_id);
        }
        // A conversation is only "whole" while every idea under it is ticked.
        let whole = !c.ideas.is_empty() && c.ideas.iter().all(|i| ideas.contains(&i.idea_id));
        if whole {
            sessions.insert(c.session_id);
        } else {
            sessions.remove(&c.session_id);
        }
        picked_ideas.set(ideas.clone());
        picked_sessions.set(sessions.clone());
        leptos::task::spawn_local(async move { maker.apply(sessions, ideas).await });
    };

    // Tick exactly one thread's ideas.
    let pick_thread = move |t: IdeaThread| {
        let ideas: HashSet<i64> = t.ideas.iter().map(|i| i.id).collect();
        let sessions = HashSet::<i64>::new();
        picked_sessions.set(sessions.clone());
        picked_ideas.set(ideas.clone());
        let opening_up = tree.with_untracked(|all| {
            all.iter()
                .filter(|c| c.ideas.iter().any(|i| ideas.contains(&i.idea_id)))
                .map(|c| c.session_id)
                .collect::<HashSet<_>>()
        });
        expanded.set(opening_up);
        leptos::task::spawn_local(async move { maker.apply(sessions, ideas).await });
    };

    // ── the instructions ────────────────────────────────────────────────────

    let add_preset = move || {
        let name = new_name.get_untracked().trim().to_string();
        let prompt = new_prompt.get_untracked().trim().to_string();
        if name.is_empty() || prompt.is_empty() {
            return;
        }
        let format = new_format.get_untracked();
        leptos::task::spawn_local(async move {
            let Ok(mut current) = get_settings().await else { return };
            let mut next = current.presets.clone();
            // Unique enough, and stable once written: the id is what survives a
            // rename, so it must not be derived from the name.
            next.push(Preset { id: format!("own-{}", fresh_id()), name, prompt, format });
            current.presets = next.clone();
            match save_settings(&current).await {
                Ok(_) => {
                    let _ = presets.try_set(next);
                    let _ = adding.try_set(false);
                    let _ = new_name.try_set(String::new());
                    let _ = new_prompt.try_set(String::new());
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    // Keep an instruction the prompt helper wrote.
    let add_written_preset = move |p: Preset| {
        leptos::task::spawn_local(async move {
            let Ok(mut current) = get_settings().await else { return };
            let mut next = current.presets.clone();
            next.push(p);
            current.presets = next.clone();
            match save_settings(&current).await {
                Ok(_) => {
                    let _ = presets.try_set(next);
                    let _ = ai_writing.try_set(false);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    let keep = move |x: Exchange| {
        let format = x
            .output
            .as_ref()
            .map(|o| o.format.clone())
            .unwrap_or_else(|| x.format.clone());
        let chosen = OUTPUT_FORMATS.iter().find(|f| f.value == format).map(|f| (f.label, f.ext));
        let here_name = here.get_untracked();
        let title = x
            .output
            .as_ref()
            .map(|o| o.title.clone())
            .or_else(|| x.name.clone())
            .unwrap_or_else(|| "made".to_string());
        let stem = safe_name(&format!("{here_name} — {title}"));
        let body = x.output.as_ref().map(|o| o.content.clone()).unwrap_or_else(|| x.answer.clone());
        let name = x
            .output
            .as_ref()
            .map(|o| o.title.clone())
            .or_else(|| x.name.clone())
            .unwrap_or_else(|| here_name.clone());
        leptos::task::spawn_local(async move {
            let filters = match chosen {
                Some((label, ext)) => json!([{ "name": label, "extensions": [ext] }]),
                None => json!([{ "name": "Markdown", "extensions": ["md"] }]),
            };
            let Some(path) = pick_save(json!({
                "title": "Save this",
                "defaultPath": format!("{stem}.{}", format_ext(&format)),
                "filters": filters,
            }))
            .await
            else {
                return;
            };
            match save_document(&path, &body, &format, &name).await {
                Ok(where_) => {
                    let _ = saved.try_set(Some(format!("Saved to {where_}")));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    // ── the page ────────────────────────────────────────────────────────────

    let make_views = move || {
        view! {
            <span class="make-views">
                <button
                    class=move || if page.get() == Page::Compose { "make-view on" } else { "make-view" }
                    on:click=move |_| page.set(Page::Compose)
                >
                    "Make"
                </button>
                <button
                    class=move || if page.get() == Page::Outputs { "make-view on" } else { "make-view" }
                    data-tip="Everything this folder has been made into"
                    on:click=move |_| page.set(Page::Outputs)
                >
                    {move || {
                        let n = output_count.get();
                        if n > 0 { format!("Outputs · {n}") } else { "Outputs".to_string() }
                    }}
                </button>
            </span>
        }
    };

    let archive_page = move || {
        view! {
            <div class="make-main">
                // The tabs belong to the archive, not the document: opening one
                // takes the page over, and a Make/Outputs switch floating above a
                // document being read is two things where there is one.
                {move || {
                    (!output_open.get()).then(|| view! { <div class="make-head make-head-right">{make_views()}</div> })
                }}
                <MakeOutputs
                    folder=folder
                    compact=compact
                    on_open_change=Callback::new(move |open: bool| output_open.set(open))
                    open_id=Signal::derive(move || requested_output.get())
                    on_open_consumed=Callback::new(move |()| requested_output.set(None))
                    show_archived=false
                    on_counts=Callback::new(move |(_, current): (i64, i64)| output_count.set(current as usize))
                    on_retry=Callback::new(move |o: MakeOutput| {
                        // Ask the same instruction again, from the Make page, so
                        // the result is a fresh output rather than an overwrite.
                        page.set(Page::Compose);
                        let prompt = o.prompt.clone();
                        let format = o.format.clone();
                        let title = o.title.clone();
                        leptos::task::spawn_local(async move {
                            maker.ask(&prompt, &format, Some(&title)).await;
                        });
                    })
                />
            </div>
        }
    };

    // The saved instructions, behind one button.
    let preset_picker = move || {
        view! {
            <div class="make-presets">
            <div class="pick make-preset-pick" node_ref=preset_ref>
                <button
                    class=move || if preset_open.get() { "pick-head open" } else { "pick-head" }
                    on:click=move |_| preset_open.update(|o| *o = !*o)
                    aria-haspopup="listbox"
                    aria-expanded=move || preset_open.get().to_string()
                    data-tip="A saved instruction — make something from it"
                >
                    <span class="pick-label">
                        {move || {
                            let n = presets.with(Vec::len);
                            if n == 0 { "Presets".to_string() } else { format!("Presets ({n})") }
                        }}
                    </span>
                    <span class="pick-caret" aria-hidden="true"></span>
                </button>
                {move || {
                    preset_open.get()
                        .then(|| {
                            view! {
                                <ul class="pick-list make-preset-list" role="listbox">
                                    {presets
                                        .with(Vec::is_empty)
                                        .then(|| {
                                            view! {
                                                <li class="muted make-preset-empty">"No saved instructions yet."</li>
                                            }
                                        })}
                                    {presets
                                        .get()
                                        .into_iter()
                                        .map(|p| {
                                            let pick = p.clone();
                                            let wording = p.prompt.clone();
                                            let format = if p.format.is_empty() {
                                                "markdown".to_string()
                                            } else {
                                                p.format.clone()
                                            };
                                            view! {
                                                <li>
                                                    <button
                                                        class="pick-option"
                                                        role="option"
                                                        disabled=move || {
                                                            busy.get() || packed.with(Option::is_none) || nothing.get()
                                                        }
                                                        data-tip=move || {
                                                            if nothing.get() {
                                                                "Nothing is chosen to make this out of".to_string()
                                                            } else {
                                                                wording.clone()
                                                            }
                                                        }
                                                        on:click=move |_| {
                                                            preset_open.set(false);
                                                            previewing.set(Some(pick.clone()));
                                                        }
                                                    >
                                                        <span class="pick-label">{p.name.clone()}</span>
                                                        <span class="make-format">{format_label(&format)}</span>
                                                    </button>
                                                </li>
                                            }
                                        })
                                        .collect::<Vec<_>>()}
                                </ul>
                            }
                        })
                }}
            </div>

            // One preset ships. This is how the rest arrive — written by whoever
            // is going to press them, which is the only way the wording ends up
            // sounding like anything in particular.
            <button
                class=move || if adding.get() { "icon-btn on" } else { "icon-btn" }
                data-tip=move || if adding.get() { "Cancel" } else { "Write another instruction" }
                on:click=move |_| {
                    ai_writing.set(false);
                    adding.update(|v| *v = !*v);
                }
            >
                <IconPlus />
            </button>
            // The same thing the other way round: show what you want back and let
            // the model write the instruction for it.
            <button
                class=move || if ai_writing.get() { "btn on" } else { "btn" }
                data-tip=move || {
                    if ai_writing.get() {
                        "Cancel"
                    } else {
                        "Have AI write an instruction from an example"
                    }
                }
                on:click=move |_| {
                    adding.set(false);
                    ai_writing.update(|v| *v = !*v);
                }
            >
                "AI"
            </button>
            </div>
        }
    };

    // The book is one more thing a folder can be made into.
    let book_toggle = move || {
        view! {
            <button
                class=move || if book_mode.get() { "btn on make-book-toggle" } else { "btn make-book-toggle" }
                aria-pressed=move || book_mode.get().to_string()
                data-tip=move || {
                    if book_mode.get() {
                        "Back to asking for something"
                    } else {
                        "Write this folder's ideas up as a book, a chapter at a time"
                    }
                }
                on:click=move |_| book_mode.update(|v| *v = !*v)
            >
                <IconBook />
                <span class="btn-label">"Book"</span>
            </button>
        }
    };

    // Lines of thought the folder keeps coming back to.
    let thread_cards = move || {
        view! {
            <section class="make-threads">
                <h3 class="section">"Keeps coming back"</h3>
                <p class="muted make-threads-blurb">
                    "Ideas brought up again and again, and together. Pick one to write the book from it."
                </p>
                <div class="make-threads-list">
                    {threads
                        .get()
                        .into_iter()
                        .map(|t| {
                            let ids: Vec<i64> = t.ideas.iter().map(|i| i.id).collect();
                            let on = !use_all.get()
                                && picked_sessions.with(HashSet::is_empty)
                                && picked_ideas.with(HashSet::len) == ids.len()
                                && ids.iter().all(|id| picked_ideas.with(|p| p.contains(id)));
                            let tip = t
                                .ideas
                                .iter()
                                .map(|i| format!("{} ({}×)", i.title, i.mentions))
                                .collect::<Vec<_>>()
                                .join("\n");
                            let card = t.clone();
                            let talks = t.sessions.len();
                            view! {
                                <button
                                    class=if on { "make-thread-card on" } else { "make-thread-card" }
                                    data-tip=tip
                                    on:click=move |_| pick_thread(card.clone())
                                >
                                    <span class="make-thread-name">{t.title.clone()}</span>
                                    <span class="make-thread-meta">
                                        {t.ideas.len()} " ideas · " {talks} " "
                                        {if talks == 1 { "conversation" } else { "conversations" }}
                                        " · score " {format!("{:.1}", t.score)}
                                    </span>
                                </button>
                            }
                        })
                        .collect::<Vec<_>>()}
                </div>
            </section>
        }
    };

    // A new instruction, written by hand.
    let new_preset_form = move || {
        view! {
            <div class="make-new">
                <input
                    class="field"
                    placeholder="What the button says — “A talk”"
                    prop:value=move || new_name.get()
                    on:input=move |e| new_name.set(event_target_value(&e))
                />
                <textarea
                    class="field preset-prompt"
                    rows="3"
                    placeholder="What it asks for. Write it as an instruction, in full — that is the part you will want to argue with later."
                    prop:value=move || new_prompt.get()
                    on:input=move |e| new_prompt.set(event_target_value(&e))
                ></textarea>
                <div class="row">
                    {OUTPUT_FORMATS
                        .iter()
                        .map(|f| {
                            let value = f.value.to_string();
                            let chosen = value.clone();
                            view! {
                                <button
                                    class=move || {
                                        if new_format.get() == chosen { "btn on" } else { "btn" }
                                    }
                                    data-tip=f.blurb
                                    on:click=move |_| new_format.set(value.clone())
                                >
                                    {f.label}
                                </button>
                            }
                        })
                        .collect::<Vec<_>>()}
                </div>
                <div class="row">
                    <button
                        class="btn"
                        disabled=move || new_name.with(|n| n.trim().is_empty()) || new_prompt.with(|p| p.trim().is_empty())
                        on:click=move |_| add_preset()
                    >
                        "Keep it"
                    </button>
                    <span class="row-meta">"Editable afterwards in Settings, under Make."</span>
                </div>
            </div>
        }
    };

    // The exchange so far: what was asked, and the archive card it left.
    let turns = move || {
        view! {
            <div class="make-thread">
                {move || {
                    (thread.with(Vec::is_empty) && packed.with(Option::is_some))
                        .then(|| {
                            view! {
                                <p class="empty">
                                    <strong>"Ask for something."</strong>
                                    <span class="muted">
                                        " Everything said in " {here.get()} " is in front of the model."
                                    </span>
                                </p>
                            }
                        })
                }}

                {thread
                    .get()
                    .into_iter()
                    .map(|x| {
                        let card = x.output.clone();
                        let asked = x.asked.clone();
                        let raw = x.raw;
                        let answer = x.answer.clone();
                        let exports = x.exports.clone();
                        let export_error = x.export_error.clone();
                        let mine = x.clone();
                        let for_save = x.clone();
                        view! {
                            <div class="make-turn">
                                <p class="make-asked">{asked}</p>
                                {match card {
                                    Some(o) => {
                                        let title = if o.title.is_empty() {
                                            "Made something".to_string()
                                        } else {
                                            o.title.clone()
                                        };
                                        let talks = o.sessions.len();
                                        let opens = o.clone();
                                        view! {
                                            <button
                                                class="make-output-card"
                                                data-tip="Open it"
                                                on:click=move |_| opening.set(Some(opens.clone()))
                                            >
                                                <DocThumb
                                                    content=o.content.clone()
                                                    format=o.format.clone()
                                                    title=title.clone()
                                                />
                                                <span class="make-output-title">{title}</span>
                                                <span class="make-output-meta">
                                                    {format_label(&o.format)} " · from "
                                                    {if talks == 1 {
                                                        "1 conversation".to_string()
                                                    } else {
                                                        format!("{talks} conversations")
                                                    }}
                                                    " · open"
                                                </span>
                                            </button>
                                        }
                                            .into_any()
                                    }
                                    None if raw => {
                                        view! {
                                            <div class="make-answer">
                                                <Markdown text=answer />
                                            </div>
                                        }
                                            .into_any()
                                    }
                                    None => {
                                        view! {
                                            <div class="make-answer">
                                                {if answer.is_empty() {
                                                    view! { <span class="spinner" aria-hidden="true"></span> }.into_any()
                                                } else {
                                                    view! { <span class="muted">"Filing what came back…"</span> }.into_any()
                                                }}
                                            </div>
                                        }
                                            .into_any()
                                    }
                                }}
                                {export_error.map(|e| view! { <p class="error">{e}</p> })}
                                <ExportFiles files=exports />
                                {move || {
                                    let made = for_save.clone();
                                    let label = mine
                                        .output
                                        .as_ref()
                                        .map(|o| format_label(&o.format))
                                        .unwrap_or("Markdown");
                                    (!busy.get() && made.output.is_some())
                                        .then(|| {
                                            view! {
                                                <div class="row">
                                                    <button class="btn" on:click=move |_| keep(made.clone())>
                                                        "Save as " {label}
                                                    </button>
                                                </div>
                                            }
                                        })
                                }}
                            </div>
                        }
                    })
                    .collect::<Vec<_>>()}
                <div node_ref=end></div>
            </div>
        }
    };

    let composer = move || {
        view! {
            <div class="composer-box make-box">
                <textarea
                    prop:value=move || draft.get()
                    placeholder=move || {
                        if nothing.get() {
                            "Nothing is chosen — tick something on the left"
                        } else if packed.with(Option::is_some) {
                            "Or ask for something else"
                        } else {
                            "Loading the folder…"
                        }
                    }
                    disabled=move || packed.with(Option::is_none) || busy.get() || nothing.get()
                    rows="2"
                    on:input=move |e| draft.set(event_target_value(&e))
                    on:keydown=move |e: ev::KeyboardEvent| {
                        if undo_draft(&e) {
                            return;
                        }
                        if e.key() == "Enter" && !e.shift_key() {
                            e.prevent_default();
                            let said = draft.get_untracked();
                            leptos::task::spawn_local(async move {
                                maker.ask(&said, "markdown", None).await;
                            });
                        }
                    }
                ></textarea>
                <div class="bar">
                    // As in the chat: what is heard goes into the box to be
                    // edited, and nothing is sent until Ask is pressed.
                    {view! {
                        <Mic
                            disabled=Signal::derive(move || {
                                packed.with(Option::is_none) || busy.get() || nothing.get()
                            })
                            on_phrase=Callback::new(move |text: String| {
                                draft.update(|d| {
                                    *d = if d.trim().is_empty() {
                                        text.clone()
                                    } else {
                                        format!("{} {}", d.trim_end(), text)
                                    };
                                });
                            })
                            timeout_seconds=Signal::derive(move || mic_timeout.get())
                            on_timeout_change=Callback::new(move |secs: f64| {
                                mic_timeout.set(secs);
                                leptos::task::spawn_local(async move {
                                    if let Ok(s) = get_settings().await {
                                        let mut next = s;
                                        next.mic_timeout_seconds = secs;
                                        let _ = save_settings(&next).await;
                                    }
                                });
                            })
                        />
                    }}
                    {move || {
                        (!thread.with(Vec::is_empty))
                            .then(|| {
                                view! {
                                    <button
                                        class="btn"
                                        disabled=move || busy.get()
                                        data-tip="Forget this exchange and start again with the same folder"
                                        on:click=move |_| {
                                            leptos::task::spawn_local(async move {
                                                let _ = compose_clear().await;
                                            });
                                            thread.set(Vec::new());
                                        }
                                    >
                                        "Start again"
                                    </button>
                                }
                            })
                    }}
                    {move || {
                        if busy.get() {
                            view! {
                                <button
                                    class="btn grow"
                                    data-tip="Stop writing and keep what has arrived"
                                    on:click=move |_| {
                                        leptos::task::spawn_local(async move {
                                            let _ = stop_generation().await;
                                        });
                                    }
                                >
                                    <IconStop />
                                    <span class="btn-label">"Stop"</span>
                                </button>
                            }
                                .into_any()
                        } else {
                            view! {
                                <button
                                    class="btn btn-send grow"
                                    disabled=move || {
                                        draft.with(|d| d.trim().is_empty())
                                            || packed.with(Option::is_none)
                                            || nothing.get()
                                    }
                                    on:click=move |_| {
                                        let said = draft.get_untracked();
                                        leptos::task::spawn_local(async move {
                                            maker.ask(&said, "markdown", None).await;
                                        });
                                    }
                                >
                                    <IconSend />
                                    <span class="btn-label">"Ask"</span>
                                </button>
                            }
                                .into_any()
                        }
                    }}
                </div>
            </div>
        }
    };

    let book_panel = move || {
        view! {
            <div class="make-book">
                {move || threads.with(|t| !t.is_empty()).then(thread_cards)}
                <Boundary what="The book writer">
                    <BookWriter folder=folder ideas=Signal::derive(move || book_ideas.get()) />
                </Boundary>
            </div>
        }
    };

    // What the model will actually be reading.
    // Two groups at most: what has not been read for ideas, and what has.
    let groups = move || {
        let all = tree.get();
        let unread: Vec<Selectable> = all.iter().filter(|c| is_unread(c)).cloned().collect();
        let read: Vec<Selectable> = all.iter().filter(|c| !is_unread(c)).cloned().collect();
        let both = !unread.is_empty() && !read.is_empty();
        let mut out: Vec<AnyView> = Vec::new();
        for (at, (label, list)) in [(0usize, ("Not read yet", unread)), (1, ("Read", read))] {
            if list.is_empty() {
                continue;
            }
            // Headings only when both groups are there: one heading over the
            // whole list says nothing — and with no heading there is nothing to
            // unfold it by, so it is always open.
            let open = !both || if at == 0 { unread_open.get() } else { read_open.get() };
            let toggle = if at == 0 { toggle_unread } else { toggle_read };
            out.push(
                view! {
                    <div class="pick-group">
                        {both
                            .then(|| {
                                let how_many = list.len();
                                view! {
                                    <button
                                        class="rail-section-head"
                                        aria-expanded=open.to_string()
                                        on:click=move |_| toggle.run(())
                                    >
                                        <IconChevron />
                                        {label} " (" {how_many} ")"
                                    </button>
                                }
                            })}
                        {open
                            .then(|| {
                                view! {
                                    <ul class="pick-tree">
                                        {list
                                            .into_iter()
                                            .map(|c| {
                                                let id = c.session_id;
                                                let named = if c.title.is_empty() {
                                                    format!("Conversation {id}")
                                                } else {
                                                    c.title.clone()
                                                };
                                                let on = picked_sessions.with(|p| p.contains(&id));
                                                let some = c.ideas
                                                    .iter()
                                                    .any(|i| picked_ideas.with(|p| p.contains(&i.idea_id)));
                                                let opened = expanded.with(|e| e.contains(&id));
                                                let count = c.ideas.len();
                                                let unread_yet = is_unread(&c);
                                                let tick_row = c.clone();
                                                let open_row = c.clone();
                                                view! {
                                                    <li>
                                                        <div class="pick-row">
                                                            <button
                                                                class=if on {
                                                                    "tick on"
                                                                } else if some {
                                                                    "tick part"
                                                                } else {
                                                                    "tick"
                                                                }
                                                                aria-pressed=on.to_string()
                                                                on:click=move |_| toggle_session(tick_row.clone())
                                                            >
                                                                {if on { "✓" } else if some { "–" } else { "" }}
                                                            </button>
                                                            <button
                                                                class="pick-name"
                                                                disabled=count == 0
                                                                on:click=move |_| {
                                                                    expanded.update(|prev| {
                                                                        if !prev.remove(&id) {
                                                                            prev.insert(id);
                                                                        }
                                                                    });
                                                                }
                                                            >
                                                                {(count > 0)
                                                                    .then(|| view! { <IconChevron /> })}
                                                                <span class="row-main">{named}</span>
                                                                <span
                                                                    class=if count == 0 {
                                                                        "row-meta idea-count none"
                                                                    } else {
                                                                        "row-meta idea-count"
                                                                    }
                                                                >
                                                                    {if unread_yet {
                                                                        "not read yet".to_string()
                                                                    } else {
                                                                        format!(
                                                                            "{count} {}",
                                                                            if count == 1 { "idea" } else { "ideas" },
                                                                        )
                                                                    }}
                                                                </span>
                                                            </button>
                                                        </div>

                                                        {opened
                                                            .then(|| {
                                                                view! {
                                                                    <ul class="pick-ideas">
                                                                        {open_row
                                                                            .ideas
                                                                            .clone()
                                                                            .into_iter()
                                                                            .map(|i| {
                                                                                let idea_id = i.idea_id;
                                                                                // Its conversation going in whole is
                                                                                // what puts it in.
                                                                                let idea_on = on
                                                                                    || picked_ideas
                                                                                        .with(|p| p.contains(&idea_id));
                                                                                let owner = open_row.clone();
                                                                                view! {
                                                                                    <li class="pick-row">
                                                                                        <button
                                                                                            class=if idea_on {
                                                                                                "tick on"
                                                                                            } else {
                                                                                                "tick"
                                                                                            }
                                                                                            aria-pressed=idea_on
                                                                                                .to_string()
                                                                                            on:click=move |_| {
                                                                                                toggle_idea(owner.clone(), idea_id)
                                                                                            }
                                                                                        >
                                                                                            {if idea_on { "✓" } else { "" }}
                                                                                        </button>
                                                                                        <span class="pick-idea-name">
                                                                                            {i.title.clone()}
                                                                                        </span>
                                                                                    </li>
                                                                                }
                                                                            })
                                                                            .collect::<Vec<_>>()}
                                                                    </ul>
                                                                }
                                                            })}
                                                    </li>
                                                }
                                            })
                                            .collect::<Vec<_>>()}
                                    </ul>
                                }
                            })}
                    </div>
                }
                .into_any());
        }
        out
    };

    let picker = move || {
        view! {
            <div class="make-picker">
                // Standing open in its own column, so the header is a heading. The
                // narrow advanced panel has no room for that and keeps the toggle.
                <button class="make-picker-head" disabled=!compact on:click=move |_| picking.update(|v| *v = !*v)>
                    {compact.then(|| view! { <IconChevron /> })}
                    {move || {
                        if nothing.get() {
                            view! { <span class="warn">"Nothing chosen"</span> }.into_any()
                        } else if everything.get() {
                            view! {
                                "Everything in " {here.get()}
                                {packed
                                    .get()
                                    .map(|p| {
                                        format!(
                                            " — {} {}",
                                            p.conversations,
                                            if p.conversations == 1 { "conversation" } else { "conversations" },
                                        )
                                    })}
                            }
                                .into_any()
                        } else {
                            view! {
                                {picked_sessions.with(HashSet::len)}
                                " "
                                {if picked_sessions.with(HashSet::len) == 1 { "conversation" } else { "conversations" }}
                                {move || {
                                    let n = picked_ideas.with(HashSet::len);
                                    (n > 0).then(|| format!(", {n} ideas"))
                                }}
                                " chosen"
                            }
                                .into_any()
                        }
                    }}
                    {move || {
                        packed
                            .get()
                            .filter(|p| p.dropped > 0)
                            .map(|p| view! { <span class="muted">" · " {p.dropped} " too old to fit"</span> })
                    }}
                </button>

                {move || {
                    (picking.get() || !compact)
                        .then(|| {
                            view! {
                                <div class="make-picker-body">
                                    <div class="row pick-all">
                                        <button
                                            class="link"
                                            on:click=move |_| {
                                                if all_on.get_untracked() {
                                                    // Deselecting everything means choosing
                                                    // nothing, which is a real state — not
                                                    // the same as "use everything".
                                                    let none = HashSet::<i64>::new();
                                                    picked_sessions.set(none.clone());
                                                    picked_ideas.set(none.clone());
                                                    leptos::task::spawn_local(async move {
                                                        maker.apply(none.clone(), none).await;
                                                    });
                                                    return;
                                                }
                                                let all = tree
                                                    .with_untracked(|t| {
                                                        t.iter().map(|c| c.session_id).collect::<HashSet<_>>()
                                                    });
                                                let every = tree
                                                    .with_untracked(|t| {
                                                        t.iter()
                                                            .flat_map(|c| c.ideas.iter().map(|i| i.idea_id))
                                                            .collect::<HashSet<_>>()
                                                    });
                                                picked_sessions.set(all.clone());
                                                picked_ideas.set(every.clone());
                                                leptos::task::spawn_local(async move {
                                                    maker.apply(all, every).await;
                                                });
                                            }
                                        >
                                            {move || if all_on.get() { "Deselect all" } else { "Select all" }}
                                        </button>
                                    </div>
                                    {groups()}
                                </div>
                            }
                        })
                }}
            </div>
        }
    };


    // Asking, with the instructions in its header and the material beside it.
    let chat_page = move || {
        view! {
            <aside class="make-chat">
                <div class="make-head">
                    // The instructions, at the top left of the chat. Pressing one
                    // fills the box below with its wording and sends it.
                    {move || (!book_mode.get()).then(preset_picker)}
                    {book_toggle()}
                </div>

                <Show
                    when=move || book_mode.get()
                    fallback=move || {
                        view! {
                            <Show when=move || ai_writing.get()>
                                <div class="make-new">
                                    <PromptHelper on_add=Callback::new(move |p: Preset| add_written_preset(p)) />
                                </div>
                            </Show>
                            <Show when=move || adding.get()>{new_preset_form()}</Show>

                            {move || {
                                error
                                    .get()
                                    .map(|e| {
                                        let refused = wants_reasoning(&e);
                                        let again = failed_ask.get_value();
                                        let shown = if refused {
                                            REASONING_REFUSED.to_string()
                                        } else {
                                            e.clone()
                                        };
                                        view! {
                                            <p class="error">
                                                {shown}
                                                {refused
                                                    .then(|| {
                                                        view! {
                                                            <button
                                                                class="btn error-action"
                                                                on:click=move |_| {
                                                                    let ask_again = again.clone();
                                                                    failed_ask.set_value(None);
                                                                    leptos::task::spawn_local(async move {
                                                                        let Ok(mut s) = get_settings().await else {
                                                                            return;
                                                                        };
                                                                        s.reasoning = true;
                                                                        s.reasoning_auto = false;
                                                                        if let Err(e) = save_settings(&s).await {
                                                                            let _ = error.try_set(Some(e));
                                                                            return;
                                                                        }
                                                                        let _ = error.try_set(None);
                                                                        if let Some((text, format, name)) = ask_again {
                                                                            maker.ask(&text, &format, name.as_deref()).await;
                                                                        }
                                                                    });
                                                                }
                                                            >
                                                                {if again.is_some() {
                                                                    "Turn reasoning on and ask again"
                                                                } else {
                                                                    "Turn reasoning on"
                                                                }}
                                                            </button>
                                                        }
                                                    })}
                                            </p>
                                        }
                                    })
                            }}
                            {move || saved.get().map(|s| view! { <p class="blurb">{s}</p> })}

                            {turns()}
                            {composer()}
                        }
                    }
                >
                    {book_panel()}
                </Show>
            </aside>

            <aside class="make-side">
                // Make / Outputs at the top right, above and inside this column.
                <div class="make-side-head">{make_views()}</div>
                {move || tree.with(|t| !t.is_empty()).then(picker)}
            </aside>
        }
    };

    view! {
        <div class=if compact { "pane-inner make" } else { "pane-inner make roomy" }>
            // Two columns where there is room: the asking on the left with the
            // instructions in its header, what it is being made from on the right.
            {move || {
                if page.get() == Page::Outputs {
                    archive_page().into_any()
                } else {
                    chat_page().into_any()
                }
            }}

            {move || {
                previewing
                    .get()
                    .map(|p| {
                        let name = p.name.clone();
                        view! {
                            <PresetPreview
                                preset=p
                                on_close=Callback::new(move |()| previewing.set(None))
                                on_start=Callback::new(move |(prompt, format): (String, String)| {
                                    previewing.set(None);
                                    let name = name.clone();
                                    leptos::task::spawn_local(async move {
                                        maker.ask(&prompt, &format, Some(&name)).await;
                                    });
                                })
                            />
                        }
                    })
            }}

            {move || {
                opening
                    .get()
                    .map(|o| {
                        // Held in a `StoredValue`: the sheet draws its children
                        // through an `Fn`, so the output has to be cloned rather
                        // than moved out once.
                        let held = StoredValue::new(o);
                        view! {
                            <Sheet on_close=Callback::new(move |()| opening.set(None))>
                                <OutputFile
                                    output=held.get_value()
                                    compact=compact
                                    on_close=Callback::new(move |()| {
                                        opening.set(None);
                                        leptos::task::spawn_local(async move {
                                            if let Ok(os) = list_make_outputs(folder).await {
                                                let _ = output_count
                                                    .try_set(os.iter().filter(|o| !o.archived).count());
                                            }
                                        });
                                    })
                                />
                            </Sheet>
                        }
                    })
            }}
        </div>
    }
}
