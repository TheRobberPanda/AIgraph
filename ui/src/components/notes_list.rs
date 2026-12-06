//! The Notes list: every note in the folder.
//!
//! A conversation has a note (`source_session_id`) only once it was asked for
//! (Make note), and that note is a row like any other. The conversations without
//! one are never rows among the notes: the ones filed under no note lead the
//! list in a section that folds away, and the rest are drawn under the note they
//! are filed under, each a chat mark and a title, newest first, the first few of
//! them with "more" for the rest. A click on one picks it back up in the chat
//! and leaves the page on screen as it is; a drag moves it to another note or
//! out to the noteless (`drag.rs`). Pinned notes lead the notes. Scoped hard to
//! the folder: a list that quietly included a neighbouring folder's thinking
//! would read as something it is not.
//!
//! What a click on a note's row does is the host's to say (`ListPrimary`): the
//! Notes places open the note in the editor, and the Chat tab picks the
//! conversation back up, with the note reached by the row's second button.
//! How the notes and the conversations are joined, ordered, searched and
//! sectioned is plain logic in `shared::notes`; this file draws it. The head
//! has one ordering control (`FilterBubble`), the archive toggle and the filter
//! box. A note may wear one of the preset tags; no rating or reading-state UI
//! lives here any more.
//!
//! Departures from the TSX it started as, all forced by what was ported:
//!
//! * `useDeferredValue` has no counterpart here, so the filter follows what is
//!   typed rather than trailing a keystroke behind it. The work it saved —
//!   steady re-lists of `useMemo` output — is what a memo does anyway.
//! * The `ConversationFile` a comparison opens takes its `class` once, so the
//!   archived tint is applied by rebuilding the two panes when the archived
//!   set changes rather than by re-classing them in place.
//! * The frozen Bubik balloon keeps its frame but not its idle tree: the
//!   `Tree` glyph now lives in `helper.rs`, but the list does not draw it yet.
//!
//! Was `conversations_rail.rs` (itself `ConversationsRail.tsx`).

mod drag;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use self::drag::{drop_key, lit, Drag, DragLayer, Group};
use crate::components::conv_rail::use_conversations_by_note;
use crate::components::deep::ConversationFile;
use crate::components::folders::MoveTo;
use crate::components::kit::Sheet;
use crate::components::lists::{icon_for, Bounds, ContextMenu, MenuItem, WindowedList};
use crate::components::markdown::Markdown;
use crate::format::{long_date, parse_ms, when_ago};
use crate::icons::{
    IconArchive, IconBook, IconChats, IconChevron, IconClose, IconExpand, IconPencil, IconPin,
    IconPlus, IconRepeat, IconReturn, IconSearch, IconSliders, IconTag,
};
use crate::local::{listen_dom, store, stored};
use crate::on_bus;
use crate::shared::categories::{seed_from, DEFAULT_CATEGORIES};
use crate::shared::labels::label_color;
use crate::shared::chat::{
    delete_session, list_sessions, mark_session_opened, rename_session, set_session_archived,
    Archived, SessionSummary, SESSIONS_CHANGED, SESSION_ARCHIVED,
};
use crate::shared::escape::use_escape_layer;
use crate::shared::hooks::use_remembered_open;
use crate::shared::i18n::{t, tv};
use crate::shared::ideas::on_ideas_changed;
use crate::shared::note_convs::{
    behind_more, file_conversation, noteless, show_conversation_page, NoteConversation,
};
use crate::shared::notes::{
    archive_note, create_note, delete_note, find_rows, join_rows, list_notes, listed_rows,
    map_note, map_state_key, mark_fresh, pin_note, pinned_first, recent_rows, rename_note,
    row_haystack, row_name, row_preview, rows_in_view, sort_rows, tag_note, Metric, NoteRow,
    NOTES_CHANGED,
};
use crate::shared::notice::{notify, warn};
use crate::shared::settings::setting;
use crate::shared::similarity::{
    dismiss_repeat, dismissed_repeats, later_repeats, shared_words, text_similarity,
    REPEATS_CHANGED,
};
use crate::shared::small::{mark_read, recently_read, RECENT_CHANGED, RECENT_LIMIT};
use crate::shared::talks::{by_newest, file_talk_for_digest, forget_talk, Talk, TALKS_CHANGED};
use crate::tauri::listen_scoped;

/// How long a deleted row sits behind its restore notice before it goes. Long
/// enough to catch a slip, short enough that the row does not linger as a hole.
const HOLD_MS: u64 = 8_000;

/// What clicking a row does. The list sits in two kinds of place, and what a
/// person reaches for there differs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListPrimary {
    /// The Notes places: the row opens its note in the editor.
    OpenNote,
    /// Inside the Chat tab: a chat row picks its conversation back up, and a
    /// note the writer made opens in the editor. A chat row's second button
    /// opens its note.
    ContinueChat,
}

/// What a row's actions are acting on, for the folder picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MoveTarget {
    Note(i64),
    /// A conversation with no note yet.
    Session(i64),
}

/// "3 ideas", or "1 idea" — never "1 ideas".
fn ideas_line(n: i64) -> String {
    if n == 1 {
        t("rail_idea")
    } else {
        tv("rail_ideas", &[("n", &n)])
    }
}

/// Which of the filter bubble's groups a rule belongs to: age, or the number
/// of ideas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SortKey {
    Age,
    Ideas,
}

impl SortKey {
    /// The name a rule is saved under. Changing one forgets the rules saved
    /// under it, so a new rule gets a new name.
    fn name(self) -> &'static str {
        match self {
            SortKey::Age => "Age",
            SortKey::Ideas => "Ideas",
        }
    }

    /// The reverse of `name`. Names this version does not know — a rule a
    /// past version saved and a later one dropped (Quality, Category) — are
    /// `None`, and are left out rather than failing.
    fn from_name(name: &str) -> Option<SortKey> {
        match name {
            "Age" => Some(SortKey::Age),
            "Ideas" => Some(SortKey::Ideas),
            _ => None,
        }
    }

    /// The group's heading in the bubble.
    fn label(self) -> &'static str {
        match self {
            SortKey::Age => "Age",
            SortKey::Ideas => "Ideas",
        }
    }

    fn metric(self) -> Metric {
        match self {
            SortKey::Age => Metric::Age,
            SortKey::Ideas => Metric::Ideas,
        }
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

/// The choices a group offers, with giving it up last.
fn sort_options(key: SortKey) -> &'static [(&'static str, Option<bool>)] {
    match key {
        SortKey::Age => &[("Newest", Some(false)), ("Oldest", Some(true)), ("Off", None)],
        SortKey::Ideas => &[("Most", Some(false)), ("Fewest", Some(true)), ("Off", None)],
    }
}

/// What an applied ordering rule is called, for the filter button's hint.
fn rule_text(key: SortKey, asc: bool) -> &'static str {
    match (key, asc) {
        (SortKey::Age, true) => "Oldest",
        (SortKey::Age, false) => "Newest",
        (SortKey::Ideas, true) => "Fewest",
        (SortKey::Ideas, false) => "Most",
    }
}

/// Whether a choice in a group is the one in force: the rule's own direction,
/// or "Off" when the group has no rule.
fn is_active(rule: Option<SortRule>, dir: Option<bool>) -> bool {
    match (rule, dir) {
        (Some(r), Some(asc)) => r.asc == asc,
        (Some(_), None) => false,
        (None, None) => true,
        (None, Some(_)) => false,
    }
}

/// Add, change or drop one ordering rule, keeping its place in the stack.
fn apply_rule(rules: &mut Vec<SortRule>, key: SortKey, dir: Option<bool>) {
    let at = rules.iter().position(|r| r.key == key);
    match (dir, at) {
        (None, _) => rules.retain(|r| r.key != key),
        (Some(asc), Some(i)) => rules[i] = SortRule { key, asc },
        (Some(asc), None) => rules.push(SortRule { key, asc }),
    }
}

/// Where the rules in force are kept between visits.
const RULES_KEY: &str = "rail.sortRules";

/// The rules as saved: `Age:desc,Ideas:asc`, in stacking order.
fn rules_to_text(rules: &[SortRule]) -> String {
    rules
        .iter()
        .map(|r| format!("{}:{}", r.key.name(), if r.asc { "asc" } else { "desc" }))
        .collect::<Vec<_>>()
        .join(",")
}

/// The rules back out of what was saved. A part that is not a rule this
/// version knows — an unknown name, no direction, anything unreadable, or a
/// group given twice — is skipped without a word, so a rule a past version
/// saved and this one has dropped costs only itself, never the others.
fn rules_from_text(text: &str) -> Vec<SortRule> {
    let mut out: Vec<SortRule> = Vec::new();
    for part in text.split(',') {
        let Some((name, dir)) = part.split_once(':') else { continue };
        let Some(key) = SortKey::from_name(name.trim()) else { continue };
        let asc = match dir.trim() {
            "asc" => true,
            "desc" => false,
            _ => continue,
        };
        if out.iter().all(|r| r.key != key) {
            out.push(SortRule { key, asc });
        }
    }
    out
}

/// The parts of a row's one line of subtext, in order, with the empty ones
/// left out. What has been mapped out of the note ("mapped out", "not mapped
/// out"…) is the last part, and is drawn as its own span after these so that
/// "not mapped out" can be quieter than the rest (`row_map_part`).
fn row_subtext_parts(when: &str, detail: &str) -> Vec<String> {
    [when, detail].into_iter().filter(|p| !p.is_empty()).map(str::to_string).collect()
}

/// The last part of a row's subtext: the string key that says how much of the
/// note's own words is on the map, and the state itself, for the class that
/// styles it. `None` for a row with no note and for a note with none of the
/// person's words in it.
fn row_map_part(r: &NoteRow) -> Option<(&'static str, String)> {
    let note = r.note.as_ref()?;
    map_state_key(&note.map_state).map(|key| (key, note.map_state.clone()))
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

/// One line of the list: a note, one of the conversations filed under it, the
/// line that shows the rest of those, or the head of the noteless ones. Each is a
/// height of its own, which is what `WindowedList`'s `kind` is for.
#[derive(Clone, Debug, PartialEq)]
enum Line {
    Note {
        row: NoteRow,
        /// Conversations follow, so no rule is drawn under the note itself.
        kids: bool,
    },
    Conv {
        conv: NoteConversation,
        /// The last line of its group: the rule goes under it.
        end: bool,
        /// The note it is drawn under; none among the noteless.
        under: Group,
    },
    /// "more", or "less" once the note's conversations are all out.
    More { note: i64, expanded: bool },
    /// The head of the conversations filed under no note.
    Loose { count: usize, open: bool },
}

/// Which measured height a line has.
fn line_kind(line: &Line) -> usize {
    match line {
        Line::Note { .. } => 0,
        Line::Conv { .. } => 1,
        Line::More { .. } => 2,
        Line::Loose { .. } => 3,
    }
}

/// The notes as lines, each followed by the conversations filed under it, most
/// recent first (as `by_note` hands them). `limit` of them show, all of them for
/// a note in `expanded`, with a "more" or "less" line where there are more than
/// that; a limit of nought shows none. A note in `gone` is being deleted and
/// takes its conversations out of sight with it.
fn lines_of(
    list: Vec<NoteRow>,
    convs: &HashMap<i64, Vec<NoteConversation>>,
    gone: &HashSet<i64>,
    limit: usize,
    expanded: &HashSet<i64>,
) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::with_capacity(list.len());
    for row in list {
        let note = row.note_id().filter(|_| limit > 0 && !gone.contains(&row.key()));
        let all: &[NoteConversation] =
            note.and_then(|id| convs.get(&id)).map_or(&[][..], Vec::as_slice);
        let more = note.filter(|_| all.len() > limit);
        let open = more.is_some_and(|id| expanded.contains(&id));
        let shown = if open { all.len() } else { all.len().min(limit) };
        out.push(Line::Note { row, kids: shown > 0 });
        for (i, conv) in all[..shown].iter().enumerate() {
            let end = more.is_none() && i + 1 == shown;
            out.push(Line::Conv { conv: conv.clone(), end, under: note });
        }
        if let Some(note) = more {
            out.push(Line::More { note, expanded: open });
        }
    }
    out
}

/// What stands where the list goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Body {
    Loading,
    Empty,
    NoneFound,
    List,
}

#[component]
pub fn NotesList(
    /// Which folder's notes these are; unset is every folder.
    #[prop(optional)]
    folder: MaybeProp<i64>,
    /// Changes when a conversation has been filed, so the list is read again.
    #[prop(optional)]
    version: Signal<usize>,
    /// Pick a conversation back up as the live one.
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
    /// The note the editor shows. A row opens its note by setting it; the row
    /// that holds it is shown as selected.
    open_note: RwSignal<Option<i64>>,
    primary: ListPrimary,
    /// Told when a note has been opened from here, so the host can bring the
    /// editor on screen if it is not already.
    #[prop(optional, into)]
    on_open_note: Option<Callback<i64>>,
    /// The list's last row, under the part that scrolls and always in view.
    /// The host puts there what belongs with the list but is not a note: the
    /// chat's folder, which the conversation is filed in.
    #[prop(optional, into)]
    footer: Option<Callback<(), AnyView>>,
) -> impl IntoView {
    // Every row of the folder, current and set aside alike; `None` until the
    // first read is in. The conversations are kept apart as well: the repeat
    // comparison and the compare sheet read them, not the rows.
    let rows = RwSignal::new(None::<Vec<NoteRow>>);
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
    let menu = RwSignal::new(None::<NoteRow>);
    // The row being renamed (by `NoteRow::key`) and what is typed so far.
    let renaming = RwSignal::new(None::<(i64, String)>);
    // The note or conversation being filed somewhere else, or somewhere new.
    let moving = RwSignal::new(None::<MoveTarget>);
    let creating = RwSignal::new(false);
    // Bumped per read: a slow answer for a read already overtaken is dropped.
    let ticket = StoredValue::new(0u64);
    // Archived ones are out of the way, not gone — one toggle brings them back.
    let show_archived = RwSignal::new(false);
    // The filter box, folded away until the magnifying glass is clicked.
    let finding = RwSignal::new(false);
    let query = RwSignal::new(String::new());
    // Which sections are unfolded, remembered between visits and restarts.
    let (bubik_open, toggle_bubik) = use_remembered_open("rail.bubikOpen", false);
    let recent_entries = RwSignal::new(recently_read());
    // How many the recent section holds, from Settings. 0 keeps it out.
    let recent_count = setting(|s| s.rail_recent_count);
    // The ordering rules in force, in the order they were added, and kept
    // between visits. Several stack: the first orders the list, the next
    // breaks its ties. Empty is the app's own order: notes as they were last
    // edited.
    let rules = RwSignal::new(rules_from_text(&stored(RULES_KEY).unwrap_or_default()));
    Effect::new(move |_| store(RULES_KEY, &rules.with(|r| rules_to_text(r))));
    // Talks with Bubik: their own section, never filed with the conversations.
    let talks = RwSignal::new(by_newest());
    let reading_talk = RwSignal::new(None::<Talk>);
    // Deleted, but held back for a while behind a notice that can restore it.
    // The row keeps its place so the notice sits where it was. By row key.
    let doomed = RwSignal::new(HashSet::<i64>::new());
    let doomed_talks = RwSignal::new(HashSet::<i64>::new());
    // The same for the conversation rows under a note, by session id.
    let doomed_convs = RwSignal::new(HashSet::<i64>::new());
    // A conversation row right-clicked or being renamed, by session id.
    let conv_menu = RwSignal::new(None::<i64>);
    let conv_renaming = RwSignal::new(None::<(i64, String)>);
    // A talk with Bubik right-clicked, and where.
    let talk_menu = RwSignal::new(None::<TalkMenu>);
    // The note whose preset tags are laid out under its row.
    let tagging = RwSignal::new(None::<i64>);
    // The one row being pointed at, so only it draws its icons.
    let hover = RwSignal::new(None::<i64>);
    // The single scroller every section's window is measured against.
    let scroller = NodeRef::<html::Div>::new();
    let find_box = NodeRef::<html::Input>::new();
    // Row keys already shown, so one that arrives later can be animated in.
    let seen = StoredValue::new(None::<HashSet<i64>>);
    let arrived = RwSignal::new(HashSet::<i64>::new());
    let dismissed = RwSignal::new(dismissed_repeats());
    // Which conversations are archived, as the two panes of a comparison see
    // them. Only moves when the set really changes.
    let archived_now = RwSignal::new(HashSet::<i64>::new());
    // The conversations filed under each note, for the lines under its title,
    // and how many of them show before "more", from Settings.
    let note_convs = use_conversations_by_note();
    let per_note = setting(|s| s.rail_convs_per_note);
    // The notes whose conversations are all out. Not kept between visits.
    let expanded = RwSignal::new(HashSet::<i64>::new());
    let (loose_open, toggle_loose) = use_remembered_open("rail.looseOpen", false);
    // The conversation row being pressed or dragged, and whether the click that
    // follows a drag is still to be ignored.
    let drag = RwSignal::new(None::<Drag>);
    let swallow = StoredValue::new(false);

    // ── reading the list ────────────────────────────────────────────────────

    let refresh = move || {
        // Also fired from buses that can outlive the list.
        let Some(which) = folder.try_get_untracked() else { return };
        let Some(mine) = ticket.try_update_value(|n| {
            *n += 1;
            *n
        }) else {
            return;
        };
        leptos::task::spawn_local(async move {
            let (live, aside, convs) = futures::join!(
                list_notes(which, false),
                list_notes(which, true),
                list_sessions(which)
            );
            if ticket.try_get_value() != Some(mine) {
                return;
            }
            let mut failed = false;
            let mut all_notes = Vec::new();
            for got in [live, aside] {
                match got {
                    Ok(mut list) => all_notes.append(&mut list),
                    Err(e) => {
                        failed = true;
                        let _ = error.try_set(Some(e));
                    }
                }
            }
            let list = match convs {
                Ok(list) => list,
                Err(e) => {
                    failed = true;
                    let _ = error.try_set(Some(e));
                    // Without the conversations, the notes still stand.
                    sessions.try_get_untracked().flatten().unwrap_or_default()
                }
            };
            if !failed {
                let _ = error.try_set(None);
            }
            let joined = join_rows(all_notes, &list);
            if let Some(before) = seen.try_get_value().flatten() {
                let fresh: HashSet<i64> = joined
                    .iter()
                    .map(NoteRow::key)
                    .filter(|k| !before.contains(k))
                    .collect();
                if !fresh.is_empty() {
                    let _ = arrived.try_set(fresh);
                }
            }
            let _ = seen.try_set_value(Some(joined.iter().map(NoteRow::key).collect()));
            let archived: HashSet<i64> = list.iter().filter(|s| s.archived).map(|s| s.id).collect();
            if archived_now.try_with_untracked(|a| *a != archived) == Some(true) {
                let _ = archived_now.try_set(archived);
            }
            // The categories the store holds go into the shared category cache
            // (`shared::categories`), which other places read. The list no
            // longer shows them, but it is still where every conversation is
            // read, so it keeps feeding it.
            seed_from(list.iter().map(|s| (s.id, s.category.as_str())));
            // Only what really moved is set: a save in the editor announces
            // itself, and a list rebuilt for nothing would drop the box a row
            // is being renamed in.
            if sessions.try_with_untracked(|s| s.as_ref() != Some(&list)) == Some(true) {
                let _ = sessions.try_set(Some(list));
            }
            if rows.try_with_untracked(|r| r.as_ref() != Some(&joined)) == Some(true) {
                let _ = rows.try_set(Some(joined));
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
    // Made, saved, set aside or moved: from the editor, or from anywhere else.
    listen_scoped::<serde_json::Value>(NOTES_CHANGED, move |_| refresh());
    on_bus!(RECENT_CHANGED, move |()| {
        let _ = recent_entries.try_set(recently_read());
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
        rows.set(None);
        refresh();
    });
    Effect::new(move |_| {
        if version.get() > 0 {
            refresh();
        }
    });

    {
        // A click anywhere but on a row's own buttons puts its words back.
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
            if !inside(".menu-btn") {
                if menu.try_get_untracked().flatten().is_some() {
                    let _ = menu.try_set(None);
                }
                if conv_menu.try_get_untracked().flatten().is_some() {
                    let _ = conv_menu.try_set(None);
                }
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

    // `key` is the row's, `note` and `session` what it is made of. A chat is
    // deleted through its conversation, which takes its note along; a note the
    // writer made through its own command.
    let delete_later = move |key: i64, note: Option<i64>, session: Option<i64>| {
        doomed.update(|d| {
            d.insert(key);
        });
        if let Some(gone) = on_gone {
            if let Some(id) = session {
                gone.run(id);
            }
        }
        hold(format!("r{key}"), move || {
            leptos::task::spawn_local(async move {
                let done = match (session, note) {
                    (Some(id), _) => delete_session(id).await,
                    (None, Some(id)) => delete_note(id).await,
                    (None, None) => Ok(()),
                };
                match done {
                    // The editor is told only now: until the delete happens the
                    // note is still there to be restored, and an editor that
                    // had moved on to "the newest note" would pick it again.
                    Ok(()) => {
                        if note.is_some() && open_note.try_get_untracked().flatten() == note {
                            let _ = open_note.try_set(None);
                        }
                    }
                    Err(e) => {
                        let _ = error.try_set(Some(e));
                    }
                }
                let _ = doomed.try_update(|d| {
                    d.remove(&key);
                });
                refresh();
            });
        });
    };
    let undelete = move |key: i64| {
        restore(&format!("r{key}"));
        doomed.update(|d| {
            d.remove(&key);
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
        rows.with(|all| rows_in_view(all.as_deref().unwrap_or(&[]), archived))
    });
    // The text each row is matched against, folded once per list rather than
    // once per row per keystroke — an imported archive is thousands of rows,
    // and lowercasing all of them on every letter is the whole cost of
    // filtering.
    let haystacks = Memo::new(move |_| {
        let mut out: HashMap<i64, String> = HashMap::new();
        rows.with(|all| {
            for r in all.iter().flatten() {
                out.insert(r.key(), row_haystack(r));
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
    // The ones of those drawn as rows of their own (`listed_rows`): a
    // conversation without a note is left to its own line, under a note or
    // among the noteless.
    let listed = Memo::new(move |_| {
        let archived = show_archived.get();
        let searching = !words.with(Vec::is_empty);
        note_convs.with(|convs| {
            let filed: HashSet<i64> = convs.values().flatten().map(|c| c.session_id).collect();
            shown.with(|view| {
                listed_rows(view, archived, searching, &filed, |note| convs.contains_key(&note))
            })
        })
    });
    // The chosen order, applied once to the archive-filtered list so every
    // section below it follows the same order. Rules stack: each settles what
    // the one before it left tied, and the date settles the rest, so the list
    // never jumps around.
    let sorted = Memo::new(move |_| {
        let mut list = listed.get();
        let rules: Vec<(Metric, bool)> =
            rules.get().iter().map(|r| (r.key.metric(), r.asc)).collect();
        sort_rows(&mut list, &rules, &|r| parse_ms(r.age_text()).unwrap_or(0.0));
        pinned_first(&mut list);
        list
    });
    // Every word has to be in there somewhere, in any order: "tax march" finds
    // a note called "March, and the tax thing".
    let found = Memo::new(move |_| {
        let list = sorted.get();
        let words = words.get();
        if words.is_empty() {
            return list;
        }
        let hay = haystacks.get();
        find_rows(list, &hay, &words)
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
    // The conversations filed under no note, narrowed by the find box as the
    // notes are. Among the current ones only.
    let loose = Memo::new(move |_| {
        if show_archived.get() {
            return Vec::new();
        }
        let words = words.get();
        let mut view = shown.get();
        if !words.is_empty() {
            view = haystacks.with(|hay| find_rows(view, hay, &words));
        }
        doomed.with(|gone| view.retain(|r| !gone.contains(&r.key())));
        note_convs.with(|links| noteless(&view, links, &t("notes_untitled")))
    });
    // The head of that section is there whenever there is a note to move a
    // conversation out from under, or a noteless one to show: it is also where
    // one is dropped.
    let loose_head = Memo::new(move |_| {
        !show_archived.get()
            && (listed.with(|l| !l.is_empty()) || loose.with(|l| !l.is_empty()))
    });
    let lines = Memo::new(move |_| {
        let found = found.get();
        let limit = per_note.get().map_or(2, |n| n.max(0.0) as usize);
        let mut out = Vec::new();
        // The noteless conversations lead; the notes follow them.
        if loose_head.get() {
            let list = loose.get();
            let open = loose_open.get();
            let count = list.len();
            out.push(Line::Loose { count, open });
            if open {
                out.extend(list.into_iter().enumerate().map(|(i, conv)| Line::Conv {
                    conv,
                    end: i + 1 == count,
                    under: None,
                }));
            }
        }
        out.extend(note_convs.with(|convs| {
            doomed.with(|gone| {
                expanded.with(|open| lines_of(found, convs, gone, limit, open))
            })
        }));
        out
    });
    // Only which of these stands there, so that the list itself, and where it
    // is scrolled to, outlives a change to what is in it.
    let body = Memo::new(move |_| {
        if rows.try_with(Option::is_none).unwrap_or(true) {
            return Body::Loading;
        }
        let nothing = found.with(Vec::is_empty)
            && loose.with(Vec::is_empty)
            && found_talks.with(Vec::is_empty);
        if !nothing {
            Body::List
        } else if shown.with(Vec::is_empty) || words.with(Vec::is_empty) {
            Body::Empty
        } else {
            Body::NoneFound
        }
    });
    // Another view or another search starts at its top.
    Effect::new(move |_| {
        words.track();
        show_archived.track();
        if let Some(list) = scroller.get_untracked() {
            list.set_scroll_top(0);
        }
    });
    let archived_count = Memo::new(move |_| {
        rows.with(|all| all.as_ref().map_or(0, |r| r.iter().filter(|r| r.archived()).count()))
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
        let order = recent_order.get();
        found.with(|found| recent_rows(found, &order, keep, show_archived.get()))
    });
    let in_recent = Memo::new(move |_| {
        recent.with(|r| r.iter().filter_map(NoteRow::session_id).collect::<HashSet<_>>())
    });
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

    // ── what a row can do ───────────────────────────────────────────────────

    // Open a note in the editor, and tell the host so it can bring the editor
    // on screen if it is not there.
    let open_it = move |id: i64| {
        open_note.set(Some(id));
        if let Some(told) = on_open_note {
            told.run(id);
        }
    };
    // Reading a conversation whole counts as opening it: recency is not only
    // for conversations picked back up in the chat.
    let open_transcript = move |id: i64| {
        mark_read(id);
        leptos::task::spawn_local(async move {
            let _ = mark_session_opened(id).await;
        });
        open_repeat.set(false);
        open.set(Some(id));
    };
    // Set aside or put back. The note is the one that is asked; the backend
    // carries it over to the conversation behind it. A conversation with no
    // note is asked directly.
    let set_aside = move |note: Option<i64>, session: Option<i64>, archive: bool| {
        leptos::task::spawn_local(async move {
            let done = match (note, session) {
                (Some(id), _) => archive_note(id, archive).await,
                (None, Some(id)) => set_session_archived(id, archive).await,
                (None, None) => Ok(()),
            };
            match done {
                Ok(()) => {
                    // The chat lets go of a conversation put away, as it does
                    // of one deleted.
                    if let (true, Some(gone), Some(id)) = (archive, on_gone, session) {
                        gone.try_run(id);
                    }
                    refresh();
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };

    // What a row is called when it has no name of any kind.
    let untitled = move |r: &NoteRow| match r.session_id() {
        Some(id) => tv("notes_list_untitled", &[("n", &id)]),
        None => t("notes_untitled"),
    };

    // Make note: the page of a conversation, made if it has none, listed and
    // opened.
    let show_page = move |sid: i64| {
        leptos::task::spawn_local(async move {
            match show_conversation_page(sid).await {
                Ok(id) => {
                    refresh();
                    let _ = open_note.try_set(Some(id));
                    if let Some(told) = on_open_note {
                        // The host looks at what is on screen to bring the
                        // editor up: read once, here, and not followed.
                        untrack(|| told.try_run(id));
                    }
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    let pin = move |id: i64, pinned: bool| {
        leptos::task::spawn_local(async move {
            if let Err(e) = pin_note(id, pinned).await {
                let _ = error.try_set(Some(e));
            }
            refresh();
        });
    };
    let set_tag = move |id: i64, tag: String| {
        tagging.set(None);
        leptos::task::spawn_local(async move {
            if let Err(e) = tag_note(id, &tag).await {
                let _ = error.try_set(Some(e));
            }
            refresh();
        });
    };

    // A right-clicked note's actions, laid out in place of its text: one menu
    // for every row, whatever the note is made of. Rename leads; then what
    // needs the conversation behind the note, which every note shows but a
    // note with none greys out with the reason; then filing; then the delete.
    let menu_items = move |r: &NoteRow| -> Vec<MenuItem> {
        let (key, note, session, archived) = (r.key(), r.note_id(), r.session_id(), r.archived());
        let name = row_name(r, &untitled(r));
        let mut out: Vec<(usize, MenuItem)> = Vec::new();
        let mut add = |item: MenuItem| out.push((out.len(), item));

        add(MenuItem::new(
            "Rename",
            Callback::new(move |()| renaming.set(Some((key, name.clone())))),
        )
        .group("work"));
        // A listed note can be kept at the top and tagged; a conversation with
        // no note of its own can be made into one.
        if let Some(n) = r.note.as_ref().filter(|n| !n.hidden && !archived) {
            let (id, pinned) = (n.id, n.pinned);
            add(MenuItem::new(
                if pinned { t("notes_list_unpin") } else { t("notes_list_pin") },
                Callback::new(move |()| pin(id, !pinned)),
            )
            .group("work")
            .icon(|| view! { <IconPin /> }));
            add(MenuItem::new(
                t("notes_list_tag"),
                Callback::new(move |()| tagging.set(Some(id))),
            )
            .group("work")
            .icon(|| view! { <IconTag /> }));
        }
        let paged = r.note.as_ref().is_some_and(|n| !n.hidden);
        if let Some(sid) = session.filter(|_| !paged && !archived) {
            add(MenuItem::new(t("chat_make_note"), Callback::new(move |()| show_page(sid)))
                .group("work")
                .icon(|| view! { <IconBook /> }));
        }
        let mut transcript = MenuItem::new(
            "Open the transcript",
            Callback::new(move |()| {
                if let Some(id) = session {
                    open_transcript(id);
                }
            }),
        )
        .group("work")
        .icon(|| view! { <IconExpand /> });
        if session.is_none() {
            transcript = transcript.off(t("notes_list_no_chat"));
        }
        add(transcript);

        let mut aside = MenuItem::new(
            if archived { "Put back" } else { "Set aside" },
            Callback::new(move |()| set_aside(note, session, !archived)),
        )
        .group("file")
        .icon(if archived {
            ViewFn::from(|| view! { <IconReturn /> })
        } else {
            ViewFn::from(|| view! { <IconArchive /> })
        });
        // Putting something away is easily done by mistake, so it asks once —
        // but taking it back out is not. On the button it reads "Archive".
        if !archived {
            aside = aside.tip("Archive").confirm(t("notes_list_aside_ask"));
        }
        add(aside);
        let target = match (note, session) {
            (Some(id), _) => Some(MoveTarget::Note(id)),
            (None, Some(id)) => Some(MoveTarget::Session(id)),
            (None, None) => None,
        };
        if let Some(target) = target {
            add(MenuItem::new(
                "Move to folder…",
                Callback::new(move |()| moving.set(Some(target))),
            )
            .group("file"));
        }
        // The first press arms it and says what will go; the second does it,
        // and the row then waits behind a notice that restores it. A note
        // made from a conversation is deleted by deleting the conversation,
        // which takes its ideas and its note along, and the question says so.
        add(MenuItem::new(
            "Delete",
            Callback::new(move |()| delete_later(key, note, session)),
        )
        .group("danger")
        .danger()
        .confirm(if session.is_some() {
            t("notes_list_delete_chat_ask")
        } else {
            t("notes_list_delete_note_ask")
        }));
        if let Some(original) = session.and_then(|id| repeats.with_untracked(|r| r.get(&id).copied())) {
            let id = session.unwrap_or_default();
            // The menu is a row of icons; without one these draw as empty
            // boxes, since no label rule in `icon_for` matches them.
            add(MenuItem::new(
                "Compare with the original",
                Callback::new(move |()| comparing.set(Some((id, original)))),
            )
            .group("repeat")
            .icon(|| view! { <IconRepeat /> }));
            add(MenuItem::new("Not a repeat", Callback::new(move |()| dismiss_repeat(id)))
                .group("repeat")
                .icon(|| view! { <IconClose /> }));
        }
        // Last of all. The map is made from notes, so a note (and a conversation
        // is one) can be put on the list to be read from its own row. No model is
        // called here: reading starts with the Map ideas button.
        if let Some(id) = note {
            add(MenuItem::new(
                t("note_map_item"),
                Callback::new(move |()| {
                    leptos::task::spawn_local(async move {
                        match map_note(id).await {
                            Ok(0) => notify(t("note_map_done")),
                            Ok(_) => notify(t("note_map_queued")),
                            Err(e) => {
                                let _ = error.try_set(Some(e));
                            }
                        }
                    });
                }),
            )
            .group("map")
            .icon(|| view! { <IconBook /> }));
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

    // ── a conversation's own row ────────────────────────────────────────────

    // The note a conversation made, when the list holds it: a conversation
    // that became a note is named by that note, so renaming it renames the
    // note, and deleting it takes the note away from the editor.
    let note_of = move |sid: i64| -> Option<i64> {
        rows.with_untracked(|all| {
            all.as_ref()
                .and_then(|all| all.iter().find(|r| r.session_id() == Some(sid)))
                .and_then(NoteRow::note_id)
        })
    };
    let rename_conv = move |sid: i64, typed: String| {
        let note = note_of(sid);
        leptos::task::spawn_local(async move {
            let done = match note {
                Some(id) => rename_note(id, &typed).await.map(|_| ()),
                None => rename_session(sid, &typed).await,
            };
            match done {
                Ok(()) => refresh(),
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    };
    let delete_conv_later = move |sid: i64| {
        let note = note_of(sid);
        doomed_convs.update(|d| {
            d.insert(sid);
        });
        if let Some(gone) = on_gone {
            gone.run(sid);
        }
        hold(format!("c{sid}"), move || {
            leptos::task::spawn_local(async move {
                match delete_session(sid).await {
                    // As for a note: the editor is told only once it has
                    // happened, while it can still be taken back.
                    Ok(()) => {
                        if note.is_some() && open_note.try_get_untracked().flatten() == note {
                            let _ = open_note.try_set(None);
                        }
                    }
                    Err(e) => {
                        let _ = error.try_set(Some(e));
                    }
                }
                let _ = doomed_convs.try_update(|d| {
                    d.remove(&sid);
                });
                refresh();
            });
        });
    };
    let undelete_conv = move |sid: i64| {
        restore(&format!("c{sid}"));
        doomed_convs.update(|d| {
            d.remove(&sid);
        });
    };
    // Where a drag may go: anywhere but the conversation's own page.
    let takes = Callback::new(move |(sid, group): (i64, Group)| {
        group.is_none() || note_of(sid) != group
    });
    let move_conv = Callback::new(move |(sid, group): (i64, Group)| {
        // Worked out while the row is still where it was dragged from: a note
        // that would put it past "more" is opened out, or it would seem to have
        // gone nowhere.
        let behind = group.filter(|note| {
            let limit = per_note.get_untracked().map_or(2, |n| n.max(0.0) as usize);
            let (links, noteless) = (note_convs.get_untracked(), loose.get_untracked());
            let moved = links.values().flatten().chain(&noteless).find(|c| c.session_id == sid);
            let there = links.get(note).map_or(&[][..], Vec::as_slice);
            moved.is_some_and(|moved| behind_more(there, moved, limit))
        });
        leptos::task::spawn_local(async move {
            match file_conversation(sid, group).await {
                Ok(()) => {
                    if let Some(note) = behind {
                        let _ = expanded.try_update(|open| {
                            open.insert(note);
                        });
                    }
                    refresh();
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
        });
    });
    // A conversation's actions, in the same shape as a note's: make a note of
    // it where it has none listed, rename, set aside (an "Archive" on the
    // button), delete.
    let conv_menu_items = move |c: &NoteConversation| -> Vec<MenuItem> {
        let sid = c.session_id;
        let title = c.title.clone();
        let mut items = vec![
            MenuItem::new(
                "Rename",
                Callback::new(move |()| conv_renaming.set(Some((sid, title.clone())))),
            )
            .group("work"),
            MenuItem::new(
                "Set aside",
                Callback::new(move |()| set_aside(None, Some(sid), true)),
            )
            .group("file")
            .icon(|| view! { <IconArchive /> })
            .tip("Archive")
            .confirm(t("notes_list_aside_ask")),
            MenuItem::new("Delete", Callback::new(move |()| delete_conv_later(sid)))
                .group("danger")
                .danger()
                .confirm(t("notes_list_delete_conv_ask")),
        ];
        if c.page_hidden {
            let make = MenuItem::new(t("chat_make_note"), Callback::new(move |()| show_page(sid)))
                .group("work")
                .icon(|| view! { <IconBook /> });
            items.insert(0, make);
        }
        items
    };

    // ── one row ─────────────────────────────────────────────────────────────

    let row = move |r: NoteRow, last: bool, kids: bool| -> AnyView {
        let key = r.key();
        let (note_id, session_id) = (r.note_id(), r.session_id());
        let is_chat = r.is_chat();
        let name = row_name(&r, &untitled(&r));
        let preview = row_preview(&r, &name);
        if doomed.with(|d| d.contains(&key)) {
            return view! {
                <DeletedNotice
                    name=name
                    last=last
                    on_restore=Callback::new(move |()| undelete(key))
                />
            }
            .into_any();
        }

        // Everything below the first line is the conversation's: a note the
        // writer made has a date and a word count, and nothing else.
        let session = r.session.clone();
        let when = match (&session, &r.note) {
            (Some(s), _) if !s.started_at.is_empty() => long_date(&s.started_at),
            (Some(_), _) => String::new(),
            (None, Some(n)) => when_ago(&n.updated_at),
            (None, None) => String::new(),
        };
        let words_line = match r.note.as_ref().map_or(0, |n| n.words) {
            0 => String::new(),
            1 => t("notes_word"),
            n => tv("notes_words", &[("n", &n)]),
        };
        let idea_count = session.as_ref().map_or(0, |s| s.idea_count);
        let reread = session.as_ref().is_some_and(|s| s.reread_queued);
        let repeat = session_id.and_then(|id| repeats.with(|r| r.get(&id).copied()));
        // What a conversation found is said only when it found something: "0
        // ideas" on one nobody has read yet reads as a verdict that nothing
        // was in it.
        let detail = match (is_chat, idea_count) {
            (true, 0) => String::new(),
            (true, n) => ideas_line(n),
            (false, _) => words_line,
        };
        let sub = row_subtext_parts(&when, &detail).join(" · ");
        let map_say = row_map_part(&r);
        let paged = r.note.as_ref().is_some_and(|n| !n.hidden);
        let pinned = r.note.as_ref().is_some_and(|n| n.pinned && !n.hidden);
        let tag = r.note.as_ref().map(|n| n.tag.clone()).unwrap_or_default();
        // The whole row, kept for the two callbacks that need one — the
        // actions and the menu they come from.
        let this = StoredValue::new(r);
        // A conversation can be dropped on a row that is a note.
        let over = lit(drag, note_id.map(Some));

        let rename_box = NodeRef::<html::Input>::new();
        // The open note leads, but only where the list opens notes: in the
        // Chat tab the editor is not on screen, and a row lit for it would
        // read as the conversation being had.
        let is_open = Signal::derive(move || {
            (primary == ListPrimary::OpenNote
                && note_id.is_some_and(|id| open_note.get() == Some(id)))
                || session_id.is_some_and(|id| open_id.get() == Some(id))
        });
        // Opening the rename box re-renders the row, but typing in it must not:
        // this only moves when a different row starts being renamed.
        let renaming_here =
            Memo::new(move |_| renaming.with(|r| r.as_ref().map(|(rid, _)| *rid) == Some(key)));
        let rename_value =
            move || renaming.with(|r| r.as_ref().map(|(_, v)| v.clone()).unwrap_or_default());

        // Whether a click picks a conversation back up: always for a chat row in
        // the Chat tab (see `ListPrimary`), and anywhere for a conversation with
        // no note of its own, which leaves the page on screen as it is.
        let resumes = is_chat && (primary == ListPrimary::ContinueChat || !paged);
        let click = move |_| match (session_id, note_id) {
            (Some(id), _) if resumes => on_continue.run(id),
            (_, Some(id)) => open_it(id),
            _ => menu.set(Some(this.get_value())),
        };
        // In the Chat tab a click continues the conversation, so the note it
        // made is reached by the row's second button.
        let second_note = match (primary, session_id, note_id) {
            (ListPrimary::ContinueChat, Some(_), Some(id)) => Some(id),
            _ => None,
        };
        let row_tip = resumes.then(|| t("rail_continue_tip"));

        view! {
            <li
                class=move || {
                    let mut c = String::from("rail-item");
                    if arrived.with(|a| a.contains(&key)) {
                        c.push_str(" arrived");
                    }
                    if last {
                        c.push_str(" last");
                    }
                    if kids {
                        c.push_str(" has-kids");
                    }
                    if over.get() {
                        c.push_str(" rail-drop");
                    }
                    c
                }
                data-drop=note_id.map(|id| drop_key(Some(id)))
                on:mouseenter=move |_| hover.set(Some(key))
                on:mouseleave=move |_| hover.update(|h| {
                    if *h == Some(key) {
                        *h = None;
                    }
                })
                on:focus=move |_| hover.set(Some(key))
                on:focusout=move |_| hover.update(|h| {
                    if *h == Some(key) {
                        *h = None;
                    }
                })
                on:animationend=move |e: ev::AnimationEvent| {
                    // Only the row's own arrival animation counts. The unfolding
                    // actions animate too, and that `animationend` bubbles up
                    // here: writing `arrived` then rebuilds the whole rail (the
                    // sections read it), which remounts the menu, which animates
                    // again — a menu that flickers open forever.
                    if e.target() != e.current_target() {
                        return;
                    }
                    if arrived.with_untracked(|a| a.contains(&key)) {
                        arrived.update(|a| {
                            a.remove(&key);
                        });
                    }
                }
                on:contextmenu=move |e: ev::MouseEvent| {
                    e.prevent_default();
                    // The row's text is swapped for its actions, in place. A
                    // second right-click on the same row puts the words back.
                    let same = menu.get_untracked().as_ref().map(NoteRow::key) == Some(key);
                    menu.set(if same { None } else { Some(this.get_value()) });
                    conv_menu.set(None);
                    tagging.set(None);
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
                                on:input=move |e| renaming.set(Some((key, event_target_value(&e))))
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
                                        // Whatever the row is, the name is the
                                        // note's; only a conversation with no
                                        // note is renamed as a conversation.
                                        leptos::task::spawn_local(async move {
                                            let done = match (note_id, session_id) {
                                                (Some(id), _) => {
                                                    rename_note(id, &typed).await.map(|_| ())
                                                }
                                                (None, Some(id)) => rename_session(id, &typed).await,
                                                (None, None) => Ok(()),
                                            };
                                            match done {
                                                Ok(()) => refresh(),
                                                Err(e) => {
                                                    let _ = error.try_set(Some(e));
                                                }
                                            }
                                        });
                                    }
                                }
                            />
                        }
                            .into_any()
                    } else {
                        let recent_note = session_id
                            .and_then(|id| opened_at.with(|m| m.get(&id).cloned()))
                            .filter(|_| session_id.is_some_and(|id| in_recent.with(|r| r.contains(&id))))
                            .map(|at| {
                                let ago = when_ago(&at);
                                let tip = tv("rail_recent_tip", &[("when", &at)]);
                                view! {
                                    <span class="recent-note" data-tip=tip>{ago}</span>
                                }
                                .into_any()
                            });
                        view! {
                            <button
                                class=move || {
                                    let mut c = String::from("rail-row");
                                    if is_open.get() {
                                        c.push_str(" open");
                                    }
                                    c
                                }
                                aria-current=move || is_open.get().then_some("true")
                                // Picking a chat back up has to wait for one that
                                // is still loading; opening a note does not.
                                disabled=move || busy.get() && resumes
                                aria-busy=move || {
                                    (busy.get() && is_open.get()).then_some("true")
                                }
                                data-tip=row_tip.clone()
                                on:click=click
                            >
                                <span class="rail-name">
                                    {pinned.then(|| view! {
                                        <span class="nt-row-pin" data-tip=t("notes_list_pinned")>
                                            <IconPin />
                                        </span>
                                    })}
                                    {is_chat.then(|| view! {
                                        <span class="nt-row-chat" data-tip=t("notes_from_chat")>
                                            <IconChats />
                                        </span>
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
                                // Always drawn, even empty: the windowed list
                                // counts on every row being the same height.
                                <span class="rail-preview">{preview.clone()}</span>
                                <span class="rail-sub">
                                    {sub.clone()}
                                    {map_say
                                        .clone()
                                        .map(|(key, state)| {
                                            let text = t(key);
                                            let text = if sub.is_empty() {
                                                text
                                            } else {
                                                format!(" · {text}")
                                            };
                                            view! { <span class=format!("rail-map {state}")>{text}</span> }
                                        })}
                                    {(!tag.is_empty())
                                        .then(|| {
                                            // The dot is the colour the map paints this
                                            // tag, so a tag reads the same on the row,
                                            // in its picker and on the map.
                                            let dot = format!("background: {}", label_color(&tag));
                                            view! {
                                                <span class="nt-tag">
                                                    <i class="tag-dot" style=dot aria-hidden="true"></i>
                                                    {tag.clone()}
                                                </span>
                                            }
                                        })}
                                </span>
                            </button>
                        }
                            .into_any()
                    }
                }}
                {move || {
                    if menu.with(|m| m.as_ref().map(NoteRow::key) == Some(key)) {
                        let items = menu_items(&this.get_value());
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
                {move || {
                    note_id
                        .filter(|id| tagging.get() == Some(*id))
                        .map(|id| {
                            let current = this
                                .with_value(|r| r.note.as_ref().map(|n| n.tag.clone()))
                                .unwrap_or_default();
                            view! {
                                <TagPicker
                                    current=current
                                    on_pick=Callback::new(move |tag| set_tag(id, tag))
                                    on_close=Callback::new(move |()| tagging.set(None))
                                />
                            }
                        })
                }}
                {repeat.map(|original| {
                    let id = session_id.unwrap_or_default();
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
                {second_note.map(|id| {
                    let tip = t("notes_list_note_tip");
                    view! {
                        <button
                            class="icon-btn rail-continue nt-row-btn"
                            data-tip=tip.clone()
                            aria-label=tip
                            on:click=move |_| open_it(id)
                        >
                            // Drawn only for the row being pointed at. A rail of
                            // thousands paid for every one of them on every
                            // restyle. The button keeps its size either way, so
                            // nothing moves when it appears.
                            {move || (hover.get() == Some(key)).then(|| view! { <IconPencil /> })}
                        </button>
                    }
                })}
            </li>
        }
        .into_any()
    };

    // A conversation, as a row under its note or among the noteless: a chat
    // mark and its title. A click picks it back up in the chat; a drag moves it.
    let conv_row = move |c: NoteConversation, end: bool, last: bool, under: Group| -> AnyView {
        let sid = c.session_id;
        let title = c.title.clone();
        if doomed_convs.with(|d| d.contains(&sid)) {
            return view! {
                <DeletedNotice
                    name=title
                    last=last
                    child=true
                    on_restore=Callback::new(move |()| undelete_conv(sid))
                />
            }
            .into_any();
        }
        let this = StoredValue::new(c);
        let is_open = Signal::derive(move || open_id.get() == Some(sid));
        let renaming_here =
            Memo::new(move |_| conv_renaming.with(|r| r.as_ref().map(|(rid, _)| *rid) == Some(sid)));
        let rename_box = NodeRef::<html::Input>::new();
        let tip = format!("{title} — {}", t("rail_continue_tip"));
        let over = lit(drag, Some(under));

        view! {
            <li
                class=if last {
                    "rail-item rail-child last"
                } else if end {
                    "rail-item rail-child end"
                } else {
                    "rail-item rail-child"
                }
                class:rail-drop=move || over.get()
                data-drop=drop_key(under)
                on:contextmenu=move |e: ev::MouseEvent| {
                    e.prevent_default();
                    // As on a note's row: a second right-click puts the words back.
                    let same = conv_menu.get_untracked() == Some(sid);
                    conv_menu.set(if same { None } else { Some(sid) });
                    menu.set(None);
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
                                prop:value=move || {
                                    conv_renaming
                                        .with(|r| r.as_ref().map(|(_, v)| v.clone()).unwrap_or_default())
                                }
                                on:input=move |e| conv_renaming.set(Some((sid, event_target_value(&e))))
                                on:blur=move |_| conv_renaming.set(None)
                                on:keydown=move |e: ev::KeyboardEvent| {
                                    if e.key() == "Escape" {
                                        conv_renaming.set(None);
                                    }
                                    if e.key() != "Enter" {
                                        return;
                                    }
                                    let typed = conv_renaming
                                        .with(|r| r.as_ref().map(|(_, v)| v.trim().to_string()));
                                    conv_renaming.set(None);
                                    if let Some(typed) = typed.filter(|n| !n.is_empty()) {
                                        rename_conv(sid, typed);
                                    }
                                }
                            />
                        }
                            .into_any()
                    } else {
                        let title = title.clone();
                        let dragged = title.clone();
                        view! {
                            <button
                                type="button"
                                class=move || if is_open.get() { "rail-row rail-conv-row open" } else { "rail-row rail-conv-row" }
                                aria-current=move || is_open.get().then_some("true")
                                disabled=move || busy.get()
                                data-tip=tip.clone()
                                on:pointerdown=move |e: ev::PointerEvent| {
                                    swallow.set_value(false);
                                    if e.button() == 0 {
                                        drag.set(Some(Drag::new(sid, dragged.clone(), under, &e)));
                                    }
                                }
                                on:click=move |e: ev::MouseEvent| {
                                    // The click that ends a drag is not one on
                                    // the conversation. A click from the
                                    // keyboard (no count) never ended a drag.
                                    if swallow.get_value() && e.detail() != 0 {
                                        swallow.set_value(false);
                                        return;
                                    }
                                    on_continue.run(sid)
                                }
                            >
                                <span class="rail-name">
                                    <span class="nt-row-chat" aria-hidden="true">
                                        <IconChats />
                                    </span>
                                    <span class="rail-title-text">{title}</span>
                                </span>
                            </button>
                        }
                            .into_any()
                    }
                }}
                {move || {
                    (conv_menu.get() == Some(sid))
                        .then(|| {
                            let items = conv_menu_items(&this.get_value());
                            view! {
                                <div class="rail-menu-drop">
                                    <RailMenu
                                        items=items
                                        on_close=Callback::new(move |()| conv_menu.set(None))
                                    />
                                </div>
                            }
                        })
                }}
            </li>
        }
        .into_any()
    };

    // ── the other lines ─────────────────────────────────────────────────────

    // Under a note's first conversations: shows the rest, or puts them away.
    let more_row = move |note: i64, open: bool, last: bool| -> AnyView {
        let over = lit(drag, Some(Some(note)));
        view! {
            <li
                class=if last {
                    "rail-item rail-child rail-more last"
                } else {
                    "rail-item rail-child rail-more end"
                }
                class:rail-drop=move || over.get()
                data-drop=drop_key(Some(note))
            >
                <button
                    type="button"
                    class="rail-more-btn"
                    aria-expanded=open.to_string()
                    on:click=move |_| {
                        expanded.update(|e| {
                            if !e.remove(&note) {
                                e.insert(note);
                            }
                        })
                    }
                >
                    {if open { t("rail_less") } else { t("rail_more") }}
                </button>
            </li>
        }
        .into_any()
    };

    // The folding head of the conversations filed under no note. A line of the
    // list like the rest, so that one can be dropped on it while it is shut.
    let loose_row = move |count: usize, open: bool, last: bool| -> AnyView {
        let over = lit(drag, Some(None));
        view! {
            <li
                class=if last { "rail-item rail-loose last" } else { "rail-item rail-loose" }
                class:shut=!open
                class:rail-drop=move || over.get()
                data-drop=drop_key(None)
            >
                <button
                    type="button"
                    class="rail-section-head"
                    aria-expanded=open.to_string()
                    on:click=move |_| toggle_loose.run(())
                >
                    <IconChevron attr:class=if open { "flip" } else { "" } />
                    {tv("rail_loose", &[("n", &count)])}
                </button>
            </li>
        }
        .into_any()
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

    // A new, empty note, opened in the editor with its title ready to type in.
    let create = move |_| {
        if creating.get_untracked() {
            return;
        }
        creating.set(true);
        let into = folder.get_untracked();
        leptos::task::spawn_local(async move {
            match create_note(into).await {
                Ok(note) => {
                    // A new note would be hidden by a search or the archived view.
                    let _ = query.try_set(String::new());
                    let _ = show_archived.try_set(false);
                    mark_fresh(note.id);
                    let _ = open_note.try_set(Some(note.id));
                    if let Some(told) = on_open_note {
                        told.try_run(note.id);
                    }
                    refresh();
                }
                Err(e) => warn(e),
            }
            let _ = creating.try_set(false);
        });
    };

    // ── the list ────────────────────────────────────────────────────────────

    // Draws one line of the list.
    let line_row = move |line: Line, last: bool| -> AnyView {
        match line {
            Line::Note { row: r, kids } => row(r, last, kids),
            Line::Conv { conv, end, under } => conv_row(conv, end, last, under),
            Line::More { note, expanded } => more_row(note, expanded, last),
            Line::Loose { count, open } => loose_row(count, open, last),
        }
    };
    // Whether a row is pressed or being dragged; only then is the drag followed.
    let dragging = Memo::new(move |_| drag.with(Option::is_some));

    view! {
        <aside class="rail">
            <div class="rail-head">
                <button
                    class="icon-btn rail-new"
                    data-tip=move || t("notes_new")
                    aria-label=move || t("notes_new")
                    disabled=move || creating.get()
                    on:click=create
                >
                    <IconPlus />
                </button>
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
                <FilterBubble rules=rules />
                <button
                    class=move || {
                        if finding.get() {
                            "icon-btn rail-find-btn on"
                        } else {
                            "icon-btn rail-find-btn"
                        }
                    }
                    data-tip=t("notes_list_find_tip")
                    aria-label=t("rail_find")
                    aria-expanded=move || finding.get().to_string()
                    on:click=move |_| {
                        let was = finding.get_untracked();
                        finding.set(!was);
                        if was {
                            query.set(String::new());
                        }
                    }
                >
                    <IconSearch />
                </button>
            </div>

            {move || {
                finding.get().then(|| {
                    let count = found.with(Vec::len);
                    let all = listed.with(Vec::len);
                    view! {
                        <div class="rail-find">
                            <input
                                class="field rail-find-box"
                                node_ref=find_box
                                prop:value=move || query.get()
                                placeholder=move || t("notes_list_find_placeholder")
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
                        </div>
                    }
                })
            }}

            // `try_` here and below: these closures can be run once more while
            // the list is being taken down (a layout switch, which can follow
            // hard on the first read), after its signals are disposed.
            {move || error.try_get().flatten().map(|e| view! { <p class="error">{e}</p> })}

            {move || {
                // Reading a disposed signal panics; saying "loading" does not.
                match body.try_get().unwrap_or(Body::Loading) {
                    Body::Loading => {
                        view! { <p class="muted rail-empty">{t("notes_list_loading")}</p> }
                            .into_any()
                    }
                    Body::Empty => {
                        view! { <p class="muted rail-empty">{t("notes_list_empty")}</p> }
                            .into_any()
                    }
                    Body::NoneFound => {
                        view! { <p class="muted rail-empty">{t("notes_list_find_none")}</p> }
                            .into_any()
                    }
                    Body::List => {
                        view! {
                            <div class="rail-scroll" node_ref=scroller>
                                <div class="rail-section">
                                    <WindowedList
                                        scroller=scroller
                                        class="rail-list"
                                        list=lines
                                        kind=line_kind
                                        row=line_row
                                    />
                                </div>
                                {move || {
                                    let talk_rows = talk_rows();
                                    (!talk_rows.is_empty())
                                        .then(|| {
                                            view! {
                                                <div class="rail-section rail-bubik">{talk_rows}</div>
                                            }
                                        })
                                }}
                            </div>
                        }
                            .into_any()
                    }
                }
            }}
            {move || {
                dragging
                    .try_get()
                    .unwrap_or(false)
                    .then(|| {
                        view! {
                            <DragLayer
                                drag=drag
                                swallow=swallow
                                scroller=scroller
                                takes=takes
                                on_drop=move_conv
                            />
                        }
                    })
            }}
            {footer.map(|f| view! { <div class="rail-foot">{f.run(())}</div> })}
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
            moving.get().map(|target| {
                // A note moves with its conversation, so a chat row is moved
                // by its note; a conversation with no note is moved as one.
                let (id, notes) = match target {
                    MoveTarget::Note(id) => (id, true),
                    MoveTarget::Session(id) => (id, false),
                };
                view! {
                    <MoveTo
                        session_ids=vec![id]
                        notes=notes
                        title="Move this note to".to_string()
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
                        // No "Read for ideas" cover: a conversation is not read on
                        // its own, the note it became is mapped.
                        <ConversationFile
                            session_id=id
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

/// The list's one ordering control: a button in the head that opens a speech
/// bubble under it, one group of choices per rule (age, ideas). The bubble
/// stays open while choices are made and closes on a click outside it or on
/// Escape. A dot on the button says a rule is in force.
#[component]
fn FilterBubble(rules: RwSignal<Vec<SortRule>>) -> impl IntoView {
    let open = RwSignal::new(false);
    // The trigger and the bubble together: a click inside either is not "outside".
    let wrap = NodeRef::<html::Span>::new();
    let on = Memo::new(move |_| rules.with(|r| !r.is_empty()));
    let tip = move || {
        let named = rules.with(|rs| {
            rs.iter().map(|r| rule_text(r.key, r.asc)).collect::<Vec<_>>().join(", ")
        });
        if named.is_empty() {
            t("notes_list_sorts")
        } else {
            format!("{} — {named}", t("notes_list_sorts"))
        }
    };
    view! {
        <span class="rail-filter" node_ref=wrap>
            <button
                type="button"
                class=move || {
                    if open.get() || on.get() {
                        "icon-btn rail-filter-btn on"
                    } else {
                        "icon-btn rail-filter-btn"
                    }
                }
                // The hint would sit over the bubble it points at.
                data-tip=move || (!open.get()).then(tip)
                aria-label=move || t("notes_list_sorts")
                aria-haspopup="true"
                aria-expanded=move || open.get().to_string()
                on:click=move |_| open.update(|o| *o = !*o)
            >
                <IconSliders />
                {move || {
                    on.get().then(|| view! { <span class="rail-filter-dot" aria-hidden="true"></span> })
                }}
            </button>
            {move || open.get().then(|| view! { <FilterPanel rules=rules open=open wrap=wrap /> })}
        </span>
    }
}

/// The bubble itself. Mounted only while it is open, so its Escape layer and
/// its outside-click listener exist only then and go with it.
#[component]
fn FilterPanel(
    rules: RwSignal<Vec<SortRule>>,
    open: RwSignal<bool>,
    wrap: NodeRef<html::Span>,
) -> impl IntoView {
    use_escape_layer(move || open.set(false));
    let doc: web_sys::EventTarget = document().into();
    listen_dom(&doc, "mousedown", None, move |e| {
        let target = e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
        let outside = wrap
            .try_get_untracked()
            .flatten()
            .is_some_and(|w| !w.contains(target.as_ref()));
        if outside {
            let _ = open.try_set(false);
        }
    });
    view! {
        <div class="rail-bubble" role="group" aria-label=move || t("notes_list_sorts")>
            {[SortKey::Age, SortKey::Ideas]
                .into_iter()
                .map(|key| {
                    let choices = sort_options(key)
                        .iter()
                        .map(|&(label, dir)| {
                            let active = move || {
                                is_active(
                                    rules.with(|rs| rs.iter().copied().find(|r| r.key == key)),
                                    dir,
                                )
                            };
                            view! {
                                <button
                                    type="button"
                                    class=move || {
                                        if active() { "rail-sort-opt on" } else { "rail-sort-opt" }
                                    }
                                    aria-pressed=move || active().to_string()
                                    on:click=move |_| rules.update(|rs| apply_rule(rs, key, dir))
                                >
                                    {label}
                                </button>
                            }
                        })
                        .collect_view();
                    view! {
                        <div class="rail-bubble-group" role="group" aria-label=key.label()>
                            <span class="rail-bubble-name">{key.label()}</span>
                            <span class="rail-bubble-opts">{choices}</span>
                        </div>
                    }
                })
                .collect_view()}
        </div>
    }
}

/// The preset tags, laid out under a row. The one the note wears is lit, and
/// pressing it again takes it off. Escape or a press elsewhere puts them away.
#[component]
fn TagPicker(current: String, on_pick: Callback<String>, on_close: Callback<()>) -> impl IntoView {
    use_escape_layer(move || on_close.run(()));
    let node = NodeRef::<html::Div>::new();
    let doc: web_sys::EventTarget = document().into();
    listen_dom(&doc, "mousedown", None, move |e| {
        let target = e.target().and_then(|t| t.dyn_into::<web_sys::Node>().ok());
        if node.try_get_untracked().flatten().is_some_and(|n| !n.contains(target.as_ref())) {
            on_close.run(());
        }
    });
    view! {
        <div class="rail-tags" node_ref=node>
            {DEFAULT_CATEGORIES
                .iter()
                .map(|&tag| {
                    let on = current == tag;
                    view! {
                        <button
                            type="button"
                            class=if on { "nt-tag on" } else { "nt-tag" }
                            aria-pressed=on.to_string()
                            on:click=move |_| {
                                on_pick.run(if on { String::new() } else { tag.to_string() })
                            }
                        >
                            <i
                                class="tag-dot"
                                style=format!("background: {}", label_color(tag))
                                aria-hidden="true"
                            ></i>
                            {tag}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

/// A right-clicked row's actions, swapped into the row in place of its words:
/// one small icon button per action, the kinds spaced apart. Right-clicked
/// again on the row, pressing anywhere else, or Escape, puts the words back.
///
/// An item that is `off` is greyed out and says why on hover; it does nothing.
/// The buttons are not `disabled`, because a disabled button swallows the
/// mouse events the hover hint is built on.
#[component]
fn RailMenu(items: Vec<MenuItem>, on_close: Callback<()>) -> impl IntoView {
    use_escape_layer(move || on_close.run(()));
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
                    let off = item.off.is_some();
                    let primary = i == 0 && !item.danger && item.confirm.is_none() && !off;
                    let danger = item.danger;
                    let label = item.label.clone();
                    let confirm = item.confirm.clone();
                    let asked = confirm.clone();
                    let on_select = item.on_select;
                    let icon = icon_for(item);
                    let first = StoredValue::new(label.clone());
                    let tip = if is_armed {
                        confirm.clone().unwrap_or_else(|| label.clone())
                    } else {
                        item.hint()
                    };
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
                                    if off {
                                        c.push_str(" off");
                                    }
                                    c
                                }
                                aria-disabled=off.then_some("true")
                                on:mousedown=move |e: ev::MouseEvent| e.stop_propagation()
                                on:click=move |e: ev::MouseEvent| {
                                    e.stop_propagation();
                                    if off {
                                        return;
                                    }
                                    if asked.is_some() && !is_armed {
                                        armed.set(Some(first.get_value()));
                                        return;
                                    }
                                    on_select.run(());
                                    on_close.run(());
                                }
                                // No disarming when the pointer leaves: the first
                                // press stays asked until the second, or until
                                // the menu closes. Moving off by a hair used to
                                // take the question back.
                                data-tip=tip.clone()
                                aria-label=tip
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
                out
            }}
        </span>
    }
}

/// Where a deleted row was, for a few seconds: it reads like the row, and asks
/// to be restored. A conversation's row (`child`) is indented as it was.
#[component]
fn DeletedNotice(
    name: String,
    #[prop(optional)] last: bool,
    #[prop(optional)] child: bool,
    on_restore: Callback<()>,
) -> impl IntoView {
    view! {
        <li class=match (child, last) {
            (false, false) => "rail-item rail-deleted",
            (false, true) => "rail-item rail-deleted last",
            (true, false) => "rail-item rail-deleted rail-child",
            (true, true) => "rail-item rail-deleted rail-child last",
        }>
            // Drains over the hold, so the row says how long is left to take it back.
            <span class="rail-deleted-bar" style=format!("animation-duration: {HOLD_MS}ms") />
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

    #[test]
    fn a_kept_talk_comes_back_apart() {
        let turns = talk_turns("You: one\n\nBubik: two\n\nstill two\n\nYou: three");
        assert_eq!(turns.len(), 3);
        assert_eq!(turns[0].role, "user");
        assert_eq!(turns[1].text, "two\n\nstill two");
        assert_eq!(turns[2].text, "three");
    }

    fn rule(key: SortKey, asc: bool) -> SortRule {
        SortRule { key, asc }
    }

    #[test]
    fn saved_rules_come_back_and_a_removed_one_costs_only_itself() {
        let rules = vec![rule(SortKey::Ideas, false), rule(SortKey::Age, true)];
        assert_eq!(rules_from_text(&rules_to_text(&rules)), rules, "saved and read back, in order");
        // Quality and Category were rules once; unknown, half-written or repeated
        // parts go quietly and the known ones stay.
        assert_eq!(
            rules_from_text("Quality:asc,Age:desc,Category:asc,garbage,,Ideas:asc,Age:asc,Ideas"),
            vec![rule(SortKey::Age, false), rule(SortKey::Ideas, true)]
        );
        assert_eq!(rules_from_text("Age:sideways,Ideas:desc"), vec![rule(SortKey::Ideas, false)]);
        assert!(rules_from_text("").is_empty());
        assert!(rules_from_text("Quality:desc").is_empty(), "only a removed rule: nothing, no crash");
        assert!(rules_from_text(r#"[{"key":"Quality","asc":true}]"#).is_empty(), "another shape is just noise");
    }

    #[test]
    fn a_rule_is_added_changed_in_place_or_dropped() {
        let mut rules = Vec::new();
        apply_rule(&mut rules, SortKey::Age, Some(false));
        apply_rule(&mut rules, SortKey::Ideas, Some(true));
        assert_eq!(rules, vec![rule(SortKey::Age, false), rule(SortKey::Ideas, true)]);
        // Changing the first keeps it first: the stack's order is the order they were added.
        apply_rule(&mut rules, SortKey::Age, Some(true));
        assert_eq!(rules, vec![rule(SortKey::Age, true), rule(SortKey::Ideas, true)]);
        apply_rule(&mut rules, SortKey::Age, None);
        assert_eq!(rules, vec![rule(SortKey::Ideas, true)]);
        apply_rule(&mut rules, SortKey::Age, None);
        assert_eq!(rules.len(), 1, "dropping what is not there changes nothing");
    }

    #[test]
    fn a_choice_is_lit_when_it_is_the_rule_in_force_or_off_with_no_rule() {
        let newest = Some(rule(SortKey::Age, false));
        assert!(is_active(newest, Some(false)));
        assert!(!is_active(newest, Some(true)));
        assert!(!is_active(newest, None), "off is not lit while a rule is on");
        assert!(is_active(None, None), "off is lit when there is no rule");
        assert!(!is_active(None, Some(true)));
        // The bubble offers newest, oldest, off — and most, fewest, off.
        let labels = |k| sort_options(k).iter().map(|o| o.0).collect::<Vec<_>>();
        assert_eq!(labels(SortKey::Age), vec!["Newest", "Oldest", "Off"]);
        assert_eq!(labels(SortKey::Ideas), vec!["Most", "Fewest", "Off"]);
    }

    #[test]
    fn the_subtext_keeps_what_there_is_in_order() {
        assert_eq!(row_subtext_parts("2 days ago", "40 words"), vec!["2 days ago", "40 words"]);
        assert_eq!(row_subtext_parts("2 days ago", ""), vec!["2 days ago"]);
        assert_eq!(row_subtext_parts("", "3 ideas"), vec!["3 ideas"]);
        assert!(row_subtext_parts("", "").is_empty());
    }

    fn note_row(id: i64) -> NoteRow {
        let note = serde_json::from_value(serde_json::json!({
            "id": id, "folder_id": 1, "title": "t", "preview": "", "source_session_id": null,
            "quality": null, "words": 0, "archived": false, "updated_at": ""
        }))
        .unwrap();
        NoteRow { note: Some(note), session: None }
    }

    #[test]
    fn the_map_part_of_a_row_is_the_notes_state_or_nothing() {
        let mut row = note_row(1);
        assert_eq!(row_map_part(&row), None, "a backend that does not say has nothing to say");
        for (state, key) in [
            ("none", "note_map_none"),
            ("slightly", "note_map_slightly"),
            ("partly", "note_map_partly"),
            ("mostly", "note_map_mostly"),
            ("mapped", "note_map_mapped"),
        ] {
            row.note.as_mut().unwrap().map_state = state.to_string();
            assert_eq!(row_map_part(&row), Some((key, state.to_string())));
        }
        row.note.as_mut().unwrap().map_state = "empty".to_string();
        assert_eq!(row_map_part(&row), None, "an empty note shows no label");
        assert_eq!(row_map_part(&NoteRow { note: None, session: None }), None);
    }

    fn conv(note: i64, session: i64) -> NoteConversation {
        NoteConversation {
            note_id: note,
            session_id: session,
            title: format!("talk {session}"),
            turns: 2,
            started_at: String::new(),
            modes: Vec::new(),
            page_hidden: false,
        }
    }

    fn drawn(
        convs: &HashMap<i64, Vec<NoteConversation>>,
        gone: &HashSet<i64>,
        limit: usize,
        expanded: &HashSet<i64>,
    ) -> Vec<Line> {
        lines_of(vec![note_row(1), note_row(2)], convs, gone, limit, expanded)
    }

    #[test]
    fn conversations_are_drawn_under_their_note_and_the_last_one_ends_the_group() {
        let convs = HashMap::from([(1, vec![conv(1, 20), conv(1, 21)])]);
        let lines = drawn(&convs, &HashSet::new(), 2, &HashSet::new());
        let kinds: Vec<usize> = lines.iter().map(line_kind).collect();
        assert_eq!(kinds, vec![0, 1, 1, 0], "note, its two conversations, then the next note");
        assert!(matches!(&lines[0], Line::Note { kids: true, .. }));
        assert!(matches!(&lines[1], Line::Conv { end: false, under: Some(1), .. }));
        assert!(matches!(&lines[2], Line::Conv { end: true, .. }));
        assert!(matches!(&lines[3], Line::Note { kids: false, .. }));
    }

    #[test]
    fn past_the_limit_a_more_line_shows_the_rest_and_nought_shows_none() {
        let convs = HashMap::from([(1, vec![conv(1, 20), conv(1, 21), conv(1, 22)])]);
        let none = HashSet::new();
        let shut = drawn(&convs, &none, 2, &none);
        assert_eq!(shut.iter().map(line_kind).collect::<Vec<_>>(), vec![0, 1, 1, 2, 0]);
        assert!(matches!(&shut[2], Line::Conv { end: false, .. }), "the rule is under \"more\"");
        assert_eq!(shut[3], Line::More { note: 1, expanded: false });

        let open = drawn(&convs, &none, 2, &HashSet::from([1]));
        assert_eq!(open.iter().map(line_kind).collect::<Vec<_>>(), vec![0, 1, 1, 1, 2, 0]);
        assert_eq!(open[4], Line::More { note: 1, expanded: true });

        let off = drawn(&convs, &none, 0, &HashSet::from([1]));
        assert_eq!(off.iter().map(line_kind).collect::<Vec<_>>(), vec![0, 0]);
    }

    #[test]
    fn a_note_being_deleted_draws_no_conversations() {
        let convs = HashMap::from([(1, vec![conv(1, 20)])]);
        // A note waiting behind its restore notice takes them out of sight.
        let held = drawn(&convs, &HashSet::from([1]), 2, &HashSet::new());
        assert_eq!(held.len(), 2);
        assert!(matches!(&held[0], Line::Note { kids: false, .. }));
    }
}
