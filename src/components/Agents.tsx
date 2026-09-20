import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

/** The app's own binary, and the flag that makes it an MCP server. */
interface McpInfo {
  command: string;
  args: string[];
}

interface Agent {
  id: string;
  name: string;
  /** Where the snippet goes, said plainly. */
  where: string;
  snippet: (m: McpInfo) => string;
  /** Can this agent also become the app's model, through its CLI? */
  asModel?: boolean;
}

const shell = (m: McpInfo) => `"${m.command}" ${m.args.join(" ")}`;
const servers = (m: McpInfo) =>
  JSON.stringify({ mcpServers: { aigraph: { command: m.command, args: m.args } } }, null, 2);

const AGENTS: Agent[] = [
  {
    id: "claude-code",
    name: "Claude Code",
    where: "Run in a terminal:",
    snippet: (m) => `claude mcp add --scope user aigraph -- ${shell(m)}`,
    asModel: true,
  },
  {
    id: "claude-desktop",
    name: "Claude Desktop",
    where:
      "Settings → Developer → Edit Config, merge this into claude_desktop_config.json, then restart Claude:",
    snippet: servers,
  },
  {
    id: "codex",
    name: "Codex",
    where: "Run in a terminal (or add the same under [mcp_servers.aigraph] in ~/.codex/config.toml):",
    snippet: (m) => `codex mcp add aigraph -- ${shell(m)}`,
    asModel: true,
  },
  {
    id: "gemini",
    name: "Gemini CLI",
    where: "Run in a terminal (or add under mcpServers in ~/.gemini/settings.json):",
    snippet: (m) => `gemini mcp add --scope user aigraph ${shell(m)}`,
    asModel: true,
  },
  {
    id: "cursor",
    name: "Cursor",
    where: "Settings → MCP → Add new global MCP server, or put this in ~/.cursor/mcp.json:",
    snippet: servers,
  },
  {
    id: "vscode",
    name: "VS Code",
    where: "Run in a terminal — Copilot's agent mode then lists AIgraph's tools:",
    snippet: (m) =>
      `code --add-mcp '${JSON.stringify({ name: "aigraph", command: m.command, args: m.args })}'`,
  },
  {
    id: "windsurf",
    name: "Windsurf",
    where: "Cascade → MCP servers → View raw config (~/.codeium/windsurf/mcp_config.json):",
    snippet: servers,
  },
  {
    id: "other",
    name: "Other",
    where: "Any MCP client: a stdio server started with this command:",
    snippet: shell,
  },
];

/**
 * Connecting an outside agent to the map. The app's own binary is the MCP
 * server, so the snippets carry its real path rather than a placeholder.
 */
export default function Agents({ claudeCli = false }: { claudeCli?: boolean }) {
  const [info, setInfo] = useState<McpInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pick, setPick] = useState(AGENTS[0].id);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    invoke<McpInfo>("mcp_info").then(setInfo, (e) => setError(String(e)));
  }, []);

  const agent = AGENTS.find((a) => a.id === pick) ?? AGENTS[0];
  const text = info ? agent.snippet(info) : "";

  return (
    <section className="local-servers agents">
      <div className="local-servers-head">
        <h3 className="section">Agents</h3>
        <span className="local-servers-status">
          <span className="tag">MCP</span>
          {claudeCli && <span className="tag ready">claude CLI found</span>}
        </span>
      </div>
      <p className="blurb">
        Let Claude, Codex, Gemini and other agents search your ideas, read conversations and
        file new notes. Notes they add wait to be read, like an import — nothing becomes an idea
        without you.
      </p>
      <div className="agent-tabs" role="tablist">
        {AGENTS.map((a) => (
          <button
            key={a.id}
            type="button"
            role="tab"
            aria-selected={a.id === pick}
            className={a.id === pick ? "btn on" : "btn"}
            onClick={() => {
              setPick(a.id);
              setCopied(false);
            }}
          >
            {a.name}
          </button>
        ))}
      </div>
      {error && <p className="blurb warn">{error}</p>}
      {info && (
        <>
          <p className="blurb">{agent.where}</p>
          <div className="agent-snippet">
            <pre>{text}</pre>
            <button
              type="button"
              className="btn"
              onClick={() => {
                void navigator.clipboard.writeText(text);
                setCopied(true);
              }}
            >
              {copied ? "Copied" : "Copy"}
            </button>
          </div>
          <p className="blurb">
            Then ask it something like <i>"what have I said about sleep in AIgraph?"</i> or{" "}
            <i>"save this to AIgraph"</i>.
          </p>
          {agent.asModel && (
            <p className="blurb">
              <b>Use it as the model too.</b> Ask {agent.name}{" "}
              <i>"make yourself AIgraph's model"</i> and chat and reading both switch to its CLI,
              on your {agent.name} subscription. Or pick it under <b>Cloud</b> here. Your
              conversations then go through it.
            </p>
          )}
        </>
      )}
    </section>
  );
}
