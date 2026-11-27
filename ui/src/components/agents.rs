//! Connecting an outside agent to the map over MCP. Was `Agents.tsx`.
//!
//! The app's own binary is the MCP server, so every snippet carries its real
//! path rather than a placeholder — a path nobody can guess is the whole
//! reason the snippet exists.

use leptos::prelude::*;
use serde::Deserialize;

use crate::format::copy_text;
use crate::tauri::call;

/// The app's own binary, and the flag that makes it an MCP server.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct McpInfo {
    command: String,
    args: Vec<String>,
}

/// One string as JSON would print it, so a Windows path keeps its backslashes.
fn quoted(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| format!("{s:?}"))
}

/// A stdio server started with this command, as a shell would take it.
fn shell(m: &McpInfo) -> String {
    format!("\"{}\" {}", m.command, m.args.join(" "))
}

/// The config block the JSON-shaped clients read, laid out key by key because
/// serde_json sorts object keys and a snippet that reorders its own keys looks
/// like a different config from the one in the documentation.
fn servers(m: &McpInfo) -> String {
    let args = if m.args.is_empty() {
        "[]".to_string()
    } else {
        let lines = m.args.iter().map(|a| format!("        {}", quoted(a))).collect::<Vec<_>>().join(",\n");
        format!("[\n{lines}\n      ]")
    };
    format!(
        "{{\n  \"mcpServers\": {{\n    \"aigraph\": {{\n      \"command\": {},\n      \"args\": {args}\n    }}\n  }}\n}}",
        quoted(&m.command),
    )
}

fn vs_code(m: &McpInfo) -> String {
    let args = m.args.iter().map(|a| quoted(a)).collect::<Vec<_>>().join(",");
    format!(
        "code --add-mcp '{{\"name\":\"aigraph\",\"command\":{},\"args\":[{args}]}}'",
        quoted(&m.command),
    )
}

/// One agent the app knows how to be connected to.
#[derive(Clone, Copy)]
struct Agent {
    id: &'static str,
    name: &'static str,
    /// Where the snippet goes, said plainly.
    where_: &'static str,
    snippet: fn(&McpInfo) -> String,
    /// Can this agent also become the app's model, through its CLI?
    as_model: bool,
}

const AGENTS: [Agent; 8] = [
    Agent {
        id: "claude-code",
        name: "Claude Code",
        where_: "Run in a terminal:",
        snippet: |m| format!("claude mcp add --scope user aigraph -- {}", shell(m)),
        as_model: true,
    },
    Agent {
        id: "claude-desktop",
        name: "Claude Desktop",
        where_: "Settings → Developer → Edit Config, merge this into claude_desktop_config.json, then restart Claude:",
        snippet: servers,
        as_model: false,
    },
    Agent {
        id: "codex",
        name: "Codex",
        where_: "Run in a terminal (or add the same under [mcp_servers.aigraph] in ~/.codex/config.toml):",
        snippet: |m| format!("codex mcp add aigraph -- {}", shell(m)),
        as_model: true,
    },
    Agent {
        id: "gemini",
        name: "Gemini CLI",
        where_: "Run in a terminal (or add under mcpServers in ~/.gemini/settings.json):",
        snippet: |m| format!("gemini mcp add --scope user aigraph {}", shell(m)),
        as_model: true,
    },
    Agent {
        id: "cursor",
        name: "Cursor",
        where_: "Settings → MCP → Add new global MCP server, or put this in ~/.cursor/mcp.json:",
        snippet: servers,
        as_model: false,
    },
    Agent {
        id: "vscode",
        name: "VS Code",
        where_: "Run in a terminal — Copilot's agent mode then lists AIgraph's tools:",
        snippet: vs_code,
        as_model: false,
    },
    Agent {
        id: "windsurf",
        name: "Windsurf",
        where_: "Cascade → MCP servers → View raw config (~/.codeium/windsurf/mcp_config.json):",
        snippet: servers,
        as_model: false,
    },
    Agent {
        id: "other",
        name: "Other",
        where_: "Any MCP client: a stdio server started with this command:",
        snippet: shell,
        as_model: false,
    },
];

fn agent_for(id: &str) -> Agent {
    AGENTS.iter().find(|a| a.id == id).copied().unwrap_or(AGENTS[0])
}

#[component]
pub fn Agents(
    /// Whether the `claude` CLI is on this machine, in which case it can be
    /// the model as well as a client.
    #[prop(optional)]
    claude_cli: bool,
) -> impl IntoView {
    let info = RwSignal::new(None::<McpInfo>);
    let error = RwSignal::new(None::<String>);
    let pick = RwSignal::new(AGENTS[0].id);
    let copied = RwSignal::new(false);

    leptos::task::spawn_local(async move {
        match call::<McpInfo>("mcp_info").await {
            Ok(i) => {
                let _ = info.try_set(Some(i));
            }
            Err(e) => {
                let _ = error.try_set(Some(e));
            }
        }
    });

    view! {
        <section class="local-servers agents">
            <div class="local-servers-head">
                <h3 class="section">"Agents"</h3>
                <span class="local-servers-status">
                    <span class="tag">"MCP"</span>
                    {claude_cli.then(|| view! { <span class="tag ready">"claude CLI found"</span> })}
                </span>
            </div>
            <p class="blurb">
                "Let Claude, Codex, Gemini and other agents search your ideas, read conversations and file new notes. Notes they add wait to be mapped, like an import — nothing becomes an idea without you."
            </p>
            <div class="agent-tabs" role="tablist">
                <For each=move || AGENTS.to_vec() key=|a| a.id let:a>
                    <button
                        type="button"
                        role="tab"
                        aria-selected=move || (pick.get() == a.id).to_string()
                        class=move || if pick.get() == a.id { "btn on" } else { "btn" }
                        on:click=move |_| {
                            pick.set(a.id);
                            copied.set(false);
                        }
                    >
                        {a.name}
                    </button>
                </For>
            </div>
            {move || error.get().map(|e| view! { <p class="blurb warn">{e}</p> })}
            {move || {
                info.get().map(|m| {
                    let agent = agent_for(&pick.get());
                    let text = (agent.snippet)(&m);
                    let to_copy = text.clone();
                    view! {
                        <p class="blurb">{agent.where_}</p>
                        <div class="agent-snippet">
                            <pre>{text}</pre>
                            <button
                                type="button"
                                class="btn"
                                on:click=move |_| {
                                    copy_text(&to_copy);
                                    copied.set(true);
                                }
                            >
                                {move || if copied.get() { "Copied" } else { "Copy" }}
                            </button>
                        </div>
                        <p class="blurb">
                            "Then ask it something like "
                            <i>"\"what have I said about sleep in AIgraph?\""</i>
                            " or "
                            <i>"\"save this to AIgraph\""</i>
                            "."
                        </p>
                        {agent.as_model.then(|| {
                            let name = agent.name;
                            view! {
                                <p class="blurb">
                                    <b>"Use it as the model too."</b>
                                    " Ask " {name} " "
                                    <i>"\"make yourself AIgraph's model\""</i>
                                    " and chat and reading both switch to its CLI, on your "
                                    {name} " subscription. Or pick it under " <b>"Cloud"</b>
                                    " here. Your conversations then go through it."
                                </p>
                            }
                        })}
                    }
                })
            }}
        </section>
    }
}
