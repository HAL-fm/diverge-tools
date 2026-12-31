# criterion-eval

Version-bearing evaluation standards. A criterion says what must hold, an evaluation says whether it
did, and a receipt says which revision judged. The version travels inside the identifier
(`diverge:criterion:<slug>@v<digits>`) and may also be declared as a field; the two must agree, so a
judgement made in March still reads as the standard that was in force in March.

## Inputs and outputs

`Rules::new(Profile)` builds the vocabulary a deployment judges with, and `Rules::mint(slug,
Version::of(n))` turns a human slug into a `Reference`. A `Criterion::new(&Rules, Reference,
Option<u32>, checks, FailureAction)` validates what it built. `Evaluation::evaluate(&Rules,
&Criterion, &dyn Observations)` returns an `Evaluation` (one `CheckOutcome` per check, a `Verdict`,
and the declared action only when violated). `Library::judge(token, evaluated_at, evaluator,
&readings)` returns a `Judged` holding the `Evaluation` and a `Receipt` that cites the id, the exact
version, the criterion digest and the evaluation digest.

## Refusal codes

| code | meaning |
|---|---|
| `missing_field` | a required field (schema, id, check name, schema tag, evaluator) is absent or blank |
| `schema_violation` | a document is not the shape this crate reads, or names another deployment's schema tag |
| `invalid_criterion` | a token is not a version-bearing criterion reference, or the version marker is malformed |
| `version_conflict` | the declared `version` disagrees with the version the identifier carries |
| `no_checks` | a criterion declares no checks, so it is satisfied by everything |
| `duplicate_check` | one criterion names two checks the same |
| `malformed_value` | a value cannot be canonicalised (a float anywhere), so nothing carrying it can be cited |
| `missing_observation` | a check compares an attribute the readings do not carry |
| `unknown_expectation` | an expectation is not one this crate implements |
| `unknown_failure_action` | a failure action is not `deny`, `escalate` or `flag` |
| `unknown_criterion` | the library holds no criterion at that exact version |
| `revision_conflict` | the same id and version was published twice with different bytes |
| `invalid_timestamp` | an instant is not RFC 3339, or names an instant that does not exist |
| `undeclared_role` | the naming profile does not declare the `criterion` role |

## Seams the caller supplies

- `Rules` wraps a `naming_profile::Profile`, so identifiers are classified by the naming layer and
  never by a pattern written here. A role the profile does not declare is a refusal.
- `Observations` is where readings come from; `Observed` is the in-memory implementation. Evaluation
  reads nothing on its own.
- `Criteria` is where revisions come from; `Library` is the in-memory implementation, keyed by id and
  version.
- Instants and the evaluator identity arrive as arguments. The crate declares a failure action and
  never performs it: denying, escalating or flagging is a side effect and belongs to the caller.

## Example

```rust
use canonical_json::Value;
use criterion_eval::{
    Check, Criterion, Expectation, FailureAction, Library, Observed, Rules, Verdict, Version,
};
use naming_profile::Profile;

fn main() -> Result<(), criterion_eval::Error> {
    let rules = Rules::new(Profile::default_profile())?;
    let reference = rules.mint("latency ceiling", Version::of(1)?)?;
    let criterion = Criterion::new(
        &rules,
        reference,
        Some(1),
        [Check::new("latency_ms", Expectation::AtMost(250))],
        FailureAction::Deny,
    )?;

    let mut library = Library::new(rules);
    library.publish(criterion)?;

    let readings = Observed::new().with("latency_ms", Value::Integer(120));
    let judged = library.judge(
        "diverge:criterion:latency-ceiling@v1",
        "2026-12-26T10:00:00Z",
        "diverge:participant:ana",
        &readings,
    )?;
    assert_eq!(judged.evaluation.verdict, Verdict::Satisfied);
    assert_eq!(judged.receipt.cites(), "diverge:criterion:latency-ceiling@v1");
    Ok(())
}
```
