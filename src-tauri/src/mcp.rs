//! A Model Context Protocol server, so an outside agent — Claude Desktop,
//! Claude Code, Cursor, Codex, Gemini CLI, VS Code — can read the map and add
//! to it.
//!
//! Run as `aigraph --mcp`: the agent starts the app's own binary and talks
//! JSON-RPC over stdin/stdout. No window opens and no model is loaded. It opens
//! the same SQLite file the app does; WAL lets both be open at once.
//!
//! Anything an agent adds is filed the way an import is, as a conversation, which
//! the app makes into a note the next time it runs. The map is made from notes, and
//! a note is mapped only when the person asks, so nothing is digested on its own.
//! What becomes an idea is still the person's call. (`list_conversations` lists
//! conversations only; a note's hidden source session is not one.)

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::llm::detect::LocalKind;
use crate::llm::types::{Message, Role};
use crate::store::Store;

const PROTOCOL: &str = "2025-06-18";

/// Where the app keeps its data, worked out without Tauri: the same place
/// `app_data_dir()` gives for the `app.aigraph` identifier.
pub fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("AIGRAPH_DATA_DIR") {
        return Some(dir.into());
    }
    let base: PathBuf = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA")?.into()
    } else if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support")
    } else {
        match std::env::var_os("XDG_DATA_HOME") {
            Some(d) if !d.is_empty() => d.into(),
            _ => PathBuf::from(std::env::var_os("HOME")?).join(".local/share"),
        }
    };
    Some(base.join("app.aigraph"))
}

const MODEL_REQUEST: &str = "use-model.json";

/// Leave word for the app to switch every model to an agent's CLI. The app
/// picks it up within seconds, or on its next start.
fn request_model(dir: &Path, kind: LocalKind, model: &str) -> std::io::Result<()> {
    std::fs::write(dir.join(MODEL_REQUEST), json!({ "kind": kind, "model": model }).to_string())
}

/// The waiting request, if there is one. Taken, so it is acted on once.
pub fn take_model_request(dir: &Path) -> Option<(LocalKind, String)> {
    let path = dir.join(MODEL_REQUEST);
    let raw = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    let v: Value = serde_json::from_str(&raw).ok()?;
    let kind = serde_json::from_value(v["kind"].clone()).ok()?;
    Some((kind, v["model"].as_str().unwrap_or("default").to_string()))
}

/// Serve MCP on stdin/stdout until stdin closes.
pub fn serve() -> anyhow::Result<()> {
    let dir = data_dir().ok_or_else(|| anyhow::anyhow!("no data directory"))?;
    let mut store = Store::open(&dir.join("aigraph.db"))?;

    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(req) => handle(&mut store, &dir, &req),
            Err(e) => Some(error(Value::Null, -32700, &e.to_string())),
        };
        if let Some(reply) = reply {
            writeln!(out, "{reply}")?;
            out.flush()?;
        }
    }
    Ok(())
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// One request in, at most one reply out. Notifications get none.
fn handle(store: &mut Store, dir: &Path, req: &Value) -> Option<Value> {
    let id = req.get("id").cloned()?;
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let result = match method {
        "initialize" => json!({
            "protocolVersion": req["params"]["protocolVersion"].as_str().unwrap_or(PROTOCOL),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "aigraph", "version": env!("CARGO_PKG_VERSION") },
            "instructions": "AIgraph holds the user's ideas, each drawn from their own \
                conversations with a quote as evidence. Search ideas before answering \
                questions about what the user thinks. Anything you add waits in the app \
                until the user chooses to have it read.",
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let name = req["params"]["name"].as_str().unwrap_or("");
            let args = &req["params"]["arguments"];
            match call(store, dir, name, args) {
                Ok(v) => json!({
                    "content": [{ "type": "text", "text": serde_json::to_string_pretty(&v).unwrap_or_default() }],
                }),
                Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
            }
        }
        _ => return Some(error(id, -32601, &format!("unknown method {method}"))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn tools() -> Value {
    let id = |what: &str| json!({ "type": "object", "properties": { "id": { "type": "integer", "description": what } }, "required": ["id"] });
    json!([
        {
            "name": "search_ideas",
            "description": "List the user's ideas (id, title, claim, tag). Filter by words in the title, claim or tag; leave the query empty for all of them.",
            "inputSchema": { "type": "object", "properties": {
                "query": { "type": "string" },
                "limit": { "type": "integer", "description": "Default 50" }
            } },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "get_idea",
            "description": "One idea in full: claim, the quotes it came from, revisions, what holds up and what is thin, open contradictions.",
            "inputSchema": id("Idea id"),
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "list_conversations",
            "description": "Recent conversations, newest first, with how many ideas each produced.",
            "inputSchema": { "type": "object", "properties": { "limit": { "type": "integer", "description": "Default 30" } } },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "get_conversation",
            "description": "One conversation's transcript.",
            "inputSchema": id("Conversation id"),
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "map",
            "description": "How ideas link: each idea (id, title) and the links between them (related, contradicts). Filter by words in the title; capped by limit, since a full map is large.",
            "inputSchema": { "type": "object", "properties": {
                "query": { "type": "string" },
                "limit": { "type": "integer", "description": "Most ideas to include. Default 200" }
            } },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "add_note",
            "description": "File the user's own words in AIgraph, where they become a note. The note waits until the user maps it into ideas. Only pass text the user wrote or dictated — ideas are attributed to them.",
            "inputSchema": { "type": "object", "properties": {
                "text": { "type": "string" },
                "source": { "type": "string", "description": "Where it came from, e.g. the agent's name" }
            }, "required": ["text"] },
        },
        {
            "name": "use_as_model",
            "description": "Make your own CLI the model AIgraph uses for everything — chatting and reading conversations into ideas — on the user's existing subscription. The CLI must be installed and signed in. Ask the user first: their conversations will go through it.",
            "inputSchema": { "type": "object", "properties": {
                "agent": { "type": "string", "enum": ["claude", "codex", "gemini"] },
                "model": { "type": "string", "description": "Model id, or leave out for the CLI's default" }
            }, "required": ["agent"] },
        },
        {
            "name": "import_conversation",
            "description": "File a whole chat transcript (turns labelled like 'User:' / 'Assistant:') as a conversation. It becomes a note, which waits until the user maps it into ideas.",
            "inputSchema": { "type": "object", "properties": {
                "transcript": { "type": "string" },
                "source": { "type": "string" }
            }, "required": ["transcript"] },
        },
    ])
}

fn call(store: &mut Store, dir: &Path, name: &str, args: &Value) -> Result<Value, String> {
    let md_dir = &dir.join("transcripts");
    fn s(e: impl std::fmt::Display) -> String {
        e.to_string()
    }
    let id = || args["id"].as_i64().ok_or("missing id");
    // A missing row reads as the database's own words otherwise.
    fn missing(what: &'static str, id: i64) -> impl Fn(crate::store::StoreError) -> String {
        move |e| {
            let e = e.to_string();
            if e.contains("no rows") {
                format!("no {what} {id}")
            } else {
                e
            }
        }
    }
    let source = |kind: &str| match args["source"].as_str().map(str::trim) {
        Some(src) if !src.is_empty() => format!("{kind}/mcp/{src}"),
        _ => format!("{kind}/mcp"),
    };
    Ok(match name {
        "search_ideas" => {
            let q = args["query"].as_str().unwrap_or("").to_lowercase();
            let limit = args["limit"].as_u64().unwrap_or(50) as usize;
            let hits: Vec<Value> = store
                .ideas(None)
                .map_err(s)?
                .into_iter()
                .filter(|i| {
                    q.is_empty()
                        || q.split_whitespace().all(|w| {
                            [&i.title, &i.claim, &i.tag]
                                .iter()
                                .any(|f| f.to_lowercase().contains(w))
                        })
                })
                .take(limit)
                // `kind` tells a main idea (a synthesis with no quote behind it)
                // from an idea read out of a conversation.
                .map(|i| {
                    json!({ "id": i.id, "title": i.title, "claim": i.claim, "tag": i.tag, "kind": i.kind })
                })
                .collect();
            json!(hits)
        }
        "get_idea" => {
            let id = id()?;
            json!(store.idea_view(id).map_err(missing("idea", id))?)
        }
        "list_conversations" => {
            json!(store.list_sessions(args["limit"].as_i64().unwrap_or(30), None).map_err(s)?)
        }
        "get_conversation" => {
            let id = id()?;
            let turns = store.turns(id).map_err(missing("conversation", id))?;
            if turns.is_empty() {
                return Err(format!("no conversation {id}"));
            }
            json!(turns)
        }
        "map" => {
            // The app's graph carries layout and notes for thousands of nodes —
            // megabytes. An agent gets the ideas and how they link, nothing more.
            let q = args["query"].as_str().unwrap_or("").to_lowercase();
            let limit = args["limit"].as_u64().unwrap_or(200) as usize;
            let g = store.graph(None).map_err(s)?;
            let ideas: Vec<_> = g
                .nodes
                .iter()
                .filter(|n| n.kind == "idea")
                .filter(|n| q.split_whitespace().all(|w| n.label.to_lowercase().contains(w)))
                .take(limit)
                .collect();
            let kept: std::collections::HashSet<&str> =
                ideas.iter().map(|n| n.id.as_str()).collect();
            let idea_id =
                |node: &str| g.nodes.iter().find(|n| n.id == node).and_then(|n| n.idea_id);
            let links: Vec<Value> = g
                .edges
                .iter()
                .filter(|e| matches!(e.kind.as_str(), "related" | "contradicts"))
                .filter(|e| kept.contains(e.source.as_str()) && kept.contains(e.target.as_str()))
                .map(|e| json!({ "from": idea_id(&e.source), "to": idea_id(&e.target), "kind": e.kind }))
                .collect();
            let total = g.nodes.iter().filter(|n| n.kind == "idea").count();
            json!({
                "ideas": ideas.iter().map(|n| json!({ "id": n.idea_id, "title": n.label })).collect::<Vec<_>>(),
                "links": links,
                "total_ideas": total,
            })
        }
        "add_note" => {
            let text = args["text"].as_str().unwrap_or("").trim();
            if text.is_empty() {
                return Err("nothing to add".into());
            }
            let rendered = crate::session::transcript::render(&[Message {
                role: Role::User,
                content: text.to_string(),
            }]);
            let sid = store
                .archive_session(&rendered, &source("note"), chrono::Utc::now(), Some(md_dir))
                .map_err(s)?;
            // Added as a note, so it is one.
            store
                .file_session_page(sid, true, Some(&crate::notes::mirror_dir(md_dir)))
                .map_err(s)?;
            json!({ "conversation_id": sid, "status": "added to AIgraph's notes; it waits to be mapped" })
        }
        "import_conversation" => {
            let parsed = crate::session::import::parse(args["transcript"].as_str().unwrap_or(""));
            if parsed.turns.is_empty() || parsed.basis == crate::session::import::Basis::Unlabelled
            {
                return Err("no turns found — label them 'User:' and 'Assistant:'".into());
            }
            let messages = crate::session::import::to_messages(&parsed.turns);
            let rendered = crate::session::transcript::render(&messages);
            let sid = store
                .archive_session(&rendered, &source("imported"), chrono::Utc::now(), Some(md_dir))
                .map_err(s)?;
            json!({ "conversation_id": sid, "turns": parsed.turns.len(), "status": "filed in AIgraph with its conversations; the person can make a note of it" })
        }
        "use_as_model" => {
            let kind = match args["agent"].as_str().unwrap_or("") {
                "claude" => LocalKind::ClaudeCli,
                "codex" => LocalKind::Codex,
                "gemini" => LocalKind::GeminiCli,
                other => return Err(format!("unknown agent {other:?} — claude, codex or gemini")),
            };
            let model = args["model"].as_str().filter(|m| !m.is_empty()).unwrap_or("default");
            request_model(dir, kind, model).map_err(|e| e.to_string())?;
            json!({ "status": format!("AIgraph will use the {} for chat and reading, model {model}", kind.label()) })
        }
        _ => return Err(format!("unknown tool {name}")),
    })
}

/// What the Models page needs to show someone how to connect an agent.
#[derive(serde::Serialize)]
pub struct McpInfo {
    pub command: String,
    pub args: Vec<String>,
}

#[tauri::command]
pub fn mcp_info() -> Result<McpInfo, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(McpInfo { command: exe.to_string_lossy().into_owned(), args: vec!["--mcp".into()] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_file_and_read_back() {
        let mut store = Store::open_in_memory().unwrap();
        let md = std::env::temp_dir().join("aigraph-mcp-test");
        let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} });
        assert!(handle(&mut store, &md, &init).unwrap()["result"]["serverInfo"].is_object());
        let note = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": { "name": "add_note", "arguments": { "text": "cats are liquid" } } });
        let r = handle(&mut store, &md, &note).unwrap();
        assert!(r["result"]["isError"].is_null(), "{r}");
        assert_eq!(store.list_sessions(10, None).unwrap().len(), 1);
        let call = |store: &mut Store, name: &str, args: Value| {
            let req = json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": name, "arguments": args } });
            handle(store, &md, &req).unwrap()["result"].clone()
        };
        let junk = call(&mut store, "import_conversation", json!({ "transcript": "garbage" }));
        assert_eq!(junk["isError"], true);
        let gone = call(&mut store, "get_idea", json!({ "id": 999 }));
        assert_eq!(gone["content"][0]["text"], "no idea 999");
        let map = call(&mut store, "map", json!({}));
        assert!(map["isError"].is_null(), "{map}");
        let notif = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        assert!(handle(&mut store, &md, &notif).is_none());
    }
}
