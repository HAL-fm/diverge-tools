# proposal-record

One auditable record per proposal. A message arrives, something asks a model what to do about
it, and the model answers with calls; this crate turns that moment into a single record: when
it happened, who sent it, what was asked, which run mode was in force, the model's confidence
and reasoning as advisory fields, and every call with an outcome that can be read from the
call itself. Nothing else is here - reading the message, invoking the model, reading the clock
and writing the file stay with the caller.

## Inputs and outputs

`Record::new(&Proposal)`, which cannot fail, because each part was validated when it was built.

- `Timestamp::parse(text)` for the instant (RFC 3339 shape, bounded length), `Message::parse`
  for a raw header-and-body text or `Message::from_parts(from, subject, body)`.
- `RunMode::parse(text)`, which accepts exactly `echo-only` and `execute`.
- `ModelResult::empty()`, then `.with_call(fields)` for each call, `.with_confidence(value)`,
  `.with_reasoning(value)` and `.with_function_calls(value)`. A call's fields are the model's
  own, kept exactly.
- `Elapsed::from_seconds(f64)`, with `.zero()`, `hundredths()` and `as_decimal()`.
- `Source::parse(label)`, when the caller wants to attribute the record. There is no default.

A `Record` answers `event()` (always `tool_call`), `at()`, `from()`, `subject()`, `query()`,
`run_mode()`, `confidence()`, `reasoning()`, `calls()`, `function_calls()`, `elapsed()`,
`malformed_results()`, `outcome()` and `source()`, plus `to_value()`, `to_json()` and
`to_json_pretty()`. The two serialisations come from the same value, so a supplied source is
in both. `RecordOutcome` is `NoProposal` when there are no calls and otherwise the calls'
outcomes in call order, and each call's `CallOutcome` is `Refused`, `Executed`, `Failed` or
`Echo`, derived from its own fields. `confidence` is never consulted.

## Refusal codes

| code | means |
|---|---|
| `unknown_run_mode` | the mode is not one of `echo-only` and `execute` |
| `timestamp_not_instant` | the supplied instant does not have RFC 3339 shape |
| `timestamp_too_long` | the supplied instant is longer than the crate accepts |
| `source_empty` | a source label was supplied but is empty |
| `source_not_printable` | a source label carries a character a label may not carry |
| `elapsed_not_finite` | the elapsed time is a NaN or an infinity |
| `elapsed_negative` | the elapsed time is negative |
| `elapsed_out_of_range` | the elapsed time is larger than the crate represents |
| `results_not_array` | the model result's `results` is neither absent, null nor an array |
| `reserved_call_field` | a call already carries the reserved field the derived outcome is written to |
| `result_count_overflow` | more `results` entries arrived than a count can hold |

## Seams the caller supplies

None, in the sense of a trait or an injected service: every input is a value the caller has
already validated, and the crate holds no clock, socket, file, process, randomness or model
client. That is safe because there is nothing left to fake - a record is a pure function of
its `Proposal`, and `to_json` on the same inputs returns the same bytes. The caller owns the
seams by owning the values: it read the clock into a `Timestamp`, parsed the message into a
`Message`, chose the `RunMode` that was in force, ran the model into a `ModelResult` and timed
it into an `Elapsed`. Calls keep the model's own order, because that order is part of what the
model said.

## Example

This is the crate's doctest, so it runs under `cargo test -p proposal-record --doc`.

```rust
use proposal_record::{
    CallOutcome, Code, Elapsed, Map, Message, ModelResult, Proposal, Record, RunMode, Source,
    Timestamp, Value,
};

let at = Timestamp::parse("2026-12-30T12:00:00Z").expect("an instant");
let message = Message::from_parts(
    "diverge:participant:ada",
    "deploy the change",
    "please deploy the change",
);
let mode = RunMode::parse("execute").expect("a mode that exists");

let mut fields = Map::new();
fields.insert("tool".to_owned(), Value::from("shell"));
fields.insert("command".to_owned(), Value::from("deploy --check"));
fields.insert("executed".to_owned(), Value::from(true));
fields.insert("rc".to_owned(), Value::from(0_i64));

// The confidence is carried, and never consulted.
let model = ModelResult::empty()
    .with_call(fields)
    .expect("a call that carries no derived outcome field")
    .with_confidence(Value::from("0.9"));

let proposal = Proposal::new(
    at,
    message,
    mode,
    model,
    Elapsed::from_seconds(1.25).expect("a measured elapsed"),
)
.with_source(Source::parse("run-1").expect("a label"));
let record = Record::new(&proposal);

assert_eq!(record.event(), "tool_call");
assert_eq!(record.run_mode(), RunMode::Execute);
assert_eq!(record.query(), "please deploy the change");
assert_eq!(record.calls().len(), 1);
assert_eq!(record.calls()[0].outcome(), CallOutcome::Executed);
assert_eq!(record.outcome().outcomes().len(), 1);
assert!(record.to_json().contains("\"outcome\":\"executed\""));

// A mode that does not exist is a code, not a recorded string.
let unknown = RunMode::parse("pretend").expect_err("there is no such mode");
assert_eq!(unknown.code(), Code::UnknownRunMode);
```
