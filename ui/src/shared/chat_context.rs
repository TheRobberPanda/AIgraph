//! The open note as the context of the chat's Ask mode, and the other
//! conversations about the notes the chat is about.
//!
//! The owner decided the chat should use the note being written only when the
//! person is asking about it: Ask mode attaches it, Chat gives the model nothing
//! but what is typed, and Edit has its own command. Attaching is done with the
//! machinery that already existed for attaching notes by hand
//! (`set_chat_notes`): the note rides on the latest message only, in the
//! `[notes]` block, and is never stored. So invariant 1's attached-notes
//! exception already covers it and the backend learns nothing new. What is
//! decided here is only *which ids to attach*, and it is plain logic so it can
//! be tested; `app/shell.rs` runs it and talks to the backend, passing no open
//! note unless the mode is Ask.
//!
//! The rules:
//!
//! * In Ask, a note that is open is attached for the person ("auto"), unless
//!   that would pass the twelve-note limit (then nothing is attached, and
//!   nothing is said).
//! * The chat follows the page: when the open note changes, or the mode leaves
//!   Ask (which is the same as no note being open), the note that was attached
//!   for the person goes again.
//! * A note the person attached by hand is never taken off by this logic.
//! * Taking the auto note off (the chip's cross, or replacing the set by hand)
//!   keeps it off until a *different* note opens, or the person picks Ask again.

use crate::shared::note_convs::{for_chat, NoteConversation};

/// Most notes the backend lets the chat hold (`MAX_CHAT_NOTES`).
pub const MAX_ATTACHED: usize = 12;

/// What this logic remembers between two looks at the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// The note attached for the person because it is open, while it is.
    pub auto: Option<i64>,
    /// An auto note the person took off. It stays off until another note opens
    /// or Ask is picked again.
    pub off: Option<i64>,
}

/// What made us look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The open note changed, or was closed.
    Opened,
    /// A conversation was filed or picked up, so the backend started with
    /// nothing attached.
    Filed,
    /// Someone other than this logic set what is attached: the chip's cross, or
    /// "Answer in chat" from a reading.
    Foreign,
}

/// What to do about it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub context: Context,
    /// The full list to attach, when it differs from what is attached now.
    pub attach: Option<Vec<i64>>,
}

/// Decide what is attached now that `why` happened. `attached` is what the
/// backend holds, `open` the note in the editor.
pub fn follow(mut ctx: Context, why: Why, open: Option<i64>, attached: &[i64]) -> Plan {
    let mut list = attached.to_vec();
    match why {
        Why::Foreign => {
            // The person changed the set. If our note is gone from it they took
            // it off; if it is still there they have attached it themselves.
            // Either way it is no longer ours to move.
            if let Some(auto) = ctx.auto.take() {
                if !list.contains(&auto) {
                    ctx.off = Some(auto);
                }
            }
            return Plan { context: ctx, attach: None };
        }
        Why::Filed => {
            // A new conversation starts bare, with nothing taken off yet.
            if ctx.auto.is_some_and(|a| !list.contains(&a)) {
                ctx.auto = None;
            }
            ctx.off = None;
        }
        Why::Opened => {}
    }

    // The chat follows the page: what was attached for the person goes.
    if let Some(auto) = ctx.auto {
        if Some(auto) != open {
            list.retain(|id| *id != auto);
            ctx.auto = None;
        }
    }
    if let Some(now) = open {
        if ctx.off != Some(now) {
            // A different note from the one taken off: that is over.
            ctx.off = None;
            if !list.contains(&now) && list.len() < MAX_ATTACHED {
                list.push(now);
                ctx.auto = Some(now);
            }
        }
    }
    let attach = (list != attached).then_some(list);
    Plan { context: ctx, attach }
}

/// `items` with the one whose id is `auto` moved to the front, for a chip that
/// names the open note first. Everything else keeps its order.
pub fn auto_first<T>(mut items: Vec<T>, id: impl Fn(&T) -> i64, auto: Option<i64>) -> Vec<T> {
    if let Some(at) = auto.and_then(|a| items.iter().position(|x| id(x) == a)) {
        let item = items.remove(at);
        items.insert(0, item);
    }
    items
}

/// The other conversations had about the notes this chat is about, newest
/// first, with the one being had left out. `attached` is what the chat is
/// grounded in; `current` the filed conversation picked back up, if any.
pub fn other_conversations(
    all: &[NoteConversation],
    attached: &[i64],
    current: Option<i64>,
) -> Vec<NoteConversation> {
    let mut out: Vec<NoteConversation> = for_chat(all, attached, current)
        .into_iter()
        .filter(|c| Some(c.session_id) != current)
        .collect();
    // Started-at is an ISO timestamp, so the text sorts as time does; the id
    // settles two that began in the same instant.
    out.sort_by(|a, b| b.started_at.cmp(&a.started_at).then(b.session_id.cmp(&a.session_id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(id: i64) -> Context {
        Context { auto: Some(id), off: None }
    }

    #[test]
    fn an_open_note_is_attached_and_marked_as_ours() {
        let plan = follow(Context::default(), Why::Opened, Some(5), &[]);
        assert_eq!(plan.attach, Some(vec![5]));
        assert_eq!(plan.context, auto(5));
    }

    #[test]
    fn nothing_open_attaches_nothing() {
        let plan = follow(Context::default(), Why::Opened, None, &[1]);
        assert_eq!(plan.attach, None);
        assert_eq!(plan.context, Context::default());
    }

    #[test]
    fn the_chat_follows_the_page_to_a_different_note() {
        let plan = follow(auto(5), Why::Opened, Some(6), &[5]);
        assert_eq!(plan.attach, Some(vec![6]), "the old one goes, the new one comes");
        assert_eq!(plan.context, auto(6));
    }

    #[test]
    fn closing_the_note_lets_go_of_it() {
        let plan = follow(auto(5), Why::Opened, None, &[5]);
        assert_eq!(plan.attach, Some(vec![]));
        assert_eq!(plan.context, Context::default());
    }

    #[test]
    fn a_note_attached_by_hand_is_never_taken_off() {
        // 1 was attached by hand; 5 is ours. Moving to 6 drops only 5.
        let plan = follow(auto(5), Why::Opened, Some(6), &[1, 5]);
        assert_eq!(plan.attach, Some(vec![1, 6]));
        // And with no auto note at all, a different note opening leaves 1 alone.
        let plan = follow(Context::default(), Why::Opened, Some(6), &[1]);
        assert_eq!(plan.attach, Some(vec![1, 6]));
    }

    /// What leaving Ask looks like from here: no note is open to the chat.
    #[test]
    fn leaving_ask_drops_ours_and_keeps_the_hand_attached() {
        let plan = follow(auto(5), Why::Opened, None, &[1, 5]);
        assert_eq!(plan.attach, Some(vec![1]));
        assert_eq!(plan.context, Context::default());
    }

    #[test]
    fn opening_a_note_already_attached_by_hand_does_not_make_it_ours() {
        let plan = follow(Context::default(), Why::Opened, Some(1), &[1]);
        assert_eq!(plan.attach, None);
        assert_eq!(plan.context, Context::default(), "so moving on will not detach it");
        let plan = follow(plan.context, Why::Opened, Some(2), &[1]);
        assert_eq!(plan.attach, Some(vec![1, 2]));
    }

    #[test]
    fn the_twelve_note_limit_stops_it_quietly() {
        let full: Vec<i64> = (1..=12).collect();
        let plan = follow(Context::default(), Why::Opened, Some(99), &full);
        assert_eq!(plan.attach, None);
        assert_eq!(plan.context.auto, None, "so it will not be taken off later either");
        // One short of the limit still takes it.
        let plan = follow(Context::default(), Why::Opened, Some(99), &full[..11]);
        assert_eq!(plan.attach.map(|l| l.len()), Some(12));
    }

    #[test]
    fn taking_the_auto_note_off_keeps_it_off_until_a_different_note_opens() {
        // The chip's cross cleared everything.
        let plan = follow(auto(5), Why::Foreign, Some(5), &[]);
        assert_eq!(plan.attach, None);
        assert_eq!(plan.context, Context { auto: None, off: Some(5) });
        // The same note opened again (a reload of the page) is not re-attached.
        let plan = follow(plan.context, Why::Opened, Some(5), &[]);
        assert_eq!(plan.attach, None);
        // Closing the editor does not end it either.
        let plan = follow(plan.context, Why::Opened, None, &[]);
        assert_eq!(plan.context.off, Some(5));
        // A different note does, and the one after it may be attached again.
        let plan = follow(plan.context, Why::Opened, Some(6), &[]);
        assert_eq!(plan.attach, Some(vec![6]));
        assert_eq!(plan.context, auto(6));
        let plan = follow(plan.context, Why::Opened, Some(5), &[6]);
        assert_eq!(plan.attach, Some(vec![5]));
    }

    #[test]
    fn a_set_the_person_made_over_ours_is_theirs() {
        // They attached 1 and 2 by hand: ours is gone, so it counts as taken off.
        let plan = follow(auto(5), Why::Foreign, Some(5), &[1, 2]);
        assert_eq!(plan.attach, None, "a person's own set is never added to here");
        assert_eq!(plan.context, Context { auto: None, off: Some(5) });
        // They attached the open note itself: still there, so now it is theirs.
        let plan = follow(auto(5), Why::Foreign, Some(5), &[5]);
        assert_eq!(plan.context, Context::default());
        let plan = follow(plan.context, Why::Opened, Some(6), &[5]);
        assert_eq!(plan.attach, Some(vec![5, 6]), "theirs stays");
    }

    #[test]
    fn a_filed_conversation_starts_bare_and_takes_the_open_note_again() {
        // Taken off in the last conversation, forgotten in this one.
        let ctx = Context { auto: None, off: Some(5) };
        let plan = follow(ctx, Why::Filed, Some(5), &[]);
        assert_eq!(plan.attach, Some(vec![5]));
        assert_eq!(plan.context, auto(5));
        // The backend lost our note with the old conversation; it is not "taken
        // off", only gone, and comes back with the page.
        let plan = follow(auto(5), Why::Filed, Some(5), &[]);
        assert_eq!(plan.attach, Some(vec![5]));
        // A look that finds nothing lost changes nothing.
        let plan = follow(auto(5), Why::Filed, Some(5), &[5]);
        assert_eq!(plan.attach, None);
        assert_eq!(plan.context, auto(5));
    }

    #[test]
    fn the_auto_note_is_shown_first() {
        let shown = auto_first(vec![1, 2, 3], |n| *n, Some(3));
        assert_eq!(shown, vec![3, 1, 2]);
        assert_eq!(auto_first(vec![1, 2, 3], |n| *n, None), vec![1, 2, 3]);
        assert_eq!(auto_first(vec![1, 2, 3], |n| *n, Some(9)), vec![1, 2, 3]);
    }

    /// Built the way the backend sends it, so the test does not care which
    /// fields the struct has grown.
    fn conv(note: i64, session: i64, started: &str) -> NoteConversation {
        serde_json::from_value(serde_json::json!({
            "note_id": note,
            "session_id": session,
            "title": format!("talk {session}"),
            "turns": 2,
            "started_at": started,
            "modes": ["chat"],
        }))
        .unwrap()
    }

    #[test]
    fn the_other_conversations_come_newest_first_without_the_one_being_had() {
        let all = [
            conv(1, 10, "2026-11-01T10:00:00Z"),
            conv(1, 11, "2026-11-03T10:00:00Z"),
            conv(1, 12, "2026-11-02T10:00:00Z"),
            conv(2, 13, "2026-11-04T10:00:00Z"),
        ];
        let ids = |list: Vec<NoteConversation>| list.iter().map(|c| c.session_id).collect::<Vec<_>>();
        assert_eq!(ids(other_conversations(&all, &[1], None)), vec![11, 12, 10]);
        // Picked back up: it is not "other", and its note's siblings are.
        assert_eq!(ids(other_conversations(&all, &[], Some(12))), vec![11, 10]);
        // Nothing attached, nothing picked up: nothing to list.
        assert!(other_conversations(&all, &[], None).is_empty());
    }
}
