# RustCFML Extension: Rig

Chat models, embeddings and tool-using agents for
[RustCFML](https://github.com/RustCFML/RustCFML), backed by
[Rig](https://github.com/0xPlaygrounds/rig): a fluent `AI()` API that works with
any OpenAI-compatible endpoint, with Anthropic and Gemini in their own formats,
and with every vendor Rig knows by name. It is delivered as a
[**`.rcx` extension**](https://github.com/RustCFML/RustCFML/blob/main/docs/extensions.md)
that you install into a stock engine.

![Static Badge](https://img.shields.io/badge/RustCFML-Powered-orange?labelColor=orange&color=grey)

> **Status: the whole surface works and is tested. No release has been published yet.**
>
> * **Models:**
>   * `chat()` with usage, reasoning and citations;
>   * `embed()` with chosen dimensions;
>   * `transcribe()`, `generateImage()` and `speak()`;
>   * files attached to messages, and `rigLoad()` for text and PDFs.
> * **Agents:**
>   * tools from CFML closures or a component's methods, and MCP servers;
>   * structured output validated against a JSON schema;
>   * streaming;
>   * lifecycle hooks that can change, retry, deny or stop any step;
>   * budgets for tokens, cost and tool calls;
>   * approval gates, and `resume()` from stored messages, so a run can wait
>     days for a person;
>   * step-by-step runs.
> * **Examples:** [every example Rig ships](examples/README.md), ported to CFML
>   (61 runnable files), with a runner that executes all of them.
>
> Tested against a fake provider (113 CFML checks, a cross-request check,
> 42 Rust unit tests, and all 61 examples). The 48 examples that chat have also
> run against a live OpenAI-compatible server. What has *not* been run against a
> real provider is listed under [Notes and limits](#notes-and-limits).

```cfml
ai = AI( "openai-compatible", { baseUrl = "http://localhost:11434/v1" } );   // Ollama, vLLM, LM Studio, …

writeOutput( ai.model( "qwen3:4b" ).chat( "Say hello in French" ).text );

vectors = ai.model( "nomic-embed-text" ).embed( [ "first", "second" ] );

result = AI( "anthropic" ).model( "claude-opus-5-5" ).agent()
    .instructions( "Answer using the tools." )
    .tool( "weather", "Current weather for a city",
        { type = "object", properties = { city = { type = "string" } }, required = [ "city" ] },
        function( city ) { return weatherService.now( arguments.city ); } )
    .run( "Do I need an umbrella in Leeds?" );

writeOutput( result.text );          // the answer
writeDump( result.toolCalls );       // what it called, with what, and how long it took
```

## What Rig is, and why it is the backend

[Rig](https://github.com/0xPlaygrounds/rig) is the most established Rust
library for building on language models, with an active community and a long
release history. It owns the parts that are tedious
and easy to get subtly wrong: each provider's wire format, streaming, tool-call
encoding, usage accounting and model catalogues. That leaves this extension to
own only the CFML API. Rig is the right base for three reasons:

* **One library, almost every model.** Rig talks to about 30 vendors directly:
  OpenAI, Anthropic, Gemini, Mistral, DeepSeek, Groq, xAI, OpenRouter, Ollama,
  llama.cpp and more. It also talks to anything that speaks the OpenAI API at a
  URL you give it: vLLM, LM Studio, LiteLLM, or a gateway of your own. Chat and
  embeddings can come from different servers.
* **Provider features are not flattened away.** Claude's citations and prompt
  caching, models' separate reasoning, cache-read and cache-write token counts,
  and provider-specific parameters all come through. A common-denominator client
  would drop exactly the features that make answers accurate and cheap.
* **It is pure Rust and MIT-licensed.** There is no Python sidecar or HTTP
  proxy to run. TLS is rustls on ring, so building needs no C toolchain.

### How this extension uses it

```
   CFML request thread                    extension service thread (tokio)
   ───────────────────                    ────────────────────────────────
   agent.run( input )      ── run ──→      our agent loop
        │  waits                              │
        │                                     ├─→ Rig model wire ─→ provider HTTP
        │                                     │      (chat, stream, embed, …)
        ◀── tool call / hook ──                │
   your closure or component                  │
   method runs HERE, in your                  │
   request, with its scopes                   │
        ── result ──→                         ▼
        ◀───────────── result struct ──  finished, failed or paused
```

A few properties follow from that shape, and they are why the design is what it
is:

1. **Your tools run in your request.** The model's network I/O happens on the
   extension's thread. Each tool call and each hook comes back to the CFML
   thread that called `run()`, so it sees that request's scopes, locks and
   datasource. A tool that throws becomes an error the model can read, not a
   crashed run.
2. **Rig is an implementation detail.** It is pinned to an exact version
   (0.47.1) and named in one file (`src/backend/rig.rs`). Nothing in the CFML
   API is a Rig type, so a Rig upgrade does not change your code.
3. **Conversations are data.** `messages` are plain structs that survive
   `serializeJSON()`. A run can stop for approval, be stored, and be continued
   from another request, or after a restart, with `resume()`.
4. **Keys stay inside the provider object.** They are read from options or the
   vendor's environment variable, and never appear in `info()`, error messages
   or `messages`.
5. **Every wait has a deadline.** A slow model or a wedged server raises a
   catchable `rig.timeout` rather than hanging the request.

## Installing it

This is a **`.rcx` extension**: precompiled Rust that a *stock* `rustcfml`
binary loads at start-up. You don't rebuild the engine or need a toolchain on
the server.

No release has been published yet. Once it has, take the file for **your
platform** from the releases page (one of
`rig-<version>-{macos-aarch64,linux-x86_64,linux-aarch64,windows-x86_64}.rcx`)
and install it:

```sh
rustcfml ext install rig-0.1.0-linux-x86_64.rcx --user
rustcfml ext list
```

…or drop it into your application's `extensions/` directory and check it into
the project. Each file is about 6.5 MB and holds one platform's library. See
[RustCFML's extension guide](https://github.com/RustCFML/RustCFML/blob/main/docs/extensions.md#installing-one)
for `--user` versus `--dir` and where extensions are found.

Requires **RustCFML v0.753.0 or newer**: extension tier 4, so that it can call
CFML closures and component methods with the model's arguments by name, and
turn a tool that throws into a tool error instead of ending the run. An older
engine refuses to load it and says which tier it needs.

Releases are cut by pushing a `v*` tag that matches the version in
`Cargo.toml`. [`release.yml`](.github/workflows/release.yml) then builds each
platform's archive on its own runner against the released v0.753.0 engine,
installs it there and runs a smoke test (a chat and a tool-using agent against
the fake provider, and one HTTPS request) before anything is published.

## Building it

```sh
rustcfml ext build .                      # produces rig-0.1.0.rcx for THIS platform
rustcfml ext install rig-0.1.0.rcx --user
./tests/run.sh                            # the API, against the fake provider
./tests/examples.sh                       # every example, against the fake provider
```

`rust-toolchain.toml` pins Rust 1.100.0, because rig-core needs 1.97.1 or newer.
A plain `cargo build` leaves the installed `.rcx` stale, so always go through
`rustcfml ext build`.

The only RustCFML dependency is the `rustcfml-module` wrapper. It is not on
crates.io yet, so it is a **path dependency**, and building needs a RustCFML
checkout beside this one:

```
some-dir/
  RustCFML/                   # git clone, v0.753.0 or later
  RustCFML-Extension-RIG/     # this repo
```

Only the sibling's name matters, because the dependency is
`../RustCFML/crates/rustcfml-module`.

[CI](.github/workflows/ci.yml) does the same on Linux for every push to `main`
and every pull request: `cargo fmt`, clippy, `cargo test`, a check that
THIRD-PARTY.txt is current and that aws-lc has not come back, then
`tests/run.sh` and `tests/examples.sh` with the released v0.753.0 engine. No
keys are involved; `tests/live.cfm` skips itself there.

## Examples

[examples/README.md](examples/README.md) maps every example in Rig's repository
to a CFML file of the same name. Each is marked ported, ported with
differences, or not applicable (Rust-only examples such as `enum_dispatch` or
the in-process Candle models), with the reason. The index covers prompt
chaining, routing, orchestrators, evaluator-optimiser loops, debates,
extraction, RAG with an in-memory or MariaDB `VECTOR` index, human-in-the-loop
and durable approvals, hooks, budgets, stepping, MCP, streaming and media.
They all read their provider from `RIG_*` environment variables:

```sh
RIG_BASE_URL=http://localhost:11434/v1 RIG_MODEL=qwen3:4b rustcfml examples/agent_with_tools.cfm
```

## Entry points

```cfml
AI( providerOrRef [, options] )   // a provider
rigLoad( pathOrGlob [, options] ) // files read for a model's context, PDFs as text
rigVersion()                      // { extension, rig, formats, vendors, mcp, hooks }
isAIObject( value )               // true for AI, AIModel and AIAgent objects
```


`providerOrRef` is one of:

| | |
|---|---|
| `"openai-compatible"` (or `"custom"`, `"local"`) | any OpenAI-style server; needs `baseUrl` |
| `"http://host:port/v1"` | the same, with the base URL inline |
| `"openai"`, `"anthropic"`, `"gemini"` / `"google"`, `"ollama"`, `"openrouter"`, `"groq"`, `"mistral"`, `"deepseek"`, `"xai"`, `"together"`, `"azure"`, … | a vendor Rig knows (see `rigVersion().vendors`) |
| `"anthropic/claude-opus-5-5"`, `"ollama/qwen3:4b"` | a vendor plus a default model |
| `"zai/anthropic"` | a vendor in a named format, where it speaks more than one |

Options:

| option | |
|---|---|
| `apiKey` | the key; otherwise read from the vendor's own variable (`OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, …) |
| `baseUrl` | where to send requests; otherwise the vendor's variable (`OLLAMA_API_BASE_URL`, …), then its default |
| `format` | `openai`, `anthropic` or `gemini`: the grammar to speak. A vendor name Rig does not know is accepted only with a `baseUrl` **and** a `format` — that is a gateway of your own. Without a format it is an error, never a silent guess |
| `timeout` | ms for every call made through this provider (default 120000) |
| `headers` | a struct of extra HTTP headers on every request |
| `model` | the default model, for `model()` with no name and the shortcuts below |
| `api` | OpenAI family: `chat` (Chat Completions) or `responses`. Official OpenAI defaults to `responses`, everything else to `chat` |
| `anthropicVersion`, `anthropicBeta` | Anthropic's `anthropic-version` and `anthropic-beta` (string or array) |

## AI

| Method | Returns | |
|---|---|---|
| `model( [name] [, options] )` | AIModel | options are defaults for that model: `system`, `temperature`, `maxTokens`, `dimensions`, `timeout`, `params`, and the generation options below |
| `info()` | struct | `{ vendor, format, baseUrl, api, keySource, defaultModel, timeout }`. `keySource` says where the key came from (`options`, a variable name, `none`), never the key |
| `models()` | array | the model ids the server lists |
| `chat(…)`, `embed(…)`, `agent()` | | shortcuts on the default model |

## AIModel

| Method | Returns |
|---|---|
| `chat( promptOrMessages [, options] )` | `{ text, usage, finishReason, model, toolCalls, reasoning, citations, message [, output] [, raw] }` |
| `embed( stringOrArray [, options] )` | one array of floats for a string, an array of them for an array |
| `transcribe( pathOrBinary [, options] )` | `{ text, language, duration, segments, usage, model [, raw] }`, [below](#transcription-images-and-speech) |
| `generateImage( prompt [, options] )` | `{ image, mediaType, bytes, usage, model [, raw] }` |
| `speak( text [, options] )` | `{ audio, mediaType, bytes, usage, model [, raw] }` |
| `agent()` | AIAgent |
| `name()` | string |

`chat()` is one request. `promptOrMessages` is a string, a message struct, or
an array of messages ([shape below](#messages)). Options: `system`,
`temperature`, `maxTokens`, `params`, `tools` (declarations only — calls come
back in `toolCalls` unrun), `toolChoice`, `output` (a JSON schema; `output`
in the result is the parsed answer), `documents`, `images`, `files`, `raw`,
`timeout`, and the generation options.

**Generation options**, accepted by `model()`, `chat()` and the agent
builder: `topP`, `seed`, `stop`, `reasoning` (`off`, `minimal`, `low`,
`medium`, `high`, `xhigh`, `max` or a token budget), `cache` (`none`, `short`,
`long`), `cachePoints` (`"tools"`, `"system"` or a message count),
`parallelToolCalls`, and `onUnsupported` (`error`, the default, or `ignore`
to drop an option the model cannot honour instead of failing). Rig maps each
onto the provider's own spelling.

**`params` is the escape hatch.** Its keys are merged into the request body
as given, so anything a provider offers is reachable even when this API has
no name for it:

```cfml
m.chat( "…", { params = { top_k = 40, response_format = { type = "json_object" } } } );
agent.option( "thinking", { type = "enabled", budget_tokens = 4000 } );   // Anthropic
agent.option( "provider", { order = [ "groq" ] } );                       // OpenRouter routing
```

`usage` is `{ inputTokens, outputTokens, totalTokens, cachedInputTokens,
cacheWriteTokens, reasoningTokens [, cost] }`. What a provider does not report
is zero; `cost` appears when Rig's catalog prices the model.

## AIAgent

A builder. **Mutators return the agent, so calls chain. Terminals return
data.**

| Mutator | |
|---|---|
| `instructions( text )` | the system prompt |
| `temperature( n )`, `maxTokens( n )`, `topP( n )`, `seed( n )`, `stop( stringOrArray )` | |
| `reasoning( level )`, `cache( retention [, points] )` | portable options, mapped per provider |
| `maxTurns( n )` | model calls per run (default 10) |
| `timeout( ms )` | the deadline for each run |
| `option( name, value )`, `options( struct )` | raw request-body keys (`null` removes one) |
| `output( schema [, mode] )` | structured output, [below](#structured-output) |
| `tool( name, description, parameters [, fn] )` | declare a tool, [below](#tools) |
| `tools( componentOrPath [, { needsApproval } ] )` | every `tool`-annotated method of a component |
| `mcp( url [, { headers, prefix, timeout } ] )` | every tool of an MCP server (Streamable HTTP) |
| `toolChoice( choice )` | `auto`, `none`, `required`, a tool name or an array of names |
| `on( event, handler )` | a lifecycle hook, [below](#hooks) |
| `off( [event] )` | remove an event's hooks, or all of them |
| `budget( { tokens, cost, toolCalls } )` | limits on each run, [below](#budgets) |

| Terminal | Returns |
|---|---|
| `run( input [, options] )` | the result struct |
| `stream( input, onDelta [, options] )` | the same, after calling `onDelta( text )` per fragment |
| `resume( messages, input [, options] )` | the same, continuing a stored conversation |
| `step( messagesOrInput [, input [, options] ] )` | one step of the loop, [below](#stepping) |
| `describe()` | the builder's configuration, tools and hooks included |

Run options: `tools` (implementations, below), `timeout`, `maxTurns`,
`onMaxTurns` (`error` or `return`), `messages` (history to start from),
`documents`, `images`, `files`, `hooks` (`{ event = handler }`, after the
agent's own, for this run only), `budget`, `raw`.

The result:

```
{
  text, output, outputMode,
  usage,                      // summed over every turn
  turnUsage: [ usage, … ],    // each model call's own
  turns,
  toolCalls: [ { id, name, args, result, isError, ms } ],
  messages,                   // the whole conversation, ready to store
  finishReason,               // the last turn's
  stopReason,                 // complete | approval | maxTurns | stopped | budget
  stopDetail,                 // why, for stopped and budget
  pending: [ { id, name, args } ],   // calls waiting for approval
  model, reasoning, citations [, raw]
}
```

## Providers

**Any OpenAI-compatible server, for chat and embeddings.** One base URL
serves both:

```cfml
ai = AI( "openai-compatible", { baseUrl = "http://localhost:8000/v1", apiKey = "optional" } );
ai.model( "meta-llama/Llama-3.1-8B-Instruct" ).chat( "…" );
ai.model( "BAAI/bge-small-en-v1.5" ).embed( "…" );
```

This dialect is deliberately lenient: Chat Completions (`/chat/completions`,
`/embeddings`, `/models` under the base URL), an optional key (no
`Authorization` header at all when there is none — a server started without
a key rejects one), and no usage demanded on embeddings. Ollama, vLLM,
LM Studio, llama.cpp, LiteLLM, Text Generation Inference, Azure behind a
gateway and hosted gateways all fit it. Point `baseUrl` at the path that
ends just before `/chat/completions`.

**Rig's vendors by name** bring Rig's own knowledge of each: paths,
authentication, quirks, which endpoint to use, and the model catalog's
prices (`usage.cost`):

```cfml
AI( "openai" ).model( "gpt-5.2" )                 // OPENAI_API_KEY; the Responses API
AI( "openai", { api = "chat" } ).model( "…" )     // Chat Completions instead
AI( "openrouter" ).model( "anthropic/claude-opus-5-5" )
AI( "ollama/qwen3:4b" ).chat( "…" )               // OLLAMA_API_BASE_URL or localhost:11434
AI( "mistral", { apiKey = key } ).model( "mistral-embed" ).embed( "…" )
```

**Anthropic, natively.** The Messages API, so Claude keeps what only it
has: documents with **citations**, prompt-cache markers, extended thinking
(through `option( "thinking", … )`), and signed thinking blocks replayed
verbatim on the next turn.

```cfml
claude = AI( "anthropic" ).model( "claude-opus-5-5" );
r = claude.agent().cache( "short", [ "system" ] ).run( "What does the contract say about notice?", {
    documents = [ { text = contractText, title = "Contract", citations = true } ]
} );
for ( c in r.citations ) writeOutput( c.text & " ← " & c.sources[1].cited_text );
```

Any Messages-format gateway works the same way:
`AI( "my-proxy", { format = "anthropic", baseUrl = "https://proxy.internal" } )`.

**Gemini**, natively: `AI( "gemini" )` (or `"google"`; Rig files it as
`gcp.gemini`) with `GEMINI_API_KEY`. Chat, tools and streaming go over
GenerateContent, embeddings over `batchEmbedContents`.

There are no embeddings on the Anthropic API; `embed()` there says so. Embed
through any OpenAI-compatible or Gemini provider (Voyage, OpenAI, Ollama, …).

## Tools

A tool is declared with a name, a description and a JSON schema for its
arguments, and implemented by a CFML closure or component method. The model's
arguments arrive **by name**, so `function( city, days )` receives
`{ "city": …, "days": … }` as `arguments.city` and `arguments.days`. What it
returns goes back to the model: a string as it is, anything else as JSON.

```cfml
schema = { type = "object", properties = { city = { type = "string" } }, required = [ "city" ] };

// 1. Kept with the agent:
agent.tool( "weather", "Current weather", schema, function( city ) { return svc.now( arguments.city ); } );

// 2. Supplied at run time (overrides a kept one of the same name):
agent.tool( "weather", "Current weather", schema );
agent.run( "…", { tools = { weather = function( city ) { … } } } );

// 3. From a component:
agent.tools( new WeatherTools() );          // this instance, kept with the agent
agent.tools( "services.WeatherTools" );     // a fresh instance per run
```

A component's tools are its public functions with a `tool` annotation. The
annotation's text is the description; `tool=true` uses the hint. Argument
types become JSON types, `required` becomes `required`, and an argument's
hint (or a doc-comment `@name` line) becomes its description:

```cfml
component {
    /**
     * Current weather for a city.
     * @city The city name, e.g. Paris
     */
    public string function weather( required string city ) tool=true { … }

    public numeric function price( required string ticker ) tool="Latest price for a ticker" { … }
}
```

**A tool that throws** does not end the run. The model receives the error as
the tool's result (`Error: no data for Atlantis (weather.missing)`) and can
retry or explain, and `toolCalls[n].isError` is true. **A call to a tool that
does not exist** is answered the same way. **A declared tool with no
implementation** is refused before the run starts.

**MCP servers** add their tools to the agent: `agent.mcp( url )`. They run on
the service thread itself, with no CFML involved; the connection opens on the
first run and stays with the agent. `prefix` keeps their names apart from
yours.

### Threading, and why tools work the way they do

The model loop runs on the extension's service thread (one tokio runtime
for the process; runs interleave on I/O). A CFML closure can only run on a
CFML thread, with that thread's request context. So `run()` starts the loop
and then waits, and **every tool call is sent back over a channel to the
thread that called `run()`**, which calls the closure there and sends the
result back. Stream deltas reach `onDelta` the same way. Nothing runs CFML on
the service thread, and nothing waits without a deadline.

What that means for you:

- Tools run in the request that called `run()`. A kept closure sees what it
  captured where it was created, and `request`, `session` and unqualified
  scopes are **the calling request's** — the same as Lucee calling a stored
  UDF with the current page context. An agent built once in
  `onApplicationStart` and run by many requests behaves; the test suite
  checks it across real HTTP requests.
- A kept closure (`tool()`'s fourth argument, or a component instance given
  to `tools()`) lives as long as the agent object does.
- Runs on the same agent object may overlap: each run copies the
  configuration it needs, and a tool may call back into the agent.
- The run's deadline covers the whole run, tools included. A slow tool cannot
  be interrupted mid-call, but the run fails with `rig.timeout` as soon as it
  returns past the deadline.

A kept closure is held with the engine's value-rooting API ("Values that
outlive a call" in RustCFML's extension guide). See
[docs/engine-abi.md](docs/engine-abi.md) for what the extension needs from the
engine.

## Hooks

`on( event, handler )` runs CFML at the points of the loop where Rig's
`AgentHook` does. A handler gets the event as a struct, and a second struct
that is the same for every hook of one run and fresh for the next (Rig's
run scratchpad). It returns nothing to carry on, or a struct of actions.
Several handlers for one event run in order; a later key wins and a `stop`
ends the round. A handler that throws ends the run with its error.

| event | when, and what it sees | actions |
|---|---|---|
| `start` | before the first model call: `input`, `messages` | `input` (rewrite), `stop` |
| `request` | before each model call: `turn`, `messages`, `instructions`, `toolChoice`, `tools`, `usage` so far | for this call only: `instructions`, `temperature`, `maxTokens`, `toolChoice`, `tools` (narrow to these names; with none at all, Rig writes earlier tool calls into the history as text, which a model may imitate), `params`, `documents` (context, added to the last user message), `messages`, `model` (a name on the same provider, or an `AIModel`); `stop` |
| `response` | after each model call: `turn`, `text`, `toolCalls`, `usage` (this call's), `finishReason`, `reasoning`, `model`, `maxTokens`, `raw`, `ms` | `retry` (a string: keep the reply and send it as feedback; `true`: discard and ask again; only for a turn without tool calls, and it uses a turn), `stop` |
| `toolCall` | before each call runs, every call of the turn first: `turn`, `id`, `name`, `args`, `resumed` | `deny` (or `skip`): answer with this reason, as an error; `result`: answer with this, as a success; `args`: run with these; `approve`: run a gated call now; `pause`: wait for a person (`stopReason = "approval"`); `stop` |
| `toolResult` | after each call: `turn`, `id`, `name`, `args`, `result`, `isError`, `ms` | `result` (what the model sees), `isError`, `stop` |
| `invalidToolCall` | a call to a tool that does not exist: `name`, `args`, `available` | `repair` (a real tool's name), `deny`, `result`, `stop` |
| `turn` | after a turn's model call and its tools: `turn`, `text`, `toolCalls`, `usage`, `totalUsage` | `stop` |
| `toolCallStart`, `toolCallDelta`, `toolCallEnd` | a streamed tool call taking shape: `index`, `name`; `delta`, `text` so far, `partial` (the arguments parsed so far); `id`, `args` | `stop` (before the call runs) |
| `reasoningDelta` | streamed reasoning: `text` | none |
| `end` | the run finished or failed: `stopReason`, `stopDetail`, `text`, `turns`, `usage`, or `error` | none |

Every event also carries `event`, its name. Registering a streamed event
makes `run()` stream, so it fires. A `stop` returns the run with
`stopReason = "stopped"` and the reason in `stopDetail`; the conversation so
far is in `messages`.

```cfml
// Rig's approval-policy example: allow-list one tool, cap the other
agent.on( "toolCall", function( call ) {
    if ( call.name == "search_web" ) return;
    if ( call.name == "transfer_funds" && call.args.amount <= 1000 ) return;
    return { deny = "denied by policy: transfers over $1000 need a person" };
} );

// force a tool on the first turn only
agent.on( "request", function( e ) { if ( e.turn == 1 ) return { toolChoice = "required" }; } );

// a cheap model gathers, a strong one answers
agent.on( "request", function( e ) { return { model = e.turn == 1 ? fast : strong }; } );
```

`needsApproval` may also be a function of the call's arguments, by name like
the tool itself, so only some calls wait: `{ handler = refund, needsApproval =
function( order, amount ) { return arguments.amount > 100; } }`. When a turn
has a call that must wait, nothing of that turn runs until `resume()`; a call
still undecided then is declined.

## Budgets

`budget( { tokens, cost, toolCalls } )`, or the `budget` run option, limits
each run. Tokens and cost are checked before each model call, so the call
that crosses the line is the overshoot; the run then returns with
`stopReason = "budget"`. Tool calls past `toolCalls` are answered with a
message instead of running, so the model can finish with what it has.

## Stepping

`step()` runs one step of the loop and returns: a model call, or the tool
calls that call asked for. The conversation is the state, plain data like
`messages` everywhere else, so it can be stored between steps:

```cfml
s = agent.step( "What is 2 + 5?" );           // step = "model", pending = [ add(…) ]
s = agent.step( serializeJSON( s.messages ) ); // step = "tools": the calls ran
s = agent.step( s.messages );                  // step = "model", done = true
```

A step result adds `step` (`model` or `tools`) and `done`. Approval works
as in `resume()`: `step( messages, { approve = [ id ] } )`.

## Structured output

```cfml
person = { type = "object", properties = { name = { type = "string" }, age = { type = "integer" } }, required = [ "name", "age" ] };
r = model.agent().output( person ).run( "Who wrote the first published algorithm?" );
r.output.name;   // a CFML struct, already validated against the schema
```

The answer is validated against the schema. If it does not fit (or is not
JSON at all), the model is told what was wrong and asked **once** more; if it
still does not fit, the run raises `rig.output` with the problems and what
the model said.

Servers differ in what they support, so there are four modes:

| mode | |
|---|---|
| `auto` (default) | the provider's native JSON-schema mode; if the server refuses the request (a 4xx that is not auth or rate limiting), the same run switches to `tool` |
| `native` | native only |
| `tool` | a synthetic `final_result` tool whose arguments are the answer, with the tool call forced; works on any server with tool calling |
| `json` | the schema in the prompt, plus `response_format: json_object` on OpenAI-format servers |

`result.outputMode` says which one answered. Structured output combines with
ordinary tools and with streaming. `chat( …, { output = schema } )` is the
one-shot form, without the retry.

## Embeddings

```cfml
v  = model.embed( "one text" );                         // [ 0.01, -0.2, … ]
vs = model.embed( [ "a", "b", "c" ] );                  // [ [ … ], [ … ], [ … ] ]
d  = model.embed( texts, { dimensions = 256, detail = true } );
// d.vectors, d.dimensions, d.count, d.usage, d.model
```

`dimensions` (per call, or as a `model()` option) is sent as the provider's
width parameter, and the returned width is checked against it: a server that
ignores the parameter raises `rig.provider` rather than handing back vectors
that would not fit your index. Large batches
are split into requests of 256 inputs and the usage summed.

## Streaming

```cfml
r = agent.stream( "Tell me a story", function( text ) {
    writeOutput( text ); flush;
} );
```

`onDelta` gets each text fragment as it arrives, on the thread that called
`stream()`, and the result is the same struct `run()` returns. Tools still
run between turns. If `onDelta` returns `false` the run stops there and
returns what it has (`stopReason = "stopped"`); if it throws, the run stops
and that error is what you catch. Reasoning and tool-call arguments stream to
[hooks](#hooks).

## Transcription, images and speech

Rig's `transcription`, `image_generation` and `audio_generation` models, on
the OpenAI-compatible and Gemini providers (Anthropic has none):

```cfml
openai = AI( "openai" );
t = openai.model( "whisper-1" ).transcribe( expandPath( "meeting.mp3" ), { language = "en" } );
img = openai.model( "gpt-image-1" ).generateImage( "a flat banana icon", { size = "1024x1024" } );
fileWrite( expandPath( "banana.png" ), img.image );
s = openai.model( "tts-1" ).speak( "Have a wonderful day!", { voice = "alloy" } );

gemini = AI( "gemini" );
gemini.model( "gemini-3.1-flash-image" ).generateImage( "…", { width = 16, height = 9 } );  // aspect ratio
gemini.model( "gemini-3.8-flash-lite-tts" ).speak( "…", { voice = "Kore" } );
```

`transcribe()` takes a path or binary, plus `filename`, `language`,
`prompt`, `temperature`. `generateImage()` takes `width`/`height` or `size`,
and `images` (references to edit or compose from). `speak()` takes `voice`
and `speed`. All three take `params` (merged into the provider's request),
`timeout` and `raw`. Images and audio come back as binary with their
`mediaType` read from the bytes.

## Files, and loading them

A user message can carry `files`, by URL or as base64: video, audio, PDFs,
images. Each becomes the provider's own content block, chosen by `kind` or
`mediaType`; `params` go into that block as the provider's fields:

```cfml
gemini.model( "gemini-2.5-pro" ).chat( "Summarize the video.", { files = [
    { url = "https://www.youtube.com/watch?v=emtHJIxLwEc", params = { videoMetadata = { fps = 0.2 } } }
] } );
```

`rigLoad( pathOrGlob [, { ignoreErrors } ] )` reads files through Rig's
loaders, for retrieval or `documents`: `[ { path, name, text, pages } ]`,
UTF-8 text as it is and a PDF's text page by page (lopdf, through Rig's
`pdf` loader). A file that is neither is an error unless `ignoreErrors`.
Relative paths resolve against the working directory; use `expandPath()`.

## Resume: durable conversations and approvals

`result.messages` is plain data — structs, arrays and strings — so it can be
stored anywhere (`serializeJSON` into a database, a session, a file) and
continued in another request, or after a restart, with a freshly built agent:

```cfml
// request 1
r = agent.run( "Plan my trip to Lisbon" );
saveConversation( id, serializeJSON( r.messages ) );

// request 2, days later
r = agent.resume( loadConversation( id ), "Make it three days, not two" );
```

`resume()` accepts the array or its JSON text. `run( input, { messages } )`
does the same starting from any history.

**Approvals** replace in-process pausing. Mark a tool `needsApproval` and the
run stops *before* calling it, with `stopReason = "approval"` and the calls in
`pending`:

```cfml
agent.tool( "refund", "Refund an order", schema, { handler = function( order, amount ) { … }, needsApproval = true } );
// or: agent.tools( new Billing(), { needsApproval = [ "refund" ] } )

r = agent.run( "Refund order 1042" );
if ( r.stopReason == "approval" ) {
    savePending( r.pending, serializeJSON( r.messages ) );   // show a human
}

// later, any request:
r = agent.resume( messages, { approve = [ callId ] } );               // runs it, then continues
r = agent.resume( messages, { deny = true, reason = "Over the limit." } );
r = agent.resume( messages, { approve = true, content = "Go ahead" } );   // approve all, and say something
```

On resume every open call is settled before the model is asked again,
because providers refuse a conversation with an unanswered tool call: an
approval-gated call that was neither approved nor denied is answered as
declined, and an ordinary tool call from the same turn simply runs.

### Messages

```
{ role: "user", content: "…", documents: [ … ], images: [ … ] }
{ role: "assistant", content: "…", toolCalls: [ { id, name, args } ], native: "…" }
{ role: "tool", toolCallId: "…", name: "weather", content: "…", isError: false }
{ role: "system", content: "…" }
```

OpenAI-shaped messages (`tool_calls`, `tool_call_id`, content parts) are
read too. `native` is the provider's own form of an assistant turn, kept so
that what must be replayed verbatim — Anthropic's signed thinking, Gemini's
thought signatures — survives storage. Treat it as opaque; a message without
it is replayed from the plain fields.

## Errors

Every failure is a catchable CFML error with a type:

| type | |
|---|---|
| `rig.timeout` | the deadline passed; the request is abandoned, never left running |
| `rig.connection` | nothing answered: wrong base URL, refused, DNS, TLS. The message names the URL |
| `rig.auth` | 401/403, or no key where one is required (the message names the variables tried) |
| `rig.rateLimit` | 429 |
| `rig.provider` | any other error reply; the message carries the status and the provider's body |
| `rig.request` | the request could not be built, or the model cannot honour an option |
| `rig.config` | the provider was configured wrongly (unknown vendor, missing `baseUrl`) |
| `rig.output` | structured output still invalid after the retry |
| `rig.maxTurns` | the turn cap; pass `onMaxTurns = "return"` to get the conversation instead |
| `Expression` | a wrong argument to one of these methods |

## Notes and limits

- **Tested mostly against a fake provider.** `tests/run.sh` runs
  everything against `tests/fake_provider.py`, which speaks OpenAI Chat
  Completions and embeddings, Anthropic Messages, Gemini GenerateContent and
  embeddings, OpenAI's and Gemini's media endpoints, and MCP;
  `tests/examples.sh` runs every example against it. `tests/live.cfm` runs
  against OpenAI, Anthropic and Ollama when `OPENAI_API_KEY`,
  `ANTHROPIC_API_KEY` or `OLLAMA_BASE_URL` are set, and is skipped
  otherwise. The chat, tool and agent examples have also been run against
  one live OpenAI-compatible server (vLLM); see
  [examples/README.md](examples/README.md#live-run) for what that covered.
- **Not covered by the suite:** OpenAI's Responses API (the default for
  `AI( "openai" )`; `api = "chat"` uses Chat Completions), images in
  messages, and the `reasoning`/`cache` options against a real provider;
  nor transcription, image or speech generation, or `files`, against any
  real provider (they are tested against the fake's OpenAI and Gemini
  shapes).
  They go through Rig's own wires and are expected to work, but have not
  been run.
- Rig's Bedrock, Vertex AI and local-model companion crates are not
  included. Bedrock and Vertex are reachable through any OpenAI-compatible
  gateway (LiteLLM, for example).
- One service thread per process. Runs interleave on network I/O, so
  concurrent requests do not queue behind each other's model calls; JSON
  work for very large replies does share the thread.
- Each `AI()` builds its own HTTP client and connection pool. Build providers
  once (in `onApplicationStart`) rather than per request.
- `onDelta` receives answer text only; reasoning and tool-argument fragments
  go to the `reasoningDelta` and `toolCallDelta` hooks.
- A tool that throws becomes a tool error the model reads (`Error: <message>
  (<type>)`) and the run goes on. A `needsApproval` check, a hook or an
  `onDelta` that throws ends the run with its own error, and an `abort` or a
  redirect inside a tool ends the request as it would in CFML.
- API keys are never written to `info()`, error messages or `messages`.

## Licence

This extension's own code is **MIT**: see [LICENSE](LICENSE).

It is a thin layer over other people's work. **Rig** (© Playgrounds Analytics
Inc., MIT) does the talking to models, and **RustCFML** (© the RustCFML Team,
MIT) is the engine it plugs into.

A built `.rcx` statically links Rig and the crates it depends on, so it carries
their notice obligations. [THIRD-PARTY.txt](THIRD-PARTY.txt) reproduces every
one of them. It is generated from the resolved dependency graph
(`./scripts/gen-licenses.sh`) and is **packaged inside the archive**, together
with [NOTICE](NOTICE) and the licence, so the attribution travels with the
library rather than staying behind in this repository.
