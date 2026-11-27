//! The seam between the extension and the LLM library.
//!
//! The agent loop and the CFML classes talk only to these traits, in the
//! types of `crate::types`. `rig.rs` is the one implementation today and the
//! only file that names a Rig type, so a Rig upgrade (or a second library)
//! changes that file and nothing else.

pub mod rig;

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::types::{AiError, ChatRequest, Embedded, Turn};

pub type BoxFut<T> = Pin<Box<dyn Future<Output = Result<T, AiError>> + Send + 'static>>;

/// Receives each text fragment of a streamed reply as it arrives.
pub type DeltaSink = Box<dyn FnMut(&str) + Send>;

/// A chat model on a provider.
pub trait ChatBackend: Send + Sync {
    /// One request, one whole reply.
    fn complete(&self, req: ChatRequest) -> BoxFut<Turn>;
    /// One request, the reply's text handed to `sink` as it arrives, then the
    /// whole reply.
    fn stream(&self, req: ChatRequest, sink: DeltaSink) -> BoxFut<Turn>;
}

/// An embedding model on a provider.
pub trait EmbedBackend: Send + Sync {
    fn embed(&self, texts: Vec<String>) -> BoxFut<Embedded>;
}

/// A configured provider: credentials, base URL, transport.
pub trait Provider: Send + Sync {
    fn chat(&self, model: &str) -> Result<Arc<dyn ChatBackend>, AiError>;
    fn embedder(
        &self,
        model: &str,
        dimensions: Option<usize>,
    ) -> Result<Arc<dyn EmbedBackend>, AiError>;
    /// The model ids the provider lists.
    fn models(&self) -> BoxFut<Vec<String>>;
    fn info(&self) -> &ProviderInfo;
}

/// The wire grammar a provider speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    OpenAi,
    Anthropic,
    Gemini,
}

impl Format {
    pub fn parse(s: &str) -> Result<Format, AiError> {
        match s.to_ascii_lowercase().replace(['-', '_'], "").as_str() {
            "openai" | "openaicompatible" | "chat" | "chatcompletions" => Ok(Format::OpenAi),
            "anthropic" | "messages" | "claude" => Ok(Format::Anthropic),
            "gemini" | "google" | "generatecontent" => Ok(Format::Gemini),
            _ => Err(AiError::config(format!(
                "unknown format [{s}] — expected openai, anthropic or gemini"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Format::OpenAi => "openai",
            Format::Anthropic => "anthropic",
            Format::Gemini => "gemini",
        }
    }
}

/// What `AI()` was asked for, before anything is connected.
#[derive(Clone, Debug, Default)]
pub struct ProviderSpec {
    /// A Rig vendor (`openai`, `anthropic`, `ollama`, …) or one of our own
    /// names for a gateway Rig has no preset for (`openai-compatible`).
    pub vendor: String,
    pub format: Option<Format>,
    pub base_url: Option<String>,
    pub api_key: Option<String>,
    pub headers: Vec<(String, String)>,
    /// OpenAI family only: `chat` (Chat Completions) or `responses`.
    pub api: Option<String>,
    /// Anthropic only: `anthropic-version` and `anthropic-beta` values.
    pub anthropic_version: Option<String>,
    pub anthropic_betas: Vec<String>,
    /// The vendor is only a label: `AI( "http://…", { provider = "litellm" } )`.
    pub label_only: bool,
}

/// What a connected provider turned out to be, for `ai.info()` and errors.
#[derive(Clone, Debug)]
pub struct ProviderInfo {
    pub vendor: String,
    pub format: Format,
    pub base_url: String,
    pub api: String,
    /// Where the key came from: `options`, the name of an environment
    /// variable, or `none`. Never the key.
    pub key_source: String,
}

pub fn connect(spec: &ProviderSpec) -> Result<Arc<dyn Provider>, AiError> {
    Ok(Arc::new(rig::RigProvider::new(spec)?))
}
