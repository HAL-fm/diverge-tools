# revision-identity

Content-derived sameness, and a transfer that conserves what it moves. Two instances of one item at
one revision are interchangeable because nothing distinguishes them, and a new revision is a different
thing. Both facts are derived from a digest rather than declared by a serial number, so two stores that
never talk agree on which instance is which. A sealed draw is the same idea over three other inputs.

## Inputs and outputs

- `item_key(item: i64, revision: i64) -> String` is the key of one item at one revision: 64 lowercase
  hex characters, the SHA-256 of a domain-tagged encoding reproduced byte for byte from the reference.
- `interchangeable((item, revision), (item, revision)) -> bool` compares two pairs by their keys, so
  equal keys mean no instance can tell the two apart.
- `draw_key(collection: &str, seed_hash: &str, version: i64) -> Result<String, Error>` names a sealed
  draw from its collection, its seed hash and the algorithm version that read the seed.
- `Holdings::new()` is an empty ledger; `.with(holder, key, balance)` sets one row. `held(holder, key)`
  reads one row (a missing row is zero), `rows()` iterates by holder then by key, and
  `total() -> Result<i64, Error>` sums every row with checked arithmetic.
- `transfer(&Holdings, from, to, key, quantity) -> Result<Applied, Error>` performs both sides in one
  call. `Applied::holdings()` is the resulting ledger, `sender()` and `receiver()` are `Balance` values
  with `holder()`, `key()`, `before()`, `after()` and `delta()`, and `quantity()` is what moved.

The invariant is the type's: `sender.before() - sender.after() == quantity == receiver.after() -
receiver.before()`, and when both sides are rows of one ledger the total across every row is unchanged.
The ledger that was passed in is read and never written.

## Refusal codes

| code | what it means |
|---|---|
| `transfer_quantity` | the requested quantity is zero or negative |
| `insufficient_holding` | the sender holds less of the key than the transfer asks for; a missing row is a zero |
| `same_holder` | the sender and the receiver are the same holder, so the call would move nothing |
| `negative_holding` | a stored row holds a negative quantity, so the ledger is corrupt |
| `quantity_overflow` | crediting the receiver, or debiting the sender, would leave the signed range |
| `total_overflow` | summing every row would leave the signed range |
| `collection_delimiter` | a draw's collection slug contains the delimiter the key joins its fields with |
| `seed_hash_delimiter` | a draw's seed hash contains that delimiter |

A refusal is checked in a stated order, so a ledger that fails several answers the same one however it
was assembled. Nothing is written when a transfer refuses, and a one-sided transfer does not exist,
because the one-sided shape destroys quantity.

## Seams the caller supplies

No trait and no injected value: the crate has no seam because it has nothing to inject. Holdings arrive
as an argument and the result is a value, so persistence is the caller's, and there is no clock, no
randomness, no environment, no socket and no file anywhere in the crate.

That is safe because identity is derived rather than assigned: a key is a digest of its inputs, so the
same inputs name the same thing on two hosts that never coordinate, and a corrupted input is refused
rather than repaired. A corrupted ledger row is representable on purpose, so the refusal can be tested
instead of the case being hidden by the type.

## Example

This is the crate's own doctest, verbatim.

```rust
use revision_identity::{Holdings, draw_key, interchangeable, item_key, transfer};

fn main() -> Result<(), revision_identity::Error> {
    // Equal keys, and only equal keys, mean two instances are interchangeable.
    assert!(interchangeable((7, 3), (7, 3)));
    assert!(!interchangeable((7, 3), (7, 4)));

    let key = item_key(7, 3);
    assert_eq!(key.len(), 64);
    assert_eq!(key, item_key(7, 3));

    // A draw is named by its collection, its seed hash and the algorithm version.
    let draw = draw_key("deck-a", "9f86d081884c7d65", 1)?;
    assert_eq!(draw.len(), 64);
    // A collection slug carrying the join delimiter has no key at all.
    let refused = draw_key("deck:a", "9f86d081884c7d65", 1).expect_err("a delimited slug");
    assert_eq!(refused.code(), "collection_delimiter");

    // A transfer debits one side and credits the other in the same call.
    let ledger = Holdings::new().with("alice", &key, 10);
    let applied = transfer(&ledger, "alice", "bob", &key, 4)?;
    assert_eq!(applied.sender().after(), 6);
    assert_eq!(applied.receiver().after(), 4);
    assert_eq!(applied.quantity(), 4);

    // Nothing is created or destroyed: the total across the ledger is unchanged.
    assert_eq!(applied.holdings().total()?, ledger.total()?);
    assert_eq!(ledger.held("alice", &key), 10, "the input was not touched");
    Ok(())
}
```
