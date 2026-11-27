//! The agent loop.
//!
//! Our own loop over the completion API rather than `rig-agent`, for three
//! reasons. A CFML tool cannot run here: its closure lives on the CFML thread
//! that called `run()`, so every tool call is a round trip over a channel,
//! and the loop has to own that hand-off. Usage is wanted per turn and summed,
//! and the stop conditions (turn cap, approval, structured-output retry,
//! budgets, hooks) are ours to decide. And it keeps the agent independent of
//! Rig's runtime API, which changes faster than its completion API.
//!
//! The loop runs on the service thread and never touches CFML. It sends
//! [`Event`]s to the CFML thread, which answers tool calls, runs hooks and
//! forwards stream deltas, and finally receives `Done`.
//!
//! Hooks follow Rig's `AgentHook` boundaries, under CFML names: `start`
//! (`on_run_start`), `request` (`on_completion_call` and `on_model_select`),
//! `response` (`on_model_turn_finished`), `toolCall` (`on_dispatch` for a
//! tool), `toolResult` (`on_outcome` for a tool), `invalidToolCall`, the
//! streamed `toolCallStart`/`toolCallDelta`/`toolCallEnd`/`reasoningDelta`,
//! `turn` after a whole turn, and `end` (`on_run_settled`, run by the bridge).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde_json::{Map, Value as Json};

use crate::backend::{BoxFut, ChatBackend, Provider, StreamSink};
use crate::types::{
    doc_from_json, AiError, ChatRequest, Doc, ErrorKind, GenOptions, Msg, Role, StreamPiece,
    ToolCall, ToolChoice, ToolSpec, Turn, Usage,
};

/// How structured output is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputMode {
    /// Native first; on a 4xx refusal, the forced tool call.
    Auto,
    /// The provider's own JSON-schema mode.
    Native,
    /// A synthetic `final_result` tool whose arguments are the answer.
    Tool,
    /// JSON mode (where the provider has one) plus the schema in the prompt.
    Json,
}

impl OutputMode {
    pub fn parse(s: &str) -> Result<OutputMode, String> {
        match s.to_ascii_lowercase().as_str() {
            "" | "auto" => Ok(OutputMode::Auto),
            "native" | "schema" | "json_schema" => Ok(OutputMode::Native),
            "tool" | "function" => Ok(OutputMode::Tool),
            "json" | "prompt" | "prompted" => Ok(OutputMode::Json),
            other => Err(format!(
                "unknown output mode [{other}] — expected auto, native, tool or json"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            OutputMode::Auto => "auto",
            OutputMode::Native => "native",
            OutputMode::Tool => "tool",
            OutputMode::Json => "json",
        }
    }
}

#[derive(Clone, Debug)]
pub struct OutputSpec {
    pub schema: Json,
    pub mode: OutputMode,
}

/// What a tool answered.
#[derive(Clone, Debug)]
pub struct ToolOutcome {
    /// What the model reads.
    pub content: String,
    /// The value itself, for the run's record.
    pub value: Json,
    pub is_error: bool,
    pub ms: u64,
}

/// Tools that run on the service thread itself (MCP servers).
pub trait RemoteTools: Send + Sync {
    /// Connect and list tools, if not done already. Runs on the service
    /// thread, where the connection's own tasks will live.
    fn prepare(&self) -> BoxFut<()>;
    fn specs(&self) -> Vec<ToolSpec>;
    fn call(&self, name: &str, args: Json) -> BoxFut<ToolOutcome>;
}

/// What a hook answered: the merged action struct, and a model handed back
/// for this turn (an `AIModel` object, resolved on the CFML thread).
#[derive(Default)]
pub struct HookReply {
    pub action: Map<String, Json>,
    pub model: Option<Arc<dyn ChatBackend>>,
    /// The handed-over model's own `maxTokens` default, used for that turn
    /// when neither the hook nor the agent sets one.
    pub model_max_tokens: Option<u64>,
}

/// What the loop sends the CFML thread.
pub enum Event {
    /// Run a CFML tool and answer on `reply`.
    Tool {
        call: ToolCall,
        reply: tokio::sync::oneshot::Sender<ToolOutcome>,
    },
    /// A fragment of streamed text, for `onDelta`.
    Delta(String),
    /// Run the hooks registered for `name` with `payload`. With no `reply`
    /// it is an observation and the loop does not wait.
    Hook {
        name: &'static str,
        payload: Json,
        reply: Option<tokio::sync::oneshot::Sender<HookReply>>,
    },
    /// Ask a tool's `needsApproval` predicate whether this call must wait
    /// for a person.
    Approval {
        call: ToolCall,
        reply: tokio::sync::oneshot::Sender<bool>,
    },
    /// The run ended.
    Done(Box<Result<RunOutcome, AiError>>),
}

/// A decision on a tool call that was waiting for approval.
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    Approve,
    Deny(String),
}

/// Limits on one run. The token and cost checks run before each model call,
/// so the call that crosses the line is the overshoot (Rig's `run_budget`
/// example draws the same line); tool calls past the cap are answered with a
/// message instead of running, so the model can finish with what it has.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Budget {
    pub tokens: Option<u64>,
    pub cost: Option<f64>,
    pub tool_calls: Option<u64>,
}

/// Stops a streamed run from the CFML thread: `onDelta` returning false, or a
/// streamed hook saying `stop`. Checked on every streamed piece and after
/// every turn.
#[derive(Clone, Default)]
pub struct StopFlag {
    set: Arc<AtomicBool>,
    why: Arc<Mutex<String>>,
}

impl StopFlag {
    pub fn stop(&self, why: impl Into<String>) {
        if let Ok(mut w) = self.why.lock() {
            if w.is_empty() {
                *w = why.into();
            }
        }
        self.set.store(true, Ordering::SeqCst);
    }

    pub fn is_set(&self) -> bool {
        self.set.load(Ordering::SeqCst)
    }

    fn reason(&self) -> String {
        self.why.lock().map(|w| w.clone()).unwrap_or_default()
    }
}

pub struct RunSpec {
    pub chat: Arc<dyn ChatBackend>,
    /// For a hook that routes a turn to another model by name.
    pub provider: Option<Arc<dyn Provider>>,
    pub system: Option<String>,
    pub history: Vec<Msg>,
    pub input: Option<Msg>,
    /// Decisions for the trailing assistant turn's unanswered calls, by id.
    pub decisions: HashMap<String, Decision>,
    /// Tools the CFML thread runs.
    pub tools: Vec<ToolSpec>,
    /// Of those, the ones that always stop the run for approval.
    pub needs_approval: Vec<String>,
    /// Of those, the ones whose `needsApproval` is a CFML predicate.
    pub approval_when: Vec<String>,
    pub remote: Vec<Arc<dyn RemoteTools>>,
    pub tool_choice: Option<ToolChoice>,
    pub temperature: Option<f64>,
    pub max_tokens: Option<u64>,
    pub params: Map<String, Json>,
    pub options: GenOptions,
    pub output: Option<OutputSpec>,
    pub max_turns: u32,
    /// Stream the model's replies (for `onDelta` or a streamed hook).
    pub stream: bool,
    /// Forward text deltas to `onDelta`.
    pub deltas: bool,
    pub return_at_max_turns: bool,
    /// Whether the provider takes OpenAI's `response_format` (JSON mode).
    pub json_mode_param: bool,
    /// The hook events (lower case) that have at least one handler.
    pub hooks: HashSet<String>,
    pub budget: Budget,
    /// One step: settle open calls, or make one model call, then stop.
    pub step: bool,
    pub stop: StopFlag,
}

#[derive(Clone, Debug)]
pub struct ToolRecord {
    pub id: String,
    pub name: String,
    pub args: Json,
    pub result: Json,
    pub is_error: bool,
    pub ms: u64,
}

#[derive(Clone, Debug, Default)]
pub struct RunOutcome {
    pub text: String,
    pub output: Option<Json>,
    pub output_mode: Option<&'static str>,
    pub usage: Usage,
    /// Each model call's own usage, in order.
    pub turn_usage: Vec<Usage>,
    pub turns: u32,
    pub tool_calls: Vec<ToolRecord>,
    pub messages: Vec<Msg>,
    pub finish_reason: String,
    /// `complete`, `approval`, `maxTurns`, `stopped`, `budget` or `step`.
    pub stop_reason: &'static str,
    /// Why, for `stopped` and `budget`.
    pub stop_detail: String,
    /// Calls waiting for approval (`approval`), or waiting to run (`step`).
    pub pending: Vec<ToolCall>,
    /// What a step did: `model` or `tools`.
    pub step_kind: Option<&'static str>,
    /// Tool calls that actually ran, for the tool-call budget.
    pub calls_run: u64,
    pub model: Option<String>,
    pub reasoning: String,
    pub citations: Vec<Json>,
    pub raw: Json,
}

/// Run the loop and report on `events`. Never panics into the runtime: every
/// failure ends in a `Done(Err)`.
pub async fn run(spec: RunSpec, events: Sender<Event>) {
    let result = run_inner(spec, &events).await;
    let _ = events.send(Event::Done(Box::new(result)));
}

fn cancelled() -> AiError {
    AiError::new(
        ErrorKind::Cancelled,
        "the run was cancelled: its caller stopped waiting",
    )
}

/// A key of a hook's action struct, whatever its case. Null reads as absent.
fn act<'m>(m: &'m Map<String, Json>, key: &str) -> Option<&'m Json> {
    m.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v)
        .filter(|v| !v.is_null())
}

fn truthy(v: Option<&Json>) -> bool {
    match v {
        Some(Json::Bool(b)) => *b,
        Some(Json::String(s)) => matches!(s.to_ascii_lowercase().as_str(), "true" | "yes"),
        Some(Json::Number(n)) => n.as_f64().unwrap_or(0.0) != 0.0,
        _ => false,
    }
}

/// `stop`, `deny` and `retry` take a reason or `true`: the reason, or the
/// default when it was just `true`. `false` and an empty string are "no".
fn reason_of(v: Option<&Json>, default: &str) -> Option<String> {
    match v? {
        Json::Bool(false) => None,
        Json::Bool(true) => Some(default.to_string()),
        Json::String(s) if s.is_empty() || s.eq_ignore_ascii_case("false") => None,
        Json::String(s) if s.eq_ignore_ascii_case("true") => Some(default.to_string()),
        Json::String(s) => Some(s.clone()),
        other => Some(other.to_string()),
    }
}

fn stop_of(m: &Map<String, Json>) -> Option<String> {
    reason_of(act(m, "stop"), "stopped by a hook")
}

/// What a tool result reads as for the model: a string as it is, anything
/// else as JSON.
fn content_of(v: &Json) -> String {
    match v {
        Json::String(s) => s.clone(),
        Json::Null => "(no output)".to_string(),
        other => other.to_string(),
    }
}

fn msgs_json(m: &[Msg]) -> Json {
    Json::Array(m.iter().map(Msg::to_json).collect())
}

fn calls_json(calls: &[ToolCall]) -> Json {
    Json::Array(
        calls
            .iter()
            .map(|c| serde_json::json!({ "id": c.id, "name": c.name, "args": c.args }))
            .collect(),
    )
}

fn records_json(r: &[ToolRecord]) -> Json {
    Json::Array(
        r.iter()
            .map(|c| {
                serde_json::json!({ "id": c.id, "name": c.name, "args": c.args,
                    "result": c.result, "isError": c.is_error, "ms": c.ms })
            })
            .collect(),
    )
}

fn choice_json(c: &Option<ToolChoice>) -> Json {
    match c {
        None => Json::Null,
        Some(ToolChoice::Auto) => Json::from("auto"),
        Some(ToolChoice::None) => Json::from("none"),
        Some(ToolChoice::Required) => Json::from("required"),
        Some(ToolChoice::Specific(n)) if n.len() == 1 => Json::from(n[0].clone()),
        Some(ToolChoice::Specific(n)) => Json::from(n.clone()),
    }
}

/// The run's machinery, shared by its phases.
struct Ctl<'s> {
    spec: &'s RunSpec,
    events: &'s Sender<Event>,
    remote_index: HashMap<String, usize>,
}

/// What a batch of tool calls came to.
enum Flow {
    Go,
    Pause(Vec<ToolCall>),
    Stop(String),
}

/// What will happen to one call, decided before any call of its turn runs.
enum Plan {
    Run,
    Answer(ToolOutcome),
    Pause,
}

impl Ctl<'_> {
    fn has(&self, hook: &str) -> bool {
        self.spec.hooks.contains(&hook.to_ascii_lowercase())
    }

    /// Run the hooks for `name` and wait for their answer. No handlers, no
    /// round trip.
    async fn hook(
        &self,
        name: &'static str,
        payload: impl FnOnce() -> Json,
    ) -> Result<HookReply, AiError> {
        if !self.has(name) {
            return Ok(HookReply::default());
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.events
            .send(Event::Hook {
                name,
                payload: payload(),
                reply: Some(tx),
            })
            .map_err(|_| cancelled())?;
        rx.await.map_err(|_| cancelled())
    }

    async fn call_cfml(&self, call: &ToolCall) -> Result<ToolOutcome, AiError> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.events
            .send(Event::Tool {
                call: call.clone(),
                reply: tx,
            })
            .map_err(|_| cancelled())?;
        rx.await.map_err(|_| cancelled())
    }

    fn known(&self, name: &str) -> bool {
        self.spec.tools.iter().any(|t| t.name == name) || self.remote_index.contains_key(name)
    }

    fn tool_names(&self) -> Vec<String> {
        let mut n: Vec<String> = self.spec.tools.iter().map(|t| t.name.clone()).collect();
        n.extend(self.remote_index.keys().cloned());
        n
    }

    /// Run one tool call, wherever its tool lives.
    async fn dispatch(&self, call: &ToolCall) -> Result<ToolOutcome, AiError> {
        if self.spec.tools.iter().any(|t| t.name == call.name) {
            return self.call_cfml(call).await;
        }
        if let Some(&i) = self.remote_index.get(&call.name) {
            let started = Instant::now();
            return Ok(
                match self.spec.remote[i]
                    .call(&call.name, call.args.clone())
                    .await
                {
                    Ok(o) => o,
                    Err(e) => ToolOutcome {
                        content: format!("Error: {}", e.message),
                        value: Json::String(e.message),
                        is_error: true,
                        ms: started.elapsed().as_millis() as u64,
                    },
                },
            );
        }
        let known = self.tool_names();
        let msg = format!(
            "Error: there is no tool named [{}]. Available tools: {}.",
            call.name,
            if known.is_empty() {
                "none".to_string()
            } else {
                known.join(", ")
            }
        );
        Ok(answer(msg, true))
    }

    async fn needs_approval(&self, call: &ToolCall) -> Result<bool, AiError> {
        if self.spec.needs_approval.contains(&call.name) {
            return Ok(true);
        }
        if !self.spec.approval_when.contains(&call.name) {
            return Ok(false);
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.events
            .send(Event::Approval {
                call: call.clone(),
                reply: tx,
            })
            .map_err(|_| cancelled())?;
        rx.await.map_err(|_| cancelled())
    }

    /// Decide every call of a turn, then run them in order.
    ///
    /// Deciding first matters: a call that must wait for a person stops the
    /// run before any call of the same turn has run, so the person's
    /// decision covers the whole turn and nothing is half done.
    ///
    /// `pause_ok` is false when resuming: a call that still wants approval
    /// and was given none is declined, never left open again.
    #[allow(clippy::too_many_arguments)]
    async fn run_calls(
        &self,
        out: &mut RunOutcome,
        messages: &mut Vec<Msg>,
        calls: &[ToolCall],
        turn: u32,
        explicit: &HashMap<String, Decision>,
        pause_ok: bool,
    ) -> Result<Flow, AiError> {
        let mut plans: Vec<(ToolCall, Plan)> = Vec::with_capacity(calls.len());
        let mut runs_planned: u64 = 0;
        for original in calls {
            let mut call = original.clone();
            if let Some(d) = explicit.get(&call.id) {
                plans.push((
                    call,
                    match d {
                        Decision::Approve => Plan::Run,
                        Decision::Deny(why) => Plan::Answer(answer(why.clone(), true)),
                    },
                ));
                continue;
            }
            // A call to a tool that does not exist: a hook may repair it to
            // a real name, answer it, or stop; otherwise the model is told.
            if !self.known(&call.name) && self.has("invalidToolCall") {
                let r = self
                    .hook("invalidToolCall", || {
                        serde_json::json!({ "turn": turn, "id": call.id, "name": call.name,
                            "args": call.args, "reason": "unknownTool", "available": self.tool_names() })
                    })
                    .await?;
                if let Some(why) = stop_of(&r.action) {
                    return Ok(Flow::Stop(why));
                }
                if let Some(Json::String(to)) = act(&r.action, "repair") {
                    call.name = to.clone();
                } else if let Some(why) = reason_of(act(&r.action, "deny"), "denied by a hook") {
                    plans.push((call, Plan::Answer(answer(why, true))));
                    continue;
                } else if let Some(v) = act(&r.action, "result") {
                    plans.push((call, Plan::Answer(answer_value(v.clone(), false))));
                    continue;
                }
            }
            let mut approved = false;
            if self.has("toolCall") {
                let r = self
                    .hook("toolCall", || {
                        serde_json::json!({ "turn": turn, "id": call.id, "name": call.name,
                            "args": call.args, "resumed": !pause_ok })
                    })
                    .await?;
                let a = &r.action;
                if let Some(why) = stop_of(a) {
                    return Ok(Flow::Stop(why));
                }
                if let Some(why) = reason_of(act(a, "deny").or(act(a, "skip")), "denied by a hook")
                {
                    plans.push((call, Plan::Answer(answer(why, true))));
                    continue;
                }
                if let Some(v) = act(a, "result") {
                    plans.push((call, Plan::Answer(answer_value(v.clone(), false))));
                    continue;
                }
                if let Some(new) = act(a, "args") {
                    if !new.is_object() {
                        return Err(AiError::new(
                            ErrorKind::Request,
                            format!(
                                "a toolCall hook's args for [{}] must be a struct",
                                call.name
                            ),
                        ));
                    }
                    call.args = new.clone();
                }
                if truthy(act(a, "pause")) {
                    plans.push((call, Plan::Pause));
                    continue;
                }
                approved = truthy(act(a, "approve"));
            }
            if !approved && self.needs_approval(&call).await? {
                plans.push((call, Plan::Pause));
                continue;
            }
            // The tool-call budget: calls past it are answered, not run.
            if let Some(cap) = self.spec.budget.tool_calls {
                if out.calls_run + runs_planned >= cap {
                    plans.push((
                        call,
                        Plan::Answer(answer(
                            format!("Not run: the run's tool-call budget of {cap} is spent. Answer with the results you have."),
                            true,
                        )),
                    ));
                    continue;
                }
            }
            runs_planned += 1;
            plans.push((call, Plan::Run));
        }

        if plans.iter().any(|(_, p)| matches!(p, Plan::Pause)) {
            if pause_ok {
                return Ok(Flow::Pause(
                    plans
                        .into_iter()
                        .filter(|(_, p)| matches!(p, Plan::Pause))
                        .map(|(c, _)| c)
                        .collect(),
                ));
            }
            for (_, p) in plans.iter_mut() {
                if matches!(p, Plan::Pause) {
                    *p = Plan::Answer(answer(
                        "The user did not approve this tool call.".into(),
                        true,
                    ));
                }
            }
        }

        for (call, plan) in plans {
            let mut outcome = match plan {
                Plan::Run => {
                    out.calls_run += 1;
                    self.dispatch(&call).await?
                }
                Plan::Answer(o) => o,
                Plan::Pause => unreachable!("pauses were settled above"),
            };
            let mut stop = None;
            if self.has("toolResult") {
                let r = self
                    .hook("toolResult", || {
                        serde_json::json!({ "turn": turn, "id": call.id, "name": call.name,
                            "args": call.args, "result": outcome.value, "isError": outcome.is_error,
                            "ms": outcome.ms })
                    })
                    .await?;
                if let Some(v) = act(&r.action, "result") {
                    outcome.content = content_of(v);
                    outcome.value = v.clone();
                }
                if let Some(e) = act(&r.action, "isError") {
                    outcome.is_error = truthy(Some(e));
                }
                stop = stop_of(&r.action);
            }
            record(out, messages, &call, outcome);
            if let Some(why) = stop {
                return Ok(Flow::Stop(why));
            }
        }
        Ok(Flow::Go)
    }

    /// The calls of the trailing assistant turn that have no result yet, run
    /// or declined before anything else: a provider refuses a conversation
    /// with an unanswered tool call. Returns whether there were any.
    async fn settle(
        &self,
        out: &mut RunOutcome,
        messages: &mut Vec<Msg>,
    ) -> Result<(bool, Flow), AiError> {
        let Some(last) = messages.iter().rposition(|m| m.role == Role::Assistant) else {
            return Ok((false, Flow::Go));
        };
        let answered: Vec<String> = messages[last + 1..]
            .iter()
            .filter_map(|m| m.tool_call_id.clone())
            .collect();
        let open: Vec<ToolCall> = messages[last]
            .tool_calls
            .iter()
            .filter(|c| !answered.contains(&c.id))
            .cloned()
            .collect();
        if open.is_empty() {
            return Ok((false, Flow::Go));
        }
        // A step that carries no decisions is where a gate first closes; a
        // resume, or a step that decides, settles what is left as declined.
        let pause_ok = self.spec.step && self.spec.decisions.is_empty();
        let flow = self
            .run_calls(out, messages, &open, 0, &self.spec.decisions, pause_ok)
            .await?;
        Ok((true, flow))
    }

    /// The `turn` hook, after a turn's model call and its tools.
    async fn turn_hook(
        &self,
        turn: u32,
        text: &str,
        calls: &[ToolRecord],
        usage: &Usage,
        total: &Usage,
    ) -> Result<Option<String>, AiError> {
        let r = self
            .hook("turn", || {
                serde_json::json!({ "turn": turn, "text": text, "toolCalls": records_json(calls),
                    "usage": usage.to_json(), "totalUsage": total.to_json() })
            })
            .await?;
        Ok(stop_of(&r.action))
    }
}

fn answer(msg: String, is_error: bool) -> ToolOutcome {
    ToolOutcome {
        content: msg.clone(),
        value: Json::String(msg),
        is_error,
        ms: 0,
    }
}

fn answer_value(v: Json, is_error: bool) -> ToolOutcome {
    ToolOutcome {
        content: content_of(&v),
        value: v,
        is_error,
        ms: 0,
    }
}

fn finish(
    mut out: RunOutcome,
    messages: Vec<Msg>,
    reason: &'static str,
    detail: String,
) -> RunOutcome {
    out.stop_reason = reason;
    out.stop_detail = detail;
    out.messages = messages;
    out
}

/// A hook's changes to one model call (Rig's `RequestPatch`). They apply to
/// that call only.
#[derive(Default)]
struct Patch {
    system: Option<String>,
    temperature: Option<f64>,
    max_tokens: Option<u64>,
    tool_choice: Option<ToolChoice>,
    /// Narrow the tools offered to these names.
    tools: Option<Vec<String>>,
    params: Map<String, Json>,
    /// History to send instead of the run's, for this call.
    messages: Option<Vec<Msg>>,
    /// Context documents for this call, added to its last user message.
    documents: Vec<Doc>,
    /// Another model on the same provider, by name.
    model: Option<String>,
}

impl Patch {
    fn from(a: &Map<String, Json>) -> Result<Patch, AiError> {
        let bad = |what: &str| AiError::new(ErrorKind::Request, format!("a request hook's {what}"));
        let mut p = Patch::default();
        if let Some(v) = act(a, "instructions").or(act(a, "system")) {
            p.system = Some(content_of(v));
        }
        if let Some(v) = act(a, "temperature") {
            p.temperature = Some(
                v.as_f64()
                    .ok_or_else(|| bad("temperature must be a number"))?,
            );
        }
        if let Some(v) = act(a, "maxTokens") {
            p.max_tokens = Some(
                v.as_f64()
                    .ok_or_else(|| bad("maxTokens must be a number"))?
                    .max(1.0) as u64,
            );
        }
        if let Some(v) = act(a, "toolChoice") {
            p.tool_choice = Some(ToolChoice::parse(v).map_err(|e| bad(&e))?);
        }
        if let Some(v) = act(a, "tools") {
            p.tools = Some(match v {
                Json::Array(names) => names
                    .iter()
                    .filter_map(|n| n.as_str().map(str::to_string))
                    .collect(),
                Json::String(s) => s.split(',').map(|n| n.trim().to_string()).collect(),
                _ => return Err(bad("tools must be an array of tool names")),
            });
        }
        if let Some(v) = act(a, "params") {
            match v {
                Json::Object(m) => p.params = m.clone(),
                _ => return Err(bad("params must be a struct")),
            }
        }
        if let Some(v) = act(a, "messages") {
            let items = v
                .as_array()
                .ok_or_else(|| bad("messages must be an array of messages"))?;
            p.messages = Some(
                items
                    .iter()
                    .map(Msg::from_json)
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|e| bad(&format!("messages: {e}")))?,
            );
        }
        if let Some(Json::String(m)) = act(a, "model") {
            p.model = Some(m.clone());
        }
        if let Some(v) = act(a, "documents") {
            let items = match v {
                Json::Array(a) => a.clone(),
                other => vec![other.clone()],
            };
            for d in &items {
                p.documents
                    .push(doc_from_json(d).map_err(|e| bad(&format!("documents: {e}")))?);
            }
        }
        Ok(p)
    }
}

async fn run_inner(spec: RunSpec, events: &Sender<Event>) -> Result<RunOutcome, AiError> {
    let mut remote_specs = Vec::new();
    let mut remote_index = HashMap::new();
    for (i, r) in spec.remote.iter().enumerate() {
        r.prepare().await?;
        for s in r.specs() {
            remote_index.insert(s.name.clone(), i);
            remote_specs.push(s);
        }
    }
    let ctl = Ctl {
        spec: &spec,
        events,
        remote_index,
    };

    let mut out = RunOutcome {
        stop_reason: "complete",
        ..RunOutcome::default()
    };
    let mut messages = spec.history.clone();

    // Settle calls left open by the stored conversation before anything else.
    let (settled_any, flow) = ctl.settle(&mut out, &mut messages).await?;
    if spec.step && settled_any {
        out.step_kind = Some("tools");
    }
    match flow {
        Flow::Go => {}
        Flow::Pause(pending) => {
            out.pending = pending;
            return Ok(finish(out, messages, "approval", String::new()));
        }
        Flow::Stop(why) => return Ok(finish(out, messages, "stopped", why)),
    }
    if let Some(mut input) = spec.input.clone() {
        if ctl.has("start") {
            let r = ctl
                .hook(
                    "start",
                    || serde_json::json!({ "input": input.text, "messages": msgs_json(&messages) }),
                )
                .await?;
            if let Some(why) = stop_of(&r.action) {
                return Ok(finish(out, messages, "stopped", why));
            }
            if let Some(Json::String(s)) = act(&r.action, "input") {
                input.text = s.clone();
            }
        }
        messages.push(input);
    }
    if spec.step && settled_any {
        out.step_kind = Some("tools");
        return Ok(finish(out, messages, "step", String::new()));
    }
    if messages.is_empty() {
        return Err(AiError::new(
            ErrorKind::Request,
            "nothing to send: give an input or messages",
        ));
    }

    let mut mode = spec.output.as_ref().map(|o| o.mode);
    let schema = spec.output.as_ref().map(|o| o.schema.clone());
    let mut output_retried = false;
    let mut user_tools: Vec<ToolSpec> = spec.tools.clone();
    user_tools.extend(remote_specs.iter().cloned());
    let output_tool =
        rig_core::structured_output::output_tool_name(|n| user_tools.iter().any(|t| t.name == n));

    loop {
        // One model call per step: anything that would call again (a
        // retry, a tool round) is the next step's.
        if spec.step && !out.turn_usage.is_empty() {
            out.step_kind = Some("model");
            return Ok(finish(out, messages, "step", String::new()));
        }
        if let Some(why) = over_budget(&spec.budget, &out.usage) {
            return Ok(finish(out, messages, "budget", why));
        }
        if out.turns >= spec.max_turns {
            if spec.return_at_max_turns {
                return Ok(finish(out, messages, "maxTurns", String::new()));
            }
            return Err(AiError::new(
                ErrorKind::MaxTurns,
                format!(
                    "the agent used its {} turn(s) without a final answer — raise maxTurns(), or \
                     pass {{ onMaxTurns = \"return\" }} to get the conversation so far",
                    spec.max_turns
                ),
            ));
        }
        out.turns += 1;
        let turn_no = out.turns;

        let hr = ctl
            .hook("request", || {
                serde_json::json!({ "turn": turn_no, "messages": msgs_json(&messages),
                    "instructions": spec.system, "toolChoice": choice_json(&spec.tool_choice),
                    "tools": user_tools.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
                    "usage": out.usage.to_json() })
            })
            .await?;
        if let Some(why) = stop_of(&hr.action) {
            out.turns -= 1;
            return Ok(finish(out, messages, "stopped", why));
        }
        let mut patch = Patch::from(&hr.action)?;
        if hr.model.is_some() && patch.max_tokens.is_none() && spec.max_tokens.is_none() {
            patch.max_tokens = hr.model_max_tokens;
        }
        let chat = match (hr.model, &patch.model) {
            (Some(m), _) => m,
            (None, Some(name)) => match &spec.provider {
                Some(p) => p.chat(name)?,
                None => spec.chat.clone(),
            },
            (None, None) => spec.chat.clone(),
        };

        let (req, effective) = build_request(
            &spec,
            &messages,
            &user_tools,
            mode,
            schema.as_ref(),
            &output_tool,
            &patch,
        );
        let started = Instant::now();
        let turn = match send(&ctl, &chat, req, turn_no).await {
            Ok(t) => t,
            Err(e) if e.kind == ErrorKind::Stopped => {
                let why = spec.stop.reason();
                return Ok(finish(
                    out,
                    messages,
                    "stopped",
                    if why.is_empty() { e.message } else { why },
                ));
            }
            // A server that rejects a JSON-schema request (a 4xx that is not
            // auth or rate limiting) gets the same question as a forced tool
            // call instead. Only in auto mode, and only once.
            Err(e)
                if mode == Some(OutputMode::Auto)
                    && effective == Some(OutputMode::Native)
                    && (matches!(e.status, Some(400 | 404 | 415 | 422 | 501))
                        || e.kind == ErrorKind::Request) =>
            {
                mode = Some(OutputMode::Tool);
                out.turns -= 1;
                continue;
            }
            Err(e) => return Err(e),
        };
        let ms = started.elapsed().as_millis() as u64;
        out.usage.add(&turn.usage);
        out.turn_usage.push(turn.usage.clone());
        out.finish_reason = turn.finish_reason.clone();
        out.model = turn.model.clone().or(out.model.take());
        out.raw = turn.raw.clone();
        out.reasoning = turn.reasoning.clone();
        out.citations.extend(turn.citations.iter().cloned());
        out.output_mode = effective.map(OutputMode::as_str);
        let mut assistant = turn
            .message
            .clone()
            .unwrap_or_else(|| Msg::new(Role::Assistant, turn.text.clone()));
        assistant.tool_calls = turn.tool_calls.clone();

        // A text delta's stop can land after the reply is whole: the turn
        // still counts, but nothing more runs.
        if spec.stop.is_set() {
            messages.push(assistant);
            out.text = turn.text.clone();
            return Ok(finish(out, messages, "stopped", spec.stop.reason()));
        }

        let rr = ctl
            .hook("response", || {
                serde_json::json!({ "turn": turn_no, "text": turn.text,
                    "toolCalls": calls_json(&turn.tool_calls), "usage": turn.usage.to_json(),
                    "finishReason": turn.finish_reason, "reasoning": turn.reasoning,
                    "model": turn.model, "maxTokens": patch.max_tokens.or(spec.max_tokens),
                    "raw": turn.raw, "ms": ms })
            })
            .await?;
        if let Some(why) = stop_of(&rr.action) {
            messages.push(assistant);
            out.text = turn.text.clone();
            return Ok(finish(out, messages, "stopped", why));
        }
        if let Some(retry) = act(&rr.action, "retry").filter(|v| !matches!(v, Json::Bool(false))) {
            // Rig allows a retry only of a turn without tool calls: those
            // calls would be left unanswered in the conversation.
            if !turn.tool_calls.is_empty() {
                return Err(AiError::new(
                    ErrorKind::Request,
                    "a response hook can retry only a turn without tool calls",
                ));
            }
            match retry {
                // Keep the reply and say what was wrong with it.
                Json::String(feedback) if !feedback.eq_ignore_ascii_case("true") => {
                    messages.push(assistant);
                    messages.push(Msg::user(feedback.clone()));
                }
                // Discard the reply and ask the same question again.
                _ => {}
            }
            continue;
        }
        messages.push(assistant);

        // The structured answer, through the output tool.
        if effective == Some(OutputMode::Tool) {
            if let Some(call) = turn.tool_calls.iter().find(|c| c.name == output_tool) {
                let problems = check(schema.as_ref(), &call.args);
                // Answer every call of the turn, the output one included, so
                // the conversation stays valid if it continues.
                for other in turn.tool_calls.iter().filter(|c| c.name != output_tool) {
                    record_message_only(
                        &mut messages,
                        other,
                        &answer(
                            "Not run: the final answer was given in the same turn.".into(),
                            true,
                        ),
                    );
                }
                match problems {
                    None => {
                        record_message_only(&mut messages, call, &answer("ok".into(), false));
                        out.text = if turn.text.is_empty() {
                            call.args.to_string()
                        } else {
                            turn.text.clone()
                        };
                        out.output = Some(call.args.clone());
                        ctl.turn_hook(turn_no, &out.text, &[], &turn.usage, &out.usage)
                            .await?;
                        out.messages = messages;
                        return Ok(out);
                    }
                    Some(p) if !output_retried || spec.step => {
                        output_retried = true;
                        let o = answer(
                            rig_core::structured_output::reprompt_schema_problems(&output_tool, &p),
                            true,
                        );
                        record_message_only(&mut messages, call, &o);
                        continue;
                    }
                    Some(p) => return Err(output_error(&p, &call.args.to_string())),
                }
            }
        }

        if !turn.tool_calls.is_empty() {
            if spec.step {
                out.pending = turn.tool_calls.clone();
                out.text = turn.text.clone();
                out.step_kind = Some("model");
                return Ok(finish(out, messages, "step", String::new()));
            }
            let before = out.tool_calls.len();
            match ctl
                .run_calls(
                    &mut out,
                    &mut messages,
                    &turn.tool_calls,
                    turn_no,
                    &HashMap::new(),
                    true,
                )
                .await?
            {
                Flow::Go => {}
                Flow::Pause(pending) => {
                    out.pending = pending;
                    out.text = turn.text.clone();
                    return Ok(finish(out, messages, "approval", String::new()));
                }
                Flow::Stop(why) => {
                    out.text = turn.text.clone();
                    return Ok(finish(out, messages, "stopped", why));
                }
            }
            let this_turn = out.tool_calls[before..].to_vec();
            if let Some(why) = ctl
                .turn_hook(turn_no, &turn.text, &this_turn, &turn.usage, &out.usage)
                .await?
            {
                out.text = turn.text.clone();
                return Ok(finish(out, messages, "stopped", why));
            }
            if spec.stop.is_set() {
                out.text = turn.text.clone();
                return Ok(finish(out, messages, "stopped", spec.stop.reason()));
            }
            continue;
        }

        // A final answer in text.
        out.text = turn.text.clone();
        match effective {
            None => {}
            Some(OutputMode::Tool) => {
                // Answered in prose instead of calling the tool. Take JSON
                // from the text if it fits; otherwise ask once more.
                if let Ok(v) = rig_core::structured_output::json_in_text::<Json>(&turn.text) {
                    if check(schema.as_ref(), &v).is_none() {
                        out.output = Some(v);
                        ctl.turn_hook(turn_no, &turn.text, &[], &turn.usage, &out.usage)
                            .await?;
                        break;
                    }
                }
                if output_retried && !spec.step {
                    return Err(output_error(
                        "the model answered in text instead of calling the output tool",
                        &turn.text,
                    ));
                }
                output_retried = true;
                messages.push(Msg::user(
                    rig_core::structured_output::reprompt_text_answer(&output_tool),
                ));
                continue;
            }
            Some(_) => {
                let problems = match rig_core::structured_output::json_in_text::<Json>(&turn.text) {
                    Ok(v) => match check(schema.as_ref(), &v) {
                        None => {
                            out.output = Some(v);
                            ctl.turn_hook(turn_no, &turn.text, &[], &turn.usage, &out.usage)
                                .await?;
                            break;
                        }
                        Some(p) => p,
                    },
                    Err(_) => "the reply is not JSON".to_string(),
                };
                if output_retried && !spec.step {
                    return Err(output_error(&problems, &turn.text));
                }
                output_retried = true;
                messages.push(Msg::user(format!(
                    "Your reply did not match the required JSON schema: {problems}. Reply again \
                     with ONLY a JSON value that satisfies it — no prose, no code fences."
                )));
                continue;
            }
        }
        // A stop from the final turn's hook has nothing left to stop.
        ctl.turn_hook(turn_no, &turn.text, &[], &turn.usage, &out.usage)
            .await?;
        break;
    }
    out.messages = messages;
    Ok(out)
}

fn over_budget(b: &Budget, used: &Usage) -> Option<String> {
    if let Some(cap) = b.tokens {
        if used.total >= cap {
            return Some(format!("token budget: {} of {cap} used", used.total));
        }
    }
    if let (Some(cap), Some(spent)) = (b.cost, used.cost) {
        if spent >= cap {
            return Some(format!("cost budget: {spent:.4} of {cap:.4} spent"));
        }
    }
    None
}

fn output_error(problems: &str, got: &str) -> AiError {
    let got: String = got.chars().take(300).collect();
    AiError::new(
        ErrorKind::Output,
        format!("the model's answer did not fit the output schema after a retry: {problems}. It answered: {got}"),
    )
}

/// `None` when `value` fits `schema`, else the problems in one line.
fn check(schema: Option<&Json>, value: &Json) -> Option<String> {
    let schema = schema?;
    match rig_core::tool::validate::validate(schema, value) {
        Ok(()) => None,
        Err(problems) => Some(
            problems
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join("; "),
        ),
    }
}

fn record(out: &mut RunOutcome, messages: &mut Vec<Msg>, call: &ToolCall, o: ToolOutcome) {
    record_message_only(messages, call, &o);
    out.tool_calls.push(ToolRecord {
        id: call.id.clone(),
        name: call.name.clone(),
        args: call.args.clone(),
        result: o.value,
        is_error: o.is_error,
        ms: o.ms,
    });
}

fn record_message_only(messages: &mut Vec<Msg>, call: &ToolCall, o: &ToolOutcome) {
    messages.push(Msg::tool_result(call, o.content.clone(), o.is_error));
}

/// The request for one turn, and the output mode it actually uses.
fn build_request(
    spec: &RunSpec,
    messages: &[Msg],
    user_tools: &[ToolSpec],
    mode: Option<OutputMode>,
    schema: Option<&Json>,
    output_tool: &str,
    patch: &Patch,
) -> (ChatRequest, Option<OutputMode>) {
    let effective = match mode {
        Some(OutputMode::Auto) => Some(OutputMode::Native),
        other => other,
    };
    let mut system = patch.system.clone().or_else(|| spec.system.clone());
    let offered: Vec<ToolSpec> = match &patch.tools {
        Some(allow) => user_tools
            .iter()
            .filter(|t| allow.iter().any(|a| a.eq_ignore_ascii_case(&t.name)))
            .cloned()
            .collect(),
        None => user_tools.to_vec(),
    };
    let mut tools = offered.clone();
    let mut tool_choice = patch
        .tool_choice
        .clone()
        .or_else(|| spec.tool_choice.clone());
    let mut output_schema = None;
    let mut params = spec.params.clone();
    params.extend(patch.params.clone());
    let append = |system: &mut Option<String>, extra: String| {
        *system = Some(match system.take() {
            Some(s) if !s.is_empty() => format!(
                "{s}{}{extra}",
                rig_core::structured_output::AUGMENTATION_SEPARATOR
            ),
            _ => extra,
        });
    };
    if let (Some(m), Some(schema)) = (effective, schema) {
        match m {
            OutputMode::Native | OutputMode::Auto => output_schema = Some(schema.clone()),
            OutputMode::Tool => {
                tools.push(ToolSpec {
                    name: output_tool.to_string(),
                    description: rig_core::structured_output::OUTPUT_TOOL_DESCRIPTION.to_string(),
                    parameters: schema.clone(),
                });
                append(
                    &mut system,
                    rig_core::structured_output::output_tool_augmentation(output_tool),
                );
                if tool_choice.is_none() {
                    tool_choice = Some(if offered.is_empty() {
                        ToolChoice::Specific(vec![output_tool.to_string()])
                    } else {
                        ToolChoice::Required
                    });
                }
            }
            OutputMode::Json => {
                append(
                    &mut system,
                    rig_core::structured_output::prompted_augmentation(&schema.to_string()),
                );
                // JSON mode is an OpenAI-family body field; Anthropic and
                // Gemini reject it, and get the prompt alone.
                if spec.json_mode_param {
                    params
                        .entry("response_format")
                        .or_insert_with(|| serde_json::json!({ "type": "json_object" }));
                }
            }
        }
    }
    let mut sent = patch.messages.clone().unwrap_or_else(|| messages.to_vec());
    if !patch.documents.is_empty() {
        if let Some(last) = sent.iter_mut().rev().find(|m| m.role == Role::User) {
            last.documents.extend(patch.documents.iter().cloned());
        }
    }
    (
        ChatRequest {
            system,
            messages: sent,
            tools,
            tool_choice,
            temperature: patch.temperature.or(spec.temperature),
            max_tokens: patch.max_tokens.or(spec.max_tokens),
            params,
            output_schema,
            options: spec.options.clone(),
        },
        effective,
    )
}

/// Send one turn. Streamed, every piece goes where it is wanted: text to
/// `onDelta`, reasoning and tool-call pieces to their hooks. Tool-call hooks
/// are waited for, so a hook that says stop ends the reply before the call
/// can run; text and reasoning are not, so streaming stays fast.
async fn send(
    ctl: &Ctl<'_>,
    chat: &Arc<dyn ChatBackend>,
    req: ChatRequest,
    turn: u32,
) -> Result<Turn, AiError> {
    let spec = ctl.spec;
    if !spec.stream {
        return chat.complete(req).await;
    }
    let tx = ctl.events.clone();
    let deltas = spec.deltas;
    let wants = |h: &str| spec.hooks.contains(h);
    let (reasoning, start, delta, end) = (
        wants("reasoningdelta"),
        wants("toolcallstart"),
        wants("toolcalldelta"),
        wants("toolcallend"),
    );
    let stop = spec.stop.clone();
    // Each call's name and the argument text so far, by stream position.
    let mut calls: HashMap<usize, (String, String)> = HashMap::new();
    let sink: StreamSink = Box::new(move |piece: StreamPiece| {
        let mut event = None;
        let mut wait = None;
        let hook = |name: &'static str, payload: Json, wait: &mut Option<_>| {
            let (rtx, rrx) = tokio::sync::oneshot::channel();
            *wait = Some(rrx);
            Event::Hook {
                name,
                payload,
                reply: Some(rtx),
            }
        };
        match piece {
            StreamPiece::Text(t) if deltas => event = Some(Event::Delta(t)),
            StreamPiece::Text(_) => {}
            StreamPiece::Reasoning(t) if reasoning => {
                event = Some(Event::Hook {
                    name: "reasoningDelta",
                    payload: serde_json::json!({ "turn": turn, "text": t }),
                    reply: None,
                })
            }
            StreamPiece::Reasoning(_) => {}
            StreamPiece::ToolStart { index, name } => {
                calls.insert(index, (name.clone(), String::new()));
                if start {
                    event = Some(hook(
                        "toolCallStart",
                        serde_json::json!({ "turn": turn, "index": index, "name": name }),
                        &mut wait,
                    ));
                }
            }
            StreamPiece::ToolArgs { index, json } => {
                let entry = calls.entry(index).or_default();
                entry.1.push_str(&json);
                if delta {
                    let partial = rig_core::streaming::parse_partial_arguments(&entry.1);
                    event = Some(hook(
                        "toolCallDelta",
                        serde_json::json!({ "turn": turn, "index": index, "name": entry.0,
                            "delta": json, "text": entry.1, "partial": partial }),
                        &mut wait,
                    ));
                }
            }
            StreamPiece::ToolEnd { index, call } => {
                let sent = calls.get(&index).map(|c| c.1.clone()).unwrap_or_default();
                if end {
                    event = Some(hook(
                        "toolCallEnd",
                        serde_json::json!({ "turn": turn, "index": index, "id": call.id,
                            "name": call.name, "args": call.args, "text": sent }),
                        &mut wait,
                    ));
                }
            }
        }
        let tx = tx.clone();
        let stop = stop.clone();
        Box::pin(async move {
            if let Some(e) = event {
                if tx.send(e).is_err() {
                    return false;
                }
            }
            if let Some(rx) = wait {
                match rx.await {
                    Ok(r) => {
                        if let Some(why) = stop_of(&r.action) {
                            stop.stop(why);
                        }
                    }
                    Err(_) => return false,
                }
            }
            !stop.is_set()
        })
    });
    chat.stream(req, sink).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    use crate::types::Usage;

    /// A backend that answers from a script, and records each request.
    struct Scripted {
        turns: Mutex<Vec<Result<Turn, AiError>>>,
        seen: Arc<Mutex<Vec<ChatRequest>>>,
    }

    impl ChatBackend for Scripted {
        fn complete(&self, req: ChatRequest) -> BoxFut<Turn> {
            self.seen.lock().unwrap().push(req);
            let next = {
                let mut t = self.turns.lock().unwrap();
                if t.len() > 1 {
                    t.remove(0)
                } else {
                    t[0].clone()
                }
            };
            Box::pin(async move { next })
        }
        fn stream(&self, req: ChatRequest, mut sink: StreamSink) -> BoxFut<Turn> {
            let turn = self.complete(req);
            Box::pin(async move {
                let t = turn.await?;
                for (i, c) in t.tool_calls.iter().enumerate() {
                    let args = c.args.to_string();
                    let (a, b) = args.split_at(args.len() / 2);
                    for piece in [
                        StreamPiece::ToolStart {
                            index: i,
                            name: c.name.clone(),
                        },
                        StreamPiece::ToolArgs {
                            index: i,
                            json: a.into(),
                        },
                        StreamPiece::ToolArgs {
                            index: i,
                            json: b.into(),
                        },
                        StreamPiece::ToolEnd {
                            index: i,
                            call: c.clone(),
                        },
                    ] {
                        if !sink(piece).await {
                            return Err(AiError::new(ErrorKind::Stopped, "stopped"));
                        }
                    }
                }
                if !t.text.is_empty() && !sink(StreamPiece::Text(t.text.clone())).await {
                    return Err(AiError::new(ErrorKind::Stopped, "stopped"));
                }
                Ok(t)
            })
        }
    }

    fn usage() -> Usage {
        Usage {
            input: 10,
            output: 5,
            total: 15,
            ..Usage::default()
        }
    }

    fn text(t: &str) -> Result<Turn, AiError> {
        Ok(Turn {
            text: t.into(),
            usage: usage(),
            finish_reason: "stop".into(),
            ..Turn::default()
        })
    }

    fn call(name: &str, args: Json) -> Result<Turn, AiError> {
        calls(&[(name, args)])
    }

    fn calls(list: &[(&str, Json)]) -> Result<Turn, AiError> {
        Ok(Turn {
            tool_calls: list
                .iter()
                .enumerate()
                .map(|(i, (name, args))| ToolCall {
                    id: format!("c-{name}-{i}"),
                    name: (*name).into(),
                    args: args.clone(),
                })
                .collect(),
            usage: usage(),
            finish_reason: "tool_calls".into(),
            ..Turn::default()
        })
    }

    fn spec(script: Vec<Result<Turn, AiError>>) -> (RunSpec, Arc<Mutex<Vec<ChatRequest>>>) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let chat = Arc::new(Scripted {
            turns: Mutex::new(script),
            seen: seen.clone(),
        });
        (
            RunSpec {
                chat,
                provider: None,
                system: None,
                history: Vec::new(),
                input: Some(Msg::user("go")),
                decisions: HashMap::new(),
                tools: vec![ToolSpec {
                    name: "t".into(),
                    description: "".into(),
                    parameters: serde_json::json!({}),
                }],
                needs_approval: Vec::new(),
                approval_when: Vec::new(),
                remote: Vec::new(),
                tool_choice: None,
                temperature: None,
                max_tokens: None,
                params: Map::new(),
                options: GenOptions::default(),
                output: None,
                max_turns: 10,
                stream: false,
                deltas: false,
                return_at_max_turns: false,
                json_mode_param: true,
                hooks: HashSet::new(),
                budget: Budget::default(),
                step: false,
                stop: StopFlag::default(),
            },
            seen,
        )
    }

    /// What the stand-in CFML thread saw.
    #[derive(Default)]
    struct Seen {
        hooks: Vec<(String, Json)>,
        tools: Vec<ToolCall>,
    }

    /// Run the loop, answering every CFML tool call with "ok" and every hook
    /// with `answer( name, payload )`, from this thread, as the bridge would.
    fn drive_with(
        mut spec: RunSpec,
        hooks: &[&str],
        answer: impl Fn(&str, &Json) -> Json,
    ) -> (Result<RunOutcome, AiError>, Seen) {
        spec.hooks = hooks.iter().map(|h| h.to_ascii_lowercase()).collect();
        let (tx, rx) = std::sync::mpsc::channel();
        crate::runtime::handle().unwrap().spawn(run(spec, tx));
        let mut seen = Seen::default();
        loop {
            match rx
                .recv_timeout(Duration::from_secs(5))
                .expect("the loop answered")
            {
                Event::Tool { call, reply } => {
                    seen.tools.push(call);
                    let _ = reply.send(ToolOutcome {
                        content: "ok".into(),
                        value: Json::from("ok"),
                        is_error: false,
                        ms: 1,
                    });
                }
                Event::Hook {
                    name,
                    payload,
                    reply,
                } => {
                    let a = answer(name, &payload);
                    seen.hooks.push((name.to_string(), payload));
                    if let Some(r) = reply {
                        let _ = r.send(HookReply {
                            action: a.as_object().cloned().unwrap_or_default(),
                            ..HookReply::default()
                        });
                    }
                }
                Event::Approval { call, reply } => {
                    let _ = reply.send(call.args.get("big").is_some());
                }
                Event::Delta(_) => {}
                Event::Done(r) => return (*r, seen),
            }
        }
    }

    fn drive(spec: RunSpec) -> Result<RunOutcome, AiError> {
        drive_with(spec, &[], |_, _| Json::Null).0
    }

    #[test]
    fn the_turn_cap_is_an_error_unless_asked_to_return() {
        let (mut s, _) = spec(vec![call("t", serde_json::json!({}))]);
        s.max_turns = 3;
        assert_eq!(drive(s).unwrap_err().kind, ErrorKind::MaxTurns);
        let (mut s, _) = spec(vec![call("t", serde_json::json!({}))]);
        s.max_turns = 3;
        s.return_at_max_turns = true;
        let o = drive(s).unwrap();
        assert_eq!(
            (o.stop_reason, o.turns, o.tool_calls.len()),
            ("maxTurns", 3, 3)
        );
    }

    #[test]
    fn usage_is_summed_across_turns_and_kept_per_turn() {
        let (s, _) = spec(vec![call("t", serde_json::json!({})), text("done")]);
        let o = drive(s).unwrap();
        assert_eq!((o.usage.input, o.usage.output, o.usage.total), (20, 10, 30));
        assert_eq!(o.turn_usage.len(), 2);
        assert_eq!(o.turn_usage[1].total, 15);
        assert_eq!(o.text, "done");
    }

    #[test]
    fn auto_output_falls_back_to_the_tool_when_a_schema_is_refused() {
        let refused = Err(
            AiError::new(ErrorKind::Provider, "HTTP 400: no json_schema").with_status(Some(400)),
        );
        let answer = call("final_result", serde_json::json!({ "a": 1 }));
        let (mut s, seen) = spec(vec![refused, answer]);
        s.tools.clear();
        s.output = Some(OutputSpec {
            schema: serde_json::json!({ "type": "object" }),
            mode: OutputMode::Auto,
        });
        let o = drive(s).unwrap();
        assert_eq!(o.output, Some(serde_json::json!({ "a": 1 })));
        assert_eq!(o.output_mode, Some("tool"));
        assert_eq!(o.turns, 1, "the refused attempt is not a turn");
        let seen = seen.lock().unwrap();
        assert!(seen[0].output_schema.is_some());
        assert!(seen[1].output_schema.is_none());
        assert!(seen[1].tools.iter().any(|t| t.name == "final_result"));
    }

    #[test]
    fn auth_failures_do_not_trigger_the_output_fallback() {
        let denied = Err(AiError::new(ErrorKind::Auth, "HTTP 401").with_status(Some(401)));
        let (mut s, _) = spec(vec![denied]);
        s.output = Some(OutputSpec {
            schema: serde_json::json!({ "type": "object" }),
            mode: OutputMode::Auto,
        });
        assert_eq!(drive(s).unwrap_err().kind, ErrorKind::Auth);
    }

    #[test]
    fn an_approval_tool_stops_the_run_with_the_call_unanswered() {
        let (mut s, _) = spec(vec![call("t", serde_json::json!({ "n": 1 }))]);
        s.needs_approval = vec!["t".into()];
        let o = drive(s).unwrap();
        assert_eq!(o.stop_reason, "approval");
        assert_eq!(o.pending[0].name, "t");
        assert_eq!(o.messages.last().unwrap().role, Role::Assistant);
        assert!(o.tool_calls.is_empty(), "nothing ran");
    }

    #[test]
    fn on_resume_only_approval_tools_default_to_declined() {
        let mut a = Msg::new(Role::Assistant, "");
        a.tool_calls.push(ToolCall {
            id: "gated".into(),
            name: "pay".into(),
            args: serde_json::json!({}),
        });
        a.tool_calls.push(ToolCall {
            id: "plain".into(),
            name: "t".into(),
            args: serde_json::json!({}),
        });
        let (mut s, _) = spec(vec![text("after")]);
        s.tools.push(ToolSpec {
            name: "pay".into(),
            description: "".into(),
            parameters: serde_json::json!({}),
        });
        s.needs_approval = vec!["pay".into()];
        s.history = vec![Msg::user("start"), a];
        s.input = None;
        let o = drive(s).unwrap();
        let by_id = |id: &str| o.tool_calls.iter().find(|c| c.id == id).unwrap().is_error;
        assert!(by_id("gated"), "the gated call was declined");
        assert!(!by_id("plain"), "the ordinary call ran");
    }

    #[test]
    fn an_unanswered_call_in_resumed_history_is_settled_before_the_next_turn() {
        let mut a = Msg::new(Role::Assistant, "");
        a.tool_calls.push(ToolCall {
            id: "x".into(),
            name: "t".into(),
            args: serde_json::json!({}),
        });
        let (mut s, seen) = spec(vec![text("after")]);
        s.history = vec![Msg::user("start"), a];
        s.input = None;
        s.decisions.insert("x".into(), Decision::Deny("no".into()));
        let o = drive(s).unwrap();
        assert_eq!(o.text, "after");
        let sent = &seen.lock().unwrap()[0].messages;
        assert_eq!(sent.last().unwrap().role, Role::Tool);
        assert!(sent.last().unwrap().is_error);
    }

    #[test]
    fn a_tool_call_hook_can_deny_answer_or_rewrite_before_anything_runs() {
        let (s, _) = spec(vec![
            calls(&[
                ("t", serde_json::json!({ "n": 1 })),
                ("t", serde_json::json!({ "n": 2 })),
                ("t", serde_json::json!({ "n": 3 })),
            ]),
            text("done"),
        ]);
        let (o, seen) = drive_with(s, &["toolCall"], |_, p| match p["args"]["n"].as_i64() {
            Some(1) => serde_json::json!({ "deny": "not allowed" }),
            Some(2) => serde_json::json!({ "result": { "made": "up" } }),
            _ => serde_json::json!({ "args": { "n": 30 } }),
        });
        let o = o.unwrap();
        assert_eq!(seen.tools.len(), 1, "only the third call ran");
        assert_eq!(seen.tools[0].args["n"], 30, "with the rewritten args");
        assert!(o.tool_calls[0].is_error);
        assert_eq!(o.tool_calls[0].result, "not allowed");
        assert!(!o.tool_calls[1].is_error);
        assert_eq!(o.tool_calls[1].result["made"], "up");
        assert_eq!(o.text, "done");
    }

    #[test]
    fn a_tool_call_hook_that_pauses_stops_the_whole_turn_before_any_call_runs() {
        let (s, _) = spec(vec![calls(&[
            ("t", serde_json::json!({ "n": 1 })),
            ("t", serde_json::json!({ "n": 2 })),
        ])]);
        let (o, seen) = drive_with(s, &["toolCall"], |_, p| {
            if p["args"]["n"] == 2 {
                serde_json::json!({ "pause": true })
            } else {
                Json::Null
            }
        });
        let o = o.unwrap();
        assert_eq!(o.stop_reason, "approval");
        assert_eq!(o.pending.len(), 1);
        assert_eq!(o.pending[0].args["n"], 2);
        assert!(seen.tools.is_empty(), "the unpaused call waited too");
    }

    #[test]
    fn an_approve_from_the_hook_opens_a_gated_tool() {
        let (mut s, _) = spec(vec![call("t", serde_json::json!({})), text("done")]);
        s.needs_approval = vec!["t".into()];
        let (o, seen) = drive_with(
            s,
            &["toolCall"],
            |_, _| serde_json::json!({ "approve": true }),
        );
        assert_eq!(o.unwrap().stop_reason, "complete");
        assert_eq!(seen.tools.len(), 1);
    }

    #[test]
    fn a_needs_approval_predicate_gates_only_the_calls_it_says() {
        let (mut s, _) = spec(vec![
            calls(&[
                ("t", serde_json::json!({ "small": 1 })),
                ("t", serde_json::json!({ "big": 1 })),
            ]),
            text("done"),
        ]);
        s.approval_when = vec!["t".into()];
        let o = drive(s).unwrap();
        assert_eq!(o.stop_reason, "approval");
        assert_eq!(o.pending.len(), 1);
        assert!(o.pending[0].args.get("big").is_some());
    }

    #[test]
    fn a_tool_result_hook_can_replace_the_result_or_stop_the_run() {
        let (s, _) = spec(vec![call("t", serde_json::json!({})), text("done")]);
        let (o, _) = drive_with(
            s,
            &["toolResult"],
            |_, _| serde_json::json!({ "result": "replaced", "isError": true }),
        );
        let o = o.unwrap();
        assert_eq!(o.tool_calls[0].result, "replaced");
        assert!(o.tool_calls[0].is_error);

        let (s, _) = spec(vec![call("t", serde_json::json!({})), text("done")]);
        let (o, _) = drive_with(
            s,
            &["toolResult"],
            |_, _| serde_json::json!({ "stop": "fatal" }),
        );
        let o = o.unwrap();
        assert_eq!(
            (o.stop_reason, o.stop_detail.as_str()),
            ("stopped", "fatal")
        );
        assert_eq!(o.turns, 1, "the model was not asked again");
        assert_eq!(
            o.messages.last().unwrap().role,
            Role::Tool,
            "the result is kept"
        );
    }

    #[test]
    fn a_request_hook_patches_one_call_only() {
        let (mut s, seen) = spec(vec![call("t", serde_json::json!({})), text("done")]);
        s.temperature = Some(0.9);
        let (o, hooks) = drive_with(s, &["request"], |_, p| {
            if p["turn"] == 1 {
                serde_json::json!({ "toolChoice": "required", "temperature": 0.1,
                    "instructions": "patched", "params": { "k": 1 } })
            } else {
                Json::Null
            }
        });
        assert_eq!(o.unwrap().text, "done");
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].tool_choice, Some(ToolChoice::Required));
        assert_eq!(seen[0].temperature, Some(0.1));
        assert_eq!(seen[0].system.as_deref(), Some("patched"));
        assert_eq!(seen[0].params["k"], 1);
        assert_eq!(seen[1].tool_choice, None, "the patch did not stick");
        assert_eq!(seen[1].temperature, Some(0.9));
        assert_eq!(hooks.hooks.len(), 2);
    }

    #[test]
    fn a_request_hook_adds_context_documents_to_that_call_only() {
        let (s, seen) = spec(vec![call("t", serde_json::json!({})), text("done")]);
        let (o, _) = drive_with(s, &["request"], |_, p| {
            if p["turn"] == 1 {
                serde_json::json!({ "documents": [{ "id": "style-guide", "text": "keep it short" }] })
            } else {
                Json::Null
            }
        });
        assert!(
            o.unwrap().messages[0].documents.is_empty(),
            "the run's history is untouched"
        );
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].messages[0].documents[0].text, "keep it short");
        assert!(seen[1].messages[0].documents.is_empty());
    }

    #[test]
    fn a_response_hook_can_retry_with_feedback_or_repeat() {
        let (s, seen) = spec(vec![text("bad"), text("good")]);
        let (o, _) = drive_with(s, &["response"], |_, p| {
            if p["text"] == "bad" {
                serde_json::json!({ "retry": "try again" })
            } else {
                Json::Null
            }
        });
        let o = o.unwrap();
        assert_eq!((o.text.as_str(), o.turns), ("good", 2));
        let sent = &seen.lock().unwrap()[1].messages;
        assert_eq!(
            sent[sent.len() - 2].text,
            "bad",
            "the rejected reply is kept"
        );
        assert_eq!(sent.last().unwrap().text, "try again");

        let (s, seen) = spec(vec![text("bad"), text("good")]);
        let (o, _) = drive_with(s, &["response"], |_, p| {
            if p["text"] == "bad" {
                serde_json::json!({ "retry": true })
            } else {
                Json::Null
            }
        });
        assert_eq!(o.unwrap().turns, 2);
        assert_eq!(
            seen.lock().unwrap()[1].messages.len(),
            1,
            "repeat discards the reply"
        );
    }

    #[test]
    fn a_retry_of_a_turn_with_tool_calls_is_refused() {
        let (s, _) = spec(vec![call("t", serde_json::json!({}))]);
        let (o, _) = drive_with(
            s,
            &["response"],
            |_, _| serde_json::json!({ "retry": true }),
        );
        assert_eq!(o.unwrap_err().kind, ErrorKind::Request);
    }

    #[test]
    fn budgets_stop_before_the_next_call_and_skip_extra_tool_calls() {
        let (mut s, _) = spec(vec![call("t", serde_json::json!({}))]);
        s.budget.tokens = Some(20);
        let o = drive(s).unwrap();
        assert_eq!(o.stop_reason, "budget");
        assert_eq!(
            o.turns, 2,
            "the call that crossed the line is the overshoot"
        );
        assert!(o.stop_detail.contains("30 of 20"), "{}", o.stop_detail);

        let (mut s, _) = spec(vec![
            calls(&[
                ("t", serde_json::json!({})),
                ("t", serde_json::json!({})),
                ("t", serde_json::json!({})),
            ]),
            text("from two"),
        ]);
        s.budget.tool_calls = Some(2);
        let (o, seen) = drive_with(s, &[], |_, _| Json::Null);
        let o = o.unwrap();
        assert_eq!(seen.tools.len(), 2);
        assert!(o.tool_calls[2].is_error);
        assert_eq!(o.text, "from two");
    }

    #[test]
    fn a_step_makes_one_model_call_then_runs_its_tools_in_the_next() {
        let (mut s, _) = spec(vec![call("t", serde_json::json!({})), text("done")]);
        s.step = true;
        let o = drive(s).unwrap();
        assert_eq!((o.stop_reason, o.step_kind), ("step", Some("model")));
        assert_eq!(o.pending.len(), 1, "the call waits for the next step");

        let (mut s, seen) = spec(vec![text("done")]);
        s.step = true;
        s.history = o.messages.clone();
        s.input = None;
        let (o2, ran) = drive_with(s, &[], |_, _| Json::Null);
        let o2 = o2.unwrap();
        assert_eq!((o2.stop_reason, o2.step_kind), ("step", Some("tools")));
        assert_eq!(ran.tools.len(), 1);
        assert!(
            seen.lock().unwrap().is_empty(),
            "no model call in a tools step"
        );

        let (mut s, _) = spec(vec![text("done")]);
        s.step = true;
        s.history = o2.messages;
        s.input = None;
        let o3 = drive(s).unwrap();
        assert_eq!((o3.stop_reason, o3.text.as_str()), ("complete", "done"));
    }

    #[test]
    fn an_unknown_tool_can_be_repaired_to_a_real_one() {
        let (s, _) = spec(vec![
            call("default_api", serde_json::json!({})),
            text("done"),
        ]);
        let (o, seen) = drive_with(
            s,
            &["invalidToolCall"],
            |_, _| serde_json::json!({ "repair": "t" }),
        );
        let o = o.unwrap();
        assert_eq!(seen.tools.len(), 1);
        assert_eq!(o.tool_calls[0].name, "t");
        assert!(!o.tool_calls[0].is_error);
    }

    #[test]
    fn a_streamed_tool_call_hook_can_stop_the_run_before_the_call_runs() {
        let (mut s, _) = spec(vec![call("t", serde_json::json!({ "path": "notes.md" }))]);
        s.stream = true;
        let (o, seen) = drive_with(
            s,
            &["toolCallDelta"],
            |_, _| serde_json::json!({ "stop": "enough" }),
        );
        let o = o.unwrap();
        assert_eq!(
            (o.stop_reason, o.stop_detail.as_str()),
            ("stopped", "enough")
        );
        assert!(seen.tools.is_empty(), "nothing ran");
        let first = &seen.hooks[0].1;
        assert_eq!(first["name"], "t");
        assert!(first["delta"].as_str().is_some());
    }
}
