# policy-index-resolve

Policies indexed by the id each one declares, rather than by the name of the file it arrived in. Two
policies declaring one id is not a choice to make silently but a decision to refuse, so an ambiguous
index returns no entries at all. Resolution adds a designated fallback, and a fallback reports itself
as a fallback: the requested id and a `resolved` flag travel beside the document, because the
fallback's document contains its own declared id.

## Inputs and outputs

- `PolicyDocument::new("alpha.yaml", root)` is one source name and one parsed document;
  `PolicyDocument::empty(name)` is the falsy-root case. Documents arrive already parsed as a `Value`:
  `Value::mapping([("tenant_id", Value::text("alpha"))])`, plus `Value::integer`, `Value::boolean`
  and the rest of the scalar and container forms. There is no YAML parser here.
- `build(&[PolicyDocument], fallback: &str) -> Result<PolicyIndex, Refusal>` reads every selected
  source in sorted name order and keys the index by the id each declares.
  `ids()`, `entries()`, `get(id)`, `len()`, `is_empty()` and `fallback()` read it back, and
  `findings()` reports what it noticed without refusing.
- `PolicyIndex::resolve(requested) -> Result<Resolution, Refusal>` answers from the index.
  `load(requested, strict: bool)` is the same with the strict flag as an argument: in strict mode a
  resolution that would have fallen back is `Refusal::StrictFallback` instead.

A `Resolution` carries `requested()`, `id()`, `source()`, `fallback()`, `policy()`, `document()` and
`resolved()`. A declared id gives `resolved() == true`; an id nobody declares gives the fallback with
`resolved() == false`, so a caller holding only the document can still tell that what it asked for was
unknown.

A source name is read when it is top level and ends in exactly `.yaml`. Anything else is reported as
`IgnoredSource` with `source_not_top_level` or `source_not_yaml`, because a skipped source can turn a
real policy into a fallback.

## Refusal codes

| code | rank | what it means |
|---|---|---|
| `document_not_mapping` | 0 | a non-falsy root that is not a mapping |
| `source_unnamed` | 1 | a source name is empty |
| `fallback_unnamed` | 2 | the fallback id is empty |
| `duplicate_source` | 3 | one source name was supplied twice |
| `id_missing` | 4 | a document declares no id |
| `id_empty` | 5 | a document declares an empty id |
| `id_not_text` | 6 | a document declares an id that is not text |
| `duplicate_id` | 7 | two documents declare one id |
| `no_policy_and_no_fallback` | 8 | the id is undeclared and the fallback is missing |
| `strict_fallback` | 9 | strict mode refused to fall back |

When several faults are present the lowest rank is reported, and a tie is broken by the variant's own
fields rather than by a rendered string. Findings carry their own codes, `filename_mismatch` and
`ignored_source`, and are not refusals: the index is still usable.

## Seams the caller supplies

The policy source stays with the caller. This crate takes the parsed documents, the fallback id and,
per call, the strict flag; it reads no environment variable, opens no path, keeps no cache and looks
at no clock. The `Value` tree is the caller's parser's output, so an operator who parses YAML keeps
their parser.

That is safe because nothing is remembered between calls: `build` is a function of its arguments, so
two builds over different documents cannot see each other, and no process-wide strict setting can
outlive a call. There is no default document either, so a policy nobody wrote is never the policy in
force.

## Example

This is the crate's own doctest, with the hidden `main` wrapper written out.

```rust
use policy_index_resolve::{PolicyDocument, Value, build};

fn main() -> Result<(), policy_index_resolve::Refusal> {
    let documents = vec![
        PolicyDocument::new("alpha.yaml", Value::mapping([("tenant_id", Value::text("alpha"))])),
        PolicyDocument::new("gamma.yaml", Value::mapping([("tenant_id", Value::text("gamma"))])),
    ];
    let index = build(&documents, "gamma")?;
    assert_eq!(index.ids(), ["alpha", "gamma"]);

    let hit = index.resolve("alpha")?;
    assert!(hit.resolved());
    assert_eq!(hit.source(), "alpha.yaml");

    let miss = index.load("nobody", false)?;
    assert!(!miss.resolved());
    assert_eq!(miss.requested(), "nobody");
    assert_eq!(miss.id(), "gamma");
    Ok(())
}
```
