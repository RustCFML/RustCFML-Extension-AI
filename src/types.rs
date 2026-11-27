//! The extension's own vocabulary: messages, requests, turns, usage, errors.
//!
//! Everything the CFML API sees and everything the agent loop works with is
//! defined here, not in Rig. Rig is pre-1.0 and reshapes its types between
//! minor releases (0.47 replaced the whole client layer); keeping our own
//! types means a Rig upgrade is confined to `backend/rig.rs`, and a stored
//! conversation written by one build still reads in the next.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};

/// Who said a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    /// A tool's answer to one call, OpenAI-style: one message per result.
    Tool,
}

impl Role {
    pub fn parse(s: &str) -> Option<Role> {
        match s.to_ascii_lowercase().as_str() {
            "system" | "developer" => Some(Role::System),
            "user" | "human" => Some(Role::User),
            "assistant" | "ai" | "model" => Some(Role::Assistant),
            "tool" | "function" => Some(Role::Tool),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Role::System => "system",
            Role::User => "user",
            Role::Assistant => "assistant",
            Role::Tool => "tool",
        }
    }
}

/// A tool call the model asked for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub args: Json,
}

/// A document attached to a user message. On Anthropic this becomes a
/// `document` block, so `citations` gets native, span-level citations back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub text: String,
    pub title: Option<String>,
    pub context: Option<String>,
    pub citations: bool,
}

/// An image attached to a user message: a URL, or base64 data.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Img {
    pub url: Option<String>,
    pub data: Option<String>,
    pub media_type: Option<String>,
}

/// A file attached to a user message by reference or as base64: a video, an
/// audio clip, a PDF, or an image. Which content block it becomes follows
/// `kind`, else the media type (`video/*`, `audio/*`, `image/*`, anything
/// else a document). `params` are merged into that block as the provider's
/// own fields (Gemini's `video_metadata`, for one).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FilePart {
    pub url: Option<String>,
    pub data: Option<String>,
    pub media_type: Option<String>,
    pub kind: Option<String>,
    pub params: Option<Json>,
}

impl FilePart {
    /// `video`, `audio`, `image` or `document`.
    pub fn resolved_kind(&self) -> &'static str {
        let named = self.kind.as_deref().unwrap_or("").to_ascii_lowercase();
        let media = self
            .media_type
            .as_deref()
            .unwrap_or("")
            .to_ascii_lowercase();
        let url = self.url.as_deref().unwrap_or("").to_ascii_lowercase();
        match named.as_str() {
            "video" => "video",
            "audio" => "audio",
            "image" => "image",
            "document" | "file" | "pdf" => "document",
            _ if media.starts_with("video/") => "video",
            _ if media.starts_with("audio/") => "audio",
            _ if media.starts_with("image/") => "image",
            // A video site's link has no file type to go by.
            _ if media.is_empty()
                && (url.contains("youtube.com/") || url.contains("youtu.be/")) =>
            {
                "video"
            }
            _ => "document",
        }
    }

    fn to_json(&self) -> Json {
        let mut o = Map::new();
        for (k, v) in [
            ("url", &self.url),
            ("data", &self.data),
            ("mediaType", &self.media_type),
            ("kind", &self.kind),
        ] {
            if let Some(v) = v {
                o.insert(k.into(), Json::from(v.clone()));
            }
        }
        if let Some(p) = &self.params {
            o.insert("params".into(), p.clone());
        }
        Json::Object(o)
    }
}

pub fn file_from_json(f: &Json) -> Result<FilePart, String> {
    let o = match f {
        Json::String(u) => {
            return Ok(FilePart {
                url: Some(u.clone()),
                ..FilePart::default()
            })
        }
        Json::Object(o) => o,
        _ => return Err("a file is a URL string or a struct with url or data".into()),
    };
    let get = |k: &str| {
        o.iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(k))
            .map(|(_, v)| v)
    };
    let s = |k: &str| get(k).and_then(|v| v.as_str()).map(str::to_string);
    let part = FilePart {
        url: s("url"),
        data: s("data"),
        media_type: s("mediaType"),
        kind: s("kind"),
        params: get("params").filter(|p| p.is_object()).cloned(),
    };
    if part.url.is_none() && part.data.is_none() {
        return Err("a file needs a url or base64 data".into());
    }
    Ok(part)
}

/// One message of a conversation, in a provider-neutral shape.
///
/// `native` is the backend's own serialisation of the same message when it
/// carries something the neutral fields cannot: Anthropic's signed thinking
/// blocks, Gemini's thought signatures, OpenAI Responses reasoning items.
/// Those must be replayed verbatim or the provider rejects the next turn, so
/// a stored conversation keeps them. A backend that cannot read a `native`
/// (another provider, or a different Rig) falls back to the neutral fields.
#[derive(Clone, Debug, PartialEq)]
pub struct Msg {
    pub role: Role,
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    pub is_error: bool,
    pub documents: Vec<Doc>,
    pub images: Vec<Img>,
    pub files: Vec<FilePart>,
    pub native: Option<String>,
}

impl Msg {
    pub fn new(role: Role, text: impl Into<String>) -> Msg {
        Msg {
            role,
            text: text.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            tool_name: None,
            is_error: false,
            documents: Vec::new(),
            images: Vec::new(),
            files: Vec::new(),
            native: None,
        }
    }

    pub fn user(text: impl Into<String>) -> Msg {
        Msg::new(Role::User, text)
    }

    pub fn tool_result(call: &ToolCall, text: impl Into<String>, is_error: bool) -> Msg {
        Msg {
            tool_call_id: Some(call.id.clone()),
            tool_name: Some(call.name.clone()),
            is_error,
            ..Msg::new(Role::Tool, text)
        }
    }

    /// The neutral form as JSON, the shape `messages` has in CFML.
    pub fn to_json(&self) -> Json {
        let mut m = Map::new();
        m.insert("role".into(), Json::from(self.role.as_str()));
        m.insert("content".into(), Json::from(self.text.clone()));
        if !self.tool_calls.is_empty() {
            m.insert(
                "toolCalls".into(),
                Json::Array(
                    self.tool_calls
                        .iter()
                        .map(|c| serde_json::json!({ "id": c.id, "name": c.name, "args": c.args }))
                        .collect(),
                ),
            );
        }
        if let Some(id) = &self.tool_call_id {
            m.insert("toolCallId".into(), Json::from(id.clone()));
        }
        if let Some(name) = &self.tool_name {
            m.insert("name".into(), Json::from(name.clone()));
        }
        if self.is_error {
            m.insert("isError".into(), Json::Bool(true));
        }
        if !self.documents.is_empty() {
            m.insert(
                "documents".into(),
                Json::Array(
                    self.documents
                        .iter()
                        .map(|d| {
                            let mut o = Map::new();
                            o.insert("text".into(), Json::from(d.text.clone()));
                            if let Some(t) = &d.title {
                                o.insert("title".into(), Json::from(t.clone()));
                            }
                            if let Some(c) = &d.context {
                                o.insert("context".into(), Json::from(c.clone()));
                            }
                            if d.citations {
                                o.insert("citations".into(), Json::Bool(true));
                            }
                            Json::Object(o)
                        })
                        .collect(),
                ),
            );
        }
        if !self.images.is_empty() {
            m.insert(
                "images".into(),
                Json::Array(
                    self.images
                        .iter()
                        .map(|i| {
                            let mut o = Map::new();
                            if let Some(u) = &i.url {
                                o.insert("url".into(), Json::from(u.clone()));
                            }
                            if let Some(d) = &i.data {
                                o.insert("data".into(), Json::from(d.clone()));
                            }
                            if let Some(t) = &i.media_type {
                                o.insert("mediaType".into(), Json::from(t.clone()));
                            }
                            Json::Object(o)
                        })
                        .collect(),
                ),
            );
        }
        if !self.files.is_empty() {
            m.insert(
                "files".into(),
                Json::Array(self.files.iter().map(FilePart::to_json).collect()),
            );
        }
        if let Some(n) = &self.native {
            m.insert("native".into(), Json::from(n.clone()));
        }
        Json::Object(m)
    }

    /// Read a message back from the neutral JSON shape. Lenient about what is
    /// missing, strict about what is wrong: an unknown role is an error, not
    /// a silently dropped turn.
    pub fn from_json(v: &Json) -> Result<Msg, String> {
        let o = v
            .as_object()
            .ok_or_else(|| "each message must be a struct with a role and content".to_string())?;
        let get = |k: &str| -> Option<&Json> {
            o.iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(k))
                .map(|(_, v)| v)
        };
        let s = |k: &str| get(k).and_then(|v| v.as_str()).map(str::to_string);
        let role_s = s("role").ok_or_else(|| "a message has no role".to_string())?;
        let role = Role::parse(&role_s).ok_or_else(|| {
            format!("unknown message role [{role_s}] — expected system, user, assistant or tool")
        })?;
        let text = match get("content") {
            None | Some(Json::Null) => String::new(),
            Some(Json::String(t)) => t.clone(),
            // OpenAI-style content parts: keep the text parts.
            Some(Json::Array(parts)) => parts
                .iter()
                .filter_map(|p| {
                    p.as_str()
                        .map(str::to_string)
                        .or_else(|| p.get("text").and_then(|t| t.as_str()).map(str::to_string))
                })
                .collect::<Vec<_>>()
                .join(""),
            Some(other) => other.to_string(),
        };
        let mut msg = Msg::new(role, text);
        if let Some(Json::Array(calls)) = get("toolCalls").or_else(|| get("tool_calls")) {
            for c in calls {
                let name = c
                    .get("name")
                    .or_else(|| c.get("function").and_then(|f| f.get("name")))
                    .and_then(|n| n.as_str())
                    .unwrap_or_default()
                    .to_string();
                let args = c
                    .get("args")
                    .cloned()
                    .or_else(|| {
                        c.get("function")
                            .and_then(|f| f.get("arguments"))
                            .map(|a| match a {
                                Json::String(t) => {
                                    serde_json::from_str(t).unwrap_or(Json::String(t.clone()))
                                }
                                other => other.clone(),
                            })
                    })
                    .unwrap_or(Json::Object(Map::new()));
                msg.tool_calls.push(ToolCall {
                    id: c
                        .get("id")
                        .and_then(|i| i.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    name,
                    args,
                });
            }
        }
        msg.tool_call_id = s("toolCallId").or_else(|| s("tool_call_id"));
        msg.tool_name = s("name");
        msg.is_error = get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
        if let Some(Json::Array(docs)) = get("documents") {
            for d in docs {
                msg.documents.push(doc_from_json(d)?);
            }
        }
        if let Some(Json::Array(imgs)) = get("images") {
            for i in imgs {
                msg.images.push(img_from_json(i)?);
            }
        }
        if let Some(Json::Array(files)) = get("files") {
            for f in files {
                msg.files.push(file_from_json(f)?);
            }
        }
        msg.native = s("native").filter(|n| !n.is_empty());
        if role == Role::Tool && msg.tool_call_id.is_none() {
            return Err("a tool message needs the toolCallId it answers".into());
        }
        Ok(msg)
    }
}

pub fn doc_from_json(d: &Json) -> Result<Doc, String> {
    match d {
        Json::String(t) => Ok(Doc {
            text: t.clone(),
            ..Doc::default()
        }),
        Json::Object(o) => {
            let get = |k: &str| {
                o.iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(k))
                    .map(|(_, v)| v)
            };
            let text = get("text")
                .or_else(|| get("content"))
                .and_then(|v| v.as_str())
                .ok_or_else(|| "a document needs its text".to_string())?;
            Ok(Doc {
                text: text.to_string(),
                title: get("title").and_then(|v| v.as_str()).map(str::to_string),
                context: get("context").and_then(|v| v.as_str()).map(str::to_string),
                citations: get("citations")
                    .map(|v| match v {
                        Json::Bool(b) => *b,
                        Json::String(s) => s.eq_ignore_ascii_case("true") || s == "yes",
                        Json::Object(o) => {
                            o.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true)
                        }
                        _ => false,
                    })
                    .unwrap_or(false),
            })
        }
        _ => Err("a document is a string or a struct with text".into()),
    }
}

pub fn img_from_json(i: &Json) -> Result<Img, String> {
    match i {
        Json::String(u) => Ok(Img {
            url: Some(u.clone()),
            data: None,
            media_type: None,
        }),
        Json::Object(o) => {
            let get = |k: &str| {
                o.iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(k))
                    .and_then(|(_, v)| v.as_str())
                    .map(str::to_string)
            };
            let img = Img {
                url: get("url"),
                data: get("data"),
                media_type: get("mediaType"),
            };
            if img.url.is_none() && img.data.is_none() {
                return Err("an image needs a url or base64 data".into());
            }
            Ok(img)
        }
        _ => Err("an image is a URL string or a struct with url or data".into()),
    }
}

/// A tool the model may call.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Json,
}

/// Which tools the model may or must call.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolChoice {
    Auto,
    None,
    Required,
    Specific(Vec<String>),
}

impl ToolChoice {
    pub fn parse(v: &Json) -> Result<ToolChoice, String> {
        match v {
            Json::String(s) => match s.to_ascii_lowercase().as_str() {
                "auto" => Ok(ToolChoice::Auto),
                "none" => Ok(ToolChoice::None),
                "required" | "any" => Ok(ToolChoice::Required),
                _ => Ok(ToolChoice::Specific(vec![s.clone()])),
            },
            Json::Array(names) => Ok(ToolChoice::Specific(
                names
                    .iter()
                    .filter_map(|n| n.as_str().map(str::to_string))
                    .collect(),
            )),
            _ => Err("toolChoice is auto, none, required, a tool name or an array of names".into()),
        }
    }
}

/// Portable generation options, mapped by the backend onto each provider's
/// own spelling. Anything not here goes through `params` untouched.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GenOptions {
    pub top_p: Option<f64>,
    pub seed: Option<u64>,
    pub stop: Vec<String>,
    /// `minimal`, `low`, `medium`, `high`, `xhigh` or `max`, mapped by Rig.
    pub reasoning: Option<String>,
    /// Prompt caching: `none`, `short` or `long`.
    pub cache: Option<String>,
    /// Where a marker-cached prefix ends: `tools`, `system` or a message count.
    pub cache_points: Vec<Json>,
    pub parallel_tool_calls: Option<bool>,
    /// Drop an option the model cannot honour (with a warning) instead of
    /// failing the request. Off by default: a silently ignored option is a
    /// wrong answer nobody notices.
    pub on_unsupported_ignore: bool,
}

/// One request to a chat model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatRequest {
    pub system: Option<String>,
    pub messages: Vec<Msg>,
    pub tools: Vec<ToolSpec>,
    pub tool_choice: Option<ToolChoice>,
    pub temperature: Option<f64>,
    pub max_tokens: Option<u64>,
    /// Merged into the provider's request body as given: the pass-through
    /// that keeps anything a provider offers reachable.
    pub params: Map<String, Json>,
    /// Ask for native structured output with this JSON schema.
    pub output_schema: Option<Json>,
    pub options: GenOptions,
}

/// Token counts. Each provider reports a different subset; what it did not
/// report is zero, and `cost` is present only when the catalog prices the
/// model.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub total: u64,
    pub cached_input: u64,
    pub cache_write: u64,
    pub reasoning: u64,
    pub cost: Option<f64>,
}

impl Usage {
    pub fn add(&mut self, other: &Usage) {
        self.input += other.input;
        self.output += other.output;
        self.total += other.total;
        self.cached_input += other.cached_input;
        self.cache_write += other.cache_write;
        self.reasoning += other.reasoning;
        self.cost = match (self.cost, other.cost) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
    }

    pub fn to_json(&self) -> Json {
        let mut m = Map::new();
        m.insert("inputTokens".into(), Json::from(self.input));
        m.insert("outputTokens".into(), Json::from(self.output));
        m.insert("totalTokens".into(), Json::from(self.total));
        m.insert("cachedInputTokens".into(), Json::from(self.cached_input));
        m.insert("cacheWriteTokens".into(), Json::from(self.cache_write));
        m.insert("reasoningTokens".into(), Json::from(self.reasoning));
        if let Some(c) = self.cost {
            m.insert("cost".into(), Json::from(c));
        }
        Json::Object(m)
    }
}

/// One model turn.
#[derive(Clone, Debug, Default)]
pub struct Turn {
    pub text: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
    pub finish_reason: String,
    pub model: Option<String>,
    pub raw: Json,
    /// The assistant message, for the conversation.
    pub message: Option<Msg>,
    /// What the provider says supports the text (Anthropic documents).
    pub citations: Vec<Json>,
}

/// One piece of a streamed reply, as it arrives. Tool calls stream in three
/// steps (start with the tool's name, argument fragments, end with the whole
/// call) so a caller can show a call taking shape, or stop it before it runs.
#[derive(Clone, Debug, PartialEq)]
pub enum StreamPiece {
    Text(String),
    Reasoning(String),
    ToolStart { index: usize, name: String },
    ToolArgs { index: usize, json: String },
    ToolEnd { index: usize, call: ToolCall },
}

/// Audio to transcribe.
#[derive(Clone, Debug, Default)]
pub struct TranscribeRequest {
    pub data: Vec<u8>,
    pub filename: String,
    pub language: Option<String>,
    pub prompt: Option<String>,
    pub temperature: Option<f64>,
    pub params: Map<String, Json>,
}

#[derive(Clone, Debug, Default)]
pub struct Transcript {
    pub text: String,
    pub language: Option<String>,
    pub duration: Option<f64>,
    /// `{ start, end, text [, speaker] }` per segment, when the provider gives them.
    pub segments: Vec<Json>,
    pub usage: Usage,
    pub model: Option<String>,
    pub raw: Json,
}

/// A picture to make.
#[derive(Clone, Debug, Default)]
pub struct ImageRequest {
    pub prompt: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Reference images, for providers that edit or compose from them.
    pub images: Vec<Img>,
    pub params: Map<String, Json>,
}

/// Speech to synthesise.
#[derive(Clone, Debug, Default)]
pub struct SpeechRequest {
    pub text: String,
    pub voice: String,
    pub speed: Option<f64>,
    pub params: Map<String, Json>,
}

/// Bytes a model made: an image or audio.
#[derive(Clone, Debug, Default)]
pub struct Media {
    pub data: Vec<u8>,
    pub usage: Usage,
    pub model: Option<String>,
    pub raw: Json,
}

/// A file read for a model's context: its text, and its pages for a PDF.
#[derive(Clone, Debug, Default)]
pub struct LoadedFile {
    pub path: String,
    pub text: String,
    pub pages: Vec<String>,
}

/// The result of an embedding call.
#[derive(Clone, Debug, Default)]
pub struct Embedded {
    pub vectors: Vec<Vec<f64>>,
    pub usage: Usage,
    pub model: Option<String>,
}

/// Why a call failed, classified so CFML can `catch` by type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    /// The deadline passed.
    Timeout,
    /// Nothing answered: bad host, refused connection, TLS failure.
    Connection,
    /// The provider rejected the credentials.
    Auth,
    /// 429.
    RateLimit,
    /// The provider replied with an error.
    Provider,
    /// The request could not be built, or an option is not supported.
    Request,
    /// The extension was configured wrongly.
    Config,
    /// The model's structured output did not fit the schema.
    Output,
    /// The agent hit its turn cap.
    MaxTurns,
    /// The run was cancelled.
    Cancelled,
    /// A hook stopped a streamed reply part-way. The loop turns this into a
    /// `stopped` result; it reaches CFML only if something else goes wrong.
    Stopped,
}

impl ErrorKind {
    pub fn cfml_type(self) -> &'static str {
        match self {
            ErrorKind::Timeout => "rig.timeout",
            ErrorKind::Connection => "rig.connection",
            ErrorKind::Auth => "rig.auth",
            ErrorKind::RateLimit => "rig.rateLimit",
            ErrorKind::Provider => "rig.provider",
            ErrorKind::Request => "rig.request",
            ErrorKind::Config => "rig.config",
            ErrorKind::Output => "rig.output",
            ErrorKind::MaxTurns => "rig.maxTurns",
            ErrorKind::Cancelled => "rig.cancelled",
            ErrorKind::Stopped => "rig.stopped",
        }
    }
}

#[derive(Clone, Debug)]
pub struct AiError {
    pub kind: ErrorKind,
    pub message: String,
    /// The HTTP status the provider answered with, when it answered.
    pub status: Option<u16>,
}

impl AiError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> AiError {
        AiError {
            kind,
            message: message.into(),
            status: None,
        }
    }

    pub fn with_status(mut self, status: Option<u16>) -> AiError {
        self.status = status;
        self
    }

    pub fn config(message: impl Into<String>) -> AiError {
        AiError::new(ErrorKind::Config, message)
    }

    pub fn to_cfml(&self) -> rustcfml_module::Error {
        rustcfml_module::Error::custom(self.kind.cfml_type(), self.message.clone())
    }
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_survives_the_neutral_round_trip() {
        let mut m = Msg::new(Role::Assistant, "calling");
        m.tool_calls.push(ToolCall {
            id: "c1".into(),
            name: "weather".into(),
            args: serde_json::json!({ "city": "Paris" }),
        });
        m.native = Some("{\"role\":\"assistant\"}".into());
        let back = Msg::from_json(&m.to_json()).unwrap();
        assert_eq!(back, m);
    }

    #[test]
    fn openai_shaped_tool_calls_are_read_too() {
        let v = serde_json::json!({
            "role": "assistant", "content": null,
            "tool_calls": [{ "id": "x", "type": "function",
                "function": { "name": "f", "arguments": "{\"a\":1}" } }]
        });
        let m = Msg::from_json(&v).unwrap();
        assert_eq!(m.tool_calls[0].args, serde_json::json!({ "a": 1 }));
    }

    #[test]
    fn an_unknown_role_is_an_error_not_a_dropped_turn() {
        let e = Msg::from_json(&serde_json::json!({ "role": "narrator", "content": "x" }));
        assert!(e.unwrap_err().contains("narrator"));
    }

    #[test]
    fn a_tool_message_must_name_the_call_it_answers() {
        let e = Msg::from_json(&serde_json::json!({ "role": "tool", "content": "x" }));
        assert!(e.is_err());
    }

    #[test]
    fn usage_sums_and_keeps_cost_only_when_reported() {
        let mut u = Usage {
            input: 10,
            output: 5,
            total: 15,
            ..Usage::default()
        };
        u.add(&Usage {
            input: 1,
            output: 2,
            total: 3,
            cost: Some(0.5),
            ..Usage::default()
        });
        assert_eq!((u.input, u.output, u.total, u.cost), (11, 7, 18, Some(0.5)));
    }
}
