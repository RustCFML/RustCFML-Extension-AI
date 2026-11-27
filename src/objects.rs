//! The CFML classes: `AI` (a provider), `AIModel` (a model on it) and
//! `AIAgent` (a builder over a model).
//!
//! Mutators return `this` so calls chain; terminals return data. Every
//! terminal has a deadline and raises a catchable `rig.*` error.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustcfml_module::{abi, Ctx, Error, NativeClass, Result, Value};
use serde_json::{Map, Value as Json};

use crate::agent::{Budget, Decision, OutputMode, OutputSpec, RunSpec, StopFlag};
use crate::backend::{self, ChatBackend, Format, Provider, ProviderSpec};
use crate::bridge::{self, Bridge, ToolImpl};
use crate::convert::{self, arg, opt, opt_bool, opt_f64, opt_str, opt_u64};
use crate::mcp::McpServer;
use crate::retain::Kept;
use crate::runtime;
use crate::schema;
use crate::types::{
    doc_from_json, file_from_json, img_from_json, ChatRequest, GenOptions, ImageRequest, Msg, Role,
    SpeechRequest, ToolChoice, ToolSpec, TranscribeRequest,
};

pub const DEFAULT_TIMEOUT_MS: u64 = 120_000;
pub const DEFAULT_MAX_TURNS: u32 = 10;

/// The hook events an agent knows, as CFML spells them.
pub const HOOK_EVENTS: &[&str] = &[
    "start",
    "request",
    "response",
    "toolCall",
    "toolResult",
    "invalidToolCall",
    "turn",
    "toolCallStart",
    "toolCallDelta",
    "toolCallEnd",
    "reasoningDelta",
    "end",
];

/// Events that only a streamed reply produces: registering one makes `run()`
/// stream too, or the hook would never fire.
const STREAM_EVENTS: &[&str] = &[
    "toolcallstart",
    "toolcalldelta",
    "toolcallend",
    "reasoningdelta",
];

/// The method a hook's `{ model = someAIModel }` is resolved through. A
/// native object cannot be read back from a `Value`, so the model puts its
/// backend in a slot on this thread and the bridge takes it straight after.
pub const HANDOFF_METHOD: &str = "__rigHandoff";

/// A model handed over through [`HANDOFF_METHOD`]: its backend, and its own
/// `maxTokens` default, which a provider such as Anthropic cannot do without.
pub type Handoff = (Arc<dyn ChatBackend>, Option<u64>);

thread_local! {
    static HANDOFF: RefCell<Option<Handoff>> = const { RefCell::new(None) };
}

pub fn take_handoff() -> Option<Handoff> {
    HANDOFF.with(|h| h.borrow_mut().take())
}

/// What a byte string is, from its first bytes, for the `mediaType` of a
/// generated image or audio.
fn sniff(b: &[u8]) -> &'static str {
    let starts = |p: &[u8]| b.starts_with(p);
    if starts(b"\x89PNG") {
        "image/png"
    } else if starts(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if starts(b"GIF8") {
        "image/gif"
    } else if b.len() > 12 && starts(b"RIFF") && &b[8..12] == b"WEBP" {
        "image/webp"
    } else if b.len() > 12 && starts(b"RIFF") && &b[8..12] == b"WAVE" {
        "audio/wav"
    } else if starts(b"ID3") || starts(&[0xFF, 0xFB]) || starts(&[0xFF, 0xF3]) {
        "audio/mpeg"
    } else if starts(b"OggS") {
        "audio/ogg"
    } else if starts(b"fLaC") {
        "audio/flac"
    } else if b.len() > 8 && &b[4..8] == b"ftyp" {
        "audio/mp4"
    } else {
        "application/octet-stream"
    }
}

fn extension_for(media: &str) -> &'static str {
    match media {
        "audio/wav" => "wav",
        "audio/ogg" => "ogg",
        "audio/flac" => "flac",
        "audio/mp4" => "m4a",
        _ => "mp3",
    }
}

fn lower(method: &str) -> String {
    method.to_ascii_lowercase()
}

fn timeout_of(opts: Option<Value<'_>>, default_ms: u64) -> Result<Duration> {
    Ok(Duration::from_millis(
        opt_u64(opts, "timeout")?.unwrap_or(default_ms).max(1),
    ))
}

fn struct_opts<'a>(v: Option<Value<'a>>, what: &str) -> Result<Option<Value<'a>>> {
    match v {
        None => Ok(None),
        Some(v) if convert::is_struct(v) => Ok(Some(v)),
        Some(_) => Err(Error::expression(format!("{what} must be a struct"))),
    }
}

/// `params` (a struct merged into the request body) from an options struct.
fn params_from(opts: Option<Value<'_>>) -> Result<Map<String, Json>> {
    match opt(opts, "params") {
        None => Ok(Map::new()),
        Some(v) => match convert::to_json(v)? {
            Json::Object(m) => Ok(m),
            _ => Err(Error::expression("params must be a struct")),
        },
    }
}

/// The portable generation options an options struct may carry.
fn gen_options(opts: Option<Value<'_>>, base: &GenOptions) -> Result<GenOptions> {
    let mut g = base.clone();
    if let Some(v) = opt_f64(opts, "topP")? {
        g.top_p = Some(v);
    }
    if let Some(v) = opt_u64(opts, "seed")? {
        g.seed = Some(v);
    }
    if let Some(v) = opt(opts, "stop") {
        g.stop = match convert::to_json(v)? {
            Json::String(s) => vec![s],
            Json::Array(a) => a
                .into_iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect(),
            _ => {
                return Err(Error::expression(
                    "stop must be a string or an array of strings",
                ))
            }
        };
    }
    if let Some(v) = opt_str(opts, "reasoning") {
        g.reasoning = Some(v);
    }
    if let Some(v) = opt_str(opts, "cache") {
        g.cache = Some(v);
    }
    if let Some(v) = opt(opts, "cachePoints") {
        g.cache_points = match convert::to_json(v)? {
            Json::Array(a) => a,
            other => vec![other],
        };
    }
    if let Some(v) = opt_bool(opts, "parallelToolCalls") {
        g.parallel_tool_calls = Some(v);
    }
    if let Some(v) = opt_str(opts, "onUnsupported") {
        g.on_unsupported_ignore = v.eq_ignore_ascii_case("ignore");
    }
    Ok(g)
}

/// A prompt as a user message: a string, or a message struct with documents
/// and images.
fn input_message(v: Value<'_>, opts: Option<Value<'_>>) -> Result<Msg> {
    let mut msg = if v.kind() == abi::ty::STRUCT {
        let mut j = convert::to_json(v)?;
        if let Some(o) = j.as_object_mut() {
            if !o.keys().any(|k| k.eq_ignore_ascii_case("role")) {
                o.insert("role".into(), Json::from("user"));
            }
        }
        Msg::from_json(&j).map_err(Error::expression)?
    } else {
        Msg::user(v.to_string())
    };
    if let Some(d) = opt(opts, "documents") {
        for item in json_list(d)? {
            msg.documents
                .push(doc_from_json(&item).map_err(Error::expression)?);
        }
    }
    if let Some(i) = opt(opts, "images") {
        for item in json_list(i)? {
            msg.images
                .push(img_from_json(&item).map_err(Error::expression)?);
        }
    }
    if let Some(f) = opt(opts, "files") {
        for item in json_list(f)? {
            msg.files
                .push(file_from_json(&item).map_err(Error::expression)?);
        }
    }
    Ok(msg)
}

fn json_list(v: Value<'_>) -> Result<Vec<Json>> {
    Ok(match convert::to_json(v)? {
        Json::Array(a) => a,
        other => vec![other],
    })
}

// ---------------------------------------------------------------------------
// AI
// ---------------------------------------------------------------------------

pub struct CfmlAi {
    provider: Arc<dyn Provider>,
    default_model: Option<String>,
    timeout_ms: u64,
}

impl CfmlAi {
    pub fn create(args: &[Value<'_>]) -> Result<CfmlAi> {
        let first = arg(args, 0)
            .map(|v| v.to_string())
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                Error::expression(
                    "AI() needs a provider: a vendor (\"openai\", \"anthropic\", \"ollama\", …), \
                     a reference (\"anthropic/claude-opus-5-5\"), \"openai-compatible\" or a base URL",
                )
            })?;
        let opts = struct_opts(arg(args, 1), "AI() options")?;
        let mut spec = ProviderSpec::default();
        let mut default_model = opt_str(opts, "model");
        let first = first.trim().to_string();
        if first.contains("://") {
            spec.base_url = Some(first.clone());
            spec.vendor = opt_str(opts, "provider").unwrap_or_else(|| "openai-compatible".into());
            spec.label_only = true;
        } else if let Some((vendor, rest)) = first.split_once('/') {
            spec.vendor = vendor.to_string();
            // `vendor/format` names the grammar, not a model — but only the
            // three exact names, so a model id that happens to be an alias
            // (`deepseek/chat`) is still read as a model.
            match rest.to_ascii_lowercase().as_str() {
                "openai" | "anthropic" | "gemini" => {
                    spec.format = Some(Format::parse(rest).map_err(|e| e.to_cfml())?)
                }
                _ => default_model = default_model.or(Some(rest.to_string())),
            }
        } else {
            spec.vendor = first.clone();
        }
        if let Some(f) = opt_str(opts, "format") {
            spec.format = Some(Format::parse(&f).map_err(|e| e.to_cfml())?);
        }
        if let Some(u) = opt_str(opts, "baseUrl") {
            spec.base_url = Some(u);
        }
        spec.api_key = opt_str(opts, "apiKey");
        spec.api = opt_str(opts, "api");
        spec.anthropic_version = opt_str(opts, "anthropicVersion");
        if let Some(b) = opt(opts, "anthropicBeta") {
            spec.anthropic_betas = json_list(b)?
                .into_iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
        }
        if let Some(h) = opt(opts, "headers") {
            if !convert::is_struct(h) {
                return Err(Error::expression(
                    "headers must be a struct of name = value",
                ));
            }
            for k in h.keys()? {
                spec.headers.push((k.to_string(), h.key(k).to_string()));
            }
        }
        let timeout_ms = opt_u64(opts, "timeout")?
            .unwrap_or(DEFAULT_TIMEOUT_MS)
            .max(1);
        let provider = backend::connect(&spec).map_err(|e| e.to_cfml())?;
        Ok(CfmlAi {
            provider,
            default_model,
            timeout_ms,
        })
    }

    fn model_named(&self, name: Option<String>, opts: Option<Value<'_>>) -> Result<CfmlModel> {
        let name = name.or_else(|| self.default_model.clone()).ok_or_else(|| {
            Error::expression(
                "no model named: pass one to model( name ), or create the provider with a \
                 reference such as AI( \"openai/gpt-5.5\" ) or a model option",
            )
        })?;
        CfmlModel::new(self.provider.clone(), name, self.timeout_ms, opts)
    }
}

impl NativeClass for CfmlAi {
    const CLASS_NAME: &'static str = "AI";

    fn new(_ctx: &Ctx, args: &[Value]) -> Result<Self> {
        CfmlAi::create(args)
    }

    fn method_params(method: &str) -> Option<&'static str> {
        Some(match lower(method).as_str() {
            "model" => "name,options",
            "info" | "models" => "",
            "chat" => "input,options",
            "embed" => "input,options",
            "agent" => "",
            _ => return None,
        })
    }

    fn call<'a>(&self, ctx: &'a Ctx, method: &str, args: &[Value<'a>]) -> Result<Value<'a>> {
        match lower(method).as_str() {
            "model" => {
                let name = arg(args, 0)
                    .map(|v| v.to_string())
                    .filter(|s| !s.is_empty());
                let opts = struct_opts(arg(args, 1), "model() options")?;
                Ok(ctx.new_object(self.model_named(name, opts)?))
            }
            "info" => {
                let i = self.provider.info();
                let s = ctx.strukt();
                s.put("vendor", ctx.string(&i.vendor))?;
                s.put("format", ctx.string(i.format.as_str()))?;
                s.put("baseUrl", ctx.string(&i.base_url))?;
                s.put("api", ctx.string(&i.api))?;
                s.put("keySource", ctx.string(&i.key_source))?;
                s.put(
                    "defaultModel",
                    self.default_model
                        .as_deref()
                        .map(|m| ctx.string(m))
                        .unwrap_or_else(|| ctx.null()),
                )?;
                s.put("timeout", ctx.int(self.timeout_ms as i64))?;
                Ok(s)
            }
            "models" => {
                let fut = self.provider.models();
                let ids = runtime::block_on(
                    fut,
                    Duration::from_millis(self.timeout_ms),
                    "listing models",
                )
                .map_err(|e| e.to_cfml())?;
                let arr = ctx.array_with_capacity(ids.len());
                for id in ids {
                    arr.push(ctx.string(id))?;
                }
                Ok(arr)
            }
            // Shortcuts on the default model.
            "chat" | "embed" | "agent" => {
                let m = self.model_named(None, None)?;
                m.call(ctx, method, args)
            }
            other => Err(Error::new(format!("AI has no method [{other}]"))),
        }
    }
}

// ---------------------------------------------------------------------------
// AIModel
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct ModelDefaults {
    system: Option<String>,
    temperature: Option<f64>,
    max_tokens: Option<u64>,
    dimensions: Option<usize>,
    params: Map<String, Json>,
    gen: GenOptions,
}

pub struct CfmlModel {
    provider: Arc<dyn Provider>,
    chat: Arc<dyn ChatBackend>,
    name: String,
    timeout_ms: u64,
    defaults: ModelDefaults,
}

impl CfmlModel {
    fn new(
        provider: Arc<dyn Provider>,
        name: String,
        timeout_ms: u64,
        opts: Option<Value<'_>>,
    ) -> Result<Self> {
        let chat = provider.chat(&name).map_err(|e| e.to_cfml())?;
        let defaults = ModelDefaults {
            system: opt_str(opts, "system"),
            temperature: opt_f64(opts, "temperature")?,
            max_tokens: opt_u64(opts, "maxTokens")?,
            dimensions: opt_u64(opts, "dimensions")?.map(|d| d as usize),
            params: params_from(opts)?,
            gen: gen_options(opts, &GenOptions::default())?,
        };
        let timeout_ms = opt_u64(opts, "timeout")?.unwrap_or(timeout_ms).max(1);
        Ok(CfmlModel {
            provider,
            chat,
            name,
            timeout_ms,
            defaults,
        })
    }

    fn chat<'a>(&self, ctx: &'a Ctx, args: &[Value<'a>]) -> Result<Value<'a>> {
        let input = arg(args, 0)
            .ok_or_else(|| Error::expression("chat() needs a prompt or an array of messages"))?;
        let opts = struct_opts(arg(args, 1), "chat() options")?;
        let mut req = ChatRequest {
            system: opt_str(opts, "system").or_else(|| self.defaults.system.clone()),
            temperature: opt_f64(opts, "temperature")?.or(self.defaults.temperature),
            max_tokens: opt_u64(opts, "maxTokens")?.or(self.defaults.max_tokens),
            options: gen_options(opts, &self.defaults.gen)?,
            ..ChatRequest::default()
        };
        req.params = self.defaults.params.clone();
        req.params.extend(params_from(opts)?);
        req.messages = if input.kind() == abi::ty::ARRAY {
            bridge::messages_from_cfml(input)?
        } else {
            vec![input_message(input, opts)?]
        };
        if let Some(t) = opt(opts, "tools") {
            req.tools = tool_specs_from(t)?;
        }
        if let Some(c) = opt(opts, "toolChoice") {
            req.tool_choice =
                Some(ToolChoice::parse(&convert::to_json(c)?).map_err(Error::expression)?);
        }
        let schema = match opt(opts, "output").or_else(|| opt(opts, "schema")) {
            Some(s) => Some(convert::to_json(s)?),
            None => None,
        };
        req.output_schema = schema.clone();
        let deadline = timeout_of(opts, self.timeout_ms)?;
        let fut = self.chat.complete(req);
        let turn = runtime::block_on(fut, deadline, "chat()").map_err(|e| e.to_cfml())?;

        let s = ctx.strukt();
        s.put("text", ctx.string(&turn.text))?;
        s.put("usage", convert::to_cfml(ctx, &turn.usage.to_json())?)?;
        s.put("finishReason", ctx.string(&turn.finish_reason))?;
        s.put(
            "model",
            turn.model
                .as_deref()
                .map(|m| ctx.string(m))
                .unwrap_or_else(|| ctx.null()),
        )?;
        let calls = ctx.array_with_capacity(turn.tool_calls.len());
        for c in &turn.tool_calls {
            calls.push(convert::to_cfml(
                ctx,
                &serde_json::json!({ "id": c.id, "name": c.name, "args": c.args }),
            )?)?;
        }
        s.put("toolCalls", calls)?;
        s.put("reasoning", ctx.string(&turn.reasoning))?;
        s.put(
            "citations",
            convert::to_cfml(ctx, &Json::Array(turn.citations.clone()))?,
        )?;
        let message = turn
            .message
            .clone()
            .unwrap_or_else(|| Msg::new(Role::Assistant, turn.text.clone()));
        s.put("message", convert::to_cfml(ctx, &message.to_json())?)?;
        if schema.is_some() {
            let parsed = rig_core_json_in_text(&turn.text);
            s.put(
                "output",
                match parsed {
                    Some(v) => convert::to_cfml(ctx, &v)?,
                    None => ctx.null(),
                },
            )?;
        }
        if opt_bool(opts, "raw").unwrap_or(false) {
            s.put("raw", convert::to_cfml(ctx, &turn.raw)?)?;
        }
        Ok(s)
    }

    fn embed<'a>(&self, ctx: &'a Ctx, args: &[Value<'a>]) -> Result<Value<'a>> {
        let input = arg(args, 0)
            .ok_or_else(|| Error::expression("embed() needs a string or an array of strings"))?;
        let opts = struct_opts(arg(args, 1), "embed() options")?;
        let single = input.kind() != abi::ty::ARRAY;
        let texts: Vec<String> = if single {
            vec![input.to_string()]
        } else {
            input.to_vec()?.into_iter().map(|v| v.to_string()).collect()
        };
        if texts.is_empty() {
            return Err(Error::expression("embed() was given an empty array"));
        }
        let dims = opt_u64(opts, "dimensions")?
            .map(|d| d as usize)
            .or(self.defaults.dimensions);
        let embedder = self
            .provider
            .embedder(&self.name, dims)
            .map_err(|e| e.to_cfml())?;
        let deadline = timeout_of(opts, self.timeout_ms)?;
        let out = runtime::block_on(embedder.embed(texts), deadline, "embed()")
            .map_err(|e| e.to_cfml())?;

        let vector = |v: &Vec<f64>| -> Result<Value<'a>> {
            let a = ctx.array_with_capacity(v.len());
            for x in v {
                a.push(ctx.double(*x))?;
            }
            Ok(a)
        };
        let vectors = if single {
            vector(&out.vectors[0])?
        } else {
            let all = ctx.array_with_capacity(out.vectors.len());
            for v in &out.vectors {
                all.push(vector(v)?)?;
            }
            all
        };
        if !opt_bool(opts, "detail").unwrap_or(false) {
            return Ok(vectors);
        }
        let s = ctx.strukt();
        s.put(if single { "vector" } else { "vectors" }, vectors)?;
        s.put(
            "dimensions",
            ctx.int(out.vectors.first().map(|v| v.len()).unwrap_or(0) as i64),
        )?;
        s.put("count", ctx.int(out.vectors.len() as i64))?;
        s.put("usage", convert::to_cfml(ctx, &out.usage.to_json())?)?;
        s.put(
            "model",
            ctx.string(out.model.as_deref().unwrap_or(&self.name)),
        )?;
        Ok(s)
    }
}

impl CfmlModel {
    /// `transcribe( pathOrBinary [, options] )`
    fn transcribe<'a>(&self, ctx: &'a Ctx, args: &[Value<'a>]) -> Result<Value<'a>> {
        let source = arg(args, 0).ok_or_else(|| {
            Error::expression("transcribe() needs a file path or the audio as binary")
        })?;
        let opts = struct_opts(arg(args, 1), "transcribe() options")?;
        let (data, name) = if source.kind() == abi::ty::BINARY {
            (source.as_bytes()?.to_vec(), None)
        } else {
            let path = source.to_string();
            let data = std::fs::read(&path).map_err(|e| {
                Error::expression(format!(
                    "transcribe() could not read [{path}]: {e} — pass an absolute path (expandPath()) or binary"
                ))
            })?;
            let name = std::path::Path::new(&path)
                .file_name()
                .map(|n| n.to_string_lossy().to_string());
            (data, name)
        };
        let filename = opt_str(opts, "filename")
            .or(name)
            .unwrap_or_else(|| format!("audio.{}", extension_for(sniff(&data))));
        let req = TranscribeRequest {
            data,
            filename,
            language: opt_str(opts, "language"),
            prompt: opt_str(opts, "prompt"),
            temperature: opt_f64(opts, "temperature")?,
            params: params_from(opts)?,
        };
        let deadline = timeout_of(opts, self.timeout_ms)?;
        let t = runtime::block_on(
            self.provider.transcribe(&self.name, req),
            deadline,
            "transcribe()",
        )
        .map_err(|e| e.to_cfml())?;
        let s = ctx.strukt();
        s.put("text", ctx.string(&t.text))?;
        s.put(
            "language",
            t.language
                .as_deref()
                .map(|l| ctx.string(l))
                .unwrap_or_else(|| ctx.null()),
        )?;
        s.put(
            "duration",
            t.duration
                .map(|d| ctx.double(d))
                .unwrap_or_else(|| ctx.null()),
        )?;
        s.put("segments", convert::to_cfml(ctx, &Json::Array(t.segments))?)?;
        s.put("usage", convert::to_cfml(ctx, &t.usage.to_json())?)?;
        s.put(
            "model",
            ctx.string(t.model.as_deref().unwrap_or(&self.name)),
        )?;
        if opt_bool(opts, "raw").unwrap_or(false) {
            s.put("raw", convert::to_cfml(ctx, &t.raw)?)?;
        }
        Ok(s)
    }

    /// `generateImage( prompt [, options] )`
    fn generate_image<'a>(&self, ctx: &'a Ctx, args: &[Value<'a>]) -> Result<Value<'a>> {
        let prompt = arg(args, 0)
            .map(|v| v.to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::expression("generateImage() needs a prompt"))?;
        let opts = struct_opts(arg(args, 1), "generateImage() options")?;
        let mut req = ImageRequest {
            prompt,
            width: opt_u64(opts, "width")?.map(|w| w as u32),
            height: opt_u64(opts, "height")?.map(|h| h as u32),
            params: params_from(opts)?,
            ..ImageRequest::default()
        };
        // `size = "1024x1024"`, the spelling OpenAI's API uses.
        if let Some(size) = opt_str(opts, "size") {
            let (w, h) = size
                .split_once(['x', 'X'])
                .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
                .ok_or_else(|| Error::expression("size is \"WIDTHxHEIGHT\", e.g. \"1024x1024\""))?;
            req.width = Some(w);
            req.height = Some(h);
        }
        if let Some(i) = opt(opts, "images") {
            for item in json_list(i)? {
                req.images
                    .push(img_from_json(&item).map_err(Error::expression)?);
            }
        }
        let deadline = timeout_of(opts, self.timeout_ms)?;
        let m = runtime::block_on(
            self.provider.generate_image(&self.name, req),
            deadline,
            "generateImage()",
        )
        .map_err(|e| e.to_cfml())?;
        self.media_result(ctx, "image", m, opts)
    }

    /// `speak( text [, options] )`
    fn speak<'a>(&self, ctx: &'a Ctx, args: &[Value<'a>]) -> Result<Value<'a>> {
        let text = arg(args, 0)
            .map(|v| v.to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::expression("speak() needs the text to say"))?;
        let opts = struct_opts(arg(args, 1), "speak() options")?;
        let req = SpeechRequest {
            text,
            voice: opt_str(opts, "voice").unwrap_or_else(|| "alloy".into()),
            speed: opt_f64(opts, "speed")?,
            params: params_from(opts)?,
        };
        let deadline = timeout_of(opts, self.timeout_ms)?;
        let m = runtime::block_on(self.provider.speak(&self.name, req), deadline, "speak()")
            .map_err(|e| e.to_cfml())?;
        self.media_result(ctx, "audio", m, opts)
    }

    fn media_result<'a>(
        &self,
        ctx: &'a Ctx,
        key: &str,
        m: crate::types::Media,
        opts: Option<Value<'a>>,
    ) -> Result<Value<'a>> {
        let s = ctx.strukt();
        s.put("mediaType", ctx.string(sniff(&m.data)))?;
        s.put(key, ctx.binary(&m.data))?;
        s.put("bytes", ctx.int(m.data.len() as i64))?;
        s.put("usage", convert::to_cfml(ctx, &m.usage.to_json())?)?;
        s.put(
            "model",
            ctx.string(m.model.as_deref().unwrap_or(&self.name)),
        )?;
        if opt_bool(opts, "raw").unwrap_or(false) {
            s.put("raw", convert::to_cfml(ctx, &m.raw)?)?;
        }
        Ok(s)
    }
}

fn rig_core_json_in_text(text: &str) -> Option<Json> {
    rig_core::structured_output::json_in_text::<Json>(text).ok()
}

/// Tool declarations without implementations, for `chat( …, { tools } )`.
fn tool_specs_from(v: Value<'_>) -> Result<Vec<ToolSpec>> {
    json_list(v)?
        .into_iter()
        .map(|t| {
            let o = t.as_object().ok_or_else(|| {
                Error::expression("each tool is a struct with name, description and parameters")
            })?;
            let get = |k: &str| {
                o.iter()
                    .find(|(key, _)| key.eq_ignore_ascii_case(k))
                    .map(|(_, v)| v.clone())
            };
            Ok(ToolSpec {
                name: get("name")
                    .and_then(|n| n.as_str().map(str::to_string))
                    .ok_or_else(|| Error::expression("a tool needs a name"))?,
                description: get("description")
                    .and_then(|n| n.as_str().map(str::to_string))
                    .unwrap_or_default(),
                parameters: get("parameters")
                    .unwrap_or_else(|| serde_json::json!({ "type": "object", "properties": {} })),
            })
        })
        .collect()
}

impl NativeClass for CfmlModel {
    const CLASS_NAME: &'static str = "AIModel";

    fn new(_ctx: &Ctx, _args: &[Value]) -> Result<Self> {
        Err(Error::new(
            "create a model with AI( … ).model( name ), not createObject()",
        ))
    }

    fn method_params(method: &str) -> Option<&'static str> {
        Some(match lower(method).as_str() {
            "chat" | "embed" => "input,options",
            "transcribe" => "audio,options",
            "generateimage" => "prompt,options",
            "speak" => "text,options",
            "agent" | "name" => "",
            _ => return None,
        })
    }

    fn call<'a>(&self, ctx: &'a Ctx, method: &str, args: &[Value<'a>]) -> Result<Value<'a>> {
        let m = lower(method);
        if m == HANDOFF_METHOD.to_ascii_lowercase() {
            HANDOFF.with(|h| *h.borrow_mut() = Some((self.chat.clone(), self.defaults.max_tokens)));
            return Ok(ctx.null());
        }
        match m.as_str() {
            "chat" => self.chat(ctx, args),
            "embed" => self.embed(ctx, args),
            "transcribe" => self.transcribe(ctx, args),
            "generateimage" => self.generate_image(ctx, args),
            "speak" => self.speak(ctx, args),
            "name" => Ok(ctx.string(&self.name)),
            "agent" => {
                let mut state = AgentState {
                    temperature: self.defaults.temperature,
                    max_tokens: self.defaults.max_tokens,
                    params: self.defaults.params.clone(),
                    options: self.defaults.gen.clone(),
                    instructions: self.defaults.system.clone(),
                    timeout_ms: self.timeout_ms,
                    ..AgentState::default()
                };
                state.max_turns = DEFAULT_MAX_TURNS;
                Ok(ctx.new_object(CfmlAgent {
                    chat: self.chat.clone(),
                    provider: self.provider.clone(),
                    json_mode_param: self.provider.info().format == Format::OpenAi,
                    state: Mutex::new(state),
                }))
            }
            other => Err(Error::new(format!("AIModel has no method [{other}]"))),
        }
    }
}

// ---------------------------------------------------------------------------
// AIAgent
// ---------------------------------------------------------------------------

/// Where a declared tool's implementation comes from when `run()` does not
/// supply one.
enum Stored {
    None,
    Closure(Kept),
    Instance { obj: Arc<Kept>, method: String },
    Path { path: String, method: String },
}

/// Whether a tool's calls wait for a person.
enum Approval {
    No,
    Always,
    /// A CFML predicate decides per call, from the call's arguments.
    When(Kept),
}

struct AgentTool {
    spec: ToolSpec,
    stored: Stored,
    approval: Approval,
}

#[derive(Default)]
struct AgentState {
    instructions: Option<String>,
    temperature: Option<f64>,
    max_tokens: Option<u64>,
    max_turns: u32,
    params: Map<String, Json>,
    options: GenOptions,
    output: Option<OutputSpec>,
    tool_choice: Option<ToolChoice>,
    tools: Vec<AgentTool>,
    mcp: Vec<Arc<McpServer>>,
    timeout_ms: u64,
    /// Hook handlers, (lower-case event, closure), in registration order.
    hooks: Vec<(String, Kept)>,
    budget: Budget,
}

pub struct CfmlAgent {
    chat: Arc<dyn ChatBackend>,
    provider: Arc<dyn Provider>,
    json_mode_param: bool,
    state: Mutex<AgentState>,
}

/// `budget()`'s struct, or the `budget` run option.
fn budget_from(v: Value<'_>, base: &Budget) -> Result<Budget> {
    if !convert::is_struct(v) {
        return Err(Error::expression(
            "a budget is a struct: { tokens, cost, toolCalls }",
        ));
    }
    let o = Some(v);
    let mut b = base.clone();
    if let Some(t) = opt_u64(o, "tokens")?.or(opt_u64(o, "totalTokens")?) {
        b.tokens = Some(t);
    }
    if let Some(c) = opt_f64(o, "cost")? {
        b.cost = Some(c);
    }
    if let Some(n) = opt_u64(o, "toolCalls")? {
        b.tool_calls = Some(n);
    }
    Ok(b)
}

/// The canonical spelling of a hook event, or an error naming the known ones.
fn hook_event(name: &str) -> Result<&'static str> {
    HOOK_EVENTS
        .iter()
        .find(|e| e.eq_ignore_ascii_case(name))
        .copied()
        .ok_or_else(|| {
            Error::expression(format!(
                "unknown hook event [{name}] — expected one of {}",
                HOOK_EVENTS.join(", ")
            ))
        })
}

impl CfmlAgent {
    fn state(&self) -> std::sync::MutexGuard<'_, AgentState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn add_tool(&self, tool: AgentTool) {
        let mut st = self.state();
        // Declaring a name again replaces it, so a builder can be re-run
        // with a changed tool without starting over.
        st.tools
            .retain(|t| !t.spec.name.eq_ignore_ascii_case(&tool.spec.name));
        st.tools.push(tool);
    }

    /// `.tool( name, description, parameters [, fn or { handler, needsApproval } ] )`
    fn tool<'a>(&self, ctx: &'a Ctx, args: &[Value<'a>]) -> Result<()> {
        let name = arg(args, 0)
            .map(|v| v.to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::expression("tool() needs a name"))?;
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            || name.len() > 64
        {
            return Err(Error::expression(format!(
                "tool name [{name}] must be 1-64 letters, digits, _ or -, which is what every provider accepts"
            )));
        }
        let description = arg(args, 1).map(|v| v.to_string()).unwrap_or_default();
        let parameters = match arg(args, 2) {
            Some(p) => convert::to_json(p)?,
            None => serde_json::json!({ "type": "object", "properties": {} }),
        };
        if !parameters.is_object() {
            return Err(Error::expression(
                "tool() parameters must be a JSON-schema struct",
            ));
        }
        let mut stored = Stored::None;
        let mut approval = Approval::No;
        if let Some(extra) = arg(args, 3) {
            if convert::is_function(extra) {
                stored = Stored::Closure(Kept::keep(ctx, extra)?);
            } else if convert::is_struct(extra) {
                if let Some(h) = opt(Some(extra), "handler") {
                    if !convert::is_function(h) {
                        return Err(Error::expression("tool() handler must be a function"));
                    }
                    stored = Stored::Closure(Kept::keep(ctx, h)?);
                }
                approval = match opt(Some(extra), "needsApproval") {
                    Some(f) if convert::is_function(f) => Approval::When(Kept::keep(ctx, f)?),
                    Some(b) if b.is_true() => Approval::Always,
                    _ => Approval::No,
                };
            } else {
                return Err(Error::expression(
                    "tool()'s fourth argument is a function or { handler, needsApproval }",
                ));
            }
        }
        self.add_tool(AgentTool {
            spec: ToolSpec {
                name,
                description,
                parameters,
            },
            stored,
            approval,
        });
        Ok(())
    }

    /// `.tools( componentInstanceOrPath [, { needsApproval = [ names ] } ] )`
    fn tools<'a>(&self, ctx: &'a Ctx, args: &[Value<'a>]) -> Result<()> {
        let target = arg(args, 0)
            .ok_or_else(|| Error::expression("tools() needs a component or a component path"))?;
        let opts = struct_opts(arg(args, 1), "tools() options")?;
        let approval: Vec<String> = match opt(opts, "needsApproval") {
            Some(v) => json_list(v)?
                .into_iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect(),
            None => Vec::new(),
        };
        let (meta, holder): (Json, Option<Arc<Kept>>) = if target.kind() == abi::ty::STRING {
            let path = target.to_string();
            (convert::to_json(ctx.component_metadata(&path)?)?, None)
        } else if target.kind() == abi::ty::COMPONENT {
            let m = ctx.call("getMetadata", &[target])?;
            (
                convert::to_json(m)?,
                Some(Arc::new(Kept::keep(ctx, target)?)),
            )
        } else {
            return Err(Error::expression(
                "tools() takes a component instance or a component path",
            ));
        };
        let found = schema::tools_from_metadata(&meta).map_err(Error::expression)?;
        if found.is_empty() {
            return Err(Error::expression(
                "the component has no tools: mark public functions with a tool annotation, e.g. \
                 `function weather( required string city ) tool=\"Current weather\" {}`",
            ));
        }
        let path = if holder.is_none() {
            Some(target.to_string())
        } else {
            None
        };
        for t in found {
            let needs = approval
                .iter()
                .any(|a| a.eq_ignore_ascii_case(&t.spec.name));
            let stored = match (&holder, &path) {
                (Some(obj), _) => Stored::Instance {
                    obj: obj.clone(),
                    method: t.method.clone(),
                },
                (None, Some(p)) => Stored::Path {
                    path: p.clone(),
                    method: t.method.clone(),
                },
                _ => Stored::None,
            };
            self.add_tool(AgentTool {
                spec: t.spec,
                stored,
                approval: if needs {
                    Approval::Always
                } else {
                    Approval::No
                },
            });
        }
        Ok(())
    }

    /// The terminals: run, stream, resume and step share this.
    #[allow(clippy::too_many_arguments)]
    fn execute<'a>(
        &self,
        ctx: &'a Ctx,
        history: Vec<Msg>,
        input: Option<Msg>,
        decisions: HashMap<String, Decision>,
        opts: Option<Value<'a>>,
        on_delta: Option<Value<'a>>,
        step: bool,
    ) -> Result<Value<'a>> {
        let run_tools = match opt(opts, "tools") {
            Some(t) if convert::is_struct(t) => Some(t),
            Some(_) => {
                return Err(Error::expression(
                    "run()'s tools option is a struct of name = function",
                ))
            }
            None => None,
        };
        // Build everything from the state, then let the lock go BEFORE the
        // run: a tool may call back into this same agent.
        let spec = {
            let st = self.state();
            let mut impls: HashMap<String, ToolImpl<'a>> = HashMap::new();
            let mut instances: HashMap<String, Value<'a>> = HashMap::new();
            for t in &st.tools {
                let given = run_tools.and_then(|rt| {
                    rt.keys()
                        .ok()?
                        .into_iter()
                        .find(|k| k.eq_ignore_ascii_case(&t.spec.name))
                        .map(|k| rt.key(k))
                });
                let imp = match (given, &t.stored) {
                    (Some(f), _) => {
                        if !convert::is_function(f) {
                            return Err(Error::expression(format!("tools.{} must be a function", t.spec.name)));
                        }
                        ToolImpl::Fn(f)
                    }
                    (None, Stored::Closure(r)) => ToolImpl::Fn(r.value(ctx)),
                    (None, Stored::Instance { obj, method }) => ToolImpl::Method { target: obj.value(ctx), method: method.clone() },
                    (None, Stored::Path { path, method }) => {
                        let target = match instances.get(path) {
                            Some(v) => *v,
                            None => {
                                let v = ctx.new_component(path, &[])?;
                                instances.insert(path.clone(), v);
                                v
                            }
                        };
                        ToolImpl::Method { target, method: method.clone() }
                    }
                    (None, Stored::None) => {
                        return Err(Error::expression(format!(
                            "tool [{}] has no implementation: pass it as the fourth argument of tool(), \
                             or in run( input, {{ tools = {{ {}: function( … ) {{ … }} }} }} )",
                            t.spec.name, t.spec.name
                        )))
                    }
                };
                impls.insert(t.spec.name.clone(), imp);
            }
            // Hooks: the agent's, then any given to this run, in order.
            let mut hooks: HashMap<String, Vec<Value<'a>>> = HashMap::new();
            for (event, k) in &st.hooks {
                hooks.entry(event.clone()).or_default().push(k.value(ctx));
            }
            if let Some(h) = opt(opts, "hooks") {
                if !convert::is_struct(h) {
                    return Err(Error::expression(
                        "run()'s hooks option is a struct of event = function (or an array of them)",
                    ));
                }
                for k in h.keys()? {
                    let event = hook_event(k)?.to_ascii_lowercase();
                    let v = h.key(k);
                    let fns = if v.kind() == abi::ty::ARRAY {
                        v.to_vec()?
                    } else {
                        vec![v]
                    };
                    for f in fns {
                        if !convert::is_function(f) {
                            return Err(Error::expression(format!("hooks.{k} must be a function")));
                        }
                        hooks.entry(event.clone()).or_default().push(f);
                    }
                }
            }
            let mut predicates: HashMap<String, Value<'a>> = HashMap::new();
            for t in &st.tools {
                if let Approval::When(k) = &t.approval {
                    predicates.insert(t.spec.name.clone(), k.value(ctx));
                }
            }
            let hook_names: HashSet<String> = hooks.keys().cloned().collect();
            let streamed_hooks = STREAM_EVENTS.iter().any(|e| hook_names.contains(*e));
            let budget = match opt(opts, "budget") {
                Some(b) => budget_from(b, &st.budget)?,
                None => st.budget.clone(),
            };
            let stop = StopFlag::default();
            let on_max = opt_str(opts, "onMaxTurns").unwrap_or_else(|| "error".into());
            let spec = RunSpec {
                chat: self.chat.clone(),
                provider: Some(self.provider.clone()),
                system: st.instructions.clone(),
                history,
                input,
                decisions,
                tools: st.tools.iter().map(|t| t.spec.clone()).collect(),
                needs_approval: st
                    .tools
                    .iter()
                    .filter(|t| matches!(t.approval, Approval::Always))
                    .map(|t| t.spec.name.clone())
                    .collect(),
                approval_when: predicates.keys().cloned().collect(),
                remote: st
                    .mcp
                    .iter()
                    .map(|m| m.clone() as Arc<dyn crate::agent::RemoteTools>)
                    .collect(),
                tool_choice: st.tool_choice.clone(),
                temperature: st.temperature,
                max_tokens: st.max_tokens,
                params: st.params.clone(),
                options: st.options.clone(),
                output: st.output.clone(),
                max_turns: if step {
                    u32::MAX
                } else {
                    opt_u64(opts, "maxTurns")?
                        .map(|n| n as u32)
                        .unwrap_or(st.max_turns)
                        .max(1)
                },
                stream: on_delta.is_some() || streamed_hooks,
                deltas: on_delta.is_some(),
                return_at_max_turns: on_max.eq_ignore_ascii_case("return"),
                json_mode_param: self.json_mode_param,
                hooks: hook_names,
                budget,
                step,
                stop: stop.clone(),
            };
            (spec, impls, hooks, predicates, stop)
        };
        let (spec, impls, hooks, predicates, stop) = spec;
        let deadline = timeout_of(opts, self.state().timeout_ms)?;
        let outcome = Bridge::new(ctx, impls, on_delta)
            .with_hooks(hooks, predicates, stop)
            .drive(spec, deadline)?;
        bridge::outcome_to_cfml(ctx, &outcome, opt_bool(opts, "raw").unwrap_or(false), step)
    }

    fn describe<'a>(&self, ctx: &'a Ctx) -> Result<Value<'a>> {
        let st = self.state();
        let tools: Vec<Json> = st
            .tools
            .iter()
            .map(|t| {
                serde_json::json!({
                    "name": t.spec.name,
                    "description": t.spec.description,
                    "parameters": t.spec.parameters,
                    "needsApproval": match &t.approval {
                        Approval::No => Json::Bool(false),
                        Approval::Always => Json::Bool(true),
                        Approval::When(_) => Json::from("function"),
                    },
                    "implementation": match &t.stored {
                        Stored::None => "run()".to_string(),
                        Stored::Closure(_) => "closure".to_string(),
                        Stored::Instance { method, .. } => format!("component.{method}()"),
                        Stored::Path { path, method } => format!("{path}.{method}()"),
                    },
                })
            })
            .collect();
        let d = serde_json::json!({
            "instructions": st.instructions,
            "temperature": st.temperature,
            "maxTokens": st.max_tokens,
            "maxTurns": st.max_turns,
            "params": st.params,
            "output": st.output.as_ref().map(|o| serde_json::json!({ "schema": o.schema, "mode": o.mode.as_str() })),
            "tools": tools,
            "mcp": st.mcp.iter().map(|m| m.url().to_string()).collect::<Vec<_>>(),
            "timeout": st.timeout_ms,
            "hooks": st.hooks.iter().map(|(e, _)| {
                HOOK_EVENTS.iter().find(|h| h.eq_ignore_ascii_case(e)).copied().unwrap_or("")
            }).collect::<Vec<_>>(),
            "budget": serde_json::json!({ "tokens": st.budget.tokens, "cost": st.budget.cost,
                "toolCalls": st.budget.tool_calls }),
        });
        convert::to_cfml(ctx, &d)
    }
}

/// A string that holds stored messages (`serializeJSON( result.messages )`)
/// rather than a prompt.
fn looks_like_json(v: Value<'_>) -> bool {
    // A prompt may start with "[" too, so it has to parse as an array.
    v.as_str()
        .ok()
        .filter(|s| s.trim_start().starts_with('['))
        .and_then(|s| serde_json::from_str::<Json>(s).ok())
        .is_some_and(|j| j.is_array())
}

/// `resume()`'s input: a string, nothing, or `{ approve, deny, reason, content }`.
/// Returns the new user message (if any), per-call decisions, and blanket
/// decisions: approve every open call, or deny every open call with a reason.
#[allow(clippy::type_complexity)]
fn resume_input(
    v: Option<Value<'_>>,
    opts: Option<Value<'_>>,
) -> Result<(Option<Msg>, HashMap<String, Decision>, bool, Option<String>)> {
    let mut decisions = HashMap::new();
    let mut approve_all = false;
    let Some(v) = v else {
        return Ok((None, decisions, false, None));
    };
    if !convert::is_struct(v) {
        let s = v.to_string();
        return Ok((
            (!s.is_empty()).then(|| Msg::user(s)),
            decisions,
            false,
            None,
        ));
    }
    let o = Some(v);
    let reason = opt_str(o, "reason").unwrap_or_else(|| "The user declined this tool call.".into());
    let ids = |key: &str| -> Result<(bool, Vec<String>)> {
        Ok(match opt(o, key) {
            None => (false, Vec::new()),
            Some(x)
                if x.kind() == abi::ty::BOOL
                    || matches!(x.to_string().to_ascii_lowercase().as_str(), "all" | "true") =>
            {
                (x.is_true(), Vec::new())
            }
            Some(x) => (
                false,
                json_list(x)?
                    .into_iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect(),
            ),
        })
    };
    let (all, approved) = ids("approve")?;
    approve_all = approve_all || all;
    for id in approved {
        decisions.insert(id, Decision::Approve);
    }
    let (deny_all, denied) = ids("deny")?;
    for id in denied {
        decisions.insert(id, Decision::Deny(reason.clone()));
    }
    let msg = match opt_str(o, "content") {
        Some(c) => {
            let mut m = Msg::user(c);
            if let Some(d) = opt(opts, "documents") {
                for item in json_list(d)? {
                    m.documents
                        .push(doc_from_json(&item).map_err(Error::expression)?);
                }
            }
            Some(m)
        }
        None => None,
    };
    Ok((msg, decisions, approve_all, deny_all.then_some(reason)))
}

impl NativeClass for CfmlAgent {
    const CLASS_NAME: &'static str = "AIAgent";

    fn new(_ctx: &Ctx, _args: &[Value]) -> Result<Self> {
        Err(Error::new(
            "create an agent with AI( … ).model( name ).agent(), not createObject()",
        ))
    }

    fn method_params(method: &str) -> Option<&'static str> {
        Some(match lower(method).as_str() {
            "instructions" => "text",
            "temperature" => "value",
            "maxtokens" | "maxturns" | "timeout" | "seed" => "value",
            "topp" => "value",
            "stop" => "sequences",
            "reasoning" => "level",
            "cache" => "retention,points",
            "option" => "name,value",
            "options" => "params",
            "output" => "schema,mode",
            "toolchoice" => "choice",
            "tool" => "name,description,parameters,handler",
            "tools" => "component,options",
            "mcp" => "url,options",
            "run" => "input,options",
            "stream" => "input,onDelta,options",
            "resume" => "messages,input,options",
            "step" => "messages,input,options",
            "on" => "event,handler",
            "off" => "event",
            "budget" => "limits",
            "describe" => "",
            _ => return None,
        })
    }

    fn call<'a>(&self, ctx: &'a Ctx, method: &str, args: &[Value<'a>]) -> Result<Value<'a>> {
        let num = |what: &str| -> Result<Value<'a>> {
            arg(args, 0).ok_or_else(|| Error::expression(format!("{what}() needs a value")))
        };
        match lower(method).as_str() {
            "instructions" => {
                self.state().instructions = arg(args, 0).map(|v| v.to_string());
                Ok(ctx.this())
            }
            "temperature" => {
                let v = num("temperature")?
                    .as_f64()
                    .map_err(|_| Error::expression("temperature() takes a number"))?;
                self.state().temperature = Some(v);
                Ok(ctx.this())
            }
            "maxtokens" => {
                let v = num("maxTokens")?
                    .as_f64()
                    .map_err(|_| Error::expression("maxTokens() takes a number"))?;
                self.state().max_tokens = Some(v.max(1.0) as u64);
                Ok(ctx.this())
            }
            "maxturns" => {
                let v = num("maxTurns")?
                    .as_f64()
                    .map_err(|_| Error::expression("maxTurns() takes a number"))?;
                self.state().max_turns = (v.max(1.0) as u32).min(1000);
                Ok(ctx.this())
            }
            "timeout" => {
                let v = num("timeout")?
                    .as_f64()
                    .map_err(|_| Error::expression("timeout() takes milliseconds"))?;
                self.state().timeout_ms = v.max(1.0) as u64;
                Ok(ctx.this())
            }
            "topp" => {
                let v = num("topP")?
                    .as_f64()
                    .map_err(|_| Error::expression("topP() takes a number"))?;
                self.state().options.top_p = Some(v);
                Ok(ctx.this())
            }
            "seed" => {
                let v = num("seed")?
                    .as_f64()
                    .map_err(|_| Error::expression("seed() takes a number"))?;
                self.state().options.seed = Some(v as u64);
                Ok(ctx.this())
            }
            "stop" => {
                let v = num("stop")?;
                self.state().options.stop = json_list(v)?
                    .into_iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect();
                Ok(ctx.this())
            }
            "reasoning" => {
                self.state().options.reasoning = arg(args, 0).map(|v| v.to_string());
                Ok(ctx.this())
            }
            "cache" => {
                let mut st = self.state();
                st.options.cache = Some(
                    arg(args, 0)
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| "short".into()),
                );
                if let Some(p) = arg(args, 1) {
                    st.options.cache_points = json_list(p)?;
                }
                Ok(ctx.this())
            }
            "option" => {
                let name = arg(args, 0)
                    .map(|v| v.to_string())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| Error::expression("option() needs a name"))?;
                let value = match arg(args, 1) {
                    Some(v) => convert::to_json(v)?,
                    None => Json::Null,
                };
                let mut st = self.state();
                if value.is_null() {
                    st.params.remove(&name);
                } else {
                    st.params.insert(name, value);
                }
                Ok(ctx.this())
            }
            "options" => {
                let v =
                    arg(args, 0).ok_or_else(|| Error::expression("options() needs a struct"))?;
                match convert::to_json(v)? {
                    Json::Object(m) => self.state().params.extend(m),
                    _ => return Err(Error::expression("options() needs a struct")),
                }
                Ok(ctx.this())
            }
            "output" => {
                let schema = arg(args, 0)
                    .ok_or_else(|| Error::expression("output() needs a JSON schema struct"))?;
                let schema = convert::to_json(schema)?;
                if !schema.is_object() {
                    return Err(Error::expression("output() needs a JSON schema struct"));
                }
                let mode =
                    OutputMode::parse(&arg(args, 1).map(|v| v.to_string()).unwrap_or_default())
                        .map_err(Error::expression)?;
                self.state().output = Some(OutputSpec { schema, mode });
                Ok(ctx.this())
            }
            "toolchoice" => {
                let c = num("toolChoice")?;
                self.state().tool_choice =
                    Some(ToolChoice::parse(&convert::to_json(c)?).map_err(Error::expression)?);
                Ok(ctx.this())
            }
            "tool" => {
                self.tool(ctx, args)?;
                Ok(ctx.this())
            }
            "tools" => {
                self.tools(ctx, args)?;
                Ok(ctx.this())
            }
            "mcp" => {
                let url = arg(args, 0)
                    .map(|v| v.to_string())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| Error::expression("mcp() needs the server's URL"))?;
                let opts = struct_opts(arg(args, 1), "mcp() options")?;
                let mut headers = Vec::new();
                if let Some(h) = opt(opts, "headers") {
                    for k in h.keys()? {
                        headers.push((k.to_string(), h.key(k).to_string()));
                    }
                }
                let server = McpServer::new(
                    url,
                    headers,
                    opt_str(opts, "prefix"),
                    opt_u64(opts, "timeout")?,
                )
                .map_err(|e| e.to_cfml())?;
                self.state().mcp.push(Arc::new(server));
                Ok(ctx.this())
            }
            "run" => {
                let input =
                    arg(args, 0).ok_or_else(|| Error::expression("run() needs an input"))?;
                let opts = struct_opts(arg(args, 1), "run() options")?;
                let history = match opt(opts, "messages") {
                    Some(m) => bridge::messages_from_cfml(m)?,
                    None => Vec::new(),
                };
                let msg = input_message(input, opts)?;
                self.execute(ctx, history, Some(msg), HashMap::new(), opts, None, false)
            }
            "stream" => {
                let input =
                    arg(args, 0).ok_or_else(|| Error::expression("stream() needs an input"))?;
                let on_delta = arg(args, 1)
                    .filter(|f| convert::is_function(*f))
                    .ok_or_else(|| {
                        Error::expression("stream() needs a function to receive each delta")
                    })?;
                let opts = struct_opts(arg(args, 2), "stream() options")?;
                let history = match opt(opts, "messages") {
                    Some(m) => bridge::messages_from_cfml(m)?,
                    None => Vec::new(),
                };
                let msg = input_message(input, opts)?;
                self.execute(
                    ctx,
                    history,
                    Some(msg),
                    HashMap::new(),
                    opts,
                    Some(on_delta),
                    false,
                )
            }
            "resume" | "step" => {
                let step = lower(method) == "step";
                // step( "prompt" ) starts a conversation; step( messages [, input] )
                // continues one, exactly as resume() does.
                let (history, input_arg) = match arg(args, 0) {
                    Some(v) if step && v.kind() == abi::ty::STRING && !looks_like_json(v) => {
                        (Vec::new(), Some(v))
                    }
                    Some(v) => (bridge::messages_from_cfml(v)?, arg(args, 1)),
                    None if step => (Vec::new(), arg(args, 1)),
                    None => return Err(Error::expression("resume() needs the stored messages")),
                };
                let opts = struct_opts(arg(args, 2), "resume() options")?;
                let (input, mut decisions, approve_all, deny_all) = resume_input(input_arg, opts)?;
                // Blanket decisions cover the calls of the last assistant
                // turn that a per-id decision did not.
                if let Some(last) = history.iter().rev().find(|m| m.role == Role::Assistant) {
                    for c in &last.tool_calls {
                        if approve_all {
                            decisions.entry(c.id.clone()).or_insert(Decision::Approve);
                        } else if let Some(reason) = &deny_all {
                            decisions
                                .entry(c.id.clone())
                                .or_insert_with(|| Decision::Deny(reason.clone()));
                        }
                    }
                }
                let on_delta = opt(opts, "onDelta").filter(|f| convert::is_function(*f));
                self.execute(ctx, history, input, decisions, opts, on_delta, step)
            }
            "on" => {
                let event = hook_event(&arg(args, 0).map(|v| v.to_string()).unwrap_or_default())?;
                let f = arg(args, 1)
                    .filter(|f| convert::is_function(*f))
                    .ok_or_else(|| {
                        Error::expression(format!("on( \"{event}\", … ) needs a function"))
                    })?;
                let kept = Kept::keep(ctx, f)?;
                self.state().hooks.push((event.to_ascii_lowercase(), kept));
                Ok(ctx.this())
            }
            "off" => {
                let mut st = self.state();
                match arg(args, 0)
                    .map(|v| v.to_string())
                    .filter(|s| !s.is_empty())
                {
                    Some(e) => {
                        let e = hook_event(&e)?.to_ascii_lowercase();
                        st.hooks.retain(|(h, _)| *h != e);
                    }
                    None => st.hooks.clear(),
                }
                Ok(ctx.this())
            }
            "budget" => {
                let v = arg(args, 0).ok_or_else(|| {
                    Error::expression("budget() needs a struct: { tokens, cost, toolCalls }")
                })?;
                let b = budget_from(v, &Budget::default())?;
                self.state().budget = b;
                Ok(ctx.this())
            }
            "describe" => self.describe(ctx),
            other => Err(Error::new(format!("AIAgent has no method [{other}]"))),
        }
    }
}
