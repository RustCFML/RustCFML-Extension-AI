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

Every reply reports usage 10 in / 5 out, so summed usage is checkable.
"""

import json
import re
import sys
import time
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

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

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(length) if length else b""
        HEADERS.clear()
        HEADERS.update({k.lower(): v for k, v in self.headers.items()})
        try:
            body = json.loads(raw or b"{}")
        except ValueError:
            return self.send_json(400, {"error": {"message": "body is not JSON"}})
        path = self.path.split("?")[0].rstrip("/")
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
        if path == "/mcp":
            return self.mcp(body)
        self.send_json(404, {"error": {"message": "no route " + self.path}})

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
        if script.has("[[reject-schema]]") and rf.get("type") == "json_schema":
            return self.send_json(400, {"error": {"message": "response_format json_schema is not supported by this server"}})
        if script.has("[[route]]"):
            kind, value = "text", "route: openai-chat"
        elif script.has("[[params]]"):
            standard = {"model", "messages", "stream", "stream_options", "tools", "tool_choice", "temperature", "max_tokens"}
            kind, value = "text", json.dumps({k: v for k, v in body.items() if k not in standard}, sort_keys=True)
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
        if kind == "text":
            words = re.findall(r"\S+\s*", value) or [value]
            for w in words:
                self.sse(dict(base, choices=[{"index": 0, "delta": {"content": w}, "finish_reason": None}]))
        else:
            for i, c in enumerate(message["tool_calls"]):
                self.sse(dict(base, choices=[{"index": 0, "delta": {"tool_calls": [dict(c, index=i)]}, "finish_reason": None}]))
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
            seed = zlib.crc32(text.encode())
            data.append({"object": "embedding", "index": i,
                         "embedding": [((seed >> (k % 24)) % 1000) / 1000.0 + k for k in range(dims)]})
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
        if script.has("[[route]]"):
            kind, value = "text", "route: gemini-generate-content"
        else:
            kind, value = answer(script, tools, "text")
        if kind == "tools":
            parts = [{"functionCall": {"name": n, "args": a}} for n, a in value]
        else:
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
            result = {"tools": [{"name": "add", "description": "Add two numbers",
                                 "inputSchema": {"type": "object", "properties": {"a": {"type": "number"}, "b": {"type": "number"}},
                                                 "required": ["a", "b"]}}]}
        elif method == "tools/call":
            args = body.get("params", {}).get("arguments") or {}
            result = {"content": [{"type": "text", "text": str(args.get("a", 0) + args.get("b", 0))}], "isError": False}
        elif method == "ping":
            result = {}
        else:
            return self.send_json(200, {"jsonrpc": "2.0", "id": rid, "error": {"code": -32601, "message": "no method " + str(method)}},
                                  {"Mcp-Session-Id": "fake-session"})
        self.send_json(200, {"jsonrpc": "2.0", "id": rid, "result": result}, {"Mcp-Session-Id": "fake-session"})


def main():
    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    with open(sys.argv[1], "w") as f:
        f.write(str(server.server_address[1]))
    server.serve_forever()


if __name__ == "__main__":
    main()
