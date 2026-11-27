//! The Ideas tab's "Hierarchy" view: main ideas with the ideas that sparked
//! them nested beneath, each level collapsible.
//!
//! It is the same structure the map draws (many branches merging upward), as
//! rows. The tree itself is `shared::hierarchy`: this module draws the lines it
//! returns, keeps what is open and what is ticked, and owns the windows that
//! change the structure (gathering ideas under a main idea, asking the model
//! for proposals, rewording a claim, putting an idea under another).
//!
//! Rows are one height and nowrap so `WindowedList` can draw only the ones in
//! view: a long list of ideas is the normal case here, not the edge.

use std::collections::HashSet;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;

use crate::components::lists::{Bounds, ContextMenu, MenuItem, WindowedList};
use crate::components::main_idea::{
    attach, detach, EditClaimSheet, GatherSheet, IdeaPicker, SuggestSheet,
};
use crate::local::store;
use crate::shared::hierarchy::{
    all_refs, flatten, parent_choices, refs_for, toggle_selected, Folds, IdeaRef, Line, Row,
};
use crate::shared::i18n::{t, tv};
use crate::shared::ideas::{delete_idea, rate_ideas, Idea};
use crate::shared::labels::label_color;
use crate::shared::notes::quality_tip;
use crate::shared::notice::{notify, warn};

/// The two ways the Ideas tab lists ideas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdeasView {
    ByConversation,
    Hierarchy,
}

const VIEW_KEY: &str = "ideas.view";

impl IdeasView {
    /// The choice last made, remembered per person.
    pub fn remembered() -> Self {
        if crate::local::stored(VIEW_KEY).as_deref() == Some("hierarchy") {
            Self::Hierarchy
        } else {
            Self::ByConversation
        }
    }

    fn remember(self) {
        store(VIEW_KEY, if self == Self::Hierarchy { "hierarchy" } else { "conversation" });
    }
}

/// "By note | Hierarchy". Drawn in the head of both views, so the way back is
/// where the way in was. The by-note variant is still named `ByConversation`,
/// and remembered as "conversation", so a stored choice keeps working.
#[component]
pub fn ViewSwitch(mode: RwSignal<IdeasView>) -> impl IntoView {
    let pick = move |next: IdeasView| {
        next.remember();
        mode.set(next);
    };
    view! {
        <div class="hy-switch" role="group" aria-label=move || t("ideas_tree_switch")>
            <button
                type="button"
                class=move || (mode.get() == IdeasView::ByConversation).then_some("on")
                aria-pressed=move || (mode.get() == IdeasView::ByConversation).to_string()
                on:click=move |_| pick(IdeasView::ByConversation)
            >
                {move || t("ideas_tree_by_conversation")}
            </button>
            <button
                type="button"
                class=move || (mode.get() == IdeasView::Hierarchy).then_some("on")
                aria-pressed=move || (mode.get() == IdeasView::Hierarchy).to_string()
                on:click=move |_| pick(IdeasView::Hierarchy)
            >
                {move || t("ideas_tree_hierarchy")}
            </button>
        </div>
    }
}

/// What one row can reach. All handles, all `Copy`, so a row's closures take
/// their own copy.
#[derive(Clone, Copy)]
struct Ctx {
    selected: RwSignal<Vec<i64>>,
    folds: RwSignal<Folds>,
    ungathered_open: RwSignal<bool>,
    menu: RwSignal<Option<(f64, f64, Row)>>,
    ideas: Signal<Vec<Idea>>,
    picking: RwSignal<Option<i64>>,
    editing: RwSignal<Option<i64>>,
    on_open: Callback<i64>,
    reload: Callback<()>,
}

/// "Add under…", "Detach from …", and for a main idea "Edit claim" and
/// "Delete". Detaching is one entry per parent: an idea can sit under several.
fn menu_items(r: &Row, cx: Ctx) -> Vec<MenuItem> {
    let id = r.id;
    let mut items: Vec<MenuItem> = Vec::new();
    for parent in cx.ideas.with_untracked(|all| refs_for(&r.parents, all)) {
        let pid = parent.id;
        items.push(MenuItem::new(
            tv("ideas_tree_detach", &[("parent", &parent.title)]),
            Callback::new(move |()| detach(pid, id)),
        ));
    }
    items.push(MenuItem::new(
        t("ideas_tree_add_under"),
        Callback::new(move |()| cx.picking.set(Some(id))),
    ));
    if r.main {
        items.push(MenuItem::new(
            t("ideas_tree_edit_claim"),
            Callback::new(move |()| cx.editing.set(Some(id))),
        ));
        items.push(
            MenuItem::new(
                t("ideas_tree_delete"),
                Callback::new(move |()| {
                    leptos::task::spawn_local(async move {
                        match delete_idea(id).await {
                            Ok(()) => {
                                cx.reload.try_run(());
                            }
                            Err(e) => warn(e),
                        }
                    });
                }),
            )
            .danger()
            .confirm(t("ideas_tree_delete_ask")),
        );
    }
    items
}

fn caret(open: bool) -> &'static str {
    if open {
        "tree-caret"
    } else {
        "tree-caret closed"
    }
}

fn row_view(r: Row, cx: Ctx) -> AnyView {
    let id = r.id;
    let main = r.main;
    let open = r.open;
    let expandable = main && r.sparks > 0;
    let depth = r.depth;
    let for_menu = r.clone();
    let for_more = r.clone();

    let class = move || {
        let mut c = String::from("hy-row");
        if main {
            c.push_str(" main");
        }
        if cx.selected.with(|s| s.contains(&id)) {
            c.push_str(" picked");
        }
        c
    };

    let mark = if main {
        view! {
            <span class="hy-ring" data-tip=move || t("ideas_tree_main_tip") aria-hidden="true"></span>
        }
        .into_any()
    } else {
        view! {
            <span class="dot" style=format!("--dot-color: {}", label_color(&r.tag)) aria-hidden="true"></span>
        }
        .into_any()
    };

    let toggle = if expandable {
        view! {
            <button
                type="button"
                class="tree-toggle hy-toggle"
                aria-expanded=open.to_string()
                data-tip=move || if open { t("ideas_tree_hide") } else { t("ideas_tree_show") }
                on:click=move |_| {
                    cx.folds.update(|f| {
                        f.insert(id, !open);
                    })
                }
            >
                <span class=caret(open) aria-hidden="true"></span>
            </button>
        }
        .into_any()
    } else {
        view! { <span class="hy-toggle"></span> }.into_any()
    };

    let star = r.quality.filter(|q| crate::shared::hierarchy::is_strong(Some(*q))).map(|q| {
        let tip = quality_tip(q, &r.quality_why, &t("notes_rate_strong"));
        view! {
            <span class="hy-star" data-tip=tip.clone() aria-label=tip>"★"</span>
        }
    });

    let by = main.then(|| {
        let you = r.made_by == "person";
        view! {
            <span
                class=if you { "hy-by you" } else { "hy-by" }
                data-tip=move || {
                    if you { t("ideas_tree_by_you_tip") } else { t("ideas_tree_from_model_tip") }
                }
            >
                {move || if you { t("ideas_tree_by_you") } else { t("ideas_tree_from_model") }}
            </span>
        }
    });

    let sparks = (main && r.sparks > 0).then(|| {
        let (n, all) = (r.sparks, r.beneath);
        view! {
            <span class="hy-count" data-tip=move || tv("ideas_tree_sparks_tip", &[("n", &all)])>
                {move || {
                    if n == 1 { t("ideas_tree_sparks_one") } else { tv("ideas_tree_sparks", &[("n", &n)]) }
                }}
            </span>
        }
    });

    let also = (r.also_under > 0).then(|| {
        let n = r.also_under;
        view! {
            <span class="hy-also" data-tip=move || tv("ideas_tree_also_under_tip", &[("n", &n)])>
                {move || tv("ideas_tree_also_under", &[("n", &n)])}
            </span>
        }
    });

    let capped = r.capped.then(|| {
        view! {
            <span class="hy-also" data-tip=move || t("ideas_tree_capped_tip")>
                {move || t("ideas_tree_capped")}
            </span>
        }
    });

    let (title, tip) = (r.title.clone(), r.title.clone());
    view! {
        <li
            class=class
            style=format!("--hy-depth: {depth}")
            on:contextmenu=move |e: ev::MouseEvent| {
                e.prevent_default();
                cx.menu.set(Some((f64::from(e.client_x()), f64::from(e.client_y()), for_menu.clone())));
            }
        >
            {toggle}
            <input
                type="checkbox"
                class="hy-check"
                aria-label=move || t("ideas_tree_select")
                prop:checked=move || cx.selected.with(|s| s.contains(&id))
                on:change=move |_| cx.selected.update(|s| toggle_selected(s, id))
            />
            {mark}
            <button
                type="button"
                class="hy-title"
                data-tip=tip
                on:click=move |_| cx.on_open.run(id)
            >
                {title}
            </button>
            {star}
            {by}
            {sparks}
            {also}
            {capped}
            <button
                type="button"
                class="hy-more"
                aria-label="More"
                on:click=move |e: ev::MouseEvent| {
                    e.stop_propagation();
                    let at = e
                        .current_target()
                        .and_then(|target| wasm_bindgen::JsCast::dyn_into::<web_sys::Element>(target).ok())
                        .map(|el| Bounds::of(&el));
                    let (x, y) = at.map_or((f64::from(e.client_x()), f64::from(e.client_y())), |b| {
                        (b.left, b.top + b.height)
                    });
                    cx.menu.set(Some((x, y, for_more.clone())));
                }
            >
                "⋯"
            </button>
        </li>
    }
    .into_any()
}

fn heading_view(count: usize, open: bool, cx: Ctx) -> AnyView {
    let flip = move |_| cx.ungathered_open.update(|o| *o = !*o);
    view! {
        <li class="hy-row hy-section">
            <button type="button" class="tree-toggle hy-toggle" aria-expanded=open.to_string() on:click=flip>
                <span class=caret(open) aria-hidden="true"></span>
            </button>
            <button
                type="button"
                class="hy-title muted"
                data-tip=move || t("ideas_tree_ungathered_tip")
                on:click=flip
            >
                {move || t("ideas_tree_ungathered")}
            </button>
            <span class="tree-meta">{count}</span>
        </li>
    }
    .into_any()
}

/// What window is open over the list for the selection.
#[derive(Clone, Debug, PartialEq)]
enum Asking {
    Gather(Vec<IdeaRef>),
    /// `among`: the ideas picked, or `None` for every idea under nothing.
    Suggest(Option<Vec<i64>>),
}

/// The hierarchy view, head and all. `scroller` is the pane that scrolls it.
#[component]
pub fn IdeaTree(
    mode: RwSignal<IdeasView>,
    #[prop(into)] ideas: Signal<Vec<Idea>>,
    #[prop(into)] folder: Signal<Option<i64>>,
    scroller: NodeRef<html::Div>,
    /// Open an idea's file, main ideas included.
    on_open: Callback<i64>,
    /// Read the ideas again.
    reload: Callback<()>,
) -> impl IntoView {
    let selected = RwSignal::new(Vec::<i64>::new());
    let folds = RwSignal::new(Folds::new());
    let ungathered_open = RwSignal::new(false);
    let menu = RwSignal::new(None::<(f64, f64, Row)>);
    let picking = RwSignal::new(None::<i64>);
    let editing = RwSignal::new(None::<i64>);
    let asking = RwSignal::new(None::<Asking>);
    let rating = RwSignal::new(false);
    let cx = Ctx { selected, folds, ungathered_open, menu, ideas, picking, editing, on_open, reload };

    let lines = Memo::new(move |_| {
        ideas.with(|all| folds.with(|f| flatten(all, f, ungathered_open.get())))
    });
    let any_main = Memo::new(move |_| ideas.with(|all| all.iter().any(|i| i.kind == "main")));

    // An idea that has gone (deleted, set aside) cannot stay ticked, or the
    // count would name something nobody can see.
    Effect::new(move |_| {
        let live: HashSet<i64> = ideas.with(|all| all.iter().map(|i| i.id).collect());
        if selected.with_untracked(|s| s.iter().any(|id| !live.contains(id))) {
            selected.update(|s| s.retain(|id| live.contains(id)));
        }
    });

    let rate = move |_| {
        if rating.get_untracked() {
            return;
        }
        rating.set(true);
        let at = folder.get_untracked();
        leptos::task::spawn_local(async move {
            match rate_ideas(at).await {
                Ok(0) => notify(t("ideas_tree_rated_none")),
                Ok(1) => notify(t("ideas_tree_rated_one")),
                Ok(n) => notify(tv("ideas_tree_rated", &[("n", &n)])),
                Err(e) => warn(e),
            }
            reload.try_run(());
            let _ = rating.try_set(false);
        });
    };

    let picked_ids = move || selected.get_untracked();
    let finished = Callback::new(move |_: i64| {
        asking.set(None);
        selected.set(Vec::new());
        reload.run(());
    });
    // A proposal accepted leaves the window open for the next one; what was
    // ticked is spent only once the window closes on something made.
    let accepted = Callback::new(move |_: i64| {
        selected.set(Vec::new());
        reload.run(());
    });

    let row_for = move |line: Line, _last: bool| match line {
        Line::Row(r) => row_view(r, cx),
        Line::Ungathered { count, open } => heading_view(count, open, cx),
    };

    view! {
        <div class="hy-head">
            <ViewSwitch mode=mode />
            <span class="hy-head-gap"></span>
            <button
                type="button"
                class="btn"
                data-tip=move || t("ideas_tree_suggest_tip")
                on:click=move |_| asking.set(Some(Asking::Suggest(None)))
            >
                {move || t("ideas_tree_suggest")}
            </button>
            <button
                type="button"
                class=move || if rating.get() { "btn busy" } else { "btn" }
                data-tip=move || t("ideas_tree_rate_tip")
                disabled=move || rating.get()
                on:click=rate
            >
                {move || if rating.get() { t("ideas_tree_rating") } else { t("ideas_tree_rate") }}
            </button>
        </div>

        <Show when=move || ideas.with(Vec::is_empty)>
            <p class="empty">{move || t("ideas_tree_none")}</p>
        </Show>
        <Show when=move || ideas.with(|all| !all.is_empty()) && !any_main.get()>
            <p class="hy-none">{move || t("ideas_tree_no_mains")}</p>
        </Show>

        <WindowedList scroller=scroller class="hy-list" list=lines row=row_for />

        <Show when=move || selected.with(|s| !s.is_empty())>
            <div class="hy-bar" role="toolbar">
                <span class="hy-bar-count">
                    {move || tv("ideas_tree_selected", &[("n", &selected.with(Vec::len))])}
                </span>
                <button
                    type="button"
                    class="btn on"
                    on:click=move |_| {
                        let refs = ideas.with_untracked(|all| refs_for(&picked_ids(), all));
                        asking.set(Some(Asking::Gather(refs)));
                    }
                >
                    {move || t("ideas_tree_gather")}
                </button>
                <button
                    type="button"
                    class="btn"
                    on:click=move |_| asking.set(Some(Asking::Suggest(Some(picked_ids()))))
                >
                    {move || t("ideas_tree_suggest_from")}
                </button>
                <button type="button" class="btn" on:click=move |_| selected.set(Vec::new())>
                    {move || t("ideas_tree_clear")}
                </button>
            </div>
        </Show>

        {move || {
            menu.get().map(|(x, y, row)| {
                view! {
                    <ContextMenu
                        x=x
                        y=y
                        labelled=true
                        items=menu_items(&row, cx)
                        on_close=Callback::new(move |()| menu.set(None))
                    />
                }
            })
        }}

        {move || {
            asking.get().map(|what| match what {
                Asking::Gather(refs) => view! {
                    <GatherSheet
                        selected=refs
                        folder=folder.get_untracked()
                        on_done=finished
                        on_close=Callback::new(move |()| asking.set(None))
                    />
                }
                .into_any(),
                Asking::Suggest(among) => {
                    let titles = ideas.with_untracked(|all| all_refs(all));
                    view! {
                        <SuggestSheet
                            among=among
                            folder=folder.get_untracked()
                            titles=titles
                            on_done=accepted
                            on_close=Callback::new(move |()| asking.set(None))
                        />
                    }
                    .into_any()
                }
            })
        }}

        {move || {
            picking.get().map(|id| {
                let choices = ideas.with_untracked(|all| parent_choices(all, id));
                view! {
                    <IdeaPicker
                        title="main_idea_pick_parent"
                        choices=choices
                        on_pick=Callback::new(move |parent: i64| {
                            picking.set(None);
                            attach(parent, id);
                        })
                        on_close=Callback::new(move |()| picking.set(None))
                    />
                }
            })
        }}

        {move || {
            editing.get().and_then(|id| {
                let (title, claim) = ideas.with_untracked(|all| {
                    all.iter().find(|i| i.id == id).map(|i| (i.title.clone(), i.claim.clone()))
                })?;
                Some(view! {
                    <EditClaimSheet
                        idea_id=id
                        title=title
                        claim=claim
                        on_close=Callback::new(move |()| {
                            editing.set(None);
                            reload.run(());
                        })
                    />
                })
            })
        }}
    }
}
