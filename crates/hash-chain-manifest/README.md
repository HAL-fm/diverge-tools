# hash-chain-manifest

A read-only projection of an entry set, sealed into one SHA-256 chain. An entry is a urn and a body;
the entries are sorted by urn and hashed in that order, each row over the one before it, so the head
depends on what the set contains and not on the order a caller added it. Two projections of the same
content have the same head and two that differ anywhere have different heads, which is what lets a
re-projection answer "unchanged" by comparing one hash instead of re-reading everything. Nothing here
writes anywhere, and the whole walk over an untrusted document refuses rather than panics.

## Inputs and outputs

- `Manifest::new(domain, source)` starts an empty projection; `with_schema(id)` overrides the schema
  identifier, which defaults to `DEFAULT_SCHEMA`.
- `Manifest::add(urn, Value) -> Result<(), Error>` adds one entry. `len()`, `is_empty()`, `domain()`,
  `source()`, `schema()`.
- `rows() -> Result<Vec<Row>, Error>` and `head() -> Result<String, Error>` are the sealed chain.
  `Row` carries `urn`, `body`, `prev_hash` and `hash`, and `row.to_value()` is its JSON form.
- `document() -> Result<Value, Error>` is the whole document: `manifest`, `domain`, `source`,
  `entries`, `count` and `head`. `to_bytes()` is that document in the crate's own canonical form.
- `differs_from(&Value) -> Result<Vec<String>, Error>` names the urns whose entry hash moved against a
  previously seen document, plus the ones that document held and this one does not.
- `verify(&Value) -> Result<Vec<Break>, Error>` walks from `GENESIS` and returns every break; each
  `Break` has `kind()`, `urn()` and `reported()`.
- `entry_hash(prev_hash, &Value) -> Result<String, Error>` is the link itself,
  `hex(sha256(prev_hash_text || canonical({urn, body})))`, and `head_of(&Value) -> Option<&str>` reads
  a head out of a document.

## Refusal codes

`Error::code()` - a document or a value the crate cannot read or seal.

| code | means |
|---|---|
| `float_refused` | A float was present in a value about to be hashed or written. |
| `not_an_integer` | Text offered as an integer was not JSON's integer form. |
| `too_deep` | A value nests deeper than `MAX_DEPTH` (128). |
| `duplicate_urn` | The same urn was added to one manifest twice. |
| `prev_hash_not_hex` | A previous hash was not 64 lowercase hex characters. |
| `document_not_an_object` | The document handed to `verify` or `differs_from` is not an object. |
| `entries_missing` | The document has no `entries` field. |
| `entries_not_an_array` | `entries` is present and is not an array. |
| `entry_not_an_object` | An entry is not an object. |
| `urn_not_a_string` | An entry's `urn` is present and is not a string. |
| `urn_missing` | A row in a previously seen document has no `urn`, so a diff cannot name it. |

`Break::kind().code()` - findings from a walk. A break is a value, not a panic, and the variants are
kept apart because "the link is missing" and "the link points somewhere else" are different faults.

| code | means |
|---|---|
| `link` | `prev_hash` is present and is not the running hash. |
| `missing_link` | `prev_hash` is absent or null, so there is no link to check. |
| `hash` | The hash recomputed from the row is not the `hash` the row claims. |
| `order` | Entries are not in strictly ascending urn order. |
| `duplicate` | Two entries share one urn. |
| `count` | `count` is absent, not an integer, or not the number of entries. |
| `missing_head` | `head` is absent, null, empty or not text. |
| `head` | `head` is text and is not the hash the walk ended on. |

## Seams the caller supplies

None, and that is safe because there is nothing to inject: no clock, no randomness, no environment,
no socket, no file. Entries arrive as arguments, a document arrives as a value, the domain, source
and schema identifier arrive as strings, and the value type is the crate's own `Value`, because the
reference's canonical form keeps floats, non-ASCII names, offset timestamps and undeclared fields
where the workspace's signed-bytes rule would refuse them.

One thing a caller must supply that the crate cannot: the head it already holds. A chain commits to
its last hash, so a document whose tail and count were rewritten to agree verifies clean. Compare
the head against the one you remember.

## Example

```rust
use hash_chain_manifest::{Manifest, Value, verify};

let mut manifest = Manifest::new("ledger", "book");
manifest
    .add("ledger:item/b", Value::text("second"))
    .expect("a urn no entry holds yet");
manifest
    .add("ledger:item/a", Value::text("first"))
    .expect("a urn no entry holds yet");
let head = manifest.head().expect("a head");

// The same entries added in another order are the same projection.
let mut reordered = Manifest::new("ledger", "book");
reordered
    .add("ledger:item/a", Value::text("first"))
    .expect("a urn no entry holds yet");
reordered
    .add("ledger:item/b", Value::text("second"))
    .expect("a urn no entry holds yet");
assert_eq!(reordered.head().expect("a head"), head);

// Verification walks from genesis and names every break it finds.
let document = manifest.document().expect("a document");
assert!(verify(&document).expect("a walk over a document").is_empty());

// One changed body moves the head, so two projections compare by one hash.
let mut changed = Manifest::new("ledger", "book");
changed
    .add("ledger:item/a", Value::text("first"))
    .expect("a urn no entry holds yet");
changed
    .add("ledger:item/b", Value::text("changed"))
    .expect("a urn no entry holds yet");
assert_ne!(changed.head().expect("a head"), head);
```
