---
{
  "type": "tool",
  "name": "diverge-tools",
  "description": "The workspace's pure transforms, served: canonical bytes and their digest, redaction of a text, and the classification of one identifier against a registry supplied as data.",
  "schema": {
    "$schema": "https://json-schema.org/draft/2020-12/schema",
    "title": "Arguments",
    "description": "The arguments this image is declared with.\n\nThe image takes none that change what it does: every tool is a pure function of the arguments of the\ncall, so the same declaration on two agents is the same tool, and the answers cannot depend on where\nit runs. `label` exists only so that a declaration may name its instance.\n\nNothing secret is an argument, and nothing secret is held: there is no store in this image.",
    "type": "object",
    "properties": {
      "label": {
        "description": "A label for this instance, so that two declarations are distinguishable in a\nlisting. Letters, digits, `.`, `_` and `-`, at most 64 characters. Absent is fine.",
        "type": [
          "string",
          "null"
        ],
        "maxLength": 64,
        "default": null
      }
    },
    "additionalProperties": false,
    "$defs": {}
  },
  "memory": 67108864,
  "disk": 268435456,
  "mode": "lazy",
  "scope": "template",
  "api": false
}
---

# diverge-tools

Three transforms from a workspace of deterministic agent-governance primitives in Rust, put where an
agent can call them. Each is **pure**: a value in, a value out, no clock, no file, no socket, no
environment. That is the whole reason this image is a thin server and nothing else.

| tool | what it does |
|---|---|
| `canonicalize` | The canonical bytes of a JSON document - keys sorted, compact separators, UTF-8, signature fields stripped, timestamps normalised - and the lowercase hex SHA-256 of those bytes. A document that is not JSON, or that holds a float or a non-ASCII key, is refused with the crate's own code rather than approximated. |
| `redact_text` | One text, redacted with value shapes, sensitive key names and operator literals. Text in, text out, plus the categories that were redacted, in order. The categories are reported and the values never are. |
| `classify_identifier` | One identifier token, judged against a registry supplied as an argument: the registered prefix it is an instance of and the role that prefix carries, a declaration rather than an instance, or a denial with the reference's code. |

## Why these three, and not seventy-four

The workspace holds seventy-four crates. Most of them are decision logic over state the caller
already holds - a lease, a budget at admission, an authority bundle, a review verdict - and a good
half need the caller to bring a record dialect with them. Serving those over MCP would mean publishing
a second copy of each crate's types as a JSON schema, and the schema would then be a contract that
could drift from the crate it describes.

These three were chosen because their whole contract is one value in and one value out, with no
record dialect to restate: canonical bytes of a document the caller already has, a text the caller
already has, and a token plus a registry the caller already has. Each refusal is a code the crate
already defines, so a caller keys on the same code here as in the library.

The rest are left to the libraries, where a program that needs them can call them directly with their
own types. A tool that guessed at a record dialect would be a worse contract than an import.

## Calling it

The program answers as an MCP server at `/mcp`: `tools/list` names the three, `tools/call` runs one.
Every answer is structured content. A refusal is the call's error result and carries `code`, so a
caller can branch on it:

```json
{"refused": true, "code": "float-refused", "message": "root.amount: float 1.5 is not permitted ..."}
```

`POST /register` is answered `200` with nothing asked for: this image has no dependencies and needs no
permission. A second registration is `409`, and an argument the image does not know is `400` naming it,
so a declaration that misspells one fails at start rather than running with defaults.

## Nothing to configure

There is no base URL, no key, no mount and no database. If a tool here ever needed one, it would be a
different image, because the property that makes this one safe to hand out is that it cannot reach
anything.
