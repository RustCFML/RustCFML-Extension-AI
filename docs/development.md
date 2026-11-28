# Working on the extension

This page is for people changing the extension itself. If you only want to use
it from CFML, the [README](../README.md) is all you need.

## Building

```sh
rustcfml ext build .                      # produces ai-0.1.0.rcx for THIS platform
rustcfml ext install ai-0.1.0.rcx --user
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
  RustCFML/                  # git clone, v0.753.0 or later
  RustCFML-Extension-AI/     # this repo
```

Only the sibling's name matters, because the dependency is
`../RustCFML/crates/rustcfml-module`.

## Tests

- `tests/run.sh` runs the CFML checks against `tests/fake_provider.py`, which
  speaks OpenAI Chat Completions and embeddings, Anthropic Messages, Gemini
  GenerateContent and embeddings, OpenAI's and Gemini's media endpoints, and
  MCP. It includes a check across real HTTP requests that a tool kept on an
  agent sees the calling request's scopes.
- `tests/examples.sh` runs every file in `examples/` against the same fake.
- `cargo test` runs the Rust unit tests.
- `tests/live.cfm` runs against OpenAI, Anthropic and Ollama when
  `OPENAI_API_KEY`, `ANTHROPIC_API_KEY` or `OLLAMA_BASE_URL` are set, and skips
  itself otherwise.

## CI and releases

[CI](../.github/workflows/ci.yml) runs on Linux for every push to `main` and
every pull request: `cargo fmt`, clippy, `cargo test`, a check that
`THIRD-PARTY.txt` is current and that aws-lc has not come back, then
`tests/run.sh` and `tests/examples.sh` with the released engine. No keys are
involved.

Releases are cut by pushing a `v*` tag that matches the version in
`Cargo.toml`. [`release.yml`](../.github/workflows/release.yml) builds each
platform's archive on its own runner against the pinned released engine,
installs it there and runs a smoke test (a chat and a tool-using agent against
the fake provider, and one HTTPS request) before anything is published. It can
also be run by hand (`workflow_dispatch`) to build the four archives without
publishing.

`THIRD-PARTY.txt` is generated from the resolved dependency graph with
`./scripts/gen-licenses.sh`; regenerate it whenever `Cargo.lock` changes.

## Why Rig

[Rig](https://github.com/0xPlaygrounds/rig) owns the parts that are tedious and
easy to get subtly wrong: each provider's wire format, streaming, tool-call
encoding, usage accounting and model catalogues. That leaves this extension to
own only the CFML API.

- **One library, almost every model.** About 30 vendors directly, plus anything
  that speaks the OpenAI API at a URL.
- **Provider features are not flattened away.** Claude's citations and prompt
  caching, separate reasoning, cache token counts and provider-specific
  parameters all come through.
- **Pure Rust, MIT-licensed.** No sidecar or proxy. TLS is rustls on ring, so
  building needs no C toolchain.

Rig is pinned to an exact version (0.47.1) and named in one file
(`src/backend/rig.rs`). Nothing in the CFML API is a Rig type, so a Rig upgrade
does not change anyone's code.

## How a run works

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

The model loop runs on one tokio runtime per process; runs interleave on I/O.
A CFML closure can only run on a CFML thread with that thread's request
context, so `run()` starts the loop and then waits, and every tool call, hook
and stream delta is sent back over a channel to the thread that called `run()`,
which runs the CFML there and sends the result back. Nothing runs CFML on the
service thread, and nothing waits without a deadline.

Each run copies the configuration it needs, so runs on the same agent object
may overlap and a tool may call back into the agent. A kept closure (`tool()`'s
fourth argument, or a component instance given to `tools()`) is held with the
engine's value-rooting API ("Values that outlive a call" in RustCFML's
extension guide) for as long as the agent object lives.

Hooks map onto Rig's `AgentHook` points; the second struct a hook receives is
Rig's per-run scratchpad. MCP tools run on the service thread itself, with no
CFML involved. `aiLoad()` uses Rig's loaders (lopdf for PDFs).

[engine-abi.md](engine-abi.md) describes what the extension needs from the
engine (extension tier 4: calling CFML by name, and catching a CFML error as
data).
