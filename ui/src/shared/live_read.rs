//! What a read has found so far, pulled out of the model's reply while it is
//! still being written.
//!
//! The reply is one JSON object that arrives a few characters at a time, so
//! at any moment it is cut off somewhere — inside a string, after a key,
//! halfway through an idea. This walks it once, remembers the last point
//! where everything before was whole, closes whatever is open there and
//! parses that. An unfinished string value is kept (closed where it stops),
//! so a claim shows as it is being written.

use serde_json::Value;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveIdea {
    pub title: String,
    pub claim: String,
    pub tag: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LiveRead {
    /// The conversation's name, once the model has written it.
    pub title: Option<String>,
    pub ideas: Vec<LiveIdea>,
    /// (term, definition).
    pub definitions: Vec<(String, String)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Expect {
    Key,
    Colon,
    Val,
    After,
}

struct Frame {
    object: bool,
    expect: Expect,
}

fn closers(stack: &[Frame]) -> String {
    stack.iter().rev().map(|f| if f.object { '}' } else { ']' }).collect()
}

/// The longest whole-JSON prefix of `text`, closed off. `None` if none.
pub fn close_partial_json(text: &str) -> Option<String> {
    let s = &text[text.find('{')?..];
    let mut stack: Vec<Frame> = Vec::new();
    // Where everything before was whole, and what closes it there.
    let mut safe: Option<(usize, String)> = None;
    let (mut in_string, mut is_key, mut escaped, mut in_literal) = (false, false, false, false);

    for (i, c) in s.char_indices() {
        let after = i + c.len_utf8();
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
                if let Some(top) = stack.last_mut() {
                    top.expect = if is_key { Expect::Colon } else { Expect::After };
                }
                if !is_key {
                    safe = Some((after, closers(&stack)));
                }
            }
            continue;
        }
        if in_literal {
            if !(c.is_whitespace() || matches!(c, ',' | '}' | ']')) {
                continue;
            }
            // A number or word just ended in the frame on top.
            in_literal = false;
            if let Some(top) = stack.last_mut() {
                top.expect = Expect::After;
            }
            safe = Some((i, closers(&stack)));
        }
        match c {
            '"' => {
                in_string = true;
                is_key = stack.last().is_some_and(|t| t.object && t.expect == Expect::Key);
            }
            '{' | '[' => {
                let object = c == '{';
                stack.push(Frame { object, expect: if object { Expect::Key } else { Expect::Val } });
                safe = Some((after, closers(&stack)));
            }
            '}' | ']' => {
                stack.pop();
                if stack.is_empty() {
                    return Some(s[..after].to_string());
                }
                if let Some(top) = stack.last_mut() {
                    top.expect = Expect::After;
                }
                safe = Some((after, closers(&stack)));
            }
            ':' => {
                if let Some(top) = stack.last_mut() {
                    top.expect = Expect::Val;
                }
            }
            ',' => {
                if let Some(top) = stack.last_mut() {
                    top.expect = if top.object { Expect::Key } else { Expect::Val };
                }
            }
            c if !c.is_whitespace() => in_literal = true,
            _ => {}
        }
    }

    // Cut off inside a value string: keep what there is of it.
    if in_string && !is_key {
        let body = if escaped { &s[..s.len() - 1] } else { s };
        return Some(format!("{body}\"{}", closers(&stack)));
    }
    let (at, close) = safe?;
    // A trailing comma before the cut would make the closed text invalid.
    let whole = s[..at].trim_end();
    let whole = whole.strip_suffix(',').unwrap_or(whole);
    Some(format!("{whole}{close}"))
}

fn text(o: &Value, key: &str) -> String {
    o.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn objects<'a>(root: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    root.get(key).and_then(Value::as_array).into_iter().flatten().filter(|o| o.is_object())
}

/// Everything readable in the reply so far. Never fails.
pub fn parse_live_read(output: &str) -> LiveRead {
    if output.trim().is_empty() {
        return LiveRead::default();
    }
    let root = close_partial_json(output).and_then(|c| serde_json::from_str::<Value>(&c).ok());
    // "language" comes first in the schema, so a real root has it (or its
    // ideas) early. Anything else is an idea object found in a trimmed tail.
    if let Some(root) = root.filter(|r| r.get("ideas").is_some() || r.get("language").is_some()) {
        return LiveRead {
            title: Some(text(&root, "title")).filter(|t| !t.is_empty()),
            ideas: objects(&root, "ideas")
                .map(|o| LiveIdea { title: text(o, "title"), claim: text(o, "claim"), tag: text(o, "tag") })
                .filter(|i| !i.title.is_empty() || !i.claim.is_empty())
                .collect(),
            definitions: objects(&root, "definitions")
                .map(|o| (text(o, "term"), text(o, "definition")))
                .filter(|(term, _)| !term.is_empty())
                .collect(),
        };
    }
    // The start of a long reply can be trimmed away by the wire log, leaving
    // no root to parse. The claims are still there to be found one by one.
    LiveRead { ideas: loose_claims(output), ..Default::default() }
}

/// Every `"claim": "…` in the text, finished or not.
fn loose_claims(output: &str) -> Vec<LiveIdea> {
    let mut out = Vec::new();
    let mut rest = output;
    while let Some(at) = rest.find("\"claim\"") {
        rest = &rest[at + 7..];
        let Some(value) = rest.trim_start().strip_prefix(':').map(str::trim_start) else { continue };
        let Some(body) = value.strip_prefix('"') else { continue };
        // Up to the closing quote, or the end if it has not arrived.
        let mut end = body.len();
        let mut escaped = false;
        for (i, c) in body.char_indices() {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                end = i;
                break;
            }
        }
        let raw = &body[..end];
        let raw = if end == body.len() && escaped { &raw[..raw.len() - 1] } else { raw };
        let claim = serde_json::from_str::<String>(&format!("\"{raw}\"")).unwrap_or_else(|_| raw.to_string());
        out.push(LiveIdea { claim, ..Default::default() });
        rest = &body[end..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_cut_mid_claim_still_shows_the_claim_so_far() {
        let read = parse_live_read(
            r#"{"language":"english","title":"On rest","ideas":[{"title":"A","claim":"Rest is wo"#,
        );
        assert_eq!(read.title.as_deref(), Some("On rest"));
        assert_eq!(read.ideas, [LiveIdea { title: "A".into(), claim: "Rest is wo".into(), tag: String::new() }]);
    }

    #[test]
    fn a_cut_after_a_comma_or_a_key_closes_cleanly() {
        assert_eq!(close_partial_json(r#"{"a":1,"b"#).as_deref(), Some(r#"{"a":1}"#));
        assert_eq!(close_partial_json(r#"{"a":[1,2,"#).as_deref(), Some(r#"{"a":[1,2]}"#));
        assert_eq!(close_partial_json(r#"x {"a":{"b":true}} y"#).as_deref(), Some(r#"{"a":{"b":true}}"#));
        assert_eq!(close_partial_json("no json"), None);
    }

    #[test]
    fn claims_are_found_without_a_root() {
        let read = parse_live_read(r#"…"}, {"title":"B","claim":"Second \"one\""}, {"claim":"Thi"#);
        let claims: Vec<&str> = read.ideas.iter().map(|i| i.claim.as_str()).collect();
        assert_eq!(claims, ["Second \"one\"", "Thi"]);
    }
}
