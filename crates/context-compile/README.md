# context-compile

Bounded dependency-graph expansion under a token budget, plus a pointer table for loading
the rest later. A context is compiled by walking a dependency graph from a root, where each
node is one unit of context with a token cost and a list of children. The walk stops at a
declared budget rather than at the end of the graph, so the answer is a bounded selection
plus a statement of what the caller could pull next.

## Inputs and outputs

`compile(&source, &root, budget) -> Result<Compiled, Refusal>` takes a `GraphSource`, one
`NodeId` and a `Budget`.

- A `Node::new(id, Tokens::new(n), Requirement, &[children])` declares its own cost and
  whether it must be included (`Requirement::Required`) or may be deferred
  (`Requirement::Optional`). `MemorySource::new(nodes)` is the in-crate graph source.
- `Compiled` answers `root()`, `budget()`, `used() -> Tokens`, `remaining() -> Tokens`,
  `included() -> &[Included]` (each with `id()`, `cost()`, `requirement()`) and
  `pointers() -> &[Pointer]`, the frontier: nodes one edge from an included node that were not
  included, in ascending identifier order. `pointer(&NodeId)` looks one up.

An optional node that does not fit is deferred and listed as a pointer. A required node that
does not fit refuses the whole compile - no `Compiled` is returned at all, because a context
missing something it declared it cannot run without is wrong rather than smaller. A pointer
is enough to pull a deferred node, since that node can be compiled as a root under a budget
of its own.

Expansion is pre-order depth-first, visiting children in ascending byte order of `NodeId`, so
the same graph and budget produce the same selection whatever order the source answers in.

## Refusal codes

| code | means |
|---|---|
| `empty_node_id` | a node identifier was empty or whitespace only |
| `duplicate_node` | the source holds two nodes under one identifier |
| `unknown_root` | the root the caller named is not in the graph |
| `unknown_child` | a node's child is not in the graph, so the dependency cannot be costed |
| `cycle` | the graph reachable from the root contains a cycle; the path is carried |
| `required_over_budget` | a required node does not fit what was left of the budget at that moment |
| `source_failure` | the graph source could not be read |

## Seams the caller supplies

`GraphSource` is the whole seam: `node(&str) -> Result<Option<Node>, SourceError>`. A source
that cannot answer must say so rather than answering `Ok(None)`, because "unreadable" and
"not there" lead to different repairs. `MemorySource` is the in-crate implementation and
validates nothing beyond
a duplicate identifier, because a source that repaired what it held would hide the graph the
caller has to know about. The crate never opens a file, a socket, the environment or a clock,
and never estimates a cost: a `Tokens` value is a number somebody else measured against a
particular model and tokeniser. `Budget::new(0)` is legal and means "include nothing with a
cost", which is a question with a well-defined answer.

## Example

This is the crate's doctest, so it runs under `cargo test -p context-compile --doc`.

```rust
use context_compile::{Budget, MemorySource, Node, NodeId, Requirement, Tokens, compile};

let source = MemorySource::new([
    Node::new("summary", Tokens::new(40), Requirement::Required, &["facts"]).expect("a node"),
    Node::new("facts", Tokens::new(60), Requirement::Optional, &["appendix"]).expect("a node"),
    Node::new("appendix", Tokens::new(500), Requirement::Optional, &[]).expect("a node"),
])
.expect("a graph");

let root = NodeId::new("summary").expect("an identifier");
let compiled = compile(&source, &root, Budget::new(120)).expect("a compile");

assert_eq!(compiled.included().len(), 2);
assert_eq!(compiled.used(), Tokens::new(100));
assert_eq!(compiled.pointers().len(), 1);
assert_eq!(compiled.pointers()[0].id().as_str(), "appendix");
```
