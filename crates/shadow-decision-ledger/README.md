# shadow-decision-ledger

The line a shadow run leaves behind, and what it is allowed to say. A shadow run is a rule that
decided without acting; the record it leaves is the evidence thresholds are calibrated from later,
so the format is deliberately boring and everything interesting about it is a restriction.

## Inputs and outputs

`LedgerLine::build(&Decision, &RuleOutcome, &Envelope) -> Result<LedgerLine, Refusal>` is the one
function that produces a line.

- `Decision { verdict, reason_code, answers, thresholds, usage, .. }`. `Verdict` is `Act { action }`
  (`Verdict::act("label")?`), `Withhold` (`Verdict::withhold()`) or `Unavailable`
  (`Verdict::unavailable()`).
- `RuleOutcome::from_dispatched(["triggered_remediation_restart"])?` - the destinations the router
  actually reached. A destination whose name carries `REMEDIATION_ACTION_PREFIX` is an action, so an
  outcome cannot claim to have acted while having dispatched nothing.
- `Envelope::new(Timestamp::parse("2026-12-26T00:00:00Z")?, Token::parse("tenant-a")?)`, with
  `with_organization`, `with_container` and `with_archive(Archive::resolve(Some("prefix/"), None)?)`.

`LedgerLine` answers `agreement() -> Agreement` (`Agree`, `Disagree(Disagreement)` or `Unknown`),
`field(Field) -> Option<&Value>`, `fields()` for every slot in `Field::ALL` order, and `Display`,
which is the rendered line. `Field::ALL` is the thirty-one fields a line carries, in the order it
carries them; an absent field renders `null` so two lines from one deployment have the same shape.

`Agreement` compares the gate's verdict with the outcome the router reported, as a required
argument. A rule that acted when the gate would have withheld is `Disagree(GateWithholds)`, and a
gate that produced no verdict is `Unknown` rather than booked as a disagreement.

## Refusal codes

| code | what it means |
|---|---|
| `malformed_value` | a token, text, timestamp, prefix, action label, confidence or threshold value is not the shape its slot requires |
| `duplicate_entry` | two answers name one question, or two thresholds name one threshold |
| `line_over_bound` | the rendered line would pass `MAX_LINE_CHARS` |

A refusal is never a line with something missing from it, and a value is never written
approximately: a confidence of `1.4` is refused rather than clamped, and a threshold of `NaN` never
becomes a threshold.

## Seams the caller supplies

- The `Envelope` - the instant, the tenant, the container and where the line is filed. The crate
  asks no clock and opens no sink: `Archive::resolve` decides a prefix and an `ArchiveSource`, and
  the caller writes the rendered bytes wherever its deployment requires.
- `Decision` and `RuleOutcome` - the gate's view and the router's outcome, both required arguments,
  so agreement is never re-derived from the decision against itself.
- `Text` and its bounded forms (`MAX_TEXT_LEN`, `MAX_TOKEN_LEN`, `MAX_PREFIX_LEN`) - reasoning
  appears only as bounded prose the gate wrote about itself, plus a `reason_detail_ref` pointer to
  whatever the caller keeps elsewhere.

There is no field for a message, a payload or a body, so there is no slot a raw event could be
passed in as.

## Example

```rust
use shadow_decision_ledger::{
    Agreement, Archive, Decision, Disagreement, Envelope, LedgerLine, Refusal, RuleOutcome,
    Timestamp, Token, Verdict,
};
fn main() -> Result<(), Refusal> {
// The rule that ran restarted the service; the gate would have withheld.
let rule = RuleOutcome::from_dispatched(["triggered_remediation_restart"])?;
let decision = Decision {
    verdict: Verdict::withhold(),
    reason_code: Some(Token::parse("restart_discards_state")?),
    ..Decision::default()
};
let envelope = Envelope::new(
    Timestamp::parse("2026-12-26T00:00:00Z")?,
    Token::parse("tenant-a")?,
)
.with_archive(Archive::resolve(Some("bucket-a/shadow/"), None)?);

let line = LedgerLine::build(&decision, &rule, &envelope)?;
assert_eq!(line.agreement(), Agreement::Disagree(Disagreement::GateWithholds));
assert!(line.to_string().contains("\"agreement\":false"));
Ok(())
}
```
