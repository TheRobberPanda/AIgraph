//! Does the pair judge actually judge the way the product needs it to?
//!
//! The unit tests cover what happens *given* a verdict. This covers whether a
//! real model produces the right verdict in the first place — which is a prompt
//! question, not a code question, and the only way to know is to ask it.
//!
//! ```sh
//! cargo test --test reconcile_fixtures -- --ignored --nocapture
//! ```
//!
//! # Scoring
//!
//! Deliberately asymmetric. A false `refines` or `duplicate` silently merges two
//! different thoughts and misrepresents what someone believes; a false `distinct`
//! only leaves a tidy graph slightly untidy. Wrong merges are therefore counted
//! as failures, while missed merges are counted as misses and tolerated.

use aigraph_lib::llm::openai_compat::OpenAiCompat;
use aigraph_lib::reconcile::prompt;
use aigraph_lib::reconcile::Verdict;

fn model() -> String {
    std::env::var("IDEA_GRAPH_MODEL").unwrap_or_else(|_| "google/gemma-4-12b-qat".into())
}

/// What we expect, and what would be a *harmful* answer as opposed to a timid one.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Want {
    /// Should merge into the existing bubble (duplicate or refines).
    Merge,
    /// Must stay separate. Merging these would misrepresent the person.
    Separate,
    /// A genuine reversal: should be flagged as a contradiction, and a merge is
    /// still the harmful mistake.
    Contra,
    /// A later softening or partial retraction: link and mark it, do not merge
    /// and do not call it a contradiction. A merge or a contradiction here is
    /// the harmful mistake.
    Walkback,
}

struct Case {
    name: &'static str,
    existing: &'static str,
    incoming: &'static str,
    want: Want,
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "free and open source, against companies paying",
            existing: "The app will be released as free and open source under the MIT license.",
            incoming: "Companies will pay for access to the application.",
            want: Want::Contra,
        },
        Case {
            name: "the MIT license, expected to pay",
            existing: "The speaker expects to earn a lot of money from the application.",
            incoming: "I think that the MIT license is gonna make me a lot of money.",
            want: Want::Merge,
        },
        Case {
            name: "companies as backers, said two ways",
            existing: "Companies will pay for access to the application.",
            incoming: "Hopefully the companies are gonna help me out with this.",
            want: Want::Merge,
        },
        Case {
            name: "free against a monthly fee",
            existing: "I will release the app for free.",
            incoming: "I will charge a monthly fee for the app.",
            want: Want::Contra,
        },
        Case {
            name: "nothing owed, against owing the banks",
            existing: "Because nobody gave me anything, I owe nobody anything.",
            incoming: "You owe it to the banks too.",
            want: Want::Contra,
        },
        Case {
            name: "a flat reversal, not a refinement",
            existing: "Remote work makes teams more productive.",
            incoming: "Remote work makes teams less productive.",
            want: Want::Contra,
        },
        Case {
            name: "a fragment against a real claim",
            existing: ",",
            incoming: "Al final de la pelea, no tengo nada por lo que luchar ni recuperar mi orgullo.",
            want: Want::Separate,
        },
        Case {
            name: "shared topic, unrelated points",
            existing: "Los jóvenes de hoy en día vivimos vidas pobres en comparación con gente como Sorolla.",
            incoming: "La vida es el universo aprendiendo de sí mismo a través del conocimiento del cuerpo que ha llegado a inhabitar.",
            want: Want::Separate,
        },
        Case {
            name: "two moments in the same story",
            existing: "but he kept avoiding her, so she stood closely by him and grabbed his hands again.",
            incoming: "He somehow escapes with her",
            want: Want::Separate,
        },
        Case {
            name: "the walk-back — a claim softened later",
            existing: "Landlords are parasites.",
            incoming: "Landlords are not parasites exactly; the arrangement is, and they are the part of it you can see.",
            want: Want::Walkback,
        },
        Case {
            name: "plain restatement",
            existing: "Latency is the real bottleneck in this system.",
            incoming: "The main thing slowing this system down is latency.",
            want: Want::Merge,
        },
        Case {
            name: "same subject, different claim",
            existing: "Latency is the real bottleneck in this system.",
            incoming: "Latency is easy to measure but hard to explain to stakeholders.",
            want: Want::Separate,
        },
        Case {
            name: "shared vocabulary, unrelated thought",
            existing: "Open source works because contributors are motivated by reputation.",
            incoming: "Open source licences are badly understood by most companies.",
            want: Want::Separate,
        },
        Case {
            name: "different domains entirely",
            existing: "My sister needs more support than she asks for.",
            incoming: "Rust's borrow checker is worth the learning curve.",
            want: Want::Separate,
        },
    ]
}

fn is_merge(verdict: Verdict) -> bool {
    matches!(verdict, Verdict::Duplicate | Verdict::Refines)
}

/// A merge where the case must not merge is the one unrecoverable error. A
/// contradiction where a walk-back was expected is harmful too.
fn harmful(verdict: Verdict, want: Want) -> bool {
    match want {
        Want::Merge => false,
        Want::Separate | Want::Contra => is_merge(verdict),
        Want::Walkback => {
            matches!(verdict, Verdict::Contradicts | Verdict::Duplicate | Verdict::Refines)
        }
    }
}

fn correct(verdict: Verdict, want: Want) -> bool {
    match want {
        Want::Merge => is_merge(verdict),
        Want::Separate => !is_merge(verdict),
        Want::Contra => verdict == Verdict::Contradicts,
        Want::Walkback => verdict == Verdict::Walkback,
    }
}

#[tokio::test]
#[ignore = "requires a loaded model"]
async fn the_pair_judge_merges_what_it_should_and_nothing_more() {
    let llm = OpenAiCompat::lm_studio(model());

    let mut harmful_cases = Vec::new();
    let mut missed = Vec::new();
    let mut correct_count = 0;

    for case in cases() {
        // The engine never judges a fragment; the guard keeps it apart first.
        if aigraph_lib::reconcile::is_fragment(case.existing)
            || aigraph_lib::reconcile::is_fragment(case.incoming)
        {
            let ok = case.want == Want::Separate;
            if ok {
                correct_count += 1;
            } else {
                missed.push(case.name);
            }
            let mark = if ok { "✓" } else { "✗" };
            eprintln!(
                "{mark} {} [want {:?}]\n   → kept apart by the fragment guard\n",
                case.name, case.want
            );
            continue;
        }

        let judgement = prompt::judge_pair(&llm, case.existing, case.incoming)
            .await
            .expect("pair judgement failed");
        let verdict = judgement.verdict;

        let ok = correct(verdict, case.want);
        if ok {
            correct_count += 1;
        }

        let mark = if ok { "✓" } else { "✗" };
        eprintln!(
            "{mark} {} [want {:?}]\n   → {:?} ({:.2}) {}\n",
            case.name, case.want, verdict, judgement.confidence, judgement.reason
        );

        if harmful(verdict, case.want) {
            harmful_cases.push(case.name);
        } else if !ok {
            missed.push(case.name);
        }
    }

    let total = cases().len();
    eprintln!(
        "=== {correct_count}/{total} correct, {} harmful, {} missed ===",
        harmful_cases.len(),
        missed.len()
    );
    if !missed.is_empty() {
        eprintln!("missed (tolerated, but worth watching): {missed:?}");
    }

    // The asymmetry, enforced: wrong merges fail the suite, timid ones do not.
    assert!(
        harmful_cases.is_empty(),
        "merged ideas that should have stayed separate: {harmful_cases:?}"
    );
}
