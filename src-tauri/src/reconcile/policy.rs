//! The voting rules: pure, no I/O, no model calls.
//!
//! Two judges, and neither acts alone. An LLM vote from one direction is an
//! opinion, not a decision: it changes the map only when the NLI model agrees
//! and it is sure, and everything else uncertain goes to a person.

use serde::Serialize;

use crate::embed::nli::NliScores;

use super::Verdict;

/// An LLM vote must be at least this sure to act on.
pub const AUTO_CONFIDENCE: f32 = 0.75;
pub const NLI_ENTAIL: f32 = 0.8;
pub const NLI_CONTRA: f32 = 0.8;
/// Below this, an LLM's lone non-distinct vote is noise, not a review.
pub const REVIEW_FLOOR: f32 = 0.4;

/// What a verdict means for the map, independent of who gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Class {
    Same,
    Contra,
    /// A later softening or partial retraction. Links the two ideas, changes
    /// neither. Only the language model ever gives this verdict.
    Walkback,
    Distinct,
}

pub fn class_of(v: Verdict) -> Class {
    match v {
        Verdict::Duplicate | Verdict::Refines => Class::Same,
        Verdict::Contradicts => Class::Contra,
        Verdict::Walkback => Class::Walkback,
        Verdict::Distinct => Class::Distinct,
    }
}

/// For tallying, a walk-back below the auto bar is only noise: count it as a
/// distinct vote rather than a verdict of its own.
fn tally_class(v: &Vote) -> Class {
    if v.verdict == Verdict::Walkback && v.confidence < AUTO_CONFIDENCE {
        Class::Distinct
    } else {
        class_of(v.verdict)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Judge {
    Llm,
    LlmSwapped,
    Nli,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Vote {
    pub judge: Judge,
    pub verdict: Verdict,
    pub confidence: f32,
    pub reason: String,
    pub merged_claim: Option<String>,
}

/// The NLI model's vote for (existing -> new) and (new -> existing) scores.
pub fn nli_vote(existing_to_new: NliScores, new_to_existing: NliScores) -> Vote {
    let contra = existing_to_new.contra.max(new_to_existing.contra);
    let e1 = existing_to_new.entail;
    let e2 = new_to_existing.entail;

    let (verdict, confidence) = if contra >= NLI_CONTRA && e1.max(e2) < 0.5 {
        (Verdict::Contradicts, contra)
    } else if e1 >= NLI_ENTAIL && e2 >= NLI_ENTAIL {
        (Verdict::Duplicate, e1.min(e2))
    } else if e1 >= NLI_ENTAIL || e2 >= NLI_ENTAIL {
        (Verdict::Refines, e1.max(e2))
    } else {
        (Verdict::Distinct, existing_to_new.neutral.max(new_to_existing.neutral))
    };

    Vote { judge: Judge::Nli, verdict, confidence, reason: String::new(), merged_claim: None }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Nothing,
    Auto {
        verdict: Verdict,
        confidence: f32,
        reason: Option<String>,
        merged_claim: Option<String>,
    },
    Review {
        verdict: Verdict,
        confidence: f32,
        reason: Option<String>,
        merged_claim: Option<String>,
    },
}

/// After the first LLM vote and the NLI vote: is a second LLM opinion needed?
///
/// Only agreement at confidence skips it, and two distinct votes are agreement
/// too — there is nothing to second-guess.
pub fn needs_second_opinion(llm: &Vote, nli: Option<&Vote>) -> bool {
    // A sure walk-back draws only a marked link and changes no idea, so no
    // second judge is needed.
    if llm.verdict == Verdict::Walkback && llm.confidence >= AUTO_CONFIDENCE {
        return false;
    }
    let llm_class = tally_class(llm);
    match nli {
        None => llm_class != Class::Distinct,
        Some(nli) => {
            let nli_class = tally_class(nli);
            let both_distinct = llm_class == Class::Distinct && nli_class == Class::Distinct;
            let settled = llm_class == nli_class && llm.confidence >= AUTO_CONFIDENCE;
            !(both_distinct || settled)
        }
    }
}

/// Turn one vote into an action, with the one verdict that must never blank a
/// bubble: a `refines` without replacement text is really an attach.
fn settle(vote: &Vote, auto: bool) -> Action {
    let mut verdict = vote.verdict;
    if verdict == Verdict::Refines {
        let usable = vote.merged_claim.as_deref().is_some_and(|c| !c.trim().is_empty());
        if !usable {
            verdict = Verdict::Duplicate;
        }
    }
    let merged_claim = if verdict == Verdict::Duplicate {
        None
    } else {
        vote.merged_claim.as_ref().map(|c| c.trim().to_string()).filter(|c| !c.is_empty())
    };
    let reason = {
        let r = vote.reason.trim();
        (!r.is_empty()).then(|| r.to_string())
    };

    if auto {
        Action::Auto { verdict, confidence: vote.confidence, reason, merged_claim }
    } else {
        Action::Review { verdict, confidence: vote.confidence, reason, merged_claim }
    }
}

/// A class held by at least two votes. With three votes at most, two classes
/// cannot both clear the bar.
fn majority_class(votes: &[Vote]) -> Option<Class> {
    let count = |c: Class| votes.iter().filter(|v| tally_class(v) == c).count();
    let same = count(Class::Same);
    let contra = count(Class::Contra);
    let distinct = count(Class::Distinct);
    if same >= 2 {
        Some(Class::Same)
    } else if contra >= 2 {
        Some(Class::Contra)
    } else if distinct >= 2 {
        Some(Class::Distinct)
    } else {
        None
    }
}

/// Decide what the collected votes mean for one pair.
pub fn decide_pair(votes: &[Vote]) -> Action {
    let llm_votes: Vec<&Vote> =
        votes.iter().filter(|v| matches!(v.judge, Judge::Llm | Judge::LlmSwapped)).collect();
    let nli = votes.iter().find(|v| v.judge == Judge::Nli);

    // A sure walk-back is taken at once: it only draws a marked link and
    // changes no idea, so it needs no second judge and outranks a majority.
    if let Some(best) = llm_votes
        .iter()
        .copied()
        .filter(|v| v.verdict == Verdict::Walkback && v.confidence >= AUTO_CONFIDENCE)
        .max_by(|a, b| a.confidence.total_cmp(&b.confidence))
    {
        let reason = {
            let r = best.reason.trim();
            (!r.is_empty()).then(|| r.to_string())
        };
        return Action::Auto {
            verdict: Verdict::Walkback,
            confidence: best.confidence,
            reason,
            merged_claim: None,
        };
    }

    match majority_class(votes) {
        Some(Class::Distinct) => Action::Nothing,
        Some(class) => {
            let best = llm_votes
                .iter()
                .copied()
                .filter(|v| class_of(v.verdict) == class)
                .max_by(|a, b| a.confidence.total_cmp(&b.confidence));
            match best {
                // Two judges agree and the LLM is sure: act.
                Some(best)
                    if nli.is_some_and(|n| class_of(n.verdict) == class)
                        && best.confidence >= AUTO_CONFIDENCE =>
                {
                    settle(best, true)
                }
                // The majority exists but no second judge confirmed it: a person looks.
                Some(best) => settle(best, false),
                None => Action::Nothing,
            }
        }
        None => {
            // All three disagree, or a single LLM vote: nothing is certain.
            let best = llm_votes
                .iter()
                .copied()
                .filter(|v| tally_class(v) != Class::Distinct && v.confidence >= REVIEW_FLOOR)
                .max_by(|a, b| a.confidence.total_cmp(&b.confidence));
            best.map_or(Action::Nothing, |b| settle(b, false))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vote(judge: Judge, verdict: Verdict, confidence: f32) -> Vote {
        Vote { judge, verdict, confidence, reason: String::new(), merged_claim: None }
    }

    #[test]
    fn agree_and_sure_autos() {
        let votes =
            [vote(Judge::Llm, Verdict::Duplicate, 0.9), vote(Judge::Nli, Verdict::Duplicate, 0.9)];
        assert!(matches!(decide_pair(&votes), Action::Auto { verdict: Verdict::Duplicate, .. }));
    }

    #[test]
    fn agree_but_unsure_reviews() {
        let votes =
            [vote(Judge::Llm, Verdict::Duplicate, 0.6), vote(Judge::Nli, Verdict::Duplicate, 0.9)];
        assert!(matches!(decide_pair(&votes), Action::Review { .. }));
    }

    #[test]
    fn nli_never_agreed_so_no_auto() {
        // Both LLM directions say same, but NLI says distinct: a person sorts it.
        let votes = [
            vote(Judge::Llm, Verdict::Duplicate, 0.9),
            vote(Judge::LlmSwapped, Verdict::Duplicate, 0.9),
            vote(Judge::Nli, Verdict::Distinct, 0.9),
        ];
        assert!(matches!(decide_pair(&votes), Action::Review { .. }));
    }

    #[test]
    fn nli_alone_is_noise() {
        // The NLI flags 17% of random pairs; without an LLM saying contra, ignore it.
        let votes = [
            vote(Judge::Llm, Verdict::Distinct, 0.9),
            vote(Judge::LlmSwapped, Verdict::Distinct, 0.9),
            vote(Judge::Nli, Verdict::Contradicts, 0.95),
        ];
        assert_eq!(decide_pair(&votes), Action::Nothing);
    }

    #[test]
    fn llm_says_contra_but_nli_disagrees_reviews() {
        let votes = [
            vote(Judge::Llm, Verdict::Contradicts, 0.9),
            vote(Judge::LlmSwapped, Verdict::Contradicts, 0.8),
            vote(Judge::Nli, Verdict::Distinct, 0.9),
        ];
        assert!(matches!(
            decide_pair(&votes),
            Action::Review { verdict: Verdict::Contradicts, .. }
        ));
    }

    #[test]
    fn llm_and_nli_both_contradict_autos() {
        let votes = [
            vote(Judge::Llm, Verdict::Contradicts, 0.9),
            vote(Judge::Nli, Verdict::Contradicts, 0.9),
        ];
        assert!(matches!(decide_pair(&votes), Action::Auto { verdict: Verdict::Contradicts, .. }));
    }

    #[test]
    fn refines_without_a_merged_claim_becomes_duplicate() {
        let votes =
            [vote(Judge::Llm, Verdict::Refines, 0.9), vote(Judge::Nli, Verdict::Duplicate, 0.9)];
        assert!(matches!(
            decide_pair(&votes),
            Action::Auto { verdict: Verdict::Duplicate, merged_claim: None, .. }
        ));
    }

    #[test]
    fn no_nli_and_one_confident_duplicate_reviews() {
        let votes = [vote(Judge::Llm, Verdict::Duplicate, 0.9)];
        assert!(matches!(decide_pair(&votes), Action::Review { .. }));
    }

    #[test]
    fn no_nli_and_a_distinct_vote_is_nothing() {
        let votes = [vote(Judge::Llm, Verdict::Distinct, 0.9)];
        assert_eq!(decide_pair(&votes), Action::Nothing);
    }

    #[test]
    fn both_judges_same_and_sure_keeps_the_llm_verdict() {
        // NLI can only say entailment, so it refines; the LLM's duplicate wins.
        let votes =
            [vote(Judge::Llm, Verdict::Duplicate, 0.9), vote(Judge::Nli, Verdict::Refines, 0.9)];
        assert!(matches!(decide_pair(&votes), Action::Auto { verdict: Verdict::Duplicate, .. }));
    }

    #[test]
    fn a_lone_unconfident_llm_vote_is_noise() {
        let votes = [vote(Judge::Llm, Verdict::Duplicate, 0.2)];
        assert_eq!(decide_pair(&votes), Action::Nothing);
    }

    #[test]
    fn a_sure_walkback_autos_alone() {
        let votes = [vote(Judge::Llm, Verdict::Walkback, 0.9)];
        assert!(matches!(decide_pair(&votes), Action::Auto { verdict: Verdict::Walkback, .. }));
    }

    #[test]
    fn an_unsure_walkback_does_not_beat_a_contradiction() {
        let votes = [
            vote(Judge::Llm, Verdict::Walkback, 0.6),
            vote(Judge::LlmSwapped, Verdict::Contradicts, 0.9),
            vote(Judge::Nli, Verdict::Contradicts, 0.9),
        ];
        assert!(matches!(decide_pair(&votes), Action::Auto { verdict: Verdict::Contradicts, .. }));
    }

    #[test]
    fn a_sure_walkback_beats_a_contradicts_majority() {
        let sure = [
            vote(Judge::Llm, Verdict::Walkback, 0.9),
            vote(Judge::LlmSwapped, Verdict::Contradicts, 0.9),
            vote(Judge::Nli, Verdict::Contradicts, 0.9),
        ];
        assert!(matches!(decide_pair(&sure), Action::Auto { verdict: Verdict::Walkback, .. }));

        let unsure = [
            vote(Judge::Llm, Verdict::Walkback, 0.7),
            vote(Judge::LlmSwapped, Verdict::Contradicts, 0.9),
            vote(Judge::Nli, Verdict::Contradicts, 0.9),
        ];
        assert!(matches!(decide_pair(&unsure), Action::Auto { verdict: Verdict::Contradicts, .. }));
    }

    #[test]
    fn a_sure_walkback_needs_no_second_opinion() {
        let walkback = vote(Judge::Llm, Verdict::Walkback, 0.9);
        assert!(!needs_second_opinion(&walkback, None));
    }

    #[test]
    fn needs_second_opinion_only_when_something_is_unsettled() {
        let distinct = vote(Judge::Llm, Verdict::Distinct, 0.2);
        let sure = vote(Judge::Llm, Verdict::Duplicate, 0.9);
        let nli_same = vote(Judge::Nli, Verdict::Duplicate, 0.9);
        let nli_distinct = vote(Judge::Nli, Verdict::Distinct, 0.9);

        assert!(!needs_second_opinion(&distinct, None));
        assert!(needs_second_opinion(&sure, None));
        assert!(!needs_second_opinion(&distinct, Some(&nli_distinct)));
        assert!(!needs_second_opinion(&sure, Some(&nli_same)));
        assert!(needs_second_opinion(&sure, Some(&nli_distinct)));
    }

    #[test]
    fn nli_scores_become_a_vote() {
        let both_way = NliScores { entail: 0.9, neutral: 0.05, contra: 0.05 };
        let v = nli_vote(both_way, both_way);
        assert_eq!(v.verdict, Verdict::Duplicate);
        assert_eq!(v.judge, Judge::Nli);

        let clash = NliScores { entail: 0.05, neutral: 0.1, contra: 0.85 };
        let v = nli_vote(clash, NliScores::default());
        assert_eq!(v.verdict, Verdict::Contradicts);
        assert!((v.confidence - 0.85).abs() < 1e-6);

        let quiet = NliScores { entail: 0.1, neutral: 0.8, contra: 0.1 };
        let v = nli_vote(quiet, quiet);
        assert_eq!(v.verdict, Verdict::Distinct);
    }
}
