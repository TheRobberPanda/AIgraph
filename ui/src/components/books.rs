//! The Outputs place: a shelf of books, one for everything the folder has been
//! made into.
//!
//! New with the place's rename from Make; there is no React file behind it. The
//! first book on the shelf is always the empty one, "Create new", which opens the
//! Make composer (`components/make.rs`); every other book is an output
//! (`MakeOutput`) and opens on the output's own page (`OutputFile`, in
//! `outputs.rs`). Both have a Back control that returns here, so the shelf is
//! the place's front page and the composer and the file are two rooms off it.
//!
//! The tile grid that used to list outputs inside Make (`MakeOutputs`) is gone:
//! the shelf took over its jobs, so renaming in place, "Re-try", archiving and
//! deleting live here, on a right-click of a book. An output the top bar's
//! making chip asks for (`request_open_make_output`) opens straight onto its
//! page.
//!
//! The classes are `shelf-*`, not `book-*`: the book writer already owns those.

use leptos::ev;
use leptos::prelude::*;

use crate::components::lists::{ContextMenu, MenuItem};
use crate::components::make::Make;
use crate::components::outputs::OutputFile;
use crate::format::short_date;
use crate::on_bus;
use crate::shared::compose::{
    delete_make_output, list_make_outputs, set_make_output_archived, update_make_output, MakeOutput,
};
use crate::shared::i18n::{t, tv};
use crate::shared::settings::format_label;
use crate::shared::small::{take_make_open_request, Making, MAKING_CHANGED};

/// Which room of the place is showing.
#[derive(Clone, Debug, PartialEq)]
enum Screen {
    Shelf,
    /// The composer. With an output, the composer starts by asking that
    /// output's instruction again.
    Create(Option<MakeOutput>),
    /// One output, open.
    Book(MakeOutput),
}

/// A book's one quiet line: what kind of file it is, and when it was made, if
/// that is known. Plain text so it can be tested; the date is formatted by the
/// caller (`short_date` reaches for the browser).
fn meta_line(kind: &str, made: Option<String>) -> String {
    match made {
        Some(when) => format!("{kind} · {when}"),
        None => kind.to_string(),
    }
}

fn book_meta(o: &MakeOutput) -> String {
    let made = (!o.created_at.is_empty()).then(|| short_date(&o.created_at));
    meta_line(format_label(&o.format), made)
}

/// The place. `folder` is the folder whose outputs are on the shelf.
#[component]
pub fn Outputs(
    folder: Option<i64>,
    /// In a narrow side panel the titles fold away; the composer and the file
    /// are told so.
    #[prop(optional)]
    compact: bool,
) -> impl IntoView {
    let outputs = RwSignal::new(Vec::<MakeOutput>::new());
    let error = RwSignal::new(None::<String>);
    let screen = RwSignal::new(Screen::Shelf);
    // Right-clicked book, and where.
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

    // The bar can ask for an output to be opened: the result of a make that
    // finished while the person was looking at something else. Taken now if it
    // is already waiting, and on every change after that.
    let take_request = move || {
        let Some(id) = take_make_open_request() else { return };
        leptos::task::spawn_local(async move {
            // Read again: it was filed a moment ago.
            match list_make_outputs(folder).await {
                Ok(os) => {
                    let found = os.iter().find(|o| o.id == id).cloned();
                    let _ = outputs.try_set(os);
                    if let Some(o) = found {
                        let _ = screen.try_set(Screen::Book(o));
                    }
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    take_request();
    on_bus!(MAKING_CHANGED, move |_: Option<Making>| take_request());

    let shown = Memo::new(move |_| {
        outputs.with(|all| all.iter().filter(|o| !o.archived).cloned().collect::<Vec<_>>())
    });

    let to_shelf = Callback::new(move |()| {
        screen.set(Screen::Shelf);
        refresh();
    });

    let commit_rename = Callback::new(move |id: i64| {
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
    });

    // The shelf and a book's page sit in the same shell the composer uses, so
    // the workbench's measures and the output page's container queries apply.
    let shell = if compact { "wb-shell wb-compact" } else { "wb-shell" };

    let shelf = move || {
        view! {
            <div class=shell>
                <div class="mk2-outputs-body shelf-page">
                    {move || error.get().map(|e| view! { <p class="error">{e}</p> })}
                    <BookShelf
                        outputs=shown
                        on_create=Callback::new(move |()| screen.set(Screen::Create(None)))
                        on_open=Callback::new(move |o: MakeOutput| screen.set(Screen::Book(o)))
                        on_menu=Callback::new(move |at: (f64, f64, MakeOutput)| menu.set(Some(at)))
                        renaming=renaming
                        on_rename=commit_rename
                    />
                    {move || {
                        menu.get()
                            .map(|(x, y, o)| {
                                let id = o.id;
                                let title = o.title.clone();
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
                                                    screen.set(Screen::Create(Some(again.clone())));
                                                }),
                                            ),
                                            // Putting something away is redoable (the
                                            // Archived bin brings it back).
                                            MenuItem::new(
                                                "Archive",
                                                Callback::new(move |()| {
                                                    leptos::task::spawn_local(async move {
                                                        if let Err(e) = set_make_output_archived(id, true).await {
                                                            let _ = error.try_set(Some(e));
                                                        }
                                                        refresh();
                                                    });
                                                }),
                                            )
                                            .confirm("Yes, archive it"),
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
            </div>
        }
    };

    view! {
        {move || match screen.get() {
            Screen::Shelf => shelf().into_any(),
            Screen::Create(Some(start)) => view! {
                <Make folder=folder compact=compact on_back=to_shelf start=start />
            }
                .into_any(),
            Screen::Create(None) => view! {
                <Make folder=folder compact=compact on_back=to_shelf />
            }
                .into_any(),
            Screen::Book(o) => view! {
                <div class=shell>
                    <div class="mk2-outputs-body">
                        <OutputFile output=o compact=compact on_close=to_shelf />
                    </div>
                </div>
            }
                .into_any(),
        }}
    }
}

/// The books, as a grid that fills the width. The first is always the empty one
/// that makes a new book; with nothing made yet it is the only one.
///
/// Drawing only: what a click does is the caller's (`Outputs`).
#[component]
pub fn BookShelf(
    #[prop(into)] outputs: Signal<Vec<MakeOutput>>,
    on_create: Callback<()>,
    on_open: Callback<MakeOutput>,
    /// A right-click: where, and which book.
    on_menu: Callback<(f64, f64, MakeOutput)>,
    /// The title being renamed in place, and the id to commit it for.
    renaming: RwSignal<Option<(i64, String)>>,
    on_rename: Callback<i64>,
) -> impl IntoView {
    view! {
        <ul class="shelf" aria-label=move || t("outputs_shelf_label")>
            <li>
                <button
                    type="button"
                    class="shelf-book shelf-book-new"
                    data-tip=move || t("outputs_create_tip")
                    on:click=move |_| on_create.run(())
                >
                    <span class="shelf-cover">
                        <span class="shelf-spine" aria-hidden="true"></span>
                        <span class="shelf-plus" aria-hidden="true">"+"</span>
                    </span>
                    <span class="shelf-caption">{move || t("outputs_create_new")}</span>
                </button>
            </li>
            <For
                each=move || outputs.get()
                key=|o| (o.id, o.updated_at.clone(), o.title.clone())
                let:o
            >
                {
                    let id = o.id;
                    let book = o.clone();
                    // The two branches are closures under a `Show` rather than one
                    // closure choosing between them: a closure that read the typed
                    // name would rebuild the field on every keystroke and take the
                    // caret with it.
                    let field = move || {
                        view! {
                            <input
                                class="field shelf-rename"
                                autofocus="autofocus"
                                aria-label="Rename this output"
                                prop:value=move || renaming.get().map(|(_, v)| v).unwrap_or_default()
                                on:input=move |e| {
                                    let v = event_target_value(&e);
                                    renaming.set(Some((id, v)));
                                }
                                on:blur=move |_| on_rename.run(id)
                                on:keydown=move |e: ev::KeyboardEvent| {
                                    if e.key() == "Escape" {
                                        renaming.set(None);
                                    }
                                    if e.key() == "Enter" {
                                        e.prevent_default();
                                        on_rename.run(id);
                                    }
                                }
                            />
                        }
                    };
                    let tile = move || {
                        let o = book.clone();
                        let opened = o.clone();
                        let pressed = o.clone();
                        let name = if o.title.is_empty() { t("outputs_untitled") } else { o.title.clone() };
                        view! {
                            <button
                                type="button"
                                class="shelf-book"
                                style=format!("--tone: {}%", 8 + (o.id.rem_euclid(4)) * 4)
                                data-tip=tv("outputs_open_tip", &[("title", &name)])
                                on:contextmenu=move |e: ev::MouseEvent| {
                                    e.prevent_default();
                                    on_menu.run((
                                        f64::from(e.client_x()),
                                        f64::from(e.client_y()),
                                        pressed.clone(),
                                    ));
                                }
                                on:click=move |_| on_open.run(opened.clone())
                            >
                                <span class="shelf-cover">
                                    <span class="shelf-spine" aria-hidden="true"></span>
                                    <span class="shelf-name">{name.clone()}</span>
                                    <span class="shelf-meta">{book_meta(&o)}</span>
                                </span>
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
                }
            </For>
        </ul>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_books_quiet_line_names_its_kind_and_leaves_out_a_missing_date() {
        assert_eq!(meta_line("PDF", None), "PDF");
        assert_eq!(meta_line("PDF", Some("20 Nov".into())), "PDF · 20 Nov");
    }
}
