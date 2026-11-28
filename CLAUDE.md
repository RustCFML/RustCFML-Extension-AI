# rustcfml-ai — working notes

The RustCFML AI extension (repo RustCFML-Extension-AI), a `.rcx` powered by
Rig 0.47.1: `AI()`, `AIModel` (`chat`, `embed`), `AIAgent` (a builder; `run`,
`stream`, `resume`), plus `aiVersion()`, `aiLoad()` and `isAIObject()`.
Module name `ai`, so the archive is `ai-<version>.rcx`; errors are `ai.*`
(`ai.timeout`, `ai.auth`, …). It ships no CFML. "Rig" in this repo means the
Rust library (rig-core), never the extension's name.

## Build and test

```bash
cargo test --lib                          # unit tests: types, backend, schema, the agent loop
cargo clippy --all-targets -- -D warnings
cargo fmt --check

./tests/run.sh                            # builds, installs, runs every tests/*.cfm; must end ALL TESTS PASSED
```

`tests/run.sh` is the one that matters. It runs `rustcfml ext build`, installs
the `.rcx` with `--user`, starts `tests/fake_provider.py` on a free loopback
port (exported as `AI_TEST_BASE`), runs each `tests/*.cfm`, then serves
`tests/server/` on a Unix socket to check a kept closure across two real
requests. It kills only the PIDs it started. A plain `cargo build` leaves the
installed `.rcx` stale.

`rust-toolchain.toml` pins 1.100.0: rig-core 0.47 needs 1.97.1+ and this
machine's `stable` is older.

## Layout

| file | |
|---|---|
| `src/lib.rs` | `module!` (tier 4: RustCFML v0.753.0+), the BIFs, the version tests |
| `src/objects.rs` | the CFML classes and option parsing |
| `src/agent.rs` | the agent loop: our own, over the completion API, on the service thread; hooks, budgets, stepping |
| `src/bridge.rs` | the CFML-thread side of a run: tool dispatch, deltas, the deadline |
| `src/backend/mod.rs` | the traits the rest of the crate uses (`Provider`, `ChatBackend`, `EmbedBackend`) |
| `src/backend/rig.rs` | **the only file that names a Rig type**; also media models and `aiLoad()`'s loaders |
| `src/types.rs` | our own message/request/turn/usage/error types |
| `src/retain.rs` | how a CFML value is kept past its call (`Rooted`) |
| `src/mcp.rs` | MCP over Streamable HTTP via rig-rmcp/rmcp |
| `src/schema.rs` | component metadata → tool JSON schemas |
| `docs/engine-abi.md` | what this extension needs from the engine, and what it still works around |

## Rules

* **Never let a Rig type reach the CFML API or `types.rs`.** Rig reshapes its
  API between minor releases; a Rig upgrade must be a change to
  `backend/rig.rs` (and the exact pins in Cargo.toml) only. Stored
  `messages` are our neutral shape, with the Rig message as an opaque
  `native` string that falls back to the neutral fields if it stops parsing.
* **Every wait has a deadline.** CFML-side waits use `recv_timeout`; a
  timeout aborts the task (which drops the HTTP request) and raises
  `ai.timeout`.
* **CFML runs only on the CFML thread that called the terminal.** The loop
  sends `Event::Tool` / `Event::Delta` over a channel; `bridge.rs` answers.
  `Ctx` is `!Send`; do not try to move it.
* **Release the agent's state lock before driving a run.** A tool may call
  back into the same agent object.
* Mutators return `ctx.this()`; terminals return data. Every method is in
  `method_params` so named arguments bind.
* **Hooks are round trips too.** The loop sends `Event::Hook` and waits for
  the merged action struct only when a handler is registered for that event
  (`RunSpec.hooks`); streamed text and reasoning are fire-and-forget, streamed
  tool-call pieces are waited for so a `stop` lands before the call runs.
  `toolCall` decisions are made for every call of a turn before any runs.
* **An `AIModel` cannot be read back from a `Value`** (the ABI has no
  downcast). A hook's `{ model = someModel }` is resolved by invoking the
  model's hidden `__aiHandoff` method, which puts its backend in a
  thread-local slot the bridge takes from straight after.
* Pin crates exactly (`=x.y.z`) for ai-*, rmcp and reqwest.

## Things that have already gone wrong here, or nearly

* **A CFML error from a re-entrant call is raised when the extension call
  returns unless it is taken**, even if the extension matched on the `Err`.
  Tools and `needsApproval` predicates therefore run under `ctx.catching()`
  (tier 4), which takes the error and hands it back as a `CfmlException`. Do
  not "simplify" to `call_as_fn` + match on `Err`: the tool error would end
  the run. Hooks and `onDelta` deliberately do not catch: one that throws ends
  the run with its own error. A caught `ends_request()` (an abort or a
  redirect) is rethrown, not turned into a tool error. (Before tier 4 this
  needed a CFML try/catch shim, `cfml/Invoker.cfc`; it is gone.)
* **`call_as_fn` is positional.** Tools take the model's object by name, so
  they are called with `call_as_fn_named` / `invoke_named` (the ABI form of
  `argumentCollection`): any key order, and an optional argument can be left
  out.
* **rig-core's `rustls` feature pulls aws-lc.** Default features are off; our
  own reqwest runs rustls on ring (`rustls-no-provider` + installing ring's
  provider in `http_client()` and the MCP client). Check
  `cargo tree -e normal -i aws-lc-sys` reports nothing after a dependency
  change.
* **Rig's `openai` dialect is OpenAI's**: Responses API by default, key
  required, embeddings must report usage. Generic servers get our own
  `compatible_dialect()` (Chat Completions, optional bearer, lenient
  embeddings). Keep the two apart.
* **Struct key case**: RustCFML preserves it, and JSON schemas depend on it
  (`type`, `properties`). If an engine change ever upper-cases keys, schemas
  break silently.

## Licensing

MIT only (LICENSE). The `.rcx` statically links ~175 crates;
`./scripts/gen-licenses.sh` regenerates THIRD-PARTY.txt with cargo-about
0.9.1 from `about.toml`/`about.hbs`. Run it after any dependency change and
commit the result. `ext build` packages LICENSE, NOTICE and every
`THIRD-PARTY*.txt` into the archive.

## Conventions

Comments say WHY, and name the failure the code prevents. A test is named for
the behaviour it protects, not the function it calls. No AI attribution in
commits, code or docs.
