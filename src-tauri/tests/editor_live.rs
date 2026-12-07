//! The Editor menu against a real local model.
//!
//! `#[ignore]` by default: it needs a server with a model loaded. Run with:
//!
//! ```sh
//! IDEA_GRAPH_MODEL=bonsai-8b cargo test --test editor_live -- --ignored --nocapture
//! ```
//!
//! It goes through `notes::polish::polish`, the same function the `note_polish`
//! command uses, with the request the app sends (reasoning off, no other context),
//! so what it shows is what the Editor menu would do with that model.

use aigraph_lib::llm::openai_compat::OpenAiCompat;
use aigraph_lib::llm::types::{ChatRequest, Message, Role};
use aigraph_lib::llm::ChatProvider;
use aigraph_lib::notes::polish::{self, Task};

fn model() -> String {
    std::env::var("IDEA_GRAPH_MODEL").unwrap_or_else(|_| "bonsai-8b".into())
}

/// Ask the model the way `note_model` does: one user turn, a system prompt,
/// reasoning off.
async fn ask(system: String, user: String) -> Result<String, String> {
    let provider = OpenAiCompat::lm_studio(model());
    let request = ChatRequest {
        model: model(),
        messages: vec![Message { role: Role::User, content: user }],
        system: Some(system),
        reasoning: false,
    };
    let reply = provider.chat_stream(&request, &|_, _| {}).await.map_err(|e| e.to_string());
    if std::env::var("EDITOR_LIVE_SHOW").is_ok() {
        eprintln!("      model said: {reply:?}");
    }
    reply
}

/// `ONLY=0,3` runs only those cases: a slow model takes minutes over each.
fn chosen(n: usize) -> bool {
    std::env::var("ONLY").map_or(true, |only| only.split(',').any(|c| c.trim() == n.to_string()))
}

/// A paragraph with mistakes, and what its proofread must hold. Each `must` is a
/// piece of text the answer has to contain, so a different comma does not fail it.
struct Case {
    was: &'static str,
    must: &'static [&'static str],
}

const PROOFREADS: [Case; 8] = [
    Case {
        was: "i went to the market yesterday and bought some aples, then i came home and cooked dinner for my sister she said it was verry good",
        must: &["I went to the market", "apples", "then I came home", "sister. She said", "very good."],
    },
    Case {
        was: "john and i was talking about the project yesterday. he dont think we should of started it so early, its to risky and their is no budget",
        must: &["John and I were", "He doesn't", "should have", "too risky", "there is no budget"],
    },
    Case {
        was: "after the meeting we all went for lunch at the new italian place near the station the pasta was great but the service was slow so we left late",
        must: &["Italian place", "station. The pasta", "late."],
    },
    Case {
        was: "i cant believe how much weve done. its been three weeks and the team are still excited about there new office, who's door is that",
        must: &["I can't", "we've", "It's been", "their new office", "whose door"],
    },
    Case {
        was: "The new bridge opens next month, and the council expects traffic on the east side to improve.",
        must: &[],
    },
    Case {
        was: "we met with sarah and tom on monday to discuss the the budget. they agreed that that we need a new plan by friday",
        must: &["We met with Sarah and Tom on Monday", "discuss the budget", "agreed that we need", "by Friday."],
    },
    Case {
        was: "yesterday i recieved an email from the bank about my acount. they said there was a seperate charge that i dident make, so i definately need to call them untill its sorted and ill write down all they say",
        must: &["received", "account", "separate", "didn't", "definitely", "until", "it's sorted", "I'll"],
    },
    Case {
        was: "what time does the train leave. i hope were not late, we cant miss it",
        must: &["What time does the train leave?", "I hope we", "not late", "can't miss it."],
    },
];

#[tokio::test]
#[ignore = "requires LM Studio with a model loaded"]
async fn a_proofread_mends_everything() {
    let mut failures = Vec::new();
    for (n, case) in PROOFREADS.iter().enumerate().filter(|(n, _)| chosen(*n)) {
        let done = polish::polish(&[Task::Punctuation], case.was, "", "", ask).await;
        let (shown, missing): (String, Vec<&str>) = match &done {
            Ok(p) => {
                let text = if p.text.is_empty() { case.was.to_string() } else { p.text.clone() };
                let missing = case.must.iter().copied().filter(|m| !text.contains(m)).collect();
                (text, missing)
            }
            Err(why) => (format!("ERROR: {why}"), case.must.to_vec()),
        };
        let unchanged_wanted = case.must.is_empty();
        let wrongly_changed = unchanged_wanted && done.as_ref().is_ok_and(|p| !p.text.is_empty());
        eprintln!(
            "[{n}] {}\n    was: {}\n    now: {shown}",
            if missing.is_empty() && !wrongly_changed { "OK  " } else { "FAIL" },
            case.was
        );
        if !missing.is_empty() {
            eprintln!("    missing: {missing:?}");
        }
        if !missing.is_empty() || wrongly_changed {
            failures.push(n);
        }
    }
    let run = (0..PROOFREADS.len()).filter(|n| chosen(*n)).count();
    eprintln!("\n{} of {run} proofreads complete with {}", run - failures.len(), model());
    assert!(failures.is_empty(), "proofreads that were not complete: {failures:?}");
}

const PARAGRAPHS: [&str; 5] = [
    "In order to facilitate the successful completion of the aforementioned project, it is of the utmost importance that all of the individuals who are involved in it make a concerted effort to communicate with one another on a regular and consistent basis.",
    "The garden needs more water. Water is what the garden needs most, because the garden is dry and needs water. We should water the garden every morning.",
    "The new bridge opens next month and the council expects traffic to improve on the east side. Separately, the library is changing its hours: from January it will close at six on weekdays and stay open until noon on Saturdays.",
    "Remote work is better for focus. Nobody interrupts me at home, I save two hours of commuting every day, and my last three projects shipped early.",
    "The plan is good but we should probably start soon. Things might change, and then it will matter.",
];

/// Every other task, one paragraph each, one request at a time. It prints what
/// came back; a task that fails outright (the model refused, or the check did)
/// is counted, and not every model can do every task.
#[tokio::test]
#[ignore = "requires LM Studio with a model loaded"]
async fn every_other_task_gets_through() {
    let cases = [
        (Task::Simplify, 0),
        (Task::Repetition, 1),
        (Task::Split, 2),
        (Task::Inductive, 3),
        (Task::Deductive, 3),
        (Task::Notes, 4),
    ];
    let mut errors = 0;
    for (n, (task, at)) in cases.into_iter().enumerate().filter(|(n, _)| chosen(*n)) {
        let _ = n;
        let before = if at > 0 { PARAGRAPHS[at - 1] } else { "" };
        let after = PARAGRAPHS.get(at + 1).copied().unwrap_or("");
        let done = polish::polish(&[task], PARAGRAPHS[at], before, after, ask).await;
        match done {
            Ok(p) => eprintln!("{task:?}: text={:?} comment={:?}", p.text, p.comment),
            Err(why) => {
                errors += 1;
                eprintln!("{task:?}: ERROR {why}");
            }
        }
    }
    eprintln!("{errors} of {} tasks failed with {}", cases.len(), model());
    assert!(errors <= 1, "{errors} tasks failed");
}
