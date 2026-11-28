# What this extension needs from the engine

What rustcfml-rig uses from RustCFML's extension ABI, and what it still works
around, written from the extension's side. The engine's own description is
[docs/extensions.md](https://github.com/RustCFML/RustCFML/blob/main/docs/extensions.md)
in RustCFML. The extension declares **tier 4**, so it needs **RustCFML
v0.753.0 or newer**; an older engine refuses to load it and says so
("requires extension capability tier 4 but this engine implements tier 3").

## Keeping a closure past its call (tier 2)

```cfml
// onApplicationStart: build once
application.agent = AI( "anthropic" ).model( "claude-opus-5-5" ).agent()
    .tool( "lookupOrder", "Find an order by number", schema, function( number ) {
        return orderService.find( arguments.number );   // captured, used later
    } );

// any later request: run it
result = application.agent.run( "Where is order 1042?" );
```

`.tool( …, closure )` and `.tools( instance )` keep their value with
`ctx.root( value ) -> Rooted` ("Values that outlive a call" in the engine's
guide). All of it is in `src/retain.rs` (`Kept`). `Rooted` is an id, so it is
`Send + Sync` and the agent object stays shareable through `application`
scope; dropping it unroots the value with no `Ctx` needed.

A run resolves the value with `rooted.get( &ctx )` on the CFML thread that
called `run()`, and calls it there. That gives Lucee's semantics for a UDF
held by an extension and called later with the current `PageContext`:

- **Captured scopes stay alive** as long as the agent object holds the
  closure. A closure built in `onApplicationStart` still sees that function's
  locals a week later.
- **`request` and `session` are the calling request's.** `request.userId`
  inside a tool is the user whose request is running the agent now, not the
  one that built it.

`tests/run.sh` checks both across two HTTP requests (`tests/server`).

An earlier draft of this note proposed a dedicated `Retained` type for this.
The engine documents `Rooted` for kept closures instead, with the same
contract, so the extension stays on it.

## Calling CFML (tier 3)

Tools are closures (`call_as_fn`) and component methods (`invoke`); a
component path given to `.tools()` is instantiated with `new_component`, and
schemas come from `component_metadata`. CFML runs only on the CFML thread that
is waiting in `run()`: the agent loop runs on the extension's service thread,
which never has a `Ctx`, and sends each tool call over a channel to that
thread (`src/bridge.rs`). That costs one round trip per tool call, keeps every
CFML execution on a thread the engine manages, and gives the call a real
request context. A background agent with no waiting CFML thread belongs in a
`cfthread` or a task runner, like any other CFML work.

## Catching CFML errors, named arguments (tier 4)

**A tool that throws must become a tool error the model reads**, and the run
must go on: `Error: no data for Atlantis (weather.missing)`. A failed call into
CFML leaves its error pending, and the engine raises it when the extension call
returns, even if the extension handled the `Err`. Tools and `needsApproval`
predicates therefore run under `ctx.catching()`, which takes the error and
hands it back as a `CfmlException` (type, message, detail). One that
`ends_request()` (an `abort`, a redirect, a request timeout) is not an
exception and is passed on unchanged. Hooks and `onDelta` do not catch: one
that throws ends the run with its own error.

**Tools take the model's arguments by name.** The model sends an object
(`{ "city": "Paris", "days": 2 }`) and the natural tool is
`function( city, days = 3 )`, so tools are called with `call_as_fn_named` and
`invoke_named`, the ABI form of `argumentCollection`: any key order binds, and
an optional argument can be left out.

Before tier 4 both needed a CFML shim, `cfml/Invoker.cfc`, shipped in the
`.rcx`: it called the tool inside `try`/`catch` with `argumentCollection` and
returned `{ ok, value | message, type }`. It has been removed.

## Still worked around

**An extension's own object cannot be read back from a `Value`.** The ABI has
no downcast, so a hook that returns `{ model = someModel }` to switch model
mid-run cannot turn that `Value` back into the `AIModel` it is. The bridge
invokes the model's hidden `__rigHandoff` method instead, which puts its
backend in a thread-local slot the bridge takes from straight after
(`src/objects.rs`). A typed accessor for values of the calling extension's own
classes would remove this.
