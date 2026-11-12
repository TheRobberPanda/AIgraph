//! Everything a folder has been made into, and the page where it is worked on.
//! Was `Outputs.tsx`.
//!
//! A Make answer used to live and die in the conversation that produced it: the
//! full text sat in the thread, and finding last week's essay meant scrolling
//! last week's asks. Here each one is a document with the conversations it came
//! from beside it — shown the way its file will look, and changed by telling the
//! model what to change.
//!
//! The one binding outside `shared`: opening a written file with the system's
//! own handler, through `tauri::open_path`.

use std::time::Duration;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::JsCast;

use crate::components::deep::ConversationFile;
use crate::components::kit::Sheet;
use crate::components::lists::{ContextMenu, MenuItem};
use crate::components::markdown::Markdown;
use crate::format::short_date;
use crate::icons::{IconClose, IconMaximize, IconSend, IconStop};
use crate::local::{frame, listen_dom};
use crate::shared::chat::set_session_archived;
use crate::shared::compose::{
    clear_output_thread, delete_make_output, list_make_outputs, revise_make_output, save_document,
    set_make_output_archived, stop_generation, update_make_output, ExportedFile, MakeOutput,
    MakeOutputSource,
};
use crate::shared::document::{parse_blocks, to_deck, Block, Slide};
use crate::shared::hooks::{use_remembered_text, use_undoable};
use crate::shared::settings::{format_ext, format_label};
use crate::shared::small::restore_trashed;
use crate::tauri::{open_path, pick_save};

/// Open a file an export command wrote, in whatever the system opens that kind
/// of file with.
fn open_written(path: String) {
    leptos::task::spawn_local(async move {
        let _ = open_path(&path).await;
    });
}

// ---------------------------------------------------------------- the page

/// A miniature of the document itself.
///
/// Not a summary of it — the first headings and lines, at the size they can be
/// read at in a tile. A deck is drawn as its first slides, a document as its
/// opening page; the same parse the file writers use, so the thumbnail and the
/// file cannot disagree.
#[component]
pub fn DocThumb(content: String, format: String, title: String) -> impl IntoView {
    if format == "pptx" {
        let (deck_title, slides) = to_deck(&content, &title);
        let first: Option<Slide> = slides.into_iter().next();
        let name = if deck_title.trim().is_empty() {
            if title.trim().is_empty() { "Untitled".to_string() } else { title.clone() }
        } else {
            deck_title
        };
        let head = first.as_ref().map(|s| s.head.clone()).unwrap_or_default();
        let lines: Vec<(String, bool)> =
            first.map(|s| s.lines.into_iter().take(4).collect()).unwrap_or_default();
        return view! {
            <span class="thumb thumb-deck" aria-hidden="true">
                <span class="thumb-slide is-title">{name}</span>
                <span class="thumb-slide">
                    {(!head.is_empty()).then(|| view! { <span class="thumb-h">{head}</span> })}
                    {lines
                        .into_iter()
                        .map(|(line, bullet)| {
                            view! {
                                <span class="thumb-line">
                                    {if bullet { "· ".to_string() } else { String::new() }}{line}
                                </span>
                            }
                        })
                        .collect::<Vec<_>>()}
                </span>
            </span>
        }
        .into_any();
    }
    let blocks: Vec<Block> = parse_blocks(&content).into_iter().take(11).collect();
    view! {
        <span class="thumb thumb-page" aria-hidden="true">
            {blocks
                .into_iter()
                .map(|b| {
                    match b {
                        Block::Heading { level, text } => {
                            view! { <span class=format!("thumb-h h{level}")>{text}</span> }.into_any()
                        }
                        Block::Bullet(text) => view! { <span class="thumb-line">"· " {text}</span> }.into_any(),
                        Block::Para(text) => view! { <span class="thumb-para">{text}</span> }.into_any(),
                    }
                })
                .collect::<Vec<_>>()}
        </span>
    }
    .into_any()
}

/// One file a model's export command wrote, named and openable.
#[component]
pub fn ExportFiles(files: Vec<ExportedFile>) -> impl IntoView {
    (!files.is_empty()).then(|| {
        view! {
            <div class="make-exports">
                {files
                    .into_iter()
                    .map(|f| {
                        let go = f.path.clone();
                        view! {
                            <button class="make-export" data-tip=f.path.clone() on:click=move |_| open_written(go.clone())>
                                <span class="make-export-kind">{f.format.to_lowercase()}</span>
                                <span class="row-main">{f.name}</span>
                                <span class="row-meta">"open"</span>
                            </button>
                        }
                    })
                    .collect::<Vec<_>>()}
            </div>
        }
    })
}

/// Everything a folder has been made into, as tiles.
///
/// The archived ones are only ever a different list: the flag picks which, so
/// the same drawing serves both and nothing is shown that was put away.
#[component]
pub fn MakeOutputs(
    folder: Option<i64>,
    #[prop(optional)] compact: bool,
    /// Told when a document is opened or closed, so the page can drop its tabs.
    #[prop(optional)]
    on_open_change: Option<Callback<bool>>,
    /// An output the bar asked to open, once.
    #[prop(optional)]
    open_id: Option<Signal<Option<i64>>>,
    #[prop(optional)] on_open_consumed: Option<Callback<()>>,
    /// Ask again with the same prompt, filing the result as a new output.
    #[prop(optional)]
    on_retry: Option<Callback<MakeOutput>>,
    /// Whether the archived ones are showing. Owned by the page, so the toggle
    /// can sit up beside the Make/Outputs buttons rather than over the grid.
    show_archived: bool,
    /// How many are archived and current, so the page's toggle can say so.
    #[prop(optional)]
    on_counts: Option<Callback<(i64, i64)>>,
) -> impl IntoView {
    let outputs = RwSignal::new(Vec::<MakeOutput>::new());
    let error = RwSignal::new(None::<String>);
    // The one being worked on.
    let open = RwSignal::new(None::<i64>);
    // Right-clicked tile, and where.
    let menu = RwSignal::new(None::<(f64, f64, MakeOutput)>);
    // The title being renamed in place.
    let renaming = RwSignal::new(None::<(i64, String)>);

    let refresh = move || {
        leptos::task::spawn_local(async move {
            match list_make_outputs(folder).await {
                Ok(os) => {
                    let _ = outputs.try_set(os);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    refresh();

    let shown = Memo::new(move |_| {
        outputs.with(|all| all.iter().filter(|o| o.archived == show_archived).cloned().collect::<Vec<_>>())
    });
    let counts = Memo::new(move |_| {
        let archived = outputs.with(|all| all.iter().filter(|o| o.archived).count());
        let current = outputs.with(Vec::len) - archived;
        (archived as i64, current as i64)
    });
    Effect::new(move |_| {
        let (archived, current) = counts.get();
        if let Some(cb) = on_counts {
            cb.run((archived, current));
        }
    });

    // Opened on request from the bar — the result of a make that finished while
    // this tab was elsewhere.
    if let Some(open_id) = open_id {
        Effect::new(move |_| {
            let Some(id) = open_id.get() else { return };
            open.set(Some(id));
            if let Some(cb) = on_open_change {
                cb.run(true);
            }
            if let Some(cb) = on_open_consumed {
                cb.run(());
            }
        });
    }

    let commit_rename = move |id: i64| {
        let edit = renaming.get_untracked();
        renaming.set(None);
        let Some((_, typed)) = edit else { return };
        let name = typed.trim().to_string();
        if name.is_empty() {
            return;
        }
        leptos::task::spawn_local(async move {
            let Some(output) = outputs
                .try_with_untracked(|all| all.iter().find(|o| o.id == id).cloned())
                .flatten()
            else {
                return;
            };
            if name == output.title {
                return;
            }
            if let Err(e) = update_make_output(id, &output.content, Some(&name)).await {
                let _ = error.try_set(Some(e));
                return;
            }
            refresh();
        });
    };

    let page = move || {
        let finger = open.get();
        if let Some(o) = outputs.with(|all| all.iter().find(|o| Some(o.id) == finger).cloned()) {
            return view! {
                <OutputFile
                    output=o
                    compact=compact
                    on_close=Callback::new(move |()| {
                        open.set(None);
                        if let Some(cb) = on_open_change {
                            cb.run(false);
                        }
                        refresh();
                    })
                />
            }
            .into_any();
        }

        let tiles = view! {
            <ul class="outputs-grid">
                {shown
                    .get()
                    .into_iter()
                    .map(|o| {
                        let id = o.id;
                        // The two branches are closures under a `Show` rather than
                        // one closure choosing between them: a closure that read the
                        // typed name would rebuild the field on every keystroke and
                        // take the caret with it.
                        let field = move || {
                            view! {
                                <input
                                    class="field output-tile-rename"
                                    autofocus="autofocus"
                                    aria-label="Rename this output"
                                    prop:value=move || renaming.get().map(|(_, v)| v).unwrap_or_default()
                                    on:input=move |e| {
                                        let v = event_target_value(&e);
                                        renaming.set(Some((id, v)));
                                    }
                                    on:blur=move |_| commit_rename(id)
                                    on:keydown=move |e: ev::KeyboardEvent| {
                                        if e.key() == "Escape" {
                                            renaming.set(None);
                                        }
                                        if e.key() == "Enter" {
                                            e.prevent_default();
                                            commit_rename(id);
                                        }
                                    }
                                />
                            }
                        };
                        let tile = move || {
                            let o = o.clone();
                            let pick = o.clone();
                            view! {
                                <button
                                    class=if o.archived { "output-tile archived" } else { "output-tile" }
                                    on:contextmenu=move |e: ev::MouseEvent| {
                                        e.prevent_default();
                                        menu
                                            .set(
                                                Some((
                                                    f64::from(e.client_x()),
                                                    f64::from(e.client_y()),
                                                    pick.clone(),
                                                )),
                                            );
                                    }
                                    on:click=move |_| {
                                        if let Some(cb) = on_open_change {
                                            cb.run(true);
                                        }
                                        open.set(Some(id));
                                    }
                                >
                                    <span class="output-thumb">
                                        <DocThumb
                                            content=o.content.clone()
                                            format=o.format.clone()
                                            title=if o.title.is_empty() {
                                                "Untitled".to_string()
                                            } else {
                                                o.title.clone()
                                            }
                                        />
                                    </span>
                                    <span class="output-tile-name">
                                        {if o.title.is_empty() {
                                            "Untitled".to_string()
                                        } else {
                                            o.title.clone()
                                        }}
                                    </span>
                                    <span class="output-tile-meta">{tile_meta(&o)}</span>
                                    {o.archived
                                        .then(|| view! { <span class="output-tile-tag">"archived"</span> })}
                                </button>
                            }
                        };
                        view! {
                            <li>
                                <Show
                                    when=move || renaming.get().is_some_and(|(at, _)| at == id)
                                    fallback=move || tile()
                                >
                                    {move || field()}
                                </Show>
                            </li>
                        }
                    })
                    .collect::<Vec<_>>()}
            </ul>
        };

        view! {
            <div class="pane-inner outputs-page">
                {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
                {if shown.with(Vec::is_empty) {
                    view! {
                        <p class="empty">
                            <strong>
                                {if show_archived { "Nothing archived." } else { "Nothing made yet." }}
                            </strong>
                            <span class="muted">
                                {if show_archived {
                                    "Outputs you put out of the way turn up here."
                                } else {
                                    "What comes out of a request on the Make tab is kept here, with the conversations it came from."
                                }}
                            </span>
                        </p>
                    }
                        .into_any()
                } else {
                    tiles.into_any()
                }}

                {move || {
                    menu.get()
                        .map(|(x, y, o)| {
                            let id = o.id;
                            let title = o.title.clone();
                            let archived = o.archived;
                            let again = o.clone();
                            view! {
                                <ContextMenu
                                    x=x
                                    y=y
                                    on_close=Callback::new(move |()| menu.set(None))
                                    items=vec![
                                        MenuItem::new(
                                            "Rename",
                                            Callback::new(move |()| renaming.set(Some((id, title.clone())))),
                                        ),
                                        MenuItem::new(
                                            "Re-try — make a new file",
                                            Callback::new(move |()| {
                                                if let Some(cb) = on_retry {
                                                    cb.run(again.clone());
                                                }
                                            }),
                                        ),
                                        {
                                            let item = MenuItem::new(
                                                if archived { "Unarchive" } else { "Archive" },
                                                Callback::new(move |()| {
                                                    leptos::task::spawn_local(async move {
                                                        if let Err(e) = set_make_output_archived(id, !archived).await {
                                                            let _ = error.try_set(Some(e));
                                                        }
                                                        refresh();
                                                    });
                                                }),
                                            );
                                            // Putting something away is redoable; taking it
                                            // back out needs no second question.
                                            if archived {
                                                item
                                            } else {
                                                item.confirm("Yes, archive it")
                                            }
                                        },
                                        MenuItem::new(
                                            "Delete",
                                            Callback::new(move |()| {
                                                leptos::task::spawn_local(async move {
                                                    if let Err(e) = delete_make_output(id).await {
                                                        let _ = error.try_set(Some(e));
                                                    }
                                                    refresh();
                                                });
                                            }),
                                        )
                                        .danger()
                                        .confirm("Yes, move it to the trash"),
                                    ]
                                />
                            }
                        })
                }}
            </div>
        }
        .into_any()
    };

    view! { {page} }
}

/// A tile's one quiet line: when it was made, and how much of it there was.
fn tile_meta(o: &MakeOutput) -> String {
    let mut parts = Vec::new();
    if !o.created_at.is_empty() {
        parts.push(short_date(&o.created_at));
    }
    if !o.sessions.is_empty() {
        parts.push(if o.sessions.len() == 1 {
            "from 1 conversation".to_string()
        } else {
            format!("from {} conversations", o.sessions.len())
        });
    }
    parts.join(" · ")
}

// ---------------------------------------------------------------- the file

/// One instruction given to the model, and what came of it.
#[derive(Clone, Debug, PartialEq)]
struct Said {
    you: String,
    excerpts: Vec<String>,
    /// "working", "done", or the error it failed with.
    outcome: String,
    /// Files the revision's export command wrote, if any.
    files: Option<Vec<ExportedFile>>,
    /// Why one of those exports did not land, when it did not.
    export_error: Option<String>,
}

/// A passage shortened to fit a chip or a quote in the chat.
fn clip(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let head: String = flat.chars().take(max).collect();
    format!("{}…", head.trim_end())
}

/// The instruction as the model receives it: the passages pointed at, then what
/// was asked about them. The model revises the whole document either way — this
/// only tells it where to look.
fn with_excerpts(said: &str, excerpts: &[String]) -> String {
    if excerpts.is_empty() {
        return said.to_string();
    }
    let quoted = excerpts
        .iter()
        .enumerate()
        .map(|(i, x)| {
            let flat = x.split_whitespace().collect::<Vec<_>>().join(" ");
            if excerpts.len() > 1 {
                format!("> [{}] {flat}", i + 1)
            } else {
                format!("> {flat}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    format!("These parts of the document are what this is about:\n{quoted}\n\n{said}")
}

/// A small dropdown that hangs off a label in the output's header — the
/// conversations it came from, or what it was asked for.
///
/// These used to stand in the page as a row of chips and a folded panel, taking
/// a band of height above the document whether or not they were being read. As
/// a dropdown beside the title they cost no space until opened.
#[component]
fn HeadMenu(
    #[prop(into)] label: Signal<String>,
    #[prop(optional, into)] tip: Option<String>,
    /// Give the trigger and its panel more room — the prompt needs it.
    #[prop(optional)]
    wide: bool,
    children: ChildrenFn,
) -> impl IntoView {
    let open = RwSignal::new(false);
    let root = NodeRef::<html::Div>::new();

    Effect::new(move |_| {
        if !open.get() {
            return;
        }
        let doc: web_sys::EventTarget = document().into();
        listen_dom(&doc, "mousedown", None, move |e| {
            let inside = root.try_get_untracked().flatten().is_some_and(|r| {
                let target = e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
                r.contains(target.as_ref())
            });
            if !inside {
                let _ = open.try_set(false);
            }
        });
        listen_dom(&doc, "keydown", None, move |e| {
            if e.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|k| k.key() == "Escape") {
                let _ = open.try_set(false);
            }
        });
    });

    let kids = children.clone();
    view! {
        <div class="pick" node_ref=root>
            <button
                class=move || {
                    let mut c = String::from(if open.get() { "pick-head open" } else { "pick-head" });
                    if wide {
                        c.push_str(" pick-head-wide");
                    }
                    c
                }
                on:click=move |_| open.update(|o| *o = !*o)
                data-tip=tip
                aria-haspopup="true"
                aria-expanded=move || open.get().to_string()
            >
                <span class="pick-label">{move || label.get()}</span>
                <span class="pick-caret" aria-hidden="true"></span>
            </button>
            {move || open.get().then(|| view! { <div class="pick-list output-menu">{kids()}</div> })}
        </div>
    }
}

/// Keep the typed text in the record, if it differs. True when nothing is left
/// unsaved.
async fn keep_text(
    current: RwSignal<MakeOutput>,
    text: RwSignal<String>,
    kept: RwSignal<bool>,
    error: RwSignal<Option<String>>,
) -> bool {
    // Reached from async code, so the signals may be gone by now.
    let (Some(now), Some(typed)) = (current.try_get_untracked(), text.try_get_untracked()) else {
        return false;
    };
    if typed == now.content {
        return true;
    }
    match update_make_output(now.id, &typed, None).await {
        Ok(()) => {
            let _ = current.try_update(|c| c.content = typed.clone());
            let _ = kept.try_set(true);
            set_timeout(
                move || {
                    let _ = kept.try_set(false);
                },
                Duration::from_millis(2500),
            );
            true
        }
        Err(e) => {
            let _ = error.try_set(Some(e));
            false
        }
    }
}

/// The passage just selected, if any.
///
/// Selecting is the act: the passage joins the change being built, in the order
/// it was selected. Read a frame after the pointer comes up, because at that
/// moment the selection is not always final yet, and a drag read too early
/// offered nothing.
fn picked_text(
    editing: bool,
    in_field: bool,
    area: Option<&web_sys::HtmlTextAreaElement>,
    box_: Option<&web_sys::HtmlDivElement>,
) -> String {
    let mut picked = String::new();
    if editing && in_field {
        if let Some(ta) = area {
            let start = ta.selection_start().ok().flatten().unwrap_or(0) as usize;
            let end = ta.selection_end().ok().flatten().unwrap_or(0) as usize;
            let value: Vec<u16> = ta.value().encode_utf16().collect();
            if start < end && end <= value.len() {
                picked = String::from_utf16_lossy(&value[start..end]);
            }
        }
    } else if let Some(sel) = window().get_selection().ok().flatten() {
        let inside = box_.is_some_and(|b| {
            sel.anchor_node().is_some_and(|n| b.contains(Some(&n)))
                && sel.focus_node().is_some_and(|n| b.contains(Some(&n)))
        });
        if inside && !sel.is_collapsed() {
            picked = sel.to_string().into();
        }
    }
    picked.trim().to_string()
}

/// One output, open: the document as its file will look, in a viewer of its own,
/// and beside it a chat that changes it.
///
/// A PDF or Word document reads as pages, a deck as slides — the same slides the
/// saved file will have. Markdown is the one format that is its own text, so it
/// is the one that can be edited by hand as well. Any of them can be pointed at:
/// select a passage, add it to the chat, add another, and the instruction goes
/// with all of them attached.
#[component]
pub fn OutputFile(
    output: MakeOutput,
    /// The advanced Make panel is narrow; the chat goes under the document.
    #[prop(optional)]
    compact: bool,
    on_close: Callback<()>,
) -> impl IntoView {
    let current = RwSignal::new(output.clone());
    let text = RwSignal::new(output.content.clone());
    let undo_text = use_undoable(text);
    // Markdown only: the text itself rather than the reading of it.
    let editing = RwSignal::new(false);
    let draft = use_remembered_text(Signal::derive({
        let id = output.id;
        move || format!("draft.output.{id}")
    }));
    let undo_draft = use_undoable(draft);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let kept = RwSignal::new(false);
    // The document viewer taken over the screen.
    let maximized = RwSignal::new(false);
    // The title being renamed by hand.
    let naming = RwSignal::new(false);
    let name_draft = RwSignal::new(String::new());
    // Set when the rename was abandoned, so the blur that follows keeps quiet.
    let skip_rename = StoredValue::new(false);
    // A conversation this was made out of, opened whole over the file.
    let source = RwSignal::new(None::<i64>);
    // A source that is archived or in the trash, waiting on a decision to bring
    // it back before it can be opened.
    let recover = RwSignal::new(None::<MakeOutputSource>);
    // Passages pointed at, in the order they were selected, waiting to go with
    // the next instruction. Sending empties them, so the next selection begins
    // the next change.
    let excerpts = RwSignal::new(Vec::<String>::new());
    let log = RwSignal::new(Vec::<Said>::new());
    let viewer = NodeRef::<html::Div>::new();
    let edit_area = NodeRef::<html::Textarea>::new();
    let log_end = NodeRef::<html::Div>::new();

    Effect::new(move |_| {
        log.track();
        if let Some(el) = log_end.get() {
            let opts = web_sys::ScrollIntoViewOptions::new();
            opts.set_block(web_sys::ScrollLogicalPosition::Nearest);
            el.scroll_into_view_with_scroll_into_view_options(&opts);
        }
    });

    // The text grows the page rather than scrolling inside it: the viewer
    // already scrolls, and a second scroll inside the first hides the text that
    // wrapped past the row count.
    Effect::new(move |_| {
        let _ = (text.get(), editing.get());
        if let Some(ta) = edit_area.get() {
            // Through `web_sys`, whose `style()` is the element's own; the
            // Leptos wrapper has a `style(..)` that sets the attribute.
            let el: &web_sys::HtmlElement = &ta;
            let _ = el.style().set_property("height", "auto");
            let high = el.scroll_height();
            let _ = el.style().set_property("height", &format!("{high}px"));
        }
    });

    let format = Signal::derive(move || current.get().format);
    let editable = Signal::derive(move || format.get() == "markdown");
    let dirty = Signal::derive(move || text.get() != current.get().content);
    let deck = Memo::new(move |_| {
        if format.get() == "pptx" {
            Some(to_deck(&text.get(), &current.get().title))
        } else {
            None
        }
    });

    let rename = move || {
        naming.set(false);
        if skip_rename.get_value() {
            skip_rename.set_value(false);
            return;
        }
        let next = name_draft.get_untracked().trim().to_string();
        if next.is_empty() || next == current.get_untracked().title {
            return;
        }
        leptos::task::spawn_local(async move {
            let (Some(now), Some(body)) = (current.try_get_untracked(), text.try_get_untracked())
            else {
                return;
            };
            let id = now.id;
            match update_make_output(id, &body, Some(&next)).await {
                Ok(()) => {
                    let _ = current.try_update(|c| {
                        c.title = next;
                        c.content = body;
                    });
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    let revise = move || {
        let said = draft.get_untracked().trim().to_string();
        if said.is_empty() || busy.get_untracked() {
            return;
        }
        leptos::task::spawn_local(async move {
            let _ = error.try_set(None);
            // The model revises the saved copy, so hand edits are kept first
            // rather than silently written over.
            if !keep_text(current, text, kept, error).await {
                return;
            }
            let Some(using) = excerpts.try_get_untracked() else { return };
            let _ = busy.try_set(true);
            let _ = draft.try_set(String::new());
            // The passages pointed at are handed to this change and to nothing
            // after it: the next selection begins a new change, in its own order.
            let _ = excerpts.try_set(Vec::new());
            let _ = log.try_update(|l| {
                l.push(Said {
                    you: said.clone(),
                    excerpts: using.clone(),
                    outcome: "working".to_string(),
                    files: None,
                    export_error: None,
                });
            });
            let settle = |outcome: String,
                          files: Option<Vec<ExportedFile>>,
                          export_error: Option<String>| {
                let _ = log.try_update(|l| {
                    if let Some(last) = l.last_mut() {
                        last.outcome = outcome;
                        if files.is_some() {
                            last.files = files;
                        }
                        if export_error.is_some() {
                            last.export_error = export_error;
                        }
                    }
                });
            };
            let Some(id) = current.try_get_untracked().map(|c| c.id) else { return };
            match revise_make_output(id, &with_excerpts(&said, &using)).await {
                Ok(r) => {
                    let _ = current.try_set(r.output.clone());
                    let _ = text.try_set(r.output.content.clone());
                    settle("done".to_string(), Some(r.exports), r.export_error);
                }
                Err(e) => {
                    settle(e, None, None);
                    // Given back, so a failed ask is not a lost one.
                    let _ = draft.try_set(said);
                    let _ = excerpts.try_set(using);
                }
            }
            let _ = busy.try_set(false);
        });
    };

    let start_over = move || {
        let id = current.get_untracked().id;
        leptos::task::spawn_local(async move {
            match clear_output_thread(id).await {
                Ok(()) => {
                    let _ = log.try_set(Vec::new());
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    let save_as = move || {
        let now = current.get_untracked();
        let which = now.format.clone();
        let stem = {
            let base = if now.title.is_empty() { "made".to_string() } else { now.title.clone() };
            base.replace(['/', '\\', '?', '%', '*', ':', '|', '"', '<', '>'], "-")
        };
        leptos::task::spawn_local(async move {
            let Some(path) = pick_save(json!({
                "title": "Save this",
                "defaultPath": format!("{stem}.{}", format_ext(&which)),
                "filters": [{ "name": format_label(&which), "extensions": [format_ext(&which)] }],
            }))
            .await
            else {
                return;
            };
            match save_document(&path, &now.content, &which, if now.title.is_empty() { &stem } else { &now.title }).await
            {
                Ok(_) => {}
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    let remove = move || {
        let id = current.get_untracked().id;
        leptos::task::spawn_local(async move {
            match delete_make_output(id).await {
                Ok(()) => on_close.run(()),
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    // Put a source conversation back, then open it. Only after it is back on its
    // feet is the reader dropped into it, since a file fetched for a session
    // that does not exist yet would show nothing.
    let recover_source = move |s: MakeOutputSource| {
        leptos::task::spawn_local(async move {
            let done = if s.status == "archived" {
                set_session_archived(s.session_id, false).await
            } else if s.status == "trashed" {
                match s.trash_id {
                    Some(id) => restore_trashed(id).await,
                    None => Ok(()),
                }
            } else {
                Ok(())
            };
            match done {
                Ok(()) => {
                    let _ = recover.try_set(None);
                    let _ = source.try_set(Some(s.session_id));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    let notice_selection = move |e: ev::MouseEvent| {
        let in_field = {
            let area = edit_area.get_untracked();
            let target = e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
            match (area, target) {
                (Some(ta), Some(t)) => ta.is_same_node(Some(&t)),
                _ => false,
            }
        };
        frame(move || {
            let (Some(editing), Some(area), Some(viewer)) = (
                editing.try_get_untracked(),
                edit_area.try_get_untracked(),
                viewer.try_get_untracked(),
            ) else {
                return;
            };
            let inserted = picked_text(editing, in_field, area.as_ref(), viewer.as_ref());
            if inserted.is_empty() {
                return;
            }
            let _ = excerpts.try_update(|xs| {
                if !xs.contains(&inserted) {
                    xs.push(inserted);
                }
            });
        });
    };

    let sources = move || {
        let now = current.get();
        now.sessions
            .into_iter()
            .map(|s| {
                let missing = s.status == "missing";
                let tip = match s.status.as_str() {
                    "missing" => Some(
                        "This conversation can no longer be found and cannot be recovered".to_string(),
                    ),
                    "archived" => Some("This conversation was archived — open it or recover it".to_string()),
                    "trashed" => Some("This conversation was deleted — open it or recover it".to_string()),
                    _ => None,
                };
                let go = s.clone();
                let state = match s.status.as_str() {
                    "archived" => Some(("archived", "archived")),
                    "trashed" => Some(("trashed", "deleted")),
                    "missing" => Some(("missing", "not found")),
                    _ => None,
                };
                view! {
                    <button
                        class=format!("pick-option source-{}", s.status)
                        aria-disabled=if missing { "true" } else { "false" }
                        data-tip=tip
                        on:click=move |_| {
                            if go.status == "missing" {
                                return;
                            }
                            if go.status == "active" {
                                source.set(Some(go.session_id));
                            } else {
                                recover.set(Some(go.clone()));
                            }
                        }
                    >
                        <span class="pick-label">{s.title}</span>
                        {state
                            .map(|(kind, word)| {
                                view! { <span class=format!("source-state {kind}")>{word}</span> }
                            })}
                    </button>
                }
            })
            .collect::<Vec<_>>()
    };

    view! {
        <div
            class=move || {
                format!(
                    "pane-inner output-file{}{}",
                    if compact { "" } else { " divided" },
                    if maximized.get() { " maximized" } else { "" },
                )
            }
        >
            {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

            // The document on the left, the conversation that changes it on the
            // right. The narrow advanced panel stacks them.
            <div class="output-split">
                <div class="output-reading">
                    <div class="doc-toolbar">
                        <button class="btn" on:click=move |_| on_close.run(())>"← Back"</button>
                        {move || {
                            if naming.get() {
                                view! {
                                    <input
                                        class="field output-title-input"
                                        autofocus="autofocus"
                                        aria-label="The title"
                                        prop:value=move || name_draft.get()
                                        on:input=move |e| name_draft.set(event_target_value(&e))
                                        on:blur=move |_| rename()
                                        on:keydown=move |e: ev::KeyboardEvent| {
                                            if e.key() == "Enter" {
                                                e.prevent_default();
                                                rename();
                                            } else if e.key() == "Escape" {
                                                skip_rename.set_value(true);
                                                naming.set(false);
                                            }
                                        }
                                    />
                                }
                                    .into_any()
                            } else {
                                view! {
                                    <span
                                        class="output-head-title"
                                        data-tip="Double-click to rename"
                                        on:dblclick=move |_| {
                                            skip_rename.set_value(false);
                                            name_draft.set(current.get_untracked().title);
                                            naming.set(true);
                                        }
                                    >
                                        {move || {
                                            let title = current.get().title;
                                            if title.is_empty() { "Untitled".to_string() } else { title }
                                        }}
                                    </span>
                                }
                                    .into_any()
                            }
                        }}
                        <Show when=move || !current.get().sessions.is_empty()>
                            <HeadMenu
                                label=Signal::derive(move || {
                                    let n = current.get().sessions.len();
                                    if n == 1 {
                                        "from 1 conversation".to_string()
                                    } else {
                                        format!("from {n} conversations")
                                    }
                                })
                                tip="The conversations this was made from"
                            >
                                {sources}
                            </HeadMenu>
                        </Show>
                        <Show when=move || !current.get().prompt.is_empty()>
                            <HeadMenu label="Prompt used" tip="The instruction behind this" wide=true>
                                <div class="output-prompt-body">
                                    <Markdown text=current.get().prompt.clone() />
                                </div>
                            </HeadMenu>
                        </Show>
                        <span class="spacer"></span>
                        {move || {
                            deck.get()
                                .map(|(_, slides)| {
                                    view! {
                                        <span class="muted doc-count">
                                            {format!("{} slides", slides.len() + 1)}
                                        </span>
                                    }
                                })
                        }}
                        <Show when=move || editable.get()>
                            <button
                                class=move || if editing.get() { "btn on" } else { "btn" }
                                on:click=move |_| editing.update(|v| *v = !*v)
                            >
                                {move || if editing.get() { "Reading view" } else { "Edit text" }}
                            </button>
                            <Show when=move || dirty.get() || kept.get()>
                                <button
                                    class="btn"
                                    disabled=move || !dirty.get()
                                    on:click=move |_| {
                                        leptos::task::spawn_local(async move {
                                            keep_text(current, text, kept, error).await;
                                        });
                                    }
                                >
                                    {move || if kept.get() && !dirty.get() { "Kept" } else { "Keep changes" }}
                                </button>
                            </Show>
                        </Show>
                        <button
                            class=move || if maximized.get() { "btn on" } else { "btn" }
                            aria-pressed=move || maximized.get().to_string()
                            data-tip=move || {
                                if maximized.get() {
                                    "Give the preview back its column"
                                } else {
                                    "Take the preview over the screen"
                                }
                            }
                            on:click=move |_| maximized.update(|v| *v = !*v)
                        >
                            <IconMaximize />
                        </button>
                        <button class="btn" data-tip="Write this file out" on:click=move |_| save_as()>
                            "Export"
                        </button>
                        <button class="btn subtle danger" on:click=move |_| remove()>
                            "Delete"
                        </button>
                    </div>

                    <div
                        node_ref=viewer
                        class=move || {
                            if deck.with(Option::is_some) {
                                "doc-viewer doc-viewer-deck"
                            } else {
                                "doc-viewer"
                            }
                        }
                        on:mouseup=notice_selection
                    >
                        {move || {
                            if let Some((title, slides)) = deck.get() {
                                return view! {
                                    <div class="deck">
                                        <section class="slide slide-title">
                                            <h1>{if title.is_empty() { "Untitled".to_string() } else { title }}</h1>
                                            <span class="slide-no">"1"</span>
                                        </section>
                                        {slides
                                            .into_iter()
                                            .enumerate()
                                            .map(|(i, s)| {
                                                view! {
                                                    <section class="slide">
                                                        {(!s.head.is_empty())
                                                            .then(|| view! { <h2>{s.head}</h2> })}
                                                        <ul>
                                                            {s
                                                                .lines
                                                                .into_iter()
                                                                .map(|(line, bullet)| {
                                                                    view! {
                                                                        <li class=if bullet {
                                                                            ""
                                                                        } else {
                                                                            "slide-para"
                                                                        }>{line}</li>
                                                                    }
                                                                })
                                                                .collect::<Vec<_>>()}
                                                        </ul>
                                                        <span class="slide-no">{i + 2}</span>
                                                    </section>
                                                }
                                            })
                                            .collect::<Vec<_>>()}
                                    </div>
                                }
                                    .into_any();
                            }
                            if editable.get() && editing.get() {
                                return view! {
                                    <div class="doc-page doc-md">
                                        <textarea
                                            node_ref=edit_area
                                            class="doc-edit"
                                            aria-label="The text"
                                            spellcheck="false"
                                            prop:value=move || text.get()
                                            on:input=move |e| text.set(event_target_value(&e))
                                            on:keydown=move |e: ev::KeyboardEvent| {
                                                undo_text(&e);
                                            }
                                        ></textarea>
                                    </div>
                                }
                                    .into_any();
                            }
                            view! {
                                <article class=if editable.get() { "doc-page doc-md" } else { "doc-page" }>
                                    <Markdown text=Signal::derive(move || text.get()) />
                                </article>
                            }
                            .into_any()
                        }}
                    </div>
                </div>

                <aside class="output-chat-col">
                    <div class="output-log">
                        {move || {
                            if log.with(Vec::is_empty) {
                                return view! {
                                    <p class="blurb output-hint">
                                        "Tell the model what to change. Select a passage and it joins the \
                                         change in the order it was picked — point at as many parts as you \
                                         like before sending. Once sent, the next selection starts the \
                                         next change."
                                    </p>
                                }
                                    .into_any();
                            }
                            log.get()
                                .into_iter()
                                .map(|s| {
                                    let failed = s.outcome != "working" && s.outcome != "done";
                                    view! {
                                        <div class="output-said">
                                            <div class="output-you">
                                                {(!s.excerpts.is_empty())
                                                    .then(|| {
                                                        view! {
                                                            <div class="output-quotes">
                                                                {s
                                                                    .excerpts
                                                                    .iter()
                                                                    .enumerate()
                                                                    .map(|(j, x)| {
                                                                        view! {
                                                                            <blockquote>
                                                                                <span class="output-quote-no">{j + 1}</span>
                                                                                {clip(x, 140)}
                                                                            </blockquote>
                                                                        }
                                                                    })
                                                                    .collect::<Vec<_>>()}
                                                            </div>
                                                        }
                                                    })}
                                                <p>{s.you.clone()}</p>
                                            </div>
                                            <p class=if failed { "output-reply failed" } else { "output-reply" }>
                                                {if s.outcome == "working" {
                                                    view! {
                                                        <span class="spinner" aria-hidden="true"></span>
                                                        " Rewriting the document…"
                                                    }
                                                        .into_any()
                                                } else if s.outcome == "done" {
                                                    "Rewrote the document.".into_any()
                                                } else {
                                                    s.outcome.clone().into_any()
                                                }}
                                            </p>
                                            {s.export_error
                                                .clone()
                                                .map(|e| view! { <p class="error">{e}</p> })}
                                            {s.files.clone().map(|f| view! { <ExportFiles files=f /> })}
                                        </div>
                                    }
                                })
                                .collect::<Vec<_>>()
                                .into_any()
                        }}
                        <div node_ref=log_end></div>
                    </div>

                    <div class="composer-box output-chat">
                        {move || {
                            (!excerpts.with(Vec::is_empty))
                                .then(|| {
                                    view! {
                                        <div class="output-chips">
                                            {excerpts
                                                .get()
                                                .into_iter()
                                                .enumerate()
                                                .map(|(i, x)| {
                                                    view! {
                                                        <span class="output-chip" title=x.clone()>
                                                            <i class="output-chip-no">{i + 1}</i>
                                                            <span>{clip(&x, 60)}</span>
                                                            <button
                                                                aria-label="Take this passage out"
                                                                data-tip="Take this out"
                                                                on:click=move |_| {
                                                                    excerpts.update(|xs| {
                                                                        if i < xs.len() {
                                                                            xs.remove(i);
                                                                        }
                                                                    });
                                                                }
                                                            >
                                                                <IconClose />
                                                            </button>
                                                        </span>
                                                    }
                                                })
                                                .collect::<Vec<_>>()}
                                        </div>
                                    }
                                })
                        }}
                        <textarea
                            prop:value=move || draft.get()
                            disabled=move || busy.get()
                            aria-label="What to change"
                            placeholder=move || {
                                if excerpts.with(|x| !x.is_empty()) {
                                    "What should change about these parts?"
                                } else {
                                    "Ask for a change — “cut the third section”, “open with the strongest claim”"
                                }
                            }
                            rows="2"
                            on:input=move |e| draft.set(event_target_value(&e))
                            on:keydown=move |e: ev::KeyboardEvent| {
                                undo_draft(&e);
                                if e.key() == "Enter" && !e.shift_key() {
                                    e.prevent_default();
                                    revise();
                                }
                            }
                        ></textarea>
                        <div class="bar">
                            <button
                                class="btn"
                                disabled=move || busy.get() || log.with(Vec::is_empty)
                                data-tip="Forget the model's memory of this document"
                                on:click=move |_| start_over()
                            >
                                "Start over"
                            </button>
                            <span class="spacer"></span>
                            {move || {
                                if busy.get() {
                                    view! {
                                        <button
                                            class="btn grow"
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
                                            disabled=move || draft.with(|d| d.trim().is_empty())
                                            on:click=move |_| revise()
                                        >
                                            <IconSend />
                                            <span class="btn-label">"Send"</span>
                                        </button>
                                    }
                                        .into_any()
                                }
                            }}
                        </div>
                    </div>
                </aside>
            </div>

            {move || {
                recover.get()
                    .map(|s| {
                        let archived = s.status == "archived";
                        let again = s.clone();
                        view! {
                            <div class="modal-overlay" on:click=move |_| recover.set(None)>
                                <div class="modal source-recover" on:click=|e: ev::MouseEvent| e.stop_propagation()>
                                    <h2 class="section">
                                        {if archived {
                                            "This conversation was archived"
                                        } else {
                                            "This conversation was deleted"
                                        }}
                                    </h2>
                                    <p class="blurb">
                                        {if archived {
                                            "It is still filed away. Open it and it comes back to the current ones."
                                        } else {
                                            "It is still in the trash. Nothing has been destroyed, and it can be put back."
                                        }}
                                    </p>
                                    <div class="modal-actions">
                                        <button class="btn subtle" on:click=move |_| recover.set(None)>
                                            "Leave it"
                                        </button>
                                        <button class="btn on" on:click=move |_| recover_source(again.clone())>
                                            {if archived {
                                                "Unarchive and open"
                                            } else {
                                                "Recover from trash and open"
                                            }}
                                        </button>
                                    </div>
                                </div>
                            </div>
                        }
                    })
            }}

            {move || {
                source.get()
                    .map(|id| {
                        let shut = Callback::new(move |()| source.set(None));
                        view! {
                            <Sheet depth=1 on_close=shut>
                                <ConversationFile session_id=id on_close=shut />
                            </Sheet>
                        }
                    })
            }}
        </div>
    }
}
