//! Asking the model to judge one pair of claims.

use serde::Deserialize;

use super::Verdict;
use crate::llm::{IdeaExtractor, LlmError};

#[derive(Debug, Clone, Deserialize)]
pub struct PairJudgement {
    #[serde(default)]
    pub subject_a: String,
    #[serde(default)]
    pub stance_a: String,
    #[serde(default)]
    pub subject_b: String,
    #[serde(default)]
    pub stance_b: String,
    pub verdict: Verdict,
    #[serde(default)]
    pub confidence: f32,
    #[serde(default)]
    pub merged_claim: Option<String>,
    #[serde(default)]
    pub reason: String,
}

pub fn json_schema() -> serde_json::Value {
    serde_json::json!({
        "type": "object",
        "required": [
            "subject_a", "stance_a", "subject_b", "stance_b",
            "verdict", "confidence", "reason"
        ],
        "properties": {
            "subject_a": { "type": "string" },
            "stance_a": { "type": "string" },
            "subject_b": { "type": "string" },
            "stance_b": { "type": "string" },
            "verdict": {
                "type": "string",
                "enum": ["distinct", "duplicate", "refines", "contradicts", "walkback"]
            },
            "confidence": { "type": "number" },
            "merged_claim": { "type": "string" },
            "reason": { "type": "string" }
        }
    })
}

/// `recorded` is side A, `new` is side B.
pub fn build(recorded: &str, new: &str) -> String {
    format!(
        r#"Two ideas from someone's recorded conversations. Decide how the NEW one relates to the RECORDED one.

RECORDED: {recorded}
NEW: {new}

First, for each, write its subject (what it is about, two to six words) and its stance (what it says about that subject, one short phrase). Ignore who says it and how: "I think X", "the speaker believes X" and "X" are the same claim. Ignore hedges, filler and tense ("gonna", "hopefully", "will").

Then pick one verdict:
- "duplicate": same subject, same stance. Said again in other words, maybe more casually or from another angle, but a reader would call it the same idea. Nothing important is added or lost.
- "refines": same subject and the same underlying stance, but NEW is narrower, more precise or qualified and does not retract anything ("Taxes are theft" then "Taxes are theft when they fund what I never agreed to"). Also give "merged_claim": one sentence stating the more developed view, in the language and wording style of RECORDED.
- "walkback": NEW softens, qualifies or partly retracts what RECORDED asserted, because the person has thought again or is unsure ("X", then "not X exactly" / "I am not so sure about X"). Both were really said; neither replaces the other. This is not a contradiction.
- "contradicts": same subject, and the two stances cannot both be held by one person at the same time: one asserts what the other denies, or they commit to incompatible plans ("release it for free" against "charge a monthly fee"). A change of mind counts. A softening or partial retraction is a walkback, not a contradiction. Different subjects never contradict. Two events in a story do not contradict. A fragment with no claim never contradicts anything.
- "distinct": anything else: a different subject, or the same subject with a different point that can sit alongside it.

"confidence": 0 to 1, how sure you are of the verdict.
"reason": ten to twenty words naming what is shared or what collides. Do not write "the user" or "the speaker".

Both mistakes are costly. Calling two different ideas the same hides one of them; missing a real repeat or contradiction leaves the map wrong. Judge on meaning, not on shared words.

Return only JSON: {{"subject_a": "...", "stance_a": "...", "subject_b": "...", "stance_b": "...", "verdict": "...", "confidence": 0.0, "merged_claim": "...", "reason": "..."}}"#
    )
}

/// Clamp confidence into range, so a model that says 1.5 cannot outvote the rules.
fn clamp(mut j: PairJudgement) -> PairJudgement {
    j.confidence = j.confidence.clamp(0.0, 1.0);
    j
}

pub fn parse(raw: &str) -> Result<PairJudgement, LlmError> {
    let text = raw.trim();
    if let Ok(j) = serde_json::from_str::<PairJudgement>(text) {
        return Ok(clamp(j));
    }
    // Same leniency as extraction: salvage the object from chatty wrappers.
    if let (Some(s), Some(e)) = (text.find('{'), text.rfind('}')) {
        if e > s {
            if let Ok(j) = serde_json::from_str::<PairJudgement>(&text[s..=e]) {
                return Ok(clamp(j));
            }
        }
    }
    Err(LlmError::BadOutput(text.chars().take(300).collect()))
}

/// Ask the model. Reuses [`IdeaExtractor`] because it is the same shape of call
/// — a structured, reasoning-free JSON task against archived text — and because
/// it must stay just as isolated from the user's chat context.
pub async fn judge_pair(
    llm: &dyn IdeaExtractor,
    recorded: &str,
    new: &str,
) -> Result<PairJudgement, LlmError> {
    let raw = llm.judge(&build(recorded, new), json_schema()).await?;
    parse(&raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_an_exact_object() {
        let out = parse(
            r#"{"subject_a":"latency","stance_a":"is the bottleneck",
                "subject_b":"latency","stance_b":"is the bottleneck",
                "verdict":"duplicate","confidence":0.9,
                "merged_claim":null,"reason":"both name latency as the bottleneck"}"#,
        )
        .unwrap();
        assert_eq!(out.verdict, Verdict::Duplicate);
        assert_eq!(out.subject_a, "latency");
        assert_eq!(out.confidence, 0.9);
    }

    #[test]
    fn salvages_from_a_chatty_wrapper() {
        let out =
            parse("Sure!\n```json\n{\"verdict\":\"distinct\",\"confidence\":0.2}\n```").unwrap();
        assert_eq!(out.verdict, Verdict::Distinct);
        assert!(out.subject_a.is_empty());
    }

    #[test]
    fn confidence_clamps() {
        let high = parse(r#"{"verdict":"duplicate","confidence":1.5}"#).unwrap();
        let low = parse(r#"{"verdict":"duplicate","confidence":-0.2}"#).unwrap();
        assert_eq!(high.confidence, 1.0);
        assert_eq!(low.confidence, 0.0);
    }

    #[test]
    fn build_carries_both_claims() {
        let p = build("latency is the problem", "the bottleneck is latency");
        assert!(p.contains("latency is the problem"));
        assert!(p.contains("the bottleneck is latency"));
        assert!(p.contains("\"subject_a\""), "the JSON contract should be shown");
    }
}
