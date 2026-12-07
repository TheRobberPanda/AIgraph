//! The Editor menu: one button on the toolbar, filled with the accent colour, and
//! the panel it opens. Tick what the editor should do (punctuation, simpler
//! wording, repetition, splitting, a reasoning order, comments instead of
//! changes), press Rewrite, and it goes through the page in waves, one for each
//! thing ticked, from punctuation to the notes (`shared::polish::wave_order`),
//! and through each wave a paragraph at a time. Each paragraph and task is its
//! own request to the model (`note_polish`): one at a time, the next sent only
//! when the last one's reply is in the page, so the model reads one paragraph
//! and does one thing, and the writer watches the text turn yellow, a paragraph
//! after another.
//!
//! What a run takes (`shared::polish::plan`): paragraphs of three words or more,
//! inside the selection when there is one, that are not yellow or part of a
//! pending split before the run, so that changes do not stack. A paragraph the
//! run itself changed is taken again by the waves after, which work on from what
//! it says then. A failure ends one paragraph's request and nothing else, and
//! Stop ends the asking while what is already in the page stays. Closing the
//! note ends the run, since its state lives in the note's editor and goes with
//! it.
//!
//! Putting a reply in is the one place the model writes over the writer's words,
//! so it is done in a fixed order (invariant 11 in the vault): find the paragraph by its
//! id and check it still says what the model was shown; keep its words as an
//! `original` version (once in a run: the first wave to change a paragraph keeps
//! it, the later ones work on from it), and stop there if that fails; then replace
//! its content with the reply, in which only the words that are new against the
//! writer's own paragraph are `<span class="ai">` (the ones the writer had stay
//! plain, however much of the paragraph the reply says again), which is then kept
//! in turn as an `ai` version, one for each wave that changes it (History shows
//! every stage of a paragraph). The words that went are marked in the page, not
//! stored (`changes::decorate`). A note, if there is one, is added beside it.
//! A reply of several lines is a split: the paragraph is rewritten as one in the
//! same way (left as it is, formatting and all, when only the breaks are new),
//! then cut into blocks (`changes::split_block`) that are settled together, with
//! no struck-through words.
//! Ctrl+Z takes a whole run back in one press (`decisions`: the page as the run
//! found it is kept, and put back), and Ctrl+Y makes it again. The kept
//! original is what brings one paragraph back (the cross beside the paragraph,
//! or on a change in the right-click menu; History holds every stage).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Element, Node};

use super::{changes, comments, decisions};
use super::{
    block_at, block_by_pid, blocks, holds, keep_selection, partial, pid_of, read_infos, selection,
    split_marks, Ed, WaveMark,
};
use crate::icons::{IconChevron, IconSliders};
use crate::local::{listen_dom, store, stored};
use crate::shared::escape::use_escape_layer;
use crate::shared::i18n::{t, tv};
use crate::shared::notes::{add_note_comment, add_note_version, canonical_html, note_polish, Polished};
use crate::shared::notice::{notify, warn};
use crate::shared::word_diff::word_diff;
use crate::shared::polish::{
    in_split, neighbours, plan, reply_parts, same_words, scope_len, selection_scope, set_task,
    tasks_from_stored, tasks_to_stored, wave_order, Outcome, Tally, Task, SPLIT_ATTR,
};

/// Where the ticks are remembered.
const TASKS_KEY: &str = "editor-tasks";

/// Where it is remembered whether the reasoning orders are shown.
const ORDER_OPEN_KEY: &str = "editor-order-open";

// ── the button and its panel ────────────────────────────────────────────────

/// The Editor button. It is the one filled control of the toolbar, and while a
/// run is on it says how far it has got.
#[component]
pub(super) fn EditorMenu(ed: Ed) -> impl IntoView {
    let open = RwSignal::new(false);
    // The button's right and bottom edge in the window, where the panel hangs from.
    let anchor = RwSignal::new((0.0, 0.0));
    let wrap = NodeRef::<html::Div>::new();
    let button = NodeRef::<html::Button>::new();
    let toggle = move |_| {
        if open.get_untracked() {
            open.set(false);
            return;
        }
        if let Some(b) = button.get_untracked() {
            let r = b.get_bounding_client_rect();
            anchor.set((r.right(), r.bottom()));
        }
        open.set(true);
    };
    view! {
        <div class="nt-edmenu-wrap" node_ref=wrap>
            <button
                type="button"
                class="nt-tool nt-editor-btn"
                node_ref=button
                aria-haspopup="dialog"
                aria-expanded=move || open.get().to_string()
                data-tip=move || t("notes_editor_tip")
                disabled=move || !ed.ready.get()
                on:mousedown=keep_selection
                on:click=toggle
            >
                <IconSliders />
                {move || match ed.run.get() {
                    Some((done, total)) if total > 0 => format!("{} {done}/{total}", t("notes_editor")),
                    _ => t("notes_editor"),
                }}
            </button>
            {move || open.get().then(|| view! {
                <EditorPanel
                    ed=ed
                    wrap=wrap
                    anchor=anchor.get_untracked()
                    on_close=Callback::new(move |()| open.set(false))
                />
            })}
        </div>
    }
}

/// Where the panel goes: under the button, its right edge on the button's, kept
/// inside the window. Only the stylesheet knows its width in the person's own
/// text size, so the clamp is done there. No taller than the room below the
/// button: past that its list scrolls.
fn panel_style((right, bottom): (f64, f64)) -> String {
    let top = bottom + 6.0;
    format!(
        "left: clamp(8px, calc({right}px - min(23rem, 92vw)), calc(100vw - min(23rem, 92vw) - 8px)); \
         top: {top}px; max-height: calc(100vh - {top}px - 8px);"
    )
}

/// The panel: what is in scope, what the editor can do, and the button that
/// starts it. Mounted while it is open, so its Escape layer and its
/// listener last only that long.
#[component]
fn EditorPanel(
    ed: Ed,
    wrap: NodeRef<html::Div>,
    anchor: (f64, f64),
    on_close: Callback<()>,
) -> impl IntoView {
    use_escape_layer(move || on_close.run(()));
    // A press anywhere else puts it away. The button and the panel are one
    // thing: a press on the button is its own toggle.
    listen_dom(&document(), "mousedown", None, move |e| {
        let target = e.target().and_then(|t| t.dyn_into::<Node>().ok());
        if wrap.try_get_untracked().flatten().is_some_and(|n| !n.contains(target.as_ref())) {
            on_close.run(());
        }
    });

    let ticked = RwSignal::new(tasks_from_stored(stored(TASKS_KEY).as_deref()));
    // What a run would take: the paragraphs the selection touches, else the page.
    let scope = ed.doc_el().and_then(|d| selection_blocks(&d));
    let scope_line = match scope {
        None => t("notes_ed_scope_all"),
        Some(s) if scope_len(s) == 1 => t("notes_ed_scope_one"),
        Some(s) => tv("notes_ed_scope_n", &[("n", &scope_len(s))]),
    };
    let tick = move |task: Task, on: bool| {
        ticked.update(|all| set_task(all, task, on));
        store(TASKS_KEY, &tasks_to_stored(&ticked.get_untracked()));
    };
    let go = move |_| start_rewrite(ed, ticked.get_untracked());
    let row = move |task: Task| {
        // Split says what it does on hover, not in a line of its own.
        let split = task == Task::Split;
        view! {
            <li>
                <label
                    class="nt-edmenu-item"
                    data-tip=move || split.then(|| t(task.hint_key()))
                >
                    <input
                        type="checkbox"
                        prop:checked=move || ticked.with(|all| all.contains(&task))
                        on:change=move |e: ev::Event| tick(task, event_target_checked(&e))
                    />
                    <span class="nt-edmenu-text">
                        <span class="nt-edmenu-name">{move || t(task.label_key())}</span>
                        {(!split).then(|| view! {
                            <span class="nt-edmenu-hint">{move || t(task.hint_key())}</span>
                        })}
                    </span>
                </label>
            </li>
        }
    };
    // The reasoning orders are folded away until asked for. The head names the
    // one that is ticked while they are, so that nothing is on unseen.
    let order_open = RwSignal::new(stored(ORDER_OPEN_KEY).as_deref() == Some("1"));
    let toggle_order = move |_| {
        let open = !order_open.get_untracked();
        order_open.set(open);
        store(ORDER_OPEN_KEY, if open { "1" } else { "0" });
    };
    let order_title = move || {
        let title = t("notes_ed_order");
        let chosen = ticked.with(|all| all.iter().copied().find(|task| task.is_order()));
        match chosen {
            Some(task) if !order_open.get() => format!("{title} · {}", t(task.label_key())),
            _ => title,
        }
    };

    view! {
        <div
            class="nt-menu nt-edmenu"
            role="dialog"
            aria-label=move || t("notes_editor")
            style=panel_style(anchor)
            // The page keeps its selection while the panel is used.
            on:mousedown=keep_selection
        >
            <div class="nt-edmenu-head">
                <h3 class="nt-edmenu-title">{move || t("notes_editor")}</h3>
                <span class="nt-edmenu-scope">{scope_line}</span>
            </div>
            <ul class="nt-edmenu-list">
                {[Task::Punctuation, Task::Simplify, Task::Repetition, Task::Split].map(row).collect_view()}
                <li>
                    <button
                        type="button"
                        class="nt-edmenu-order"
                        aria-expanded=move || order_open.get().to_string()
                        on:click=toggle_order
                    >
                        <IconChevron />
                        <span class="nt-edmenu-name">{order_title}</span>
                    </button>
                    {move || order_open.get().then(|| view! {
                        <ul class="nt-edmenu-sub">{Task::ORDERS.map(row).collect_view()}</ul>
                    })}
                </li>
                {row(Task::Notes)}
            </ul>
            <div class="nt-edmenu-foot">
                {move || match ed.run.get() {
                    Some((done, total)) => view! {
                        <span class="nt-edmenu-progress" role="status">
                            {move || match ed.wave.get() {
                                Some(w) => tv(
                                    "notes_ed_wave",
                                    &[
                                        ("task", &t(w.label)),
                                        ("n", &w.n),
                                        ("of", &w.of),
                                        ("step", &w.step),
                                        ("steps", &w.steps),
                                    ],
                                ),
                                None => tv("notes_ed_progress", &[("done", &done), ("total", &total)]),
                            }}
                        </span>
                        <button
                            type="button"
                            class="btn"
                            on:click=move |_| ed.stop.set_value(true)
                        >
                            {t("notes_ed_stop")}
                        </button>
                    }
                    .into_any(),
                    None => view! {
                        <button
                            type="button"
                            class="btn nt-edmenu-go"
                            disabled=move || {
                                ticked.with(Vec::is_empty) || ed.blank.get() || !ed.ready.get()
                            }
                            on:click=go
                        >
                            {t("notes_ed_rewrite")}
                        </button>
                    }
                    .into_any(),
                }}
            </div>
        </div>
    }
}

/// The first and last block the selection touches, when something is selected.
/// A selection that ends at the very start of a block (a triple click does) does
/// not touch that block.
fn selection_blocks(doc: &Element) -> Option<(usize, usize)> {
    let sel = selection()?;
    if sel.is_collapsed() || sel.range_count() == 0 {
        return None;
    }
    let range = sel.get_range_at(0).ok()?;
    let (start, end) = (range.start_container().ok()?, range.end_container().ok()?);
    if !holds(doc, &start) || !holds(doc, &end) {
        return None;
    }
    let (start_at, end_at) = (range.start_offset().ok()?, range.end_offset().ok()?);
    let all = blocks(doc);
    let index = |block: &Option<Element>| {
        block.as_ref().and_then(|b| all.iter().position(|x| x == b))
    };
    let first = block_at(doc, &all, &start, start_at, false);
    let last = block_at(doc, &all, &end, end_at, true);
    let (a, mut b) = (index(&first), index(&last));
    if let (Some(a_i), Some(b_i), Some(last)) = (a, b, &last) {
        if b_i > a_i && partial(last, &end, end_at, true).trim().is_empty() {
            b = Some(b_i - 1);
        }
    }
    selection_scope(a, b, all.len())
}

// ── a run ───────────────────────────────────────────────────────────────────
//
// A run is a row of waves, one for each thing that is ticked, in the order of
// `shared::polish::wave_order`: punctuation first, the notes last. A wave goes
// through the paragraphs one at a time, in page order, and asks the model about
// one paragraph and one task at a time; the next request is sent only after the
// last one's answer is in the page, and the next wave only after the last
// paragraph of this one. So the model is never asked to do two things in one
// answer, nor to hold two paragraphs, and what a wave reads is what the one
// before it left.

/// One paragraph as it was sent: its id, the words the model was shown (the page
/// is checked against them before anything is written), and its neighbours.
struct Job {
    pid: String,
    text: String,
    before: String,
    after: String,
    /// The paragraph was split in this run, and `text` is the words of all its
    /// parts. Only the notes wave reads it so: it comments on the paragraph as a
    /// whole, under the first part's id.
    grouped: bool,
}

/// What a run keeps of a paragraph it has changed, so that the waves after the
/// one that changed it work on from there: the paragraph as the writer had it
/// (kept as the `original` version once, at the first change, and not again),
/// what it said, and the colour its new words have.
struct Touch {
    original_html: String,
    original_text: String,
    hue: u8,
}

/// The paragraphs a run has changed so far, by id.
type Touched = RefCell<HashMap<String, Touch>>;

/// What became of one paragraph's request, and why, if it failed.
struct Done {
    outcome: Outcome,
    error: Option<String>,
}

/// Rewrite the page, or what the selection touches, under what is ticked. A
/// second press while a run is on does nothing.
fn start_rewrite(ed: Ed, ticked: Vec<Task>) {
    if ticked.is_empty() || !ed.ready.get_untracked() || ed.run.get_untracked().is_some() {
        return;
    }
    // Read now: the writer may click elsewhere while the model works.
    let scope = ed.doc_el().and_then(|d| selection_blocks(&d));
    // Marked at once, which is what a second press looks at.
    ed.run.set(Some((0, 0)));
    ed.stop.set_value(false);
    leptos::task::spawn_local(async move { run_rewrite(ed, ticked, scope).await });
}

/// The words of a paragraph as the page has them now: its own, and for a job that
/// is `grouped` those of the parts split off it, with a space between.
fn says_now(block: &Element, grouped: bool) -> String {
    let mut out = block.text_content().unwrap_or_default();
    if grouped {
        let head = pid_of(block);
        let mut next = block.next_element_sibling();
        while let Some(part) = next {
            if part.get_attribute(SPLIT_ATTR).filter(|from| Some(from) == head.as_ref()).is_none() {
                break;
            }
            out.push(' ');
            out.push_str(&part.text_content().unwrap_or_default());
            next = part.next_element_sibling();
        }
    }
    out
}

/// The paragraphs one wave takes, read from the page as the last wave left it,
/// and how many were passed over because they were yellow before the run.
///
/// A paragraph this run changed is not "waiting for the writer" to the waves
/// after it: they work on from what it says now. A split one still is, except to
/// the notes wave, which reads all its parts as one. The scope is kept as ids,
/// since a split adds paragraphs and moves the places of the rest.
fn wave_jobs(
    ed: Ed,
    task: Task,
    scope: &Option<HashSet<String>>,
    touched: &Touched,
) -> Option<(Vec<Job>, usize)> {
    let doc = ed.doc_el()?;
    let all = blocks(&doc);
    let mut infos = read_infos(&doc);
    let marks = split_marks(&all);
    // The end of the group of parts a split paragraph is, for the notes wave.
    let group_end = |i: usize| {
        let mut end = i + 1;
        while marks.get(end).is_some_and(|m| m.from.is_some() && m.from == marks[i].pid) {
            end += 1;
        }
        end
    };
    for (i, info) in infos.iter_mut().enumerate() {
        let worked = pid_of(&all[i]).is_some_and(|p| touched.borrow().contains_key(&p));
        if worked {
            let head = marks[i].from.is_none();
            info.pending = in_split(&marks, i) && !(task == Task::Notes && head);
        }
    }
    let range = scope.as_ref().map(|ids| {
        let at: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(_, b)| pid_of(b).is_some_and(|p| ids.contains(&p)))
            .map(|(i, _)| i)
            .collect();
        (at.first().copied().unwrap_or(1), at.last().copied().unwrap_or(0))
    });
    let taken = plan(&infos, range);
    let jobs = taken
        .jobs
        .iter()
        .filter_map(|&i| {
            let pid = pid_of(all.get(i)?)?;
            let grouped = task == Task::Notes && in_split(&marks, i);
            if grouped {
                let end = group_end(i);
                let text = infos[i..end].iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join(" ");
                let (before, _) = neighbours(&infos, i);
                let (_, after) = neighbours(&infos, end - 1);
                return Some(Job { pid, text, before, after, grouped });
            }
            let (before, after) = neighbours(&infos, i);
            Some(Job { pid, text: infos[i].text.clone(), before, after, grouped })
        })
        .collect();
    Some((jobs, taken.yellow))
}

async fn run_rewrite(ed: Ed, ticked: Vec<Task>, scope: Option<(usize, usize)>) {
    // What is on the page is what is stored, and what the model reads: the ids
    // are given to the blocks that lack one, and typing not yet saved goes out.
    ed.touch();
    ed.flush().await;
    let Some(doc) = ed.doc_el() else {
        let _ = ed.run.try_set(None);
        return;
    };
    let waves = wave_order(&ticked);
    let scope_ids: Option<HashSet<String>> = scope.map(|(first, last)| {
        blocks(&doc).iter().skip(first).take(last + 1 - first).filter_map(pid_of).collect()
    });
    let touched: Touched = RefCell::new(HashMap::new());
    let Some((first_jobs, yellow)) = wave_jobs(ed, waves[0], &scope_ids, &touched) else {
        let _ = ed.run.try_set(None);
        return;
    };
    if first_jobs.is_empty() {
        let _ = ed.run.try_set(None);
        notify(t("notes_ed_nothing"));
        return;
    }
    let paragraphs = first_jobs.len();
    let mut first_jobs = Some(first_jobs);
    // The page as the run found it, so that one Ctrl+Z puts all of it back.
    let started = decisions::snapshot(ed);

    // What became of each paragraph over all the waves, by id: one that was
    // changed by two of them is one changed paragraph.
    let mut result: HashMap<String, Outcome> = HashMap::new();
    let (mut error, mut done) = (None, 0);
    for (step, &task) in waves.iter().enumerate() {
        // Stop ends the asking; what is out is already in the page.
        if ed.stop.try_get_value() != Some(false) {
            break;
        }
        // The first wave's paragraphs are already read; the others are read from
        // the page as the wave before left it.
        let jobs = match first_jobs.take() {
            Some(jobs) => jobs,
            None => match wave_jobs(ed, task, &scope_ids, &touched) {
                Some((jobs, _)) => jobs,
                None => break,
            },
        };
        let wave_total = jobs.len();
        let left = waves.len() - step - 1;
        let _ = ed.run.try_set(Some((done, done + wave_total + left * paragraphs)));
        for (n, job) in jobs.into_iter().enumerate() {
            let _ = ed.wave.try_set(Some(WaveMark {
                label: task.label_key(),
                step: step + 1,
                steps: waves.len(),
                n: n + 1,
                of: wave_total,
            }));
            let pid = job.pid.clone();
            let d = polish_one(ed, vec![task.name()], job, &touched).await;
            // The note was closed: the run goes with its editor.
            if ed.run.try_get_untracked().is_none() {
                return;
            }
            if d.error.is_some() {
                error = d.error;
            }
            if d.outcome != Outcome::NotSent {
                done += 1;
            }
            let _ = ed.run.try_set(Some((done, done + (wave_total - n - 1) + left * paragraphs)));
            let seen = result.entry(pid).or_insert(Outcome::NotSent);
            *seen = seen.merge(d.outcome);
        }
    }
    let stopped = ed.stop.try_get_value() == Some(true);
    let _ = ed.run.try_set(None);
    let _ = ed.wave.try_set(None);
    decisions::record(ed, started);
    ed.flush().await;

    let mut tally = Tally::default();
    for outcome in result.into_values() {
        tally.add(outcome);
    }
    if tally.rewrote + tally.commented + tally.unchanged == 0 && tally.skipped > 0 {
        if let Some(e) = error {
            warn(e);
            return;
        }
    }
    let left_out = tally.left_out(yellow);
    let line = tv(
        "notes_ed_done",
        &[("changed", &tally.rewrote), ("commented", &tally.commented), ("skipped", &left_out)],
    );
    notify(if stopped { format!("{} {line}", t("notes_ed_stopped")) } else { line });
}

/// One paragraph: ask, then put the answer in. Nothing is asked once Stop has
/// been pressed or the note has gone.
async fn polish_one(ed: Ed, tasks: Vec<&'static str>, job: Job, touched: &Touched) -> Done {
    if ed.stop.try_get_value() != Some(false) {
        return Done { outcome: Outcome::NotSent, error: None };
    }
    let _ = ed.working.try_update(|w| {
        w.insert(job.pid.clone());
    });
    let got = note_polish(&tasks, &job.text, &job.before, &job.after).await;
    let _ = ed.working.try_update(|w| {
        w.remove(&job.pid);
    });
    match got {
        Ok(reply) => Done { outcome: apply_polished(ed, &job, reply, touched).await, error: None },
        Err(e) => Done { outcome: Outcome::Skipped, error: Some(e) },
    }
}

/// Put one reply into the page, in the order that keeps the writer's words safe.
async fn apply_polished(ed: Ed, job: &Job, reply: Polished, touched: &Touched) -> Outcome {
    if reply.text.is_empty() && reply.comment.is_empty() {
        return Outcome::Unchanged;
    }
    // What is on the page is what is stored: typing not yet saved is kept.
    ed.flush().await;
    // The paragraph, if it is still there and still says what the model read. The
    // writer may have changed it meanwhile, and then the reply is for words that
    // are not there.
    let find = || -> Option<Element> {
        let doc = ed.doc_el()?;
        let block = block_by_pid(&doc, &job.pid)?;
        (says_now(&block, job.grouped) == job.text).then_some(block)
    };
    let mut rewrote = false;
    if !reply.text.is_empty() {
        let Some(block) = find() else { return Outcome::Skipped };
        // A paragraph an earlier wave of this run changed has its original kept
        // already: the writer's own words, from before the run. That one is kept
        // once, and is what the new words are set against.
        let prior = touched
            .borrow()
            .get(&job.pid)
            .map(|t| (t.original_html.clone(), t.original_text.clone(), t.hue));
        let original = match &prior {
            Some((html, _, _)) => html.clone(),
            None => canonical_html(&block.inner_html()),
        };
        // The original is kept first, and nothing is changed if it cannot be.
        if prior.is_none() && add_note_version(ed.id, &job.pid, "original", &original).await.is_err() {
            return Outcome::Skipped;
        }
        // The page may have moved while it was being kept.
        let Some(block) = find() else { return Outcome::Skipped };
        let base = prior.as_ref().map_or_else(|| job.text.clone(), |(_, text, _)| text.clone());
        // A split comes back as one paragraph a line. It goes in as one first,
        // and is cut after.
        let parts = reply_parts(&reply.text);
        let whole = parts.join(" ");
        // With only the breaks new there is nothing to write over, and what the
        // paragraph holds, formatting included, is left as it is.
        let breaks_only = parts.len() > 1 && same_words(&[&job.text], &whole);
        let hue = match &prior {
            Some((_, _, hue)) => *hue,
            None => ed.doc_el().map_or(0, |doc| changes::page_hue(&doc)),
        };
        if !breaks_only {
            // Only the words that are new are the model's ink; the ones the writer
            // had stay theirs, however much of the paragraph the reply says again.
            // New is against the writer's own paragraph, so that the words an
            // earlier wave put in stay ink, and the ones it took out stay struck.
            block.set_inner_html(&changes::pieces_html(&word_diff(&base, &whole), hue));
        }
        touched.borrow_mut().insert(
            job.pid.clone(),
            Touch { original_html: original.clone(), original_text: base, hue },
        );
        let _ = ed.originals.try_update_value(|o| {
            o.insert(job.pid.clone(), original.clone());
        });
        // What the paragraph says now is the editor's stage of it. Kept after the
        // page is changed, and a failure to keep it does not undo the rewrite: the
        // original is what makes that safe. Each wave keeps its own stage.
        let rewritten = canonical_html(&block.inner_html());
        let split = parts.len() > 1 && changes::split_block(&block, &parts);
        rewrote = split || !breaks_only;
        // Marked changed, so the usual autosave stores it, and the paragraphs
        // split off get ids.
        ed.touch();
        ed.reposition();
        // A split that changed no word has nothing of the model's to keep.
        if !breaks_only && add_note_version(ed.id, &job.pid, "ai", &rewritten).await.is_err() {
            notify(t("notes_hist_ai_unsaved"));
        }
        // What went is struck through in red where it stood, and the paragraph
        // can now be flipped between the two. Not for a split: one part set
        // against the whole original would show the rest as removed.
        if !split {
            changes::decorate(&block, &original);
        }
        comments::relayout(ed);
    }
    let mut commented = false;
    if !reply.comment.is_empty() && add_note_comment(ed.id, &job.pid, &reply.comment).await.is_ok() {
        commented = true;
        comments::reload(ed).await;
    }
    if rewrote || commented {
        Outcome::Applied { rewrote, commented }
    } else {
        Outcome::Skipped
    }
}
