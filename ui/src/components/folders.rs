//! Choosing where thinking is filed: the folder picker, the question asked
//! when a conversation points back at another folder, and moving
//! conversations. Was `FolderPicker.tsx`, `FolderMismatch.tsx`, `MoveTo.tsx`.

use leptos::ev;
use leptos::html;
use leptos::portal::Portal;
use leptos::prelude::*;
use serde_json::json;
use wasm_bindgen::JsCast;

use crate::components::lists::FolderMark;
use crate::local::listen_dom;
use crate::shared::escape::use_escape_layer;
use crate::shared::folders::{
    create_folder, delete_folder, folder_color, folder_merges, list_folders, merge_folders,
    move_session, Folder, ForeignReference, ROOT_FOLDER,
};
use crate::shared::helper::peep;
use crate::shared::i18n::{t, tv};
use crate::shared::notes::move_note;
use crate::shared::settings::reextract_all;

/// Where a popup grows from: a button's left edge, top edge and width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub x: f64,
    pub y: f64,
    pub w: f64,
}

impl Anchor {
    pub fn of(el: &web_sys::Element) -> Self {
        let r = el.get_bounding_client_rect();
        Self { x: r.left(), y: r.top(), w: r.width() }
    }
}

fn conversations(n: i64) -> String {
    format!("{n} {}", if n == 1 { "conversation" } else { "conversations" })
}

/// A still copy of the page, scroll positions included, with any folder
/// popup taken out of it.
fn page_copy() -> Option<web_sys::Node> {
    let doc = document();
    let src: web_sys::Node = match doc.query_selector("main.app, .app").ok().flatten() {
        Some(app) => app.into(),
        None => doc.body()?.into(),
    };
    let copy = src.clone_node_with_deep(true).ok()?;
    if let Some(el) = copy.dyn_ref::<web_sys::Element>() {
        if let Ok(pops) = el.query_selector_all(".folder-pop") {
            for i in 0..pops.length() {
                if let Some(pop) = pops.item(i).and_then(|n| n.dyn_into::<web_sys::Element>().ok()) {
                    pop.remove();
                }
            }
        }
    }
    // Cloning does not copy scroll positions; the copy would show every
    // scrolled region from the top.
    let mut walk = vec![(src, copy.clone())];
    while let Some((a, b)) = walk.pop() {
        if let (Some(a), Some(b)) = (a.dyn_ref::<web_sys::Element>(), b.dyn_ref::<web_sys::Element>()) {
            b.set_scroll_top(a.scroll_top());
            b.set_scroll_left(a.scroll_left());
        }
        let (ca, cb) = (a.child_nodes(), b.child_nodes());
        for i in 0..ca.length().min(cb.length()) {
            if let (Some(x), Some(y)) = (ca.item(i), cb.item(i)) {
                walk.push((x, y));
            }
        }
    }
    Some(copy)
}

/// Choose where this stretch of thinking gets filed, or start a new folder.
///
/// Opened from the composer, because the decision belongs at the moment of
/// talking rather than in a settings screen visited afterwards.
#[component]
pub fn FolderPicker(
    #[prop(into)] current: Signal<i64>,
    on_pick: Callback<i64>,
    on_close: Callback<()>,
    /// When set, opens upward from the folder button instead of as a window
    /// over everything. Used from the chat's folder button.
    #[prop(optional, into)]
    anchor: Option<Anchor>,
    /// The anchored popup's folder colour, to wash its background in.
    #[prop(optional, into)]
    color: Option<String>,
) -> impl IntoView {
    let folders = RwSignal::new(Vec::<Folder>::new());
    let name = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    // Deleting takes two clicks: the first arms it, the second does it. A
    // folder is easy to hit by accident and there is no undo.
    let arming = RwSignal::new(None::<i64>);
    // Re-reading a folder, armed the same way deleting is. Here rather than
    // in Settings because this is the only screen that lists all folders.
    // Deliberately quiet: it can take a very long time and it is almost
    // never the answer.
    let rereading = RwSignal::new(None::<i64>);
    // The folder being merged into another, so the target can be chosen.
    let merging = RwSignal::new(None::<i64>);
    let note = RwSignal::new(None::<String>);

    let refresh = move || async move {
        match list_folders().await {
            Ok(f) => {
                let _ = folders.try_set(f);
            }
            Err(e) => {
                let _ = error.try_set(Some(e));
            }
        }
    };
    leptos::task::spawn_local(refresh());
    use_escape_layer(move || on_close.run(()));

    // The popup's own element, to tell a click inside it from one outside.
    let pop = NodeRef::<html::Div>::new();
    // Where the blurred copy of the page behind goes. WebKitGTK has no
    // backdrop-filter, so the frost is painted by hand: a still clone of the
    // app, blurred, laid back exactly where the real page is.
    let frost_node = NodeRef::<html::Div>::new();
    // Where the popup ended up on screen, so the frost matches its rectangle.
    let frost = RwSignal::new(None::<(f64, f64, f64, f64)>);

    if anchor.is_some() {
        Effect::new(move |_| {
            folders.track();
            rereading.track();
            merging.track();
            note.track();
            error.track();
            frost.track();
            crate::local::frame(move || {
                let Some(el) = pop.try_get_untracked().flatten() else { return };
                let r = el.get_bounding_client_rect();
                let now = (r.left(), r.top(), r.width(), r.height());
                if frost.try_get_untracked() != Some(Some(now)) {
                    let _ = frost.try_set(Some(now));
                }
                let Some(holder) = frost_node.try_get_untracked().flatten() else { return };
                if holder.has_child_nodes() {
                    return;
                }
                if let Some(copy) = page_copy() {
                    let _ = holder.append_child(&copy);
                }
            });
        });
        // A tap anywhere else lets it go.
        let doc: web_sys::EventTarget = document().into();
        listen_dom(&doc, "mousedown", None, move |e| {
            let target = e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
            if pop.try_get_untracked().flatten().is_some_and(|p| !p.contains(target.as_ref())) {
                on_close.run(());
            }
        });
    }

    let do_merge = move |from: i64, into: i64| {
        merging.set(None);
        leptos::task::spawn_local(async move {
            if let Err(e) = merge_folders(from, into).await {
                let _ = error.try_set(Some(e));
                return;
            }
            refresh().await;
            if let Some(last) = folder_merges().await.ok().and_then(|m| m.into_iter().next()) {
                peep(
                    "Need to undo that merge?",
                    vec![json!({ "do": "unmerge_folders", "merge_id": last.id, "name": last.from_name })],
                    "Yes",
                );
            }
            // Standing in the folder that just went away: follow its contents.
            if current.try_get_untracked() == Some(from) {
                on_pick.run(into);
            }
        });
    };

    let add = move |e: ev::SubmitEvent| {
        e.prevent_default();
        let trimmed = name.get_untracked().trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        leptos::task::spawn_local(async move {
            match create_folder(&trimmed).await {
                Ok(id) => {
                    let _ = name.try_set(String::new());
                    refresh().await;
                    on_pick.run(id);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    let body = view! {
        <h2 class="section">"File this conversation in"</h2>

        {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

        <ul class="folder-list">
            <For each=move || folders.get() key=|f| (f.id, f.name.clone(), f.session_count) let:f>
                {
                    let id = f.id;
                    let fname = StoredValue::new(f.name.clone());
                    let not_root = id != ROOT_FOLDER;
                    view! {
                        <li>
                            <button
                                class=move || {
                                    let mut c = String::from("folder-row");
                                    if current.get() == id {
                                        c.push_str(" on");
                                    }
                                    match merging.get() {
                                        Some(m) if m == id => c.push_str(" merge-source"),
                                        Some(_) => c.push_str(" merge-target"),
                                        None => {}
                                    }
                                    c
                                }
                                style=format!("--folder-color: {}", folder_color(&f.name))
                                data-tip=move || match merging.get() {
                                    Some(m) if m == id => {
                                        Some("Click another folder to merge into it — or here to cancel".to_string())
                                    }
                                    Some(_) => Some(format!("Merge into {}", fname.get_value())),
                                    None => None,
                                }
                                on:click=move |_| {
                                    // Mid-merge, rows are targets: the next
                                    // click says where the picked-up folder
                                    // goes, and itself puts it back.
                                    match merging.get_untracked() {
                                        Some(m) if m == id => merging.set(None),
                                        Some(m) => do_merge(m, id),
                                        None => {
                                            on_pick.run(id);
                                            on_close.run(());
                                        }
                                    }
                                }
                            >
                                <FolderMark name=f.name.clone() id=id />
                                <span class="folder-name">{f.name.clone()}</span>
                                <span class="row-meta">{conversations(f.session_count)}</span>
                                <Show when=move || merging.get() == Some(id)>
                                    <span class="merge-arrow" aria-hidden="true">"↓"</span>
                                </Show>
                            </button>
                            {move || {
                                if rereading.get() == Some(id) {
                                    view! {
                                        <button
                                            class="btn folder-remove armed"
                                            on:click=move |_| {
                                                rereading.set(None);
                                                leptos::task::spawn_local(async move {
                                                    match reextract_all(Some(id)).await {
                                                        Ok(n) => {
                                                            let _ = note.try_set(Some(format!(
                                                                "Queued {n} conversation{} in {} to be read again. Read starts when you press Read.",
                                                                if n == 1 { "" } else { "s" },
                                                                fname.try_get_value().unwrap_or_default(),
                                                            )));
                                                        }
                                                        Err(e) => {
                                                            let _ = error.try_set(Some(e));
                                                        }
                                                    }
                                                });
                                            }
                                            on:mouseleave=move |_| rereading.set(None)
                                        >
                                            "Re-read"
                                        </button>
                                    }
                                        .into_any()
                                } else {
                                    view! {
                                        <button
                                            class="icon-btn folder-remove"
                                            data-tip=format!(
                                                "Read {} again from scratch — slow, and rarely needed",
                                                fname.get_value(),
                                            )
                                            on:click=move |_| rereading.set(Some(id))
                                        >
                                            "↻"
                                        </button>
                                    }
                                        .into_any()
                                }
                            }}
                            {not_root
                                .then(|| {
                                    view! {
                                        <button
                                            class="icon-btn folder-remove"
                                            data-tip=format!(
                                                "Merge {} into another folder — nothing is deleted",
                                                fname.get_value(),
                                            )
                                            on:click=move |_| {
                                                merging.update(|m| *m = if *m == Some(id) { None } else { Some(id) })
                                            }
                                        >
                                            "⇄"
                                        </button>
                                        {move || {
                                            if arming.get() == Some(id) {
                                                view! {
                                                    <button
                                                        class="btn folder-remove armed"
                                                        on:click=move |_| {
                                                            arming.set(None);
                                                            leptos::task::spawn_local(async move {
                                                                match delete_folder(id).await {
                                                                    Ok(()) => refresh().await,
                                                                    Err(e) => {
                                                                        let _ = error.try_set(Some(e));
                                                                    }
                                                                }
                                                            });
                                                        }
                                                        on:mouseleave=move |_| arming.set(None)
                                                    >
                                                        "Delete"
                                                    </button>
                                                }
                                                    .into_any()
                                            } else {
                                                view! {
                                                    <button
                                                        class="icon-btn folder-remove"
                                                        data-tip="Delete folder — its conversations go back to Root"
                                                        on:click=move |_| arming.set(Some(id))
                                                    >
                                                        "×"
                                                    </button>
                                                }
                                                    .into_any()
                                            }
                                        }}
                                    }
                                })}
                        </li>
                    }
                }
            </For>
        </ul>

        {move || note.get().map(|n| view! { <p class="blurb">{n}</p> })}

        <form class="row folder-new" on:submit=add>
            <input
                class="field"
                placeholder="New folder"
                prop:value=move || name.get()
                on:input=move |e| name.set(event_target_value(&e))
            />
            <button class="btn" type="submit" disabled=move || name.with(|n| n.trim().is_empty())>
                "Create"
            </button>
        </form>

        <div class="modal-actions">
            <button class="btn" on:click=move |_| on_close.run(())>"Done"</button>
        </div>
    };

    let Some(anchor) = anchor else {
        // Only a press that started on the wash closes it; releasing a drag
        // or a text selection out there does not.
        let down_on_wash = StoredValue::new(false);
        return view! {
            <div
                class="modal-overlay"
                on:mousedown=move |e: ev::MouseEvent| down_on_wash.set_value(e.target() == e.current_target())
                on:click=move |e: ev::MouseEvent| {
                    if e.target() == e.current_target() && down_on_wash.get_value() {
                        on_close.run(());
                    }
                }
            >
                <div class="modal folder-modal" on:click=|e: ev::MouseEvent| e.stop_propagation()>
                    {body}
                </div>
            </div>
        }
        .into_any();
    };

    // Attached to the folder button, growing upward from behind it, no wider
    // than the button it came from.
    let wash = color.map(|c| format!("--folder-color: {c};")).unwrap_or_default();
    let tint = StoredValue::new(wash.clone());
    view! {
        <div
            node_ref=pop
            class="folder-pop"
            style=format!(
                "{wash} left: {}px; width: {}px; bottom: calc(100vh - {}px)",
                anchor.x, anchor.w, anchor.y,
            )
        >
            <div class="folder-pop-body">{body}</div>
            <div class="folder-pop-tip" aria-hidden="true"></div>
        </div>
        <Show when=move || frost.get().is_some()>
            <Portal>
                {
                    let place = move || {
                        let (x, y, w, h) = frost.get().unwrap_or_default();
                        format!("left: {x}px; top: {y}px; width: {w}px; height: {h}px")
                    };
                    view! {
                        <div class="folder-pop-frost" aria-hidden="true" style=place>
                            <div
                                class="folder-pop-frost-copy"
                                style=move || {
                                    let (x, y, ..) = frost.get().unwrap_or_default();
                                    format!("transform: translate({}px, {}px)", -x, -y)
                                }
                            >
                                <div node_ref=frost_node class="folder-pop-frost-blur"></div>
                            </div>
                        </div>
                        // Portalled beside the popup, so it does not inherit
                        // the popup's `--folder-color` — it carries its own.
                        <div
                            class="folder-pop-tint"
                            aria-hidden="true"
                            style=move || format!("{} {}", tint.get_value(), place())
                        ></div>
                    }
                }
            </Portal>
        </Show>
    }
    .into_any()
}

/// Asked before filing when the conversation points back at ideas the folder
/// it is about to go into does not hold.
///
/// A conversation begun in one folder and carried on in another still
/// recalls the first, because the titles it was shown came from there.
/// Filing it in the second would leave those connections behind. Rather than
/// refuse, this says so and offers the folder to switch to — along with
/// filing here anyway, for when the move was deliberate.
#[component]
pub fn FolderMismatch(
    /// The folders holding the referenced ideas, most-referenced first.
    folders: Vec<ForeignReference>,
    /// The folder it would otherwise be filed into.
    #[prop(into)]
    here: String,
    on_file_here: Callback<()>,
    on_file_in: Callback<i64>,
    on_cancel: Callback<()>,
) -> impl IntoView {
    use_escape_layer(move || on_cancel.run(()));
    let here = StoredValue::new(here);
    view! {
        <div class="modal-overlay clear" on:click=move |_| on_cancel.run(())>
            <div class="modal folder-mismatch" on:click=|e: ev::MouseEvent| e.stop_propagation()>
                <h2 class="section">{move || t("chat_foreign_title")}</h2>
                <p class="blurb">{move || tv("chat_foreign_note", &[("folder", &here.get_value())])}</p>
                <ul class="folder-list">
                    {folders
                        .into_iter()
                        .map(|f| {
                            let (id, count) = (f.folder_id, f.count);
                            view! {
                                <li>
                                    <button
                                        class="folder-row"
                                        style=format!("--folder-color: {}", folder_color(&f.name))
                                        on:click=move |_| on_file_in.run(id)
                                    >
                                        <FolderMark name=f.name.clone() id=id />
                                        <span class="folder-name">{f.name.clone()}</span>
                                        <span class="row-meta">
                                            {move || {
                                                if count == 1 {
                                                    t("chat_foreign_one")
                                                } else {
                                                    tv("chat_foreign_count", &[("n", &count)])
                                                }
                                            }}
                                        </span>
                                    </button>
                                </li>
                            }
                        })
                        .collect::<Vec<_>>()}
                </ul>
                <div class="modal-actions">
                    <button class="btn" on:click=move |_| on_cancel.run(())>
                        {move || t("cancel")}
                    </button>
                    <button class="btn on" on:click=move |_| on_file_here.run(())>
                        {move || tv("chat_foreign_here", &[("folder", &here.get_value())])}
                    </button>
                </div>
            </div>
        </div>
    }
}

/// Pick a folder to move conversations into.
///
/// A dialog rather than entries on the context menu: one entry per folder
/// makes a menu taller than the window once there are more than a handful,
/// and there is nowhere to search.
///
/// A new folder can be made from here too, so separating a conversation out
/// does not mean backing out, making the folder, and starting the move again.
#[component]
pub fn MoveTo(
    /// One conversation, or several at once — an import batch.
    session_ids: Vec<i64>,
    /// The ids are notes', not conversations': a note takes the conversation
    /// behind it along, so the Notes list files a chat by its note.
    #[prop(optional)]
    notes: bool,
    #[prop(optional, into)] title: Option<String>,
    /// Told where they went.
    on_done: Callback<Folder>,
    on_close: Callback<()>,
) -> impl IntoView {
    let ids = StoredValue::new(session_ids);
    let folders = RwSignal::new(Vec::<Folder>::new());
    let query = RwSignal::new(String::new());
    // Only a press that started on the wash closes it.
    let down_on_wash = StoredValue::new(false);
    let new_name = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let find = NodeRef::<html::Input>::new();

    leptos::task::spawn_local(async move {
        if let Ok(f) = list_folders().await {
            let _ = folders.try_set(f);
        }
    });
    let doc: web_sys::EventTarget = document().into();
    listen_dom(&doc, "keydown", None, move |e| {
        if e.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|k| k.key() == "Escape") {
            on_close.run(());
        }
    });
    Effect::new(move |_| {
        if let Some(input) = find.get() {
            let _ = input.focus();
        }
    });

    let move_to = move |folder_id: i64, name: Option<String>| {
        leptos::task::spawn_local(async move {
            // One at a time: the store is behind one lock anyway, and a
            // failure part way says where it stopped rather than
            // half-happening in silence.
            let Some(moving) = ids.try_get_value() else { return };
            for id in &moving {
                let moved = if notes { move_note(*id, folder_id).await } else { move_session(*id, folder_id).await };
                if let Err(e) = moved {
                    let _ = error.try_set(Some(e));
                    return;
                }
            }
            let known = folders.try_with_untracked(|f| f.iter().find(|f| f.id == folder_id).cloned()).flatten();
            on_done.run(known.unwrap_or(Folder {
                id: folder_id,
                name: name.unwrap_or_default(),
                session_count: moving.len() as i64,
            }));
            on_close.run(());
        });
    };

    let create_and_move = move |e: ev::SubmitEvent| {
        e.prevent_default();
        let name = new_name.get_untracked().trim().to_string();
        if name.is_empty() {
            return;
        }
        leptos::task::spawn_local(async move {
            match create_folder(&name).await {
                Ok(id) => move_to(id, Some(name)),
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    let shown = move || {
        let q = query.with(|q| q.trim().to_lowercase());
        folders.with(|f| f.iter().filter(|f| f.name.to_lowercase().contains(&q)).cloned().collect::<Vec<_>>())
    };
    let heading = title.unwrap_or_else(|| {
        let n = ids.with_value(Vec::len);
        if n == 1 { "Move this conversation to".to_string() } else { format!("Move {n} conversations to") }
    });

    view! {
        <div
            class="modal-overlay"
            on:mousedown=move |e: ev::MouseEvent| down_on_wash.set_value(e.target() == e.current_target())
            on:click=move |e: ev::MouseEvent| {
                if e.target() == e.current_target() && down_on_wash.get_value() {
                    on_close.run(());
                }
            }
        >
            <div class="modal folder-modal" on:click=|e: ev::MouseEvent| e.stop_propagation()>
                <h2 class="section">{heading}</h2>
                {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
                <Show when=move || folders.with(|f| f.len() > 6)>
                    <input
                        node_ref=find
                        class="field"
                        placeholder="Find a folder"
                        prop:value=move || query.get()
                        on:input=move |e| query.set(event_target_value(&e))
                    />
                </Show>
                <ul class="folder-list">
                    <For each=shown key=|f| (f.id, f.name.clone(), f.session_count) let:f>
                        {
                            let id = f.id;
                            view! {
                                <li>
                                    <button class="folder-row" on:click=move |_| move_to(id, None)>
                                        <span class="folder-name">{f.name.clone()}</span>
                                        <span class="row-meta">{conversations(f.session_count)}</span>
                                    </button>
                                </li>
                            }
                        }
                    </For>
                </ul>

                // Separate it into somewhere new without leaving this dialog.
                <form class="row folder-new" on:submit=create_and_move>
                    <input
                        class="field"
                        placeholder="New folder"
                        prop:value=move || new_name.get()
                        on:input=move |e| new_name.set(event_target_value(&e))
                    />
                    <button class="btn" type="submit" disabled=move || new_name.with(|n| n.trim().is_empty())>
                        "Create and move"
                    </button>
                </form>

                <div class="modal-actions">
                    <button class="btn" on:click=move |_| on_close.run(())>"Cancel"</button>
                </div>
            </div>
        </div>
    }
}
