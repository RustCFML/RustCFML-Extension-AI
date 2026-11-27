//! The agent loop.
//!
//! Our own loop over the completion API rather than `rig-agent`, for three
//! reasons. A CFML tool cannot run here: its closure lives on the CFML thread
//! that called `run()`, so every tool call is a round trip over a channel,
//! and the loop has to own that hand-off. Usage is wanted per turn and summed,
//! and the stop conditions (turn cap, approval, structured-output retry) are
//! ours to decide. And it keeps the agent independent of Rig's runtime API,
//! which changes faster than its completion API.
//!
//! The loop runs on the service thread and never touches CFML. It sends
//! [`Event`]s to the CFML thread, which answers tool calls and forwards
//! stream deltas, and finally receives `Done`.

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::Arc;

use serde_json::{Map, Value as Json};

use crate::backend::{BoxFut, ChatBackend, DeltaSink};
use crate::types::{
    AiError, ChatRequest, ErrorKind, GenOptions, Msg, Role, ToolCall, ToolChoice, ToolSpec, Turn,
    Usage,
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

/// What the loop sends the CFML thread.
pub enum Event {
    /// Run a CFML tool and answer on `reply`.
    Tool {
        call: ToolCall,
        reply: tokio::sync::oneshot::Sender<ToolOutcome>,
    },
    /// A fragment of streamed text.
    Delta(String),
    /// The run ended.
    Done(Box<Result<RunOutcome, AiError>>),
}

/// A decision on a tool call that was waiting for approval.
#[derive(Clone, Debug, PartialEq)]
pub enum Decision {
    Approve,
    Deny(String),
}

pub struct RunSpec {
    pub chat: Arc<dyn ChatBackend>,
    pub system: Option<String>,
    pub history: Vec<Msg>,
    pub input: Option<Msg>,
    /// Decisions for the trailing assistant turn's unanswered calls, by id.
    pub decisions: HashMap<String, Decision>,
    /// Tools the CFML thread runs.
    pub tools: Vec<ToolSpec>,
    /// Of those, the ones that stop the run for approval.
    pub needs_approval: Vec<String>,
    pub remote: Vec<Arc<dyn RemoteTools>>,
    pub tool_choice: Option<ToolChoice>,
    pub temperature: Option<f64>,
    pub max_tokens: Option<u64>,
    pub params: Map<String, Json>,
    pub options: GenOptions,
    pub output: Option<OutputSpec>,
    pub max_turns: u32,
    pub stream: bool,
    pub return_at_max_turns: bool,
    /// Whether the provider takes OpenAI's `response_format` (JSON mode).
    pub json_mode_param: bool,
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
    pub turns: u32,
    pub tool_calls: Vec<ToolRecord>,
    pub messages: Vec<Msg>,
    pub finish_reason: String,
    /// `complete`, `approval` or `maxTurns`.
    pub stop_reason: &'static str,
    /// Calls waiting for approval when `stop_reason` is `approval`.
    pub pending: Vec<ToolCall>,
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

/// Ask the CFML thread to run `call`, and wait for it.
async fn call_cfml(events: &Sender<Event>, call: &ToolCall) -> Result<ToolOutcome, AiError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    events
        .send(Event::Tool {
            call: call.clone(),
            reply: tx,
        })
        .map_err(|_| cancelled())?;
    rx.await.map_err(|_| cancelled())
}

fn cancelled() -> AiError {
    AiError::new(
        ErrorKind::Cancelled,
        "the run was cancelled: its caller stopped waiting",
    )
}

/// Run one tool call, wherever its tool lives.
async fn dispatch(
    spec: &RunSpec,
    remote_index: &HashMap<String, usize>,
    events: &Sender<Event>,
    call: &ToolCall,
) -> Result<ToolOutcome, AiError> {
    if spec.tools.iter().any(|t| t.name == call.name) {
        return call_cfml(events, call).await;
    }
    if let Some(&i) = remote_index.get(&call.name) {
        let started = std::time::Instant::now();
        return Ok(
            match spec.remote[i].call(&call.name, call.args.clone()).await {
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
    let known: Vec<&str> = spec.tools.iter().map(|t| t.name.as_str()).collect();
    let msg = format!(
        "Error: there is no tool named [{}]. Available tools: {}.",
        call.name,
        if known.is_empty() {
            "none".to_string()
        } else {
            known.join(", ")
        }
    );
    Ok(ToolOutcome {
        content: msg.clone(),
        value: Json::String(msg),
        is_error: true,
        ms: 0,
    })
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

    let mut out = RunOutcome {
        stop_reason: "complete",
        ..RunOutcome::default()
    };
    let mut messages = spec.history.clone();

    // Settle calls that were waiting for approval before anything else: a
    // provider refuses a conversation with an unanswered tool call.
    if let Some(last) = messages.iter().rposition(|m| m.role == Role::Assistant) {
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
        for call in open {
            // Undecided: a call that needed approval was not given it; any
            // other call in the same turn was only waiting alongside one that
            // did, and runs now.
            let decision = spec.decisions.get(&call.id).cloned().unwrap_or_else(|| {
                if spec.needs_approval.contains(&call.name) {
                    Decision::Deny("The user did not approve this tool call.".into())
                } else {
                    Decision::Approve
                }
            });
            let outcome = match decision {
                Decision::Approve => dispatch(&spec, &remote_index, events, &call).await?,
                Decision::Deny(why) => ToolOutcome {
                    content: why.clone(),
                    value: Json::String(why),
                    is_error: true,
                    ms: 0,
                },
            };
            record(&mut out, &mut messages, &call, outcome);
        }
    }
    if let Some(input) = spec.input.clone() {
        messages.push(input);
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
        if out.turns >= spec.max_turns {
            if spec.return_at_max_turns {
                out.stop_reason = "maxTurns";
                out.messages = messages;
                return Ok(out);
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

        let (req, effective) = build_request(
            &spec,
            &messages,
            &user_tools,
            mode,
            schema.as_ref(),
            &output_tool,
        );
        let turn = match send(&spec, events, req).await {
            Ok(t) => t,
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
        out.usage.add(&turn.usage);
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
        messages.push(assistant);

        // The structured answer, through the output tool.
        if effective == Some(OutputMode::Tool) {
            if let Some(call) = turn.tool_calls.iter().find(|c| c.name == output_tool) {
                let problems = check(schema.as_ref(), &call.args);
                // Answer every call of the turn, the output one included, so
                // the conversation stays valid if it continues.
                for other in turn.tool_calls.iter().filter(|c| c.name != output_tool) {
                    let o = ToolOutcome {
                        content: "Not run: the final answer was given in the same turn.".into(),
                        value: Json::Null,
                        is_error: true,
                        ms: 0,
                    };
                    record_message_only(&mut messages, other, &o);
                }
                match problems {
                    None => {
                        let ok = ToolOutcome {
                            content: "ok".into(),
                            value: Json::Null,
                            is_error: false,
                            ms: 0,
                        };
                        record_message_only(&mut messages, call, &ok);
                        out.text = if turn.text.is_empty() {
                            call.args.to_string()
                        } else {
                            turn.text.clone()
                        };
                        out.output = Some(call.args.clone());
                        out.messages = messages;
                        return Ok(out);
                    }
                    Some(p) if !output_retried => {
                        output_retried = true;
                        let o = ToolOutcome {
                            content: rig_core::structured_output::reprompt_schema_problems(
                                &output_tool,
                                &p,
                            ),
                            value: Json::Null,
                            is_error: true,
                            ms: 0,
                        };
                        record_message_only(&mut messages, call, &o);
                        continue;
                    }
                    Some(p) => return Err(output_error(&p, &call.args.to_string())),
                }
            }
        }

        if !turn.tool_calls.is_empty() {
            // Calls that need approval stop the run before anything runs, so
            // the decision covers the whole turn.
            if turn
                .tool_calls
                .iter()
                .any(|c| spec.needs_approval.contains(&c.name))
            {
                out.stop_reason = "approval";
                out.pending = turn.tool_calls.clone();
                out.text = turn.text.clone();
                out.messages = messages;
                return Ok(out);
            }
            for call in &turn.tool_calls {
                let outcome = dispatch(&spec, &remote_index, events, call).await?;
                record(&mut out, &mut messages, call, outcome);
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
                        break;
                    }
                }
                if output_retried {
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
                            break;
                        }
                        Some(p) => p,
                    },
                    Err(_) => "the reply is not JSON".to_string(),
                };
                if output_retried {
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
        break;
    }
    out.messages = messages;
    Ok(out)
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
) -> (ChatRequest, Option<OutputMode>) {
    let effective = match mode {
        Some(OutputMode::Auto) => Some(OutputMode::Native),
        other => other,
    };
    let mut system = spec.system.clone();
    let mut tools = user_tools.to_vec();
    let mut tool_choice = spec.tool_choice.clone();
    let mut output_schema = None;
    let mut params = spec.params.clone();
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
                    tool_choice = Some(if user_tools.is_empty() {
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
    (
        ChatRequest {
            system,
            messages: messages.to_vec(),
            tools,
            tool_choice,
            temperature: spec.temperature,
            max_tokens: spec.max_tokens,
            params,
            output_schema,
            options: spec.options.clone(),
        },
        effective,
    )
}

async fn send(spec: &RunSpec, events: &Sender<Event>, req: ChatRequest) -> Result<Turn, AiError> {
    if spec.stream {
        let tx = events.clone();
        let sink: DeltaSink = Box::new(move |s: &str| {
            let _ = tx.send(Event::Delta(s.to_string()));
        });
        spec.chat.stream(req, sink).await
    } else {
        spec.chat.complete(req).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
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
        fn stream(&self, req: ChatRequest, _sink: DeltaSink) -> BoxFut<Turn> {
            self.complete(req)
        }
    }

    fn text(t: &str) -> Result<Turn, AiError> {
        Ok(Turn {
            text: t.into(),
            usage: Usage {
                input: 10,
                output: 5,
                total: 15,
                ..Usage::default()
            },
            finish_reason: "stop".into(),
            ..Turn::default()
        })
    }

    fn call(name: &str, args: Json) -> Result<Turn, AiError> {
        Ok(Turn {
            tool_calls: vec![ToolCall {
                id: format!("c-{name}"),
                name: name.into(),
                args,
            }],
            usage: Usage {
                input: 10,
                output: 5,
                total: 15,
                ..Usage::default()
            },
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
                remote: Vec::new(),
                tool_choice: None,
                temperature: None,
                max_tokens: None,
                params: Map::new(),
                options: GenOptions::default(),
                output: None,
                max_turns: 10,
                stream: false,
                return_at_max_turns: false,
                json_mode_param: true,
            },
            seen,
        )
    }

    /// Run the loop, answering every CFML tool call with "ok" from this
    /// thread, as the bridge would.
    fn drive(spec: RunSpec) -> Result<RunOutcome, AiError> {
        let (tx, rx) = std::sync::mpsc::channel();
        crate::runtime::handle().unwrap().spawn(run(spec, tx));
        loop {
            match rx
                .recv_timeout(Duration::from_secs(5))
                .expect("the loop answered")
            {
                Event::Tool { reply, .. } => {
                    let _ = reply.send(ToolOutcome {
                        content: "ok".into(),
                        value: Json::from("ok"),
                        is_error: false,
                        ms: 0,
                    });
                }
                Event::Delta(_) => {}
                Event::Done(r) => return *r,
            }
        }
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
    fn usage_is_summed_across_turns() {
        let (s, _) = spec(vec![call("t", serde_json::json!({})), text("done")]);
        let o = drive(s).unwrap();
        assert_eq!((o.usage.input, o.usage.output, o.usage.total), (20, 10, 30));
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
}
