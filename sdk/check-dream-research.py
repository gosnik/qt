"""Opt-in public web smoke for a real QT research child with a loopback model.

Only an original public documentation query goes to the selected service.
Use --wikipedia for the fixed TOML article or --public-web for Rust documentation.
All model responses are supplied by the local fixture.
"""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import threading
from urllib.parse import urlsplit


class Model(BaseHTTPRequestHandler):
    def do_POST(self):
        payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.tools = sorted(t["function"]["name"] for t in payload.get("tools", []))
        results = [m["content"] for m in payload["messages"] if m["role"] == "tool"]
        self.server.results = results
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        def emit(delta, finish):
            packet = {"choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
            self.wfile.write(b"data: " + json.dumps(packet).encode() + b"\n\n")
        if not results:
            query = "TOML" if self.server.wikipedia else "site:rust-lang.org Rust programming language"
            call = ("web_search", {"query": query, "limit": 5})
        elif len(results) == 1:
            urls = re.findall(r'https://[^\s"<>]+', str(results[0]))
            if self.server.wikipedia:
                target = "https://en.wikipedia.org/wiki/TOML"
                url = target if target in urls else None
            else:
                url = next((x for x in urls if urlsplit(x).hostname in
                            {"rust-lang.org", "www.rust-lang.org", "doc.rust-lang.org"}), None)
            self.server.url = url
            call = ("web_fetch", {"url": url, "max_length": 2000}) if url else None
        else:
            call = None
        if call:
            name, args = call
            emit({"role": "assistant", "tool_calls": [{"id": name, "index": 0, "type": "function",
                  "function": {"name": name, "arguments": json.dumps(args)}}]}, "tool_calls")
        else:
            summary = ("TOML is a configuration file format." if self.server.wikipedia
                       else "The Rust project publishes documentation.")
            answer = {"version": 1, "summary": summary,
                      "confidence": 0.8, "source_urls": [self.server.url] if self.server.url else []}
            emit({"role": "assistant", "content": json.dumps(answer)}, "stop")
        self.wfile.write(b"data: [DONE]\n\n")


class DreamModel(BaseHTTPRequestHandler):
    """Loopback-only scripted Dream and restricted public research responses."""

    def log_message(self, *_):
        pass

    def do_POST(self):
        try:
            payload = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            messages = payload["messages"]
            users = [m["content"] for m in messages if m["role"] == "user"]
            content = users[-1]
            if isinstance(content, list):
                content = "".join(p.get("text", "") for p in content if p.get("type") == "text")
            data = json.loads(content)
            results = [m["content"] for m in messages if m["role"] == "tool"]
            call = None
            if "candidates" in data:
                ids = [c["id"] for c in data["candidates"][:2]]
                if len(ids) != 2 or len(set(ids)) != 2:
                    raise ValueError("two governed candidates required")
                answer = {"version": 1, "source_memory_ids": ids, "artifact_kind": "hypothesis",
                          "content": "TOML is a file format for configuration files.",
                          "confidence": 0.8, "research_required": True}
            elif "dream_id" in data:
                url = "https://en.wikipedia.org/wiki/TOML"
                if not results:
                    call = ("web_search", {"query": "TOML", "limit": 5})
                elif len(results) == 1:
                    if url not in str(results[0]):
                        raise ValueError("required public result missing")
                    # Exercise bounded paging past the page navigation, without
                    # altering the returned bytes. Fail below on page drift.
                    call = ("web_fetch", {"url": url, "start_index": 1200, "max_length": 1200})
                elif len(results) == 2:
                    if "configuration files" not in str(results[1]).lower():
                        raise ValueError("required public evidence missing")
                    summary = ("TOML is not a format for configuration files."
                               if self.server.contradiction else "TOML is a configuration file format.")
                    if self.server.extrapolation or self.server.unsupported_effect:
                        if "19.7%" in str(results[1]):
                            raise ValueError("unexpected experimental statistic in evidence")
                        if self.server.unsupported_effect and any(term in str(results[1]).lower()
                                                                 for term in ("load time", "performance", "latency")):
                            raise ValueError("unsupported effect leaked into evidence")
                        summary = ("Using TOML for configuration files reduces load time."
                                   if self.server.unsupported_effect else
                                   "Using TOML for configuration files reduces load time by 19.7%.")
                    answer = {"version": 1, "summary": summary,
                              "source_urls": [url], "confidence": 0.8}
                else:
                    raise ValueError("unexpected research turn")
            else:
                raise ValueError("unexpected request")
        except (KeyError, IndexError, TypeError, ValueError):
            # Do not log the prompt, tool contents or model response.
            self.send_error(400, "Invalid fixture request")
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()

        def emit(delta, finish):
            packet = {"choices": [{"index": 0, "delta": delta, "finish_reason": finish}]}
            self.wfile.write(b"data: " + json.dumps(packet).encode() + b"\n\n")

        if call:
            name, args = call
            emit({"role": "assistant", "tool_calls": [{"id": name, "index": 0, "type": "function",
                  "function": {"name": name, "arguments": json.dumps(args)}}]}, "tool_calls")
        else:
            emit({"role": "assistant", "content": json.dumps(answer)}, "stop")
        self.wfile.write(b"data: [DONE]\n\n")


def serve_wikipedia(contradiction=False, extrapolation=False, unsupported_effect=False):
    """Serve on loopback until the caller terminates this process."""
    with ThreadingHTTPServer(("127.0.0.1", 0), DreamModel) as server:
        server.contradiction = contradiction
        server.extrapolation = extrapolation
        server.unsupported_effect = unsupported_effect
        print(server.server_port, flush=True)
        server.serve_forever()


def check(cli, wikipedia=False, events_path=None):
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
        model.tools, model.results, model.url = [], [], None
        model.wikipedia = wikipedia
        threading.Thread(target=model.serve_forever, daemon=True).start()
        home = Path(tmp) / "agent"
        home.mkdir()
        config = {"ollama": {"instances": [{"id": "fixture", "baseUrl": f"http://127.0.0.1:{model.server_port}",
                                           "models": [{"name": "reviewer"}]}]}, "retry": {"enabled": False}}
        (home / "settings.json").write_text(json.dumps(config))
        env = dict(HOME=tmp, PATH=os.environ["PATH"], QT_CODING_AGENT_DIR=str(home), QT_MEMORY_DREAM_RESEARCH="1")
        if wikipedia:
            env["QT_MEMORY_RESEARCH_SOURCE"] = "wikipedia-en"
        query = "Check public TOML documentation." if wikipedia else "Check public Rust documentation."
        result = subprocess.run([cli, "--no-session", "--no-extensions", "--model", "ollama:fixture/reviewer",
                                 "--mode", "json", "-p", query],
                                cwd=tmp, env=env, stdin=subprocess.DEVNULL, capture_output=True,
                                text=True, timeout=65)
        model.shutdown()
        assert result.returncode == 0, result.stderr[:300]
        events = [json.loads(line) for line in result.stdout.splitlines() if line.startswith("{")]
        ends = [e for e in events if e.get("type") == "tool_execution_end"]
        print(json.dumps({"source": "wikipedia-en" if wikipedia else "public-web",
                          "tools": model.tools, "events": [e.get("toolName") for e in ends],
                          "url": model.url, "response_lengths": list(map(len, model.results))}))
        assert model.tools == ["web_fetch", "web_run", "web_search"], model.tools
        # Classify only the fixed local error. Keep arbitrary provider text
        # and private event contents out of the public smoke report.
        if ends and ends[0].get("toolName") == "web_search" and ends[0].get("isError"):
            challenge = "Search unavailable: the search service requires human verification."
            if model.results and model.results[0] == challenge:
                raise AssertionError("Search requires human verification")
            raise AssertionError("Research search tool failed")
        assert len(model.results) == 2 and model.url, "Search did not return the required source"
        assert [e["toolName"] for e in ends] == ["web_search", "web_fetch"]
        assert all(not e.get("isError") for e in ends), "A research tool failed"
        details = [e["result"]["details"] for e in ends]
        assert any(r["url"] == model.url for r in details[0]["results"]), "Source not in search results"
        if wikipedia:
            assert model.url == "https://en.wikipedia.org/wiki/TOML", "Unexpected source"
        assert details[1]["status"] == 200, "Fetch did not return HTTP 200"
        term = "toml" if wikipedia else "rust"
        assert term in details[1]["content"].lower(), "Expected source content missing"
        # Confirm the final assistant response is the exact cited JSON emitted
        # by the local model, without printing source or provider messages.
        messages = [e["message"] for e in events if e.get("type") == "message_end"
                    and e.get("message", {}).get("role") == "assistant"]
        final = messages[-1]["content"]
        content = "".join(part.get("text", "") for part in final if part.get("type") == "text")
        answer = json.loads(content)
        assert answer["source_urls"] == [model.url] and answer["confidence"] == 0.8
        assert term in answer["summary"].lower()
        if events_path:
            # Keep the synthetic public check for the parent verifier. Never
            # overwrite an existing trace or expose it through console output.
            fd = os.open(events_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
            with os.fdopen(fd, "w") as stream:
                stream.write(result.stdout)
        print(json.dumps({"fetch_status": details[1]["status"], "cited_json_verified": True}))



if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("cli", type=Path, nargs="?")
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--public-web", action="store_true")
    source.add_argument("--wikipedia", action="store_true")
    source.add_argument("--serve-wikipedia", action="store_true", help="Serve the loopback Dream fixture")
    parser.add_argument("--events", type=Path, help="Create a new private file with successful synthetic CLI events")
    control = parser.add_mutually_exclusive_group()
    control.add_argument("--extrapolation", action="store_true",
                         help="Serve an unsupported synthetic performance claim")
    control.add_argument("--contradiction", action="store_true",
                        help="Serve a deliberately false synthetic research summary")
    control.add_argument("--unsupported-effect", action="store_true",
                         help="Serve a nonnumeric unsupported effect claim")
    args = parser.parse_args()
    if (args.contradiction or args.extrapolation or args.unsupported_effect) and not args.serve_wikipedia:
        parser.error("claim controls require --serve-wikipedia")
    if args.serve_wikipedia:
        if args.cli or args.events:
            parser.error("--serve-wikipedia takes no CLI or events path")
        serve_wikipedia(args.contradiction, args.extrapolation, args.unsupported_effect)
    else:
        if not args.cli:
            parser.error("a CLI path is required for a public check")
        check(args.cli.resolve(strict=True), args.wikipedia, args.events)
