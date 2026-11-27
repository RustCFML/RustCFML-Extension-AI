# RustCFML Rig extension

Chat models, embeddings and tool-using agents from CFML, on any
OpenAI-compatible endpoint, on Anthropic and Gemini natively, and on every
vendor [Rig](https://github.com/0xPlaygrounds/rig) knows by name.

![Static Badge](https://img.shields.io/badge/RustCFML-Powered-orange?labelColor=orange&color=grey)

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

Built on Rig 0.47.1, wrapped behind the extension's own types: nothing in
this API is a Rig type, so a Rig upgrade does not change your code.

## Install

There is no published release yet. Build it (below), then:

```sh
rustcfml ext install rig-0.1.0.rcx --user
rustcfml ext list
```

…or drop the `.rcx` into your application's `extensions/` directory. It is
about 5 MB per platform. Requires RustCFML v0.752.0 or newer (extension tier
3: it calls CFML closures and component methods).

New to `.rcx` extensions? The engine documentation covers
[installing one](https://github.com/RustCFML/RustCFML/blob/main/docs/extensions.md#installing-one).

## Building

```sh
rustcfml ext build .
rustcfml ext install rig-0.1.0.rcx --user
./tests/run.sh
```

`rust-toolchain.toml` pins Rust 1.100.0 (rig-core needs 1.97.1 or newer).
The crate uses the RustCFML module wrapper from a sibling checkout
(`../RustCFML/crates/rustcfml-module`). A plain `cargo build` leaves the
installed `.rcx` stale; always go through `rustcfml ext build`.

## Entry points

```cfml
AI( providerOrRef [, options] )   // a provider
rigVersion()                      // { extension, rig, formats, vendors, mcp }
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
| `agent()` | AIAgent |
| `name()` | string |

`chat()` is one request. `promptOrMessages` is a string, a message struct, or
an array of messages ([shape below](#messages)). Options: `system`,
`temperature`, `maxTokens`, `params`, `tools` (declarations only — calls come
back in `toolCalls` unrun), `toolChoice`, `output` (a JSON schema; `output`
in the result is the parsed answer), `documents`, `images`, `raw`, `timeout`,
and the generation options.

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

| Terminal | Returns |
|---|---|
| `run( input [, options] )` | the result struct |
| `stream( input, onDelta [, options] )` | the same, after calling `onDelta( text )` per fragment |
| `resume( messages, input [, options] )` | the same, continuing a stored conversation |
| `describe()` | the builder's configuration, tools included |

Run options: `tools` (implementations, below), `timeout`, `maxTurns`,
`onMaxTurns` (`error` or `return`), `messages` (history to start from),
`documents`, `images`, `raw`.

The result:

```
{
  text, output, outputMode,
  usage,                      // summed over every turn
  turns,
  toolCalls: [ { id, name, args, result, isError, ms } ],
  messages,                   // the whole conversation, ready to store
  finishReason,               // the last turn's
  stopReason,                 // complete | approval | maxTurns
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

The closure path uses the engine's existing value-rooting API today. An
engine API built specifically for keeping functions ("retained values") is
on its way; the extension will move to it without any change to this API.
See [docs/abi-proposal.md](docs/abi-proposal.md).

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
run between turns; only answer text is streamed. If `onDelta` throws, the run
stops and that error is what you catch.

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

- **Tested against a fake provider, not live models.** `tests/run.sh` runs
  everything against `tests/fake_provider.py`, which speaks OpenAI Chat
  Completions and embeddings, Anthropic Messages, Gemini GenerateContent and
  embeddings, and MCP. `tests/live.cfm` runs against OpenAI, Anthropic and
  Ollama when `OPENAI_API_KEY`, `ANTHROPIC_API_KEY` or `OLLAMA_BASE_URL` are
  set, and is skipped otherwise.
- **Not covered by the suite:** OpenAI's Responses API (the default for
  `AI( "openai" )`; `api = "chat"` uses Chat Completions), images in
  messages, and the `reasoning`/`cache` options against a real provider.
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
- `onDelta` receives answer text only, not reasoning or tool-argument
  fragments.
- A tool that throws is caught by a small CFML component shipped in the
  extension (`rig.Invoker`), because the engine currently raises an error
  from CFML that an extension called even after the extension has handled
  it. See [docs/abi-proposal.md](docs/abi-proposal.md).
- API keys are never written to `info()`, error messages or `messages`.

## Licence

MIT — see [LICENSE](LICENSE). The `.rcx` statically links Rig and other
crates under their own licences; [THIRD-PARTY.txt](THIRD-PARTY.txt) (generated
by `./scripts/gen-licenses.sh`) and [NOTICE](NOTICE) ship inside it.
