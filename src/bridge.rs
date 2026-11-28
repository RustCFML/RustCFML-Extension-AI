//! The CFML half of a run.
//!
//! The thread that called `run()` holds the only live `Ctx`, and a `Ctx` is
//! `!Send`: CFML can be called from this thread and no other. So this thread
//! starts the loop on the service thread and then waits on a channel, doing
//! whatever the loop asks — run a tool, hand a delta to `onDelta` — until the
//! loop reports `Done` or the deadline passes. Nothing here ever blocks
//! without a timeout.

use std::collections::HashMap;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

use rustcfml_module::{abi, Ctx, Error, Result, Value};
use serde_json::Value as Json;

use crate::agent::{self, Event, HookReply, RunOutcome, RunSpec, StopFlag, ToolOutcome};
use crate::convert;
use crate::runtime;
use crate::types::{AiError, ErrorKind, ToolCall};

/// Where a tool's implementation lives for the duration of one run.
pub enum ToolImpl<'a> {
    /// A closure or UDF.
    Fn(Value<'a>),
    /// A method of a component instance.
    Method { target: Value<'a>, method: String },
}

pub struct Bridge<'a> {
    ctx: &'a Ctx,
    tools: HashMap<String, ToolImpl<'a>>,
    on_delta: Option<Value<'a>>,
    /// Hook handlers by lower-case event name, in registration order.
    hooks: HashMap<String, Vec<Value<'a>>>,
    /// `needsApproval` predicates by tool name.
    predicates: HashMap<String, Value<'a>>,
    /// The struct every hook of this run receives second: Rig's run-scoped
    /// scratchpad. Made on first use; CFML passes structs by reference, so
    /// what one hook writes the next one reads.
    pad: Option<Value<'a>>,
    stop: StopFlag,
}

impl<'a> Bridge<'a> {
    pub fn new(
        ctx: &'a Ctx,
        tools: HashMap<String, ToolImpl<'a>>,
        on_delta: Option<Value<'a>>,
    ) -> Self {
        Bridge {
            ctx,
            tools,
            on_delta,
            hooks: HashMap::new(),
            predicates: HashMap::new(),
            pad: None,
            stop: StopFlag::default(),
        }
    }

    pub fn with_hooks(
        mut self,
        hooks: HashMap<String, Vec<Value<'a>>>,
        predicates: HashMap<String, Value<'a>>,
        stop: StopFlag,
    ) -> Self {
        self.hooks = hooks;
        self.predicates = predicates;
        self.stop = stop;
        self
    }

    /// Run the agent loop to completion, servicing it from this thread.
    pub fn drive(mut self, spec: RunSpec, deadline: Duration) -> Result<RunOutcome> {
        let (tx, rx) = channel::<Event>();
        let handle = runtime::handle().map_err(|e| e.to_cfml())?;
        let task = handle.spawn(agent::run(spec, tx));
        let started = Instant::now();
        // Once onDelta returns false it is not called again, even for
        // fragments that were already queued when it asked to stop.
        let mut deltas_wanted = true;
        loop {
            let left = deadline.saturating_sub(started.elapsed());
            match rx.recv_timeout(left) {
                Ok(Event::Tool { call, reply }) => match self.invoke(&call) {
                    Ok(outcome) => {
                        let _ = reply.send(outcome);
                    }
                    Err(e) => {
                        task.abort();
                        return Err(e);
                    }
                },
                Ok(Event::Delta(text)) => {
                    if let Some(f) = self.on_delta.filter(|_| deltas_wanted) {
                        // A throwing onDelta ends the run with its own error:
                        // the caller's code failed, not the model. One that
                        // returns false stops the run and keeps what came.
                        match f.call_as_fn(&[self.ctx.string(&text)]) {
                            Ok(v) if v.kind() == abi::ty::BOOL && !v.is_true() => {
                                deltas_wanted = false;
                                self.stop.stop("onDelta returned false")
                            }
                            Ok(_) => {}
                            Err(e) => {
                                task.abort();
                                return Err(e);
                            }
                        }
                    }
                }
                Ok(Event::Hook {
                    name,
                    payload,
                    reply,
                }) => match self.run_hooks(name, &payload) {
                    Ok(r) => {
                        if let Some(tx) = reply {
                            let _ = tx.send(r);
                        }
                    }
                    Err(e) => {
                        task.abort();
                        return Err(e);
                    }
                },
                Ok(Event::Approval { call, reply }) => match self.ask_approval(&call) {
                    Ok(b) => {
                        let _ = reply.send(b);
                    }
                    Err(e) => {
                        task.abort();
                        return Err(e);
                    }
                },
                Ok(Event::Done(result)) => {
                    let mut result = *result;
                    // onDelta asked to stop, but the model had already
                    // finished before the loop saw the flag (a fast stream):
                    // the caller still stopped the run, so say so, whatever
                    // the timing.
                    if let Ok(o) = result.as_mut() {
                        if !deltas_wanted && o.stop_reason == "complete" {
                            o.stop_reason = "stopped";
                            o.stop_detail = "onDelta returned false".into();
                        }
                    }
                    self.end_hooks(&result)?;
                    return result.map_err(|e| e.to_cfml());
                }
                Err(RecvTimeoutError::Timeout) => {
                    task.abort();
                    return Err(runtime::timeout_error("the agent run", deadline).to_cfml());
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(AiError::new(
                        ErrorKind::Provider,
                        "the agent run stopped without an answer (it panicked)",
                    )
                    .to_cfml())
                }
            }
        }
    }

    fn pad(&mut self) -> Value<'a> {
        if let Some(p) = self.pad {
            return p;
        }
        let p = self.ctx.strukt();
        self.pad = Some(p);
        p
    }

    /// Call every handler for `name`, in order, and merge what they return
    /// into one action struct. A later handler's key wins; a `stop` ends the
    /// round. A handler that throws ends the run with its error.
    fn run_hooks(&mut self, name: &str, payload: &Json) -> Result<HookReply> {
        let mut reply = HookReply::default();
        let Some(handlers) = self.hooks.get(&name.to_ascii_lowercase()).cloned() else {
            return Ok(reply);
        };
        let ctx = self.ctx;
        let event = convert::to_cfml(ctx, payload)?;
        event.put("event", ctx.string(name))?;
        let pad = self.pad();
        for h in handlers {
            let r = h.call_as_fn(&[event, pad])?;
            if r.is_null() {
                continue;
            }
            if !convert::is_struct(r) {
                return Err(Error::expression(format!(
                    "a [{name}] hook returns a struct of actions, or nothing — got {}",
                    r.to_string().chars().take(60).collect::<String>()
                )));
            }
            for k in r.keys()? {
                let v = r.key(k);
                if k.eq_ignore_ascii_case("model")
                    && v.native_class_name().unwrap_or("") == "AIModel"
                {
                    // An AIModel cannot cross as JSON: it hands its backend
                    // over on this thread instead.
                    v.invoke(crate::objects::HANDOFF_METHOD, &[])?;
                    if let Some((chat, max_tokens)) = crate::objects::take_handoff() {
                        reply.model = Some(chat);
                        reply.model_max_tokens = max_tokens;
                    }
                    continue;
                }
                reply.action.insert(k.to_string(), convert::to_json(v)?);
            }
            if reply.action.iter().any(|(k, v)| {
                k.eq_ignore_ascii_case("stop") && !matches!(v, Json::Null | Json::Bool(false))
            }) {
                break;
            }
        }
        Ok(reply)
    }

    /// A tool's `needsApproval` predicate, given the call's arguments by
    /// name like the tool itself. A predicate that throws ends the run: it is
    /// the application's policy, and guessing either way would be wrong.
    fn ask_approval(&mut self, call: &ToolCall) -> Result<bool> {
        let Some(f) = self.predicates.get(&call.name).copied() else {
            return Ok(false);
        };
        let args = convert::to_cfml(self.ctx, &call.args)?;
        match self.ctx.catching(|| f.call_as_fn_named(args)) {
            Ok(v) => Ok(!v.is_null() && v.is_true()),
            // An abort or a redirect is not an error to report: end promptly.
            Err(e) if e.ends_request() => Err(e.rethrow()),
            Err(e) => Err(Error::custom(
                if e.error_type.is_empty() {
                    "Application".to_string()
                } else {
                    e.error_type.clone()
                },
                format!(
                    "the needsApproval check for [{}] failed: {}",
                    call.name, e.message
                ),
            )),
        }
    }

    /// The `end` hooks see how the run finished, or how it failed. What
    /// they return is ignored; one that throws raises its own error.
    fn end_hooks(&mut self, result: &std::result::Result<RunOutcome, AiError>) -> Result<()> {
        if !self.hooks.contains_key("end") {
            return Ok(());
        }
        let payload = match result {
            Ok(o) => serde_json::json!({ "stopReason": o.stop_reason, "stopDetail": o.stop_detail,
                "text": o.text, "turns": o.turns, "usage": o.usage.to_json(),
                "toolCalls": o.tool_calls.len() }),
            Err(e) => serde_json::json!({ "stopReason": "error", "turns": 0,
                "error": { "type": e.kind.cfml_type(), "message": e.message } }),
        };
        self.run_hooks("end", &payload).map(|_| ())
    }

    /// Run one tool. `Err` only for a failure of the machinery itself; a tool
    /// that throws is an `Ok` outcome marked as an error, for the model.
    ///
    /// The tool gets the model's arguments by name (`argumentCollection`), so
    /// `function( city, days )` binds whatever order the keys arrive in and an
    /// optional argument can be left out. Its CFML error is taken
    /// (`ctx.catching`, extension tier 4), so the run goes on and nothing is
    /// raised when the extension call returns.
    fn invoke(&mut self, call: &ToolCall) -> Result<ToolOutcome> {
        let started = Instant::now();
        let fail = |msg: String| ToolOutcome {
            content: format!("Error: {msg}"),
            value: Json::String(msg),
            is_error: true,
            ms: started.elapsed().as_millis() as u64,
        };
        if !call.args.is_object() {
            return Ok(fail(format!(
                "the arguments for [{}] must be a JSON object, got: {}",
                call.name, call.args
            )));
        }
        let ctx = self.ctx;
        let Some(imp) = self.tools.get(&call.name) else {
            return Ok(fail(format!(
                "tool [{}] has no implementation in this run",
                call.name
            )));
        };
        let args = convert::to_cfml(ctx, &call.args)?;
        let result = match imp {
            ToolImpl::Fn(f) => ctx.catching(|| f.call_as_fn_named(args)),
            ToolImpl::Method { target, method } => {
                ctx.catching(|| target.invoke_named(method, args))
            }
        };
        let ms = started.elapsed().as_millis() as u64;
        match result {
            Ok(v) => {
                let value = convert::to_json(v)?;
                let content = match &value {
                    Json::String(s) => s.clone(),
                    Json::Null => "(no output)".to_string(),
                    other => other.to_string(),
                };
                Ok(ToolOutcome {
                    content,
                    value,
                    is_error: false,
                    ms,
                })
            }
            // An abort or a redirect inside a tool ends the request, as it
            // would in CFML: it is not a tool error for the model.
            Err(e) if e.ends_request() => Err(e.rethrow()),
            Err(e) => {
                let kind = &e.error_type;
                let mut o = fail(
                    if kind.is_empty() || kind.eq_ignore_ascii_case("application") {
                        e.message.clone()
                    } else {
                        format!("{} ({kind})", e.message)
                    },
                );
                o.ms = ms;
                Ok(o)
            }
        }
    }
}

/// Fold a finished run into the CFML result struct.
/// `step` adds what a `step()` did and whether the conversation is done.
pub fn outcome_to_cfml<'a>(
    ctx: &'a Ctx,
    o: &RunOutcome,
    raw: bool,
    step: bool,
) -> Result<Value<'a>> {
    let s = ctx.strukt();
    s.put("text", ctx.string(&o.text))?;
    s.put(
        "output",
        match &o.output {
            Some(v) => convert::to_cfml(ctx, v)?,
            None => ctx.null(),
        },
    )?;
    s.put("usage", convert::to_cfml(ctx, &o.usage.to_json())?)?;
    s.put("turns", ctx.int(o.turns as i64))?;
    let calls = ctx.array_with_capacity(o.tool_calls.len());
    for c in &o.tool_calls {
        let t = ctx.strukt();
        t.put("id", ctx.string(&c.id))?;
        t.put("name", ctx.string(&c.name))?;
        t.put("args", convert::to_cfml(ctx, &c.args)?)?;
        t.put("result", convert::to_cfml(ctx, &c.result)?)?;
        t.put("isError", ctx.bool(c.is_error))?;
        t.put("ms", ctx.int(c.ms as i64))?;
        calls.push(t)?;
    }
    s.put("toolCalls", calls)?;
    s.put("messages", messages_to_cfml(ctx, &o.messages)?)?;
    s.put("finishReason", ctx.string(&o.finish_reason))?;
    s.put("stopReason", ctx.string(o.stop_reason))?;
    s.put("stopDetail", ctx.string(&o.stop_detail))?;
    let per_turn = ctx.array_with_capacity(o.turn_usage.len());
    for u in &o.turn_usage {
        per_turn.push(convert::to_cfml(ctx, &u.to_json())?)?;
    }
    s.put("turnUsage", per_turn)?;
    if step {
        s.put("step", ctx.string(o.step_kind.unwrap_or("model")))?;
        s.put("done", ctx.bool(o.stop_reason == "complete"))?;
    }
    let pending = ctx.array_with_capacity(o.pending.len());
    for c in &o.pending {
        let t = ctx.strukt();
        t.put("id", ctx.string(&c.id))?;
        t.put("name", ctx.string(&c.name))?;
        t.put("args", convert::to_cfml(ctx, &c.args)?)?;
        pending.push(t)?;
    }
    s.put("pending", pending)?;
    s.put(
        "model",
        o.model
            .as_deref()
            .map(|m| ctx.string(m))
            .unwrap_or_else(|| ctx.null()),
    )?;
    s.put("reasoning", ctx.string(&o.reasoning))?;
    s.put(
        "citations",
        convert::to_cfml(ctx, &Json::Array(o.citations.clone()))?,
    )?;
    if let Some(m) = o.output_mode {
        s.put("outputMode", ctx.string(m))?;
    }
    if raw {
        s.put("raw", convert::to_cfml(ctx, &o.raw)?)?;
    }
    Ok(s)
}

pub fn messages_to_cfml<'a>(ctx: &'a Ctx, msgs: &[crate::types::Msg]) -> Result<Value<'a>> {
    let arr = ctx.array_with_capacity(msgs.len());
    for m in msgs {
        arr.push(convert::to_cfml(ctx, &m.to_json())?)?;
    }
    Ok(arr)
}

/// Messages from CFML: an array of message structs, or the JSON text of one
/// (what `serializeJSON( result.messages )` stored).
pub fn messages_from_cfml(v: Value<'_>) -> Result<Vec<crate::types::Msg>> {
    let json = if v.kind() == abi::ty::STRING {
        serde_json::from_str::<Json>(v.as_str()?)
            .map_err(|e| Error::expression(format!("messages is not valid JSON: {e}")))?
    } else {
        convert::to_json(v)?
    };
    let items = json
        .as_array()
        .ok_or_else(|| Error::expression("messages must be an array of message structs"))?;
    items
        .iter()
        .enumerate()
        .map(|(i, m)| {
            crate::types::Msg::from_json(m)
                .map_err(|e| Error::expression(format!("message {}: {e}", i + 1)))
        })
        .collect()
}
