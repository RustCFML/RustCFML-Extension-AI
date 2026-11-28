#!/usr/bin/env python3
"""A fake model provider for the CFML tests. Standard library only.

Serves, on a free loopback port written to the file named by argv[1]:

  GET  /v1/models              OpenAI-style model list
  POST /v1/chat/completions    OpenAI Chat Completions, unary and SSE
  POST /v1/embeddings          deterministic vectors, `dimensions` honoured
  POST /v1/messages            Anthropic Messages, unary and SSE
  POST /v1beta/models/M:generateContent (and :streamGenerateContent)
                               Gemini GenerateContent, unary and SSE
  POST /v1beta/models/M:batchEmbedContents
                               Gemini embeddings
  POST /mcp                    a stateless-enough MCP server with one tool

Behaviour is scripted by markers in the FIRST user message, so every turn of
a conversation sees the same script and tests need no shared server state:

  (none)              "echo: <last user text>", plus " | system: <system>"
  [[call:NAME:JSON]]  call tool NAME with JSON args (repeatable: parallel
                      calls in one turn); once every call has a result,
                      answer "Results: <result> | <result>"
  [[loop]]            call the first tool forever (turn-cap test)
  [[json]]            a structured answer {"name":"Ada","age":36}, through
                      whichever channel the request asked for
  [[badjson]]         first answer is not valid, the retry is
  [[alwaysbad]]       never valid
  [[reject-schema]]   HTTP 400 on a json_schema response_format
  [[slow]]            sleep 3 seconds first
  [[recall]]          "history: N messages; first: <first user text>"
  [[headers]]         "x-test: <the X-Test header>"
  [[params]]          echo the non-standard body keys as JSON
  [[auth]]            HTTP 401
  [[cite]]            (Anthropic) a cited answer about the first document
  [[mcp]]             call tool `add` (or `m_add`) with a=2, b=3
  [[route]]           "route: <which endpoint served this>", so a test can
                      prove it reached the grammar it meant to
  [[think]]           stream reasoning before the answer (OpenAI SSE only)
  [[parts]]           (Gemini) the first user turn's non-text parts, as JSON

Media, on the OpenAI paths (and Gemini's, below):

  POST /v1/audio/transcriptions   multipart; "transcript of <file> (<n> bytes)"
  POST /v1/images/generations     a 1x1 PNG as b64_json
  POST /v1/audio/speech           a short silent WAV
  POST /v1beta/interactions       Gemini speech: the same WAV in a model_output step

Under the path prefix /examples (a base URL of <server>/examples/v1) there
are no markers. The examples are ordinary prompts, so the server plays a
plausible model instead, deterministically:

  * tools offered and none called since the last user message (or a tool
    choice that forces one): call the tools whose name words appear in the
    prompt (else the first tool), with arguments made from the schema:
    numbers from the prompt in order, strings by property name;
  * a structured answer asked for (json_schema, Gemini responseSchema, or the
    output tool): a value made from the schema;
  * otherwise "echo: <last user text>", with any tool results appended;
  * embeddings are bags of hashed words, so texts that share words are near
    each other and vector search finds the relevant document;
  * a prompt naming `default_api` gets a call to that legacy name, as Gemini
    sometimes emits;
  * the first prompt asking "What is a rate limit?" gets a 429 with
    Retry-After, so the retry example has something to retry;
  * Gemini's :countTokens counts words, and POST /examples/jev/v1/systemone
    plays typesafe.ai's Jev, answering each question with a distribution.

Every reply reports usage 10 in / 5 out, so summed usage is checkable.
"""

import base64
import json
import re
import socketserver
import struct
import sys
import time
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

# A 1x1 transparent PNG, and a tenth of a second of silence as a WAV.
PNG = base64.b64decode(
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==")
_PCM = b"\x00\x00" * 2400
WAV = (b"RIFF" + struct.pack("<I", 36 + len(_PCM)) + b"WAVEfmt " +
       struct.pack("<IHHIIHH", 16, 1, 1, 24000, 48000, 2, 16) + b"data" + struct.pack("<I", len(_PCM)) + _PCM)

STOPWORDS = set("a an the of to and or in on at for is are was be by it this that with as what which who "
                "how i me my you your do does can could would should will from into about than then".split())


def bag_of_words(text, dims):
    """A deterministic embedding in which shared words mean nearby vectors."""
    vec = [0.0] * dims
    for word in re.findall(r"[a-z0-9]+", text.lower()):
        if word in STOPWORDS or len(word) < 2:
            continue
        vec[zlib.crc32(word.encode()) % dims] += 1.0
    norm = sum(v * v for v in vec) ** 0.5 or 1.0
    return [v / norm for v in vec]


def numbers_in(text):
    return [float(n) if "." in n else int(n) for n in re.findall(r"-?\d+(?:\.\d+)?", text.replace(",", ""))]


TEXTY = ("query", "prompt", "text", "content", "thought", "input", "question", "message", "body", "task")


def synth(schema, text, nums, key="", for_tool=False):
    """A value that fits `schema`, made from the prompt where it can be."""
    if not isinstance(schema, dict):
        return "example"
    for alt in ("anyOf", "oneOf"):
        if alt in schema:
            options = [o for o in schema[alt] if o.get("type") != "null"] or schema[alt]
            return synth(options[0], text, nums, key, for_tool)
    if "enum" in schema and schema["enum"]:
        named = [v for v in schema["enum"] if isinstance(v, str) and v.lower() in text.lower()]
        return (named or schema["enum"])[0]
    if "const" in schema:
        return schema["const"]
    t = schema.get("type")
    if isinstance(t, list):
        t = next((x for x in t if x != "null"), "string")
    if t == "object" or "properties" in schema:
        return {k: synth(v, text, nums, k, for_tool) for k, v in (schema.get("properties") or {}).items()}
    if t == "array":
        return [synth(schema.get("items") or {"type": "string"}, text, nums, key, for_tool)]
    if t in ("integer", "number"):
        if key.lower() in ("score", "confidence", "sentiment", "probability"):
            return 0.5
        n = nums.pop(0) if nums else 1
        # A structured answer moves a number on, so an example that feeds
        # its own output back in (agent_autonomous) makes progress.
        if not for_tool and isinstance(n, int):
            n += 37
        return int(n) if t == "integer" else n
    if t == "boolean":
        return True
    k = key.lower()
    if k == "code":
        fence = re.search(r"```(?:\w+)?\n(.*?)```", text, re.S)
        return fence.group(1).strip() if fence else text
    if k in TEXTY:
        return text[:500]
    if k in ("path", "file", "filename"):
        return "notes/example.md"
    if "name" in k:
        return {"first_name": "John", "last_name": "Doe"}.get(k, "John Doe")
    if k in ("job", "role", "title"):
        return "software engineer"
    return "example " + key if key else "example"


def tool_choice_forces(choice):
    """None (free), "any" (a tool must be called) or the one tool's name."""
    if choice in (None, "auto", "none"):
        return None
    if choice in ("required", "any"):
        return "any"
    if isinstance(choice, dict):
        f = choice.get("function") or choice
        return f.get("name") or "any"
    return "any"


def example_answer(user_text, tool_results, tools, forced, schema, output_tool=None):
    """The examples-mode reply: ("text", str) or ("tools", [(name, args)]).

    tools: [(name, parameters)] the model may call, output tool excluded."""
    nums = numbers_in(user_text)
    if "default_api" in user_text and not any(n == "default_api" for n, _ in tools) and not tool_results:
        return "tools", [("default_api", {"code": synth({"type": "string"}, user_text, [], "code")})]
    if tools and (forced or not tool_results):
        if forced and forced != "any":
            chosen = [t for t in tools if t[0] == forced] or tools[:1]
        else:
            words = set(re.findall(r"[a-z0-9]+", user_text.lower()))
            scored = [(sum(1 for w in name.lower().split("_") if w in words), i, (name, params))
                      for i, (name, params) in enumerate(tools)]
            hits = [t for score, _, t in sorted(scored, key=lambda x: (-x[0], x[1])) if score > 0]
            chosen = hits[:3] or tools[:1]
        calls = []
        for name, params in chosen:
            calls.append((name, synth(params or {}, user_text, list(nums), for_tool=True)))
        return "tools", calls
    if output_tool:
        return "tools", [(output_tool[0], synth(output_tool[1], user_text, nums))]
    if schema is not None:
        return "text", json.dumps(synth(schema, user_text, nums))
    reply = "echo: " + user_text
    if tool_results:
        reply += " | tools said: " + " | ".join(tool_results)
    return "text", reply

STRUCTURED = {"name": "Ada", "age": 36}
USAGE = {"prompt_tokens": 10, "completion_tokens": 5, "total_tokens": 15}


def text_of(content):
    if content is None:
        return ""
    if isinstance(content, str):
        return content
    out = []
    for part in content:
        if isinstance(part, dict):
            if part.get("type") == "text":
                out.append(part.get("text", ""))
            elif part.get("type") == "tool_result":
                out.append(text_of(part.get("content")))
    return "".join(out)


class Script:
    """What a conversation asks for, read from its messages."""

    def __init__(self, messages, system=""):
        self.messages = messages
        self.system = system
        users = [m for m in messages if m.get("role") == "user"]
        self.first_user = text_of(users[0].get("content")) if users else ""
        self.last_user = text_of(users[-1].get("content")) if users else ""
        self.assistant_turns = sum(1 for m in messages if m.get("role") == "assistant")

    def has(self, marker):
        return marker in self.first_user

    def calls(self):
        return [(n, json.loads(a)) for n, a in re.findall(r"\[\[call:([\w-]+):(\{.*?\})\]\]", self.first_user)]


def answer(script, tools, structured_channel):
    """The reply for a turn: ("text", str) or ("tools", [(name, args)])."""
    tool_names = [t for t in tools]
    if script.has("[[slow]]"):
        time.sleep(3)
    if script.has("[[recall]]"):
        return "text", "history: %d messages; first: %s" % (len(script.messages), script.first_user)
    if script.has("[[headers]]"):
        return "text", "x-test: " + HEADERS.get("x-test", "")
    if script.has("[[loop]]") and tool_names:
        return "tools", [(tool_names[0], {})]
    if script.has("[[mcp]]"):
        if script.tool_results:
            return "text", "Sum: " + script.tool_results[-1]
        name = next((t for t in tool_names if t.endswith("add")), "add")
        return "tools", [(name, {"a": 2, "b": 3})]
    calls = script.calls()
    if calls:
        if len(script.tool_results) >= len(calls):
            return "text", "Results: " + " | ".join(script.tool_results)
        return "tools", calls
    for marker in ("[[json]]", "[[badjson]]", "[[alwaysbad]]", "[[reject-schema]]"):
        if script.has(marker):
            bad = marker == "[[alwaysbad]]" or (marker == "[[badjson]]" and script.assistant_turns == 0)
            if structured_channel == "tool":
                return "tools", [(OUTPUT_TOOL[0], {"name": 5} if bad else STRUCTURED)]
            return "text", "this is not json" if bad else json.dumps(STRUCTURED)
    reply = "echo: " + script.last_user
    if script.system:
        reply += " | system: " + script.system
    return "text", reply


HEADERS = {}
OUTPUT_TOOL = ["final_result"]
RATE_LIMITED = []


def schema_in(system):
    """JSON mode puts the schema in the system prompt; find the first object."""
    decoder = json.JSONDecoder()
    for i, ch in enumerate(system or ""):
        if ch == "{":
            try:
                value, _ = decoder.raw_decode(system[i:])
                if isinstance(value, dict):
                    return value
            except ValueError:
                continue
    return {"type": "object", "properties": {}}


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.0"

    def log_message(self, *a):
        pass

    def send_json(self, status, obj, extra_headers=None):
        body = json.dumps(obj).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        for k, v in (extra_headers or {}).items():
            self.send_header(k, v)
        self.end_headers()
        self.wfile.write(body)

    def start_sse(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.end_headers()

    def sse(self, data, event=None):
        chunk = ""
        if event:
            chunk += "event: %s\n" % event
        chunk += "data: %s\n\n" % (data if isinstance(data, str) else json.dumps(data))
        self.wfile.write(chunk.encode())
        self.wfile.flush()

    def do_GET(self):
        if self.path.rstrip("/").endswith("/models"):
            return self.send_json(200, {"object": "list", "data": [
                {"id": "fake-chat", "object": "model", "owned_by": "test"},
                {"id": "fake-embed", "object": "model", "owned_by": "test"},
            ]})
        if self.path.startswith("/mcp"):
            # No server-initiated stream: the spec allows a 405 here.
            self.send_response(405)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        self.send_json(404, {"error": {"message": "no route " + self.path}})

    def do_DELETE(self):
        self.send_response(200)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def send_bytes(self, data, content_type):
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(length) if length else b""
        HEADERS.clear()
        HEADERS.update({k.lower(): v for k, v in self.headers.items()})
        path = self.path.split("?")[0].rstrip("/")
        self.examples = path.startswith("/examples")
        if path.endswith("/audio/transcriptions"):
            return self.transcription(raw)
        try:
            body = json.loads(raw or b"{}")
        except ValueError:
            return self.send_json(400, {"error": {"message": "body is not JSON"}})
        if path.endswith("/images/generations"):
            return self.send_json(200, {"created": 0, "data": [{"b64_json": base64.b64encode(PNG).decode()}]})
        if path.endswith("/audio/speech"):
            return self.send_bytes(WAV, "audio/wav")
        if path.endswith("/v1beta/interactions"):
            return self.gemini_speech(body)
        if ":countTokens" in path:
            words = sum(len(p.get("text", "").split()) for c in body.get("contents", []) for p in c.get("parts", []))
            return self.send_json(200, {"totalTokens": words})
        if path.endswith("/jev/v1/systemone"):
            return self.jev(body)
        if ":batchEmbedContents" in path:
            return self.gemini_embed(body)
        if ":generateContent" in path or ":streamGenerateContent" in path:
            return self.gemini(body, ":streamGenerateContent" in path)
        if path.endswith("/chat/completions"):
            return self.chat(body)
        if path.endswith("/embeddings"):
            return self.embeddings(body)
        if path.endswith("/messages"):
            return self.anthropic(body)
        if path in ("/mcp", "/examples/mcp"):
            return self.mcp(body)
        self.send_json(404, {"error": {"message": "no route " + self.path}})

    def transcription(self, raw):
        """OpenAI's multipart upload: report the file it got, and its fields."""
        ctype = self.headers.get("Content-Type", "")
        boundary = ctype.split("boundary=")[-1].strip('"').encode()
        fields, filename, size = {}, "", 0
        for part in raw.split(b"--" + boundary):
            head, _, data = part.partition(b"\r\n\r\n")
            m = re.search(rb'name="([^"]+)"(?:; filename="([^"]*)")?', head)
            if not m:
                continue
            data = data[:-2] if data.endswith(b"\r\n") else data
            if m.group(2) is not None:
                filename, size = m.group(2).decode(), len(data)
            else:
                fields[m.group(1).decode()] = data.decode(errors="replace")
        text = "transcript of %s (%d bytes)" % (filename, size)
        if fields.get("language"):
            text += " in " + fields["language"]
        reply = {"text": text}
        if fields.get("response_format") == "verbose_json":
            reply.update({"language": fields.get("language", "english"), "duration": 1.5,
                          "segments": [{"id": 0, "start": 0.0, "end": 1.5, "text": text}]})
        self.send_json(200, reply)

    def jev(self, body):
        """typesafe.ai's Jev: a distribution per question, deterministically."""
        answers = {}
        for qid, q in (body.get("questions") or {}).items():
            kind = q.get("type")
            if kind == "choice":
                labels = list((q.get("criteria") or {}).keys()) or ["unknown"]
                probs = {l: round(0.1 / max(len(labels) - 1, 1), 4) for l in labels}
                probs[labels[0]] = 0.9
                answers[qid] = {"type": "choice", "choice": labels[0], "probabilities": probs, "confidence": 0.8}
            elif kind == "score":
                rubric = q.get("criteria") or []
                probs = {str(i): (0.7 if i == 1 else round(0.3 / max(len(rubric) - 1, 1), 4)) for i in range(len(rubric))}
                answers[qid] = {"type": "score", "score": 1.2, "probabilities": probs, "legend": rubric, "confidence": 0.6}
            else:
                answers[qid] = {"type": "noul", "noul": 0.3}
        self.send_json(200, {"model": body.get("model", "jev-latest"), "answers": answers,
                             "usage": {"input_tokens": 40, "output_tokens": 3}})

    def gemini_speech(self, body):
        self.send_json(200, {"id": "interaction-fake", "status": "completed", "model": body.get("model"),
                             "steps": [{"type": "model_output", "content": [
                                 {"type": "audio", "data": base64.b64encode(WAV).decode(), "mime_type": "audio/wav"}]}],
                             "usage": {"total_input_tokens": 10, "total_output_tokens": 5, "total_tokens": 15}})

    # ---- OpenAI Chat Completions -------------------------------------------

    def chat(self, body):
        messages = body.get("messages", [])
        system = " ".join(text_of(m.get("content")) for m in messages if m.get("role") in ("system", "developer"))
        script = Script([m for m in messages if m.get("role") not in ("system", "developer")], system)
        script.tool_results = [text_of(m.get("content")) for m in messages if m.get("role") == "tool"]
        tools = [t["function"]["name"] for t in body.get("tools", []) if t.get("type") == "function"]
        rf = body.get("response_format") or {}
        if script.has("[[auth]]"):
            return self.send_json(401, {"error": {"message": "invalid api key", "type": "invalid_request_error"}})
        if self.examples and "What is a rate limit?" in script.last_user and not RATE_LIMITED:
            RATE_LIMITED.append(True)
            return self.send_json(429, {"error": {"message": "Rate limit reached. Please try again in 1s."}},
                                  {"Retry-After": "1"})
        if script.has("[[reject-schema]]") and rf.get("type") == "json_schema":
            return self.send_json(400, {"error": {"message": "response_format json_schema is not supported by this server"}})
        if script.has("[[route]]"):
            kind, value = "text", "route: openai-chat"
        elif script.has("[[params]]"):
            standard = {"model", "messages", "stream", "stream_options", "tools", "tool_choice", "temperature", "max_tokens"}
            kind, value = "text", json.dumps({k: v for k, v in body.items() if k not in standard}, sort_keys=True)
        elif self.examples:
            defs = [(t["function"]["name"], t["function"].get("parameters")) for t in body.get("tools", [])
                    if t.get("type") == "function"]
            out_tool = next((d for d in defs if d[0].startswith("final_result")), None)
            user_tools = [d for d in defs if not d[0].startswith("final_result")]
            since = messages[max(i for i, m in enumerate(messages) if m.get("role") == "user"):] \
                if any(m.get("role") == "user" for m in messages) else messages
            results = [text_of(m.get("content")) for m in since if m.get("role") == "tool"]
            schema = (rf.get("json_schema") or {}).get("schema") if rf.get("type") == "json_schema" else None
            if rf.get("type") == "json_object" and schema is None:
                schema = schema_in(system)
            forced = tool_choice_forces(body.get("tool_choice"))
            if forced and out_tool and (forced == out_tool[0] or (results and forced == "any")):
                kind, value = "tools", [(out_tool[0], synth(out_tool[1], script.last_user, numbers_in(script.last_user)))]
            else:
                kind, value = example_answer(script.last_user, results, user_tools, forced, schema,
                                             out_tool if (results or not user_tools) else None)
        else:
            output_tool = [t for t in tools if t.startswith("final_result")]
            if output_tool:
                OUTPUT_TOOL[0] = output_tool[0]
            channel = "tool" if output_tool else "text"
            kind, value = answer(script, [t for t in tools if not t.startswith("final_result")] or tools, channel)

        if kind == "tools":
            calls = [{"id": "call_%d_%d" % (len(messages), i), "type": "function",
                      "function": {"name": n, "arguments": json.dumps(a)}} for i, (n, a) in enumerate(value)]
            message = {"role": "assistant", "content": None, "tool_calls": calls}
            finish = "tool_calls"
        else:
            message = {"role": "assistant", "content": value}
            finish = "stop"

        if not body.get("stream"):
            return self.send_json(200, {
                "id": "chatcmpl-fake", "object": "chat.completion", "created": 0,
                "model": body.get("model", "fake"),
                "choices": [{"index": 0, "message": message, "finish_reason": finish}],
                "usage": USAGE,
            })
        self.start_sse()
        base = {"id": "chatcmpl-fake", "object": "chat.completion.chunk", "created": 0, "model": body.get("model", "fake")}
        self.sse(dict(base, choices=[{"index": 0, "delta": {"role": "assistant", "content": ""}, "finish_reason": None}]))
        if script.has("[[think]]"):
            for w in ("first ", "I ", "think"):
                self.sse(dict(base, choices=[{"index": 0, "delta": {"reasoning": w}, "finish_reason": None}]))
        if kind == "text":
            words = re.findall(r"\S+\s*", value) or [value]
            for w in words:
                self.sse(dict(base, choices=[{"index": 0, "delta": {"content": w}, "finish_reason": None}]))
        else:
            for i, c in enumerate(message["tool_calls"]):
                args = c["function"]["arguments"]
                half = len(args) // 2
                first = dict(c, index=i, function={"name": c["function"]["name"], "arguments": args[:half]})
                self.sse(dict(base, choices=[{"index": 0, "delta": {"tool_calls": [first]}, "finish_reason": None}]))
                rest = {"index": i, "function": {"arguments": args[half:]}}
                self.sse(dict(base, choices=[{"index": 0, "delta": {"tool_calls": [rest]}, "finish_reason": None}]))
        self.sse(dict(base, choices=[{"index": 0, "delta": {}, "finish_reason": finish}]))
        if (body.get("stream_options") or {}).get("include_usage"):
            self.sse(dict(base, choices=[], usage=USAGE))
        self.sse("[DONE]")

    # ---- OpenAI embeddings ---------------------------------------------------

    def embeddings(self, body):
        inputs = body.get("input")
        if isinstance(inputs, str):
            inputs = [inputs]
        dims = int(body.get("dimensions") or 8)
        if any("[[ignore-dims]]" in t for t in inputs):
            dims = 8  # a server that ignores the width it was asked for
        data = []
        for i, text in enumerate(inputs):
            if self.examples:
                vec = bag_of_words(text, int(body.get("dimensions") or 64))
            else:
                seed = zlib.crc32(text.encode())
                vec = [((seed >> (k % 24)) % 1000) / 1000.0 + k for k in range(dims)]
            data.append({"object": "embedding", "index": i, "embedding": vec})
        tokens = sum(len(t.split()) for t in inputs)
        self.send_json(200, {"object": "list", "data": data, "model": body.get("model", "fake"),
                             "usage": {"prompt_tokens": tokens, "total_tokens": tokens}})

    # ---- Anthropic Messages --------------------------------------------------

    def anthropic(self, body):
        messages = body.get("messages", [])
        system = body.get("system") or ""
        if isinstance(system, list):
            system = "".join(b.get("text", "") for b in system)
        script = Script(messages, system)
        script.tool_results = [text_of(b.get("content")) for m in messages if isinstance(m.get("content"), list)
                               for b in m["content"] if b.get("type") == "tool_result"]
        tools = [t["name"] for t in body.get("tools", []) if "name" in t]
        usage = {"input_tokens": 10, "output_tokens": 5}
        if script.has("[[route]]"):
            blocks = [{"type": "text", "text": "route: anthropic-messages"}]
            stop = "end_turn"
        elif script.has("[[cite]]"):
            doc = next((b for m in messages if isinstance(m.get("content"), list)
                        for b in m["content"] if b.get("type") == "document"), None)
            src = (doc or {}).get("source", {}).get("data", "")
            cited = src.split(".")[0] + "." if src else ""
            blocks = [{"type": "text", "text": "The document says: " + cited, "citations": [
                {"type": "char_location", "cited_text": cited, "document_index": 0,
                 "document_title": (doc or {}).get("title"), "start_char_index": 0, "end_char_index": len(cited)}]}]
            stop = "end_turn"
        else:
            kind, value = answer(script, tools, "tool" if any(t.startswith("final_result") for t in tools) else "text")
            if kind == "tools":
                blocks = [{"type": "tool_use", "id": "toolu_%d_%d" % (len(messages), i), "name": n, "input": a}
                          for i, (n, a) in enumerate(value)]
                stop = "tool_use"
            else:
                blocks = [{"type": "text", "text": value}]
                stop = "end_turn"
        msg = {"id": "msg_fake", "type": "message", "role": "assistant", "model": body.get("model", "fake"),
               "content": blocks, "stop_reason": stop, "stop_sequence": None, "usage": usage}
        if not body.get("stream"):
            return self.send_json(200, msg)
        self.start_sse()
        start = dict(msg, content=[], stop_reason=None, usage={"input_tokens": 10, "output_tokens": 0})
        self.sse({"type": "message_start", "message": start}, "message_start")
        for i, b in enumerate(blocks):
            if b["type"] == "text":
                self.sse({"type": "content_block_start", "index": i, "content_block": {"type": "text", "text": ""}}, "content_block_start")
                for w in re.findall(r"\S+\s*", b["text"]) or [b["text"]]:
                    self.sse({"type": "content_block_delta", "index": i, "delta": {"type": "text_delta", "text": w}}, "content_block_delta")
            else:
                self.sse({"type": "content_block_start", "index": i, "content_block": dict(b, input={})}, "content_block_start")
                self.sse({"type": "content_block_delta", "index": i, "delta": {"type": "input_json_delta", "partial_json": json.dumps(b["input"])}}, "content_block_delta")
            self.sse({"type": "content_block_stop", "index": i}, "content_block_stop")
        self.sse({"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": None}, "usage": {"output_tokens": 5}}, "message_delta")
        self.sse({"type": "message_stop"}, "message_stop")

    # ---- Gemini GenerateContent ------------------------------------------------

    def gemini(self, body, stream):
        contents = body.get("contents", [])

        def part_text(c):
            return "".join(p.get("text", "") for p in c.get("parts", []) if "text" in p)

        messages = [{"role": "user" if c.get("role", "user") == "user" else "assistant", "content": part_text(c)}
                    for c in contents if part_text(c)]
        system = part_text(body.get("systemInstruction") or {})
        script = Script(messages, system)
        results = []
        for c in contents:
            for p in c.get("parts", []):
                if "functionResponse" in p:
                    r = p["functionResponse"].get("response")
                    if isinstance(r, dict):
                        r = next((r[k] for k in ("result", "content", "output") if k in r), json.dumps(r))
                    results.append(r if isinstance(r, str) else json.dumps(r))
        script.tool_results = results
        tools = [f["name"] for t in body.get("tools", []) for f in t.get("functionDeclarations", [])]
        config = body.get("generationConfig") or {}
        modalities = [m.upper() for m in config.get("responseModalities") or []]
        inline = [p["inlineData"] for c in contents for p in c.get("parts", []) if "inlineData" in p]
        if "IMAGE" in modalities:
            parts = [{"inlineData": {"mimeType": "image/png", "data": base64.b64encode(PNG).decode()}}]
            if "TEXT" in modalities:
                parts.insert(0, {"text": "A flat yellow banana icon."})
            kind, value = "media", None
        elif inline and inline[0].get("mimeType", "").startswith("audio/"):
            kind, value = "text", "transcript of %d bytes of %s" % (len(base64.b64decode(inline[0].get("data") or "")), inline[0]["mimeType"])
        elif script.has("[[route]]"):
            kind, value = "text", "route: gemini-generate-content"
        elif script.has("[[parts]]"):
            first = next((c for c in contents if c.get("role", "user") == "user"), {"parts": []})
            kind, value = "text", "parts: " + json.dumps([{k: v for k, v in p.items() if k != "text"} or {"text": True}
                                                         for p in first.get("parts", [])], sort_keys=True)
        elif self.examples:
            decls = [(f["name"], f.get("parameters") or f.get("parametersJsonSchema"))
                     for t in body.get("tools", []) for f in t.get("functionDeclarations", [])]
            schema = config.get("responseJsonSchema") or config.get("responseSchema")
            mode = ((body.get("toolConfig") or {}).get("functionCallingConfig") or {})
            forced = None
            if mode.get("mode") == "ANY":
                names = mode.get("allowedFunctionNames") or []
                forced = names[0] if len(names) == 1 else "any"
            last_user = next((part_text(c) for c in reversed(contents) if c.get("role", "user") == "user" and part_text(c)), "")
            kind, value = example_answer(last_user, results, decls, forced, schema)
        else:
            kind, value = answer(script, tools, "text")
        if kind == "tools":
            parts = [{"functionCall": {"name": n, "args": a}} for n, a in value]
        elif kind == "text":
            parts = [{"text": value}]
        usage = {"promptTokenCount": 10, "candidatesTokenCount": 5, "totalTokenCount": 15}
        reply = {"candidates": [{"content": {"role": "model", "parts": parts}, "finishReason": "STOP", "index": 0}],
                 "usageMetadata": usage, "modelVersion": "fake-gemini"}
        if not stream:
            return self.send_json(200, reply)
        self.start_sse()
        if kind == "text":
            words = re.findall(r"\S+\s*", value) or [value]
            for w in words[:-1]:
                self.sse({"candidates": [{"content": {"role": "model", "parts": [{"text": w}]}, "index": 0}],
                          "modelVersion": "fake-gemini"})
            parts = [{"text": words[-1]}]
        self.sse({"candidates": [{"content": {"role": "model", "parts": parts}, "finishReason": "STOP", "index": 0}],
                  "usageMetadata": usage, "modelVersion": "fake-gemini"})

    def gemini_embed(self, body):
        out = []
        for r in body.get("requests", []):
            text = "".join(p.get("text", "") for p in r.get("content", {}).get("parts", []))
            dims = int(r.get("outputDimensionality") or r.get("output_dimensionality") or 6)
            if self.examples:
                out.append({"values": bag_of_words(text, int(r.get("outputDimensionality") or 64))})
                continue
            seed = zlib.crc32(text.encode())
            out.append({"values": [((seed >> (k % 24)) % 1000) / 1000.0 - k for k in range(dims)]})
        self.send_json(200, {"embeddings": out})

    # ---- MCP (Streamable HTTP, JSON responses) -------------------------------

    def mcp(self, body):
        method = body.get("method")
        rid = body.get("id")
        if rid is None:
            # A notification: accepted, nothing to say.
            self.send_response(202)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if method == "initialize":
            result = {"protocolVersion": body.get("params", {}).get("protocolVersion", "2025-06-18"),
                      "capabilities": {"tools": {"listChanged": False}},
                      "serverInfo": {"name": "fake-mcp", "version": "1.0.0"}}
        elif method == "tools/list":
            name = "sum" if self.examples else "add"
            desc = "Calculate the sum of two numbers" if self.examples else "Add two numbers"
            result = {"tools": [{"name": name, "description": desc,
                                 "inputSchema": {"type": "object", "properties": {"a": {"type": "number"}, "b": {"type": "number"}},
                                                 "required": ["a", "b"]}}]}
        elif method == "tools/call":
            args = body.get("params", {}).get("arguments") or {}
            total = args.get("a", 0) + args.get("b", 0)
            if isinstance(total, float) and total.is_integer():
                total = int(total)
            result = {"content": [{"type": "text", "text": str(total)}], "isError": False}
        elif method == "ping":
            result = {}
        else:
            return self.send_json(200, {"jsonrpc": "2.0", "id": rid, "error": {"code": -32601, "message": "no method " + str(method)}},
                                  {"Mcp-Session-Id": "fake-session"})
        self.send_json(200, {"jsonrpc": "2.0", "id": rid, "result": result}, {"Mcp-Session-Id": "fake-session"})


class Server(ThreadingHTTPServer):
    # HTTPServer.server_bind asks for the bound address's FQDN, a reverse DNS
    # lookup that can take long enough on a macOS CI runner that the port file
    # is not written before the caller gives up. Nothing here uses the name.
    def server_bind(self):
        socketserver.TCPServer.server_bind(self)
        self.server_name, self.server_port = self.server_address[:2]


def main():
    server = Server(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    with open(sys.argv[1], "w") as f:
        f.write(str(server.server_address[1]))
    server.serve_forever()


if __name__ == "__main__":
    main()
