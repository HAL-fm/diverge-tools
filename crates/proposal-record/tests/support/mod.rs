//! Fixtures shared by the integration tests.
//!
//! Every call shape here is the reference's, field for field: the four shapes the executor and the
//! caller build (`Executor.run`, lines 76-106; the plan refusal at lines 80-82; the gate refusal at
//! lines 84-91; the execution at lines 99-106) plus the two refusals the runner raises (lines
//! 94-97). Names are neutral (`dns_check`, `example.com`) so the fixture says nothing about an
//! estate.

#![allow(dead_code)]

use proposal_record::{
    Call, Elapsed, Message, ModelResult, Proposal, Record, RunMode, Source, Timestamp, Value,
};

/// A fixed instant, so no test depends on a clock.
pub const AT: &str = "2026-01-02T03:04:05.678901Z";

/// The message the parse vectors use when the test is about the record rather than the parse.
pub const RAW: &str = "From: sender@example.com\nSubject: hello\n\nplease check the authority";

pub fn timestamp() -> Timestamp {
    Timestamp::parse(AT).expect("the fixed instant")
}

pub fn message() -> Message {
    Message::parse(RAW)
}

pub fn source() -> Source {
    Source::parse("proposal-recorder").expect("a printable label")
}

pub fn elapsed(hundredths: i64) -> Elapsed {
    let seconds = f64::from(i32::try_from(hundredths).expect("a small duration")) / 100.0;
    Elapsed::from_seconds(seconds).expect("a non-negative duration")
}

/// A proposal in echo-only mode with `model`, at the fixed instant, with no source.
pub fn proposal(model: ModelResult) -> Proposal {
    Proposal::new(
        timestamp(),
        message(),
        RunMode::EchoOnly,
        model,
        elapsed(13),
    )
}

pub fn record_of(model: ModelResult) -> Record {
    Record::new(&proposal(model))
}

/// An object from pairs.
pub fn obj(pairs: impl IntoIterator<Item = (&'static str, Value)>) -> proposal_record::Map {
    pairs
        .into_iter()
        .map(|(key, value)| (key.to_owned(), value))
        .collect()
}

/// An object value from pairs, for a field that holds an object.
pub fn objv(pairs: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Object(obj(pairs))
}

/// `{tool, command, mode, executed: false, echo}` -- what echo-only mode returns (`Executor.run`,
/// line 82).
pub fn echo_call() -> proposal_record::Map {
    obj([
        ("tool", Value::from("dns_check")),
        (
            "command",
            Value::from("dns-tooling check --host ns1.example.com"),
        ),
        ("mode", Value::from("echo-only")),
        ("executed", Value::from(false)),
        (
            "echo",
            Value::from("dns-tooling check --host ns1.example.com"),
        ),
    ])
}

/// `{tool, command, mode, executed: false, refused}` -- what the gate returns for a tool it will not
/// run (`Executor.run`, lines 85-90).
pub fn gate_refusal() -> proposal_record::Map {
    obj([
        ("tool", Value::from("dns_apply")),
        (
            "command",
            Value::from("dns-tooling apply --host ns2.example.com"),
        ),
        ("mode", Value::from("echo-only")),
        ("executed", Value::from(false)),
        (
            "refused",
            Value::from("dns_apply is not in the allowed list (dns_check)"),
        ),
    ])
}

/// `{tool, command, mode, executed: true, rc, ok, stdout, stderr}` -- what a run returns (`Executor
/// .run`, lines 99-106).
pub fn execution(rc: i64) -> proposal_record::Map {
    obj([
        ("tool", Value::from("dns_check")),
        (
            "command",
            Value::from("dns-tooling check --host ns1.example.com"),
        ),
        ("mode", Value::from("execute")),
        ("executed", Value::from(true)),
        ("rc", Value::from(rc)),
        ("ok", Value::from(rc == 0)),
        ("stdout", Value::from("ns1.example.com: consistent\n")),
        ("stderr", Value::from("")),
    ])
}

/// `{tool, executed: false, refused}` with no command -- the plan refusal (`make_caller`, lines
/// 80-82).
pub fn plan_refusal() -> proposal_record::Map {
    obj([
        ("tool", Value::from("dns_apply")),
        ("executed", Value::from(false)),
        ("refused", Value::from("host is not in the declared set")),
    ])
}

/// `{tool, command, mode, executed: false, refused}` where the refusal came from the runner (`Executor
/// .run`, lines 94-97): a missing binary.
pub fn command_not_found() -> proposal_record::Map {
    obj([
        ("tool", Value::from("dns_check")),
        (
            "command",
            Value::from("dns-tooling check --host ns1.example.com"),
        ),
        ("mode", Value::from("execute")),
        ("executed", Value::from(false)),
        ("refused", Value::from("command not found: dns-tooling")),
    ])
}

/// The same shape, for a timeout (`Executor.run`, lines 96-97).
pub fn timed_out() -> proposal_record::Map {
    obj([
        ("tool", Value::from("dns_check")),
        (
            "command",
            Value::from("dns-tooling check --host ns1.example.com"),
        ),
        ("mode", Value::from("execute")),
        ("executed", Value::from(false)),
        ("refused", Value::from("timed out after 120s")),
    ])
}

/// A model answer carrying `calls`, in order.
pub fn model_with(calls: Vec<proposal_record::Map>) -> ModelResult {
    let mut model = ModelResult::empty();
    for call in calls {
        model = model
            .with_call(call)
            .expect("a call without a reserved field");
    }
    model
}

/// The call at `index`, with its derived outcome.
pub fn call(record: &Record, index: usize) -> &Call {
    record.calls().get(index).expect("a call at that index")
}

/// The serialised outcome of the call at `index`, read from the call as it is published.
pub fn call_outcome(record: &Record, index: usize) -> String {
    let published = call(record, index).to_value();
    published
        .as_object()
        .and_then(|fields| fields.get("outcome"))
        .and_then(Value::as_str)
        .expect("a derived outcome in the published call")
        .to_owned()
}
