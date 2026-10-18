//! Guards what's left of the product's promise after the chat gained a house
//! voice: by default the AI carries nothing built from the user's own words or
//! from extraction — only fixed, unconditional strings, identical for every
//! conversation and every provider.
//!
//! Recall is the one deliberate exception, and it is off unless someone turns
//! it on. The test below pins that: nothing user-derived reaches the payload
//! until `set_recall` is called, and when it is, only titles and the claims
//! that say what those ideas mean.
//!
//! If you are here because this test failed, the chat payload gained something
//! beyond the user's words and that one constant string. That may be
//! intentional, but it is a product decision, not a refactor — change the
//! README and the pitch before you change this test.

use aigraph_lib::chat::style::NAVIGATION;
use aigraph_lib::chat::Conversation;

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
