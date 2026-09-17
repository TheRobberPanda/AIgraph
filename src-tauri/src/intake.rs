//! Drop anything, get conversations.
//!
//! One entry point for whatever lands on the window or comes out of the import
//! button: a single note, a folder, an Obsidian vault, a ChatGPT or Claude.ai
//! data export, a Google Takeout zip, Claude Code's own logs. Each is sniffed
//! from its shape rather than asked about, and turned into the same thing — a
//! titled conversation or document — so the caller files them all one way.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// Where a found item came from, as far as its shape tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Chatgpt,
    Claude,
    ClaudeCode,
    Gemini,
    Obsidian,
    Drive,
    File,
}

impl Origin {
    pub fn label(self) -> &'static str {
        match self {
            Origin::Chatgpt => "chatgpt",
            Origin::Claude => "claude.ai",
            Origin::ClaudeCode => "claude",
            Origin::Gemini => "gemini",
            Origin::Obsidian => "obsidian",
            Origin::Drive => "drive",
            Origin::File => "file",
        }
    }
}

#[derive(Debug, Clone)]
pub enum Body {
    /// Turns with their speaker: `true` is the person.
    Conversation(Vec<(bool, String)>),
    /// Prose with no speakers, chunked like a learned document.
    Document(String),
    /// A PDF on disk: needs a model to read, so it is handed on by path.
    Pdf(PathBuf),
}

#[derive(Debug, Clone)]
pub struct Found {
    pub title: String,
    pub origin: Origin,
    pub body: Body,
}

/// What a scan saw, for the drop overlay to describe before anything is kept.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Summary {
    pub total: usize,
    /// Counts per origin label, largest first.
    pub origins: Vec<(String, usize)>,
    pub skipped: usize,
}

const MAX_ITEMS: usize = 5000;
const MAX_FILE: u64 = 64 * 1024 * 1024;

pub fn summarize(found: &[Found], skipped: usize) -> Summary {
    let mut counts: Vec<(String, usize)> = Vec::new();
    for f in found {
        let l = f.origin.label();
        match counts.iter_mut().find(|(k, _)| k == l) {
            Some((_, n)) => *n += 1,
            None => counts.push((l.to_string(), 1)),
        }
    }
    counts.sort_by_key(|c| std::cmp::Reverse(c.1));
    Summary { total: found.len(), origins: counts, skipped }
}

/// Walk every path and return what could be imported, plus how much was not.
pub fn scan(paths: &[String]) -> (Vec<Found>, usize) {
    let mut out = Vec::new();
    let mut skipped = 0;
    for p in paths {
        let path = PathBuf::from(p);
        if path.is_dir() {
            scan_dir(&path, &mut out, &mut skipped);
        } else if path.is_file() {
            scan_file(&path, None, &mut out, &mut skipped);
        } else {
            skipped += 1;
        }
        if out.len() >= MAX_ITEMS {
            out.truncate(MAX_ITEMS);
            break;
        }
    }
    (out, skipped)
}

fn scan_dir(root: &Path, out: &mut Vec<Found>, skipped: &mut usize) {
    // A vault is a folder of markdown with the program's settings beside it.
    let hint = root.join(".obsidian").is_dir().then_some(Origin::Obsidian);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let p = entry.path();
            let hidden =
                p.file_name().and_then(|n| n.to_str()).map(|n| n.starts_with('.')).unwrap_or(false);
            if hidden {
                continue;
            }
            if p.is_dir() {
                if p.join(".obsidian").is_dir() {
                    scan_dir(&p, out, skipped);
                } else {
                    stack.push(p);
                }
            } else {
                scan_file(&p, hint, out, skipped);
            }
            if out.len() >= MAX_ITEMS {
                return;
            }
        }
    }
}

fn ext_of(name: &str) -> String {
    Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase()
}

fn scan_file(path: &Path, hint: Option<Origin>, out: &mut Vec<Found>, skipped: &mut usize) {
    let name = path.to_string_lossy().to_string();
    let ext = ext_of(&name);
    if ext == "pdf" {
        out.push(Found {
            title: stem(&name),
            origin: hint.unwrap_or(Origin::File),
            body: Body::Pdf(path.to_path_buf()),
        });
        return;
    }
    if !is_known(&ext) {
        *skipped += 1;
        return;
    }
    if std::fs::metadata(path).map(|m| m.len() > MAX_FILE * 4).unwrap_or(true) {
        *skipped += 1;
        return;
    }
    let Ok(bytes) = std::fs::read(path) else {
        *skipped += 1;
        return;
    };
    if ext == "zip" {
        scan_zip(&bytes, out, skipped);
    } else {
        scan_bytes(&name, &bytes, hint, out, skipped);
    }
}

fn is_known(ext: &str) -> bool {
    matches!(
        ext,
        "zip"
            | "json"
            | "jsonl"
            | "md"
            | "markdown"
            | "txt"
            | "text"
            | "org"
            | "rst"
            | "html"
            | "htm"
            | "docx"
    )
}

fn scan_zip(bytes: &[u8], out: &mut Vec<Found>, skipped: &mut usize) {
    let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) else {
        *skipped += 1;
        return;
    };
    let names: Vec<String> = zip.file_names().map(|s| s.to_string()).collect();
    let is_takeout = names.iter().any(|n| n.starts_with("Takeout/"));
    let vault = names.iter().any(|n| n.contains(".obsidian/"));
    for i in 0..zip.len() {
        let Ok(mut file) = zip.by_index(i) else { continue };
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_string();
        let ext = ext_of(&name);
        let hidden = name.split('/').any(|part| part.starts_with('.') || part == "__MACOSX");
        if hidden || !is_known(&ext) || ext == "zip" || file.size() > MAX_FILE {
            *skipped += 1;
            continue;
        }
        let mut buf = Vec::with_capacity(file.size() as usize);
        if file.read_to_end(&mut buf).is_err() {
            *skipped += 1;
            continue;
        }
        let hint = if vault {
            Some(Origin::Obsidian)
        } else if is_takeout && name.contains("/Drive/") {
            Some(Origin::Drive)
        } else {
            None
        };
        // Takeout's activity pages are lists of clicks, not writing; only
        // Gemini's JSON and Drive's documents carry anything to think with.
        if is_takeout && hint.is_none() && ext != "json" {
            *skipped += 1;
            continue;
        }
        scan_bytes(&name, &buf, hint, out, skipped);
        if out.len() >= MAX_ITEMS {
            return;
        }
    }
}

fn stem(name: &str) -> String {
    Path::new(name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

fn scan_bytes(
    name: &str,
    bytes: &[u8],
    hint: Option<Origin>,
    out: &mut Vec<Found>,
    skipped: &mut usize,
) {
    let ext = ext_of(name);
    let before = out.len();
    match ext.as_str() {
        "json" => {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(bytes) {
                json_items(&v, out);
            }
        }
        "jsonl" => {
            if let Ok(text) = std::str::from_utf8(bytes) {
                if let Some(turns) = claude_code(text) {
                    out.push(Found {
                        title: stem(name),
                        origin: Origin::ClaudeCode,
                        body: Body::Conversation(turns),
                    });
                }
            }
        }
        "docx" => {
            if let Some(text) = docx_text(bytes) {
                push_doc(out, stem(name), hint.unwrap_or(Origin::Drive), text);
            }
        }
        "html" | "htm" => {
            if let Ok(text) = std::str::from_utf8(bytes) {
                push_doc(out, stem(name), hint.unwrap_or(Origin::File), strip_html(text));
            }
        }
        _ => {
            if let Ok(text) = std::str::from_utf8(bytes) {
                let text = crate::session::import::strip_frontmatter(text).to_string();
                let origin = hint.unwrap_or(Origin::File);
                // A pasted transcript saved as a note keeps its speakers.
                let parsed = crate::session::import::parse(&text);
                if parsed.basis == crate::session::import::Basis::Recognised
                    && parsed.turns.len() > 1
                {
                    let turns = parsed
                        .turns
                        .into_iter()
                        .map(|t| (t.role == crate::llm::types::Role::User, t.text))
                        .collect();
                    out.push(Found { title: stem(name), origin, body: Body::Conversation(turns) });
                } else {
                    push_doc(out, stem(name), origin, text);
                }
            }
        }
    }
    if out.len() == before {
        *skipped += 1;
    }
}

fn push_doc(out: &mut Vec<Found>, title: String, origin: Origin, text: String) {
    if text.trim().len() >= 20 {
        out.push(Found { title, origin, body: Body::Document(text.trim().to_string()) });
    }
}

fn s<'a>(v: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(|x| x.as_str())
}

/// The data exports: ChatGPT's `conversations.json` (a tree per chat), Claude.ai's
/// (a flat `chat_messages` list), Gemini's activity log from Takeout.
fn json_items(v: &serde_json::Value, out: &mut Vec<Found>) {
    let Some(items) = v.as_array() else { return };
    let mut gemini: Vec<(bool, String)> = Vec::new();
    for item in items {
        if let Some(mapping) = item.get("mapping").and_then(|m| m.as_object()) {
            let turns = chatgpt_turns(item, mapping);
            if !turns.is_empty() {
                let title = s(item, "title").unwrap_or("ChatGPT conversation").to_string();
                out.push(Found { title, origin: Origin::Chatgpt, body: Body::Conversation(turns) });
            }
        } else if let Some(msgs) = item.get("chat_messages").and_then(|m| m.as_array()) {
            let mut turns = Vec::new();
            for m in msgs {
                let user = s(m, "sender") == Some("human");
                let mut text = s(m, "text").unwrap_or("").to_string();
                if text.trim().is_empty() {
                    if let Some(blocks) = m.get("content").and_then(|c| c.as_array()) {
                        text = blocks
                            .iter()
                            .filter_map(|b| s(b, "text"))
                            .collect::<Vec<_>>()
                            .join("\n");
                    }
                }
                if !text.trim().is_empty() {
                    turns.push((user, text.trim().to_string()));
                }
            }
            if !turns.is_empty() {
                let title = s(item, "name")
                    .filter(|n| !n.is_empty())
                    .unwrap_or("Claude conversation")
                    .to_string();
                out.push(Found { title, origin: Origin::Claude, body: Body::Conversation(turns) });
            }
        } else if s(item, "header").map(|h| h.contains("Gemini")).unwrap_or(false) {
            // Newest first in the file; a conversation reads oldest first.
            if let Some(prompt) = s(item, "title").and_then(|t| t.strip_prefix("Prompted ")) {
                let reply = item
                    .get("safeHtmlItem")
                    .and_then(|h| h.as_array())
                    .and_then(|a| a.first())
                    .and_then(|h| s(h, "html"))
                    .map(strip_html)
                    .unwrap_or_default();
                if !reply.trim().is_empty() {
                    gemini.push((false, reply.trim().to_string()));
                }
                gemini.push((true, prompt.trim().to_string()));
            }
        }
    }
    if !gemini.is_empty() {
        gemini.reverse();
        out.push(Found {
            title: "Gemini activity".into(),
            origin: Origin::Gemini,
            body: Body::Conversation(gemini),
        });
    }
}

fn chatgpt_turns(
    item: &serde_json::Value,
    mapping: &serde_json::Map<String, serde_json::Value>,
) -> Vec<(bool, String)> {
    // Follow the branch that was last shown, from its leaf back to the root.
    let mut chain = Vec::new();
    let mut node = s(item, "current_node").map(|x| x.to_string());
    let mut guard = 0;
    while let Some(id) = node {
        guard += 1;
        if guard > 10_000 {
            break;
        }
        let Some(n) = mapping.get(&id) else { break };
        chain.push(n);
        node = s(n, "parent").map(|x| x.to_string());
    }
    chain.reverse();
    let mut turns = Vec::new();
    for n in chain {
        let Some(msg) = n.get("message") else { continue };
        let role = msg.get("author").and_then(|a| s(a, "role")).unwrap_or("");
        if role != "user" && role != "assistant" {
            continue;
        }
        let parts = msg
            .get("content")
            .and_then(|c| c.get("parts"))
            .and_then(|p| p.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("\n"))
            .unwrap_or_default();
        if !parts.trim().is_empty() {
            turns.push((role == "user", parts.trim().to_string()));
        }
    }
    turns
}

fn claude_code(text: &str) -> Option<Vec<(bool, String)>> {
    let mut turns = Vec::new();
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let Some(kind) = s(&value, "type") else { continue };
        if let Some(said) = crate::commands::claude_line_to_text(kind, &value) {
            turns.push((kind == "user", said));
        }
    }
    (!turns.is_empty()).then_some(turns)
}

fn docx_text(bytes: &[u8]) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let mut xml = String::new();
    zip.by_name("word/document.xml").ok()?.read_to_string(&mut xml).ok()?;
    let xml = xml.replace("</w:p>", "\n\n").replace("<w:tab/>", "\t").replace("<w:br/>", "\n");
    Some(strip_tags(&xml))
}

fn strip_html(html: &str) -> String {
    let mut h = html.to_string();
    for (open, close) in [("<script", "</script>"), ("<style", "</style>")] {
        while let Some(a) = h.to_ascii_lowercase().find(open) {
            let lower = h.to_ascii_lowercase();
            let b = lower[a..].find(close).map(|b| a + b + close.len()).unwrap_or(h.len());
            h.replace_range(a..b, "");
        }
    }
    for tag in ["</p>", "<br>", "<br/>", "<br />", "</div>", "</li>", "</h1>", "</h2>", "</h3>"] {
        h = h.replace(tag, "\n\n");
    }
    strip_tags(&h)
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    // Collapse the blank runs tag removal leaves.
    let mut tidy = String::new();
    let mut blank = 0;
    for line in out.lines() {
        if line.trim().is_empty() {
            blank += 1;
            if blank == 1 {
                tidy.push('\n');
            }
        } else {
            blank = 0;
            tidy.push_str(line.trim_end());
            tidy.push('\n');
        }
    }
    tidy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_chatgpt_export() {
        let v = serde_json::json!([{
            "title": "Rent",
            "current_node": "b",
            "mapping": {
                "a": {"message": {"author": {"role": "user"}, "content": {"parts": ["hi"]}}, "parent": null},
                "b": {"message": {"author": {"role": "assistant"}, "content": {"parts": ["hello"]}}, "parent": "a"}
            }
        }]);
        let mut out = Vec::new();
        json_items(&v, &mut out);
        assert_eq!(out.len(), 1);
        match &out[0].body {
            Body::Conversation(t) => {
                assert_eq!(t, &vec![(true, "hi".into()), (false, "hello".into())])
            }
            _ => panic!(),
        }
    }

    #[test]
    fn reads_a_claude_export() {
        let v = serde_json::json!([{ "name": "X", "chat_messages": [
            {"sender": "human", "text": "q"}, {"sender": "assistant", "text": "a"}
        ]}]);
        let mut out = Vec::new();
        json_items(&v, &mut out);
        assert_eq!(out[0].origin, Origin::Claude);
    }

    #[test]
    fn strips_html() {
        assert_eq!(strip_html("<p>a &amp; b</p><script>x</script>").trim(), "a & b");
    }
}
