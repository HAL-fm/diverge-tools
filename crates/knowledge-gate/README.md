# knowledge-gate

A gate over knowledge documents: what a document must declare and what it may point at. The document
text arrives as a string and the decision comes back as a value. The frontmatter block is validated
against a `Schema` the caller declares, every reference in the body and in reference-typed fields is
confined to a declared `Namespace` or to the document's own repository, and a page that carries raw
markup is refused because a tag can hide a link this crate cannot read.

## Inputs and outputs

`Schema::new(Vec<KeyDecl>)` declares required and optional keys with a `Kind`; `Namespace::single` or
`Namespace` over several prefixes declares what absolute references may resolve to; `Location::new`
takes a repository-relative path. `Gate::new(&Schema, &Namespace)` returns a gate, and `Gate::check`
returns an `Accepted` document: `fields()` gives the validated values, `references()` gives every
reference sorted by line and target, and `body()` returns the body unchanged.

## Refusal codes

| code | meaning |
|---|---|
| `missing_frontmatter` | the document does not open with a `---` block |
| `unterminated_frontmatter` | the block opens and is never closed |
| `malformed_frontmatter` | a line the accepted subset does not allow |
| `duplicate_key` | the block writes one key twice |
| `missing_field` | a required key is absent |
| `unknown_key` | the block carries a key the schema does not declare |
| `wrong_type` | a value is not the type the schema declared |
| `invalid_schema` | the schema itself is unusable |
| `invalid_namespace` | the namespace itself is unusable |
| `invalid_location` | the document's location is not a repository-relative file path |
| `empty_reference` | a link or a reference field points at nothing |
| `malformed_link` | a link target is not a POSIX target, or its destination is not closed |
| `namespace_violation` | an absolute reference is outside the declared namespace |
| `cross_repo_link` | a relative reference walks above the repository root |
| `raw_html` | the body carries a raw HTML tag, which can hold a link this crate does not read |

## Seams the caller supplies

The `Schema` and the `Namespace` are the caller's data and both are borrowed by the gate: the crate
ships an empty schema and no namespace, so it cannot accept a document until a caller declares what
a document is. The document text and its `Location` are arguments. Nothing here reads a file, a
clock, an environment variable or a socket, so the same document and the same declared data give the
same answer on every host.

## Example

```rust
use knowledge_gate::{Gate, KeyDecl, Kind, Location, Namespace, Schema};

let schema = Schema::new(vec![
    KeyDecl::required("title", Kind::Text),
    KeyDecl::optional("cites", Kind::ReferenceList),
])?;
let namespace = Namespace::single("urn:example:docs:")?;
let gate = Gate::new(&schema, &namespace);
let document = "---\ntitle: Retention\ncites:\n  - urn:example:docs:policy\n---\n\nSee [the index](/docs/index.md).\n";
let accepted = gate.check(&Location::new("docs/policy/retention.md")?, document)?;
assert_eq!(accepted.fields().text("title")?, "Retention");
assert_eq!(accepted.references().len(), 2);
Ok::<(), knowledge_gate::Error>(())
```
