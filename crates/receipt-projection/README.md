# receipt-projection

The records of a plan/apply cycle, shaped and checked. A `Subject` carries its desired and observed
state and its authority block; a `Receipt` records one outcome, appended and never rewritten; an
`Activity` carries the plan as an `Offer`, the applied receipt as an `Accept`, and a failed apply as
a `Reject`. Every record is checked against its contract before it is returned, without a schema
engine and without reading anything.

## Inputs and outputs

`Projector::new(Profile, Deployment)` returns a projector. From it: `subject_id(kind, name)`,
`authority(holder, scope)`, `config_subject(&SubjectSpec)` returning a `Subject`, `receipt(&Outcome,
at, actor, activity_ref)` returning a `Receipt`, `attach(&Subject, &Receipt)` returning a new
`Subject`, `offer`, `accept` and `reject` returning `Activity`, and `apply_outcome` mapping an apply
outcome to the activity it must produce. Records render through `to_value()` and `to_json()` with
sorted keys.

## Refusal codes

Every `Refusal` carries a `Code` with a stable string form:

| code | meaning |
|---|---|
| `kind_not_representable` | a subject kind cannot appear in an identifier |
| `name_not_representable` | a subject name cannot appear in an identifier, and escaping cannot make it |
| `naming_incomplete` | the profile or the deployment is missing a name the records are built from |
| `naming_not_shaped` | a name is not shaped for the field it fills |
| `failure_without_error` | a failed outcome carries no error message, so no rejection could be emitted |
| `dry_run_is_not_an_apply` | a successful dry run was asked for an apply activity; a plan is carried by an offer |
| `receipt_missing` | a successful apply was asked for an acceptance with no receipt to carry |
| `contract_violation` | a record does not satisfy its contract; the refusal lists every violation by path |

## Seams the caller supplies

The `Profile` holds the identifier root and its second index, the platform table, the dialect
reference, the grant label, the source scheme and authority, the actor base and the context
extension, all with neutral defaults. The `Deployment` names the realm, the mount and the source.
The clock, the identifiers, the payloads and the actor are all caller arguments: `at`,
`observedAt` and `published` arrive as strings, and `Profile::activity_id` and
`Profile::receipt_ref` render shapes from a token the caller minted. Reconciliation counts, the
outcome and the error are what the caller measured, and publishing the `Activity` is the caller's
step.

## Example

```rust
use receipt_projection::{Deployment, Outcome, Profile, Projector, SubjectSpec, Value};

fn main() -> Result<(), receipt_projection::Refusal> {
    let projector = Projector::new(
        Profile::neutral(),
        Deployment::new("ops", "grants/ops", "inventory-a"),
    )?;

    let subject = projector.config_subject(&SubjectSpec::new(
        "device",
        "host-a",
        Value::object([("enabled", Value::Bool(true))]),
    ))?;
    assert_eq!(subject.id, "urn:diverge:fleet:device:host-a");
    assert!(subject.receipts.is_empty());

    // The outcome, the instant, the actor and the reference are all the caller's.
    let outcome = Outcome::planned("t-1");
    let receipt = projector.receipt(
        &outcome,
        "2026-12-26T10:00:00Z",
        &projector.actor(),
        &projector.profile().receipt_ref("tok-1"),
    )?;

    let attached = projector.attach(&subject, &receipt)?;
    assert_eq!(attached.receipts.len(), 1);
    assert!(subject.receipts.is_empty(), "the caller's subject is untouched");
    Ok(())
}
```
