//! The Rig implementation of the backend traits. The only file that names a
//! Rig type.
//!
//! Three ways in, all ending at a `rig_core::providers::registry::ProviderConfig`:
//!
//! * a vendor Rig knows (`openai`, `anthropic`, `ollama`, `openrouter`, …),
//!   which brings Rig's own dialect for it: paths, auth, quirks, pricing;
//! * a generic OpenAI-compatible gateway at any base URL, on a lenient
//!   dialect of our own (Chat Completions, optional key, no usage demanded
//!   on embeddings), which is what vLLM, LM Studio, LiteLLM and friends need;
//! * a custom gateway speaking Anthropic's or Gemini's grammar.

use std::collections::HashMap;
use std::sync::Arc;

use futures::StreamExt;
use rig_core::catalog::{Catalog, ModelFacts};
use rig_core::completion::message::{
    CallId, DocumentContent, DocumentData, DocumentMediaType, ImageMediaType, MimeType, ToolName,
    ToolResult, ToolResultContent, UserContent,
};
use rig_core::completion::{
    AssistantContent, AssistantMessage, CachePoint, CacheRetention, CompletionRequest,
    CompletionResponse, Effort, FinishReason, Message, OnUnsupported, ToolDefinition,
};
use rig_core::error::ProviderError;
use rig_core::http_client::DynHttpClient;
use rig_core::operation::{Completion, Embedding};
use rig_core::providers::openai::wire::{Auth, Dialect, Quirks};
use rig_core::providers::openai::{OpenAIConfig, Route};
use rig_core::providers::registry::{Format as RigFormat, ProviderConfig, ProviderId};
use rig_core::streaming::{Item, PartKind, StreamEvent};
use rig_core::DynModel;
use serde_json::{Map, Value as Json};

use super::{
    BoxFut, ChatBackend, EmbedBackend, Format, Provider, ProviderInfo, ProviderSpec, StreamSink,
};
use crate::types::{
    AiError, ChatRequest, ErrorKind, ImageRequest, LoadedFile, Media, Msg, Role, SpeechRequest,
    StreamPiece, ToolCall, ToolChoice, TranscribeRequest, Transcript, Turn, Usage,
};

/// The names that mean "an OpenAI-compatible server Rig has no preset for".
const GENERIC_NAMES: &[&str] = &[
    "openai-compatible",
    "openai_compatible",
    "compatible",
    "custom",
    "gateway",
    "local",
];

/// Our dialect for a generic OpenAI-compatible server. Rig's own `openai`
/// dialect is OpenAI's: it routes completions to `/responses`, insists on a
/// key, and refuses an embeddings reply without usage. A local server or a
/// gateway does none of that reliably, so this one asks for less.
fn compatible_dialect() -> Dialect {
    let mut quirks = Quirks::openai();
    // A server started without a key rejects a request that sends one.
    quirks.auth = Auth::OptionalBearer;
    quirks.embedding.requires_usage = false;
    // Catalog prices are OpenAI's; a gateway's are its own.
    quirks.catalog_priced = false;
    Dialect {
        name: "openai-compatible",
        base_url: "http://localhost:8000/v1",
        api_key_env: "OPENAI_COMPATIBLE_API_KEY",
        base_url_env: Some("OPENAI_COMPATIBLE_BASE_URL"),
        request_id_header: None,
        alternate_auth: None,
        quirks,
    }
}

pub struct RigProvider {
    config: ProviderConfig,
    /// The catalog's id for this provider, for pricing and model facts.
    /// `None` for a gateway of our own.
    id: Option<ProviderId>,
    http: DynHttpClient,
    info: ProviderInfo,
}

impl RigProvider {
    pub fn new(spec: &ProviderSpec) -> Result<RigProvider, AiError> {
        let http = http_client(&spec.headers)?;
        let vendor = canonical_vendor(&spec.vendor);
        let generic = vendor.is_empty() || GENERIC_NAMES.contains(&vendor.as_str());

        // A vendor Rig knows, in the format asked for (or its primary one).
        let id = if generic {
            None
        } else {
            let found = match spec.format {
                Some(f) => ProviderId::new(&vendor, rig_format(f)),
                None => ProviderId::catalog(&vendor).filter(|id| id.is_registered()),
            };
            match found {
                Some(id) => Some(id),
                // An unknown vendor is a gateway of the user's own only when
                // they said how to reach it: a base URL AND a format (or a
                // URL as the provider itself). A misspelt or unmapped vendor
                // with a base URL must not quietly become an OpenAI-compatible
                // gateway — that is how "gemini" once spoke the wrong grammar.
                None if spec.base_url.is_some() && (spec.format.is_some() || spec.label_only) => {
                    None
                }
                None => return Err(unknown_vendor(&vendor, spec.format)),
            }
        };

        let (key, key_source) = match (&spec.api_key, id) {
            (Some(k), _) => (k.clone(), "options".to_string()),
            (None, Some(id)) => match first_env(&id.api_key_envs()) {
                Some((name, k)) => (k, name),
                None if id.requires_credential() => {
                    return Err(AiError::new(
                        ErrorKind::Auth,
                        format!(
                            "no API key for [{}]: pass apiKey in the options or set {}",
                            id.vendor(),
                            id.api_key_envs().join(" or ")
                        ),
                    ))
                }
                None => (String::new(), "none".to_string()),
            },
            (None, None) => match first_env(&["OPENAI_COMPATIBLE_API_KEY"]) {
                Some((name, k)) => (k, name),
                None => (String::new(), "none".to_string()),
            },
        };

        let mut config = match id {
            Some(id) => id
                .config(key)
                .ok_or_else(|| unknown_vendor(&vendor, spec.format))?,
            None => match spec.format.unwrap_or(Format::OpenAi) {
                Format::OpenAi => {
                    ProviderConfig::OpenAi(OpenAIConfig::with_key(&compatible_dialect(), key))
                }
                Format::Anthropic => ProviderConfig::Anthropic(
                    rig_core::providers::anthropic::AnthropicConfig::new(key),
                ),
                Format::Gemini => {
                    ProviderConfig::Gemini(rig_core::providers::gemini::GeminiConfig::new(key))
                }
            },
        };

        // Base URL: the options, else the variable the dialect documents,
        // else the dialect's default.
        let base_url = spec.base_url.clone().or_else(|| env_base_url(&config));
        if let Some(url) = base_url {
            config = config.with_base_url(url);
        } else if id.is_none() && spec.format.unwrap_or(Format::OpenAi) == Format::OpenAi {
            return Err(AiError::config(
                "an OpenAI-compatible provider needs a baseUrl, e.g. AI( \"openai-compatible\", \
                 { baseUrl = \"http://localhost:11434/v1\" } )",
            ));
        }

        let api: String = match &mut config {
            ProviderConfig::OpenAi(c) => {
                if let Some(a) = &spec.api {
                    let route = match a.to_ascii_lowercase().as_str() {
                        "chat" | "chatcompletions" | "chat_completions" | "completions" => {
                            Route::Chat
                        }
                        "responses" => Route::Responses,
                        other => {
                            return Err(AiError::config(format!(
                                "unknown api [{other}] — expected chat or responses"
                            )))
                        }
                    };
                    *c = c.clone().with_route(route);
                }
                match c.completion_route() {
                    Route::Chat => "chat".into(),
                    Route::Responses => "responses".into(),
                    #[allow(unreachable_patterns)]
                    _ => "other".into(),
                }
            }
            ProviderConfig::Anthropic(c) => {
                if let Some(v) = &spec.anthropic_version {
                    *c = c.clone().with_version(v.clone());
                }
                for b in &spec.anthropic_betas {
                    *c = c.clone().with_beta(b.clone());
                }
                "messages".into()
            }
            ProviderConfig::Gemini(_) => "generateContent".into(),
        };

        let format = match config.format() {
            RigFormat::OpenAi => Format::OpenAi,
            RigFormat::Anthropic => Format::Anthropic,
            RigFormat::Gemini => Format::Gemini,
        };
        let info = ProviderInfo {
            vendor: id.map(|i| i.vendor().to_string()).unwrap_or_else(|| {
                if generic {
                    "openai-compatible".to_string()
                } else {
                    vendor.clone()
                }
            }),
            format,
            base_url: config.base_url().to_string(),
            api,
            key_source,
        };
        Ok(RigProvider {
            config,
            id,
            http,
            info,
        })
    }

    fn facts(&self, model: &str) -> ModelFacts {
        match self.id {
            Some(id) => Catalog::builtin().facts(id, model),
            None => ModelFacts::default(),
        }
    }
}

impl Provider for RigProvider {
    fn chat(&self, model: &str) -> Result<Arc<dyn ChatBackend>, AiError> {
        if model.trim().is_empty() {
            return Err(AiError::config("model() needs a model name"));
        }
        let m = self
            .config
            .completion_model(model, self.http.clone(), self.facts(model));
        Ok(Arc::new(RigChat {
            model: m,
            label: format!(
                "{} model [{model}] at {}",
                self.info.vendor, self.info.base_url
            ),
        }))
    }

    fn embedder(
        &self,
        model: &str,
        dimensions: Option<usize>,
    ) -> Result<Arc<dyn EmbedBackend>, AiError> {
        let m: DynModel<Embedding> = match &self.config {
            ProviderConfig::OpenAi(c) => c
                .clone()
                .connect(self.http.clone())
                .embedding(model, dimensions)
                .erase(),
            ProviderConfig::Gemini(c) => c
                .clone()
                .connect(self.http.clone())
                .embedding(model, dimensions)
                .erase(),
            ProviderConfig::Anthropic(_) => {
                return Err(AiError::new(
                    ErrorKind::Request,
                    "the Anthropic Messages API has no embeddings endpoint — embed through an \
                     OpenAI-compatible or Gemini provider (Voyage, OpenAI, Ollama, …)",
                ))
            }
        };
        Ok(Arc::new(RigEmbed {
            model: m,
            dimensions,
            label: format!(
                "{} embedding model [{model}] at {}",
                self.info.vendor, self.info.base_url
            ),
        }))
    }

    fn models(&self) -> BoxFut<Vec<String>> {
        let config = self.config.clone();
        let http = self.http.clone();
        let label = format!("listing models at {}", self.info.base_url);
        Box::pin(async move {
            let list = match config {
                ProviderConfig::OpenAi(c) => c.connect(http).list_models().await,
                ProviderConfig::Anthropic(c) => c.connect(http).list_models().await,
                ProviderConfig::Gemini(c) => c.connect(http).list_models().await,
            }
            .map_err(|e| map_err(&label, e))?;
            Ok(list.data.into_iter().map(|m| m.id).collect())
        })
    }

    fn info(&self) -> &ProviderInfo {
        &self.info
    }

    fn transcribe(&self, model: &str, req: TranscribeRequest) -> BoxFut<Transcript> {
        let label = format!(
            "{} transcription model [{model}] at {}",
            self.info.vendor, self.info.base_url
        );
        let mut b = rig_core::transcription::TranscriptionRequestBuilder::new(req.data)
            .filename(Some(req.filename));
        if let Some(l) = req.language {
            b = b.language(l);
        }
        if let Some(p) = req.prompt {
            b = b.prompt(p);
        }
        if let Some(t) = req.temperature {
            b = b.temperature(t);
        }
        if !req.params.is_empty() {
            b = b.additional_params(Json::Object(req.params));
        }
        let request = b.build();
        let fut: BoxFut<rig_core::transcription::TranscriptionResponse> = match &self.config {
            ProviderConfig::OpenAi(c) => {
                let m = c.clone().connect(self.http.clone()).transcription(model);
                let label = label.clone();
                Box::pin(async move { m.call(request).await.map_err(|e| map_err(&label, e)) })
            }
            ProviderConfig::Gemini(c) => {
                let m = c.clone().connect(self.http.clone()).transcription(model);
                let label = label.clone();
                Box::pin(async move { m.call(request).await.map_err(|e| map_err(&label, e)) })
            }
            ProviderConfig::Anthropic(_) => return unsupported("transcription"),
        };
        Box::pin(async move {
            let r = fut.await?;
            Ok(Transcript {
                segments: r
                    .segments
                    .iter()
                    .map(|s| {
                        let mut o =
                            serde_json::json!({ "start": s.start, "end": s.end, "text": s.text });
                        if let Some(sp) = &s.speaker {
                            o["speaker"] = Json::from(sp.clone());
                        }
                        o
                    })
                    .collect(),
                text: r.text,
                language: r.language,
                duration: r.duration,
                usage: usage(&r.usage),
                model: r.model,
                raw: r.raw,
            })
        })
    }

    fn generate_image(&self, model: &str, req: ImageRequest) -> BoxFut<Media> {
        let label = format!(
            "{} image model [{model}] at {}",
            self.info.vendor, self.info.base_url
        );
        let mut b = rig_core::image_generation::ImageGenerationRequestBuilder::new(req.prompt);
        if let Some(w) = req.width {
            b = b.width(w);
        }
        if let Some(h) = req.height {
            b = b.height(h);
        }
        for i in &req.images {
            match image(i) {
                Ok(UserContent::Image(img)) => b = b.image(img),
                Ok(_) => {}
                Err(e) => return Box::pin(async move { Err(e) }),
            }
        }
        if !req.params.is_empty() {
            b = b.additional_params(Json::Object(req.params));
        }
        let request = b.build();
        let fut: BoxFut<rig_core::image_generation::ImageGenerationResponse> = match &self.config {
            ProviderConfig::OpenAi(c) => {
                let m = c.clone().connect(self.http.clone()).image_generation(model);
                Box::pin(async move { m.call(request).await.map_err(|e| map_err(&label, e)) })
            }
            ProviderConfig::Gemini(c) => {
                let m = c.clone().connect(self.http.clone()).image_generation(model);
                Box::pin(async move { m.call(request).await.map_err(|e| map_err(&label, e)) })
            }
            ProviderConfig::Anthropic(_) => return unsupported("image generation"),
        };
        Box::pin(async move {
            let r = fut.await?;
            Ok(Media {
                data: r.image,
                usage: usage(&r.usage),
                model: r.model,
                raw: r.raw,
            })
        })
    }

    fn speak(&self, model: &str, req: SpeechRequest) -> BoxFut<Media> {
        let label = format!(
            "{} speech model [{model}] at {}",
            self.info.vendor, self.info.base_url
        );
        let mut b =
            rig_core::audio_generation::AudioGenerationRequestBuilder::new(req.text, req.voice);
        if let Some(s) = req.speed {
            b = b.speed(s as f32);
        }
        if !req.params.is_empty() {
            b = b.additional_params(Json::Object(req.params));
        }
        let request = b.build();
        let fut: BoxFut<rig_core::audio_generation::AudioGenerationResponse> = match &self.config {
            ProviderConfig::OpenAi(c) => {
                let m = c.clone().connect(self.http.clone()).audio_generation(model);
                Box::pin(async move { m.call(request).await.map_err(|e| map_err(&label, e)) })
            }
            ProviderConfig::Gemini(c) => {
                let m = c.clone().connect(self.http.clone()).audio_generation(model);
                Box::pin(async move { m.call(request).await.map_err(|e| map_err(&label, e)) })
            }
            ProviderConfig::Anthropic(_) => return unsupported("speech"),
        };
        Box::pin(async move {
            let r = fut.await?;
            Ok(Media {
                data: r.audio,
                usage: usage(&r.usage),
                model: r.model,
                raw: r.raw,
            })
        })
    }
}

fn unsupported<T: Send + 'static>(what: &'static str) -> BoxFut<T> {
    Box::pin(async move {
        Err(AiError::new(
            ErrorKind::Request,
            format!(
                "the Anthropic Messages API has no {what} endpoint — use an OpenAI-compatible or \
                 Gemini provider"
            ),
        ))
    })
}

/// Files for a model's context, through Rig's loaders: a glob of paths, each
/// read as UTF-8 text, or for a `.pdf` the text of each page (Rig's `pdf`
/// loader, on lopdf).
pub fn load_files(pattern: &str, ignore_errors: bool) -> Result<Vec<LoadedFile>, AiError> {
    use rig_core::loaders::pdf::PdfFileLoader;
    use rig_core::loaders::FileLoader;

    let fail = |what: String| AiError::new(ErrorKind::Request, what);
    let mut out = Vec::new();
    let paths = FileLoader::with_glob(pattern)
        .map_err(|e| fail(format!("[{pattern}] is not a usable path or glob: {e}")))?;
    for p in paths {
        let path = match p {
            Ok(p) => p,
            Err(e) if ignore_errors => {
                let _ = e;
                continue;
            }
            Err(e) => return Err(fail(format!("could not read a match for [{pattern}]: {e}"))),
        };
        if path.is_dir() {
            continue;
        }
        let shown = path.display().to_string();
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(_) if ignore_errors => continue,
            Err(e) => return Err(fail(format!("could not read [{shown}]: {e}"))),
        };
        let is_pdf = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
            || bytes.starts_with(b"%PDF-");
        if is_pdf {
            // Pages are extracted once; a document that does not load gives
            // no pages, and is loaded again only to say why.
            let pages: Vec<String> = PdfFileLoader::from_bytes(bytes.clone())
                .load()
                .ignore_errors()
                .by_page()
                .into_iter()
                .map(|r| r.unwrap_or_default())
                .collect();
            if pages.is_empty() {
                if let Some(Err(e)) = PdfFileLoader::from_bytes(bytes).load().into_iter().next() {
                    if ignore_errors {
                        continue;
                    }
                    return Err(fail(format!("could not read the PDF [{shown}]: {e}")));
                }
            }
            out.push(LoadedFile {
                path: shown,
                text: pages.concat(),
                pages,
            });
        } else {
            match String::from_utf8(bytes) {
                Ok(text) => out.push(LoadedFile {
                    path: shown,
                    text,
                    pages: Vec::new(),
                }),
                Err(_) if ignore_errors => continue,
                Err(_) => {
                    return Err(fail(format!(
                        "[{shown}] is not UTF-8 text or a PDF — pass {{ ignoreErrors = true }} to skip such files"
                    )))
                }
            }
        }
    }
    Ok(out)
}

/// The vendor name as Rig spells it. Rig files Gemini under `gcp.gemini`;
/// people write `gemini` or `google`.
fn canonical_vendor(vendor: &str) -> String {
    let v = vendor.trim().to_ascii_lowercase();
    match v.as_str() {
        "gemini" | "google" | "google-gemini" | "googleai" => {
            rig_core::providers::gemini::PROVIDER_NAME.to_string()
        }
        _ => v,
    }
}

fn rig_format(f: Format) -> RigFormat {
    match f {
        Format::OpenAi => RigFormat::OpenAi,
        Format::Anthropic => RigFormat::Anthropic,
        Format::Gemini => RigFormat::Gemini,
    }
}

fn unknown_vendor(vendor: &str, format: Option<Format>) -> AiError {
    let known: Vec<String> = ProviderId::all().map(|id| id.to_string()).collect();
    let what = match format {
        Some(f) => format!("[{vendor}] in the {} format", f.as_str()),
        None => format!("[{vendor}]"),
    };
    AiError::config(format!(
        "Rig has no provider {what}. Use one of: {}; or \"openai-compatible\" with a baseUrl \
         for any other OpenAI-style server.",
        known.join(", ")
    ))
}

fn first_env(names: &[&str]) -> Option<(String, String)> {
    names.iter().find_map(|n| {
        std::env::var(n)
            .ok()
            .filter(|v| !v.is_empty())
            .map(|v| (n.to_string(), v))
    })
}

/// The base URL the dialect's documented environment variable names, if set.
fn env_base_url(config: &ProviderConfig) -> Option<String> {
    match config {
        ProviderConfig::OpenAi(c) => {
            let q = &c.dialect.quirks;
            [c.dialect.base_url_env, q.base_url_env_alias]
                .into_iter()
                .flatten()
                .find_map(|n| std::env::var(n).ok().filter(|v| !v.is_empty()))
                .map(|url| match q.base_url_env_path {
                    "" => url,
                    path => format!("{}{path}", url.trim_end_matches('/')),
                })
        }
        ProviderConfig::Anthropic(c) => c
            .dialect
            .base_url_env
            .and_then(|n| std::env::var(n).ok().filter(|v| !v.is_empty())),
        ProviderConfig::Gemini(_) => None,
    }
}

/// One reqwest client per provider, so `headers` reach every request it
/// sends. Redirects are not followed: a provider API does not redirect, and
/// following one would carry the API key to wherever it pointed.
fn http_client(headers: &[(String, String)]) -> Result<DynHttpClient, AiError> {
    // rustls without a built-in provider, so we install ring. This is our own
    // statically linked rustls; the engine's copy is unaffected. An Err means
    // one is installed already.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut map = reqwest::header::HeaderMap::new();
    for (k, v) in headers {
        let name = reqwest::header::HeaderName::from_bytes(k.as_bytes())
            .map_err(|_| AiError::config(format!("[{k}] is not a valid HTTP header name")))?;
        let value = reqwest::header::HeaderValue::from_str(v)
            .map_err(|_| AiError::config(format!("the value of header [{k}] is not valid")))?;
        map.insert(name, value);
    }
    let client = reqwest::Client::builder()
        .default_headers(map)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(std::time::Duration::from_secs(15))
        .user_agent(concat!("rustcfml-rig/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| AiError::config(format!("could not build the HTTP client: {e}")))?;
    Ok(DynHttpClient::new(rig_reqwest::ReqwestClient::from(client)))
}

// ---------------------------------------------------------------------------
// Chat
// ---------------------------------------------------------------------------

struct RigChat {
    model: DynModel<Completion>,
    label: String,
}

impl ChatBackend for RigChat {
    fn complete(&self, req: ChatRequest) -> BoxFut<Turn> {
        let model = self.model.clone();
        let label = self.label.clone();
        Box::pin(async move {
            let request = build_request(req)?;
            let response = model.call(request).await.map_err(|e| map_err(&label, e))?;
            turn_from(response)
        })
    }

    fn stream(&self, req: ChatRequest, mut sink: StreamSink) -> BoxFut<Turn> {
        let model = self.model.clone();
        let label = self.label.clone();
        Box::pin(async move {
            let request = build_request(req)?;
            let mut stream = model.stream(request).map_err(|e| map_err(&label, e))?;
            while let Some(item) = stream.next().await {
                let piece = match item {
                    Ok(Item::Event(event)) => stream_piece(event),
                    Ok(_) => None,
                    Err(e) => return Err(map_err(&label, e)),
                };
                if let Some(piece) = piece {
                    if !sink(piece).await {
                        // Dropping the stream drops the HTTP request with it.
                        return Err(AiError::new(
                            ErrorKind::Stopped,
                            "a hook stopped the streamed reply",
                        ));
                    }
                }
            }
            let response = stream.finish().await.map_err(|e| map_err(&label, e))?;
            turn_from(response)
        })
    }
}

/// Rig's stream event as our piece. A tool call arrives as a start naming the
/// tool, argument fragments, and an end carrying the whole call; images and
/// provider-opaque parts have no piece.
fn stream_piece(event: StreamEvent) -> Option<StreamPiece> {
    match event {
        StreamEvent::Text { text, .. } => Some(StreamPiece::Text(text)),
        StreamEvent::Reasoning { text, .. } => Some(StreamPiece::Reasoning(text)),
        StreamEvent::Start {
            part,
            kind: PartKind::ToolCall,
            name,
        } => Some(StreamPiece::ToolStart {
            index: part.index(),
            name: name.map(|n| n.as_str().to_string()).unwrap_or_default(),
        }),
        StreamEvent::Arguments { part, json } => Some(StreamPiece::ToolArgs {
            index: part.index(),
            json,
        }),
        StreamEvent::End {
            part,
            content: AssistantContent::ToolCall(c),
        } => Some(StreamPiece::ToolEnd {
            index: part.index(),
            call: ToolCall {
                id: c.id.wire().into_owned(),
                name: c.function.name.as_str().to_string(),
                args: c.function.arguments_value(),
            },
        }),
        _ => None,
    }
}

fn tool_name(name: &str) -> Result<ToolName, AiError> {
    ToolName::new(name).map_err(|_| AiError::new(ErrorKind::Request, "a tool name cannot be empty"))
}

fn build_request(req: ChatRequest) -> Result<CompletionRequest, AiError> {
    let mut history = to_rig_messages(&req.messages)?;
    let prompt = history.pop().ok_or_else(|| {
        AiError::new(
            ErrorKind::Request,
            "a chat request needs at least one message",
        )
    })?;
    let mut r = CompletionRequest::new(prompt).messages(history);
    if let Some(system) = req.system.filter(|s| !s.is_empty()) {
        r = r.preamble(system);
    }
    if !req.params.is_empty() {
        // First: a later typed setter must not be shadowed by accident, and
        // Rig documents additional_params as the one to set first.
        r = r.additional_params(Json::Object(req.params));
    }
    for t in &req.tools {
        r = r.tool(ToolDefinition::new(
            tool_name(&t.name)?,
            t.description.clone(),
            t.parameters.clone(),
        ));
    }
    if let Some(choice) = req.tool_choice {
        use rig_core::completion::message::ToolChoice as Rc;
        r = r.tool_choice(match choice {
            ToolChoice::Auto => Rc::Auto,
            ToolChoice::None => Rc::None,
            ToolChoice::Required => Rc::Required,
            ToolChoice::Specific(names) => Rc::Specific {
                function_names: names
                    .iter()
                    .map(|n| tool_name(n))
                    .collect::<Result<_, _>>()?,
            },
        });
    }
    if let Some(t) = req.temperature {
        r = r.temperature(t);
    }
    if let Some(m) = req.max_tokens {
        r = r.max_tokens(m);
    }
    if let Some(schema) = req.output_schema {
        let schema = rig_core::schemars::Schema::try_from(schema).map_err(|_| {
            AiError::new(
                ErrorKind::Request,
                "the output schema must be a JSON-schema struct",
            )
        })?;
        r = r.output_schema(schema);
    }
    let o = req.options;
    if let Some(p) = o.top_p {
        r = r.top_p(p);
    }
    if let Some(s) = o.seed {
        r = r.seed(s);
    }
    if !o.stop.is_empty() {
        r = r.stop(o.stop);
    }
    if let Some(p) = o.parallel_tool_calls {
        r = r.parallel_tool_calls(p);
    }
    if let Some(level) = o.reasoning {
        r = r.reasoning(match level.to_ascii_lowercase().as_str() {
            "off" | "none" => rig_core::completion::Reasoning::Off,
            "minimal" => Effort::Minimal.into(),
            "low" => Effort::Low.into(),
            "medium" => Effort::Medium.into(),
            "high" => Effort::High.into(),
            "xhigh" => Effort::XHigh.into(),
            "max" => Effort::Max.into(),
            other => match other.parse::<u32>() {
                Ok(tokens) => rig_core::completion::Reasoning::Budget { tokens },
                Err(_) => {
                    return Err(AiError::new(
                        ErrorKind::Request,
                        format!(
                            "unknown reasoning [{other}] — expected off, minimal, low, medium, \
                             high, xhigh, max or a token budget"
                        ),
                    ))
                }
            },
        });
    }
    if let Some(c) = o.cache {
        r = r.cache(match c.to_ascii_lowercase().as_str() {
            "none" | "off" | "false" => CacheRetention::None,
            "long" | "1h" => CacheRetention::Long,
            _ => CacheRetention::Short,
        });
    }
    for p in o.cache_points {
        r.cache_points.push(match &p {
            Json::String(s) if s.eq_ignore_ascii_case("tools") => CachePoint::Tools,
            Json::String(s) if s.eq_ignore_ascii_case("system") => CachePoint::System,
            Json::Number(n) => CachePoint::Messages(n.as_u64().unwrap_or(0) as usize),
            _ => {
                return Err(AiError::new(
                    ErrorKind::Request,
                    "a cache point is \"tools\", \"system\" or a message count",
                ))
            }
        });
    }
    if o.on_unsupported_ignore {
        r = r.on_unsupported(OnUnsupported::Ignore);
    }
    Ok(r)
}

/// Our messages to Rig's. Consecutive tool results become one user message,
/// as every provider expects, and each result is matched to the id its call
/// carried in the assistant turn — which matters when the provider sent no
/// id and Rig issued a local one.
fn to_rig_messages(msgs: &[Msg]) -> Result<Vec<Message>, AiError> {
    let mut out: Vec<Message> = Vec::new();
    let mut ids: HashMap<String, CallId> = HashMap::new();
    let mut pending: Vec<ToolResult> = Vec::new();

    let flush = |out: &mut Vec<Message>, pending: &mut Vec<ToolResult>| {
        if !pending.is_empty() {
            out.push(Message::tool_results(std::mem::take(pending)));
        }
    };

    for m in msgs {
        if m.role != Role::Tool {
            flush(&mut out, &mut pending);
        }
        // A stored native message is replayed as it was, so provider items
        // (signed thinking, thought signatures) survive. One that no longer
        // reads falls back to the neutral fields.
        if let Some(native) = &m.native {
            if let Ok(msg) = serde_json::from_str::<Message>(native) {
                if let Message::Assistant(a) = &msg {
                    for c in a.tool_calls() {
                        ids.insert(c.id.wire().into_owned(), c.id.clone());
                    }
                }
                out.push(msg);
                continue;
            }
        }
        match m.role {
            Role::System => out.push(Message::system(m.text.clone())),
            Role::User => {
                let mut content = Vec::new();
                for d in &m.documents {
                    content.push(document(d));
                }
                for i in &m.images {
                    content.push(image(i)?);
                }
                for f in &m.files {
                    content.push(file_part(f)?);
                }
                if !m.text.is_empty() || content.is_empty() {
                    content.push(UserContent::text(m.text.clone()));
                }
                out.push(Message::User { content });
            }
            Role::Assistant => {
                let mut content = Vec::new();
                if !m.text.is_empty() {
                    content.push(AssistantContent::text(m.text.clone()));
                }
                for c in &m.tool_calls {
                    let call = AssistantContent::tool_call(
                        c.id.clone(),
                        tool_name(&c.name)?,
                        c.args.clone(),
                    );
                    if let AssistantContent::ToolCall(tc) = &call {
                        ids.insert(c.id.clone(), tc.id.clone());
                    }
                    content.push(call);
                }
                if content.is_empty() {
                    content.push(AssistantContent::text(""));
                }
                out.push(Message::Assistant(AssistantMessage::new(content)));
            }
            Role::Tool => {
                let wire = m.tool_call_id.clone().unwrap_or_default();
                let call = ids
                    .get(&wire)
                    .cloned()
                    .unwrap_or_else(|| CallId::from_wire(wire));
                pending.push(ToolResult {
                    call,
                    name: tool_name(
                        m.tool_name
                            .as_deref()
                            .filter(|n| !n.is_empty())
                            .unwrap_or("tool"),
                    )?,
                    content: vec![ToolResultContent::text(if m.text.is_empty() {
                        "(no output)".to_string()
                    } else {
                        m.text.clone()
                    })],
                    is_error: m.is_error,
                });
            }
        }
    }
    flush(&mut out, &mut pending);
    Ok(out)
}

fn document(d: &crate::types::Doc) -> UserContent {
    let mut params = Map::new();
    if let Some(t) = &d.title {
        params.insert("title".into(), Json::from(t.clone()));
    }
    if let Some(c) = &d.context {
        params.insert("context".into(), Json::from(c.clone()));
    }
    if d.citations {
        params.insert("citations".into(), serde_json::json!({ "enabled": true }));
    }
    UserContent::Document(DocumentContent {
        data: DocumentData::Text(d.text.clone()),
        media_type: Some(DocumentMediaType::TXT),
        additional_params: (!params.is_empty()).then_some(Json::Object(params)),
    })
}

fn image(i: &crate::types::Img) -> Result<UserContent, AiError> {
    let media = i
        .media_type
        .as_deref()
        .and_then(ImageMediaType::from_mime_type);
    match (&i.url, &i.data) {
        (_, Some(data)) => Ok(UserContent::image_base64(data.clone(), media, None)),
        (Some(url), None) => Ok(UserContent::image_url(url.clone(), media, None)),
        _ => Err(AiError::new(
            ErrorKind::Request,
            "an image needs a url or data",
        )),
    }
}

/// A file part as Rig's content block of the same kind.
fn file_part(f: &crate::types::FilePart) -> Result<UserContent, AiError> {
    use rig_core::completion::message::{
        Audio, AudioMediaType, DocumentSourceKind, Video, VideoMediaType,
    };
    let source = match (&f.url, &f.data) {
        (_, Some(d)) => DocumentSourceKind::Base64(d.clone()),
        (Some(u), None) => DocumentSourceKind::Url(u.clone()),
        _ => {
            return Err(AiError::new(
                ErrorKind::Request,
                "a file needs a url or data",
            ))
        }
    };
    let mime = f.media_type.as_deref();
    Ok(match f.resolved_kind() {
        "video" => UserContent::Video(Video {
            data: source,
            media_type: mime.and_then(VideoMediaType::from_mime_type),
            additional_params: f.params.clone(),
        }),
        "audio" => UserContent::Audio(Audio {
            data: source,
            media_type: mime.and_then(AudioMediaType::from_mime_type),
        }),
        "image" => image(&crate::types::Img {
            url: f.url.clone(),
            data: f.data.clone(),
            media_type: f.media_type.clone(),
        })?,
        _ => UserContent::Document(DocumentContent {
            data: DocumentData::File(source),
            media_type: mime.and_then(DocumentMediaType::from_mime_type),
            additional_params: f.params.clone(),
        }),
    })
}

fn turn_from(resp: CompletionResponse) -> Result<Turn, AiError> {
    let tool_calls = resp
        .tool_calls()
        .map(|c| ToolCall {
            id: c.id.wire().into_owned(),
            name: c.function.name.as_str().to_string(),
            args: c.function.arguments_value(),
        })
        .collect::<Vec<_>>();
    let text = resp.text();
    let mut citations = Vec::new();
    for block in &resp.choice {
        if let AssistantContent::Text(t) = block {
            for c in t.citations() {
                citations.push(serde_json::json!({
                    "text": c.span.as_ref().and_then(|s| t.text.get(s.range())).unwrap_or(&t.text),
                    "sources": serde_json::to_value(&c.sources).unwrap_or(Json::Null),
                }));
            }
        }
    }
    let message = resp.message().map(|native| Msg {
        tool_calls: tool_calls.clone(),
        native: serde_json::to_string(&native).ok(),
        ..Msg::new(Role::Assistant, text.clone())
    });
    Ok(Turn {
        reasoning: resp.reasoning(),
        usage: usage(&resp.usage),
        finish_reason: match resp.finish_reason() {
            Some(FinishReason::Stop) => "stop".into(),
            Some(FinishReason::Length) => "length".into(),
            Some(FinishReason::ToolCalls) => "tool_calls".into(),
            Some(FinishReason::ContentFilter) => "content_filter".into(),
            Some(FinishReason::Other(o)) => o,
            Some(_) => "other".into(),
            None => {
                if tool_calls.is_empty() {
                    "stop".into()
                } else {
                    "tool_calls".into()
                }
            }
        },
        model: resp.model().map(str::to_string),
        raw: resp.raw.clone(),
        message,
        citations,
        text,
        tool_calls,
    })
}

fn usage(u: &rig_core::completion::Usage) -> Usage {
    let input = u.input_tokens.unwrap_or(0);
    let output = u.output_tokens.unwrap_or(0);
    Usage {
        input,
        output,
        total: u.total_tokens.unwrap_or(input + output),
        cached_input: u.cached_input_tokens.unwrap_or(0),
        cache_write: u.cache_creation_input_tokens.unwrap_or(0),
        reasoning: u.reasoning_tokens.unwrap_or(0),
        cost: u.cost.as_ref().map(|c| c.total),
    }
}

// ---------------------------------------------------------------------------
// Embeddings
// ---------------------------------------------------------------------------

struct RigEmbed {
    model: DynModel<Embedding>,
    /// The width asked for. Rig checks it on some wires and not others, so
    /// it is checked here for all of them: a vector of the wrong width
    /// stored in an index is a silent, permanent bug.
    dimensions: Option<usize>,
    label: String,
}

/// Inputs per request. Providers cap a batch (OpenAI at 2048, most gateways
/// lower); this stays under all of them and sums usage across the pieces.
const EMBED_BATCH: usize = 256;

impl EmbedBackend for RigEmbed {
    fn embed(&self, texts: Vec<String>) -> BoxFut<crate::types::Embedded> {
        let model = self.model.clone();
        let label = self.label.clone();
        let want = self.dimensions;
        Box::pin(async move {
            let mut out = crate::types::Embedded::default();
            for chunk in texts.chunks(EMBED_BATCH) {
                let r = model
                    .call(chunk.to_vec())
                    .await
                    .map_err(|e| map_err(&label, e))?;
                if r.embeddings.len() != chunk.len() {
                    return Err(AiError::new(
                        ErrorKind::Provider,
                        format!(
                            "{label} returned {} vectors for {} inputs",
                            r.embeddings.len(),
                            chunk.len()
                        ),
                    ));
                }
                if let (Some(w), Some(got)) = (
                    want,
                    r.embeddings
                        .iter()
                        .map(|e| e.vec.len())
                        .find(|n| *n != want.unwrap_or(0)),
                ) {
                    return Err(AiError::new(
                        ErrorKind::Provider,
                        format!("{label} returned {got}-dimension vectors; {w} were asked for"),
                    ));
                }
                out.usage.add(&usage(&r.usage));
                out.model = out.model.or(r.model);
                out.vectors.extend(r.embeddings.into_iter().map(|e| e.vec));
            }
            Ok(out)
        })
    }
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// A provider body can be a whole HTML error page; enough of it to read.
fn clip(s: &str) -> String {
    let s = s.trim();
    match s.char_indices().nth(600) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s.to_string(),
    }
}

fn map_err(label: &str, e: ProviderError) -> AiError {
    let status = e.provider_response_status().map(|s| s.as_u16());
    let body = e.provider_response_body().map(clip);
    let detail = match (&status, &body) {
        (Some(s), Some(b)) if !b.is_empty() => format!("HTTP {s}: {b}"),
        (Some(s), _) => format!("HTTP {s}"),
        _ => e.to_string(),
    };
    let kind = match (&e, status) {
        (ProviderError::InvalidAuthentication(_), _) | (_, Some(401 | 403)) => ErrorKind::Auth,
        (_, Some(429)) => ErrorKind::RateLimit,
        (ProviderError::Http(_), _) => ErrorKind::Connection,
        (ProviderError::Stalled(_), _) => ErrorKind::Timeout,
        (
            ProviderError::UnsupportedOption(_) | ProviderError::Request(_) | ProviderError::Url(_),
            _,
        ) => ErrorKind::Request,
        _ => ErrorKind::Provider,
    };
    let message = match kind {
        ErrorKind::Connection => format!("could not reach the {label}: {detail}"),
        _ => format!("{label} failed: {detail}"),
    };
    AiError::new(kind, message).with_status(status)
}

/// Every vendor/format selection this build of Rig can configure.
pub fn vendors() -> Vec<String> {
    let mut v: Vec<String> = ProviderId::all().map(|id| id.to_string()).collect();
    v.push("openai-compatible/openai".into());
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Doc;

    fn spec(vendor: &str) -> ProviderSpec {
        ProviderSpec {
            vendor: vendor.into(),
            ..ProviderSpec::default()
        }
    }

    #[test]
    fn a_generic_gateway_needs_a_base_url() {
        let e = RigProvider::new(&spec("openai-compatible")).err().unwrap();
        assert!(e.message.contains("baseUrl"), "{}", e.message);
    }

    #[test]
    fn a_generic_gateway_speaks_chat_completions_without_a_key() {
        let p = RigProvider::new(&ProviderSpec {
            base_url: Some("http://127.0.0.1:9/v1".into()),
            ..spec("openai-compatible")
        })
        .unwrap();
        assert_eq!(p.info.api, "chat");
        assert_eq!(p.info.base_url, "http://127.0.0.1:9/v1");
        assert_eq!(p.info.format, Format::OpenAi);
    }

    #[test]
    fn an_unknown_vendor_lists_the_ones_rig_knows() {
        let e = RigProvider::new(&spec("nonesuch")).err().unwrap();
        assert!(e.message.contains("anthropic"), "{}", e.message);
        assert!(e.message.contains("openai-compatible"), "{}", e.message);
    }

    #[test]
    fn a_known_vendor_takes_a_key_from_options() {
        let p = RigProvider::new(&ProviderSpec {
            api_key: Some("k".into()),
            ..spec("anthropic")
        })
        .unwrap();
        assert_eq!(p.info.format, Format::Anthropic);
        assert_eq!(p.info.key_source, "options");
    }

    #[test]
    fn gemini_by_its_common_name_speaks_gemini() {
        let p = RigProvider::new(&ProviderSpec {
            api_key: Some("k".into()),
            base_url: Some("http://127.0.0.1:9".into()),
            ..spec("gemini")
        })
        .unwrap();
        assert_eq!(p.info.format, Format::Gemini);
    }

    #[test]
    fn an_unknown_vendor_with_a_base_url_but_no_format_is_an_error() {
        let e = RigProvider::new(&ProviderSpec {
            base_url: Some("http://127.0.0.1:9".into()),
            ..spec("nonesuch")
        })
        .err()
        .unwrap();
        assert_eq!(e.kind, ErrorKind::Config);
    }

    #[test]
    fn ollama_needs_no_key() {
        let p = RigProvider::new(&spec("ollama")).unwrap();
        assert_eq!(p.info.vendor, "ollama");
    }

    #[test]
    fn tool_results_follow_their_call_and_group_into_one_user_turn() {
        let call = ToolCall {
            id: "c1".into(),
            name: "f".into(),
            args: serde_json::json!({}),
        };
        let call2 = ToolCall {
            id: "c2".into(),
            name: "g".into(),
            args: serde_json::json!({}),
        };
        let mut a = Msg::new(Role::Assistant, "");
        a.tool_calls = vec![call.clone(), call2.clone()];
        let msgs = vec![
            Msg::user("hi"),
            a,
            Msg::tool_result(&call, "one", false),
            Msg::tool_result(&call2, "two", true),
        ];
        let rig = to_rig_messages(&msgs).unwrap();
        assert_eq!(rig.len(), 3);
        let results: Vec<_> = rig[2].results().collect();
        assert_eq!(results.len(), 2);
        assert!(results[1].is_error);
        assert_eq!(results[0].call.wire(), "c1");
    }

    #[test]
    fn documents_carry_anthropic_citation_params() {
        let mut m = Msg::user("summarise");
        m.documents.push(Doc {
            text: "body".into(),
            title: Some("T".into()),
            citations: true,
            ..Doc::default()
        });
        let rig = to_rig_messages(&[m]).unwrap();
        let json = serde_json::to_value(&rig[0]).unwrap();
        let s = json.to_string();
        assert!(s.contains("\"citations\":{\"enabled\":true}"), "{s}");
        assert!(s.contains("\"title\":\"T\""), "{s}");
    }

    #[test]
    fn a_native_message_that_no_longer_reads_falls_back_to_neutral_fields() {
        let mut m = Msg::new(Role::Assistant, "hello");
        m.native = Some("{not json".into());
        let rig = to_rig_messages(&[Msg::user("q"), m]).unwrap();
        assert!(matches!(&rig[1], Message::Assistant(a) if a.text() == "hello"));
    }
}
