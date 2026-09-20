//! The "export everything" zip, laid out as a vault.
//!
//! Obsidian, Logseq, Joplin and the rest all read the same thing: a folder of
//! markdown files with YAML frontmatter, named so every filesystem accepts
//! them, linking each other with `[[wikilinks]]`. So that is what goes in —
//! one note per conversation, one per idea, and an index — and the transcript
//! is cleaned on the way: the raw `USER:` / `ASSISTANT:` labels become
//! headings, and text quoted in from other conversations (`> >` blocks left
//! behind by imports) is dropped rather than read as the user's own words.

use std::collections::{HashMap, HashSet};

use crate::store::{SessionSummary, StoredIdea};

/// A file name every filesystem and every notes app accepts.
///
/// Obsidian refuses `[ ] # ^ |` in names because they mean something inside a
/// link; Windows refuses `\ / : * ? " < > |`. A leading dot hides the file.
pub fn file_stem(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '^' | '[' | ']' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let words: Vec<&str> = cleaned.split_whitespace().collect();
    let mut out = String::new();
    for w in words {
        if out.chars().count() + w.chars().count() + 1 > 80 {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(w);
    }
    let out = out.trim_start_matches('.').trim_end_matches(['.', ' ']).to_string();
    if out.is_empty() {
        "Untitled".to_string()
    } else {
        out
    }
}

/// Names handed out so far, so no two notes collide — case-insensitively,
/// since that is how macOS and Windows compare them.
#[derive(Default)]
pub struct Names(HashSet<String>);

impl Names {
    pub fn claim(&mut self, name: &str) -> String {
        let base = file_stem(name);
        let mut candidate = base.clone();
        let mut n = 2;
        while !self.0.insert(candidate.to_lowercase()) {
            candidate = format!("{base} ({n})");
            n += 1;
        }
        candidate
    }
}

/// A YAML string that survives colons, quotes and leading dashes.
fn yaml(s: &str) -> String {
    let flat = s.replace(['\n', '\r'], " ");
    format!("\"{}\"", flat.trim().replace('\\', "\\\\").replace('"', "\\\""))
}

/// A tag Obsidian accepts: no spaces, no punctuation it would cut at.
fn tag(s: &str) -> Option<String> {
    let t: String = s
        .trim()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '/' || c == '_' || c == '-' { c } else { '-' })
        .collect();
    let t = t.trim_matches('-').to_lowercase();
    // A tag of only digits is not a tag in Obsidian.
    (!t.is_empty() && !t.chars().all(|c| c.is_ascii_digit())).then_some(t)
}

/// `2025-01-02 03:04:05` as the ISO form a date property reads.
fn iso(ts: &str) -> String {
    let ts = ts.trim();
    if ts.len() >= 19 && ts.as_bytes()[10] == b' ' {
        format!("{}T{}", &ts[..10], &ts[11..])
    } else {
        ts.to_string()
    }
}

fn frontmatter(fields: &[(&str, String)], tags: &[String]) -> String {
    let mut out = String::from("---\n");
    for (k, v) in fields {
        if !v.is_empty() {
            out.push_str(&format!("{k}: {v}\n"));
        }
    }
    let tags: Vec<String> = tags.iter().filter_map(|t| tag(t)).collect::<Vec<_>>();
    let mut seen = HashSet::new();
    let tags: Vec<&String> = tags.iter().filter(|t| seen.insert(t.as_str())).collect();
    if !tags.is_empty() {
        out.push_str("tags:\n");
        for t in tags {
            out.push_str(&format!("  - {t}\n"));
        }
    }
    out.push_str("---\n\n");
    out
}

/// A link to another note, showing `label` when the file had to be renamed.
fn link(file: &str, label: &str) -> String {
    let label = label.trim();
    if file == label || label.is_empty() {
        format!("[[{file}]]")
    } else {
        format!("[[{file}|{}]]", label.replace(['[', ']', '|'], ""))
    }
}

/// Who is speaking, if the line opens a turn.
fn speaker(line: &str) -> Option<(&'static str, &str)> {
    for (mark, who) in [("USER:", "You"), ("ASSISTANT:", "AI")] {
        if let Some(rest) = line.strip_prefix(mark) {
            return Some((who, rest.trim()));
        }
    }
    None
}

/// A line quoted in from somewhere else: `> > …`, or a bare `>`.
fn quoted_from_elsewhere(line: &str) -> bool {
    let t = line.trim_start();
    let Some(rest) = t.strip_prefix('>') else { return false };
    let rest = rest.trim_start();
    rest.is_empty() || rest.starts_with('>')
}

/// `**Title**` of a known idea becomes a link to that idea's note.
fn link_ideas(line: &str, ideas: &HashMap<String, String>) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(start) = rest.find("**") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("**") else { break };
        let inner = &after[..end];
        out.push_str(&rest[..start]);
        match ideas.get(&inner.trim().to_lowercase()) {
            Some(file) => out.push_str(&link(file, inner)),
            None => {
                out.push_str("**");
                out.push_str(inner);
                out.push_str("**");
            }
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// A transcript as a readable note body.
pub fn conversation_body(transcript: &str, ideas: &HashMap<String, String>) -> String {
    let mut out = String::new();
    let mut fenced = false;
    for raw in transcript.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            fenced = !fenced;
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if fenced {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if let Some((who, rest)) = speaker(trimmed) {
            out.push_str(&format!("\n## {who}\n\n"));
            if rest.is_empty() || quoted_from_elsewhere(rest) {
                continue;
            }
            push_line(&mut out, rest, ideas);
            continue;
        }
        if quoted_from_elsewhere(line) {
            continue;
        }
        push_line(&mut out, line, ideas);
    }
    tidy(&out)
}

fn push_line(out: &mut String, line: &str, ideas: &HashMap<String, String>) {
    let t = line.trim_start();
    // A heading inside a turn would outrank the speaker it belongs to.
    let hashes = t.chars().take_while(|c| *c == '#').count();
    if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
        let text = t[hashes..].trim();
        if !text.is_empty() {
            out.push_str(&format!("**{}**\n", link_ideas(text, ideas)));
        }
        return;
    }
    out.push_str(&link_ideas(line, ideas));
    out.push('\n');
}

/// No runs of blank lines, no blank lines at either end.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut blank = 0;
    for line in text.lines() {
        if line.trim().is_empty() {
            blank += 1;
            continue;
        }
        if !out.is_empty() && blank > 0 {
            out.push('\n');
        }
        blank = 0;
        out.push_str(line);
        out.push('\n');
    }
    out
}

pub struct Note {
    pub path: String,
    pub body: String,
}

/// Every note of the vault, ready to be written.
pub fn build(
    sessions: &[SessionSummary],
    transcripts: &[Option<String>],
    ideas: &[StoredIdea],
) -> Vec<Note> {
    let mut names = Names::default();
    let mut notes = Vec::new();

    // Names first, so conversations can link ideas and ideas conversations.
    let idea_files: Vec<String> = ideas
        .iter()
        .map(|i| names.claim(if i.title.trim().is_empty() { &i.claim } else { &i.title }))
        .collect();
    let by_title: HashMap<String, String> = ideas
        .iter()
        .zip(&idea_files)
        .flat_map(|(i, f)| {
            [(i.title.trim().to_lowercase(), f.clone()), (i.claim.trim().to_lowercase(), f.clone())]
        })
        .filter(|(k, _)| !k.is_empty())
        .collect();

    let mut session_files: HashMap<i64, (String, String)> = HashMap::new();
    for (s, t) in sessions.iter().zip(transcripts) {
        let Some(t) = t else { continue };
        let label = if s.title.trim().is_empty() { s.opening.trim() } else { s.title.trim() };
        let label: String = label.chars().take(80).collect();
        let file = names.claim(&label);
        session_files.insert(s.id, (file.clone(), label.clone()));
        let head = frontmatter(
            &[
                ("title", yaml(&label)),
                ("created", yaml(&iso(&s.started_at))),
                ("model", if s.model.is_empty() { String::new() } else { yaml(&s.model) }),
            ],
            &s.tags,
        );
        notes.push(Note {
            path: format!("Conversations/{file}.md"),
            body: format!("{head}# {label}\n\n{}", conversation_body(t, &by_title)),
        });
    }

    for (i, file) in ideas.iter().zip(&idea_files) {
        let title = if i.title.trim().is_empty() { i.claim.trim() } else { i.title.trim() };
        let mut body = frontmatter(&[("title", yaml(title))], std::slice::from_ref(&i.category));
        body.push_str(&format!("# {title}\n\n{}\n", i.claim.trim()));
        let section = |body: &mut String, name: &str, items: &[String]| {
            let items: Vec<&String> = items.iter().filter(|s| !s.trim().is_empty()).collect();
            if !items.is_empty() {
                body.push_str(&format!("\n## {name}\n\n"));
                for s in items {
                    body.push_str(&format!("- {}\n", s.trim().replace('\n', " ")));
                }
            }
        };
        section(&mut body, "Strengths", &i.strong);
        section(&mut body, "Doubts", &i.weak);
        let addenda: Vec<String> = i.addenda.iter().map(|a| a.text.clone()).collect();
        section(&mut body, "Notes", &addenda);
        let mut seen = HashSet::new();
        let from: Vec<String> = i
            .evidence
            .iter()
            .filter(|e| seen.insert(e.session_id))
            .filter_map(|e| session_files.get(&e.session_id))
            .map(|(f, l)| link(f, l))
            .collect();
        section(&mut body, "From", &from);
        notes.push(Note { path: format!("Ideas/{file}.md"), body });
    }

    let mut index = String::from("# Index\n\n## Ideas\n\n");
    for (i, f) in ideas.iter().zip(&idea_files) {
        index.push_str(&format!("- {}\n", link(f, &i.title)));
    }
    index.push_str("\n## Conversations\n\n");
    for s in sessions {
        if let Some((f, l)) = session_files.get(&s.id) {
            index.push_str(&format!("- {}\n", link(f, l)));
        }
    }
    notes.push(Note { path: "Index.md".into(), body: index });
    notes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_lose_what_filesystems_and_links_refuse() {
        assert_eq!(file_stem("What? A: b/c [x] #1 | y"), "What A b c x 1 y");
        assert_eq!(file_stem("..."), "Untitled");
        assert_eq!(file_stem(".hidden"), "hidden");
    }

    #[test]
    fn names_never_collide_even_by_case() {
        let mut n = Names::default();
        assert_eq!(n.claim("Idea"), "Idea");
        assert_eq!(n.claim("idea"), "idea (2)");
        assert_eq!(n.claim("Idea"), "Idea (3)");
    }

    #[test]
    fn yaml_strings_are_quoted_safely() {
        assert_eq!(yaml("a: \"b\"\nc"), "\"a: \\\"b\\\" c\"");
    }

    #[test]
    fn turns_become_headings_and_foreign_quotes_go() {
        let ideas = HashMap::from([("power corrupts".to_string(), "Power corrupts".to_string())]);
        let t = " USER: # Thoughts\n\n> > quoted from another chat\n> >\nmine\n\nASSISTANT: This extends **Power corrupts** and **not an idea**";
        let body = conversation_body(t, &ideas);
        assert_eq!(
            body,
            "## You\n\n**Thoughts**\n\nmine\n\n## AI\n\nThis extends [[Power corrupts]] and **not an idea**\n"
        );
    }

    #[test]
    fn a_users_own_single_quote_stays() {
        let body = conversation_body("USER: > something I read", &HashMap::new());
        assert!(body.contains("> something I read"));
    }

    #[test]
    fn tags_are_obsidian_shaped() {
        assert_eq!(tag("Political Economy"), Some("political-economy".into()));
        assert_eq!(tag("2024"), None);
    }
}
