# diverge-tools-server

The one crate here that is not a library: a Diverge tool image that serves three of this workspace's
transforms over MCP, so an agent can call them without a Rust program of its own.

Built as `registry.diverge.network/joeberg/diverge-tools`. The libraries stay pure and stay the
contract; this crate is glue, and it is where the runtime dependencies live.

## What it serves

| Tool | Input | Output |
|---|---|---|
| `canonicalize` | `{"document": "<JSON text>"}` | `{"refused": false, "canonical": "<text>", "sha256": "<hex>", "bytes": <n>}` |
| `redact_text` | `{"text": "<text>"}` | `{"refused": false, "text": "<text>", "redacted": ["<category>", ...]}` |
| `classify_identifier` | `{"registry": "<JSON text>", "token": "<token>"}` | `{"refused": false, "verdict": "instance", "prefix": "...", "role": "..."}` |

A refusal is `{"refused": true, "code": "<code>", "message": "..."}`, and the code is the crate's own:
`not-json`, `float-refused`, `non-ascii-key`, `not-a-timestamp`, `not-a-date` from the canonical form;
`catalog-unavailable` from the redactor; `registry-unreadable` from the registry; and the classifier's
own `I6/PATTERN`, `I6/UNREGISTERED`, `I6/UNREGISTERED-DIALECT` and `PROHIBITED`.

## Why these three, and not seventy-four

A tool here has to be a value in and a value out, with no record dialect to restate. Most crates in
this workspace take rich records - a lease, a budget, an authority bundle, a review packet - and
serving one over MCP would mean republishing its types as a JSON schema, which is a second contract
free to drift from the crate it describes.

These three take what a caller already holds: a document, a text, a token and a registry. A crate
whose input is a record is better imported than tunnelled.

## Inputs and outputs

The process takes no arguments but `--version`. It reads `PORT` from the environment, through the
Diverge SDK's container-proxy helper, and binds loopback on that port (`8080` when `PORT` is unset or
unusable). It serves two routes:

- `POST /register` - the arguments of the one registration. It accepts an empty object or a `label`
  string and refuses any other member by name, so a declaration that misspells one fails at start
  rather than quietening into defaults. A second registration is `409`. It asks for no dependency and
  no permission, and answers `200` with `{}`.
- `/mcp` - the MCP server, over the streamable-HTTP transport: `initialize`, `tools/list`,
  `tools/call`.

## Refusal codes

| Code | Where it comes from | Meaning |
|---|---|---|
| `not-json` | `canonical-json` | the document is not JSON |
| `float-refused` | `canonical-json` | a float is present, so no canonical bytes exist |
| `non-ascii-key` | `canonical-json` | an object key is not ASCII |
| `not-a-timestamp`, `not-a-date` | `canonical-json` | a scalar typed as a temporal value is not one |
| `catalog-unavailable` | `redact` | the bundled pattern catalog did not compile |
| `registry-unreadable` | `naming-profile` | the registry document does not parse |
| `I6/PATTERN`, `I6/UNREGISTERED`, `I6/UNREGISTERED-DIALECT`, `PROHIBITED` | `naming-profile` | the classifier's denial, unchanged |

An argument that does not match a tool's schema is the call's error result, not a refusal code: it
never reached the crate.

## Seams the caller supplies

None. There is no store, no clock, no file, no socket and no configuration: the container is
correct the moment it starts, which is what makes it safe to hand to an agent. The registry that
`classify_identifier` reads is an argument, not a mounted file, for the same reason.

## Example

```console
$ podman run --detach --publish 127.0.0.1:18080:8080 localhost/diverge-tools
$ curl -sS -X POST http://127.0.0.1:18080/register -d '{"arguments":{}}' -H 'Content-Type: application/json'
{}
```

Then the MCP conversation, which `scripts/mcp-smoke.py` runs end to end:

```
initialize          -> result, with Mcp-Session-Id
tools/list          -> canonicalize, classify_identifier, redact_text
tools/call canonicalize  {"document": "{\"b\":1,\"a\":\"x\"}"}
                    -> {"canonical":"{\"a\":\"x\",\"b\":1}","sha256":"...","bytes":15}
```

## Checking it

`scripts/container-smoke.sh <image> <platform>` runs the pre-publish gate on one architecture: the
committed `/.diverge/DIVERGE.md` is in the image byte for byte, `/register` accepts a declaration,
`tools/list` names exactly the tools above, and every tool answers a valid call and refuses an
invalid one with its own code. Run it once per platform.
