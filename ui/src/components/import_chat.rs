//! Bring in a conversation from somewhere else. Was `ImportChat.tsx`.
//!
//! Always previewed before it is kept. Getting the roles the wrong way round
//! would file an assistant's words as somebody's own thinking — the exact
//! mistake the quote verification exists to prevent — so the guess is shown
//! and can be reversed.

use leptos::ev;
use leptos::prelude::*;
use serde_json::json;

use crate::format::long_date;
use crate::shared::hooks::use_undoable;
use crate::shared::imports::{
    import_claude_conversation, import_conversation, import_obsidian_note, list_claude_imports,
    list_obsidian_notes, preview_import, ClaudeImport, Import, ImportedTurn, ObsidianNote,
};
use crate::tauri::pick_paths;

/// Which way in. Paste is the general case; Claude's own logs on this machine
/// are the pleasant one — no copy-paste, roles already known.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Paste,
    Claude,
    Obsidian,
}

/// What the reading made of the labels, in the few words the guess needs.
fn basis_note(basis: &str) -> &'static str {
    match basis {
        "recognised" => "Speakers identified from their labels.",
        "length_heuristic" => {
            "The labels weren’t recognised, so the wordier speaker was taken to be the assistant. Worth checking."
        }
        "unlabelled" => "No speaker labels found, so the whole thing is treated as one person thinking.",
        _ => "",
    }
}

/// What to call a past conversation: its own title if it has one, else how it
/// opened, else the project it came from.
fn claude_name(c: &ClaudeImport) -> String {
    let title = c.title.clone().unwrap_or_default();
    if !title.is_empty() {
        title
    } else if !c.first.is_empty() {
        c.first.clone()
    } else {
        c.project.clone()
    }
}

/// The vault's own name, for describing where a note came from.
fn vault_name(vault: &str) -> String {
    vault.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or("").to_string()
}

/// How big a note is, once it is too big to count in bytes.
fn note_size(bytes: f64) -> String {
    if bytes < 1024.0 {
        format!("{bytes} bytes")
    } else {
        format!("{} kB", (bytes / 1024.0).round())
    }
}

/// The turns as they would be kept, with the sides swapped if that is what was
/// asked for. The swap is the whole point of the preview: it is the one guess
/// worth showing, because it is the one that quietly ruins an import.
fn kept_turns(import: &Import, swap: bool) -> Vec<ImportedTurn> {
    import
        .turns
        .iter()
        .map(|t| {
            if !swap {
                return t.clone();
            }
            ImportedTurn {
                role: if t.role == "user" { "assistant".to_string() } else { "user".to_string() },
                ..t.clone()
            }
        })
        .collect()
}

#[component]
pub fn ImportChat(on_done: Callback<()>) -> impl IntoView {
    let mode = RwSignal::new(Mode::Paste);
    let claude = RwSignal::new(None::<Vec<ClaudeImport>>);
    let importing = RwSignal::new(None::<String>);
    let text = RwSignal::new(String::new());
    let undo_text = use_undoable(text);
    let preview = RwSignal::new(None::<Import>);
    let swap = RwSignal::new(false);
    let source = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    // The vault that was chosen, and the notes in it.
    let vault = RwSignal::new(None::<String>);
    let notes = RwSignal::new(None::<Vec<ObsidianNote>>);

    // Claude's logs are walked once, the first time that way in is asked for:
    // the folder is not cheap to read and most visits never go near it.
    Effect::new(move |_| {
        if mode.get() != Mode::Claude || claude.with_untracked(|c| c.is_some()) {
            return;
        }
        leptos::task::spawn_local(async move {
            match list_claude_imports().await {
                Ok(list) => {
                    let _ = claude.try_set(Some(list));
                }
                Err(e) => {
                    let _ = claude.try_set(Some(Vec::new()));
                    let _ = error.try_set(Some(e));
                }
            }
        });
    });

    let pick_vault = move || {
        let _ = error.try_set(None);
        leptos::task::spawn_local(async move {
            let picked = pick_paths(json!({
                "directory": true,
                "title": "Choose an Obsidian vault",
            }))
            .await;
            let Some(dir) = picked.into_iter().next() else { return };
            let _ = vault.try_set(Some(dir.clone()));
            let _ = notes.try_set(None);
            match list_obsidian_notes(&dir).await {
                Ok(list) => {
                    let _ = notes.try_set(Some(list));
                }
                Err(e) => {
                    let _ = notes.try_set(Some(Vec::new()));
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    let keep_note = move |path: String| {
        let _ = importing.try_set(Some(path.clone()));
        let _ = error.try_set(None);
        leptos::task::spawn_local(async move {
            let from = vault.try_get_untracked().flatten().map(|v| vault_name(&v)).unwrap_or_default();
            match import_obsidian_note(&path, &from).await {
                Ok(_) => {
                    // Gone from the list because it is in: the row that was
                    // just kept has nothing left to offer.
                    let _ = notes.try_update(|all| {
                        if let Some(all) = all {
                            all.retain(|n| n.path != path);
                        }
                    });
                    on_done.run(());
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = importing.try_set(None);
        });
    };

    let keep_claude = move |path: String| {
        let _ = importing.try_set(Some(path.clone()));
        let _ = error.try_set(None);
        leptos::task::spawn_local(async move {
            match import_claude_conversation(&path, "").await {
                Ok(_) => on_done.run(()),
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = importing.try_set(None);
        });
    };

    let look = move || {
        let _ = error.try_set(None);
        let typed = text.get_untracked();
        leptos::task::spawn_local(async move {
            match preview_import(&typed).await {
                Ok(p) => {
                    let _ = preview.try_set(Some(p));
                    let _ = swap.try_set(false);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    let keep = move || {
        let _ = busy.try_set(true);
        let _ = error.try_set(None);
        let (typed, flipped, from) =
            (text.get_untracked(), swap.get_untracked(), source.get_untracked());
        leptos::task::spawn_local(async move {
            match import_conversation(&typed, flipped, &from).await {
                Ok(_) => {
                    let _ = text.try_set(String::new());
                    let _ = preview.try_set(None);
                    on_done.run(());
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = busy.try_set(false);
        });
    };

    let claude_pane = move || -> AnyView {
        if claude.with(|c| c.is_none()) {
            return view! { <p class="muted">"Looking…"</p> }.into_any();
        }
        if claude.with(|c| c.as_ref().is_some_and(Vec::is_empty)) {
            return view! { <p class="blurb">"Nothing found there."</p> }.into_any();
        }
        view! {
            <ul class="list claude-list">
                <For each=move || claude.get().unwrap_or_default() key=|c| c.path.clone() let:c>
                    {
                        let path = c.path.clone();
                        let watching = c.path.clone();
                        view! {
                            <li class="claude-row">
                                <button class="row-btn chat-row" on:click=move |_| keep_claude(path.clone())>
                                    <span class="row-main">
                                        <span class="chat-open">{claude_name(&c)}</span>
                                        <span class="chat-sub">
                                            {c.project.clone()}
                                            " · "
                                            {if c.modified.is_empty() {
                                                String::new()
                                            } else {
                                                long_date(&c.modified)
                                            }}
                                            " · "
                                            {c.turns}
                                            " turns"
                                        </span>
                                    </span>
                                    <span class="row-meta">
                                        {move || {
                                            if importing.get().as_deref() == Some(watching.as_str()) {
                                                "importing…"
                                            } else {
                                                "Import"
                                            }
                                        }}
                                    </span>
                                </button>
                            </li>
                        }
                    }
                </For>
            </ul>
        }
        .into_any()
    };

    let obsidian_pane = move || -> AnyView {
        let label = if vault.with(|v| v.is_some()) { "Choose another folder" } else { "Choose a vault folder…" };
        view! {
            <div class="row">
                <button class="btn" on:click=move |_| pick_vault()>{label}</button>
                {move || vault.get().map(|v| view! { <span class="muted row-main">{v}</span> })}
            </div>
            <p class="blurb">
                "Each markdown note becomes one conversation — the note itself as your thinking, its frontmatter left behind. A note that holds a pasted transcript with speaker labels still keeps its roles."
            </p>
            {move || {
                let Some(all) = notes.get() else { return ().into_any() };
                if all.is_empty() {
                    let said = vault.with(|v| v.is_some()).then_some("No markdown notes found there.");
                    return view! { <p class="blurb">{said}</p> }.into_any();
                }
                view! {
                    <ul class="list claude-list obsidian-list">
                        <For each=move || notes.get().unwrap_or_default() key=|n| n.path.clone() let:n>
                            {
                                let path = n.path.clone();
                                let watching = n.path.clone();
                                let size = (n.chars > 0.0).then(|| format!(" · {}", note_size(n.chars)));
                                view! {
                                    <li class="claude-row">
                                        <button class="row-btn chat-row" on:click=move |_| keep_note(path.clone())>
                                            <span class="row-main">
                                                <span class="chat-open">{n.title.clone()}</span>
                                                <span class="chat-sub">
                                                    {if n.modified.is_empty() {
                                                        String::new()
                                                    } else {
                                                        long_date(&n.modified)
                                                    }}
                                                    {size}
                                                </span>
                                            </span>
                                            <span class="row-meta">
                                                {move || {
                                                    if importing.get().as_deref() == Some(watching.as_str()) {
                                                        "importing…"
                                                    } else {
                                                        "Import"
                                                    }
                                                }}
                                            </span>
                                        </button>
                                    </li>
                                }
                            }
                        </For>
                    </ul>
                }
                    .into_any()
            }}
        }
        .into_any()
    };

    let paste_pane = move || -> AnyView {
        view! {
            <textarea
                class="field"
                prop:value=move || text.get()
                on:keydown=move |e: ev::KeyboardEvent| {
                    undo_text(&e);
                }
                placeholder="You: ...\nChatGPT: ..."
                on:input=move |e| {
                    text.set(event_target_value(&e));
                    preview.set(None);
                }
                rows="8"
            ></textarea>

            <div class="row">
                <button
                    class="btn"
                    disabled=move || text.with(|t| t.trim().is_empty())
                    on:click=move |_| look()
                >
                    "Check it"
                </button>
                {move || {
                    let keepable = preview.with(|p| p.as_ref().is_some_and(|p| !p.turns.is_empty()));
                    keepable
                        .then(|| {
                            view! {
                                <button class="btn" on:click=move |_| swap.update(|s| *s = !*s)>
                                    "Swap who’s who"
                                </button>
                                <input
                                    class="field"
                                    placeholder="where it came from (optional)"
                                    prop:value=move || source.get()
                                    on:input=move |e| source.set(event_target_value(&e))
                                />
                                <button
                                    class=move || if busy.get() { "btn busy" } else { "btn" }
                                    disabled=move || busy.get()
                                    on:click=move |_| keep()
                                >
                                    {move || {
                                        if busy.get() {
                                            "Keeping…".to_string()
                                        } else {
                                            let n = preview.with(|p| p.as_ref().map_or(0, |p| p.turns.len()));
                                            format!("Keep {n} turns")
                                        }
                                    }}
                                </button>
                            }
                        })
                }}
            </div>

            {move || {
                let Some(p) = preview.get() else { return ().into_any() };
                let turns = kept_turns(&p, swap.get());
                let extra = turns.len().saturating_sub(8);
                let rows = turns.into_iter().take(8).collect::<Vec<_>>();
                view! {
                    <p class="blurb">{basis_note(&p.basis)}</p>
                    <div class="import-preview">
                        {rows
                            .into_iter()
                            .map(|t| {
                                let role = t.role.clone();
                                let said = if t.text.chars().count() > 260 {
                                    format!("{}…", t.text.chars().take(260).collect::<String>())
                                } else {
                                    t.text
                                };
                                view! {
                                    <div class=format!("turn {role}")>
                                        <span class="import-role">
                                            {if role == "user" { "thinking" } else { "assistant" }}
                                            {(!t.label.is_empty()).then(|| format!(" · {}", t.label))}
                                        </span>
                                        {said}
                                    </div>
                                }
                            })
                            .collect::<Vec<_>>()}
                        {(extra > 0)
                            .then(|| {
                                view! {
                                    <p class="muted">"…and " {extra} " more"</p>
                                }
                            })}
                    </div>
                }
                    .into_any()
            }}
        }
        .into_any()
    };

    view! {
        <div class="import">
            <h2 class="section">"Add a conversation"</h2>
            <div class="row source-tabs">
                <button
                    class=move || if mode.get() == Mode::Paste { "btn on" } else { "btn" }
                    on:click=move |_| mode.set(Mode::Paste)
                >
                    "Paste"
                </button>
                <button
                    class=move || if mode.get() == Mode::Claude { "btn on" } else { "btn" }
                    on:click=move |_| mode.set(Mode::Claude)
                >
                    "From Claude on this machine"
                </button>
                <button
                    class=move || if mode.get() == Mode::Obsidian { "btn on" } else { "btn" }
                    on:click=move |_| mode.set(Mode::Obsidian)
                >
                    "From an Obsidian vault"
                </button>
            </div>

            {move || match mode.get() {
                Mode::Claude => claude_pane(),
                Mode::Obsidian => obsidian_pane(),
                Mode::Paste => paste_pane(),
            }}

            {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
        </div>
    }
}
