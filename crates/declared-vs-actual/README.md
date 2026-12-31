# declared-vs-actual

A declared-versus-measured diff. A subject says what it is: these units are running, these ports are
listening. A measurement says what it is now. This crate compares the two and reports every place they
disagree, as findings that are fingerprinted so that the same finding seen again is the same entry.
The fault it exists for is not a crash but the silence: from a distance, "nothing is wrong" and
"nothing is arriving" look identical.

## Inputs and outputs

The caller supplies declarations, one observation and one instant:

- `Declarations::new(vec![Declaration::new("host-a", vec![UnitDeclaration::required("api.service")?],
  vec![ListenerDeclaration::new(8080, Some("app"))?])?])?` is the claim. `UnitDeclaration::optional`
  declares a unit that is reported but never escalated.
- `Observation::new(subject, observed: Option<&str>, evidence: Option<&str>, units, ports)?` is what a
  probe saw: `UnitMeasurement::new("api.service", Some("failed"), false)?` per unit, and the ports it
  found listening.
- `compare(&Declarations, &Observation, Window::from_secs(n), now: Timestamp) -> Result<Findings, Refusal>`.
  `Findings::rows() -> &[Finding]`, `len()`, `is_empty()`, `escalates(Threshold)`, `of_kind(Kind)`.
- `Finding::fingerprint() -> &Fingerprint` is `hex(sha256("source|subject|evidence"))`;
  `story_label()` is the first 16 hex digits behind `finding:`. A finding also carries `severity()`,
  `kind()`, `observed()`, and always `proposes() == "review"`.
- `merge(&Ledger, &Findings, now: Timestamp) -> Merge` folds findings into the ledger that came in and
  returns the rows to store: `Merge::rows() -> &[LedgerRecord]`, each with `state()` of `New`,
  `Recurring` or `Resolved`, a `count()` and a `resolved_at()`.

A check cannot come back clean on evidence that was never taken: an unmeasured unit, a missing
timestamp, an unreadable one, and an observation past its window each produce a finding of their own.
Finding order is severity, then subject, then kind, then fingerprint, so the report does not depend on
the order anything arrived in.

## Refusal codes

| code | rank | what it means |
|---|---|---|
| `malformed_subject` | 0 | a subject identifier that is empty, too long, not printable ASCII, or begins or ends with `/` |
| `duplicate_declaration` | 1 | two declarations for one subject |
| `empty_declaration` | 2 | a declaration with no units and no listeners |
| `malformed_unit` | 3 | a unit name that is not an identifier |
| `malformed_state` | 4 | a measured state word that is not an identifier |
| `malformed_process` | 5 | a process name that is not an identifier |
| `malformed_port` | 6 | port zero, which is not a port a process listens on |
| `duplicate_unit` | 7 | one unit declared twice |
| `duplicate_listener` | 8 | one port declared twice |
| `duplicate_measurement` | 9 | one unit measured twice in one collection |
| `undeclared_subject` | 10 | a collection about a subject nothing declared |
| `malformed_fingerprint` | 11 | a stored fingerprint that is not 64 lowercase hex digits |
| `malformed_record` | 12 | a stored ledger entry with a severity, kind or state code this version does not know |
| `duplicate_ledger_entry` | 13 | two ledger entries with one fingerprint |

The rank is the selection order: when one input has several faults the lowest rank is reported, and a
tie is broken by the rendered refusal. A refusal means nothing was judged, so no health statement
exists either way. Findings additionally carry a `Kind` code, one of `required-absent`,
`listener-absent`, `optional-absent`, `unmeasured`, `evidence-not-fresh`, and a measurement that is
not evidence carries a `NotEvidence` code: `unmeasured_subject`, `missing_timestamp`,
`unreadable_timestamp`, `older_than_window`, `ahead_of_instant`.

## Seams the caller supplies

No trait and no injected service: the four values the reference took from the world are arguments
here, and each is a decision the caller owns.

- The observation arrives as data, because a probe is a side effect and this crate holds decisions
  rather than sensors.
- The instant a check is judged at and the instant a resolution happens at both arrive as
  `Timestamp` values, so a decision can be replayed.
- The ledger arrives as a `Ledger` and the merged rows are returned, so persistence stays in the
  caller's transaction; the crate reads and writes no path.
- Findings are escalated by comparing `severities()` against a `Threshold` value; the process and its
  exit code stay with the caller.

That is safe because nothing is left to default: an undated measurement is not treated as dated now,
and a collection about an undeclared subject is refused rather than reported as healthy.

## Example

This is the crate's own doctest, verbatim.

```rust
use declared_vs_actual::{
    Declaration, Declarations, Ledger, ListenerDeclaration, Observation, State, Threshold,
    Timestamp, UnitDeclaration, UnitMeasurement, Window, compare, merge,
};

fn main() -> Result<(), declared_vs_actual::Refusal> {
    let declared = Declarations::new(vec![Declaration::new(
        "host-a",
        vec![UnitDeclaration::required("api.service")?],
        vec![ListenerDeclaration::new(8080, Some("app"))?],
    )?])?;

    let measured = Observation::new(
        "host-a",
        Some("2023-11-14T22:13:20Z"),
        Some("collector run"),
        vec![UnitMeasurement::new("api.service", Some("failed"), false)?],
        vec![8080],
    )?;

    // The instant the check is judged at is the caller's, never a clock.
    let now = Timestamp::from_secs(1_700_000_000);
    let findings = compare(&declared, &measured, Window::from_secs(3_600), now)?;

    assert_eq!(findings.len(), 1);
    assert!(findings.escalates(Threshold::High));

    // One finding, one entry: the first sighting is `new`.
    let merged = merge(&Ledger::empty(), &findings, now);
    assert_eq!(merged.rows().len(), 1);
    assert_eq!(merged.rows()[0].state(), State::New);
    Ok(())
}
```
