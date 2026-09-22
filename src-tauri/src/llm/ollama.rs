//! Ollama provider — the local default.
//!
//! Used for both chat and extraction. Extraction defaults here so that turning
//! your thinking into a graph never costs money or leaves the machine,
//! regardless of which model you chose to talk to.

use async_trait::async_trait;
use futures_util::StreamExt;
use serde::Deserialize;

use super::types::{ChatRequest, Message, Role};
use super::{ChatProvider, ChunkKind, IdeaExtractor, LlmError};

pub const DEFAULT_HOST: &str = "http://127.0.0.1:11434";

/// How long Ollama holds the model, and how much context it allocates.
///
/// Pinned from settings like the language is, for the same reason: requests
/// are built far from anything that holds the settings file.
struct Pinned {
    keep_alive: i64,
    num_ctx: u32,
}

static PINNED: std::sync::RwLock<Pinned> =
    std::sync::RwLock::new(Pinned { keep_alive: 30 * 60, num_ctx: 8192 });

/// Called wherever settings are loaded or saved.
pub fn pin_runtime(rt: &crate::settings::Runtime) {
    if let Ok(mut p) = PINNED.write() {
        // Ollama's own default unloads after five idle minutes, so the next
        // note waits for a cold load. Half an hour covers a working session.
        p.keep_alive = 30 * 60;
        p.num_ctx = rt.ollama_context.max(2048);
    }
}

/// Fill in `keep_alive` and `options.num_ctx`, keeping any other options.
///
/// The same context on every request, chat and extraction alike: a size that
/// differs from the loaded one makes Ollama reload the model to change it.
fn apply_pinned(body: &mut serde_json::Value) {
    let (keep_alive, num_ctx) =
        PINNED.read().map(|p| (p.keep_alive, p.num_ctx)).unwrap_or((30 * 60, 8192));
    body["keep_alive"] = serde_json::json!(keep_alive);
    if !body["options"].is_object() {
        body["options"] = serde_json::json!({});
    }
    body["options"]["num_ctx"] = serde_json::json!(num_ctx);
}

pub struct Ollama {
    host: String,
    model: String,
    http: reqwest::Client,
}

impl Ollama {
    pub fn new(host: impl Into<String>, model: impl Into<String>) -> Self {
        Self { host: host.into(), model: model.into(), http: reqwest::Client::new() }
    }

    /// Is the daemon up? Used to show a useful message instead of a failed call.
    pub async fn is_available(&self) -> bool {
        self.http
            .get(format!("{}/api/tags", self.host))
            .send()
            .await
            .map(|r| r.status().is_success())
            .unwrap_or(false)
    }
}

#[derive(Deserialize)]
struct ChatChunk {
    #[serde(default)]
    message: Option<ChunkMessage>,
    #[serde(default)]
    done: bool,
}

#[derive(Deserialize)]
struct ChunkMessage {
    #[serde(default)]
    content: String,
    /// Ollama's equivalent of `reasoning_content` for reasoning models.
    #[serde(default)]
    thinking: Option<String>,
}

#[async_trait]
impl ChatProvider for Ollama {
    async fn chat_stream(
        &self,
        req: &ChatRequest,
        on_chunk: &(dyn for<'a> Fn(ChunkKind, &'a str) + Send + Sync),
    ) -> Result<String, LlmError> {
        let prompt_chars = req.messages.iter().map(|m| m.content.chars().count()).sum::<usize>()
            + req.system.as_ref().map_or(0, |s| s.chars().count());
        crate::llm::wire::begin(&req.model, prompt_chars, true);
        let result = self.chat_stream_logged(req, on_chunk).await;
        crate::llm::wire::end(&match &result {
            Ok(_) => "finished".to_string(),
            Err(e) => format!("failed ({e})"),
        });
        result
    }

    fn model_id(&self) -> String {
        format!("ollama/{}", self.model)
    }
}

impl Ollama {
    /// `chat_stream`, between its debug-log start and end.
    async fn chat_stream_logged(
        &self,
        req: &ChatRequest,
        on_chunk: &(dyn for<'a> Fn(ChunkKind, &'a str) + Send + Sync),
    ) -> Result<String, LlmError> {
        // Ollama's chat endpoint takes the system prompt as an ordinary leading
        // message with role "system" — there is no separate top-level field.
        let mut messages = Vec::with_capacity(req.messages.len() + 1);
        if let Some(system) = &req.system {
            messages.push(serde_json::json!({ "role": "system", "content": system }));
        }
        messages.extend(req.messages.iter().map(|m| {
            serde_json::json!({
                "role": match m.role { Role::User => "user", Role::Assistant => "assistant" },
                "content": m.content,
            })
        }));
        // The reasoning switch in Settings, which is off unless someone turns
        // it on. Left unsent, a thinking model on Ollama thinks every time.
        let body = |think: bool| {
            let mut b = serde_json::json!({
                "model": req.model,
                "messages": messages,
                "stream": true,
            });
            if think {
                b["think"] = serde_json::json!(req.reasoning);
            }
            apply_pinned(&mut b);
            b
        };

        let send = |body: serde_json::Value| async move {
            self.http.post(format!("{}/api/chat", self.host)).json(&body).send().await.map_err(
                |e| {
                    if e.is_connect() {
                        LlmError::Unavailable(format!(
                            "Ollama is not reachable at {}. Is it running?",
                            self.host
                        ))
                    } else {
                        LlmError::Transport(e.to_string())
                    }
                },
            )
        };

        let mut resp = send(body(true)).await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let detail = resp.text().await.unwrap_or_default();
            // Older Ollama, or a model without the capability, can refuse the
            // field outright. Such a model does not think anyway, so ask
            // again without it.
            if !detail.contains("thinking") {
                return Err(LlmError::Transport(format!("{status}: {detail}")));
            }
            resp = send(body(false)).await?;
        }

        if !resp.status().is_success() {
            let status = resp.status();
            let detail = resp.text().await.unwrap_or_default();
            return Err(LlmError::Transport(format!("{status}: {detail}")));
        }

        // Ollama streams newline-delimited JSON. Chunks split anywhere, so
        // buffer until a newline rather than assuming one object per frame.
        let mut full = String::new();
        let mut buf = String::new();
        let mut stream = resp.bytes_stream();

        while let Some(chunk) = stream.next().await {
            let bytes = chunk.map_err(|e| LlmError::Transport(e.to_string()))?;
            crate::llm::wire::bytes(bytes.len());
            buf.push_str(&String::from_utf8_lossy(&bytes));

            while let Some(nl) = buf.find('\n') {
                let line: String = buf.drain(..=nl).collect();
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let parsed: ChatChunk = serde_json::from_str(line)
                    .map_err(|e| LlmError::BadOutput(format!("{e}: {line}")))?;
                if let Some(m) = parsed.message {
                    if let Some(thinking) = m.thinking.as_deref() {
                        if !thinking.is_empty() {
                            crate::llm::wire::token(true, thinking);
                            on_chunk(ChunkKind::Reasoning, thinking);
                        }
                    }
                    if !m.content.is_empty() {
                        crate::llm::wire::token(false, &m.content);
                        on_chunk(ChunkKind::Content, &m.content);
                        full.push_str(&m.content);
                    }
                }
                if parsed.done {
                    return Ok(full);
                }
            }
        }

        Ok(full)
    }
}

#[async_trait]
impl IdeaExtractor for Ollama {
    async fn extract(
        &self,
        transcript: &str,
        known_categories: &[String],
    ) -> Result<crate::extract::prompt::Extracted, LlmError> {
        let raw = self
            .structured(
                &crate::extract::prompt::build_with_categories(transcript, known_categories),
                crate::extract::prompt::json_schema(),
            )
            .await?;
        crate::extract::prompt::parse(&raw)
    }

    async fn judge(&self, prompt: &str, schema: serde_json::Value) -> Result<String, LlmError> {
        self.structured(prompt, schema).await
    }

    fn model_id(&self) -> String {
        format!("ollama/{}", self.model)
    }
}

impl Ollama {
    /// One schema-constrained, reasoning-free JSON call.
    ///
    /// A *separate* conversation object, built from scratch each time. Nothing
    /// here is reachable from the user's chat context — extraction and
    /// reconciliation both depend on that isolation.
    async fn structured(
        &self,
        prompt: &str,
        schema: serde_json::Value,
    ) -> Result<String, LlmError> {
        let messages = vec![Message { role: Role::User, content: prompt.to_string() }];

        // Streamed, so a read reports how far it has got and shows in the
        // debug log. Unstreamed it said nothing for minutes, which the queue
        // could not tell from a hang.
        let mut body = serde_json::json!({
            "model": self.model,
            "messages": messages,
            "stream": true,
            "format": schema,
            // Same reason as the OpenAI-compatible path: a reasoning model left
            // to itself will think until the budget is gone and return nothing.
            "think": false,
            "options": { "temperature": 0.0, "num_predict": 4096 },
        });
        apply_pinned(&mut body);

        crate::llm::wire::begin(&self.model, prompt.chars().count(), true);
        let result = self.structured_stream(&body).await;
        crate::llm::wire::end(&match &result {
            Ok(_) => "finished".to_string(),
            Err(e) => format!("failed ({e})"),
        });
        let (content, thinking) = result?;

        if content.trim().is_empty() {
            let thought = thinking.as_str();
            return Err(LlmError::BadOutput(if thought.is_empty() {
                "the model returned an empty reply".into()
            } else {
                "the model produced only reasoning and never answered. Use a \
                 non-reasoning model for this."
                    .to_string()
            }));
        }

        Ok(content)
    }

    /// Send a streamed structured request; the answer and the reasoning, whole.
    async fn structured_stream(
        &self,
        body: &serde_json::Value,
    ) -> Result<(String, String), LlmError> {
        let resp = self
            .http
            .post(format!("{}/api/chat", self.host))
            .json(body)
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.to_string()))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let detail = resp.text().await.unwrap_or_default();
            return Err(LlmError::Transport(format!("{status}: {detail}")));
        }
        let mut content = String::new();
        let mut thinking = String::new();
        let mut buf = String::new();
        let mut stream = resp.bytes_stream();
        // Stop is heard even while the stream is quiet, so pressing Stop lands
        // immediately instead of waiting for the model to finish writing.
        let ticket = crate::llm::cancel::start();
        while let Some(chunk) = tokio::select! {
            next = stream.next() => next,
            _ = ticket.stopped() => return Ok((content, thinking)),
        } {
            let bytes = chunk.map_err(|e| LlmError::Transport(e.to_string()))?;
            crate::llm::wire::bytes(bytes.len());
            buf.push_str(&String::from_utf8_lossy(&bytes));
            while let Some(nl) = buf.find('\n') {
                let line: String = buf.drain(..=nl).collect();
                let line = line.trim();
                if line.is_empty() {
                    continue;
                }
                let parsed: ChatChunk = serde_json::from_str(line)
                    .map_err(|e| LlmError::BadOutput(format!("{e}: {line}")))?;
                if let Some(m) = parsed.message {
                    if let Some(t) = m.thinking.as_deref().filter(|t| !t.is_empty()) {
                        crate::llm::wire::token(true, t);
                        crate::llm::pulse::touch();
                        thinking.push_str(t);
                    }
                    if !m.content.is_empty() {
                        crate::llm::wire::token(false, &m.content);
                        crate::llm::pulse::bump(m.content.chars().count());
                        content.push_str(&m.content);
                    }
                }
                if parsed.done {
                    return Ok((content, thinking));
                }
            }
        }
        Ok((content, thinking))
    }

    /// Models pulled locally, with what `/api/tags` says about each: size on
    /// disk, parameter count, quantisation and family.
    pub async fn list_models_detailed(
        &self,
    ) -> Result<Vec<super::openai_compat::ModelInfo>, LlmError> {
        use super::openai_compat::{ModelDetails, ModelInfo, ModelKind};
        #[derive(Deserialize)]
        struct Tags {
            models: Vec<Tag>,
        }
        #[derive(Deserialize)]
        struct Tag {
            name: String,
            #[serde(default)]
            size: Option<u64>,
            #[serde(default)]
            details: Option<TagDetails>,
        }
        #[derive(Deserialize)]
        struct TagDetails {
            #[serde(default)]
            format: Option<String>,
            #[serde(default)]
            family: Option<String>,
            #[serde(default)]
            parameter_size: Option<String>,
            #[serde(default)]
            quantization_level: Option<String>,
        }

        let tags: Tags = self
            .http
            .get(format!("{}/api/tags", self.host))
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.to_string()))?
            .json()
            .await
            .map_err(|e| LlmError::BadOutput(e.to_string()))?;
        Ok(tags
            .models
            .into_iter()
            .map(|m| {
                let d = m.details;
                ModelInfo {
                    id: m.name,
                    loaded: None,
                    kind: ModelKind::Chat,
                    details: ModelDetails {
                        size: m.size,
                        params: d.as_ref().and_then(|d| d.parameter_size.clone()),
                        quant: d.as_ref().and_then(|d| d.quantization_level.clone()),
                        family: d.as_ref().and_then(|d| d.family.clone()),
                        format: d.and_then(|d| d.format),
                        ..Default::default()
                    },
                }
            })
            .collect())
    }

    /// Models pulled locally. Parity with the OpenAI-compatible provider so the
    /// UI can offer one model picker regardless of which server is behind it.
    pub async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        #[derive(Deserialize)]
        struct Tags {
            models: Vec<Tag>,
        }
        #[derive(Deserialize)]
        struct Tag {
            name: String,
        }

        let tags: Tags = self
            .http
            .get(format!("{}/api/tags", self.host))
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.to_string()))?
            .json()
            .await
            .map_err(|e| LlmError::BadOutput(e.to_string()))?;
        Ok(tags.models.into_iter().map(|m| m.name).collect())
    }
}
