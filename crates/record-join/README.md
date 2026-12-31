# record-join

Three record dialects, one view per subject, and an explicit hole where a section is missing.
A subject is described by several systems that never agreed on a shape: one says where it
sits, one says whether it may proceed, one says why it exists. Each names the subject by the
same identifier and almost nothing else agrees. This crate joins them by that identifier and
normalises the three vocabularies into one view. It is read-only, writes nothing, and owns no
clock.

## Inputs and outputs

`Projection::read(&impl RecordSources, &Rules, as_of) -> Result<Projection, Error>`:

- `as_of` is RFC 3339 text and is checked before any source is read.
- `MemoryRecords::new()` with `insert_placement`, `insert_readiness` and `insert_purpose` is the
  in-crate source; each insert refuses a duplicate record identifier.
- A `Projection` answers `as_of()`, `subjects()`, `view(subject)`, `unattributed()`,
  `subject_count()`, `incomplete_count()`, `unresolved_count()`, `is_empty()` and `render()`.
- A `SubjectView` holds `subject` plus three `Section`s: `placement`, `readiness` and
  `purpose`. It also answers `unresolved()`, `unresolved_count()`, `is_complete()` and
  `readiness_state()`.

A `Section<T>` is either `Resolved(T)` or `Unresolved(Unresolved)`, and there is no variant
that stands in for both: `value()`, `is_resolved()`, `unresolved()` and `reason()`. A subject
with no readiness record is not a subject that is not ready, and this is the type that keeps
the two apart. Records the naming profile cannot attribute are listed in `unattributed()` with
the refusal that stopped them rather than being dropped.

## Refusal codes

| code | means |
|---|---|
| `missing_field` | a required field was absent, empty or whitespace |
| `invalid_identifier` | a token is not an identifier of the role it was used as; the naming layer's detail is carried |
| `undeclared_role` | the profile does not declare the role a record or a subject identifier carries |
| `unknown_word` | a dialect's word is outside the vocabulary this crate maps, such as a placement state |
| `invalid_timestamp` | a timestamp is not RFC 3339, or names an instant that does not exist |
| `malformed` | a field is shaped in a way the dialect's own contract does not allow |
| `duplicate_record` | a source already holds a record under this identifier |
| `source_failure` | a source could not be read |

A section that has no value carries a `Reason` with its own code:

| code | means |
|---|---|
| `absent` | no record in that dialect names this subject |
| `ambiguous` | more than one record does, and the projection will not choose between them |
| `unreadable` | a record names this subject and could not be normalised; the refusal is kept |

## Seams the caller supplies

- `PlacementSource`, `ReadinessSource` and `PurposeSource`, gathered as `RecordSources`. A
  deployment implements them over whatever it stores; `MemoryRecords` is the in-crate adapter.
- `Rules`, which holds a naming `Profile` and the registry derived from it. Every identifier is
  classified through it, so a deployment with its own vocabulary supplies its own profile
  (`Rules::for_estate(root)` names a root) and needs no code change.
- The instant: `Projection::read` takes `as_of`, and nothing here converts an instant into a
  number, so ordering two instants - a calendar conversion and a leap-second policy - stays the
  deployment's decision.

## Example

This is the crate's doctest, so it runs under `cargo test -p record-join --doc`.

```rust
use record_join::{MemoryRecords, PlacementRecord, Projection, ReadinessRecord, Rules};

const ADA: &str = "urn:diverge:chat:person:ada";

let rules = Rules::for_estate("diverge").expect("the default profile for this root");
let mut records = MemoryRecords::new();
records
    .insert_placement(PlacementRecord::new(
        "diverge:subject.placement:ada-1",
        ADA,
        "workshop",
        "seated",
        "2026-12-30T09:00:00Z",
    ))
    .expect("a placement record under the profile's role");
records
    .insert_readiness(ReadinessRecord::new(
        "diverge:subject.readiness:ada-1",
        ADA,
        "ready",
        "2026-12-30T10:00:00Z",
        "hygiene, lighting",
    ))
    .expect("a readiness record under the profile's role");

let projection = Projection::read(&records, &rules, "2026-12-30T12:00:00Z").expect("a projection");
let view = projection.view(ADA).expect("the subject is joined");

assert!(view.placement.is_resolved());
assert_eq!(
    view.readiness_state(),
    Some(record_join::ReadinessState::Ready)
);
// No purpose record names this subject, and a hole is not a default.
assert!(view.purpose.value().is_none());
assert_eq!(view.purpose.reason().expect("a reason").code(), "absent");
assert_eq!(view.unresolved_count(), 1);
assert!(!view.is_complete());
assert!(projection.unattributed().is_empty());
```
