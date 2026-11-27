# Retained function values — draft ABI note

**Status: draft. Not filed anywhere.** This describes the engine addition
being built on the `feat/abi-retained-values` branch of RustCFML, how this
extension will use it, and what this extension found while building against
the current ABI. It is written from the extension author's side.

## What the extension wants to write

```cfml
// onApplicationStart: build once
application.agent = AI( "anthropic" ).model( "claude-opus-5-5" ).agent()
    .tool( "lookupOrder", "Find an order by number", schema, function( number ) {
        return orderService.find( arguments.number );   // captured, used later
    } );

// any later request: run it
result = application.agent.run( "Where is order 1042?" );
```

The closure is handed over in one call (`.tool()`) and invoked in another
(`.run()`), possibly in a different request, from inside the extension's
agent loop.

## The design being implemented

A retained value is a CFML value the engine keeps alive on behalf of an
extension object, and that the extension can resolve, or call, in a later call:

```rust
// rustcfml-module
pub struct Retained { /* opaque id */ }      // Send + Sync; drop releases it

impl<'a> Value<'a> {
    pub fn retain(self) -> Result<Retained>;
}

impl Retained {
    /// The value, as a handle valid for the current call.
    pub fn value<'a>(&self, ctx: &'a Ctx) -> Value<'a>;
    /// Call it as a function, in the current call's context.
    pub fn call<'a>(&self, ctx: &'a Ctx, args: &[Value<'a>]) -> Result<Value<'a>>;
}
```

The rule that makes this safe: **a retained value is only ever resolved or
called with a live `Ctx`, on a CFML thread.** It is not a way to run CFML
from an extension's own threads. The extension keeps a `Retained` in its
object (it is `Send + Sync`, so the object stays shareable through
`application` scope), and when CFML later calls a method on that object, the
method resolves it against the `Ctx` it was handed.

### Why these semantics: Lucee parity

This is what Lucee extensions already do, and what CFML developers expect a
stored closure to mean:

- **A Lucee extension holds UDF objects and calls them later with the current
  `PageContext`.** A Java extension keeps a `UDF` reference in a field and
  calls `udf.call( pc, args, false )` with whatever `PageContext` is current
  at call time — not the one that created it. `retained.call( &ctx, args )` is
  the same shape: the value is stored; the context is supplied by the caller.
- **Captured scopes stay alive until released.** A closure captures its
  defining scopes by reference. In Lucee they live as long as something holds
  the UDF; here they live until the `Retained` is dropped (when the extension
  object that holds it is collected). A closure built in `onApplicationStart`
  that reads a local of `onApplicationStart` still sees it a week later.
- **`request` and `session` resolve to the calling request.** Unqualified
  scope lookups inside the closure body go through the `Ctx` of the call that
  invokes it, so `request.userId` inside a tool is the user of the request
  that is running the agent now, not of the request that built it. That is
  Lucee's behaviour for a UDF called with a different `PageContext`, and it is
  the only answer that does not leak one user's request into another's.

### How rustcfml-rig uses it

All storage goes through one file, `src/retain.rs`, as a type called `Kept`.
`.tool( name, description, schema, closure )` and `.tools( instance )` keep
their value; `run()` resolves it on the CFML thread that called `run()` and
dispatches tool calls to it. Switching from today's mechanism to `Retained`
is a change to that file only.

The agent loop itself runs on the extension's tokio service thread, which
never sees a `Ctx`. When the model asks for a tool, the loop sends the call
over a channel to the CFML thread that is blocked in `run()`; that thread
resolves the retained closure, calls it, and sends the result back. That
hand-off is required by the `!Send` `Ctx` whatever the retention mechanism
is, and is unchanged by this addition.

## What the current ABI already does

The brief for this extension assumed a CFML closure could not be stored in a
builder and called later. On the current main ABI that is **not** the case,
and it is worth recording before the new API lands:

- Tier 2 already has `ctx.root( value ) -> Rooted` and
  `rooted.get( &ctx ) -> Value` ("Values that outlive a call" in
  `docs/extensions.md`). `Rooted` is an id, so it is `Send + Sync`, and
  dropping it unroots the value with no `Ctx` needed.
- A rooted closure resolved in a later call and invoked with `call_as_fn`
  **works**, including across requests. `tests/run.sh` checks it: an agent
  built in `onApplicationStart` with a closure tool is run by two later HTTP
  requests (over a Unix socket), and the closure sees its captured
  `onApplicationStart` local, `application`, and the *calling* request's
  `request` scope. Those are exactly the three semantics above.

So rustcfml-rig ships `.tool( …, closure )` working today, on `Rooted`, and
moves to `Retained` when it lands. What `Retained` adds over `Rooted` is the
contract stated by name — a value meant to be called later, with the
semantics above documented and tested in the engine — and `call()` as one
step. Whether the engine wants two names for the same table is the engine's
call; if `Retained` is `Rooted` plus `call`, documenting `Rooted` for
closures may be enough.

## What the extension still needs

These are the gaps that actually cost code in this extension. They are the
more useful part of this note.

### 1. An error from re-entrant CFML cannot be handled by the extension

When CFML called through `call_as_fn`, `invoke` or `ctx.call` throws, the
host stages the error, and raises it **when the extension call returns —
even if the extension caught the `Err` and returned normally.** The
extension's `Err` also carries only a generic message (`[function value]
failed`); the CFML message and type are not available to it.

For an agent that is wrong: a tool that throws should become a tool result
the model reads ("Error: no data for Atlantis"), and the run should go on.
The workaround here is `cfml/Invoker.cfc`, shipped in the `.rcx` and mounted
as `/rig/`, which calls the tool inside CFML `try`/`catch` and returns
`{ ok, value | message, type }` as data.

Minimal repro (a scratch extension):

```rust
"firecatching" => {
    let f = self.kept.get(ctx);                       // a rooted closure
    match f.call_as_fn(&[args[0]]) {
        Ok(v) => Ok(v),
        Err(e) => Ok(ctx.string(format!("caught: {}", e.message))),
    }
}
```

```cfml
h.keep( function( name ) { throw( message = "boom from tool", type = "my.tool" ); } );
try {
    writeOutput( h.fireCatching( "x" ) );   // expected: "caught: …"
} catch ( any e ) {
    writeOutput( "STILL RAISED: " & e.message & " type=" & e.type );
}
// prints: STILL RAISED: boom from tool type=my.tool
```

Cause: `crates/cfml-vm/src/foreign.rs`, the call wrapper does
`if let Some(err) = state.error.take() { Err(err) }` before looking at the
module's result. "First error wins" is right when the module propagates; it
is wrong when the module handled the failure.

Proposed shape: let `call` (and `call_as_fn`, `invoke`) return the CFML error
to the extension and clear it from the staging slot, so it is raised only if
the extension returns it:

```rust
pub struct CfmlError { pub kind: String, pub message: String, pub detail: String }
impl Retained {
    pub fn call<'a>(&self, ctx: &'a Ctx, args: &[Value<'a>]) -> Result<Value<'a>>;
    /// The same, with the CFML error as data rather than staged.
    pub fn try_call<'a>(&self, ctx: &'a Ctx, args: &[Value<'a>])
        -> core::result::Result<Value<'a>, CfmlError>;
}
```

(or a `ctx.take_error() -> Option<CfmlError>` that clears the slot.) With
either, `Invoker.cfc` can go.

### 2. Named arguments

`call_as_fn` passes arguments by position. A tool's arguments arrive from the
model as an object (`{ "city": "Paris", "days": 2 }`), and the natural CFML
tool is `function( city, days )`; positional binding depends on the model's
key order and cannot skip an optional argument. `Invoker.cfc` uses
`argumentCollection` for this. A `call_named( &ctx, args_struct )` — the
ABI form of `argumentCollection` — would remove the other half of the shim.

### 3. Not needed: calling from a non-CFML thread

It would be tempting to let the service thread call a retained closure
directly. The design above deliberately does not, and this extension does not
need it: the channel hand-off to the CFML thread that is waiting in `run()`
costs one round trip per tool call, keeps every CFML execution on a thread
the engine already manages, and gives the call a real request context. A
background agent with no waiting CFML thread (a scheduled task, say) should
run in a CFML thread of its own (`cfthread`, a task runner) like any other
CFML work.
