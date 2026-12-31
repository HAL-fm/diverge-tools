# revocation-set

A revocation lookup, answered by a fast view and confirmed by the authority behind it. A revocation
set names the identifiers that must not be acted on: a credential that was withdrawn, a grant taken
back, a key that leaked. Looking one up has exactly two answers worth having, and a great many
arrangements of words that look like answers and are not. The asymmetry is the crate: a cache that
says "revoked" is believed, because refusing on the strength of a fast view fails closed, and every
other thing a cache can do - including claiming a clearance - is a reason to ask somebody who knows.
A clearance can only be produced by the durable source, in one place, from one answer.

## Inputs and outputs

- `Identifier::parse(text) -> Result<Identifier, Refusal>` accepts a non-empty token of at most
  `MAX_IDENTIFIER_LEN` (255) bytes made only of printable ASCII (0x21 to 0x7e), and refuses one that
  begins or ends with `/`.
- `RevocationSet::new(cache, source)` takes the two seams by value; `cache()` and `source()` borrow
  them back.
- `RevocationSet::lookup(&Identifier) -> Result<Verdict, Refusal>`.
- `Verdict::Revoked(&Revocation)` or `Verdict::Clear(&Clearance)`, with `is_revoked()`,
  `revocation()`, `clearance()` and `evidence() -> Evidence`. A `Revocation` carries the reason that
  produced it; a `Clearance` carries the source's revision, so a caller holding one for an audit can
  say which revision it was cleared against.
- `Evidence` is `Cache` or `Source`, so a decision can be read afterwards without reconstructing the
  call.

## Refusal codes

`Refusal::code()` - the two ways a lookup establishes nothing. A refusal is neither a clearance nor a
revocation, so a caller has no permission to act on it.

| code | means |
|---|---|
| `malformed_identifier` | The identifier was not an identifier; refused before either seam is asked. |
| `source_failed` | The durable source could not answer, so nothing could be established. |

The types the two seams answer with carry stable names of their own, which is what a log line holds.

`Cached::code()` - what the fast view said.

| code | means |
|---|---|
| `revoked` | The view holds a revocation; believed, and the source is not consulted. |
| `not_revoked` | The view holds none - an opinion, which sends the lookup to the source. |
| `unsupported` | The view cannot speak to this identifier at all. |

`CacheNote::code()` - what the cache had contributed when the fallback also failed: `cache_claimed_not_revoked`,
`cache_unsupported`, `cache_failed`.

`SourceAnswer::code()` - what the authority said: `revoked` or `not_revoked`.

## Seams the caller supplies

- `RevocationCache` - one read, `lookup(&Identifier) -> Result<Cached, CacheError>`. It is asked about
  an identifier it was handed, never about raw text, and it owes one honest answer: `Unsupported` or
  an error when it cannot speak to that identifier, and never a clearance in place of a read it could
  not perform.
- `RevocationSource` - the durable authority, `lookup(&Identifier) -> Result<SourceAnswer,
  SourceError>`. It is slower, it can fail too, and it is the only thing whose answer is presented as
  final. A source that cannot be read must not answer "not revoked" to cover an outage.

There is no clock, file, socket or environment in the crate: nothing expires and nothing is decided
by when it ran, and both stores are the caller's implementations passed in.

## Example

```rust
use revocation_set::{
    CacheError, Cached, Identifier, RevocationCache, RevocationSet, RevocationSource,
    SourceAnswer, SourceError, Verdict,
};

/// The fast view. Note that it can return an opinion and cannot return a clearance.
struct Table;

impl RevocationCache for Table {
    fn lookup(&self, identifier: &Identifier) -> Result<Cached, CacheError> {
        if identifier.as_str() == "key-9" {
            return Ok(Cached::Revoked {
                reason: "leaked".to_owned(),
            });
        }
        Ok(Cached::NotRevoked)
    }
}

/// The authority. Its word is the one that counts.
struct List;

impl RevocationSource for List {
    fn lookup(&self, identifier: &Identifier) -> Result<SourceAnswer, SourceError> {
        if identifier.as_str() == "key-1" {
            return Ok(SourceAnswer::Revoked {
                reason: "withdrawn".to_owned(),
            });
        }
        Ok(SourceAnswer::NotRevoked {
            revision: "rev-7".to_owned(),
        })
    }
}

let set = RevocationSet::new(Table, List);
let key_1 = Identifier::parse("key-1").expect("an identifier");
let key_2 = Identifier::parse("key-2").expect("an identifier");
let key_9 = Identifier::parse("key-9").expect("an identifier");

// The cache had nothing; the authority had it.
match set.lookup(&key_1) {
    Ok(Verdict::Revoked(revocation)) => assert_eq!(revocation.reason(), "withdrawn"),
    other => panic!("expected a revocation from the source: {other:?}"),
}
// The cache claimed a clearance; the authority confirmed it, and only the authority can.
match set.lookup(&key_2) {
    Ok(Verdict::Clear(clearance)) => assert_eq!(clearance.revision(), "rev-7"),
    other => panic!("expected a clearance from the source: {other:?}"),
}
// The cache said revoked, and was believed without the source being asked.
assert!(matches!(set.lookup(&key_9), Ok(Verdict::Revoked(_))));
```
