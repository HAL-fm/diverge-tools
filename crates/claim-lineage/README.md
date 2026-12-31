# claim-lineage

Claims that supersede one another, and the lineage they form. A claim is a statement
somebody made about a subject at an instant; claims get superseded when a later claim says
something better or something different about the same subject. This crate stores claims
append-only - nothing is ever rewritten or deleted - and keeps two separate facts that one
"superseded" flag usually collapses: whether a newer claim speaks, and whether this claim was
withdrawn. A fork, where two claims both supersede the same predecessor, is reported rather
than resolved.

## Inputs and outputs

`Claims::new(MemoryStore::new())` is the surface; it is generic over the store
(`Claims<S: ClaimStore>`). Every call reads the lineage at its current revision, applies one
record, and commits conditionally:

- `record(Claim) -> Result<(), Refusal>`, `revoke(Revocation) -> Result<(), Refusal>`.
- `recorded(id) -> Result<Claim, Refusal>` for one claim exactly as it was written.
- `standing(id) -> Result<Status, Refusal>`: `superseded()` and `revoked()` are the two stored
  facts, `current()` and `valid_history()` are derived from them.
- `history(subject) -> Result<Vec<Claim>, Refusal>`, `ancestry(id) -> Result<Vec<Claim>, Refusal>`.
- `report(subject) -> Result<ForkReport, Refusal>`: the current claims plus every `Fork`, each
  naming its shared predecessor and its members.
- `resolve(subject) -> Result<Resolution, Refusal>`, which is exactly `Current(Claim)`,
  `Forked(ForkReport)` or `NoCurrent`.

`Claim::new(id, subject, statement, recorded_at)` and
`Claim::superseding(predecessor, id, subject, statement, recorded_at)` build records;
`Revocation` withdraws one with a coded reason. Instants are RFC 3339 text and are checked for
shape, never converted to a number.

## Refusal codes

| code | means |
|---|---|
| `empty_field` | a required string was empty or whitespace only |
| `invalid_token` | an identifier carried whitespace, a control character or non-ASCII, or was too long |
| `invalid_name` | a revocation reason was not a lowercase slug |
| `invalid_timestamp` | an instant was not RFC 3339 with a real date, time and offset |
| `invalid_statement` | a statement was empty, whitespace only, carried a control character, or was too long |
| `duplicate_claim` | a claim identifier the lineage already holds was recorded again |
| `unknown_predecessor` | a successor named a predecessor the lineage does not hold |
| `cross_subject_link` | a successor named a predecessor recorded against another subject |
| `cycle` | a link closed a chain back on itself; the refusal names the path |
| `unknown_claim` | a claim identifier nothing in the lineage holds was asked about or revoked |
| `unknown_subject` | a subject nothing in the lineage holds was asked about |
| `duplicate_revocation` | a claim that was already withdrawn was withdrawn again |
| `conflict` | another write landed first, so this one was not applied; reload and record again |
| `store_failure` | the store behind the lineage could not be read or written |

`Status::code()` answers the four standing names a caller logs with: `current`, `superseded`,
`revoked` and `superseded_and_revoked`.

## Seams the caller supplies

`ClaimStore` is the one seam: `load` the lineage at a revision and `save` it conditionally on
that revision. `MemoryStore` is the in-crate implementation, and a database implementation
gets compare-and-swap semantics from the revision, which is why a lost write arrives as
`conflict` instead of a silent overwrite. Instants arrive as parameters and are checked for
shape only - the crate reads no clock - and no environment, socket, filesystem or `unsafe` is
touched.

## Example

This is the crate's doctest, so it runs under `cargo test -p claim-lineage --doc`.

```rust
use claim_lineage::{Claim, Claims, MemoryStore, Resolution};

# fn main() -> Result<(), claim_lineage::Refusal> {
let claims = Claims::new(MemoryStore::new());
claims.record(Claim::new("c1", "subject-1", "the gate is open", "2026-12-26T10:00:00Z")?)?;
claims.record(Claim::superseding(
    "c1",
    "c2",
    "subject-1",
    "the gate is closed",
    "2026-12-26T11:00:00Z",
)?)?;

// The superseded claim is still recorded, and still valid history.
let superseded = claims.standing("c1")?;
assert!(superseded.superseded());
assert!(!superseded.revoked());
assert!(superseded.valid_history());
assert_eq!(claims.recorded("c1")?.statement(), "the gate is open");

// One current claim, so the subject resolves to it.
assert!(matches!(claims.resolve("subject-1")?, Resolution::Current(_)));

// A second successor of the same predecessor forks the subject, and is reported.
claims.record(Claim::superseding(
    "c1",
    "c3",
    "subject-1",
    "the gate is ajar",
    "2026-12-26T12:00:00Z",
)?)?;
let resolution = claims.resolve("subject-1")?;
assert!(matches!(resolution, Resolution::Forked(_)));
# Ok(())
# }
```
