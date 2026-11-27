# Examples

Every example in [Rig](https://github.com/0xPlaygrounds/rig)'s repository,
ported to CFML on this extension: the top-level `examples/` (as of Rig's main
branch on 2026-11-26) and the five in `crates/rig-agent/examples`. Each file
has the Rig example's name, so the two lists line up, and starts with a
comment saying what it shows and how it differs from Rig's, if it does.

They port each example's idea and behaviour, not Rig's Rust API: a Rust
`AgentHook` is an `on()` handler here, an `ExtractorBuilder` is an agent with
`output( schema )`, a `#[derive(Embed)]` struct is a document in a small CFML
vector index.

## Running one

Build and install the extension (see the [main README](../README.md)), then:

```sh
export OPENAI_API_KEY=sk-…
rustcfml examples/agent.cfm
```

Every example reads its provider and models from the environment, through
[`_provider.cfm`](_provider.cfm):

| variable | default | |
|---|---|---|
| `RIG_PROVIDER` | `openai-compatible` | or a vendor: `openai`, `anthropic`, `gemini`, `ollama`, `openrouter`, … |
| `RIG_BASE_URL` | `https://api.openai.com/v1` for `openai-compatible` | a vendor knows its own |
| `RIG_API_KEY` | `OPENAI_API_KEY` for `openai-compatible` | a vendor reads its own variable (`ANTHROPIC_API_KEY`, …) |
| `RIG_MODEL` | `gpt-5.4-mini` | |
| `RIG_EMBED_PROVIDER`, `RIG_EMBED_BASE_URL`, `RIG_EMBED_API_KEY` | the chat settings | for the examples that embed |
| `RIG_EMBED_MODEL` | `text-embedding-3-small` | |
| `RIG_TIMEOUT` | `120000` | milliseconds per call |
| `GEMINI_API_KEY`, `GEMINI_BASE_URL` | | the `gemini_*` examples, which need Gemini itself |
| `RIG_EXAMPLE_FAST` | | `1` skips the pauses some examples make between steps |

```sh
# Anthropic for chat, OpenAI for embeddings
RIG_PROVIDER=anthropic RIG_MODEL=claude-sonnet-4-6 \
RIG_EMBED_PROVIDER=openai-compatible RIG_EMBED_API_KEY=$OPENAI_API_KEY \
rustcfml examples/rag.cfm

# Ollama for both
RIG_BASE_URL=http://localhost:11434/v1 RIG_MODEL=qwen3:4b RIG_EMBED_MODEL=nomic-embed-text \
rustcfml examples/rag.cfm
```

`rustcfml` takes no script arguments, so where a Rig example takes a
command-line flag the CFML one reads a variable instead; each file's header
names its own (`RIG_STREAM_MODE`, `RIG_PROBE_MODE`, `RIG_PDF`, …). The chat
examples (`calculator_chatbot`, `multi_agent`, `pdf_agent`,
`agent_with_echochambers`, `typesafeai_chat`) and the approval examples read
the terminal with `readline()`; an empty line or the end of input quits.

## Notes that apply throughout

- **Turn budget.** Rig's default is one model call per prompt, so its tool
  examples raise it; the extension's is ten. Where a Rig example sets one,
  the port sets the same.
- **Extractors.** Rig's `ExtractorBuilder<T>` is an agent forced to call a
  `submit` tool, with a fixed prompt. Here it is `agent().output( schema )`,
  the extension's structured output, with the same prompt minus the tool's
  name (`extractor()` in `_provider.cfm`). Rust doc comments become schema
  `description`s and Rust enums string `enum`s.
- **History.** A Rig run's `messages` are the ones it added; the
  extension's `result.messages` is the whole conversation, so the memory
  examples store what is past the history they loaded.
- **Retrieval.** Rig's `dynamic_context( n, index )` is a request hook that
  searches before every model call (`dynamicContext()` in `_provider.cfm`);
  its in-memory vector store is [`support/VectorIndex.cfc`](support/VectorIndex.cfc),
  which embeds through the extension and searches by cosine similarity in
  CFML. A document with several texts scores as its best match, as in Rig.
- **Tools** shared by the arithmetic examples are one component,
  [`support/Calculator.cfc`](support/Calculator.cfc), given to `tools()`. Like
  Rig's, they take whole numbers and `divide` truncates.

## Testing them

```sh
./tests/examples.sh            # build, install, then run every example
./tests/examples.sh rag chain  # or only these
```

`tests/examples.sh` runs each example against `tests/fake_provider.py`
in its examples mode, which plays a deterministic model for ordinary prompts:
it calls the tools a prompt names, with arguments made from their schemas
and the prompt's numbers; it fills structured answers from the schema; its
embeddings are bags of hashed words, so retrieval finds documents that share
words with the question; it also serves media, MCP, Gemini's `countTokens`
and a stand-in for typesafe.ai's Jev. Interactive examples get scripted
terminal input. An example passes when it exits cleanly with no CFML error.
`custom_vector_store` and `agent_with_echochambers` skip without their
services; `RIG_VECTOR_DATASOURCE=mysql://…` includes the first.

The fake shows that each example runs its whole path through the extension;
it says nothing about how a real model answers.

## Live run

On 2026-11-27 the examples that chat were run against one live
OpenAI-compatible server: vLLM serving a Qwen 27B model (it reports its
reasoning separately), through `RIG_BASE_URL` and `RIG_MODEL`, with no key.
That server has no embeddings endpoint, so the examples that embed used the
fake provider's embeddings beside the live chat model, and those that only
embed were not run live.

- **Run live, chat and tools on vLLM (42), all completed:** `agent`,
  `agent_autonomous` (reached 2021 in 80 steps), `agent_evaluator_optimizer`,
  `agent_orchestrator`, `agent_parallelization`, `agent_prompt_chaining`,
  `agent_routing`, `agent_run_stepping`, `agent_stream_chat`,
  `agent_tool_call_streaming`, `agent_with_agent_tool`,
  `agent_with_approval_policy`, `agent_with_context`,
  `agent_with_default_max_turns`, `agent_with_durable_approval`,
  `agent_with_human_in_the_loop`, `agent_with_loaders`, `agent_with_memory`,
  `agent_with_retry_hook` (the hook fired and the retry answered `ACCEPTED`),
  `agent_with_tools`, `debate`, `extractor`, `force_tool_first_turn` (run 1
  hit the turn cap, as it should), `http_middleware`, `litellm` (vLLM as the
  gateway), `manual_tool_calls`, `multi_agent`, `multi_extract`,
  `multi_turn_agent`, `openai_agent_completions_api_otel` (`AI( "openai",
  { api = "chat" } )` pointed at vLLM), `openai_streaming_per_call_usage`,
  `reasoning_loop` (six steps, six tool calls, 200), `request_hook`,
  `retry_transient_failures` (nothing failed, so nothing was retried),
  `rmcp` (the fake's MCP server), `sentiment_classifier`,
  `tool_result_outcomes` (both modes), `persistent_chat`,
  `raw_response_hook` (vLLM's `system_fingerprint` on both surfaces),
  `retry_on_truncation` (the cap grew from 8 until the reply fitted),
  `run_budget`, `runtime_model_routing`.
- **Live chat with the fake's embeddings (6), all completed:** `chain`,
  `rag`, `rag_dynamic_tools`, `calculator_chatbot`, `pdf_agent`,
  `complex_agentic_loop_claude` (about nine minutes on this server: it used
  the knowledge base, all three sub-agents and the think tool; the first
  attempt ran past a 10-minute deadline, which is why the orchestrator's is
  now eight times one run's).
- **Not run live (13):** the six `gemini_*` examples (no Gemini key),
  `transcription` (the server has no audio endpoints), `vector_search`,
  `vector_search_cohere` and `custom_vector_store` (embeddings only; the last
  was also run against a MariaDB 11.8 with the fake's embeddings),
  `agent_with_echochambers`, `typesafeai_chat` and `typesafeai_triage` (no
  keys for those services).

What the live run changed: `runtime_model_routing` needed real models to be
steered (Rig's scripted ones always search, then always write), and the
first pass caught `rag` and `pdf_agent` running on a stale build, which is
why `tests/examples.sh` now always builds first. Answers vary from run to
run, as a model's do: in the first pass the adder in
`agent_prompt_chaining` returned 1 for 1 (1001 in the second), and in
`agent_with_approval_policy` the model sometimes skips the lookup and goes
straight to the transfer, which the policy denies.

## The examples

Status: **Ported** (the same idea and behaviour), **Ported with
differences** (what differs), **Needs feature** (what is missing), or **Not
applicable** (why). "Feature added" names what this work added to the
extension for that example.

| Rig example | CFML | What it shows | Status |
|---|---|---|---|
| `agent` | [agent.cfm](agent.cfm) | The smallest agent: a system prompt and one prompt | Ported |
| `agent_autonomous` | [agent_autonomous.cfm](agent_autonomous.cfm) | An extractor that feeds its own output back in, counting up past 2000 | Ported with differences: stops after 200 steps as well (Rig has no cap) |
| `agent_evaluator_optimizer` | [agent_evaluator_optimizer.cfm](agent_evaluator_optimizer.cfm) | A generator and an evaluator loop until the code passes review | Ported with differences: at most five rounds (Rig has no cap) |
| `agent_no_tokio` | — | Drives a streamed agent on Bevy's task pool, without tokio | Not applicable: about Rust async executors; CFML calls are synchronous already (see `agent_stream_chat`) |
| `agent_orchestrator` | [agent_orchestrator.cfm](agent_orchestrator.cfm) | An orchestrator splits a task, workers write each part, a judge picks the best | Ported with differences: the judge has its own schema (Rig's reuses the classifier's) |
| `agent_parallelization` | [agent_parallelization.cfm](agent_parallelization.cfm) | Three scorers judge one statement concurrently | Ported (`runAsync()` for `join!`) |
| `agent_prompt_chaining` | [agent_prompt_chaining.cfm](agent_prompt_chaining.cfm) | One agent's answer is the next one's prompt | Ported |
| `agent_routing` | [agent_routing.cfm](agent_routing.cfm) | A classifier routes a prompt to one of several follow-ups | Ported with differences: finds the category within the answer (Rig matches it exactly) |
| `agent_run_stepping` | [agent_run_stepping.cfm](agent_run_stepping.cfm) | The loop driven by hand, its state stored as JSON between steps; then a tool-logging hook | Ported (features added: `step()`, hooks) |
| `agent_stream_chat` | [agent_stream_chat.cfm](agent_stream_chat.cfm) | A streamed run over an earlier conversation | Ported |
| `agent_tool_call_streaming` | [agent_tool_call_streaming.cfm](agent_tool_call_streaming.cfm) | Tool-call arguments streamed fragment by fragment, with a stop part-way | Ported with differences: "core" mode is a streamed `step()`; no flag for Anthropic's tool-input streaming (features added: streamed tool-call hooks, `step()`) |
| `agent_with_agent_tool` | [agent_with_agent_tool.cfm](agent_with_agent_tool.cfm) | An agent that uses another agent as a tool | Ported |
| `agent_with_approval_policy` | [agent_with_approval_policy.cfm](agent_with_approval_policy.cfm) | A rule-based approval policy: allow-list, a cap, deny the rest | Ported (feature added: `toolCall` hook) |
| `agent_with_context` | [agent_with_context.cfm](agent_with_context.cfm) | Small context documents on every prompt | Ported (any provider; Rig uses Cohere) |
| `agent_with_default_max_turns` | [agent_with_default_max_turns.cfm](agent_with_default_max_turns.cfm) | A turn budget on the agent for a tool chain; a tool error reaches the model | Ported |
| `agent_with_durable_approval` | [agent_with_durable_approval.cfm](agent_with_durable_approval.cfm) | A run waiting for approval saved to a file, reloaded and decided: approve, deny, edit, abort | Ported (edit through a `toolCall` hook on resume: feature added) |
| `agent_with_echochambers` | [agent_with_echochambers.cfm](agent_with_echochambers.cfm) | A chatbot whose tools call the EchoChambers API | Ported; not run against the real service (needs `ECHOCHAMBERS_API_KEY`) |
| `agent_with_human_in_the_loop` | [agent_with_human_in_the_loop.cfm](agent_with_human_in_the_loop.cfm) | A person approves, denies, edits or aborts each tool call at the terminal | Ported (feature added: `toolCall` hook) |
| `agent_with_loaders` | [agent_with_loaders.cfm](agent_with_loaders.cfm) | Files from a glob as an agent's context | Ported with differences: loads this folder's `agent_with_*.cfm` (Rig's glob matches nothing in its repo) (feature added: `rigLoad()`) |
| `agent_with_memory` | [agent_with_memory.cfm](agent_with_memory.cfm) | A conversation kept across prompts in a store | Ported (`RIG_STREAM=1` for `--stream`) |
| `agent_with_retry_hook` | [agent_with_retry_hook.cfm](agent_with_retry_hook.cfm) | A hook retries a finished turn with feedback, within a retry limit | Ported with differences: looks for the marker its prompt produces (Rig's looks for `RETRY:` and never fires) (feature added: `response` hook) |
| `agent_with_tools` | [agent_with_tools.cfm](agent_with_tools.cfm) | Tools defined at run time: name, description, schema, closure | Ported |
| `agent_with_tools_otel` | — | A calculator agent traced to an OpenTelemetry collector | Not applicable: Rust's `tracing`/OTLP stack; the agent itself is `agent_with_agent_tool`'s calculator |
| `calculator_chatbot` | [calculator_chatbot.cfm](calculator_chatbot.cfm) | A terminal chatbot whose tools are chosen per prompt by embedding search | Ported (feature added: `request` hook `tools`) |
| `candle_local` | — | A local GGUF model run in-process with Candle | Not applicable: an in-process Rust model; use a local OpenAI-compatible server instead |
| `candle_pose` | — | Pose estimation with a local YOLOv8 model | Not applicable: an in-process Rust vision model |
| `candle_wasm_chat` | — | A browser chat with a model compiled to WebAssembly | Not applicable: Rust compiled to wasm |
| `chain` | [chain.cfm](chain.cfm) | Retrieval in front of the prompt, with a fallback if it fails | Ported |
| `cohere_image_embeddings` | — | An image embedded with Cohere Embed v3 | Needs feature: image embeddings (Rig's `ImageEmbedding` on Cohere's native `/v1/embed`; the extension reaches Cohere through its OpenAI-compatible endpoint, which takes text only) |
| `complex_agentic_loop_claude` | [complex_agentic_loop_claude.cfm](complex_agentic_loop_claude.cfm) | An orchestrator with sub-agents, a knowledge-base search and a think tool | Ported (any provider; Rig uses Claude) |
| `custom_vector_store` | [custom_vector_store.cfm](custom_vector_store.cfm) | Your own vector store behind the index interface | Ported with differences: MariaDB's `VECTOR` column ([support/MariaDbVectorStore.cfc](support/MariaDbVectorStore.cfc)) where Rig uses Redis; optional, needs `RIG_VECTOR_DATASOURCE` |
| `debate` | [debate.cfm](debate.cfm) | Two agents debate for four rounds | Ported with differences: one provider for both sides unless `RIG_DEBATE_*` names another (Rig: OpenAI against Cohere) |
| `documents` | — | Not an example: the PDF `pdf_agent` reads | Not applicable: data; `pdf_agent` uses [data/rig-notes.pdf](data/rig-notes.pdf) or `RIG_PDF` |
| `enum_dispatch` | — | Choosing a provider at run time through Rust enum dispatch | Not applicable: a Rust type-system pattern; `AI( provider )` takes a string |
| `extractor` | [extractor.cfm](extractor.cfm) | A typed Person record out of free text, with token usage | Ported |
| `force_tool_first_turn` | [force_tool_first_turn.cfm](force_tool_first_turn.cfm) | Forcing a tool on the first turn only, and why every turn loops | Ported (feature added: `request` hook) |
| `frozen_api` | — | Compile checks of Rig's public API | Not applicable: Rust compile-time checks |
| `gemini_deep_research` | — | Gemini Deep Research run in the background, streamed with resume or polled | Needs feature: Gemini's Interactions API for agents (create a background interaction, poll it, resume its event stream); not a chat request |
| `gemini_default_api_recovery` | [gemini_default_api_recovery.cfm](gemini_default_api_recovery.cfm) | A call to the legacy `default_api` name repaired to the real tool | Ported (feature added: `invalidToolCall` hook) |
| `gemini_extractor_with_rag` | [gemini_extractor_with_rag.cfm](gemini_extractor_with_rag.cfm) | A questionnaire filled from an email, with retrieved questions as context | Ported (feature added: `request` hook `documents`) |
| `gemini_nanobanana_image_generation` | [gemini_nanobanana_image_generation.cfm](gemini_nanobanana_image_generation.cfm) | An image from Nano Banana 2, optionally from a reference image | Ported (feature added: `generateImage()`) |
| `gemini_stream_kill_token_count` | [gemini_stream_kill_token_count.cfm](gemini_stream_kill_token_count.cfm) | Estimating usage with `countTokens` when a stream is cut off | Ported with differences: clean, kill and deadline scenarios; no injected transport error and no per-read timeout; `countTokens` via `cfhttp` (feature added: `onDelta` returning false) |
| `gemini_text_to_speech` | [gemini_text_to_speech.cfm](gemini_text_to_speech.cfm) | One voice to a WAV, then a two-host script joined into one WAV | Ported with differences: the two-host request's fields go in `params` (Rig has a typed `Script`) (feature added: `speak()`) |
| `gemini_video_understanding` | [gemini_video_understanding.cfm](gemini_video_understanding.cfm) | A YouTube video summarized at a custom frame rate | Ported (feature added: `files`) |
| `http_middleware` | [http_middleware.cfm](http_middleware.cfm) | HTTP middleware: add a header, log sizes, read reply headers | Ported with differences: the header only (`headers` option); logging the exchange needs an HTTP observer the extension does not have |
| `litellm` | [litellm.cfm](litellm.cfm) | An agent through a LiteLLM proxy | Ported |
| `manual_tool_calls` | [manual_tool_calls.cfm](manual_tool_calls.cfm) | A tool loop by hand with `chat()` | Ported |
| `multi_agent` | [multi_agent.cfm](multi_agent.cfm) | A translator agent as a tool, in a terminal chat | Ported |
| `multi_extract` | [multi_extract.cfm](multi_extract.cfm) | Names, topics and sentiment extracted concurrently, with retries | Ported (`runAsync()` for `try_join!`) |
| `multi_turn_agent` | [multi_turn_agent.cfm](multi_turn_agent.cfm) | A calculator agent chaining tool calls over many turns | Ported (any provider; Rig uses Anthropic) |
| `openai_agent_completions_api_otel` | [openai_agent_completions_api_otel.cfm](openai_agent_completions_api_otel.cfm) | An agent on OpenAI's Chat Completions API rather than Responses | Ported with differences: no OpenTelemetry tracing |
| `openai_streaming_per_call_usage` | [openai_streaming_per_call_usage.cfm](openai_streaming_per_call_usage.cfm) | Token usage per model call in a streamed tool run | Ported (features added: per-call usage, `turnUsage`, hooks) |
| `otel` | — | Not an example: an OpenTelemetry collector's configuration | Not applicable: configuration for the `_otel` examples |
| `pdf_agent` | [pdf_agent.cfm](pdf_agent.cfm) | Chat with a PDF: load, chunk, embed, answer from the nearest chunk | Ported with differences: chunks each page (Rig chunks the joined text); configured providers (Rig: Ollama) (feature added: `rigLoad()` PDF text) |
| `rag` | [rag.cfm](rag.cfm) | Answers from definitions found by vector search before each call | Ported (feature added: `request` hook `documents`) |
| `rag_dynamic_tools` | [rag_dynamic_tools.cfm](rag_dynamic_tools.cfm) | The tools offered chosen by vector search over their descriptions | Ported (feature added: `request` hook `tools`) |
| `reasoning_loop` | [reasoning_loop.cfm](reasoning_loop.cfm) | An extractor plans steps, a tool agent carries them out | Ported |
| `request_hook` | [request_hook.cfm](request_hook.cfm) | Four stacked hooks: log, add a document, lower temperature, count calls | Ported (feature added: hooks, run `hooks` option) |
| `reqwest_middleware` | — | A custom HTTP client with retry middleware | Not applicable: Rust's HTTP middleware stack; retrying is `retry_transient_failures` |
| `retry_transient_failures` | [retry_transient_failures.cfm](retry_transient_failures.cfm) | Sending again after a rate limit or server error | Ported with differences: doubling waits; errors carry the HTTP status in the message but not `Retry-After` |
| `rmcp` | [rmcp.cfm](rmcp.cfm) | An agent with an MCP server's tools | Ported with differences: tools, not resources (the memo is a document); the server is `RIG_MCP_URL` (Rig starts its own) |
| `sentiment_classifier` | [sentiment_classifier.cfm](sentiment_classifier.cfm) | One sentence into a sentiment enum | Ported |
| `tool_result_outcomes` | [tool_result_outcomes.cfm](tool_result_outcomes.cfm) | A fatal tool failure stops the run; a recoverable one reaches the model | Ported with differences: a failure's code travels as the CFML error type, and the model sees the error message (Rig sends separate feedback text) (feature added: `toolResult` hook `stop`) |
| `transcription` | [transcription.cfm](transcription.cfm) | An audio file transcribed by speech-to-text models | Ported with differences: the configured provider and Gemini (Rig tries seven); without a file, speaks one first (feature added: `transcribe()`) |
| `typesafeai_chat` | [typesafeai_chat.cfm](typesafeai_chat.cfm) | Support triage in a chat, judged by typesafe.ai's Jev | Ported with differences: Jev is not a chat API, so it is called with `cfhttp` |
| `typesafeai_triage` | [typesafeai_triage.cfm](typesafeai_triage.cfm) | One Jev judgement of a ticket's route, urgency and duplicate charge | Ported with differences: Jev called with `cfhttp` |
| `vector_search` | [vector_search.cfm](vector_search.cfm) | Documents embedded into an in-memory index, top documents and top ids | Ported |
| `vector_search_cohere` | [vector_search_cohere.cfm](vector_search_cohere.cfm) | Vector search with separate document and query embeddings | Ported with differences: one plain embedding for both (Rig asks Cohere for `input_type` search_document/search_query) |
| `rig-agent/persistent_chat` | [persistent_chat.cfm](persistent_chat.cfm) | A chat that remembers across restarts, saved to a directory | Ported with differences: the asynchronous-store half has no CFML counterpart |
| `rig-agent/raw_response_hook` | [raw_response_hook.cfm](raw_response_hook.cfm) | Provider-specific reply fields read from a hook, blocking and streamed | Ported (feature added: `response` hook `raw`) |
| `rig-agent/retry_on_truncation` | [retry_on_truncation.cfm](retry_on_truncation.cfm) | A truncated reply asked again with a larger token limit | Ported (feature added: `request` and `response` hooks) |
| `rig-agent/run_budget` | [run_budget.cfm](run_budget.cfm) | Capping a run's tokens and tool calls | Ported (features added: hooks with a run-scoped struct, `budget()`) |
| `rig-agent/runtime_model_routing` | [runtime_model_routing.cfm](runtime_model_routing.cfm) | A fast model gathers, a strong one answers, in one run | Ported (feature added: `request` hook `model`) |

**Counts:** 73 entries (68 top-level, two of them data rather than
examples, and 5 in rig-agent). Ported: 39. Ported with differences: 22.
Needs feature: 2. Not applicable: 10 (8 Rust-only examples and the two data
folders).

## Gaps

What the extension would need for the rest:

- **Image embeddings** (`cohere_image_embeddings`): an `embed()` that takes
  images, on a provider configured for Cohere's native API rather than its
  OpenAI-compatible endpoint.
- **Gemini's Interactions API** (`gemini_deep_research`): starting a
  background interaction, polling it, and resuming its event stream from a
  cursor. A raw, authenticated request through a provider would cover the
  polling version.
- **An HTTP observer** (`http_middleware`): the request's URL and size and
  the reply's status and headers, for logging.
- **`Retry-After` on errors** (`retry_transient_failures`): the extension's
  errors carry a type and a message; Rig's report how long the provider
  asked to wait.
- **Embedding options** (`vector_search_cohere`): a per-call `input_type`.
- **MCP resources** (`rmcp`): reading a resource into context; the extension
  uses MCP tools only.
- **A per-read stream timeout and injected faults**
  (`gemini_stream_kill_token_count`): only the run's overall deadline exists.
