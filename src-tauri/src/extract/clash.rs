//! Saying why two ideas cannot both stand, at the length settling them needs.
//!
//! Reconciliation keeps a one-line reason with every contradiction it judges,
//! which is enough for a hover and not enough to decide anything by. The
//! settling view asks for this longer account once and keeps it. It names the
//! conflict and nothing else: it does not say which side is right, and it
//! does not offer a way out. That is the person's to write.

use crate::llm::{IdeaExtractor, LlmError};

/// One side of the clash: the claim, and the words it was taken from.
pub struct Side<'a> {
    pub claim: &'a str,
    pub said: Option<&'a str>,
}

pub fn build(a: &Side, b: &Side, noted: Option<&str>) -> String {
    let style =
        format!("{}{}", crate::extract::style::RULES, crate::settings::language_instruction());
    let side = |s: &Side| match s.said {
        Some(said) => format!("  {}\n  Said as: {said}", s.claim),
        None => format!("  {}", s.claim),
    };
    let noted = noted
        .map(|n| format!("\nWHEN THE LINK WAS DRAWN, THE REASON GIVEN WAS:\n  {n}\n"))
        .unwrap_or_default();
    format!(
        r#"Two ideas someone recorded were judged unable to both be true. Explain why, so they can decide what to do about it.

FIRST IDEA:
{first}

SECOND IDEA:
{second}
{noted}
Return JSON: {{"reasoning": "..."}}

- `reasoning` is one or two short, plain sentences, written to the person
  ("you said…"). No preamble, no restating both ideas in full.
- Name only the exact point where they collide: what one says and the other
  denies.
- Do not say which one is right, and do not suggest how both could hold.
- If they do not actually conflict, say so plainly, and why.

{style}

Return only the JSON object."#,
        first = side(a),
        second = side(b),
    )
}

/// Ask for the account. Uses the extraction model, in its own context.
pub async fn run(
    model: &dyn IdeaExtractor,
    a: &Side<'_>,
    b: &Side<'_>,
    noted: Option<&str>,
) -> Result<String, LlmError> {
    let schema = serde_json::json!({
        "type": "object",
        "required": ["reasoning"],
        "properties": { "reasoning": { "type": "string" } }
    });
    let raw = model.judge(&build(a, b, noted), schema).await?;
    Ok(parse(&raw))
}

/// The account asked again, from the one already kept: the same collision,
/// walked through a little more fully, but still plain and still no verdict.
pub fn build_deep(a: &Side, b: &Side, current: &str) -> String {
    let style =
        format!("{}{}", crate::extract::style::RULES, crate::settings::language_instruction());
    let side = |s: &Side| match s.said {
        Some(said) => format!("  {}\n  Said as: {said}", s.claim),
        None => format!("  {}", s.claim),
    };
    format!(
        r#"Two ideas someone recorded were judged unable to both be true. This is what was said about it so far:

CURRENT EXPLANATION:
  {current}

FIRST IDEA:
{first}

SECOND IDEA:
{second}

Explain the same collision again, a little more fully: walk through the exact point where one says what the other denies, in plain words, as three or four short sentences addressed to the person ("you said…").

- Still no preamble, no restating both ideas in full.
- Do not say which one is right, and do not suggest how both could hold.
- If they do not actually conflict, say so plainly, and why.

Return JSON: {{"reasoning": "..."}}

{style}

Return only the JSON object."#,
        first = side(a),
        second = side(b),
    )
}

/// Ask for the deeper account. Same model, same shape.
pub async fn run_deep(
    model: &dyn IdeaExtractor,
    a: &Side<'_>,
    b: &Side<'_>,
    current: &str,
) -> Result<String, LlmError> {
    let schema = serde_json::json!({
        "type": "object",
        "required": ["reasoning"],
        "properties": { "reasoning": { "type": "string" } }
    });
    let raw = model.judge(&build_deep(a, b, current), schema).await?;
    Ok(parse(&raw))
}

/// The reason out of whatever came back: the object, the object inside prose,
/// or a bare sentence — every provider returns one of the three.
fn parse(raw: &str) -> String {
    #[derive(serde::Deserialize)]
    struct Out {
        #[serde(default)]
        reasoning: String,
    }
    let text = raw.trim();
    if let Ok(o) = serde_json::from_str::<Out>(text) {
        return o.reasoning.trim().to_string();
    }
    if let (Some(open), Some(close)) = (text.find('{'), text.rfind('}')) {
        if open < close {
            if let Ok(o) = serde_json::from_str::<Out>(&text[open..=close]) {
                return o.reasoning.trim().to_string();
            }
        }
    }
    text.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_comes_out_of_any_of_the_three_shapes() {
        assert_eq!(parse(r#"{"reasoning":" one says always "}"#), "one says always");
        assert_eq!(parse("Here:\n{\"reasoning\":\"never\"}\nDone."), "never");
        assert_eq!(parse("They disagree about timing."), "They disagree about timing.");
    }

    #[test]
    fn the_prompt_carries_both_sides_their_words_and_the_old_reason() {
        let a = Side { claim: "Work late", said: Some("I always «work late»") };
        let b = Side { claim: "Never work late", said: None };
        let p = build(&a, &b, Some("timing"));
        assert!(p.contains("Work late") && p.contains("Never work late"));
        assert!(p.contains("I always «work late»") && p.contains("timing"));
    }
}
