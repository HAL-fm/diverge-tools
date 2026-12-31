#!/usr/bin/env python3
"""Drive one running tool container over MCP and check every tool it exposes.

usage: mcp-smoke.py <port> [<label>]

Prints one PASS/FAIL line per check and a table at the end. Exits 1 if any check failed, so a caller
can gate on it.

The conversation is the streamable-HTTP transport: JSON-RPC over POST, with the session id the
server hands back on `initialize` carried on every request after it.
"""
import json
import sys
import urllib.error
import urllib.request

TIMEOUT = 30


class Session:
    def __init__(self, port):
        self.base = "http://127.0.0.1:%d" % port
        self.session = None
        self.next_id = 0

    def post(self, method, params=None, notify=False):
        self.next_id += 1
        body = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            body["params"] = params
        if not notify:
            body["id"] = self.next_id
        data = json.dumps(body).encode()
        request = urllib.request.Request(self.base + "/mcp", data=data, method="POST")
        request.add_header("Content-Type", "application/json")
        request.add_header("Accept", "application/json, text/event-stream")
        if self.session:
            request.add_header("Mcp-Session-Id", self.session)
        try:
            with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
                session = response.headers.get("Mcp-Session-Id")
                if session:
                    self.session = session
                raw = response.read().decode("utf-8", "replace")
        except urllib.error.HTTPError as error:
            raw = error.read().decode("utf-8", "replace")
        if notify:
            return None
        return parse(raw)


def parse(raw):
    """A JSON-RPC answer, from either a bare JSON body or an SSE stream of `data:` lines."""
    text = raw.strip()
    if not text:
        return None
    if text.startswith("{"):
        return json.loads(text)
    for line in text.splitlines():
        line = line.strip()
        if line.startswith("data:"):
            payload = line[5:].strip()
            if payload.startswith("{"):
                return json.loads(payload)
    return None


CHECKS = []


def check(label, passed, detail=""):
    CHECKS.append((label, bool(passed), detail))


# One valid call and one invalid call per tool: a valid call must answer, and an invalid one must
# come back as the tool's own refusal rather than as an internal fault.
VALID = {
    "canonicalize": {"document": json.dumps({"b": 1, "a": "x"})},
    "redact_text": {"text": "the key is sk-abcdefghijklmnopqrstuvwxyz012345 and the host is 10.0.0.5"},
    "classify_identifier": {
        # A registry that registers the prefix the token is an instance of, so this call is the
        # accepting path. An empty registry is the denial path, which is a different check.
        "registry": json.dumps({"prefixes": [{
            "prefix": "diverge:participant:",
            "pattern": "[a-z0-9]+",
            "class": "participant",
        }]}),
        "token": "diverge:participant:001",
    },
}

# What must be refused. Two of these are refused by the crate (a document that is not JSON, a
# registry that does not parse); the third has no reachable crate-level refusal, since the bundled
# catalog always compiles, so it is refused by the schema before it reaches the crate. Both shapes
# are refusals and both must not be a successful answer.
INVALID = {
    "canonicalize": {"document": "{not json"},
    "redact_text": {"text": 5},
    "classify_identifier": {"registry": "{not json", "token": "x"},
}


def refusal(result):
    """The refusal code of a tool result, whether it arrived as an error result or in the payload."""
    content = (result.get("content") or [])
    for block in content:
        if block.get("type") == "text":
            text = block.get("text", "")
            try:
                payload = json.loads(text)
            except ValueError:
                return None, text
            if isinstance(payload, dict) and payload.get("code"):
                return payload.get("code"), text
    structured = result.get("structuredContent")
    if isinstance(structured, dict) and structured.get("refused"):
        return structured.get("code"), json.dumps(structured)
    return None, json.dumps(result)


def main():
    if len(sys.argv) < 2:
        raise SystemExit("usage: mcp-smoke.py <port> [<label>]")
    port = int(sys.argv[1])
    label = sys.argv[2] if len(sys.argv) > 2 else "container"
    session = Session(port)

    status = None
    try:
        registration = urllib.request.Request(session.base + "/register",
                                              data=b'{"arguments":{}}', method="POST")
        registration.add_header("Content-Type", "application/json")
        with urllib.request.urlopen(registration, timeout=TIMEOUT) as response:
            status = response.status
    except urllib.error.HTTPError as error:
        status = error.code
    except OSError as error:
        check("register", False, str(error))
    if status is not None:
        check("register answers 200", status == 200, "status %s" % status)

    reply = session.post("initialize", {
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": {"name": "container-smoke", "version": "1"},
    })
    ok = bool(reply and "result" in reply)
    check("initialize", ok, "" if ok else json.dumps(reply)[:200])
    if ok:
        session.post("notifications/initialized", notify=True)

    reply = session.post("tools/list", {})
    tools = sorted(tool["name"] for tool in (reply or {}).get("result", {}).get("tools", []))
    expected = sorted(VALID)
    check("tools/list names the exposed tools", tools == expected,
          "got %s, expected %s" % (tools, expected))

    for name in expected:
        reply = session.post("tools/call", {"name": name, "arguments": VALID[name]})
        result = (reply or {}).get("result") or {}
        failed = result.get("isError", False)
        code, detail = refusal(result)
        check("%s: valid call answers" % name, not failed and code is None, detail[:160])

        reply = session.post("tools/call", {"name": name, "arguments": INVALID[name]})
        result = (reply or {}).get("result") or {}
        code, detail = refusal(result)
        refused = bool(code) or bool(result.get("isError"))
        check("%s: invalid call is refused" % name, refused, detail[:160])

    width = max(len(label_) for label_, _, _ in CHECKS)
    print()
    print("%s  checks on %s" % ("=" * 12, label))
    for label_, passed, detail in CHECKS:
        print("  %-6s %-*s %s" % ("PASS" if passed else "FAIL", width, label_, "" if passed else detail))
    failed = [label_ for label_, passed, _ in CHECKS if not passed]
    print("%s  %d passed, %d failed" % ("=" * 12, len(CHECKS) - len(failed), len(failed)))
    raise SystemExit(1 if failed else 0)


if __name__ == "__main__":
    main()
