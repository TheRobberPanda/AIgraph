//! Guards what's left of the product's promise after the chat gained a house
//! voice: by default the AI carries nothing built from the user's own words or
//! from extraction — only fixed, unconditional strings, identical for every
//! conversation and every provider.
//!
//! Recall and attached notes are the two deliberate exceptions, and both are off
//! unless someone turns them on. The tests below pin that: nothing user-derived
//! reaches the payload until `set_recall` or `set_notes` is called; when one
//! is, the system prompt gains only a fixed paragraph, the pages or ideas ride on
//! the latest message alone, and none of it is ever stored, journaled or filed.
//!
//! If you are here because this test failed, the chat payload gained something
//! beyond the user's words and those fixed strings. That may be intentional, but
//! it is a product decision, not a refactor — change the README and the pitch
//! before you change this test.

use aigraph_lib::chat::style::{NAVIGATION, NOTES, NOTES_ATTACHED};
use aigraph_lib::chat::{ChatNote, Conversation};

const FORBIDDEN: &[&str] =
    &["tools", "tool_choice", "instructions", "context", "persona", "extract", "idea"];

#[test]
fn outgoing_payload_carries_only_the_conversation_and_the_fixed_house_voice() {
    let mut c = Conversation::new("llama3.2");
    c.push_user("Landlords are parasites");
    c.push_assistant("Say more about what you mean by that?");
    c.push_user("well, he acts badly in certain circumstances");

    let json = serde_json::to_value(c.to_request()).unwrap();
    let obj = json.as_object().expect("request is an object");

    let mut keys: Vec<_> = obj.keys().map(String::as_str).collect();
    keys.sort_unstable();
    // `reasoning` is a switch the person set, not content: it decides whether
    // the model deliberates before answering, not what it answers.
    assert_eq!(keys, vec!["messages", "model", "reasoning", "system"]);

    let sys = json["system"].as_str().expect("system prompt is a string");
    // Not the house voice any more: the default stance is neutral, and adds
    // none. What this file guards is unchanged and is the part that matters —
    // whatever the system prompt is, it is built from compile-time constants
    // and never from anything the person said.
    assert!(
        sys.contains(NAVIGATION),
        "the navigation marker is plumbing and goes out whatever the stance"
    );
    // The point of the rule is that nothing in here comes from the person.
    for said in ["Landlords", "parasites", "circumstances"] {
        assert!(!sys.contains(said), "the system prompt echoed the conversation: {said:?}");
    }

    for key in obj.keys() {
        assert!(!FORBIDDEN.contains(&key.as_str()), "chat payload gained a `{key}` field");
    }
}

#[test]
fn the_house_voice_is_the_same_regardless_of_what_was_said() {
    let mut a = Conversation::new("m");
    a.push_user("one thing");
    let mut b = Conversation::new("m");
    b.push_user("a completely different thing");

    assert_eq!(
        serde_json::to_value(a.to_request()).unwrap()["system"],
        serde_json::to_value(b.to_request()).unwrap()["system"],
        "the system prompt must never vary with the conversation's content"
    );
}

#[test]
fn no_message_is_authored_by_the_app() {
    let mut c = Conversation::new("m");
    c.push_user("only this");

    let json = serde_json::to_value(c.to_request()).unwrap();
    let messages = json["messages"].as_array().unwrap();

    assert_eq!(messages.len(), 1, "the app added a turn of its own");
    assert_eq!(messages[0]["role"], "user");
    assert_eq!(messages[0]["content"], "only this");
}

#[test]
fn a_fresh_conversation_sends_no_turns() {
    // No hidden preamble of *turns* on the first request — a primed
    // conversation is a steered one. The system prompt is not a turn.
    let c = Conversation::new("m");
    let json = serde_json::to_value(c.to_request()).unwrap();
    assert!(json["messages"].as_array().unwrap().is_empty());
}

/// Recall is opt-in. Switched on, the system prompt gains only fixed
/// instructions; the ideas travel with the latest message alone, and are
/// never stored as part of it.
#[test]
fn recall_adds_nothing_until_it_is_asked_for() {
    let mut off = Conversation::new("llama3.2");
    off.push_user("ownership is a debt");
    let quiet = serde_json::to_value(off.to_request()).unwrap();
    let sys = quiet["system"].as_str().unwrap().to_string();
    assert_eq!(quiet["messages"][0]["content"], "ownership is a debt");

    let mut on = Conversation::new("llama3.2");
    on.push_user("ownership is a debt");
    on.set_recall(Some(vec![aigraph_lib::chat::RecallIdea {
        id: 7,
        title: "Entitlement as the source of gratitude".into(),
        claim: "Feeling owed follows from entitlement rather than from what was given.".into(),
    }]));
    let loud = serde_json::to_value(on.to_request()).unwrap();
    let with = loud["system"].as_str().unwrap();
    let said = loud["messages"][0]["content"].as_str().unwrap();

    assert!(
        !sys.contains("Entitlement"),
        "nothing recorded reaches the chat unless recall is switched on"
    );
    assert!(with.starts_with(&sys), "recall is appended, never woven in");
    assert!(
        !with.contains("Entitlement"),
        "the system prompt stays constant; ideas ride on the message"
    );
    assert!(said.starts_with("ownership is a debt"), "the person's words go first, untouched");
    // Titles and claims, nothing more. A quote or a transcript reaching the
    // chat would be a different feature with a different cost.
    assert!(said.contains("[7] Entitlement as the source of gratitude"));
    assert!(said.contains("claim: Feeling owed follows from entitlement"));
    assert_eq!(on.messages()[0].content, "ownership is a debt", "nothing attached is stored");
}

fn kings() -> Vec<ChatNote> {
    vec![
        ChatNote {
            title: "Kings".into(),
            text: "A crown outlives whoever wears it, which is why the tailor was never forgiven."
                .into(),
        },
        ChatNote { title: "Bread".into(), text: "The price of bread is a prayer.".into() },
    ]
}

/// Notes are opt-in. With none attached the request is the one it always was:
/// the same bytes, with nothing of the notebook in them.
#[test]
fn no_notes_attached_changes_nothing() {
    let build = |touch: bool| {
        let mut c = Conversation::new("llama3.2");
        c.push_user("what are these about?");
        if touch {
            c.set_notes(kings());
            c.set_notes(Vec::new());
        }
        serde_json::to_string(&c.to_request()).unwrap()
    };
    let untouched = build(false);
    assert_eq!(build(true), untouched, "attaching and then detaching leaves no trace");
    assert!(!untouched.contains("[notes]"));
    assert!(!untouched.contains("notebook"));
}

/// Switched on, the system prompt gains one fixed paragraph and the pages travel
/// with the latest message only. The payload keeps its four fields.
#[test]
fn attached_notes_add_a_fixed_paragraph_and_ride_on_the_latest_message() {
    let mut quiet = Conversation::new("llama3.2");
    quiet.push_user("first");
    quiet.push_assistant("reply");
    quiet.push_user("what are these about?");
    let before = serde_json::to_value(quiet.to_request()).unwrap();
    let sys_before = before["system"].as_str().unwrap().to_string();

    let mut c = quiet.clone();
    c.set_notes(kings());
    let json = serde_json::to_value(c.to_request()).unwrap();

    let mut keys: Vec<_> = json.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["messages", "model", "reasoning", "system"]);

    let sys = json["system"].as_str().unwrap();
    assert!(
        sys.starts_with(&sys_before),
        "notes are appended to the system prompt, never woven in"
    );
    assert_eq!(&sys[sys_before.len()..], NOTES, "and what is appended is the one fixed paragraph");
    for page in ["crown", "tailor", "bread", "Kings", "Bread"] {
        assert!(!sys.contains(page), "the system prompt took {page:?} from a note");
    }

    let messages = json["messages"].as_array().unwrap();
    assert_eq!(messages[0]["content"], "first");
    assert_eq!(messages[1]["content"], "reply");
    let last = messages[2]["content"].as_str().unwrap();
    assert!(last.starts_with("what are these about?"), "the person's words go first, untouched");
    assert!(last.contains(NOTES_ATTACHED));
    assert!(last.contains("# Kings\nA crown outlives whoever wears it"));
    assert!(last.contains("# Bread\nThe price of bread is a prayer."));
    for earlier in &messages[..2] {
        assert!(!earlier["content"].as_str().unwrap().contains("[notes]"));
    }
}

/// The pages are read afresh for each message: what was attached last time does
/// not linger, and an edited note arrives as edited.
#[test]
fn attached_notes_are_re_read_for_every_message() {
    let mut c = Conversation::new("m");
    c.push_user("one");
    c.set_notes(kings());
    assert!(c.to_request().messages[0].content.contains("never forgiven"));

    let mut edited = kings();
    edited[0].text = "The crown was never the point; the dark was.".into();
    c.set_notes(edited);
    let said = c.to_request().messages[0].content.clone();
    assert!(said.contains("the dark was"));
    assert!(!said.contains("never forgiven"), "the old wording is gone");
}

/// Nothing attached is ever part of the record: not the turns, not the journal
/// the live conversation is saved to, not the transcript that is filed, and not
/// the markdown copy beside the database.
#[test]
fn nothing_attached_reaches_what_is_stored_journaled_or_archived() {
    let mut c = Conversation::new("m");
    c.push_user("what are these about?");
    c.set_notes(kings());
    let sent = c.to_request();
    assert!(sent.messages[0].content.contains("never forgiven"), "it was sent");
    c.push_assistant("They circle who is blamed for what a crown does.");

    let secret = |text: &str| text.contains("[notes]") || text.contains("never forgiven");

    assert!(c.messages().iter().all(|m| !secret(&m.content)), "the turns");
    assert!(!secret(&c.to_transcript()), "the transcript");

    let live = aigraph_lib::journal::Live { messages: c.messages().to_vec(), ..Default::default() };
    assert!(!secret(&serde_json::to_string(&live).unwrap()), "the journal");

    let dir = std::env::temp_dir().join(format!("aigraph-purity-notes-{}", std::process::id()));
    let db = std::env::temp_dir().join(format!("aigraph-purity-db-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&db);
    let mut store = aigraph_lib::store::Store::open(&db.join("aigraph.db")).unwrap();
    store.archive_session(&c.render(), "m", chrono::Utc::now(), Some(&dir)).unwrap();
    aigraph_lib::journal::save_readable(&dir, &live).unwrap();
    let mut files = Vec::new();
    read_all(&dir, &mut files);
    assert!(files.len() >= 2, "the archive and the readable copy both wrote something");
    for text in files {
        assert!(!secret(&text), "a file on disk: {text}");
    }
    drop(store);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&db);
}

/// The text of every file under `dir`.
fn read_all(dir: &std::path::Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            read_all(&path, out);
        } else {
            out.push(std::fs::read_to_string(path).unwrap());
        }
    }
}
