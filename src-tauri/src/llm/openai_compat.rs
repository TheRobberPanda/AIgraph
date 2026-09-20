//! OpenAI-compatible provider.
//!
//! One implementation covers every server that speaks `/v1/chat/completions`:
//! **LM Studio** and llama.cpp locally, OpenAI / OpenRouter / Groq remotely. The
//! only differences are the base URL and whether an API key is attached, so
//! there is no reason for LM Studio to be a separate code path from Ollama's —
//! both are just a local server behind the same two traits.

use async_trait::async_trait;
use base64::Engine;
use futures_util::StreamExt;
use serde::Deserialize;

use super::types::{ChatRequest, Message, Role};
use super::{ChatProvider, ChunkKind, IdeaExtractor, LlmError};

/// LM Studio's default local server address.
pub const LM_STUDIO_HOST: &str = "http://127.0.0.1:1234/v1";

/// What a model is good for. An embedding model cannot chat, and offering one
/// as a chat model is a guaranteed dead end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ModelKind {
    Chat,
    Embedding,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct ModelInfo {
    pub id: String,
    /// `None` when the server doesn't report load state (remote APIs).
    pub loaded: Option<bool>,
    pub kind: ModelKind,
    /// What the server says about the weights, where it says anything.
    pub details: ModelDetails,
}

/// The facts that decide a local pick: how big, how squeezed, how much it
/// can hold. Every field is optional — each server reports a different subset.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct ModelDetails {
    /// Bytes on disk.
    pub size: Option<u64>,
    /// "8B", "70.6B" — as the server spells it.
    pub params: Option<String>,
    /// "Q4_K_M", "4bit".
    pub quant: Option<String>,
    /// The longest context the weights support, in tokens.
    pub context: Option<u64>,
    /// "llama", "qwen2", "gemma3".
    pub family: Option<String>,
    /// "gguf", "mlx".
    pub format: Option<String>,
    /// Takes images as well as text.
    pub vision: bool,
}

pub struct OpenAiCompat {
    base_url: String,
    model: String,
    api_key: Option<String>,
    /// Shown in errors and stored on evidence rows, so a bad batch of ideas can
    /// be traced to the thing that produced it.
    label: String,
    http: reqwest::Client,
    /// An OpenRouter endpoint this client may use and no other — set only to
    /// time one provider, never for conversation.
    only: Option<String>,
}

/// Which of OpenRouter's providers each model is sent to, as chosen in the
/// route panel: an endpoint tag ("novita/bf16") to prefer, or "sort:price",
/// "sort:throughput" or "sort:latency" to have the router rank them. A model
/// not named here goes wherever OpenRouter sends it.
///
/// Held here rather than threaded through, for the same reason as the pinned
/// language: clients are built in a dozen places that know nothing of settings.
static ROUTES: std::sync::RwLock<std::collections::BTreeMap<String, String>> =
    std::sync::RwLock::new(std::collections::BTreeMap::new());

/// Point OpenRouter models at their chosen providers. Called when settings
/// are loaded or saved.
pub fn pin_router_routes(routes: std::collections::BTreeMap<String, String>) {
    if let Ok(mut r) = ROUTES.write() {
        *r = routes;
    }
}

impl OpenAiCompat {
    pub fn new(
        base_url: impl Into<String>,
        model: impl Into<String>,
        api_key: Option<String>,
        label: impl Into<String>,
    ) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            model: model.into(),
            api_key,
            label: label.into(),
            http: long_read_client(),
            only: None,
        }
    }

    /// Send every request to one OpenRouter endpoint, with no fallback — so a
    /// measurement is of that provider and not whichever one stood in for it.
    pub fn only_through(mut self, tag: impl Into<String>) -> Self {
        self.only = Some(tag.into());
        self
    }

    /// Add the provider preference to an OpenRouter request, merged into any
    /// the request already carries.
    fn route(&self, body: &mut serde_json::Value) {
        if self.label != "openrouter" {
            return;
        }
        let mut prefs = body.get("provider").cloned().unwrap_or_else(|| serde_json::json!({}));
        if let Some(tag) = &self.only {
            prefs["only"] = serde_json::json!([tag]);
            prefs["allow_fallbacks"] = serde_json::json!(false);
        } else {
            let chosen = ROUTES.read().ok().and_then(|r| r.get(&self.model).cloned());
            match chosen.as_deref() {
                None | Some("") => {}
                Some(sort) if sort.starts_with("sort:") => {
                    prefs["sort"] = serde_json::json!(&sort["sort:".len()..]);
                }
                // Preferred, not required: if it is down, the router falls back
                // rather than the conversation failing.
                Some(tag) => prefs["order"] = serde_json::json!([tag]),
            }
        }
        if prefs.as_object().is_some_and(|o| !o.is_empty()) {
            body["provider"] = prefs;
        }
    }

    /// LM Studio with its default local server, no key needed.
    pub fn lm_studio(model: impl Into<String>) -> Self {
        Self::new(LM_STUDIO_HOST, model, None, "lmstudio")
    }

    fn post(&self, path: &str) -> reqwest::RequestBuilder {
        let req = self.http.post(format!("{}{path}", self.base_url));
        match &self.api_key {
            Some(k) => req.bearer_auth(k),
            None => req,
        }
    }

    pub async fn is_available(&self) -> bool {
        let req = self.http.get(format!("{}/models", self.base_url));
        let req = match &self.api_key {
            Some(k) => req.bearer_auth(k),
            None => req,
        };
        req.send().await.map(|r| r.status().is_success()).unwrap_or(false)
    }

    /// Richer model listing, via LM Studio's own endpoint.
    ///
    /// `/v1/models` is the OpenAI-compatible listing, and it reports every
    /// *downloaded* model with no indication of whether it is loaded or even
    /// what it is. Picking from it blindly gets you an embedding model or a 30B
    /// that won't fit, and the failure surfaces much later as a hang.
    ///
    /// `/api/v0/models` is LM Studio-specific and carries `state` and `type`.
    /// Returns `None` for servers that don't have it (OpenAI, OpenRouter, …),
    /// so callers fall back to the plain listing.
    pub async fn list_models_detailed(&self) -> Option<Vec<ModelInfo>> {
        #[derive(Deserialize)]
        struct Models {
            data: Vec<Model>,
        }
        #[derive(Deserialize)]
        struct Model {
            id: String,
            #[serde(default)]
            state: Option<String>,
            #[serde(default)]
            r#type: Option<String>,
            #[serde(default)]
            arch: Option<String>,
            #[serde(default)]
            quantization: Option<String>,
            #[serde(default)]
            max_context_length: Option<u64>,
            #[serde(default)]
            compatibility_type: Option<String>,
        }

        // This endpoint sits at the host root, not under /v1.
        let root = self.base_url.strip_suffix("/v1").unwrap_or(&self.base_url);
        let resp = self.http.get(format!("{root}/api/v0/models")).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let models: Models = resp.json().await.ok()?;

        Some(
            models
                .data
                .into_iter()
                .map(|m| ModelInfo {
                    loaded: m.state.as_deref().map(|s| s == "loaded"),
                    kind: match m.r#type.as_deref() {
                        Some("embeddings") => ModelKind::Embedding,
                        _ => ModelKind::Chat,
                    },
                    details: ModelDetails {
                        quant: m.quantization,
                        context: m.max_context_length,
                        family: m.arch,
                        format: m.compatibility_type,
                        vision: m.r#type.as_deref() == Some("vlm"),
                        ..Default::default()
                    },
                    id: m.id,
                })
                .collect(),
        )
    }

    /// Plain OpenAI-compatible listing. Ids only — no state, no type.
    pub async fn list_models(&self) -> Result<Vec<String>, LlmError> {
        #[derive(Deserialize)]
        struct Models {
            data: Vec<Model>,
        }
        #[derive(Deserialize)]
        struct Model {
            id: String,
        }

        let req = self.http.get(format!("{}/models", self.base_url));
        let req = match &self.api_key {
            Some(k) => req.bearer_auth(k),
            None => req,
        };
        let models: Models = req
            .send()
            .await
            .map_err(|e| LlmError::Transport(e.to_string()))?
            .json()
            .await
            .map_err(|e| LlmError::BadOutput(e.to_string()))?;
        Ok(models.data.into_iter().map(|m| m.id).collect())
    }

    fn connect_error(&self, e: &reqwest::Error) -> LlmError {
        if e.is_connect() {
            LlmError::Unavailable(format!(
                "{} is not reachable at {}. Is the server running?",
                self.label, self.base_url
            ))
        } else {
            LlmError::Transport(e.to_string())
        }
    }
}

#[derive(Deserialize)]
struct StreamChunk {
    #[serde(default)]
    choices: Vec<StreamChoice>,
    #[serde(default)]
    provider: Option<String>,
    /// Token counts, and on OpenRouter the price. Sent once, on the last frame.
    #[serde(default)]
    usage: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct StreamChoice {
    #[serde(default)]
    delta: Delta,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Deserialize, Default)]
struct Delta {
    #[serde(default)]
    content: Option<String>,
    /// LM Studio (and other OpenAI-compatible servers fronting reasoning models)
    /// stream chain-of-thought here, separately from `content`.
    #[serde(default)]
    reasoning_content: Option<String>,
    /// OpenRouter's name for the same thing. Unread, a reasoning model there
    /// showed nothing at all for however long it thought.
    #[serde(default)]
    reasoning: Option<String>,
}

/// What came back over a streamed response.
struct Streamed {
    content: String,
    finish_reason: Option<String>,
    /// Which of a router's providers answered, where it says.
    provider: Option<String>,
    /// The person pressed Stop. Distinct from finishing, and from failing.
    cancelled: bool,
    /// What the server said the call used, where it said.
    usage: Option<serde_json::Value>,
}

/// Consume a server-sent-event body, handing every fragment to `on_chunk`.
///
/// Lifted out of `chat_stream` so extraction can stream too. The two want
/// different things from the result — chat wants the text as it arrives,
/// extraction wants to know it is still alive — but the framing is identical,
/// and two copies of a hand-rolled SSE parser is one more than anybody should
/// have to keep correct.
///
/// `quiet_limit` gives up when the model has said nothing — no answer and no
/// reasoning — for that long. Bytes alone do not count: OpenRouter sends a
/// keep-alive comment every few seconds while its provider is stuck, so a
/// socket-level timeout never fires and the read waits forever on a request
/// nobody is working on. Chat passes None — a local model can take minutes to
/// read a long context before its first word, and a person is watching it.
async fn drain_sse(
    resp: reqwest::Response,
    on_chunk: &(dyn for<'a> Fn(ChunkKind, &'a str) + Send + Sync),
    quiet_limit: Option<std::time::Duration>,
) -> Result<Streamed, LlmError> {
    // Buffer across chunks — an event can split anywhere, including inside a
    // multibyte character, so decode only whole lines.
    let mut full = String::new();
    let mut finish_reason = None;
    let mut provider = None;
    let mut usage: Option<serde_json::Value> = None;
    let mut buf = Vec::<u8>::new();
    let mut stream = resp.bytes_stream();
    let ticket = crate::llm::cancel::start();
    // Since the request was answered, not since it was sent: the wait for the
    // status line is the connect timeout's business.
    let mut last_said = std::time::Instant::now();

    loop {
        // Stop is heard even while nothing is arriving; the check below then
        // returns what came before it.
        let next_or_stop = async {
            tokio::select! {
                next = stream.next() => Some(next),
                _ = ticket.stopped() => None,
            }
        };
        let next = match quiet_limit {
            None => next_or_stop.await,
            Some(limit) => {
                let left = limit.saturating_sub(last_said.elapsed());
                match tokio::time::timeout(left, next_or_stop).await {
                    Ok(next) => next,
                    Err(_) => {
                        let secs = limit.as_secs();
                        crate::llm::wire::note(format!(
                            "gave up: nothing from the model for {secs}s"
                        ));
                        // "timed out" is what `looks_transient` matches: a
                        // router may well send the next try to a provider
                        // that is actually working.
                        return Err(LlmError::Transport(format!(
                            "timed out: the model sent nothing for {secs}s"
                        )));
                    }
                }
            }
        };
        let chunk = match next {
            Some(Some(chunk)) => Some(chunk),
            Some(None) => break,
            // Stop, heard while the stream was quiet: handled just below.
            None => None,
        };
        // Stopped. Returning drops the body, which closes the connection,
        // which is what actually makes the server stop working — a flag that
        // only stopped this end reading would leave it filling a slot nobody
        // is listening to. What arrived before the stop is kept: the person
        // ended it, they did not hit an error.
        if ticket.cancelled() {
            return Ok(Streamed {
                content: full,
                finish_reason,
                provider,
                cancelled: true,
                usage: usage.clone(),
            });
        }
        let Some(chunk) = chunk else { continue };
        let chunk = chunk.map_err(|e| LlmError::Transport(e.to_string()))?;
        crate::llm::wire::bytes(chunk.len());
        buf.extend_from_slice(&chunk);

        // Walk the complete lines with a cursor and drop them in one pass at
        // the end. Draining line by line shifted the tail on every frame,
        // which is quadratic over a long stream.
        let mut start = 0;
        while let Some(rel) = buf[start..].iter().position(|&b| b == b'\n') {
            let nl = start + rel;
            let line_bytes = &buf[start..nl];
            start = nl + 1;
            let line = String::from_utf8_lossy(line_bytes);
            let line = line.trim();

            // ": OPENROUTER PROCESSING" and the like — the server keeping the
            // connection open while nothing is being written.
            if line.starts_with(':') {
                crate::llm::wire::ping();
                continue;
            }
            let Some(payload) = line.strip_prefix("data:") else {
                continue; // blank separators, other SSE fields
            };
            let payload = payload.trim();

            if payload == "[DONE]" {
                return Ok(Streamed {
                    content: full,
                    finish_reason,
                    provider,
                    cancelled: false,
                    usage: usage.clone(),
                });
            }
            if payload.is_empty() {
                continue;
            }

            // A failure can arrive mid-stream as a frame rather than a status,
            // the same way OpenRouter answers 200 with the error in the body.
            // Caught here so it reaches the retry ladder as a rejection rather
            // than as an unparseable frame nobody looks at.
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(payload) {
                if let Some(said) = error_in(&v) {
                    return Err(LlmError::Transport(said));
                }
            }

            // A malformed frame mid-stream should not throw away the reply
            // the user is already reading. Skip it and keep going.
            let Ok(parsed) = serde_json::from_str::<StreamChunk>(payload) else {
                tracing::debug!(frame = %payload, "skipping unparseable SSE frame");
                continue;
            };

            if parsed.provider.is_some() {
                provider = parsed.provider;
            }
            if parsed.usage.is_some() {
                usage = parsed.usage;
            }
            for choice in parsed.choices {
                if let Some(reason) = choice.finish_reason {
                    finish_reason = Some(reason);
                }
                // Shown, but deliberately not accumulated into `full`.
                if let Some(text) = choice.delta.reasoning_content.or(choice.delta.reasoning) {
                    if !text.is_empty() {
                        last_said = std::time::Instant::now();
                        crate::llm::wire::token(true, &text);
                        on_chunk(ChunkKind::Reasoning, &text);
                    }
                }
                if let Some(text) = choice.delta.content {
                    if !text.is_empty() {
                        last_said = std::time::Instant::now();
                        crate::llm::wire::token(false, &text);
                        on_chunk(ChunkKind::Content, &text);
                        full.push_str(&text);
                    }
                }
            }
        }
        // Drop every byte the cursors consumed; what remains is a partial line.
        buf.drain(..start);
    }

    Ok(Streamed { content: full, finish_reason, provider, cancelled: false, usage: usage.clone() })
}

/// The failure in a response body or a stream frame, if there is one.
///
/// The key being *present* is not the question. Several OpenAI-compatible
/// servers put `"error": null` in every ordinary chunk, so testing for the key
/// alone reads a perfectly good reply as a refusal — and a refusal is answered
/// by retrying more simply, which is how one wrong `is_some()` turned into
/// asking a reasoning model to extract with its reasoning left on.
fn error_in(v: &serde_json::Value) -> Option<String> {
    match v.get("error") {
        None | Some(serde_json::Value::Null) => None,
        Some(err) => Some(error_text(err)),
    }
}

/// The readable part of a provider's error object.
fn error_text(err: &serde_json::Value) -> String {
    let said = err
        .get("message")
        .and_then(|m| m.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| err.to_string());
    let code = err.get("code").and_then(|c| c.as_i64()).unwrap_or(400);
    format!("{code}: {said}")
}

/// Models that refused to answer with reasoning off, this run.
static REASONING_MANDATORY: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Whether this model has refused to answer without reasoning, so it is asked
/// with it on from the start instead of failing first every time.
pub fn reasoning_mandatory(model: &str) -> bool {
    REASONING_MANDATORY.lock().unwrap_or_else(|p| p.into_inner()).contains(model)
}

/// Note that this model will not answer with reasoning off.
fn remember_reasoning_mandatory(model: &str) {
    tracing::info!(model = %model, "reasoning is mandatory here; asking with it on");
    crate::llm::wire::note(format!(
        "{model} refused to answer with reasoning off — asking with it on, kept low, from now on"
    ));
    REASONING_MANDATORY.lock().unwrap_or_else(|p| p.into_inner()).insert(model.to_string());
}

/// Note, from OpenRouter's catalogue, that this model cannot reason less than
/// it does — so its first request is not spent being refused. Quiet, unlike
/// `remember_reasoning_mandatory`: this is a listing, not an event.
pub fn know_reasoning_mandatory(model: &str) {
    REASONING_MANDATORY.lock().unwrap_or_else(|p| p.into_inner()).insert(model.to_string());
}

/// Models whose provider refused the `reasoning` switch itself, this run.
///
/// Not the same complaint as [`REASONING_MANDATORY`]: there the model insists
/// on thinking, here the provider will not be told about thinking either way.
/// AtlasCloud, behind the free dots-3 preview, answers a `reasoning` object
/// with a bare `{"code":400,"msg":"bad request"}` — no field named, nothing to
/// match on — so the only thing that can be done is to ask again without it.
static REASONING_UNSPEAKABLE: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

/// Whether this model's provider has rejected the reasoning switch, so it is
/// left out from the start rather than failing one request every message.
fn reasoning_unspeakable(model: &str) -> bool {
    REASONING_UNSPEAKABLE.lock().unwrap_or_else(|p| p.into_inner()).contains(model)
}

/// Note that this provider will not be told about reasoning at all.
fn remember_reasoning_unspeakable(model: &str) {
    tracing::info!(model = %model, "provider refuses the reasoning switch; leaving it out");
    crate::llm::wire::note(format!(
        "{model}'s provider refused the reasoning switch — asking without it from now on"
    ));
    REASONING_UNSPEAKABLE.lock().unwrap_or_else(|p| p.into_inner()).insert(model.to_string());
}

/// Models whose providers cannot take every parameter a read sends, so the
/// read stops insisting on them. This run only.
static PARAMETERS_OPTIONAL: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

fn parameters_optional(model: &str) -> bool {
    PARAMETERS_OPTIONAL.lock().unwrap_or_else(|p| p.into_inner()).contains(model)
}

/// OpenRouter found no provider that takes everything asked for:
/// "No endpoints found that can handle the requested parameters."
///
/// That is `require_parameters` at work. Useful when a model has several
/// providers and some would quietly ignore the schema — but a model with one
/// provider, which happens not to take one of the parameters, then has none
/// at all, and every read of it fails before a word is written.
fn unroutable(msg: &str) -> bool {
    msg.to_ascii_lowercase().contains("can handle the requested parameters")
}

/// Models whose provider refused a response schema, this run. Asked without
/// one from then on: the prompt spells the JSON out in words, and the parser
/// digs it out of whatever surrounds it.
static SCHEMA_REFUSED: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());

fn schema_refused(model: &str) -> bool {
    SCHEMA_REFUSED.lock().unwrap_or_else(|p| p.into_inner()).contains(model)
}

/// "model features structured outputs not support" — Novita, behind Ling
/// 3.0 Flash. Found by the ladder only after three refused requests, and
/// again on every read, because nothing remembered it.
fn refuses_structured_output(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    (m.contains("structured output") || m.contains("response_format") || m.contains("json_schema"))
        && (m.contains("not support") || m.contains("unsupported") || m.contains("not allowed"))
}

/// "Reasoning is mandatory for this endpoint and cannot be disabled."
///
/// Worded the same as `wantsReasoning` in the frontend. When they differed, a
/// refusal the frontend recognised never reached the retry here.
fn refuses_without_reasoning(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    m.contains("reasoning")
        && (m.contains("mandatory")
            || m.contains("cannot be disabled")
            || m.contains("must be enabled")
            || m.contains("is required")
            || m.contains("required for this"))
}

#[async_trait]
impl ChatProvider for OpenAiCompat {
    async fn chat_stream(
        &self,
        req: &ChatRequest,
        on_chunk: &(dyn for<'a> Fn(ChunkKind, &'a str) + Send + Sync),
    ) -> Result<String, LlmError> {
        // Written to the debug log like a read is, so a chat with a local
        // model shows its wait and its words there too.
        let prompt_chars = req.messages.iter().map(|m| m.content.chars().count()).sum::<usize>()
            + req.system.as_ref().map_or(0, |s| s.chars().count());
        crate::llm::wire::begin(&req.model, prompt_chars, true);
        let result: Result<String, LlmError> = async {
        // OpenAI-compatible servers take the system prompt as a leading message.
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
        // `None` says the reasoning switch itself is left out: some providers
        // reject the field whatever it holds, and then the only request that
        // works is one that never mentions it.
        let body = |reasoning: Option<bool>| {
            let mut body = serde_json::json!({
                "model": req.model,
                "messages": messages,
                "stream": true,
            });
            let Some(reasoning) = reasoning else {
                self.route(&mut body);
                return body;
            };
            // Two spellings because two families of server read different ones
            // and both ignore the other: llama.cpp takes `reasoning`, and the
            // `enable_thinking` template argument is what LM Studio and vLLM
            // pass through to the chat template.
            // In whichever dialect this server speaks. OpenRouter's `reasoning`
            // is an object and it rejects the string llama.cpp wants, so
            // sending both spellings at once fails against it outright.
            if self.label == "openrouter" {
                // On means low effort, whether asked for or insisted on. Left
                // at `enabled: true` the model picks its own effort, and some
                // default to max — z-ai/glm-5.3-flash thought for minutes
                // before every reply. The thinking is most of the wait.
                body["reasoning"] = if reasoning {
                    serde_json::json!({ "effort": "low" })
                } else {
                    serde_json::json!({ "enabled": false })
                };
            } else {
                // The embedded server is started with thinking off, so a
                // request that wants it has to ask.
                body["reasoning"] = serde_json::json!(if reasoning { "on" } else { "off" });
                if !reasoning {
                    body["chat_template_kwargs"] = serde_json::json!({ "enable_thinking": false });
                }
            }
            self.route(&mut body);
            body
        };

        let asked = req.reasoning || reasoning_mandatory(&req.model);
        if asked && !req.reasoning {
            crate::llm::wire::note(format!(
                "reasoning turned on for {}: it will not answer with it off",
                req.model
            ));
        }
        // Left out entirely where the provider has already refused to hear it.
        let reasoning = (!reasoning_unspeakable(&req.model)).then_some(asked);
        let mut resp = self
            .post("/chat/completions")
            .json(&body(reasoning))
            .send()
            .await
            .map_err(|e| self.connect_error(&e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let detail = resp.text().await.unwrap_or_default();
            // Some models cannot think less than they do — "Reasoning is
            // mandatory for this endpoint and cannot be disabled." Asked again
            // with it on, and remembered, rather than every message failing
            // until someone finds the switch.
            if reasoning == Some(false) && refuses_without_reasoning(&detail) {
                remember_reasoning_mandatory(&req.model);
                resp = self
                    .post("/chat/completions")
                    .json(&body(Some(true)))
                    .send()
                    .await
                    .map_err(|e| self.connect_error(&e))?;
            } else if reasoning.is_some() && looks_like_a_rejected_parameter(&detail) {
                // A 4xx with nothing in it to match on, from a provider that
                // may simply not take the switch — AtlasCloud answers one with
                // a bare "bad request". Asked once more without it before the
                // message is given up on; a provider that meant something else
                // refuses again, and that second refusal is what is reported.
                resp = self
                    .post("/chat/completions")
                    .json(&body(None))
                    .send()
                    .await
                    .map_err(|e| self.connect_error(&e))?;
                if resp.status().is_success() {
                    remember_reasoning_unspeakable(&req.model);
                }
            } else {
                return Err(http_error(status, detail));
            }
            if !resp.status().is_success() {
                let status = resp.status();
                let detail = resp.text().await.unwrap_or_default();
                return Err(http_error(status, detail));
            }
        }

        // A dropped connection before a word of the answer arrived is asked
        // again, once. Nothing else retried a chat message, so a reset while a
        // model was still thinking ended in a raw transport error. Not once
        // the answer has started: a second copy would append to the first.
        let answered = std::sync::atomic::AtomicBool::new(false);
        let counted = |kind: ChunkKind, text: &str| {
            if kind == ChunkKind::Content {
                answered.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            on_chunk(kind, text);
        };
        match drain_sse(resp, &counted, None).await {
            Ok(s) => Ok(s.content),
            // The same refusal, sent the way OpenRouter often sends one: a 200
            // and then an error frame. Missed here, it went straight to the
            // person as a failed message.
            Err(e)
                if reasoning == Some(false)
                    && !answered.load(std::sync::atomic::Ordering::Relaxed)
                    && refuses_without_reasoning(&e.to_string()) =>
            {
                remember_reasoning_mandatory(&req.model);
                let resp = self
                    .post("/chat/completions")
                    .json(&body(Some(true)))
                    .send()
                    .await
                    .map_err(|e| self.connect_error(&e))?;
                if !resp.status().is_success() {
                    let status = resp.status();
                    let detail = resp.text().await.unwrap_or_default();
                    return Err(http_error(status, detail));
                }
                Ok(drain_sse(resp, on_chunk, None).await?.content)
            }
            Err(e)
                if !answered.load(std::sync::atomic::Ordering::Relaxed)
                    && looks_transient(&e.to_string()) =>
            {
                tracing::warn!(error = %e, "chat stream dropped before answering; asking again");
                let reasoning = (!reasoning_unspeakable(&req.model))
                    .then(|| req.reasoning || reasoning_mandatory(&req.model));
                let resp = self
                    .post("/chat/completions")
                    .json(&body(reasoning))
                    .send()
                    .await
                    .map_err(|e| self.connect_error(&e))?;
                if !resp.status().is_success() {
                    let status = resp.status();
                    let detail = resp.text().await.unwrap_or_default();
                    return Err(http_error(status, detail));
                }
                Ok(drain_sse(resp, on_chunk, None).await?.content)
            }
            Err(e) => Err(e),
        }
        }
        .await;
        crate::llm::wire::end(&match &result {
            Ok(_) => "finished".to_string(),
            Err(e) => format!("failed ({e})"),
        });
        result
    }

    fn model_id(&self) -> String {
        format!("{}/{}", self.label, self.model)
    }
}

/// Did the server reject us specifically over `reasoning_effort`?
/// A client built for requests that run for minutes.
///
/// The default one is built for ordinary web calls. An extraction request
/// holds a single connection open for as long as the model takes to write its
/// answer, which is exactly the shape of connection that NAT tables, proxies
/// and load balancers drop when they see nothing on it — and a dropped body
/// arrives here as "error decoding response body", with no hint that the
/// network rather than the model was at fault.
///
/// Keepalive is the part that matters: it puts traffic on the socket during
/// the long quiet stretch while the model is still thinking. The connect
/// timeout is there so an unreachable host fails in seconds rather than
/// hanging the queue behind it.
fn long_read_client() -> reqwest::Client {
    reqwest::Client::builder()
        .tcp_keepalive(std::time::Duration::from_secs(30))
        .connect_timeout(std::time::Duration::from_secs(20))
        // Deliberately no overall timeout: a long read is the normal case
        // here, and a request cut off at some arbitrary minute would be
        // indistinguishable from the failures this is meant to prevent.
        .pool_idle_timeout(std::time::Duration::from_secs(30))
        .build()
        // The builder only fails if the TLS backend cannot start, and then
        // nothing else would work either.
        .unwrap_or_else(|_| reqwest::Client::new())
}

/// Whether a failure is the network rather than the request.
///
/// Both halves of the retry story were missing. The ladder below retries a
/// request the *server* refused, which it answers by asking more simply — but
/// a connection that was reset, or a body that stopped arriving halfway, is
/// not a request anybody objected to. Asking more simply cannot help, and
/// nothing else tried again either, so one dropped connection permanently
/// failed that conversation's read.
fn looks_transient(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    // A stop is not a failure, and must never be retried — that would restart
    // the very work the person just asked to end.
    if m.contains("the read was stopped") {
        return false;
    }
    m.contains("error decoding response body")
        || m.contains("connection reset")
        || m.contains("connection closed")
        || m.contains("connection refused")
        || m.contains("broken pipe")
        || m.contains("is not reachable")
        || m.contains("timed out")
        || m.contains("timeout")
        || m.contains("429")
        || m.contains("500")
        || m.contains("502")
        || m.contains("503")
        || m.contains("504")
}

/// The failure behind a non-success HTTP status.
///
/// A missing, wrong or out-of-credit key — or a model id that is not there —
/// is about the provider, not about the conversation being read. Reported as
/// `Unavailable` so the digest stops at the first one instead of spending every
/// remaining conversation to arrive at the same refusal. Anything else is a
/// transport failure tied to this request.
/// A provider's bare "bad request" to a read that every simpler rung also got.
///
/// AtlasCloud, behind the free dots-3 preview, refuses some transcripts outright
/// for what they say — ordinary text; a probe found the same request passing
/// with the first 4000 characters and failing with the first 6000, while 30000
/// characters of filler went through. No field is named and no request shape
/// helps, so the raw 400 is replaced with what can actually be done about it.
fn explain_opaque_refusal(e: LlmError) -> LlmError {
    match e {
        LlmError::Transport(m) if m.contains(r#"\"msg\":\"bad request\""#) => {
            let provider = serde_json::from_str::<serde_json::Value>(
                m.split_once(": ").map_or("", |(_, body)| body),
            )
            .ok()
            .and_then(|v| v["error"]["metadata"]["provider_name"].as_str().map(str::to_string))
            .unwrap_or_else(|| "the provider".into());
            LlmError::Transport(format!(
                "{provider} refused this conversation's text without saying why — it \
                 filters some content, and asking differently does not help. Read this \
                 one with a different model."
            ))
        }
        e => e,
    }
}

fn http_error(status: reqwest::StatusCode, detail: String) -> LlmError {
    let text = format!("{status}: {detail}");
    // A 404, but about the request's parameters rather than the model: asked
    // with fewer requirements, the same model answers. See `unroutable`.
    if unroutable(&detail) {
        return LlmError::Transport(text);
    }
    if matches!(
        status,
        reqwest::StatusCode::UNAUTHORIZED
            | reqwest::StatusCode::FORBIDDEN
            | reqwest::StatusCode::PAYMENT_REQUIRED
            | reqwest::StatusCode::NOT_FOUND
    ) {
        LlmError::Unavailable(text)
    } else {
        LlmError::Transport(text)
    }
}

/// Whether a failure looks like the server refusing a parameter rather than
/// failing at the work.
///
/// Anything in the 400s: a rejected field, a model that does not do structured
/// output, a switch this server has never heard of. Narrower than that was the
/// bug — it only matched the words "reasoning_effort", so OpenRouter replying
/// that `reasoning` should have been an object went unrecognised, no simpler
/// request was tried, and extraction failed for good.
fn looks_like_a_rejected_parameter(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    // The status line only, not the body after it: a router's error body
    // carries ids and raw provider output, and a "404" somewhere in a user id
    // was enough to end the ladder before the rung that would have worked.
    let head = m.split('{').next().unwrap_or(&m);
    // Not every 4xx is an objection to the request's shape. A key that is
    // missing, wrong or out of credit, and a model id that does not exist,
    // all answer in the 400s — and asking the same question more simply
    // cannot help with any of them. Walking the whole ladder there spends
    // three more requests to arrive at the same refusal, and reports it as
    // the last rung's failure rather than the real one.
    if head.contains("401")
        || head.contains("403")
        || head.contains("404")
        || m.contains("unauthorized")
        || m.contains("forbidden")
        || m.contains("authentication")
        || m.contains("no auth credentials")
        || m.contains("insufficient")
    {
        return false;
    }
    m.starts_with('4')
        || m.contains("400")
        || m.contains("422")
        || m.contains("unsupported")
        || m.contains("not support")
        || m.contains("invalid")
        || m.contains("unrecognized")
        || m.contains("unknown field")
}

impl OpenAiCompat {
    /// The `json_schema` block, in a shape this server will accept.
    ///
    /// We claimed `strict: true` while sending a schema that is not strict by
    /// OpenAI's rules — `conversation` is a property but not required, nothing
    /// declares `additionalProperties: false`, and `maxItems` is not allowed
    /// in strict mode at all. Providers that actually enforce those rules
    /// reject the request, which is every extraction against OpenRouter.
    ///
    /// So strict is claimed only where the schema has been made strict. Local
    /// servers keep the loose one on purpose: llama.cpp ignores the flag and
    /// uses the schema as a grammar, where `maxItems` is what stops a long
    /// reply — tightening it away turns a ten-minute read into a twenty-minute
    /// one.
    fn schema_for(&self, schema: serde_json::Value) -> serde_json::Value {
        if self.label == "openrouter" {
            return serde_json::json!({
                "name": "result",
                "strict": true,
                "schema": crate::extract::prompt::strict(&schema),
            });
        }
        serde_json::json!({ "name": "result", "strict": false, "schema": schema })
    }

    /// Ask this particular server not to think first.
    ///
    /// Extraction is a mechanical structured task, and a model that reasons
    /// its way through it spends the whole token budget and returns no JSON.
    /// There is no agreed way to say so, so it is said in whichever dialect
    /// the server at the other end speaks — sending all of them at once is
    /// what broke OpenRouter, whose `reasoning` is an object and which
    /// therefore rejected the string llama.cpp wants outright.
    fn quieten_reasoning(&self, body: &mut serde_json::Value, how: Reasoning) {
        if how == Reasoning::LeftAlone {
            return;
        }
        if how == Reasoning::Low {
            if self.label == "openrouter" {
                body["reasoning"] = serde_json::json!({ "effort": "low" });
            } else {
                body["reasoning_effort"] = serde_json::json!("low");
            }
            return;
        }
        if how == Reasoning::Capped {
            // OpenRouter turns a token cap into an effort level for models
            // that only take one. Elsewhere effort is the only common word.
            if self.label == "openrouter" {
                body["reasoning"] = serde_json::json!({ "max_tokens": REASONING_CAP_CLOUD });
            } else {
                body["reasoning_effort"] = serde_json::json!("low");
            }
            return;
        }
        if self.label == "openrouter" {
            body["reasoning"] = serde_json::json!({ "enabled": false });
            return;
        }
        // llama.cpp takes `reasoning`; `enable_thinking` is what LM Studio and
        // vLLM pass through to the chat template; `reasoning_effort` is the
        // OpenAI spelling. Servers ignore the ones they do not know.
        body["reasoning_effort"] = serde_json::json!("none");
        body["reasoning"] = serde_json::json!("off");
        body["chat_template_kwargs"] = serde_json::json!({ "enable_thinking": false });
    }

    /// One structured call, tried again if the network drops it.
    ///
    /// Separate from the ladder below, and underneath it, because the two
    /// answer different questions. The ladder asks "did the server refuse
    /// something?" and responds by asking for less. This asks "did the request
    /// arrive at all?" and responds by asking again, unchanged — asking for
    /// less would be answering a question nobody posed, and would quietly give
    /// up the reasoning switches over a flaky connection.
    async fn through_the_network(
        &self,
        prompt: &str,
        schema: serde_json::Value,
        reasoning: Reasoning,
        structured_output: bool,
        stream: bool,
    ) -> Result<String, LlmError> {
        // Three tries, seconds apart. A read already costs minutes, so the
        // wait is free; and a transient failure that is still failing on the
        // third attempt is not transient, at which point saying so is the
        // right answer rather than holding the queue up any longer.
        const WAITS: [u64; 2] = [2, 6];

        for (attempt, wait) in WAITS.iter().enumerate() {
            let result =
                self.logged(prompt, schema.clone(), reasoning, structured_output, stream).await;
            let msg = match &result {
                Err(LlmError::Transport(m)) | Err(LlmError::Unavailable(m)) => m.clone(),
                // Anything else is the model's answer, good or bad. Sending
                // the same prompt again would only spend the time twice.
                _ => return result,
            };
            if !looks_transient(&msg) {
                return result;
            }
            tracing::warn!(
                error = %msg,
                attempt = attempt + 1,
                retrying_in_seconds = wait,
                "the connection failed rather than the request; trying again"
            );
            // What arrived before the drop is not part of the next attempt.
            crate::llm::pulse::reset();
            tokio::time::sleep(std::time::Duration::from_secs(*wait)).await;
        }

        self.logged(prompt, schema, reasoning, structured_output, stream).await
    }

    /// `structured`, with its start and end written to the debug log.
    async fn logged(
        &self,
        prompt: &str,
        schema: serde_json::Value,
        reasoning: Reasoning,
        structured_output: bool,
        stream: bool,
    ) -> Result<String, LlmError> {
        crate::llm::wire::begin(&self.model, prompt.chars().count(), stream);
        if reasoning != Reasoning::Off && reasoning_mandatory(&self.model) {
            crate::llm::wire::forced(&self.model);
        }
        let mut result =
            self.structured(prompt, schema.clone(), reasoning, structured_output, stream).await;
        // No provider takes everything asked for. Asked again at once without
        // insisting, where the provider there is free to ignore what it does
        // not know — and remembered, so the next read starts that way.
        if let Err(LlmError::Transport(m)) = &result {
            if unroutable(m) && !parameters_optional(&self.model) {
                PARAMETERS_OPTIONAL
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert(self.model.clone());
                crate::llm::wire::note(format!(
                    "no provider of {} takes every parameter — asking without requiring them",
                    self.model
                ));
                tracing::warn!(model = %self.model, "unroutable with required parameters; relaxing");
                result = self
                    .structured(prompt, schema.clone(), reasoning, structured_output, stream)
                    .await;
            }
        }
        // The provider will not take a schema at all. Asked again at once
        // without one, and never with one again this run — whichever rung of
        // the ladder this is.
        if let Err(LlmError::Transport(m)) = &result {
            if structured_output && refuses_structured_output(m) && !schema_refused(&self.model) {
                SCHEMA_REFUSED.lock().unwrap_or_else(|p| p.into_inner()).insert(self.model.clone());
                crate::llm::wire::note(format!(
                    "{}'s provider does not do structured output — asking for JSON in words instead",
                    self.model
                ));
                tracing::warn!(model = %self.model, "response schema refused; asking without one");
                result = self.structured(prompt, schema, reasoning, false, stream).await;
            }
        }
        crate::llm::wire::end(&match &result {
            Ok(_) => "finished".to_string(),
            Err(e) => format!("failed ({e})"),
        });
        result
    }

    /// One structured call, giving up a parameter at a time.
    ///
    /// A server that refuses something is told less rather than treated as
    /// broken: first without the reasoning switches, then without the schema
    /// as well. The parser downstream salvages JSON out of prose, so a model
    /// that cannot do structured output still produces ideas — which is the
    /// difference between "this provider does not work" and "this provider
    /// needs asking more simply".
    async fn attempt(&self, prompt: &str, schema: serde_json::Value) -> Result<String, LlmError> {
        let first = self.ladder(prompt, schema.clone()).await;
        if !first.as_ref().is_err_and(spent_on_reasoning) {
            return first;
        }
        // Thought until the budget was gone and never answered: either the
        // switch-off was ignored or the model cannot be switched off. Asking
        // the same way again spends the same budget the same way, so the
        // thinking is given a budget of its own instead.
        tracing::warn!(model = %self.model, "reasoning used the whole budget; asking with it capped");
        let stream = self.streams_extraction();
        let capped =
            self.through_the_network(prompt, schema.clone(), Reasoning::Capped, true, stream).await;
        match &capped {
            Err(LlmError::Transport(m)) if looks_like_a_rejected_parameter(m) => {
                self.through_the_network(prompt, schema, Reasoning::Capped, false, false).await
            }
            _ => capped,
        }
    }

    /// The ladder itself: asking more simply each time a server objects.
    async fn ladder(&self, prompt: &str, schema: serde_json::Value) -> Result<String, LlmError> {
        // Streamed, so the read reports progress and fills the debug log; a
        // server that refuses to stream structured output drops to the
        // unstreamed rung below.
        let stream = self.streams_extraction();

        // A model that will not answer with reasoning off is not asked to, and
        // does not spend two refused requests every read finding that out.
        if reasoning_mandatory(&self.model) {
            return self.left_alone(prompt, schema, stream).await;
        }

        let first =
            self.through_the_network(prompt, schema.clone(), Reasoning::Off, true, stream).await;

        let Err(LlmError::Transport(msg)) = &first else { return first };
        if refuses_without_reasoning(msg) {
            remember_reasoning_mandatory(&self.model);
            return self.left_alone(prompt, schema, stream).await;
        }
        if !looks_like_a_rejected_parameter(msg) {
            return first;
        }

        // Streaming goes first, and alone, because it is the concession that
        // costs nothing: without it the read is silent, and that is all. The
        // rung below gives up the reasoning switches, which is the expensive
        // one — a reasoning model asked to extract with its reasoning left on
        // spends its whole budget thinking and answers with nothing. Bundling
        // the two meant any objection at all, however unrelated, cost the
        // switches as well.
        if stream {
            tracing::debug!(error = %msg, "retrying without streaming");
            let unstreamed =
                self.through_the_network(prompt, schema.clone(), Reasoning::Off, true, false).await;
            let Err(LlmError::Transport(msg)) = &unstreamed else { return unstreamed };
            if !looks_like_a_rejected_parameter(msg) {
                return unstreamed;
            }
        }

        tracing::debug!(error = %msg, "retrying without the reasoning switches");
        let second = self
            .through_the_network(prompt, schema.clone(), Reasoning::LeftAlone, true, false)
            .await;
        let Err(LlmError::Transport(msg)) = &second else { return second };
        if !looks_like_a_rejected_parameter(msg) {
            return second;
        }

        tracing::debug!(error = %msg, "retrying without a response schema");
        self.through_the_network(prompt, schema, Reasoning::LeftAlone, false, false).await
    }

    /// The ladder's lower rungs, for a model that must reason: asked to think
    /// as little as it allows, then nothing said about reasoning, then without
    /// streaming, then without the schema.
    ///
    /// Low effort first because left alone, such a model thinks as long as it
    /// likes — minutes of reasoning before the first word of a mechanical
    /// extraction, which was most of the wait on every read.
    async fn left_alone(
        &self,
        prompt: &str,
        schema: serde_json::Value,
        stream: bool,
    ) -> Result<String, LlmError> {
        let mut rungs = vec![
            (Reasoning::Low, true, stream),
            (Reasoning::LeftAlone, true, false),
            (Reasoning::LeftAlone, false, false),
        ];
        if stream {
            rungs.insert(1, (Reasoning::LeftAlone, true, true));
        }
        let mut last = None;
        for (how, structured_output, stream) in rungs {
            let result = self
                .through_the_network(prompt, schema.clone(), how, structured_output, stream)
                .await;
            let Err(LlmError::Transport(msg)) = &result else { return result };
            if !looks_like_a_rejected_parameter(msg) {
                return result;
            }
            tracing::debug!(error = %msg, "reasoning left on; asking more simply");
            last = Some(result);
        }
        last.expect("at least one rung ran")
    }

    /// Whether this endpoint is a router in front of many providers, rather
    /// than one server that either can do a thing or cannot.
    fn routes_to_many_providers(&self) -> bool {
        self.label == "openrouter"
    }

    /// How many tokens extraction may spend on this provider.
    fn extract_budget(&self) -> u32 {
        if self.label == "openrouter" {
            CLOUD_EXTRACT_MAX_TOKENS
        } else {
            EXTRACT_MAX_TOKENS
        }
    }

    /// Whether extraction is streamed on this provider.
    ///
    /// Every one now. Local servers were left unstreamed, and a read on them
    /// showed no progress and nothing in the debug log until it ended — which
    /// looked exactly like a hang.
    fn streams_extraction(&self) -> bool {
        true
    }
}

impl OpenAiCompat {
    /// Ask a document-capable model to transcribe a PDF.
    ///
    /// Only the router is asked. Its catalogue is where PDF-capable models
    /// live, and it speaks the OpenAI `file` content part; a local server
    /// commonly does not accept one at all, and sending it there produced a
    /// failure in the server's own vocabulary rather than an explanation.
    async fn read_document(
        &self,
        filename: &str,
        media_type: &str,
        bytes: &[u8],
    ) -> Result<String, LlmError> {
        if self.label != "openrouter" {
            return Err(LlmError::Unavailable(
                "this model does not read PDFs — turn the document into Markdown or plain \
                 text, or choose a model that accepts PDFs"
                    .into(),
            ));
        }
        let data = format!(
            "data:{media_type};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        );
        let mut body = serde_json::json!({
            "model": self.model,
            "messages": [{
                "role": "user",
                "content": [
                    {
                        "type": "file",
                        "file": { "filename": filename, "file_data": data },
                    },
                    { "type": "text", "text": super::DOCUMENT_READ_PROMPT },
                ],
            }],
            "max_tokens": CLOUD_EXTRACT_MAX_TOKENS,
            "stream": false,
        });
        self.route(&mut body);

        let resp = self
            .post("/chat/completions")
            .json(&body)
            .send()
            .await
            .map_err(|e| self.connect_error(&e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let detail = resp.text().await.unwrap_or_default();
            return Err(http_error(status, detail));
        }

        // A router that cannot take a document answers 200 with the failure in
        // the body, the same as it does for a rejected schema.
        let raw = resp.text().await.map_err(|e| LlmError::Transport(e.to_string()))?;
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(said) = error_in(&v) {
                return Err(LlmError::Transport(said));
            }
        }
        let completion: Completion =
            serde_json::from_str(&raw).map_err(|e| LlmError::BadOutput(e.to_string()))?;
        crate::llm::meter::record(completion.timings.as_ref());
        crate::llm::meter::record_usage(completion.usage.as_ref());
        crate::llm::wire::spent(&self.model, completion.usage.as_ref());
        let Some(choice) = completion.choices.first() else {
            return Err(LlmError::BadOutput("no choices in response".into()));
        };
        let text = choice.message.content.trim();
        if text.is_empty() {
            return Err(LlmError::BadOutput(
                "the model read the document and returned no text — it may be images only".into(),
            ));
        }
        Ok(choice.message.content.clone())
    }

    async fn extract_once(
        &self,
        transcript: &str,
        known_categories: &[String],
    ) -> Result<crate::extract::prompt::Extracted, LlmError> {
        let raw = self
            .attempt(
                &crate::extract::prompt::build_with_categories(transcript, known_categories),
                crate::extract::prompt::json_schema(),
            )
            .await
            .map_err(explain_opaque_refusal)?;
        crate::extract::prompt::parse(&raw)
    }

    /// One schema-constrained, reasoning-free JSON call.
    ///
    /// Shared by extraction and reconciliation: both are mechanical structured
    /// tasks, and both must run in a context containing nothing of the user's
    /// conversation.
    async fn structured(
        &self,
        prompt: &str,
        schema: serde_json::Value,
        reasoning: Reasoning,
        structured_output: bool,
        stream: bool,
    ) -> Result<String, LlmError> {
        let messages = vec![Message { role: Role::User, content: prompt.to_string() }];
        let mut budget = self.extract_budget();
        if reasoning == Reasoning::Capped && self.label != "openrouter" {
            budget += REASONING_CAP_LOCAL;
        }

        let mut body = serde_json::json!({
            "model": self.model,
            "messages": messages,
            "stream": stream,
            "temperature": 0.0,
            "max_tokens": budget,
            "response_format": {
                "type": "json_schema",
                "json_schema": self.schema_for(schema)
            },
        });
        // Only llama.cpp reads it, and it is on there by default in current
        // builds; said anyway so an older one keeps the instructions' prefix
        // cached between reads instead of reading them again every time.
        if self.label == "embedded" {
            body["cache_prompt"] = serde_json::json!(true);
        }
        self.quieten_reasoning(&mut body, reasoning);

        // OpenRouter is a router, not a model. Behind one id sit many
        // providers with different capabilities, and it picks one per request
        // — so the same model works, then does not, then fails a third way,
        // depending on where the request happened to land. For this model:
        // some serve structured outputs, some accept `response_format` and
        // then ignore the schema, and two do not take it at all.
        //
        // This tells the router that the parameters are requirements rather
        // than preferences, so a provider that cannot honour them is not
        // offered the request. Without it, asking for JSON is a coin toss and
        // no amount of getting the dialect right can help.
        if self.routes_to_many_providers() && !parameters_optional(&self.model) {
            body["provider"] = serde_json::json!({ "require_parameters": true });
        }
        self.route(&mut body);
        // Ask for the price with the answer: OpenRouter only says what a call
        // cost when asked, and the last read's cost is shown beside the queue.
        if self.label == "openrouter" {
            body["usage"] = serde_json::json!({ "include": true });
        }
        // Dropped on the way back up when a server rejects it — see `attempt`.
        if !structured_output || schema_refused(&self.model) {
            body.as_object_mut().expect("object").remove("response_format");
        }

        let resp = self
            .post("/chat/completions")
            .json(&body)
            .send()
            .await
            .map_err(|e| self.connect_error(&e))?;

        if !resp.status().is_success() {
            let status = resp.status();
            let detail = resp.text().await.unwrap_or_default();
            return Err(http_error(status, detail));
        }

        // Streamed, so there is something to report while it runs. A single
        // non-streamed request to a cloud model is minutes of silence, and
        // elapsed time counts up at the same rate whether or not anything is
        // coming back — which makes a working read and a hung one look
        // identical. Every frame here says both how much has arrived and that
        // it arrived just now.
        if stream {
            let streamed = drain_sse(
                resp,
                &|kind, text| {
                    if kind == ChunkKind::Content {
                        crate::llm::pulse::bump(text.chars().count());
                    } else {
                        crate::llm::pulse::touch();
                    }
                },
                // Only the router gets a limit. A local model can read a long
                // transcript for minutes before its first word, and that is
                // work, not silence.
                self.routes_to_many_providers().then_some(EXTRACT_QUIET_LIMIT),
            )
            .await?;
            crate::llm::meter::record_usage(streamed.usage.as_ref());
            crate::llm::wire::spent(&self.model, streamed.usage.as_ref());

            if streamed.cancelled {
                return Err(LlmError::Transport("the read was stopped".into()));
            }
            let served_by = streamed.provider.clone().unwrap_or_else(|| "unknown".into());
            if streamed.content.trim().is_empty() {
                tracing::warn!(provider = %served_by, "the router's provider returned nothing");
                return Err(LlmError::BadOutput(
                    if streamed.finish_reason.as_deref() == Some("length") {
                        // Nothing in `content` and the budget gone: the tokens
                        // went somewhere, and reasoning is the only other
                        // place they could have gone — the frames carrying it
                        // are shown as they arrive and never accumulated.
                        // Worded identically to the unstreamed branch, because
                        // the rung that answers this matches on the wording.
                        format!(
                            "the model spent its entire {budget}-token budget \
                             reasoning and never produced an answer"
                        )
                    } else {
                        "the model returned an empty reply".to_string()
                    },
                ));
            }
            if streamed.finish_reason.as_deref() == Some("length") {
                tracing::warn!(
                    limit = budget,
                    "extraction reply was truncated; salvaging whatever completed"
                );
            }
            return Ok(streamed.content);
        }

        // OpenRouter answers 200 with the failure in the body rather than in
        // the status. Read once and look, or a rejected request arrives as
        // "missing field `choices`" — which reads as the model misbehaving and
        // never reaches the retry that would have asked more simply.
        let raw = resp.text().await.map_err(|e| LlmError::Transport(e.to_string()))?;
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(said) = error_in(&v) {
                return Err(LlmError::Transport(said));
            }
        }
        let completion: Completion =
            serde_json::from_str(&raw).map_err(|e| LlmError::BadOutput(e.to_string()))?;
        // What this call actually cost, straight from the server. Recorded
        // before anything can fail below, so a run that ends badly still
        // accounts for the time it spent.
        crate::llm::meter::record(completion.timings.as_ref());
        crate::llm::meter::record_usage(completion.usage.as_ref());
        crate::llm::wire::spent(&self.model, completion.usage.as_ref());
        if let Some(served_by) = &completion.provider {
            // Which of the router's providers answered. Worth a line: when the
            // same model works and then does not, this is usually the only
            // thing that changed between the two.
            tracing::debug!(provider = %served_by, "answered by");
        }

        let Some(choice) = completion.choices.first() else {
            return Err(LlmError::BadOutput("no choices in response".into()));
        };

        // An empty reply is not a mystery worth debugging twice. Say which of
        // the two things actually happened.
        if choice.message.content.trim().is_empty() {
            let thought = choice.message.reasoning_content.as_deref().unwrap_or("");
            let truncated = choice.finish_reason.as_deref() == Some("length");
            return Err(LlmError::BadOutput(if !thought.is_empty() && truncated {
                format!(
                    "the model spent its entire {budget}-token budget \
                     reasoning and never produced an answer"
                )
            } else if truncated {
                format!("reply hit the {budget}-token limit before completing")
            } else {
                "the model returned an empty reply".to_string()
            }));
        }

        // Non-empty but cut short. Said plainly here rather than left to the
        // parser, which can only report that the JSON does not parse.
        if choice.finish_reason.as_deref() == Some("length") {
            tracing::warn!(
                limit = budget,
                "extraction reply was truncated; salvaging whatever completed"
            );
        }

        Ok(choice.message.content.clone())
    }
}

#[derive(Deserialize)]
struct Completion {
    choices: Vec<CompletionChoice>,
    /// Which of a router's providers answered. Absent everywhere else.
    #[serde(default)]
    provider: Option<String>,
    /// llama.cpp's own measurement of the call. Absent on servers that do not
    /// report one.
    #[serde(default)]
    timings: Option<serde_json::Value>,
    /// Token counts, and on OpenRouter the price.
    #[serde(default)]
    usage: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct CompletionChoice {
    message: CompletionMessage,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct CompletionMessage {
    #[serde(default)]
    content: String,
    #[serde(default)]
    reasoning_content: Option<String>,
}

/// Generous enough for a long session's worth of ideas, tight enough that a
/// runaway generation fails in seconds rather than minutes.
/// A ceiling, not a target.
///
/// This was raised to 16000 to stop a Polish session being truncated, which
/// worked and cost four times the worst-case wait: a local model writing at
/// thirteen tokens a second takes twenty minutes to fill that, and filling it
/// is exactly what a model does when nothing else stops it. The bound that
/// belongs here is on the number of ideas — see `json_schema` — so the model
/// stops when it is finished rather than when it is cut off. This is what is
/// left over for the rare long one, and a truncation now keeps whatever
/// completed rather than losing the session.
const EXTRACT_MAX_TOKENS: u32 = 5_000;

/// The same budget for a cloud model, where the reasoning above does not hold.
///
/// Two things differ. The wait that made 5,000 the right number is a *local*
/// model's — thirteen tokens a second — and a cloud model writes in seconds;
/// and on OpenAI-compatible cloud APIs `max_tokens` covers the thinking as
/// well as the answer, so a model that must reason spends the extraction's
/// budget before writing a character of JSON. At max effort, 5,000 was not
/// enough to reach the answer at all.
///
/// Unused budget costs nothing. It is a ceiling, not a reservation, and the
/// bound that actually stops the model is the idea count in `json_schema`.
const CLOUD_EXTRACT_MAX_TOKENS: u32 = 32_000;

/// How long a streamed read may go without a single token — answer or
/// reasoning — before it is abandoned. Keep-alive pings do not count; see
/// `drain_sse`. Generous for a cloud model, whose first token normally lands
/// within seconds, and far short of the hour a stuck request would otherwise
/// hold the whole queue.
const EXTRACT_QUIET_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

/// How much thinking to ask a model for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reasoning {
    /// Off, where the model allows it. The right ask for a mechanical task.
    Off,
    /// Say nothing about it, for a server that refused to be told.
    LeftAlone,
    /// Allowed, but held to a budget of its own — for a model that ignored
    /// being asked not to think, or cannot be, and thought until the whole
    /// reply's budget was gone.
    Capped,
    /// On, because the model will not answer without it, but asked to keep
    /// it short. Most of such a model's wait is the thinking, so the least
    /// effort it accepts is the fastest answer it will give.
    Low,
}

/// How many tokens a capped model may think for, leaving the rest of the
/// budget for the answer. The cloud budget is 32,000; the local one gets this
/// much added on top, since 5,000 is all the answer has there.
const REASONING_CAP_CLOUD: u32 = 8_000;
const REASONING_CAP_LOCAL: u32 = 3_000;

/// A reply that never started because the model thought until it ran out.
fn spent_on_reasoning(e: &LlmError) -> bool {
    matches!(e, LlmError::BadOutput(m) if m.contains("budget") && m.contains("reasoning"))
}

#[async_trait]
impl IdeaExtractor for OpenAiCompat {
    async fn extract(
        &self,
        transcript: &str,
        known_categories: &[String],
    ) -> Result<crate::extract::prompt::Extracted, LlmError> {
        // Reasoning is switched off for extraction — a mechanical structured
        // task, where a reasoning model spends the whole token budget thinking
        // and emits no JSON at all. Chat is left alone: there the model's
        // normal behaviour is the whole point.
        //
        // `attempt` inside handles a server that refuses a parameter, giving
        // one up at a time rather than treating the refusal as a failure.
        self.extract_once(transcript, known_categories).await
    }

    async fn judge(&self, prompt: &str, schema: serde_json::Value) -> Result<String, LlmError> {
        self.attempt(prompt, schema).await
    }

    async fn document_text(
        &self,
        filename: &str,
        media_type: &str,
        bytes: &[u8],
    ) -> Result<String, LlmError> {
        self.read_document(filename, media_type, bytes).await
    }

    fn model_id(&self) -> String {
        format!("{}/{}", self.label, self.model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body() -> serde_json::Value {
        serde_json::json!({})
    }

    /// The bug this split exists for: OpenRouter's `reasoning` is an object,
    /// and it rejects the string llama.cpp wants — which failed every
    /// extraction against it, since the request never got as far as the model.
    #[test]
    fn openrouter_is_asked_in_its_own_dialect() {
        let mut b = body();
        OpenAiCompat::new("https://openrouter.ai/api/v1", "m", None, "openrouter")
            .quieten_reasoning(&mut b, Reasoning::Off);
        assert_eq!(b["reasoning"], serde_json::json!({ "enabled": false }));
        assert!(b.get("chat_template_kwargs").is_none(), "not a spelling it knows");
        assert!(b.get("reasoning_effort").is_none());
    }

    #[test]
    fn a_local_server_still_gets_all_three_spellings() {
        let mut b = body();
        OpenAiCompat::new("http://127.0.0.1:8127", "m", None, "embedded")
            .quieten_reasoning(&mut b, Reasoning::Off);
        assert_eq!(b["reasoning"], serde_json::json!("off"));
        assert_eq!(b["reasoning_effort"], serde_json::json!("none"));
        assert_eq!(b["chat_template_kwargs"]["enable_thinking"], serde_json::json!(false));
    }

    /// Capped is a budget, not a switch: OpenRouter gets a token cap, a local
    /// server the one effort word they share, and neither is told "off".
    #[test]
    fn a_capped_read_limits_the_thinking_rather_than_switching_it_off() {
        let mut b = body();
        OpenAiCompat::new("https://openrouter.ai/api/v1", "m", None, "openrouter")
            .quieten_reasoning(&mut b, Reasoning::Capped);
        assert_eq!(b["reasoning"], serde_json::json!({ "max_tokens": REASONING_CAP_CLOUD }));

        let mut b = body();
        OpenAiCompat::new("http://127.0.0.1:8127", "m", None, "embedded")
            .quieten_reasoning(&mut b, Reasoning::Capped);
        assert_eq!(b["reasoning_effort"], serde_json::json!("low"));
        assert!(b.get("chat_template_kwargs").is_none());
    }

    /// Only the budget-spent-thinking failure earns the capped retry.
    #[test]
    fn a_budget_spent_on_reasoning_is_recognised() {
        let spent = LlmError::BadOutput(
            "the model spent its entire 32000-token budget reasoning and never produced an answer"
                .into(),
        );
        assert!(spent_on_reasoning(&spent));
        assert!(!spent_on_reasoning(&LlmError::BadOutput(
            "the model returned an empty reply".into()
        )));
        assert!(!spent_on_reasoning(&LlmError::Transport("budget reasoning".into())));
    }

    /// Every wording the frontend's `wantsReasoning` accepts. When the two
    /// differed, a refusal the frontend recognised was never retried here.
    #[test]
    fn a_refusal_to_answer_without_reasoning_is_recognised() {
        for said in [
            "400: Reasoning is mandatory for this endpoint and cannot be disabled.",
            "400: reasoning must be enabled for this model",
            "400: Reasoning is required for this model",
        ] {
            assert!(refuses_without_reasoning(said), "{said}");
        }
        assert!(!refuses_without_reasoning("400: reasoning: Expected object, received string"));
        assert!(!refuses_without_reasoning("400: max_tokens is required"));
    }

    /// It used to match the words "reasoning_effort" and nothing else, so a
    /// provider complaining about anything else was treated as broken rather
    /// than as wanting a simpler request.
    #[test]
    fn a_refused_parameter_is_recognised_however_it_is_worded() {
        for msg in [
            "400 Bad Request: reasoning: Expected object, received string",
            "422: model does not support response_format",
            "Invalid value for 'reasoning_effort'",
            "unrecognized request argument supplied: chat_template_kwargs",
        ] {
            assert!(looks_like_a_rejected_parameter(msg), "should retry more simply: {msg}");
        }
    }

    /// A model that ran out of context, or a server that fell over, is not a
    /// parameter problem — retrying the same call more simply would only
    /// spend the time twice.
    /// Claiming strict about a schema that is not strict is what every
    /// OpenRouter extraction died of.
    #[test]
    fn strict_is_only_claimed_where_the_schema_has_been_made_strict() {
        let loose = crate::extract::prompt::json_schema();
        let router = OpenAiCompat::new("https://openrouter.ai/api/v1", "m", None, "openrouter")
            .schema_for(loose.clone());
        assert_eq!(router["strict"], serde_json::json!(true));
        let sent = &router["schema"];
        assert_eq!(sent["additionalProperties"], serde_json::json!(false));
        // Every property listed as required, and no keyword strict mode bans.
        let props = sent["properties"].as_object().unwrap().len();
        assert_eq!(sent["required"].as_array().unwrap().len(), props);
        assert!(sent["properties"]["ideas"].get("maxItems").is_none());
    }

    /// And the local grammar keeps the cap that stops a runaway reply.
    #[test]
    fn a_local_server_keeps_the_loose_schema_and_its_cap() {
        let loose = crate::extract::prompt::json_schema();
        let local =
            OpenAiCompat::new("http://127.0.0.1:8127", "m", None, "embedded").schema_for(loose);
        assert_eq!(local["strict"], serde_json::json!(false));
        assert_eq!(local["schema"]["properties"]["ideas"]["maxItems"], serde_json::json!(14));
    }

    #[test]
    fn a_real_failure_is_not_mistaken_for_a_refused_parameter() {
        for msg in ["500 Internal Server Error", "connection refused", "503: overloaded"] {
            assert!(!looks_like_a_rejected_parameter(msg), "should not retry: {msg}");
        }
    }

    /// A read shows progress on every provider: unstreamed, a local read
    /// reported nothing until it ended and looked like a hang.
    #[test]
    fn every_read_is_streamed() {
        assert!(OpenAiCompat::new("https://openrouter.ai/api/v1", "m", None, "openrouter")
            .streams_extraction());
        for local in ["embedded", "lmstudio"] {
            assert!(
                OpenAiCompat::new("http://127.0.0.1:8127", "m", None, local).streams_extraction(),
                "{local} should stream its reads"
            );
        }
    }

    /// A provider answering 200 with the failure in the body is the shape that
    /// cost three rounds of fixes. Streamed, it arrives as a frame instead —
    /// and has to come out reading like a rejection, or the ladder never
    /// retries and it surfaces as an unparseable frame nobody looks at.
    #[test]
    fn an_error_frame_reads_as_a_refusal() {
        let err =
            serde_json::json!({ "code": 400, "message": "model does not support response_format" });
        let text = error_text(&err);
        assert_eq!(text, "400: model does not support response_format");
        assert!(looks_like_a_rejected_parameter(&text), "must reach the simpler retry");
    }

    /// Ling 3.0 Flash's one provider could not take every parameter, and with
    /// them required OpenRouter answered 404 — which read as "model missing",
    /// stopped the digest, and never reached the retry that asks without.
    #[test]
    fn a_model_no_provider_fully_serves_is_retried_not_given_up() {
        let body = r#"{"error":{"message":"No endpoints found that can handle the requested parameters.","code":404}}"#;
        let e = http_error(reqwest::StatusCode::NOT_FOUND, body.to_string());
        let LlmError::Transport(m) = &e else { panic!("must not stop the digest: {e:?}") };
        assert!(unroutable(m));
        // A model that really is missing still stops it.
        let gone = http_error(reqwest::StatusCode::NOT_FOUND, "no such model".into());
        assert!(matches!(gone, LlmError::Unavailable(_)));
    }

    /// Novita's refusal, word for word as it arrived, wrapped by OpenRouter
    /// around a user id. It must be read as a refused schema and keep the
    /// ladder going, not end it.
    #[test]
    fn a_provider_without_structured_output_is_asked_without_a_schema() {
        let msg = r#"400 Bad Request: {"error":{"message":"Provider returned error","code":400,"metadata":{"raw":"{\"code\":400, \"reason\":\"INVALID_REQUEST_BODY\", \"message\":\"model features structured outputs not support\", \"metadata\": {}}","provider_name":"Novita","is_byok":false}},"user_id":"user_3Iuau404XRUjBjevj8twN3H"}"#;
        assert!(refuses_structured_output(msg));
        assert!(looks_like_a_rejected_parameter(msg), "a 404 inside the body is not the status");
        assert!(!refuses_structured_output("400: max_tokens is too large"));
    }

    #[test]
    fn a_model_that_must_think_is_asked_to_think_little() {
        let mut b = serde_json::json!({});
        OpenAiCompat::new("https://openrouter.ai/api/v1", "m", None, "openrouter")
            .quieten_reasoning(&mut b, Reasoning::Low);
        assert_eq!(b["reasoning"], serde_json::json!({ "effort": "low" }));
    }

    /// An error object with nothing readable in it still has to say something.
    #[test]
    fn an_error_without_a_message_still_says_something() {
        let text = error_text(&serde_json::json!({ "kind": "overloaded" }));
        assert!(text.starts_with("400: "), "a code to lead with: {text}");
        assert!(text.contains("overloaded"), "and whatever was actually there: {text}");
    }

    /// The regression that broke every streamed read the day it shipped.
    ///
    /// An ordinary chunk carrying `"error": null` was read as a refusal, which
    /// killed the stream, which looked like a rejected parameter, which pushed
    /// extraction onto the rung that stops disabling reasoning — and a
    /// reasoning model then spent its whole budget thinking. One `is_some()`,
    /// four steps, and the digest stops working.
    #[test]
    fn a_null_error_is_not_an_error() {
        let ordinary: serde_json::Value = serde_json::from_str(
            r#"{"id":"gen-1","choices":[{"delta":{"content":"{"}}],"error":null}"#,
        )
        .unwrap();
        assert_eq!(error_in(&ordinary), None, "a null error field is not a failure");

        let plain: serde_json::Value =
            serde_json::from_str(r#"{"choices":[{"delta":{"content":"x"}}]}"#).unwrap();
        assert_eq!(error_in(&plain), None);

        let real: serde_json::Value =
            serde_json::from_str(r#"{"error":{"code":429,"message":"rate limited"}}"#).unwrap();
        assert_eq!(error_in(&real), Some("429: rate limited".into()));
    }

    /// Giving up the reasoning switches is the expensive concession, so it
    /// must not be spent answering an objection to streaming. Streaming is
    /// dropped on its own first; only then does anything else go.
    #[test]
    fn streaming_is_given_up_before_the_reasoning_switches() {
        // Rung one and rung two must differ only in whether they stream, so
        // that a server refusing to stream still gets a quiet request.
        let openrouter = OpenAiCompat::new("https://openrouter.ai/api/v1", "m", None, "openrouter");
        assert!(openrouter.streams_extraction());

        let mut streamed_quiet = body();
        openrouter.quieten_reasoning(&mut streamed_quiet, Reasoning::Off);
        assert_eq!(
            streamed_quiet["reasoning"],
            serde_json::json!({ "enabled": false }),
            "the unstreamed retry still asks for reasoning to be off"
        );
    }

    /// The two failures that were killing real digests. Neither is a rejected
    /// parameter, so nothing retried them, so one dropped connection cost the
    /// whole conversation until its backoff came round minutes later.
    #[test]
    fn a_dropped_connection_is_worth_trying_again() {
        for msg in [
            "error decoding response body",
            "openrouter is not reachable at https://openrouter.ai/api/v1. Is the server running?",
            "connection reset by peer",
            "operation timed out",
            "429: rate limited",
            "503: upstream unavailable",
        ] {
            assert!(looks_transient(msg), "the network failed, not the request: {msg}");
            assert!(
                !looks_like_a_rejected_parameter(msg) || msg.starts_with('4'),
                "and asking more simply cannot help: {msg}"
            );
        }
    }

    /// Pressing Stop must never be retried. Retrying it would restart exactly
    /// the work the person just asked to end — the one failure where trying
    /// again is not merely useless but contrary.
    #[test]
    fn a_stop_is_never_retried() {
        assert!(!looks_transient("the read was stopped"));
    }

    /// A refused parameter is answered by asking for less, not by asking the
    /// same thing again — the two paths must not claim each other's failures.
    #[test]
    fn a_refusal_is_not_mistaken_for_a_flaky_connection() {
        for msg in [
            "400 Bad Request: reasoning: Expected object, received string",
            "422: model does not support response_format",
            "unrecognized request argument supplied: chat_template_kwargs",
        ] {
            assert!(looks_like_a_rejected_parameter(msg));
            assert!(!looks_transient(msg), "retrying this unchanged would fail identically: {msg}");
        }
    }

    /// A key problem is not a parameter problem.
    ///
    /// Every one of these answers in the 400s, and the ladder read that as
    /// "the server objected to something in the request" — so it asked three
    /// more times, more simply each time, and reported the last rung's
    /// failure instead of the plain fact that the key was not accepted.
    #[test]
    fn a_refused_key_is_not_answered_by_asking_more_simply() {
        for msg in [
            "401 Unauthorized: {\"error\":{\"message\":\"Missing Authentication header\"}}",
            "403 Forbidden",
            "404: model not found",
            "401: No auth credentials found",
            "402: insufficient credits",
        ] {
            assert!(
                !looks_like_a_rejected_parameter(msg),
                "retrying this more simply cannot help: {msg}"
            );
        }
        // And the genuine parameter refusals must still be caught.
        assert!(looks_like_a_rejected_parameter("400: response_format is not supported"));
    }

    /// The reason a working model kept stopping working.
    ///
    /// OpenRouter is a router. Twenty-six providers serve `glm-5.3-flash`, and
    /// it picks one per request: Fireworks and Together honour a JSON schema,
    /// Z.AI and Novita take `response_format` and then ignore it, SiliconFlow
    /// and Io Net do not accept it at all. So the same id answered correctly,
    /// then returned prose, then refused the parameter — and every fix aimed
    /// at the dialect was aiming at the wrong thing, because the request was
    /// landing somewhere different each time.
    #[test]
    fn a_router_is_told_the_parameters_are_requirements() {
        let openrouter = OpenAiCompat::new("https://openrouter.ai/api/v1", "m", None, "openrouter");
        let local = OpenAiCompat::new("http://127.0.0.1:8127", "m", None, "embedded");
        assert!(openrouter.routes_to_many_providers());
        assert!(!local.routes_to_many_providers(), "a local server is the only provider there is");
    }

    /// The budget has to cover the thinking on a cloud model, and the small
    /// one was chosen for a local model's speed. Keeping both at 5,000 meant
    /// a reasoning model could not reach its answer at all.
    #[test]
    fn a_cloud_read_gets_room_to_think_and_still_answer() {
        let cloud = OpenAiCompat::new("https://openrouter.ai/api/v1", "m", None, "openrouter");
        let local = OpenAiCompat::new("http://127.0.0.1:8127", "m", None, "embedded");
        assert_eq!(local.extract_budget(), EXTRACT_MAX_TOKENS, "unchanged where it was chosen");
        assert!(
            cloud.extract_budget() > local.extract_budget() * 4,
            "max-effort reasoning plus the answer does not fit in a local budget"
        );
    }
}
