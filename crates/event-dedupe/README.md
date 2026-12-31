# event-dedupe

A redelivery ledger for verified events: exactly one claim per event identifier is answered `First`,
and every later claim for that identifier is answered `Duplicate`. Nothing here verifies anything -
the caller verifies, this crate remembers - which is why it has no dependencies and no opinion about
what an identifier looks like beyond it being non-empty.

## Inputs and outputs

`Claims::new(MemoryLedger::new(Bound::new(1024)?))` builds the surface, and
`claim(&str) -> Result<Outcome, Refusal>` is what a consumer asks.

`Outcome` is `First(ClaimTicket)` or `Duplicate(AlreadyClaimed)`. A caller has to match to get a
ticket, so "did I win?" is a question the compiler asks.

- `ClaimTicket::event_id()`, `at() -> Sequence`, `evicted() -> Option<&str>` - the identifier this
  claim forgot in order to make room.
- `AlreadyClaimed::event_id()`, `first() -> Sequence`, `remaining() -> u64` - how many further
  distinct claims will still be caught before this identifier is forgotten.

`Bound` has no default and refuses zero. `Claims::remembered()` and `EventLedger::bound()` report
the window, which is counted in claims rather than in seconds.

An identifier that was evicted and one that was never seen answer the same way (`First`), because
remembering the forgetting would take memory with no bound, which is the thing the bound exists to
prevent.

## Refusal codes

| code | what it means |
|---|---|
| `empty_identifier` | the identifier was empty or whitespace only |
| `zero_capacity` | a ledger bound of zero, which would remember nothing |
| `store_failure` | the store behind the ledger could not be read or written |

A refusal is not a duplicate. `Outcome::Duplicate` is a normal answer to a redelivery; a refusal
means the ledger could not say anything about this identifier at all, so the caller has no
permission to act either.

## Seams the caller supplies

`EventLedger` is the store: one atomic `record(&str) -> Result<Recorded, LedgerError>`, plus
`bound()` and `remembered()`. A durable store owes a unique constraint or a transaction where
`MemoryLedger` holds a mutex, so a test exercises the contract rather than a simplified version of
it. There is no clock: order is the ledger's own `Sequence`, and a duplicate does not move its
identifier, so a caller can compute the retention window without knowing the time.

## Example

```rust
use event_dedupe::{Bound, Claims, MemoryLedger, Outcome};

let claims = Claims::new(MemoryLedger::new(Bound::new(1024).expect("a usable bound")));

let first = claims.claim("evt-1").expect("a claim");
let second = claims.claim("evt-1").expect("a claim");

assert!(matches!(first, Outcome::First(_)));
assert!(matches!(second, Outcome::Duplicate(_)));
```
