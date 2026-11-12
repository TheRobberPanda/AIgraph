//! The folder's conversations, beside the one being had.
//!
//! The Think tab is where a folder is talked to, so its past is what sits next
//! to the present: every conversation filed here, one click to read it whole,
//! one to pick it back up and continue it. Scoped hard to the folder — a list
//! that quietly included a neighbouring folder's thinking would read as
//! something it is not.
//!
//! Four departures from the TSX, all forced by what is ported so far:
//!
//! * `useDeferredValue` has no counterpart here, so the filter follows what is
//!   typed rather than trailing a keystroke behind it. The work it saved —
//!   steady re-lists of `useMemo` output — is what a memo does anyway.
//! * A row's actions unfold from a `RailMenu` shaped like the React one, but
//!   `lists::MenuItem` has no `panel` slot, and the picker that panel drew
//!   (`CategoryPicker`) is not across yet. The "Category…" entry keeps its
//!   place in the row of icons and hands the conversation to
//!   `on_pick_category`, so the shell can open that picker beside the rail.
//! * The `ConversationFile` a comparison opens takes its `class` once, so the
//!   archived tint is applied by rebuilding the two panes when the archived
//!   set changes rather than by re-classing them in place.
//! * The frozen Bubik balloon keeps its frame but not its idle tree: the
//!   `Tree` glyph now lives in `helper.rs`, but the rail does not draw it yet.
//!
//! Was `ConversationsRail.tsx`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Duration;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use crate::components::deep::ConversationFile;
use crate::components::definitions::ImportNote;
use crate::components::folders::MoveTo;
use crate::components::kit::{Select, SelectOption, Sheet};
use crate::components::lists::{icon_for, Bounds, ContextMenu, MenuItem, WindowedList};
use crate::components::markdown::Markdown;
use crate::components::session_menu::{session_menu_items, SessionChange};
use crate::format::{auto_name, long_date, parse_ms, when_ago};
use crate::icons::{
    IconArchive, IconArrowUp, IconChevron, IconClock, IconClose, IconGroup, IconIdeas, IconRepeat,
    IconSearch, IconShort, IconStomach, IconTag,
};
use crate::local::listen_dom;
use crate::on_bus;
use crate::shared::categories::{categories, seed_from, CATEGORIES_CHANGED};
use crate::shared::chat::{
    delete_session, list_sessions, mark_session_opened, rename_session, set_session_archived,
    Archived, SessionSummary, SESSIONS_CHANGED, SESSION_ARCHIVED,
};
use crate::shared::hooks::use_remembered_open;
use crate::shared::i18n::{t, tv};
use crate::shared::ideas::on_ideas_changed;
use crate::shared::imports::{is_import_conversation, is_no_model_conversation};
use crate::shared::labels::label_color;
use crate::shared::settings::setting;
use crate::shared::similarity::{
    dismiss_repeat, dismissed_repeats, later_repeats, shared_words, text_similarity,
    REPEATS_CHANGED,
};
use crate::shared::small::{
    categories_in_rows, mark_read, recently_read, RAIL_CAT_CHANGED, RECENT_CHANGED, RECENT_LIMIT,
};
use crate::shared::talks::{by_newest, file_talk_for_digest, forget_talk, Talk, TALKS_CHANGED};
use crate::tauri::listen_scoped;

/// At or under this many turns a conversation may be marked short…
const SHORT_TURNS: i64 = 3;
/// …if it also says no more than this: one long pasted message is not short.
const SHORT_CHARS: f64 = 600.0;

/// How long a deleted row sits behind its restore notice before it goes. Long
/// enough to catch a slip, short enough that the row does not linger as a hole.
const HOLD_MS: u64 = 8_000;

/// A conversation queued for a re-read is not unread: it was read, and its
/// ideas are still there while it waits to be read again.
fn is_unread(s: &SessionSummary) -> bool {
    !s.reread_queued
        && !s.archived
        && (s.extract_state == "pending" || s.extract_state == "extracting")
}

/// Read once, then picked back up: the new turns wait for the next read, which
/// adds to what the first one found rather than starting over.
fn is_continued(s: &SessionSummary) -> bool {
    is_unread(s) && s.digested_turns > 0 && s.turn_count > s.digested_turns
}

fn is_short(s: &SessionSummary) -> bool {
    s.turn_count <= SHORT_TURNS && s.text_chars <= SHORT_CHARS
}

/// "3 ideas", or "1 idea" — never "1 ideas".
fn ideas_line(n: i64) -> String {
    if n == 1 {
        t("rail_idea")
    } else {
        tv("rail_ideas", &[("n", &n)])
    }
}

/// Which of the head's controls a button is: age and ideas order the list,
/// category narrows it to conversations wearing one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SortKey {
    Age,
    Ideas,
    Category,
}

impl SortKey {
    fn name(self) -> &'static str {
        match self {
            SortKey::Age => "Age",
            SortKey::Ideas => "Ideas",
            SortKey::Category => "Category",
        }
    }

    fn label(self) -> &'static str {
        match self {
            SortKey::Age => "Sort by age",
            SortKey::Ideas => "Sort by number of ideas",
            SortKey::Category => "Filter by category",
        }
    }

    /// Age and ideas order the list; category only narrows it, so it never
    /// becomes a rule.
    fn orders(self) -> bool {
        self != SortKey::Category
    }
}

fn sort_icon(key: SortKey) -> AnyView {
    match key {
        SortKey::Age => view! { <IconClock /> }.into_any(),
        SortKey::Ideas => view! { <IconIdeas /> }.into_any(),
        SortKey::Category => view! { <IconTag /> }.into_any(),
    }
}

/// One ordering rule. Several stack: the first decides, the next breaks its
/// ties, and so on. `asc` is the direction, so "oldest" and "fewest" are the
/// same rule pointing opposite ways.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SortRule {
    key: SortKey,
    asc: bool,
}

/// The choices an ordering button offers, with giving it up last.
fn sort_options(key: SortKey) -> &'static [(&'static str, Option<bool>)] {
    match key {
        SortKey::Age => &[
            ("Oldest", Some(true)),
            ("Newest", Some(false)),
            ("Off", None),
        ],
        _ => &[("Fewest", Some(true)), ("Most", Some(false)), ("Off", None)],
    }
}

/// What an applied ordering rule says on its button once the icon is gone.
fn rule_text(key: SortKey, asc: bool) -> &'static str {
    match (key, asc) {
        (SortKey::Age, true) => "Oldest",
        (SortKey::Age, false) => "Newest",
        (_, true) => "Fewest",
        (_, false) => "Most",
    }
}

/// One turn of a kept talk, back out of its transcript.
#[derive(Clone, Debug, PartialEq)]
struct TalkTurn {
    /// "user" or "assistant".
    role: &'static str,
    text: String,
}

/// A kept transcript, back into its turns: each starts with "You:" or
/// "Bubik:". The separator is a blank line, so a quoted blank line inside a
/// turn stays with it.
fn talk_turns(text: &str) -> Vec<TalkTurn> {
    let mut out: Vec<TalkTurn> = Vec::new();
    for part in split_turns(text) {
        if let Some(rest) = part.strip_prefix("You: ") {
            out.push(TalkTurn {
                role: "user",
                text: rest.trim().to_string(),
            });
        } else if let Some(rest) = part.strip_prefix("Bubik: ") {
            out.push(TalkTurn {
                role: "assistant",
                text: rest.trim().to_string(),
            });
        } else if let Some(last) = out.last_mut() {
            last.text.push_str("\n\n");
            last.text.push_str(part);
        } else {
            out.push(TalkTurn {
                role: "assistant",
                text: part.to_string(),
            });
        }
    }
    out
}

/// `/\n\n(?=(?:You|Bubik): )/` — a split before a speaker at a paragraph start.
fn split_turns(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0usize;
    let mut from = 0usize;
    while let Some(at) = text[from..].find("\n\n") {
        let at = from + at;
        let rest = &text[at + 2..];
        if rest.starts_with("You: ") || rest.starts_with("Bubik: ") {
            parts.push(&text[start..at]);
            start = at + 2;
        }
        from = at + 2;
    }
    parts.push(&text[start..]);
    parts
}

// ── deletes held behind a restore notice ────────────────────────────────────
//
// The work waits on a timer, and the timer's own callback has to be able to
// find it. A `StoredValue` would do, except the callbacks this is reached from
// (`Callback` and `MenuItem`) must be `Send`, and a held `FnOnce` closing over
// a timer handle is not. Timers live on this one thread regardless, so the
// holding pen is a thread-local and the callbacks only carry signals.

struct Held {
    timer: TimeoutHandle,
    run: Box<dyn FnOnce()>,
}

thread_local! {
    static HELD: RefCell<HashMap<String, Held>> = RefCell::new(HashMap::new());
}

/// Hold `run` for a few seconds under `key`, replacing whatever was held there.
fn hold(key: String, run: impl FnOnce() + 'static) {
    restore(&key);
    let k = key.clone();
    let timer = set_timeout_with_handle(
        move || {
            let held = HELD.with(|h| h.borrow_mut().remove(&k));
            if let Some(Held { run, .. }) = held {
                run();
            }
        },
        Duration::from_millis(HOLD_MS),
    );
    let Ok(timer) = timer else { return };
    HELD.with(|h| {
        h.borrow_mut().insert(
            key,
            Held {
                timer,
                run: Box::new(run),
            },
        )
    });
}

/// Take back what was held under `key`, without running it.
fn restore(key: &str) {
    let held = HELD.with(|h| h.borrow_mut().remove(key));
    if let Some(Held { timer, .. }) = held {
        timer.clear();
    }
}

/// Leaving the rail carries out what was waiting, rather than dropping it.
fn run_pending() {
    let all: Vec<Held> = HELD.with(|h| h.borrow_mut().drain().map(|(_, v)| v).collect());
    for Held { timer, run } in all {
        timer.clear();
        run();
    }
}

/// A category the comparison was flagged on: how alike, and the words shared.
#[derive(Clone, Debug, PartialEq)]
struct Why {
    score: f64,
    words: HashSet<String>,
}

/// A talk with Bubik right-clicked, and where.
#[derive(Clone, PartialEq)]
struct TalkMenu {
    x: f64,
    y: f64,
    above: Option<f64>,
    talk: Talk,
}

/// One folding section of the rail, laid out before it is drawn.
struct Section {
    key: &'static str,
    list: Vec<SessionSummary>,
    open: bool,
    head: Option<AnyView>,
}

#[component]
pub fn ConversationsRail(
    /// Which folder's conversations these are; unset is every folder.
    #[prop(optional)]
    folder: MaybeProp<i64>,
    /// Sits in the head beside the folder's name — the Read button, told how
    /// many here are waiting.
    #[prop(optional, into)]
    action: Option<Callback<usize, AnyView>>,
    /// Changes when a conversation has been filed, so the list is read again.
    #[prop(optional)]
    version: Signal<usize>,
    /// Pick an archived conversation back up as the live one.
    on_continue: Callback<i64>,
    /// The conversation open in the chat, shown as selected.
    #[prop(optional)]
    open_id: MaybeProp<i64>,
    /// A conversation is still loading; others can't be picked until it has.
    #[prop(optional)]
    busy: Signal<bool>,
    /// A conversation was deleted or archived from here, so the chat can let go
    /// of it if it is the one open.
    #[prop(optional, into)]
    on_gone: Option<Callback<i64>>,
    /// Where the row's "Category…" action sends the conversation, since the
    /// picker itself is drawn elsewhere. See the module note.
    #[prop(optional)]
    on_pick_category: Option<Callback<i64>>,
) -> impl IntoView {
    let sessions = RwSignal::new(None::<Vec<SessionSummary>>);
    let open = RwSignal::new(None::<i64>);
    // Whether the open conversation was reached from the repeat warning, so its
    // file can say so and offer to delete it. Kept for the banner below: in
    // this revision nothing opens a file that way, and a repeat is read side by
    // side instead.
    let open_repeat = RwSignal::new(false);
    // A repeat and the conversation it repeats, read side by side.
    let comparing = RwSignal::new(None::<(i64, i64)>);
    let error = RwSignal::new(None::<String>);
    // Right-clicked, and where.
    let menu = RwSignal::new(None::<SessionSummary>);
    let renaming = RwSignal::new(None::<(i64, String)>);
    // The conversation being filed somewhere else, or somewhere new.
    let moving = RwSignal::new(None::<i64>);
    // Archived ones are out of the way, not gone — one toggle brings them back.
    let show_archived = RwSignal::new(false);
    // The filter box, folded away until the magnifying glass is clicked.
    let finding = RwSignal::new(false);
    let query = RwSignal::new(String::new());
    // The category the search is narrowed to, from the dropdown.
    let cat_filter = RwSignal::new(String::new());
    // Which sections are unfolded, remembered between visits and restarts.
    let (unread_open, toggle_unread) = use_remembered_open("rail.unreadOpen", true);
    let (rest_open, toggle_rest) = use_remembered_open("rail.restOpen", true);
    let (bubik_open, toggle_bubik) = use_remembered_open("rail.bubikOpen", false);
    let (repeats_open, toggle_repeats) = use_remembered_open("rail.repeatsOpen", true);
    let (recent_open, toggle_recent) = use_remembered_open("rail.recentOpen", true);
    let recent_entries = RwSignal::new(recently_read());
    // How many the recent section holds, from Settings. 0 keeps it out.
    let recent_count = setting(|s| s.rail_recent_count);
    // Whether a row says its category as a word, or only as a dot. A preview
    // switch in Settings, read here so the rail redraws the moment it moves.
    let cat_in_rows = RwSignal::new(categories_in_rows());
    // The ordering rules in force, in the order they were added. Several stack:
    // the first orders the list, the next breaks its ties. Empty is the app's
    // own order: conversations as they were filed.
    let rules = RwSignal::new(Vec::<SortRule>::new());
    // Which sort button has been clicked and is showing its choices in place.
    let open_sort = RwSignal::new(None::<SortKey>);
    // Talks with Bubik: their own section, never filed with the conversations.
    let talks = RwSignal::new(by_newest());
    let reading_talk = RwSignal::new(None::<Talk>);
    // Each conversation's category, by id.
    let cat_map = RwSignal::new(categories());
    // Deleted, but held back for a while behind a notice that can restore it.
    // The row keeps its place so the notice sits where the conversation was.
    let doomed = RwSignal::new(HashSet::<i64>::new());
    let doomed_talks = RwSignal::new(HashSet::<i64>::new());
    // A talk with Bubik right-clicked, and where.
    let talk_menu = RwSignal::new(None::<TalkMenu>);
    // The one row being pointed at, so only it draws its icons.
    let hover = RwSignal::new(None::<i64>);
    // The single scroller every section's window is measured against.
    let scroller = NodeRef::<html::Div>::new();
    let find_box = NodeRef::<html::Input>::new();
    // Ids already shown, so one that arrives later can be animated in.
    let seen = StoredValue::new(None::<HashSet<i64>>);
    let arrived = RwSignal::new(HashSet::<i64>::new());
    let dismissed = RwSignal::new(dismissed_repeats());
    // Which conversations are archived, as the two panes of a comparison see
    // them. Only moves when the set really changes.
    let archived_now = RwSignal::new(HashSet::<i64>::new());

    // ── reading the list ────────────────────────────────────────────────────

    let refresh = move || {
        // Also fired from buses that can outlive the rail.
        let Some(which) = folder.try_get_untracked() else { return };
        leptos::task::spawn_local(async move {
            match list_sessions(which).await {
                Ok(list) => {
                    if let Some(before) = seen.try_get_value().flatten() {
                        let fresh: HashSet<i64> = list
                            .iter()
                            .filter(|s| !before.contains(&s.id))
                            .map(|s| s.id)
                            .collect();
                        if !fresh.is_empty() {
                            let _ = arrived.try_set(fresh);
                        }
                    }
                    let _ = seen.try_set_value(Some(list.iter().map(|s| s.id).collect()));
                    let archived: HashSet<i64> =
                        list.iter().filter(|s| s.archived).map(|s| s.id).collect();
                    if archived_now.try_with_untracked(|a| *a != archived) == Some(true) {
                        let _ = archived_now.try_set(archived);
                    }
                    // The categories the app assigned — the live annotation's,
                    // the digest's — go into the picker's cache, so the list it
                    // offers is the same list the categories on conversations
                    // come from.
                    seed_from(list.iter().map(|s| (s.id, s.category.as_str())));
                    let _ = sessions.try_set(Some(list));
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    // Deleted, archived or renamed anywhere else — the graph, the helper, the
    // trash.
    on_bus!(SESSIONS_CHANGED, move |()| refresh());
    // A conversation that has just been read gains its ideas, and the count on
    // its line goes stale unless this hears about it.
    on_ideas_changed(refresh);
    // Filed from the composer (Done, New) or by the idle timeout.
    listen_scoped::<Archived>(SESSION_ARCHIVED, move |_| refresh());
    on_bus!(RECENT_CHANGED, move |()| {
        let _ = recent_entries.try_set(recently_read());
    });
    on_bus!(RAIL_CAT_CHANGED, move |()| {
        let _ = cat_in_rows.try_set(categories_in_rows());
    });
    on_bus!(CATEGORIES_CHANGED, move |()| {
        let _ = cat_map.try_set(categories());
    });
    on_bus!(TALKS_CHANGED, move |()| {
        let _ = talks.try_set(by_newest());
    });
    on_bus!(REPEATS_CHANGED, move |()| {
        let _ = dismissed.try_set(dismissed_repeats());
    });

    // A different folder is a different list, not a list with new arrivals.
    Effect::new(move |_| {
        folder.get();
        seen.set_value(None);
        arrived.set(HashSet::new());
        sessions.set(None);
        refresh();
    });
    Effect::new(move |_| {
        if version.get() > 0 {
            refresh();
        }
    });

    {
        // A click anywhere but on the sort controls folds the open one away,
        // and one anywhere but on a row's own buttons puts its words back.
        // Registered once: the scope it belongs to is the rail's.
        let doc: web_sys::EventTarget = document().into();
        listen_dom(&doc, "mousedown", None, move |e| {
            if e.dyn_ref::<web_sys::MouseEvent>()
                .is_some_and(|m| m.button() == 2)
            {
                return;
            }
            let target = e
                .target()
                .and_then(|t| t.dyn_into::<web_sys::Element>().ok());
            let inside = |sel: &str| {
                target
                    .as_ref()
                    .is_some_and(|t| t.closest(sel).ok().flatten().is_some())
            };
            if open_sort.try_get_untracked().flatten().is_some() && !inside(".rail-sorts") {
                let _ = open_sort.try_set(None);
            }
            if menu.try_get_untracked().flatten().is_some() && !inside(".menu-btn, .tag-menu") {
                let _ = menu.try_set(None);
            }
        });
    }

    // The filter box takes the keyboard as soon as it is asked for.
    Effect::new(move |_| {
        if finding.get() {
            if let Some(input) = find_box.get() {
                let _ = input.focus();
            }
        }
    });

    // ── deleting, held and taken back ───────────────────────────────────────

    let delete_later = move |id: i64| {
        doomed.update(|d| {
            d.insert(id);
        });
        if let Some(gone) = on_gone {
            gone.run(id);
        }
        hold(format!("s{id}"), move || {
            leptos::task::spawn_local(async move {
                if let Err(e) = delete_session(id).await {
                    let _ = error.try_set(Some(e));
                }
                let _ = doomed.try_update(|d| {
                    d.remove(&id);
                });
                refresh();
            });
        });
    };
    let undelete = move |id: i64| {
        restore(&format!("s{id}"));
        doomed.update(|d| {
            d.remove(&id);
        });
    };
    let forget_later = move |id: i64| {
        doomed_talks.update(|d| {
            d.insert(id);
        });
        hold(format!("t{id}"), move || {
            forget_talk(id);
            let _ = doomed_talks.try_update(|d| {
                d.remove(&id);
            });
        });
    };
    let unforget = move |id: i64| {
        restore(&format!("t{id}"));
        doomed_talks.update(|d| {
            d.remove(&id);
        });
    };
    // Leaving the rail carries out what was waiting, rather than dropping it.
    crate::local::on_cleanup(run_pending);

    // ── what the list is made of ────────────────────────────────────────────

    let shown = Memo::new(move |_| {
        let archived = show_archived.get();
        sessions.with(|all| {
            all.as_ref()
                .map(|s| {
                    s.iter()
                        .filter(|s| s.archived == archived)
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        })
    });
    // The text each row is matched against, folded once per list rather than
    // once per row per keystroke — an imported archive is thousands of rows,
    // and lowercasing all of them on every letter is the whole cost of
    // filtering.
    let haystacks = Memo::new(move |_| {
        let map = cat_map.get();
        let mut out: HashMap<i64, String> = HashMap::new();
        sessions.with(|all| {
            for s in all.iter().flatten() {
                let cat = map.get(&s.id).map(String::as_str).unwrap_or("");
                out.insert(
                    s.id,
                    format!("{} {} {}", s.title, s.opening, cat).to_lowercase(),
                );
            }
        });
        out
    });
    let words = Memo::new(move |_| {
        let needle = query.get().trim().to_lowercase();
        if needle.is_empty() {
            Vec::new()
        } else {
            needle.split_whitespace().map(str::to_string).collect()
        }
    });
    // The chosen order, applied once to the archive-filtered list so every
    // section below it follows the same order. Rules stack: each settles what
    // the one before it left tied, and the app's own date order settles the
    // rest, so the list never jumps around.
    let sorted = Memo::new(move |_| {
        let mut list = shown.get();
        let rules = rules.get();
        if rules.is_empty() {
            return list;
        }
        let metric = |key: SortKey, s: &SessionSummary| -> f64 {
            match key {
                SortKey::Age => parse_ms(&s.started_at).unwrap_or(0.0),
                _ => s.idea_count as f64,
            }
        };
        list.sort_by(|a, b| {
            for r in &rules {
                let d = metric(r.key, a) - metric(r.key, b);
                if d != 0.0 {
                    return if r.asc {
                        d.total_cmp(&0.0)
                    } else {
                        (-d).total_cmp(&0.0)
                    };
                }
            }
            // Newest first, the same as the backend's own order, so a rule's
            // ties never read as a list that jumped oldest-first.
            let (ta, tb) = (
                parse_ms(&a.started_at).unwrap_or(0.0),
                parse_ms(&b.started_at).unwrap_or(0.0),
            );
            tb.total_cmp(&ta)
        });
        list
    });
    // Every word has to be in there somewhere, in any order: "tax march" finds
    // a conversation called "March, and the tax thing".
    let found = Memo::new(move |_| {
        let list = sorted.get();
        let words = words.get();
        let cat = cat_filter.get();
        if words.is_empty() && cat.is_empty() {
            return list;
        }
        let hay = haystacks.get();
        let map = cat_map.get();
        list.into_iter()
            .filter(|s| {
                let text = hay.get(&s.id).map(String::as_str).unwrap_or("");
                words.iter().all(|w| text.contains(w.as_str()))
                    // A category filter narrows to conversations wearing it;
                    // the words stay free for the title.
                    && (cat.is_empty() || map.get(&s.id) == Some(&cat))
            })
            .collect()
    });
    // Every category in use, in any folder — the cache is keyed by
    // conversation, not by the folder the rail happens to be showing.
    let all_categories = Memo::new(move |_| {
        let mut set = BTreeSet::new();
        cat_map.with(|m| {
            for c in m.values() {
                if !c.is_empty() {
                    set.insert(c.clone());
                }
            }
        });
        set.into_iter().collect::<Vec<_>>()
    });
    let found_talks = Memo::new(move |_| {
        if show_archived.get() {
            return Vec::new();
        }
        let words = words.get();
        talks.with(|all| {
            all.iter()
                .filter(|x| {
                    let hay = format!("{} {}", x.title, x.body()).to_lowercase();
                    words.iter().all(|w| hay.contains(w.as_str()))
                })
                .cloned()
                .collect::<Vec<_>>()
        })
    });
    let archived_count = Memo::new(move |_| {
        sessions.with(|all| {
            all.as_ref()
                .map_or(0, |s| s.iter().filter(|s| s.archived).count())
        })
    });
    let unread_count = Memo::new(move |_| {
        sessions.with(|all| {
            all.as_ref()
                .map_or(0, |s| s.iter().filter(|s| is_unread(s)).count())
        })
    });
    // Conversations that are likely the same thinking said twice, so the rail
    // can point from one to the other.
    let repeats = Memo::new(move |_| {
        let dismissed = dismissed.get();
        sessions.with(|all| later_repeats(all.as_deref().unwrap_or(&[]), &dismissed))
    });
    // A conversation is recent if it was opened lately. The local list is the
    // one that keeps a time; the store's own last-opened time fills in the
    // rest.
    let recent_order = Memo::new(move |_| {
        let mut stored: Vec<(String, i64)> = sessions.with(|all| {
            all.as_ref()
                .map(|s| {
                    s.iter()
                        .filter_map(|s| s.last_opened_at.clone().map(|at| (at, s.id)))
                        .collect()
                })
                .unwrap_or_default()
        });
        stored.sort_by(|a, b| b.0.cmp(&a.0));
        let mut out: Vec<i64> = recent_entries.with(|r| r.iter().map(|e| e.id).collect());
        for (_, id) in stored {
            if !out.contains(&id) {
                out.push(id);
            }
        }
        out
    });
    // When each conversation was last opened, for the rows in the recent
    // section: the local list's own time, else the store's.
    let opened_at = Memo::new(move |_| {
        let mut map: HashMap<i64, String> = HashMap::new();
        sessions.with(|all| {
            for s in all.iter().flatten() {
                if let Some(at) = &s.last_opened_at {
                    map.insert(s.id, at.clone());
                }
            }
        });
        recent_entries.with(|list| {
            for e in list {
                if !e.at.is_empty() {
                    map.insert(e.id, e.at.clone());
                }
            }
        });
        map
    });
    // Recent is its own folded section now, newest first: a conversation does
    // not leave where its digest state puts it, but the mark is no longer a
    // small chip scattered through the other sections.
    let recent = Memo::new(move |_| {
        let keep = recent_count
            .get()
            .map_or(RECENT_LIMIT, |n| n.max(0.0) as usize);
        if show_archived.get() || keep == 0 {
            return Vec::<SessionSummary>::new();
        }
        let found = found.get();
        recent_order
            .get()
            .into_iter()
            .filter_map(|id| found.iter().find(|s| s.id == id).cloned())
            .take(keep)
            .collect()
    });
    let in_recent =
        Memo::new(move |_| recent.with(|r| r.iter().map(|s| s.id).collect::<HashSet<_>>()));
    // What the match was made on, so the side-by-side can say why.
    let why = Memo::new(move |_| {
        let (repeat, original) = comparing.get()?;
        let a = sessions.with(|all| all.as_ref()?.iter().find(|x| x.id == repeat).cloned())?;
        let b = sessions.with(|all| all.as_ref()?.iter().find(|x| x.id == original).cloned())?;
        let ta = format!("{} {}", a.title, a.opening);
        let tb = format!("{} {}", b.title, b.opening);
        Some(Why {
            score: text_similarity(&ta, &tb),
            words: shared_words(&ta, &tb),
        })
    });

    // Add, change or drop one ordering rule, keeping its place in the stack.
    let apply_rule = Callback::new(move |(key, asc): (SortKey, Option<bool>)| {
        rules.update(|rs| {
            let at = rs.iter().position(|r| r.key == key);
            match (asc, at) {
                (None, _) => rs.retain(|r| r.key != key),
                (Some(asc), Some(i)) => rs[i] = SortRule { key, asc },
                (Some(asc), None) => rs.push(SortRule { key, asc }),
            }
        });
        open_sort.set(None);
    });

    // A right-clicked row's actions, laid out in place of its text. Kept for
    // just the one conversation, and ordered so the categories sit together.
    let menu_items = move |s: &SessionSummary| -> Vec<MenuItem> {
        let id = s.id;
        let archived = s.archived;
        let mut out: Vec<(usize, MenuItem)> = session_menu_items(
            s,
            Callback::new(move |(id, current): (i64, String)| renaming.set(Some((id, current)))),
            Callback::new(move |id: i64| moving.set(Some(id))),
            Callback::new(move |change: SessionChange| {
                if change == SessionChange::Deleted
                    || (change == SessionChange::Archived && !archived)
                {
                    if let Some(gone) = on_gone {
                        gone.run(id);
                    }
                }
                refresh();
            }),
            Callback::new(move |e: String| error.set(Some(e))),
            Some(Callback::new(move |id: i64| delete_later(id))),
        )
        .into_iter()
        .enumerate()
        .collect();
        out.push((
            out.len(),
            // Its category — the one-word type the map sorts conversations by.
            // "Category", never "group": Bubik heard "group these conversations"
            // as a request to file them into a folder, and folders are a
            // different thing entirely.
            MenuItem::new(
                "Category…",
                Callback::new(move |()| {
                    if let Some(pick) = on_pick_category {
                        pick.run(id);
                    }
                }),
            )
            .group("file")
            .icon(|| view! { <IconGroup /> }),
        ));
        if let Some(original) = repeats.with_untracked(|r| r.get(&id).copied()) {
            // The menu is a row of icons; without one these draw as empty
            // boxes, since no label rule in `icon_for` matches them.
            out.push((
                out.len(),
                MenuItem::new(
                    "Compare with the original",
                    Callback::new(move |()| comparing.set(Some((id, original)))),
                )
                .group("repeat")
                .icon(|| view! { <IconRepeat /> }),
            ));
            out.push((
                out.len(),
                MenuItem::new("Not a repeat", Callback::new(move |()| dismiss_repeat(id)))
                    .group("repeat")
                    .icon(|| view! { <IconClose /> }),
            ));
        }
        let rank = |g: Option<&str>| match g {
            Some("work") => 0,
            Some("file") => 1,
            Some("danger") => 2,
            _ => 3,
        };
        out.sort_by_key(|(i, item)| (rank(item.group.as_deref()), *i));
        out.into_iter().map(|(_, item)| item).collect()
    };

    // ── one row ─────────────────────────────────────────────────────────────

    let row = move |s: SessionSummary, last: bool| -> AnyView {
        let id = s.id;
        let name = {
            let auto = auto_name(&s.opening, 6);
            if !s.title.is_empty() {
                s.title.clone()
            } else if !auto.is_empty() {
                auto
            } else {
                tv("rail_untitled", &[("n", &id)])
            }
        };
        if doomed.with(|d| d.contains(&id)) {
            return view! {
                <DeletedNotice
                    name=name
                    last=last
                    on_restore=Callback::new(move |()| undelete(id))
                />
            }
            .into_any();
        }

        let imported = is_import_conversation(&s.model);
        let no_model = is_no_model_conversation(&s.model);
        let short = is_short(&s);
        let unread = is_unread(&s);
        let continued = is_continued(&s);
        let category = cat_map.with(|m| m.get(&id).cloned().unwrap_or_default());
        let as_word = cat_in_rows.get();
        let when = if s.started_at.is_empty() {
            String::new()
        } else {
            long_date(&s.started_at)
        };
        let turns = s.turn_count;
        let idea_count = s.idea_count;
        let digested = s.digested_turns;
        let reread = s.reread_queued;
        let repeat = repeats.with(|r| r.get(&id).copied());
        // The whole conversation, kept for the two callbacks that need one —
        // the actions and the menu they come from.
        let session = StoredValue::new(s);

        let rename_box = NodeRef::<html::Input>::new();
        let is_open = Signal::derive(move || open_id.get() == Some(id));
        // Opening the rename box re-renders the row, but typing in it must not:
        // this only moves when a different row starts being renamed.
        let renaming_here =
            Memo::new(move |_| renaming.with(|r| r.as_ref().map(|(rid, _)| *rid) == Some(id)));
        let rename_value =
            move || renaming.with(|r| r.as_ref().map(|(_, v)| v.clone()).unwrap_or_default());

        view! {
            <li
                class=move || {
                    let mut c = String::from("rail-item");
                    if arrived.with(|a| a.contains(&id)) {
                        c.push_str(" arrived");
                    }
                    if last {
                        c.push_str(" last");
                    }
                    c
                }
                on:mouseenter=move |_| hover.set(Some(id))
                on:mouseleave=move |_| hover.update(|h| {
                    if *h == Some(id) {
                        *h = None;
                    }
                })
                on:focus=move |_| hover.set(Some(id))
                on:focusout=move |_| hover.update(|h| {
                    if *h == Some(id) {
                        *h = None;
                    }
                })
                on:animationend=move |_| arrived.update(|a| {
                    a.remove(&id);
                })
                on:contextmenu=move |e: ev::MouseEvent| {
                    e.prevent_default();
                    // The row's text is swapped for its actions, in place. A
                    // second right-click on the same row puts the words back.
                    let same = menu.get_untracked().as_ref().map(|m| m.id) == Some(id);
                    menu.set(if same { None } else { Some(session.get_value()) });
                }
            >
                {move || {
                    if renaming_here.get() {
                        let node = rename_box;
                        crate::local::frame(move || {
                            if let Some(el) = node.try_get_untracked().flatten() {
                                let _ = el.focus();
                            }
                        });
                        view! {
                            <input
                                class="field rail-rename"
                                node_ref=rename_box
                                prop:value=rename_value
                                on:input=move |e| renaming.set(Some((id, event_target_value(&e))))
                                on:blur=move |_| renaming.set(None)
                                on:keydown=move |e: ev::KeyboardEvent| {
                                    if e.key() == "Escape" {
                                        renaming.set(None);
                                    }
                                    if e.key() != "Enter" {
                                        return;
                                    }
                                    let typed = renaming
                                        .with(|r| r.as_ref().map(|(_, v)| v.trim().to_string()));
                                    renaming.set(None);
                                    if let Some(typed) = typed.filter(|n| !n.is_empty()) {
                                        leptos::task::spawn_local(async move {
                                            if rename_session(id, &typed).await.is_ok() {
                                                refresh();
                                            }
                                        });
                                    }
                                }
                            />
                        }
                            .into_any()
                    } else {
                        // Both marks stand on their own, not in place of each
                        // other: a short import is both brought in and brief, so
                        // it carries the imported tag and the short mark.
                        let cat = category.clone();
                        let category_mark = if cat.is_empty() {
                            None
                        } else if as_word {
                            // Preview: the category as a word in the row, in the
                            // colour the map paints it, rather than only a dot
                            // the hover has to name.
                            let color = label_color(&cat);
                            Some(
                                view! {
                                    <span
                                        class="cat-chip"
                                        style=format!(
                                            "color: {color}; border-color: {color}",
                                        )
                                    >
                                        {cat.clone()}
                                    </span>
                                }
                                .into_any(),
                            )
                        } else {
                            // The category's own colour — the same colour the map
                            // paints the group — naming itself on hover, where
                            // the word used to sit as a chip.
                            let color = label_color(&cat);
                            let tip = cat.clone();
                            let named = format!("Category: {cat}");
                            Some(
                                view! {
                                    <span class="group-dot primary" data-tip=tip aria-label=named>
                                        <i style=format!("background: {color}")></i>
                                    </span>
                                }
                                .into_any(),
                            )
                        };
                        let recent_note = opened_at
                            .with(|m| m.get(&id).cloned())
                            .filter(|_| in_recent.with(|r| r.contains(&id)))
                            .map(|at| {
                                let ago = when_ago(&at);
                                let tip = tv("rail_recent_tip", &[("when", &at)]);
                                view! {
                                    <span class="recent-note" data-tip=tip>{ago}</span>
                                }
                                .into_any()
                            });
                        // "0 ideas" on one nobody has read yet reads as a verdict
                        // that nothing was in it.
                        let ideas_mark = if continued {
                            view! {
                                <span class="rail-ideas">{ideas_line(idea_count)}</span>
                                " "
                                <span class="rail-continued" data-tip=t("rail_continued_tip")>
                                    {tv("rail_continued_mark", &[("n", &(turns - digested))])}
                                </span>
                            }
                                .into_any()
                        } else if unread {
                            view! { <span class="rail-ideas">{t("rail_unread_mark")}</span> }
                                .into_any()
                        } else {
                            view! {
                                <span class=if idea_count == 0 {
                                    "rail-ideas none"
                                } else {
                                    "rail-ideas"
                                }>{ideas_line(idea_count)}</span>
                            }
                                .into_any()
                        };
                        view! {
                            <button
                                class=move || {
                                    let mut c = if imported {
                                        String::from("rail-row imported")
                                    } else {
                                        String::from("rail-row")
                                    };
                                    if is_open.get() {
                                        c.push_str(" open");
                                    }
                                    c
                                }
                                aria-current=move || is_open.get().then_some("true")
                                disabled=move || busy.get()
                                aria-busy=move || {
                                    (busy.get() && is_open.get()).then_some("true")
                                }
                                data-tip=t("rail_continue_tip")
                                on:click=move |_| on_continue.run(id)
                            >
                                <span class="rail-name">
                                    {category_mark}
                                    {imported.then(|| view! { <ImportNote compact=true /> })}
                                    {no_model.then(|| {
                                        view! {
                                            <span
                                                class="import-note nomodel-note"
                                                data-tip="Made without a model"
                                                aria-label="Made without a model"
                                            >
                                                <IconStomach />
                                            </span>
                                        }
                                    })}
                                    {short.then(|| {
                                        view! {
                                            <span
                                                class="import-note short-note"
                                                data-tip="Short conversation"
                                                aria-label="Short conversation"
                                            >
                                                <IconShort />
                                            </span>
                                        }
                                    })}
                                    <span class="rail-title-text">{name.clone()}</span>
                                    {recent_note}
                                    {reread.then(|| {
                                        view! {
                                            <span
                                                class="reread-note"
                                                data-tip="Waiting to be read again"
                                            >
                                                "re-read"
                                            </span>
                                        }
                                    })}
                                </span>
                                <span class="rail-meta">
                                    {when.clone()} " · "
                                    {tv("rail_turns", &[("n", &turns)])} " · " {ideas_mark}
                                </span>
                            </button>
                        }
                            .into_any()
                    }
                }}
                {move || {
                    if menu.with(|m| m.as_ref().map(|m| m.id) == Some(id)) {
                        let items = menu_items(&session.get_value());
                        Some(
                            view! {
                                // The row keeps its words; its actions unfold
                                // beneath it, pushing the rows below down rather
                                // than covering them.
                                <div class="rail-menu-drop">
                                    <RailMenu
                                        items=items
                                        on_close=Callback::new(move |()| menu.set(None))
                                    />
                                </div>
                            },
                        )
                    } else {
                        None
                    }
                }}
                {repeat.map(|original| {
                    view! {
                        <button
                            type="button"
                            class="repeat-mark"
                            data-tip=t("rail_repeat_tip")
                            aria-label="Likely repeated elsewhere"
                            on:click=move |_| comparing.set(Some((id, original)))
                        >
                            "!"
                        </button>
                    }
                })}
                <button
                    class="icon-btn rail-continue"
                    data-tip=t("rail_open_tip")
                    aria-label="Open this conversation on its own"
                    on:click=move |_| {
                        // Opening it to read counts as opening it: recency is
                        // not only for conversations picked back up in the chat.
                        mark_read(id);
                        leptos::task::spawn_local(async move {
                            let _ = mark_session_opened(id).await;
                        });
                        open_repeat.set(false);
                        open.set(Some(id));
                    }
                >
                    // Drawn only for the row being pointed at. The arrow is two
                    // paths, and a rail of thousands paid for every one of them
                    // on every restyle. The button keeps its size either way, so
                    // nothing moves when it appears.
                    {move || {
                        (hover.get() == Some(id)).then(|| view! { <IconArrowUp /> })
                    }}
                </button>
            </li>
        }
        .into_any()
    };

    // ── the sections, in order ──────────────────────────────────────────────

    let sections = move || -> Vec<Section> {
        let found = found.get();
        let recent = recent.get();
        // Not read yet goes first and on its own: "0 ideas" on one of these
        // means nobody has looked, not that nothing was there. The archived
        // view is one list, as before.
        let archived_view = show_archived.get();
        let unread_list: Vec<SessionSummary> = if archived_view {
            Vec::new()
        } else {
            found.iter().filter(|s| is_unread(s)).cloned().collect()
        };
        let unread_empty = unread_list.is_empty();
        let rest_list: Vec<SessionSummary> = if archived_view {
            found.clone()
        } else {
            found.iter().filter(|s| !is_unread(s)).cloned().collect()
        };
        let arrived_ids = arrived.get();

        let recent_head = view! {
            <button
                class="rail-section-head"
                aria-expanded=recent_open.get().to_string()
                on:click=move |_| toggle_recent.run(())
            >
                <IconChevron attr:class=if recent_open.get() { "flip" } else { "" } />
                {tv("rail_recent", &[("n", &recent.len())])}
            </button>
        }
        .into_any();
        let unread_head = view! {
            <button
                class="rail-section-head"
                aria-expanded=unread_open.get().to_string()
                on:click=move |_| toggle_unread.run(())
            >
                <IconChevron attr:class=if unread_open.get() { "flip" } else { "" } />
                {tv("rail_unread", &[("n", &unread_list.len())])}
            </button>
        }
        .into_any();
        let rest_head = (unread_list.len() > 0).then(|| {
            view! {
                <button
                    class="rail-section-head"
                    aria-expanded=rest_open.get().to_string()
                    on:click=move |_| toggle_rest.run(())
                >
                    <IconChevron attr:class=if rest_open.get() { "flip" } else { "" } />
                    {tv("rail_conversations", &[("n", &rest_list.len())])}
                </button>
            }
            .into_any()
        });
        let repeats_list: Vec<SessionSummary> = found
            .iter()
            .filter(|s| repeats.with(|r| r.contains_key(&s.id)))
            .cloned()
            .collect();
        let repeats_head = view! {
            <button
                class="rail-section-head"
                aria-expanded=repeats_open.get().to_string()
                data-tip=t("rail_repeats_tip")
                on:click=move |_| toggle_repeats.run(())
            >
                <IconChevron attr:class=if repeats_open.get() { "flip" } else { "" } />
                {tv("rail_repeats", &[("n", &repeats_list.len())])}
            </button>
        }
        .into_any();

        let mut out = vec![
            Section {
                key: "recent",
                open: recent_open.get() || recent.iter().any(|s| arrived_ids.contains(&s.id)),
                list: recent,
                head: Some(recent_head),
            },
            Section {
                key: "unread",
                open: unread_open.get() || unread_list.iter().any(|s| arrived_ids.contains(&s.id)),
                list: unread_list,
                head: Some(unread_head),
            },
            Section {
                key: "rest",
                // Alone, it has no heading to unfold it by, so it cannot stay
                // folded.
                open: rest_open.get()
                    || unread_empty
                    || rest_list.iter().any(|s| arrived_ids.contains(&s.id)),
                list: rest_list,
                head: rest_head,
            },
            Section {
                key: "repeats",
                open: repeats_open.get(),
                list: repeats_list,
                head: Some(repeats_head),
            },
        ];
        // Likely-repeated conversations, again, as ghost copies: a category of
        // their own to see at a glance what was flagged — without moving
        // anything, so a wrongly flagged one (say, among many imports) is still
        // where it always was, and waving the flag off here is the only thing
        // that hides it.
        out.retain(|s| !s.list.is_empty());
        out
    };

    let talk_rows = move || -> Vec<AnyView> {
        let found = found_talks.get();
        if found.is_empty() {
            return Vec::new();
        }
        let head = view! {
            <button
                class="rail-section-head"
                aria-expanded=bubik_open.get().to_string()
                on:click=move |_| toggle_bubik.run(())
            >
                <IconChevron attr:class=if bubik_open.get() { "flip" } else { "" } />
                {tv("rail_assistant", &[("n", &found.len())])}
            </button>
        }
        .into_any();
        let mut out = vec![head];
        if bubik_open.get() {
            let mut rows: Vec<AnyView> = Vec::new();
            for x in found {
                let bare = x
                    .title
                    .strip_prefix("Bubik: ")
                    .unwrap_or(&x.title)
                    .to_string();
                if doomed_talks.with(|d| d.contains(&x.id)) {
                    let id = x.id;
                    rows.push(
                        view! {
                            <DeletedNotice
                                name=bare
                                on_restore=Callback::new(move |()| unforget(id))
                            />
                        }
                        .into_any(),
                    );
                    continue;
                }
                let row = x.clone();
                let tip = x
                    .why
                    .clone()
                    .unwrap_or_else(|| "Read this talk".to_string());
                let opened = x.clone();
                rows.push(
                    view! {
                        <li
                            class="rail-item bubik"
                            on:contextmenu=move |e: ev::MouseEvent| {
                                e.prevent_default();
                                let box_ = e
                                    .current_target()
                                    .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                                    .map(|el| Bounds::of(&el));
                                if let Some(b) = box_ {
                                    talk_menu.set(Some(TalkMenu {
                                        x: b.left,
                                        y: b.top + b.height + 4.0,
                                        above: Some(b.top),
                                        talk: row.clone(),
                                    }));
                                }
                            }
                        >
                            <button
                                class="rail-row bubik"
                                data-tip=tip
                                on:click=move |_| reading_talk.set(Some(opened.clone()))
                            >
                                <span class="rail-name">
                                    <span
                                        class="import-note"
                                        data-tip="A talk with Bubik, not a conversation"
                                    >
                                        "Bubik"
                                    </span>
                                    {bare.clone()}
                                </span>
                                <span class="rail-meta">{long_date(&x.saved_at)}</span>
                            </button>
                        </li>
                    }
                    .into_any(),
                );
            }
            out.push(view! { <ul class="rail-list">{rows}</ul> }.into_any());
        }
        out
    };

    // ── the rail ────────────────────────────────────────────────────────────

    view! {
        <aside class="rail">
            <div class="rail-head">
                {move || action.map(|render| render.run(unread_count.get()))}
                {move || {
                    (archived_count.get() > 0 || show_archived.get())
                        .then(|| {
                            view! {
                                <button
                                    class=if show_archived.get() {
                                        "icon-btn rail-toggle on"
                                    } else {
                                        "icon-btn rail-toggle"
                                    }
                                    data-tip=if show_archived.get() {
                                        t("rail_current_tip")
                                    } else {
                                        tv("rail_archived_tip", &[("n", &archived_count.get())])
                                    }
                                    aria-label=if show_archived.get() {
                                        t("rail_current")
                                    } else {
                                        t("rail_archived")
                                    }
                                    on:click=move |_| show_archived.update(|v| *v = !*v)
                                >
                                    <IconArchive />
                                </button>
                            }
                        })
                }}
                <span class="rail-sorts" role="group" aria-label="Sort and filter conversations">
                    {move || {
                        let mut out: Vec<AnyView> = Vec::new();
                        for key in [SortKey::Age, SortKey::Ideas, SortKey::Category] {
                            let name = key.name();
                            let label = key.label();
                            let rule = rules.with(|rs| {
                                rs.iter().copied().find(|r| r.key == key && key.orders())
                            });
                            let filtered = cat_filter.get();
                            let on = if key.orders() { rule.is_some() } else { !filtered.is_empty() };
                            let is_open = open_sort.get() == Some(key);
                            let tip = if !key.orders() {
                                if filtered.is_empty() {
                                    label.to_string()
                                } else {
                                    format!("{label} — showing {filtered}")
                                }
                            } else if let Some(r) = rule {
                                format!("{label} — {}", rule_text(r.key, r.asc))
                            } else {
                                label.to_string()
                            };
                            // Age and Ideas: the icon gives way, in place, to
                            // the few choices. Picking one adds it to the stack,
                            // or drops it.
                            if is_open && key.orders() {
                                let mut choices: Vec<AnyView> = Vec::new();
                                for (choice, dir) in sort_options(key) {
                                    let active = match (rule, *dir) {
                                        (Some(r), Some(asc)) => r.asc == asc,
                                        (Some(_), None) => false,
                                        (None, None) => true,
                                        (None, Some(_)) => false,
                                    };
                                    let dir = *dir;
                                    let label = *choice;
                                    choices.push(
                                        view! {
                                            <button
                                                type="button"
                                                class=if active {
                                                    "rail-sort-opt on"
                                                } else {
                                                    "rail-sort-opt"
                                                }
                                                aria-pressed=active.to_string()
                                                on:click=move |_| apply_rule.run((key, dir))
                                            >
                                                {label}
                                            </button>
                                        }
                                        .into_any(),
                                    );
                                }
                                out.push(
                                    view! {
                                        <span class="rail-sort-open">
                                            <span class="rail-sort-name">{name}</span>
                                            {choices}
                                        </span>
                                    }
                                    .into_any(),
                                );
                                continue;
                            }
                            let face = if !key.orders() {
                                if filtered.is_empty() {
                                    sort_icon(key)
                                } else {
                                    let color = label_color(&filtered);
                                    view! {
                                        <i
                                            class="rail-cat-dot"
                                            style=format!("background: {color}")
                                        ></i>
                                        <span>{filtered.clone()}</span>
                                    }
                                        .into_any()
                                }
                            } else if let Some(r) = rule {
                                view! { <span>{rule_text(r.key, r.asc)}</span> }.into_any()
                            } else {
                                sort_icon(key)
                            };
                            // Category: the categories in use only, each in its
                            // own colour. Choosing one hides every conversation
                            // not under it; choosing it again puts them all
                            // back.
                            let cat_menu = (!key.orders() && is_open).then(|| {
                                let cats = all_categories.get();
                                let mut rows: Vec<AnyView> = Vec::new();
                                for c in &cats {
                                    let color = label_color(c);
                                    let chosen = cat_filter.get() == *c;
                                    let name = c.clone();
                                    rows.push(
                                        view! {
                                            <button
                                                type="button"
                                                class=if chosen {
                                                    "rail-sort-opt on"
                                                } else {
                                                    "rail-sort-opt"
                                                }
                                                aria-selected=chosen.to_string()
                                                on:click={
                                                    let name = name.clone();
                                                    move |_| {
                                                        let next = if cat_filter.with(|f| *f == name) {
                                                            String::new()
                                                        } else {
                                                            name.clone()
                                                        };
                                                        cat_filter.set(next);
                                                        open_sort.set(None);
                                                    }
                                                }
                                            >
                                                <i
                                                    class="rail-cat-dot"
                                                    style=format!("background: {color}")
                                                ></i>
                                                {c.clone()}
                                            </button>
                                        }
                                        .into_any(),
                                    );
                                }
                                if cats.is_empty() {
                                    rows.push(
                                        view! {
                                            <span class="rail-sort-empty">
                                                "No categories yet"
                                            </span>
                                        }
                                        .into_any(),
                                    );
                                }
                                view! {
                                    <div class="rail-cat-menu" role="listbox" aria-label="Categories">
                                        {rows}
                                    </div>
                                }
                                .into_any()
                            });
                            out.push(
                                view! {
                                    <span class="rail-sort-slot">
                                        <button
                                            type="button"
                                            class=if on {
                                                "rail-sort-current"
                                            } else {
                                                "icon-btn rail-sort-btn"
                                            }
                                            data-tip=tip.clone()
                                            aria-label=tip
                                            aria-pressed=on.to_string()
                                            aria-haspopup=(!key.orders()).then_some("listbox")
                                            aria-expanded=(!key.orders()).then_some(is_open.to_string())
                                            on:click=move |_| {
                                                open_sort.set(if is_open { None } else { Some(key) })
                                            }
                                        >
                                            {face}
                                        </button>
                                        {cat_menu}
                                    </span>
                                }
                                .into_any(),
                            );
                        }
                        out
                    }}
                </span>
                <button
                    class=move || {
                        if finding.get() {
                            "icon-btn rail-find-btn on"
                        } else {
                            "icon-btn rail-find-btn"
                        }
                    }
                    data-tip=t("rail_find_tip")
                    aria-label=t("rail_find")
                    aria-expanded=move || finding.get().to_string()
                    on:click=move |_| {
                        let was = finding.get_untracked();
                        finding.set(!was);
                        if was {
                            query.set(String::new());
                            cat_filter.set(String::new());
                        }
                    }
                >
                    <IconSearch />
                </button>
            </div>

            {move || {
                finding.get().then(|| {
                    let cats = all_categories.get();
                    let count = found.with(Vec::len);
                    let all = shown.with(Vec::len);
                    let options: Vec<SelectOption> = std::iter::once(SelectOption::new(
                        "",
                        "All categories",
                    ))
                    .chain(cats.iter().map(|c| SelectOption {
                        color: Some(label_color(c)),
                        ..SelectOption::new(c.clone(), c.clone())
                    }))
                    .collect();
                    view! {
                        <div class="rail-find">
                            <input
                                class="field rail-find-box"
                                node_ref=find_box
                                prop:value=move || query.get()
                                placeholder=move || t("rail_find_placeholder")
                                on:input=move |e| query.set(event_target_value(&e))
                                on:keydown=move |e: ev::KeyboardEvent| {
                                    if e.key() != "Escape" {
                                        return;
                                    }
                                    // First press clears what was typed, second
                                    // puts the box away.
                                    if query.with(|q| !q.is_empty()) {
                                        query.set(String::new());
                                    } else {
                                        finding.set(false);
                                    }
                                }
                            />
                            {(query.with(|q| !q.trim().is_empty())).then(|| {
                                view! {
                                    <span class="rail-find-count">
                                        {tv("rail_find_count", &[("n", &count), ("all", &all)])}
                                    </span>
                                }
                            })}
                            {(!cats.is_empty()).then(|| {
                                view! {
                                    <Select
                                        class="rail-find-cat"
                                        value=cat_filter
                                        label="Filter by category"
                                        tip="Only conversations of this category"
                                        on_change=Callback::new(move |v: String| cat_filter.set(v))
                                        options=Signal::stored(options)
                                    />
                                }
                            })}
                        </div>
                    }
                })
            }}

            {move || error.get().map(|e| view! { <p class="error">{e}</p> })}

            {move || {
                // `try_`: this closure can be run once more while the rail is
                // being taken down (a layout switch), after its signals are
                // disposed. Reading one then panics; an empty list does not.
                if sessions.try_with(Option::is_none).unwrap_or(true) {
                    return view! {
                        <p class="muted rail-empty">{t("rail_loading")}</p>
                    }
                        .into_any();
                }
                let shown_len = shown.with(Vec::len);
                let talks_len = found_talks.with(Vec::len);
                let found_len = found.with(Vec::len);
                if shown_len == 0 && talks_len == 0 {
                    return view! {
                        <p class="muted rail-empty">{t("rail_empty")}</p>
                    }
                        .into_any();
                }
                if found_len == 0 && talks_len == 0 {
                    return view! {
                        <p class="muted rail-empty">{t("rail_find_none")}</p>
                    }
                        .into_any();
                }
                let mut blocks: Vec<AnyView> = Vec::new();
                for sec in sections() {
                    blocks.push(
                        view! {
                            <div class=if sec.key == "repeats" {
                                "rail-section repeats"
                            } else {
                                "rail-section"
                            }>
                                {sec.head}
                                {sec.open
                                    .then(|| {
                                        view! {
                                            <WindowedList
                                                scroller=scroller
                                                class="rail-list"
                                                list=Signal::stored(sec.list)
                                                row=row
                                            />
                                        }
                                    })}
                            </div>
                        }
                        .into_any(),
                    );
                }
                let talk_rows = talk_rows();
                if !talk_rows.is_empty() {
                    blocks.push(
                        view! { <div class="rail-section rail-bubik">{talk_rows}</div> }.into_any(),
                    );
                }
                view! { <div class="rail-scroll" node_ref=scroller>{blocks}</div> }.into_any()
            }}
        </aside>

        {move || {
            talk_menu.get().map(|m| {
                let talk = m.talk.clone();
                let read = talk.clone();
                let forget = talk.clone();
                let already = talk.read_as.is_some();
                let send = talk.clone();
                let items = vec![
                    MenuItem::new("Read", Callback::new(move |()| reading_talk.set(Some(read.clone())))),
                    MenuItem::new(
                        if already { "In the digest already" } else { "Send to digest" },
                        Callback::new(move |()| {
                            if already {
                                return;
                            }
                            let talk = send.clone();
                            leptos::task::spawn_local(async move {
                                if let Err(e) = file_talk_for_digest(&talk).await {
                                    let _ = error.try_set(Some(e));
                                }
                            });
                        }),
                    ),
                    MenuItem::new("Forget", Callback::new(move |()| forget_later(forget.id)))
                        .danger(),
                ];
                let close = Callback::new(move |()| talk_menu.set(None));
                match m.above {
                    // Anchored under the row it belongs to: with no room below,
                    // the menu sits above it rather than over it.
                    Some(above) => view! {
                        <ContextMenu x=m.x y=m.y above=above on_close=close items=items.clone() />
                    }
                        .into_any(),
                    None => view! { <ContextMenu x=m.x y=m.y on_close=close items=items /> }
                        .into_any(),
                }
            })
        }}

        {move || {
            reading_talk.get().map(|talk| {
                let turns = talk_turns(talk.body());
                let title = talk.title.strip_prefix("Bubik: ").unwrap_or(&talk.title).to_string();
                let why = talk.why.clone();
                let id = talk.id;
                view! {
                    <Sheet class="sheet-talk" on_close=Callback::new(move |()| reading_talk.set(None))>
                        <div class="sheet-head rail-bubik">
                            <span
                                class="import-note talk-mark"
                                data-tip="A talk with Bubik, not a conversation"
                            >
                                "Bubik"
                            </span>
                            <h2 class="sheet-title">{title.clone()}</h2>
                            {why.clone().map(|w| view! { <span class="row-meta">{w}</span> })}
                            <button
                                class="btn danger"
                                on:click=move |_| {
                                    reading_talk.set(None);
                                    forget_later(id);
                                }
                            >
                                "Forget"
                            </button>
                        </div>
                        <div class="sheet-body">
                            // His balloon as it looked, drained of colour and
                            // stopped: the talk is over.
                            <div class="helper-anchor talk-frozen" aria-readonly="true">
                                <div class="helper-bubble" aria-label="Bubik">
                                    <div class="helper-name">"Bubik"</div>
                                    <div class="helper-log">
                                        {turns
                                            .clone()
                                            .into_iter()
                                            .map(|x| {
                                                if x.role == "user" {
                                                    view! {
                                                        <p class="helper-you">{x.text}</p>
                                                    }
                                                        .into_any()
                                                } else {
                                                    view! {
                                                        <div class="helper-say">
                                                            <Markdown text=x.text />
                                                        </div>
                                                    }
                                                        .into_any()
                                                }
                                            })
                                            .collect::<Vec<_>>()}
                                    </div>
                                    <div class="helper-big" aria-hidden="true"></div>
                                </div>
                            </div>
                        </div>
                    </Sheet>
                }
            })
        }}

        {move || {
            moving.get().map(|id| {
                view! {
                    <MoveTo
                        session_ids=vec![id]
                        on_done=Callback::new(move |_folder: crate::shared::folders::Folder| refresh())
                        on_close=Callback::new(move |()| moving.set(None))
                    />
                }
            })
        }}

        {move || {
            let id = open.get()?;
            let close = Callback::new(move |()| {
                open.set(None);
                open_repeat.set(false);
            });
            let unread = Signal::derive(move || {
                sessions
                    .with(|all| all.as_ref().and_then(|s| s.iter().find(|s| s.id == id)).cloned())
                    .is_some_and(|s| is_unread(&s))
            });
            let flagged = open_repeat.get() && repeats.with(|r| r.contains_key(&id));
            let original = repeats.with(|r| r.get(&id).copied());
            Some(
                view! {
                    <Sheet on_close=close>
                        {flagged.then(|| {
                            let banner = original;
                            view! {
                                <div class="repeat-banner">
                                    <span class="repeat-banner-text">
                                        <strong>"Likely repeated."</strong>
                                        " This reads like a conversation filed earlier."
                                    </span>
                                    <button
                                        class="btn"
                                        on:click=move |_| {
                                            if let Some(original) = banner {
                                                comparing.set(Some((id, original)));
                                            }
                                        }
                                    >
                                        "Side by side"
                                    </button>
                                    <button
                                        class="btn"
                                        on:click=move |_| {
                                            dismiss_repeat(id);
                                            open_repeat.set(false);
                                        }
                                    >
                                        <IconClose /> "Dismiss"
                                    </button>
                                    <button
                                        class="btn danger"
                                        on:click=move |_| {
                                            open.set(None);
                                            open_repeat.set(false);
                                            leptos::task::spawn_local(async move {
                                                if let Err(e) = delete_session(id).await {
                                                    let _ = error.try_set(Some(e));
                                                }
                                                refresh();
                                            });
                                        }
                                    >
                                        "Delete"
                                    </button>
                                </div>
                            }
                        })}
                        <ConversationFile
                            session_id=id
                            unread=unread
                            on_read=Callback::new(move |()| refresh())
                            repeat_warning=open_repeat.get()
                            on_close=close
                        />
                    </Sheet>
                },
            )
        }}

        {move || {
            let (repeat, original) = comparing.get()?;
            let archived = archived_now.get();
            let words = why.get();
            let shared = words.as_ref().map(|w| w.words.clone()).unwrap_or_default();
            let close = Callback::new(move |()| comparing.set(None));
            let dismiss = Callback::new(move |()| {
                dismiss_repeat(repeat);
                dismiss_repeat(original);
                comparing.set(None);
                open_repeat.set(false);
            });
            let archive = Callback::new(move |(id, archived): (i64, bool)| {
                archived_now.update(|set| {
                    if archived {
                        set.insert(id);
                    } else {
                        set.remove(&id);
                    }
                });
                leptos::task::spawn_local(async move {
                    if let Err(e) = set_session_archived(id, archived).await {
                        let _ = error.try_set(Some(e));
                    }
                    refresh();
                });
            });
            let depth = if open.get().is_some() { 1 } else { 0 };
            Some(view! {
                <Sheet depth=depth class="sheet-compare" on_close=close>
                    <div class="repeat-banner">
                        <span class="repeat-banner-text">
                            <strong>"Side by side."</strong>
                            " The later one, on the left, is marked as the repeat."
                            {words
                                .as_ref()
                                .map(|w| {
                                    let pct = (w.score * 100.0).round() as i64;
                                    let marks = w
                                        .words
                                        .iter()
                                        .map(|word| {
                                            view! {
                                                <mark class="repeated-word">{word.clone()}</mark>
                                            }
                                        })
                                        .collect::<Vec<_>>();
                                    view! {
                                        <span class="repeat-why">
                                            " Flagged because their titles and openings are "
                                            {pct}
                                            "% alike, sharing: "
                                            {marks}
                                        </span>
                                    }
                                })}
                        </span>
                        <button class="btn" on:click=move |_| comparing.set(None)>
                            <IconClose /> "Close"
                        </button>
                    </div>
                    <ComparePanes
                        words=Signal::stored(shared.clone())
                        repeat=repeat
                        original=original
                        archived=Signal::stored(archived.clone())
                        on_archive=archive
                        on_unmark=dismiss
                    />
                </Sheet>
            })
        }}
    }
}

/// A right-clicked row's actions, swapped into the row in place of its words:
/// one small icon button per action, the categories spaced apart. Right-clicked
/// again on the row, or pressing anywhere else, puts them back.
#[component]
fn RailMenu(items: Vec<MenuItem>, on_close: Callback<()>) -> impl IntoView {
    let armed = RwSignal::new(None::<String>);
    let items = StoredValue::new(items);
    view! {
        <span class="rail-menu">
            {move || {
                let all = items.get_value();
                let mut out: Vec<AnyView> = Vec::new();
                for (i, item) in all.iter().enumerate() {
                    let is_armed = armed.get().as_deref() == Some(item.label.as_str());
                    let prev = i.checked_sub(1).and_then(|p| all.get(p)).and_then(|p| p.group.clone());
                    if i > 0 && item.group != prev {
                        out.push(
                            view! { <span class="rail-menu-sep" aria-hidden="true"></span> }
                                .into_any(),
                        );
                    }
                    let primary = i == 0 && !item.danger && item.confirm.is_none();
                    let danger = item.danger;
                    let label = item.label.clone();
                    let confirm = item.confirm.clone();
                    let asked = confirm.clone();
                    let on_select = item.on_select;
                    let icon = icon_for(item);
                    let first = StoredValue::new(label.clone());
                    out.push(
                        view! {
                            <button
                                type="button"
                                class=move || {
                                    let mut c = String::from("menu-btn");
                                    if primary {
                                        c.push_str(" primary");
                                    }
                                    if danger || is_armed {
                                        c.push_str(" danger");
                                    }
                                    if is_armed {
                                        c.push_str(" armed");
                                    }
                                    c
                                }
                                on:mousedown=move |e: ev::MouseEvent| e.stop_propagation()
                                on:click=move |e: ev::MouseEvent| {
                                    e.stop_propagation();
                                    if asked.is_some() && !is_armed {
                                        armed.set(Some(first.get_value()));
                                        return;
                                    }
                                    on_select.run(());
                                    on_close.run(());
                                }
                                on:mouseleave=move |_| {
                                    if is_armed {
                                        armed.set(None);
                                    }
                                }
                                data-tip=if is_armed {
                                    confirm.clone().unwrap_or_else(|| label.clone())
                                } else {
                                    label.clone()
                                }
                                aria-label=if is_armed {
                                    confirm.clone().unwrap_or_else(|| label.clone())
                                } else {
                                    label.clone()
                                }
                            >
                                {match icon {
                                    Some(icon) => icon,
                                    None => label.clone().into_any(),
                                }}
                            </button>
                        }
                        .into_any(),
                    );
                }
                // The arrow that folds the menu back into the row's words: a
                // bare arrow, not another boxed button among the actions,
                // parked at the end of the row. Clicking it is the same
                // gesture as right-clicking the row again.
                out.push(
                    view! {
                        <button
                            type="button"
                            class="rail-menu-collapse"
                            data-tip="Put the words back"
                            aria-label="Close the actions"
                            on:mousedown=move |e: ev::MouseEvent| e.stop_propagation()
                            on:click=move |e: ev::MouseEvent| {
                                e.stop_propagation();
                                on_close.run(());
                            }
                        >
                            <IconArrowUp />
                        </button>
                    }
                    .into_any(),
                );
                out
            }}
        </span>
    }
}

/// Where a deleted row was, for a few seconds: it reads like the row, and asks
/// to be restored.
#[component]
fn DeletedNotice(
    name: String,
    #[prop(optional)] last: bool,
    on_restore: Callback<()>,
) -> impl IntoView {
    view! {
        <li class=if last { "rail-item rail-deleted last" } else { "rail-item rail-deleted" }>
            <span class="rail-row">
                <span class="rail-name">{name}</span>
                <span class="rail-meta">"Deleted"</span>
            </span>
            <button class="btn rail-restore" autofocus=true on:click=move |_| on_restore.run(())>
                "Restore"
            </button>
        </li>
    }
}

/// A repeat and its original, each file told the other's words so the sentences
/// said in both are marked on both sides.
#[component]
fn ComparePanes(
    /// The words the repeat was flagged on, marked lightly wherever they sit.
    words: Signal<HashSet<String>>,
    repeat: i64,
    original: i64,
    /// Which conversations are archived, so each pane's tint and button can
    /// follow. Read once, at the pane's own build: the file's class is not
    /// reactive, so the parent rebuilds these two when the set moves.
    archived: Signal<HashSet<i64>>,
    on_archive: Callback<(i64, bool)>,
    /// Takes the repeat mark off both.
    on_unmark: Callback<()>,
) -> impl IntoView {
    // Each pane's own words, for the other one to compare against.
    let texts = RwSignal::new(BTreeMap::<i64, String>::new());
    let menu = RwSignal::new(None::<(f64, f64)>);

    let pane = move |id: i64, other: i64, is_repeat: bool| -> AnyView {
        let compare_with =
            Signal::derive(move || texts.with(|m| m.get(&other).cloned().unwrap_or_default()));
        let is_archived = archived.get_untracked().contains(&id);
        let title_mark = if is_repeat {
            ViewFn::from(move || {
                view! {
                    <span
                        class="repeat-tag"
                        on:contextmenu=move |e: ev::MouseEvent| {
                            e.prevent_default();
                            menu.set(Some((f64::from(e.client_x()), f64::from(e.client_y()))));
                        }
                    >
                        <IconRepeat /> " Likely repeated"
                    </span>
                }
                .into_any()
            })
        } else {
            ViewFn::default()
        };
        let actions = ViewFn::from(move || {
            let archived = archived.get_untracked().contains(&id);
            view! {
                <button class="btn" on:click=move |_| on_archive.run((id, !archived))>
                    <IconArchive />
                    {if archived { " Unarchive" } else { " Archive" }}
                </button>
            }
            .into_any()
        });
        view! {
            <ConversationFile
                session_id=id
                repeat_warning=is_repeat
                class=if is_archived { "compare-archived" } else { "" }
                title_mark=title_mark
                compare_with=compare_with
                shared_words=words
                on_user_text=Callback::new(move |text: String| {
                    texts.update(|m| {
                        if m.get(&id) != Some(&text) {
                            m.insert(id, text.clone());
                        }
                    });
                })
                actions=actions
            />
        }
        .into_any()
    };

    view! {
        <div class="compare-panes">
            {pane(repeat, original, true)}
            {pane(original, repeat, false)}
            {move || {
                menu.get()
                    .map(|(x, y)| {
                        view! {
                            <ContextMenu
                                x=x
                                y=y
                                items=vec![MenuItem::new("Remove repeated tag", on_unmark)]
                                on_close=Callback::new(move |()| menu.set(None))
                            />
                        }
                    })
            }}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(extract_state: &str, turn_count: i64, digested: i64) -> SessionSummary {
        SessionSummary {
            extract_state: extract_state.to_string(),
            turn_count,
            digested_turns: digested,
            ..Default::default()
        }
    }

    #[test]
    fn a_queued_reread_is_not_unread() {
        assert!(is_unread(&summary("pending", 2, 0)));
        assert!(!is_unread(&summary("done", 2, 2)));
        let mut queued = summary("pending", 2, 0);
        queued.reread_queued = true;
        assert!(!is_unread(&queued));
    }

    #[test]
    fn a_continued_conversation_keeps_its_ideas() {
        assert!(is_continued(&summary("pending", 5, 3)));
        // Read and not carried on: nothing waits.
        assert!(!is_continued(&summary("pending", 3, 3)));
    }

    #[test]
    fn a_short_conversation_is_both_brief_and_small() {
        let mut s = summary("done", 2, 2);
        s.text_chars = 200.0;
        assert!(is_short(&s));
        s.text_chars = 900.0;
        assert!(!is_short(&s));
    }

    #[test]
    fn a_kept_talk_comes_back_apart() {
        let turns = talk_turns("You: one\n\nBubik: two\n\nstill two\n\nYou: three");
        assert_eq!(turns.len(), 3);
        assert_eq!(turns[0].role, "user");
        assert_eq!(turns[1].text, "two\n\nstill two");
        assert_eq!(turns[2].text, "three");
    }
}
