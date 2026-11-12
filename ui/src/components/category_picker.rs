//! The menu that files a conversation under one category. Was
//! `CategoryPicker.tsx`.
//!
//! A conversation wears exactly one, because the category is what the map goes
//! by: the colour its node takes and the group it is drawn with. Creating,
//! renaming and deleting live in the categories table in Settings; the menu
//! only picks, and takes the person there.

use leptos::html;
use leptos::prelude::*;
use leptos::portal::Portal;

use crate::components::lists::Bounds;
use crate::icons::{IconCheck, IconPencil, IconPlus};
use crate::on_bus;
use crate::shared::categories::{
    category_of, known_categories, open_category_manager, toggle_category, CATEGORIES_CHANGED,
};
use crate::shared::chat::set_session_category;
use crate::shared::escape::use_escape_layer;
use crate::shared::labels::label_color;

#[component]
pub fn CategoryPicker(
    session_id: i64,
    /// The conversation's own category button, which the menu grows from.
    anchor: Bounds,
    on_close: Callback<()>,
) -> impl IntoView {
    // Clicking a category wears it, clicking it again takes it off.
    let current = RwSignal::new(category_of(Some(session_id)));
    on_bus!(CATEGORIES_CHANGED, move |()| {
        let _ = current.try_set(category_of(Some(session_id)));
    });
    use_escape_layer(move || on_close.run(()));

    let node = NodeRef::<html::Div>::new();
    // Placed from the menu's own measured box, so it never runs past the
    // window's edge — a menu opened near the bottom of the rail would
    // otherwise be cut off at exactly the categories furthest down.
    let pos = RwSignal::new(None::<(f64, f64)>);
    Effect::new(move |_| {
        let Some(el) = node.get() else { return };
        let menu = Bounds::of(&el);
        let window = window();
        let inner_width = window.inner_width().ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
        let inner_height = window.inner_height().ok().and_then(|v| v.as_f64()).unwrap_or(0.0);
        let margin = 8.0;
        let left = anchor.left.max(margin).min(inner_width - menu.width - margin);
        let below = anchor.top + anchor.height + 4.0;
        let top = if below + menu.height + margin <= inner_height {
            below
        } else {
            (anchor.top - menu.height - 4.0).max(margin)
        };
        pos.set(Some((left, top)));
    });

    // Wear it, or take it off — and the category goes to the store, which locks
    // it against the app's own guesses.
    let pick = move |category: &str| {
        let stored = toggle_category(session_id, category);
        leptos::task::spawn_local(async move {
            let _ = set_session_category(session_id, &stored).await;
        });
    };
    let manage = move |adding: bool| {
        open_category_manager(adding);
        on_close.run(());
    };

    let categories = StoredValue::new(known_categories());
    let anchor_bottom = anchor.top + anchor.height + 4.0;
    view! {
        <Portal>
            <div
                node_ref=node
                class="tag-menu"
                role="dialog"
                aria-label="Category"
                style:position="fixed"
                style:left=move || format!("{}px", pos.get().map_or(anchor.left, |p| p.0))
                style:top=move || format!("{}px", pos.get().map_or(anchor_bottom, |p| p.1))
                style:visibility=move || pos.get().is_none().then_some("hidden")
            >
                <div class="tag-menu-list">
                    <For each=move || categories.get_value() key=|c| c.clone() let:category>
                        {
                            let mine = category.clone();
                            let on = Signal::derive(move || current.get() == mine);
                            let colour = label_color(&category);
                            let chosen = category.clone();
                            view! {
                                <button
                                    type="button"
                                    class=move || {
                                        if on.get() { "tag-menu-item on" } else { "tag-menu-item" }
                                    }
                                    aria-pressed=move || on.get().to_string()
                                    title=move || {
                                        on.get()
                                            .then_some("The map groups this conversation by this category")
                                    }
                                    on:click=move |_| pick(&chosen)
                                >
                                    <span class="tag-menu-check" aria-hidden="true">
                                        {move || on.get().then(|| view! { <IconCheck /> })}
                                    </span>
                                    <i
                                        class="tag-dot"
                                        style=format!("background: {colour}")
                                        aria-hidden="true"
                                    ></i>
                                    {category.clone()}
                                </button>
                            }
                        }
                    </For>
                </div>
                <div class="tag-menu-foot">
                    <button
                        class="tag-menu-new"
                        type="button"
                        data-tip="Only when no category fits — new categories are discouraged"
                        on:click=move |_| manage(true)
                    >
                        <IconPlus />
                        "New category"
                    </button>
                    <button
                        class="tag-menu-new tag-menu-edit"
                        type="button"
                        data-tip="Rename, re-describe or delete categories"
                        on:click=move |_| manage(false)
                    >
                        <IconPencil />
                        "Edit"
                    </button>
                </div>
            </div>
        </Portal>
    }
}
