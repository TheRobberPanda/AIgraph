//! Claude through the `claude` command-line tool.
//!
//! The point of this provider is people who pay for Claude Pro or Max and have
//! no API key. MCP cannot do this — it carries tools, not inference — but the
//! CLI authenticates against the same subscription, so shelling out to it works.
//!
//! **Stated plainly because it should be:** this rides a subscription intended
//! for interactive use, and Anthropic could reasonably tighten that at any time.
//! It is never the default, and the README says so too.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde::Deserialize;
use tokio::io::AsyncWriteExt;

use super::types::ChatRequest;
use super::{quiet_command, ChatProvider, ChunkKind, IdeaExtractor, LlmError};

/// How long an answer about whether a CLI is installed is believed. The model
/// picker asks every few seconds, and a real look starts a program of a few
/// hundred megabytes.
const PRESENCE_TTL: Duration = Duration::from_secs(60);

/// Which agent's command-line tool does the answering. Codex and Gemini ride
/// a ChatGPT or Google subscription the same way `claude` rides Claude's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cli {
    Claude,
    Codex,
    Gemini,
}

impl Cli {
    pub fn program(self) -> &'static str {
        match self {
            Cli::Claude => "claude",
            Cli::Codex => "codex",
            Cli::Gemini => "gemini",
        }
    }
}

pub struct ClaudeCli {
    /// The model to pass through, or None for whatever the CLI defaults to.
    model: Option<String>,
    cli: Cli,
}

impl ClaudeCli {
    pub fn new(model: Option<String>) -> Self {
        Self::of(Cli::Claude, model)
    }

    pub fn of(cli: Cli, model: Option<String>) -> Self {
        Self { model, cli }
    }

    /// Is the CLI on PATH? The UI hides this provider entirely when it is not,
    /// rather than offering something that cannot work.
    pub fn is_available() -> bool {
        Self::has(Cli::Claude)
    }

    pub fn has(cli: Cli) -> bool {
        static SEEN: Mutex<[Option<(Instant, bool)>; 3]> = Mutex::new([None; 3]);
        let seen = SEEN.lock().unwrap_or_else(|e| e.into_inner())[cli as usize];
        if let Some((at, there)) = seen {
            if at.elapsed() < PRESENCE_TTL {
                return there;
            }
        }
        let there = quiet_command(cli.program())
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        SEEN.lock().unwrap_or_else(|e| e.into_inner())[cli as usize] =
            Some((Instant::now(), there));
        there
    }

    /// Run one prompt through `claude -p`.
    ///
    /// The prompt goes in on stdin rather than as an argument: transcripts run to
    /// tens of kilobytes and would blow past the command-line length limit.
    async fn run(&self, prompt: &str, system: Option<&str>) -> Result<String, LlmError> {
        if self.cli != Cli::Claude {
            return self.run_other(prompt, system).await;
        }
        let mut cmd = tokio::process::Command::from(quiet_command("claude"));
        cmd.arg("-p")
            .arg("--output-format")
            .arg("json")
            .kill_on_drop(true)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if let Some(model) = &self.model {
            cmd.arg("--model").arg(model);
        }
        if let Some(system) = system {
            cmd.arg("--append-system-prompt").arg(system);
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| LlmError::Unavailable(format!("could not run `claude`: {e}")))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(prompt.as_bytes())
                .await
                .map_err(|e| LlmError::Transport(e.to_string()))?;
            stdin.shutdown().await.map_err(|e| LlmError::Transport(e.to_string()))?;
        }

        let out = child.wait_with_output().await.map_err(|e| LlmError::Transport(e.to_string()))?;

        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(LlmError::Transport(format!(
                "`claude` exited with {}: {}",
                out.status,
                err.trim()
            )));
        }

        #[derive(Deserialize)]
        struct Envelope {
            #[serde(default)]
            result: Option<String>,
            #[serde(default)]
            is_error: bool,
        }

        let stdout = String::from_utf8_lossy(&out.stdout);
        match serde_json::from_str::<Envelope>(stdout.trim()) {
            Ok(env) if !env.is_error => Ok(env.result.unwrap_or_default()),
            Ok(_) => Err(LlmError::BadOutput(
                env_error(&stdout).unwrap_or_else(|| "the CLI reported an error".into()),
            )),
            // Older CLI builds, or a non-JSON mode, print the answer directly.
            Err(_) => Ok(stdout.to_string()),
        }
    }
}

impl ClaudeCli {
    /// Codex and Gemini: prompt on stdin, the answer alone on stdout. Neither
    /// takes a separate system prompt, so it goes in front. Run from the temp
    /// directory so an agent has no project around it to go poking at.
    async fn run_other(&self, prompt: &str, system: Option<&str>) -> Result<String, LlmError> {
        let program = self.cli.program();
        let mut cmd = tokio::process::Command::from(quiet_command(program));
        if self.cli == Cli::Codex {
            cmd.arg("exec").arg("--skip-git-repo-check");
        }
        if let Some(model) = &self.model {
            cmd.arg("-m").arg(model);
        }
        if self.cli == Cli::Codex {
            cmd.arg("-");
        }
        cmd.current_dir(std::env::temp_dir())
            .kill_on_drop(true)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let mut child = cmd
            .spawn()
            .map_err(|e| LlmError::Unavailable(format!("could not run `{program}`: {e}")))?;
        let full = match system {
            Some(sys) => format!("{sys}\n\n{prompt}"),
            None => prompt.to_string(),
        };
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(full.as_bytes())
                .await
                .map_err(|e| LlmError::Transport(e.to_string()))?;
            stdin.shutdown().await.map_err(|e| LlmError::Transport(e.to_string()))?;
        }
        let out = child.wait_with_output().await.map_err(|e| LlmError::Transport(e.to_string()))?;
        if !out.status.success() {
            let err = String::from_utf8_lossy(&out.stderr);
            return Err(LlmError::Transport(format!(
                "`{program}` exited with {}: {}",
                out.status,
                err.trim()
            )));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    fn id(&self) -> String {
        let prefix = match self.cli {
            Cli::Claude => "claude-cli",
            Cli::Codex => "codex-cli",
            Cli::Gemini => "gemini-cli",
        };
        format!("{prefix}/{}", self.model.as_deref().unwrap_or("default"))
    }
}

fn env_error(raw: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(raw.trim())
        .ok()?
        .get("result")?
        .as_str()
        .map(|s| s.to_string())
}

#[async_trait]
impl ChatProvider for ClaudeCli {
    async fn chat_stream(
        &self,
        req: &ChatRequest,
        on_chunk: &(dyn for<'a> Fn(ChunkKind, &'a str) + Send + Sync),
    ) -> Result<String, LlmError> {
        // The CLI takes a single prompt, not a message list, so the conversation
        // is flattened. Speaker markers are the only addition — no instructions,
        // no persona — because without them a multi-turn exchange reads as one
        // undifferentiated block.
        let prompt = req
            .messages
            .iter()
            .map(|m| match m.role {
                super::types::Role::User => format!("Human: {}", m.content),
                super::types::Role::Assistant => format!("Assistant: {}", m.content),
            })
            .collect::<Vec<_>>()
            .join("\n\n");

        // Stop ends the wait; `kill_on_drop` takes the process down with it.
        let ticket = super::cancel::start();
        let reply = tokio::select! {
            reply = self.run(&prompt, req.system.as_deref()) => reply?,
            _ = ticket.stopped() => return Ok(String::new()),
        };
        // No token stream from the CLI, so the whole reply arrives at once.
        on_chunk(ChunkKind::Content, &reply);
        Ok(reply)
    }

    fn model_id(&self) -> String {
        self.id()
    }
}

#[async_trait]
impl IdeaExtractor for ClaudeCli {
    async fn extract(
        &self,
        transcript: &str,
        known_tags: &[String],
    ) -> Result<crate::extract::prompt::Extracted, LlmError> {
        let raw = self
            .run(&crate::extract::prompt::build_with_tags(transcript, known_tags), None)
            .await?;
        crate::extract::prompt::parse(&raw)
    }

    async fn judge(&self, prompt: &str, _schema: serde_json::Value) -> Result<String, LlmError> {
        // No schema enforcement through the CLI, so the parsers' leniency about
        // chatty wrappers is doing the work here.
        self.run(prompt, None).await
    }

    fn model_id(&self) -> String {
        self.id()
    }
}
