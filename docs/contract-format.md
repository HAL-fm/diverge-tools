# The tool contract format

A tool's contract is one JSON document, in its own public repository, at a path named after the tool.
The image that serves the tool embeds a copy and records where it came from.

The format is `diverge-tool/v1`. A document declares it in its `contract` member, and
`scripts/contract-check.py` is the only thing that decides whether a document is valid: it is what a
contract repository runs in CI, what the build runs before embedding, and what the smoke gate runs
against the running image. There is no second reading of the format.

## A tool is an item to be picked

These contracts exist so a person building an agent can pick a capability from a list rather than
write one. So a document carries what a picker needs and what a build needs, and they are different
things: `title`, `category` and `tags` are for the eye and for grouping, `summary` is for the
description, and the immutable identity a build hashes into its own record is the pair of the image
digest and this document's digest. A picker that shows an item must be able to show that identity,
because picking a tool without naming which contract version it was is picking something that will
change underneath the build.

Those three are optional, because a contract is useful without them; a contract that is meant to be
picked should carry them.

## Why a document and not a schema alone

Input and output schemas describe the happy path. The part of a tool's interface a caller most needs
to route on is what it refuses, and a JSON Schema has nowhere to say that. So the document carries the
refusals as data: every code the tool can return, with what it means. A code that is not in the
document is not in the contract.

## The members

| member | required | what it is |
|---|---|---|
| `contract` | yes | the format identifier, exactly `diverge-tool/v1` |
| `tool` | yes | the tool's name, `^[a-z][a-z0-9_]{0,63}$`, and the name it is served under |
| `version` | yes | the contract's own version, `MAJOR.MINOR.PATCH` |
| `summary` | yes | one ASCII line, at most 200 characters, what the tool does |
| `title` | no | one ASCII line, at most 60 characters, what a picker shows |
| `category` | no | `^[a-z][a-z0-9-]{0,31}$`, what a picker groups by |
| `tags` | no | a list of the same shape, for a picker to filter on; no duplicates |
| `input` | yes | a JSON Schema object for the arguments |
| `output` | yes | a JSON Schema object for a successful result |
| `refusals` | yes | the codes: a list of `{code, meaning}`, at least one if the tool can refuse |
| `refusal_envelope` | yes | a JSON Schema object for a refused result |
| `seams` | yes | a list of what the caller supplies, possibly empty, possibly the empty list |
| `determinism` | yes | one line: what the output is a function of |
| `notes` | no | free text, ASCII, for what does not fit above |
| `deprecated` | no | `{since, use}` when the tool is being withdrawn |

Every member is JSON Schema draft 2020-12 where it is a schema. Unknown top-level members are
refused: a document that invents a member is a document written against a different format, and
accepting it silently would make the format decorative.

## Where a document lives

One repository per tool, named `HAL-fm/diverge-contract-<tool>`, holding `<tool>.json` and a README.
Public, because a contract nobody can fetch is not a contract: the point of the immutable pin is that
anyone can check the copy inside an image against the original.

The format is versioned, not the repository: a document with a new shape is `diverge-tool/v2`, and
both versions stay valid until the old one is withdrawn.

## The pin

A contract is referenced by **commit SHA, never by branch or tag**. The release workflow checks the
contract repository out at the pin, copies the document into the build context, and the build:

1. runs `contract-check.py` on it, and fails if it does not validate;
2. computes its digest and fails if the digest does not match the one the pin was recorded with;
3. embeds it as `/.diverge/contract.json`;
4. records the pin and the digest as OCI labels, and writes both into a header line of the embedded
   `/.diverge/DIVERGE.md`.

So the artifact names its own provenance twice, and either one can be checked without a registry API.

## The digest

`contract-check.py --digest` prints `sha256:<hex>` over canonical bytes: keys sorted, no insignificant
whitespace, UTF-8, integers only (a float in a contract is a document nobody can digest reproducibly).
The digest is of the document as data, so reformatting a file does not change it and changing one
meaning does.
