//! What the person has said their words mean, and small marks used wherever
//! ideas and conversations are listed. Was `Definitions.tsx`, `Addenda.tsx`,
//! `ImportNote.tsx`, `NoIdeas.tsx`.

use std::collections::HashSet;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::coin_terms::CoinTerms;
use crate::components::kit::{ArmedButton, Confirm, Sheet};
use crate::components::markdown::near_end;
use crate::format::long_date;
use crate::icons::{
    IconArchive, IconClose, IconDefinitions, IconDownload, IconPencil, IconShort, IconStomach,
    IconTrash,
};
use crate::shared::chat::{delete_session, set_session_archived, SessionSummary};
use crate::shared::i18n::{t, tv};
use crate::shared::ideas::{on_ideas_changed, Addendum};
use crate::shared::small::{
    edit_definition, list_definitions, remove_definition, set_definition_archived, Definition,
};
use crate::shared::views::{conversation_view, locate};

/// What settling a contradiction added to a claim, shown after it in
/// brackets.
///
/// The claim is not rewritten: it is the sentence the quote was verified
/// against, and editing it to end an argument quietly makes the record of
/// what was said disagree with the record of what it meant. So the answer
/// goes beside it, underlined, with a question mark that says on hover where
/// it came from — because "(only on weekdays)" appearing after a claim is
/// otherwise an unexplained edit by nobody.
#[component]
pub fn Addenda(addenda: Vec<Addendum>) -> impl IntoView {
    addenda
        .into_iter()
        .map(|a| {
            let tip = if a.kind == "resolution" {
                format!(
                    "From settling a contradiction: what you said makes this and {} both stand",
                    a.other_claim.map_or_else(|| "the other claim".to_string(), |c| format!("“{c}”")),
                )
            } else {
                "From settling a contradiction: you added this rather than change what you said".to_string()
            };
            view! {
                <span class="addendum">
                    <span class="addendum-text">"(" {a.text} ")"</span>
                    <span class="addendum-mark" data-tip=tip aria-label="Where this came from">
                        "?"
                    </span>
                </span>
            }
        })
        .collect::<Vec<_>>()
}

/// Says a conversation was imported — brought in, not lived — wherever it is
/// listed.
#[component]
pub fn ImportNote(#[prop(optional)] compact: bool) -> impl IntoView {
    view! { <ConvTag kind=ConvTagKind::Import compact=compact /> }
}

/// The three marks a conversation can carry.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ConvTagKind {
    Import,
    Short,
    NoModel,
}

/// One small mark on a conversation: one look, told apart by icon and colour.
/// The word rides beside the icon unless the mark is compact, in which case
/// the tooltip carries it.
#[component]
pub fn ConvTag(kind: ConvTagKind, #[prop(optional)] compact: bool) -> impl IntoView {
    let (class, label, word) = match kind {
        ConvTagKind::Import => ("import", "Imported", "Imported"),
        ConvTagKind::Short => ("short", "Short conversation", "Short"),
        ConvTagKind::NoModel => ("nomodel", "Made without a model", "No model"),
    };
    let icon = match kind {
        ConvTagKind::Import => view! { <IconDownload /> }.into_any(),
        ConvTagKind::Short => view! { <IconShort /> }.into_any(),
        ConvTagKind::NoModel => view! { <IconStomach /> }.into_any(),
    };
    let full = format!("import-note conv-tag {class}{}", if compact { " compact" } else { "" });
    view! {
        <span class=full data-tip=compact.then_some(label) aria-label=label>
            {icon}
            {(!compact).then_some(word)}
        </span>
    }
}

/// The conversations here that produced nothing, listed rather than swept.
///
/// The rail's "no ideas" used to be a single bulk delete behind a
/// confirmation, which asked you to trust a count. A conversation with no
/// ideas is not necessarily worthless — it may only have been read badly —
/// so the list opens instead: each one can be read back, archived out of the
/// way, or deleted, and the two sweeps are still here for when the count
/// really is clutter.
#[component]
pub fn NoIdeas(
    /// Those with no ideas, already filtered by the rail.
    #[prop(into)]
    sessions: Signal<Vec<SessionSummary>>,
    /// The rail is showing archived ones, so these cannot be archived again.
    archived: bool,
    /// Read one whole, in the rail's own file sheet.
    on_open: Callback<i64>,
    /// One has been archived or deleted: the rail reads its list again.
    on_changed: Callback<()>,
    on_close: Callback<()>,
) -> impl IntoView {
    let error = RwSignal::new(None::<String>);
    // A sweep of the whole list, waiting on confirmation: archive, or delete.
    let sweep = RwSignal::new(None::<bool>);
    // Ids already dealt with, so the row goes quiet before the list is reread.
    let done = RwSignal::new(HashSet::<i64>::new());

    let left = Memo::new(move |_| {
        sessions.with(|s| done.with(|d| s.iter().filter(|s| !d.contains(&s.id)).cloned().collect::<Vec<_>>()))
    });
    let put_away = |id: i64, archive: bool| async move {
        if archive { set_session_archived(id, true).await } else { delete_session(id).await }
    };
    let act = move |id: i64, archive: bool| {
        leptos::task::spawn_local(async move {
            match put_away(id, archive).await {
                Ok(()) => {
                    let _ = done.try_update(|d| {
                        d.insert(id);
                    });
                    on_changed.run(());
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    let sweep_all = move |archive: bool| {
        sweep.set(None);
        let all = left.get_untracked();
        leptos::task::spawn_local(async move {
            for s in &all {
                if let Err(e) = put_away(s.id, archive).await {
                    let _ = error.try_set(Some(e));
                    return;
                }
            }
            on_changed.run(());
            on_close.run(());
        });
    };
    let n = move || left.with(Vec::len);

    view! {
        <Sheet size="mid" on_close=on_close>
            <div class="no-ideas">
                <div class="sheet-head">
                    <h2 class="sheet-title">{move || tv("no_ideas_title", &[("n", &n())])}</h2>
                    <button class="icon-btn" data-tip=move || t("close") on:click=move |_| on_close.run(())>
                        <IconClose />
                    </button>
                </div>

                {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

                <p class="muted no-ideas-note">{move || t("no_ideas_note")}</p>

                <Show when=move || { n() > 0 } fallback=move || view! { <p class="empty">{move || t("no_ideas_empty")}</p> }>
                    <ul class="no-ideas-list">
                        <For each=move || left.get() key=|s| s.id let:s>
                            {
                                let id = s.id;
                                let name = if !s.title.is_empty() {
                                    s.title.clone()
                                } else if !s.opening.is_empty() {
                                    s.opening.clone()
                                } else {
                                    String::new()
                                };
                                let when = if s.started_at.is_empty() { String::new() } else { long_date(&s.started_at) };
                                let turns = s.turn_count;
                                view! {
                                    <li class="no-ideas-item">
                                        <button
                                            class="rail-row"
                                            data-tip=move || t("rail_open_tip")
                                            on:click=move |_| on_open.run(id)
                                        >
                                            <span class="rail-name">
                                                {move || {
                                                    if name.is_empty() {
                                                        tv("rail_untitled", &[("n", &id)])
                                                    } else {
                                                        name.clone()
                                                    }
                                                }}
                                            </span>
                                            <span class="rail-meta">
                                                {when} " · " {move || tv("rail_turns", &[("n", &turns)])}
                                            </span>
                                        </button>
                                        {(!archived)
                                            .then(|| {
                                                view! {
                                                    <button
                                                        class="icon-btn"
                                                        data-tip=move || t("no_ideas_archive_tip")
                                                        aria-label=move || t("no_ideas_archive")
                                                        on:click=move |_| act(id, true)
                                                    >
                                                        <IconArchive />
                                                    </button>
                                                }
                                            })}
                                        <button
                                            class="icon-btn quiet-danger"
                                            data-tip=move || t("no_ideas_delete_tip")
                                            aria-label=move || t("delete")
                                            on:click=move |_| act(id, false)
                                        >
                                            <IconTrash />
                                        </button>
                                    </li>
                                }
                            }
                        </For>
                    </ul>

                    <div class="row no-ideas-bar">
                        {(!archived)
                            .then(|| {
                                view! {
                                    <button class="btn" on:click=move |_| sweep.set(Some(true))>
                                        <IconArchive />
                                        {move || tv("no_ideas_archive_all", &[("n", &n())])}
                                    </button>
                                }
                            })}
                        <button class="btn quiet-danger" on:click=move |_| sweep.set(Some(false))>
                            <IconTrash />
                            {move || tv("no_ideas_delete_all", &[("n", &n())])}
                        </button>
                    </div>
                </Show>
            </div>

            {move || {
                sweep.get().map(|archive| {
                    let key = if archive { "no_ideas_confirm_archive" } else { "no_ideas_confirm_delete" };
                    view! {
                        <Confirm
                            title=Signal::derive(move || tv(key, &[("n", &n())]))
                            danger=!archive
                            on_confirm=Callback::new(move |()| sweep_all(archive))
                            on_cancel=Callback::new(move |()| sweep.set(None))
                        />
                    }
                })
            }}
        </Sheet>
    }
}

fn term_key(term: &str) -> String {
    term.trim().to_lowercase()
}

fn said_in(d: &Definition) -> String {
    let name = if d.session_title.is_empty() {
        format!("Conversation {}", d.session_id)
    } else {
        d.session_title.clone()
    };
    if d.started_at.is_empty() { name } else { format!("{name} · {}", long_date(&d.started_at)) }
}

/// What the person has said their words mean.
///
/// Found by the same read that finds ideas: when a conversation is digested,
/// anywhere the person pinned down what they mean by a word is kept here,
/// with the words they said it in. A term defined more than once shows every
/// version, newest first — a meaning that shifted is worth seeing shift.
#[component]
pub fn Definitions(
    #[prop(into)] folder: Signal<Option<i64>>,
    /// Opens the conversation at the words the definition was said in.
    on_open_conversation: Callback<(i64, String)>,
    /// Opens a note in the editor: where a term coined from the notes goes
    /// when it is clicked, since it has no conversation behind it.
    #[prop(optional, into)]
    on_open_note: Option<Callback<i64>>,
) -> impl IntoView {
    let rows = RwSignal::new(None::<Vec<Definition>>);
    // The window where the model proposes terms from the writer's notes.
    let coining = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let query = RwSignal::new(String::new());
    // The entry being reworded, and its two boxes. Kept apart so typing in
    // one does not redraw the row it sits in.
    let editing = RwSignal::new(None::<i64>);
    let edit_term = RwSignal::new(String::new());
    let edit_text = RwSignal::new(String::new());
    let saving = RwSignal::new(false);
    // The entry opened in its own window.
    let opened = RwSignal::new(None::<Definition>);
    let main = NodeRef::<html::Div>::new();
    // The term last jumped to from the rail, lit so the eye finds it.
    let jumped = RwSignal::new(None::<String>);

    let refresh = move || {
        // Also run from the ideas bus, which can outlive this page.
        let Some(folder) = folder.try_get_untracked() else { return };
        leptos::task::spawn_local(async move {
            match list_definitions(folder).await {
                Ok(r) => {
                    let _ = rows.try_set(Some(r));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    Effect::new(move |_| {
        folder.track();
        refresh();
    });
    // A read that finishes while this is open adds to it.
    on_ideas_changed(refresh);

    let save = move || {
        let Some(id) = editing.get_untracked() else { return };
        if saving.get_untracked() {
            return;
        }
        let term = edit_term.get_untracked().trim().to_string();
        let definition = edit_text.get_untracked().trim().to_string();
        if term.is_empty() || definition.is_empty() {
            return;
        }
        saving.set(true);
        leptos::task::spawn_local(async move {
            match edit_definition(id, &term, &definition).await {
                Ok(()) => {
                    let _ = rows.try_update(|r| {
                        for x in r.iter_mut().flatten().filter(|x| x.id == id) {
                            x.term = term.clone();
                            x.definition = definition.clone();
                        }
                    });
                    let _ = editing.try_set(None);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = saving.try_set(false);
        });
    };
    let drop_row = move |id: i64| {
        let _ = rows.try_update(|r| r.iter_mut().for_each(|r| r.retain(|x| x.id != id)));
    };

    let shown = Memo::new(move |_| {
        let q = query.with(|q| q.trim().to_lowercase());
        let mut hit: Vec<Definition> = rows.with(|r| {
            r.iter()
                .flatten()
                .filter(|d| {
                    q.is_empty() || d.term.to_lowercase().contains(&q) || d.definition.to_lowercase().contains(&q)
                })
                .cloned()
                .collect()
        });
        hit.sort_by(|a, b| {
            a.term.to_lowercase().cmp(&b.term.to_lowercase()).then_with(|| b.started_at.cmp(&a.started_at))
        });
        hit
    });
    // Every term once, in the list's order, for the rail: (key, term, count).
    let terms = Memo::new(move |_| {
        let mut seen: Vec<(String, String, usize)> = Vec::new();
        shown.with(|s| {
            for d in s {
                let key = term_key(&d.term);
                match seen.iter_mut().find(|t| t.0 == key) {
                    Some(t) => t.2 += 1,
                    None => seen.push((key, d.term.clone(), 1)),
                }
            }
        });
        seen
    });
    let total = move || rows.with(|r| r.as_ref().map(Vec::len));

    // A term coined from the notes has no conversation to open, so a click
    // goes to the first note it was drawn from; anything else opens its file.
    let open_row = move |def: Definition| match (def.is_coined(), def.note_ids.first(), on_open_note) {
        (true, Some(&id), Some(open)) => open.run(id),
        _ => opened.set(Some(def)),
    };

    let jump = move |key: String| {
        // A term the search is hiding has nowhere to scroll to, so the
        // search gives way.
        if !shown.with_untracked(|s| s.iter().any(|d| term_key(&d.term) == key)) {
            query.set(String::new());
        }
        jumped.set(Some(key.clone()));
        crate::local::frame(move || {
            // Asked from a click, so nothing cancels it if the page goes first.
            let Some(main) = main.try_get_untracked().flatten() else { return };
            let Ok(marked) = main.query_selector_all("[data-term]") else { return };
            let found = (0..marked.length())
                .filter_map(|i| marked.item(i)?.dyn_into::<web_sys::Element>().ok())
                .find(|el| el.get_attribute("data-term").as_deref() == Some(key.as_str()));
            if let Some(el) = found {
                let top = el.get_bounding_client_rect().top() - main.get_bounding_client_rect().top()
                    + f64::from(main.scroll_top())
                    - 12.0;
                let to = web_sys::ScrollToOptions::new();
                to.set_top(top);
                to.set_behavior(web_sys::ScrollBehavior::Smooth);
                main.scroll_to_with_scroll_to_options(&to);
            }
        });
    };

    view! {
        <div class="defs-page">
            <div class="pane-inner defs-main" node_ref=main>
                <header class="head">
                    <h1>"Definitions"</h1>
                    <span class="muted">
                        {move || match total() {
                            None => "Loading…".to_string(),
                            Some(1) => "1 term".to_string(),
                            Some(n) => format!("{n} terms"),
                        }}
                    </span>
                    <button
                        type="button"
                        class="btn head-end"
                        data-tip=move || t("notes_terms_coin_tip")
                        on:click=move |_| coining.set(true)
                    >
                        <IconDefinitions />
                        {move || t("notes_terms_coin")}
                    </button>
                </header>

                {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

                <Show
                    when=move || total() != Some(0)
                    fallback=|| {
                        view! {
                            <p class="empty">
                                "Nothing yet. When you say what you mean by a word — “by freedom I mean…” — reading the conversation back keeps it here."
                            </p>
                        }
                    }
                >
                    <div>
                        <For each=move || shown.get() key=|d| d.clone() let:d>
                            {
                                let id = d.id;
                                let key = term_key(&d.term);
                                let d = StoredValue::new(d);
                                let is_editing = Memo::new(move |_| editing.get() == Some(id));
                                move || {
                                    let key = key.clone();
                                    if is_editing.get() {
                                        view! {
                                            <div data-term=key class="def-item editing">
                                                <div class="def-edit">
                                                    <input
                                                        class="field"
                                                        placeholder="Term"
                                                        autofocus=true
                                                        prop:value=move || edit_term.get()
                                                        on:input=move |e| edit_term.set(event_target_value(&e))
                                                        on:keydown=move |e: ev::KeyboardEvent| {
                                                            if e.key() == "Escape" {
                                                                editing.set(None);
                                                            }
                                                            if e.key() == "Enter" {
                                                                e.prevent_default();
                                                                save();
                                                            }
                                                        }
                                                    />
                                                    <textarea
                                                        class="field"
                                                        rows="3"
                                                        placeholder="What you mean by it"
                                                        prop:value=move || edit_text.get()
                                                        on:input=move |e| edit_text.set(event_target_value(&e))
                                                        on:keydown=move |e: ev::KeyboardEvent| {
                                                            if e.key() == "Escape" {
                                                                editing.set(None);
                                                            }
                                                            if e.key() == "Enter" && (e.meta_key() || e.ctrl_key()) {
                                                                e.prevent_default();
                                                                save();
                                                            }
                                                        }
                                                    ></textarea>
                                                    <div class="row">
                                                        <button
                                                            class="btn"
                                                            disabled=move || {
                                                                saving.get() || edit_term.with(|t| t.trim().is_empty())
                                                                    || edit_text.with(|t| t.trim().is_empty())
                                                            }
                                                            on:click=move |_| save()
                                                        >
                                                            "Save"
                                                        </button>
                                                        <button
                                                            class="btn subtle"
                                                            disabled=move || saving.get()
                                                            on:click=move |_| editing.set(None)
                                                        >
                                                            "Cancel"
                                                        </button>
                                                    </div>
                                                </div>
                                            </div>
                                        }
                                            .into_any()
                                    } else {
                                        let def = d.get_value();
                                        let lit = key.clone();
                                        // The whole entry opens, not just the
                                        // quote: the term is what the eye
                                        // lands on, so it is what gets clicked.
                                        view! {
                                            <div
                                                data-term=key
                                                class=move || {
                                                    if jumped.get().as_deref() == Some(lit.as_str()) {
                                                        "def-item jumped"
                                                    } else {
                                                        "def-item"
                                                    }
                                                }
                                                role="link"
                                                tabindex="0"
                                                on:click=move |_| open_row(d.get_value())
                                                on:keydown=move |e: ev::KeyboardEvent| {
                                                    if e.target() == e.current_target()
                                                        && (e.key() == "Enter" || e.key() == " ")
                                                    {
                                                        e.prevent_default();
                                                        open_row(d.get_value());
                                                    }
                                                }
                                            >
                                                <div class="def-head">
                                                    <span class="def-term">{def.term.clone()}</span>
                                                    <span class="def-tools">
                                                        <button
                                                            class="icon-btn"
                                                            data-tip="Edit"
                                                            on:click=move |e: ev::MouseEvent| {
                                                                e.stop_propagation();
                                                                let now = d.get_value();
                                                                edit_term.set(now.term);
                                                                edit_text.set(now.definition);
                                                                editing.set(Some(id));
                                                            }
                                                        >
                                                            <IconPencil />
                                                        </button>
                                                        <ArmedButton
                                                            tip="Archive"
                                                            on_fire=Callback::new(move |()| {
                                                                leptos::task::spawn_local(async move {
                                                                    match set_definition_archived(id, true).await {
                                                                        Ok(()) => drop_row(id),
                                                                        Err(e) => {
                                                                            let _ = error.try_set(Some(e));
                                                                        }
                                                                    }
                                                                });
                                                            })
                                                        >
                                                            <IconArchive />
                                                        </ArmedButton>
                                                        <ArmedButton
                                                            tip="Move to the trash bin"
                                                            danger=true
                                                            on_fire=Callback::new(move |()| {
                                                                leptos::task::spawn_local(async move {
                                                                    match remove_definition(id).await {
                                                                        Ok(()) => drop_row(id),
                                                                        Err(e) => {
                                                                            let _ = error.try_set(Some(e));
                                                                        }
                                                                    }
                                                                });
                                                            })
                                                        >
                                                            <IconTrash />
                                                        </ArmedButton>
                                                    </span>
                                                </div>
                                                <p class="def-text">{def.definition.clone()}</p>
                                                {(!def.quote.is_empty()).then(|| view! {
                                                    <span class="def-quote">"“" {def.quote.clone()} "”"</span>
                                                })}
                                                {if def.is_coined() {
                                                    view! {
                                                        <div class="def-meta">
                                                            <span
                                                                class="nt-from-notes"
                                                                data-tip=t("notes_terms_from_notes_tip")
                                                            >
                                                                {t("notes_terms_from_notes")}
                                                            </span>
                                                        </div>
                                                    }
                                                    .into_any()
                                                } else {
                                                    view! { <div class="def-meta">{said_in(&def)}</div> }.into_any()
                                                }}
                                            </div>
                                        }
                                            .into_any()
                                    }
                                }
                            }
                        </For>
                        <Show when=move || total().is_some_and(|n| n > 0) && shown.with(Vec::is_empty)>
                            <p class="empty">"No term matches “" {move || query.get()} "”."</p>
                        </Show>
                    </div>
                </Show>

                {move || {
                    coining.get().then(|| {
                        view! {
                            <CoinTerms
                                folder=folder.get_untracked()
                                on_close=Callback::new(move |()| {
                                    coining.set(false);
                                    // Kept terms are announced by the backend; a
                                    // read here too means the list is right the
                                    // moment the window is gone.
                                    refresh();
                                })
                                on_open_note=on_open_note
                            />
                        }
                    })
                }}

                {move || {
                    opened.get().map(|d| {
                        let (session, quote) = (d.session_id, d.quote.clone());
                        view! {
                            <DefinitionSheet
                                d=d
                                on_close=Callback::new(move |()| opened.set(None))
                                on_open_conversation=Callback::new(move |()| {
                                    opened.set(None);
                                    on_open_conversation.run((session, quote.clone()));
                                })
                            />
                        }
                    })
                }}
            </div>
            <Show when=move || total().is_some_and(|n| n > 0)>
                <nav class="defs-rail" aria-label="Terms">
                    <input
                        class="field defs-search"
                        type="search"
                        placeholder="Find a term"
                        prop:value=move || query.get()
                        on:input=move |e| query.set(event_target_value(&e))
                    />
                    <div class="defs-rail-head">
                        {move || {
                            let n = terms.with(Vec::len);
                            format!("{n} {}", if n == 1 { "word" } else { "words" })
                        }}
                    </div>
                    <For each=move || terms.get() key=|t| t.clone() let:term>
                        {
                            let (key, word, n) = term;
                            let lit = key.clone();
                            view! {
                                <button
                                    type="button"
                                    class=move || {
                                        if jumped.get().as_deref() == Some(lit.as_str()) {
                                            "defs-rail-term on"
                                        } else {
                                            "defs-rail-term"
                                        }
                                    }
                                    on:click=move |_| jump(key.clone())
                                >
                                    <span>{word}</span>
                                    {(n > 1).then(|| view! { <span class="row-meta">{n}</span> })}
                                </button>
                            }
                        }
                    </For>
                </nav>
            </Show>
        </div>
    }
}

/// Where a definition was said: the quote, and the words either side of it.
#[derive(Clone, PartialEq)]
enum Said {
    Loading,
    Nowhere,
    Here { before: String, quote: String, after: String },
}

/// One definition in a window of its own, with the words it was taken from
/// framed the way a recalled quote is: the quote lit, its surroundings
/// greyed.
///
/// Definitions keep no context of their own, so it is found in the person's
/// turns of the conversation, the same way the file finds it to flash it.
#[component]
fn DefinitionSheet(d: Definition, on_close: Callback<()>, on_open_conversation: Callback<()>) -> impl IntoView {
    let said = RwSignal::new(Said::Loading);
    let (session, quote) = (d.session_id, d.quote.clone());
    leptos::task::spawn_local(async move {
        let found = conversation_view(session).await.ok().and_then(|view| {
            view.turns.iter().filter(|t| t.role == "user").find_map(|turn| {
                let text: String = turn.segments.iter().map(|s| s.text.as_str()).collect();
                let (a, b) = locate(&text, &quote)?;
                Some(Said::Here {
                    before: near_end(&text[..a], true),
                    quote: text[a..b].to_string(),
                    after: near_end(&text[b..], false),
                })
            })
        });
        // The window may have closed while the conversation was fetched.
        { let _ = said.try_set(found.unwrap_or(Said::Nowhere)); };
    });
    let where_said = said_in(&d);
    let own_quote = d.quote.clone();

    view! {
        <Sheet size="mid" on_close=on_close>
            <div class="def-sheet">
                <div class="sheet-head">
                    <h2 class="sheet-title">{d.term.clone()}</h2>
                    <button class="icon-btn" data-tip="Close" on:click=move |_| on_close.run(())>
                        <IconClose />
                    </button>
                </div>
                <p class="def-text">{d.definition.clone()}</p>
                <div class="resolve-frame def-frame">
                    {
                        let own_quote = own_quote.clone();
                        move || match said.get() {
                            Said::Loading => {
                                view! { <span class="resolve-frame-loading" aria-hidden="true"></span> }.into_any()
                            }
                            Said::Nowhere => {
                                view! { <span class="def-quote">"“" {own_quote.clone()} "”"</span> }.into_any()
                            }
                            Said::Here { before, quote, after } => {
                                view! {
                                    {(!before.is_empty())
                                        .then(|| view! { <span class="recall-blur">{before} " "</span> })}
                                    <span class="recall-focus">{quote}</span>
                                    {(!after.is_empty())
                                        .then(|| view! { <span class="recall-blur">" " {after}</span> })}
                                }
                                    .into_any()
                            }
                        }
                    }
                </div>
                <button
                    class="recall-card-session"
                    data-tip="Open this conversation"
                    on:click=move |_| on_open_conversation.run(())
                >
                    {where_said.clone()}
                    " ↗"
                </button>
            </div>
        </Sheet>
    }
}
