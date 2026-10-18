//! Deciding whether a freshly extracted idea is new, or changes an existing one.
//!
//! Ideas are mutable. Saying "landlords are parasites" and later "it's the arrangement,
//! he acts like one in certain circumstances" should not produce two dots: the
//! bubble is **rewritten** to the more nuanced claim and carries both quotes.
//!
//! Two judges decide together. The language model reads one pair at a time and
//! says how the new idea relates to an existing one; a local NLI model scores the
//! pair both ways on the machine. Nothing changes the map on one judge's word —
//! agreement at high confidence is acted on, and anything uncertain goes to a
//! human review queue instead of being guessed at.
//!
//! # The rule that governs everything here
//!
//! **Over-merging is worse than under-merging.** A wrongly merged bubble quietly
//! misrepresents what someone thinks, and they may never notice. A duplicate dot
//! is merely untidy, and it is visible. Every threshold and tie-break below is
//! set accordingly, and a low-confidence verdict always falls back to `Distinct`.

pub mod policy;
pub mod prompt;
pub mod recall;

use serde::{Deserialize, Serialize};

use crate::llm::IdeaExtractor;

/// A comma or a two-word scrap has no claim to repeat or contradict; judging it
/// is how the old engine linked punctuation to a sentence.
pub fn is_fragment(claim: &str) -> bool {
    claim.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).count() < 3
}

/// Bump when the engine changes enough that saved ideas should be re-checked.
pub const ENGINE_VERSION: i64 = 2;

/// Prefix on the reasoning of a `related` relation that records a walk-back,
/// until walk-backs get a relation kind of their own.
pub const WALKBACK_MARK: &str = "Walk-back: ";

/// At most this many pairs go to the language model per new idea.
pub const LLM_PAIRS: usize = 8;

/// NLI-flagged pairs this close are judged even past `LLM_PAIRS`.
pub const NLI_TOPIC_FLOOR: f32 = 0.83;

/// Distinct ideas at least this similar (e5) get a faint link. Above the 99th
/// percentile of random pairs.
pub const RELATED_FLOOR: f32 = 0.87;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// A genuinely new idea.
    Distinct,
    /// The same idea, said again. Attach the evidence, leave the claim alone.
    Duplicate,
    /// A narrower or more nuanced version. Rewrite the claim, keep history.
    Refines,
    /// They cannot both be true. Recorded now, drawn later.
    Contradicts,
    /// A claim softened or partly retracted later: the person was unsure. Both
    /// ideas stay as nodes, linked and marked. Neither replaces the other.
    Walkback,
}

/// One existing idea a new one might relate to.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub idea_id: i64,
    pub claim: String,
    pub similarity: f32,
}

/// What to do with a newly extracted idea.
#[derive(Debug, Clone, PartialEq)]
pub enum Decision {
    /// Insert as a new idea. `related` get faint links, not merges.
    ///
    /// The third element is why the two relate, where a judge said so. A
    /// candidate that was never judged has none — it is a similarity score and
    /// nothing more, and inventing a sentence for it would be worse than
    /// saying nothing.
    New { related: Vec<(i64, f32, Option<String>)> },
    /// Attach evidence to an existing idea; claim unchanged.
    Attach { idea_id: i64, confidence: f32 },
    /// Rewrite an existing idea's claim and attach the evidence.
    Rewrite { idea_id: i64, new_claim: String, confidence: f32 },
    /// Separate idea, but recorded as contradicting an existing one.
    Conflict { idea_id: i64, confidence: f32, reason: Option<String> },
}

impl Default for Decision {
    fn default() -> Self {
        Decision::New { related: Vec::new() }
    }
}

/// One candidate with everything the judges said about it.
#[derive(Debug, Clone)]
pub struct Judged {
    pub candidate: Candidate,
    pub votes: Vec<policy::Vote>,
    pub action: policy::Action,
}

/// Which candidates the language model sees: the `LLM_PAIRS` closest, plus up
/// to 4 more the NLI model flagged (non-distinct vote) and that are close enough
/// to be worth a call. Returns indices into `candidates`.
pub fn pick_for_llm(candidates: &[Candidate], nli: &[Option<policy::Vote>]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..candidates.len()).collect();
    order.sort_by(|&a, &b| candidates[b].similarity.total_cmp(&candidates[a].similarity));

    let mut chosen: Vec<usize> = order.into_iter().take(LLM_PAIRS).collect();

    // Flagged pairs below the cap still get judged when they are close, best first.
    let mut flagged: Vec<usize> = nli
        .iter()
        .enumerate()
        .filter(|(i, vote)| {
            !chosen.contains(i)
                && candidates[*i].similarity >= NLI_TOPIC_FLOOR
                && matches!(vote, Some(v) if policy::class_of(v.verdict) != policy::Class::Distinct)
        })
        .map(|(i, _)| i)
        .collect();
    flagged.sort_by(|&a, &b| candidates[b].similarity.total_cmp(&candidates[a].similarity));
    chosen.extend(flagged.into_iter().take(4));

    chosen
}

/// Judge every picked candidate. `nli[i]` is the NLI vote for `candidates[i]`
/// (`None` when the NLI model is unavailable). Candidates not picked come back
/// with `Action::Nothing` and only their NLI vote.
///
/// Calls run sequentially on purpose: local servers serve one request at a time,
/// and firing eight at once just queues them in a worse place.
pub async fn judge(
    llm: &dyn IdeaExtractor,
    new_claim: &str,
    candidates: &[Candidate],
    nli: &[Option<policy::Vote>],
) -> Vec<Judged> {
    let picked = pick_for_llm(candidates, nli);
    let mut out = Vec::with_capacity(candidates.len());

    for (i, cand) in candidates.iter().enumerate() {
        let nli_vote = nli.get(i).and_then(|v| v.clone());

        if !picked.contains(&i) {
            out.push(Judged {
                candidate: cand.clone(),
                votes: nli_vote.into_iter().collect(),
                action: policy::Action::Nothing,
            });
            continue;
        }

        let mut votes: Vec<policy::Vote> = Vec::new();

        match prompt::judge_pair(llm, &cand.claim, new_claim).await {
            Ok(j) => {
                let first = policy::Vote {
                    judge: policy::Judge::Llm,
                    verdict: j.verdict,
                    confidence: j.confidence,
                    reason: j.reason,
                    merged_claim: j.merged_claim,
                };
                let ask_again = policy::needs_second_opinion(&first, nli_vote.as_ref());
                votes.push(first);

                if ask_again {
                    match prompt::judge_pair(llm, new_claim, &cand.claim).await {
                        Ok(j) => votes.push(policy::Vote {
                            judge: policy::Judge::LlmSwapped,
                            verdict: j.verdict,
                            confidence: j.confidence,
                            reason: j.reason,
                            // Sides are swapped, so "refines" points the wrong way.
                            merged_claim: None,
                        }),
                        Err(e) => tracing::warn!(error = %e, "second opinion failed"),
                    }
                }
            }
            Err(e) => tracing::warn!(error = %e, candidate = cand.idea_id, "pair judgement failed"),
        }

        // The NLI vote joins the tally wherever it exists.
        if let Some(v) = nli_vote.clone() {
            votes.push(v);
        }

        let action = if votes
            .iter()
            .any(|v| matches!(v.judge, policy::Judge::Llm | policy::Judge::LlmSwapped))
        {
            policy::decide_pair(&votes)
        } else if let Some(v) = nli_vote.as_ref() {
            // No LLM vote ever changes the map; NLI alone only raises a review.
            // The local model flags about one random pair in six; alone, it only
            // speaks for pairs already on the same topic.
            if policy::class_of(v.verdict) != policy::Class::Distinct
                && cand.similarity >= NLI_TOPIC_FLOOR
            {
                policy::Action::Review {
                    verdict: v.verdict,
                    confidence: v.confidence,
                    reason: None,
                    merged_claim: None,
                }
            } else {
                policy::Action::Nothing
            }
        } else {
            policy::Action::Nothing
        };

        tracing::debug!(
            candidate = cand.idea_id,
            similarity = cand.similarity,
            ?votes,
            ?action,
            "judged pair"
        );

        out.push(Judged { candidate: cand.clone(), votes, action });
    }

    out
}

/// One proposal for the review queue: `(other idea id, verdict, confidence,
/// reason, merged claim, votes as JSON)`.
pub type ReviewProposal = (i64, Verdict, f32, Option<String>, Option<String>, String);

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub primary: Decision,
    pub contradictions: Vec<(i64, f32, Option<String>)>,
    /// Confirmed walk-backs: `(other idea id, confidence, reason)`. They draw a
    /// marked link and change no idea, so they are never primary.
    pub walkbacks: Vec<(i64, f32, Option<String>)>,
    pub reviews: Vec<ReviewProposal>,
    /// Votes behind the primary merge, as JSON, when there is one.
    pub merge_votes: Option<String>,
}

/// Collapse the per-candidate judgements into one decision for the new idea.
pub fn outcome(judged: &[Judged]) -> Outcome {
    let mut out = Outcome::default();

    // A confident agreement of class Same is the merge; any other is for a person.
    let mut auto_same: Vec<(&Judged, f32)> = Vec::new();
    for j in judged {
        match &j.action {
            policy::Action::Auto { verdict, confidence, reason, .. } => {
                match policy::class_of(*verdict) {
                    policy::Class::Same => auto_same.push((j, *confidence)),
                    policy::Class::Contra => {
                        out.contradictions.push((j.candidate.idea_id, *confidence, reason.clone()))
                    }
                    policy::Class::Walkback => {
                        out.walkbacks.push((j.candidate.idea_id, *confidence, reason.clone()))
                    }
                    policy::Class::Distinct => {}
                }
            }
            policy::Action::Review { verdict, confidence, reason, merged_claim, .. } => {
                out.reviews.push((
                    j.candidate.idea_id,
                    *verdict,
                    *confidence,
                    reason.clone(),
                    merged_claim.clone(),
                    serde_json::to_string(&j.votes).unwrap_or_default(),
                ));
            }
            policy::Action::Nothing => {}
        }
    }

    auto_same.sort_by(|a, b| b.1.total_cmp(&a.1));

    if let Some((best, _)) = auto_same.first() {
        if let policy::Action::Auto { verdict, confidence, merged_claim, .. } = &best.action {
            out.primary = match verdict {
                Verdict::Refines => match merged_claim.as_ref().filter(|c| !c.trim().is_empty()) {
                    Some(claim) => Decision::Rewrite {
                        idea_id: best.candidate.idea_id,
                        new_claim: claim.clone(),
                        confidence: *confidence,
                    },
                    // A rewrite with no replacement text would blank the bubble.
                    None => Decision::Attach {
                        idea_id: best.candidate.idea_id,
                        confidence: *confidence,
                    },
                },
                _ => Decision::Attach { idea_id: best.candidate.idea_id, confidence: *confidence },
            };
            out.merge_votes = Some(serde_json::to_string(&best.votes).unwrap_or_default());
        }

        // A new idea matching a second saved one is for a person to sort out.
        for (j, _) in auto_same.iter().skip(1) {
            if let policy::Action::Auto { verdict, confidence, reason, merged_claim, .. } =
                &j.action
            {
                out.reviews.push((
                    j.candidate.idea_id,
                    *verdict,
                    *confidence,
                    reason.clone(),
                    merged_claim.clone(),
                    serde_json::to_string(&j.votes).unwrap_or_default(),
                ));
            }
        }
    } else {
        let mut related: Vec<&Judged> = judged
            .iter()
            .filter(|j| {
                matches!(j.action, policy::Action::Nothing)
                    && j.candidate.similarity >= RELATED_FLOOR
            })
            .collect();
        related.sort_by(|a, b| b.candidate.similarity.total_cmp(&a.candidate.similarity));

        out.primary = Decision::New {
            related: related
                .into_iter()
                .take(3)
                .map(|j| {
                    let reason = j
                        .votes
                        .iter()
                        .find(|v| v.judge == policy::Judge::Llm)
                        .map(|v| v.reason.trim().to_string())
                        .filter(|r| !r.is_empty());
                    (j.candidate.idea_id, j.candidate.similarity, reason)
                })
                .collect(),
        };
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use async_trait::async_trait;

    use crate::extract::prompt::Extracted;
    use crate::llm::LlmError;

    struct Scripted {
        reply: String,
        calls: AtomicUsize,
    }

    #[async_trait]
    impl IdeaExtractor for Scripted {
        async fn extract(&self, _t: &str, _c: &[String]) -> Result<Extracted, LlmError> {
            unimplemented!()
        }
        async fn judge(&self, _p: &str, _s: serde_json::Value) -> Result<String, LlmError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.reply.clone())
        }
        fn model_id(&self) -> String {
            "test".into()
        }
    }

    fn candidate(id: i64, sim: f32) -> Candidate {
        Candidate { idea_id: id, claim: format!("claim {id}"), similarity: sim }
    }

    fn vote(judge: policy::Judge, verdict: Verdict, confidence: f32) -> policy::Vote {
        policy::Vote { judge, verdict, confidence, reason: String::new(), merged_claim: None }
    }

    fn judged(id: i64, sim: f32, votes: Vec<policy::Vote>, action: policy::Action) -> Judged {
        Judged { candidate: candidate(id, sim), votes, action }
    }

    // ---- is_fragment -----------------------------------------------------

    #[test]
    fn short_scraps_are_fragments() {
        assert!(is_fragment(","));
        assert!(is_fragment("two words"));
        assert!(!is_fragment("Taxes are theft."));
    }

    // ---- pick_for_llm ----------------------------------------------------

    #[test]
    fn picks_the_closest_eight() {
        let cands: Vec<Candidate> = (0..12).map(|i| candidate(i, 0.9 - i as f32 * 0.01)).collect();
        let nli = vec![None; cands.len()];
        let picked = pick_for_llm(&cands, &nli);
        assert_eq!(picked, vec![0, 1, 2, 3, 4, 5, 6, 7]);
    }

    #[test]
    fn a_flagged_close_pair_is_judged_past_the_cap() {
        let mut cands: Vec<Candidate> = (0..8).map(|i| candidate(i, 0.9)).collect();
        cands.push(candidate(8, 0.86)); // flagged, close enough
        cands.push(candidate(9, 0.86)); // no flag
        cands.push(candidate(10, 0.80)); // flagged but too far
        cands.push(candidate(11, 0.88)); // close, but NLI called it distinct
        let mut nli = vec![None; cands.len()];
        nli[8] = Some(vote(policy::Judge::Nli, Verdict::Duplicate, 0.9));
        nli[10] = Some(vote(policy::Judge::Nli, Verdict::Contradicts, 0.9));
        nli[11] = Some(vote(policy::Judge::Nli, Verdict::Distinct, 0.9));

        let picked = pick_for_llm(&cands, &nli);
        assert!(picked.contains(&8), "flagged close pair missing: {picked:?}");
        assert!(!picked.contains(&9), "unflagged pair should wait: {picked:?}");
        assert!(!picked.contains(&10), "flagged but too far: {picked:?}");
        assert!(!picked.contains(&11), "distinct flag is not a reason: {picked:?}");
    }

    // ---- judge -----------------------------------------------------------

    #[tokio::test]
    async fn a_confirmed_duplicate_needs_only_one_call() {
        let llm = Scripted {
            reply: r#"{"verdict":"duplicate","confidence":0.9,"reason":"same thought"}"#.into(),
            calls: AtomicUsize::new(0),
        };
        let cands = vec![candidate(1, 0.9)];
        let nli = vec![Some(vote(policy::Judge::Nli, Verdict::Duplicate, 0.9))];

        let judged = judge(&llm, "new claim", &cands, &nli).await;
        assert_eq!(judged.len(), 1);
        assert!(
            matches!(judged[0].action, policy::Action::Auto { verdict: Verdict::Duplicate, .. }),
            "expected an auto duplicate, got {:?}",
            judged[0].action
        );
        assert_eq!(llm.calls.load(Ordering::SeqCst), 1, "agreement should skip the second call");
    }

    #[tokio::test]
    async fn no_llm_vote_means_no_auto() {
        let llm = Scripted { reply: "not json".into(), calls: AtomicUsize::new(0) };
        let cands = vec![candidate(1, 0.9)];
        let nli = vec![Some(vote(policy::Judge::Nli, Verdict::Duplicate, 0.9))];

        let judged = judge(&llm, "new claim", &cands, &nli).await;
        assert!(matches!(judged[0].action, policy::Action::Review { .. }));
    }

    // ---- outcome ---------------------------------------------------------

    #[test]
    fn one_auto_merge_becomes_the_primary() {
        let votes = vec![
            vote(policy::Judge::Llm, Verdict::Refines, 0.9),
            vote(policy::Judge::Nli, Verdict::Refines, 0.9),
        ];
        let j = judged(
            1,
            0.9,
            votes,
            policy::Action::Auto {
                verdict: Verdict::Duplicate,
                confidence: 0.9,
                reason: Some("same".into()),
                merged_claim: None,
            },
        );
        let out = outcome(&[j]);
        assert_eq!(out.primary, Decision::Attach { idea_id: 1, confidence: 0.9 });
        assert!(out.merge_votes.is_some());
        assert!(out.reviews.is_empty());
    }

    #[test]
    fn an_auto_refine_with_a_claim_rewrites() {
        let j = judged(
            2,
            0.9,
            vec![],
            policy::Action::Auto {
                verdict: Verdict::Refines,
                confidence: 0.85,
                reason: None,
                merged_claim: Some("the more developed view".into()),
            },
        );
        let out = outcome(&[j]);
        assert_eq!(
            out.primary,
            Decision::Rewrite {
                idea_id: 2,
                new_claim: "the more developed view".into(),
                confidence: 0.85
            }
        );
    }

    #[test]
    fn a_second_auto_merge_is_for_a_person() {
        let first = judged(
            1,
            0.9,
            vec![],
            policy::Action::Auto {
                verdict: Verdict::Duplicate,
                confidence: 0.9,
                reason: None,
                merged_claim: None,
            },
        );
        let second = judged(
            2,
            0.9,
            vec![],
            policy::Action::Auto {
                verdict: Verdict::Duplicate,
                confidence: 0.8,
                reason: Some("also same".into()),
                merged_claim: None,
            },
        );
        let out = outcome(&[first, second]);
        assert_eq!(out.primary, Decision::Attach { idea_id: 1, confidence: 0.9 });
        assert_eq!(out.reviews.len(), 1);
        assert_eq!(out.reviews[0].0, 2);
    }

    #[test]
    fn an_auto_contradiction_is_recorded() {
        let j = judged(
            3,
            0.9,
            vec![],
            policy::Action::Auto {
                verdict: Verdict::Contradicts,
                confidence: 0.9,
                reason: Some("they clash".into()),
                merged_claim: None,
            },
        );
        let out = outcome(&[j]);
        assert_eq!(out.contradictions, vec![(3, 0.9, Some("they clash".into()))]);
        assert_eq!(out.primary, Decision::New { related: vec![] });
    }

    #[test]
    fn an_auto_walkback_only_lands_in_walkbacks() {
        let j = judged(
            5,
            0.9,
            vec![],
            policy::Action::Auto {
                verdict: Verdict::Walkback,
                confidence: 0.9,
                reason: Some("softened it".into()),
                merged_claim: None,
            },
        );
        let out = outcome(&[j]);
        assert_eq!(out.walkbacks, vec![(5, 0.9, Some("softened it".into()))]);
        assert!(out.contradictions.is_empty());
        assert!(out.reviews.is_empty());
        assert_eq!(out.primary, Decision::New { related: vec![] });
    }

    #[test]
    fn a_review_goes_to_the_queue() {
        let j = judged(
            4,
            0.9,
            vec![vote(policy::Judge::Llm, Verdict::Duplicate, 0.5)],
            policy::Action::Review {
                verdict: Verdict::Duplicate,
                confidence: 0.5,
                reason: Some("maybe".into()),
                merged_claim: None,
            },
        );
        let out = outcome(&[j]);
        assert_eq!(out.reviews.len(), 1);
        assert_eq!(out.reviews[0].0, 4);
        assert!(out.reviews[0].5.contains("llm"), "votes JSON missing: {}", out.reviews[0].5);
    }

    #[test]
    fn no_merge_leaves_a_new_idea_with_links() {
        let close = judged(
            1,
            0.9,
            vec![vote(policy::Judge::Llm, Verdict::Distinct, 0.9)],
            policy::Action::Nothing,
        );
        let far = judged(2, 0.5, vec![], policy::Action::Nothing);
        let out = outcome(&[close, far]);
        assert_eq!(out.primary, Decision::New { related: vec![(1, 0.9, None)] });
    }

    #[test]
    fn a_nothing_candidate_can_carry_its_reason() {
        let mut v = vote(policy::Judge::Llm, Verdict::Distinct, 0.9);
        v.reason = "both are about latency".into();
        let j = judged(1, 0.88, vec![v], policy::Action::Nothing);
        let out = outcome(&[j]);
        assert_eq!(
            out.primary,
            Decision::New { related: vec![(1, 0.88, Some("both are about latency".into()))] }
        );
    }
}
