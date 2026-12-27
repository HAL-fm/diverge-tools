//! The outcome rules, including the cases where the answer is "refused" because nothing in the call
//! says otherwise, and the proof that the model's confidence cannot move any of them.

mod support;

use proposal_record::{CallOutcome, Map, ModelResult, Record, Value, call::derive_outcome};

fn outcome_of(pairs: impl IntoIterator<Item = (&'static str, Value)>) -> CallOutcome {
    derive_outcome(&support::obj(pairs))
}

#[test]
fn a_refusal_wins_over_everything_else_in_the_call() {
    // A call that carries both an execution and a refusal is a refusal: a record must never claim
    // an execution that a refusal sits beside.
    assert_eq!(
        outcome_of([
            ("executed", Value::from(true)),
            ("rc", Value::from(0)),
            ("refused", Value::from("not allowed")),
        ]),
        CallOutcome::Refused
    );
}

#[test]
fn a_refusal_that_is_present_but_empty_is_still_a_refusal() {
    // Presence decides, not truthiness: an empty refusal is a refusal, not an echo.
    assert_eq!(
        outcome_of([
            ("command", Value::from("dns-tooling check")),
            ("executed", Value::from(false)),
            ("refused", Value::from("")),
        ]),
        CallOutcome::Refused
    );
}

#[test]
fn a_refusal_that_is_null_is_absent() {
    assert_eq!(
        outcome_of([
            ("command", Value::from("dns-tooling check")),
            ("executed", Value::from(false)),
            ("refused", Value::Null),
        ]),
        CallOutcome::Echo
    );
}

#[test]
fn an_execution_without_a_readable_exit_code_is_failed() {
    // Success has to be read from the call; a missing code is not evidence of one.
    for rc in [
        None,
        Some(Value::from(1)),
        Some(Value::from(-1)),
        Some(Value::from("0")),
        Some(Value::Null),
    ] {
        let mut fields: Map = support::obj([
            ("tool", Value::from("dns_check")),
            ("executed", Value::from(true)),
        ]);
        if let Some(rc) = rc {
            fields.insert("rc".to_owned(), rc);
        }
        assert_eq!(
            derive_outcome(&fields),
            CallOutcome::Failed,
            "with rc {fields:?}"
        );
    }
}

#[test]
fn an_exit_code_of_zero_written_as_a_float_is_a_success() {
    let zero = Value::number(0.0).expect("a finite number");
    assert_eq!(
        outcome_of([("executed", Value::from(true)), ("rc", zero)]),
        CallOutcome::Executed
    );
    let three = Value::number(3.0).expect("a finite number");
    assert_eq!(
        outcome_of([("executed", Value::from(true)), ("rc", three)]),
        CallOutcome::Failed
    );
}

#[test]
fn an_executed_flag_that_is_not_true_is_not_an_execution() {
    // `executed: "true"` is a string: it is not a claim this crate reads as an execution.
    assert_eq!(
        outcome_of([
            ("command", Value::from("dns-tooling check")),
            ("executed", Value::from("true")),
        ]),
        CallOutcome::Echo
    );
    assert_eq!(
        outcome_of([
            ("executed", Value::from(true)),
            ("rc", Value::from(0)),
            ("ok", Value::from(false)),
        ]),
        CallOutcome::Executed,
        "`ok` is not read: the exit code is what the crate believes"
    );
}

#[test]
fn a_call_with_nothing_recognisable_is_refused() {
    // The reference's log falls through to "refused" for exactly this shape (lines 139-145).
    assert_eq!(derive_outcome(&Map::new()), CallOutcome::Refused);
    assert_eq!(
        outcome_of([("tool", Value::from("dns_check"))]),
        CallOutcome::Refused
    );
    assert_eq!(
        outcome_of([("executed", Value::from(false))]),
        CallOutcome::Refused
    );
    assert_eq!(
        outcome_of([("command", Value::Null), ("echo", Value::Null)]),
        CallOutcome::Refused
    );
}

#[test]
fn an_echo_is_recognised_by_its_command_even_without_its_echo_field() {
    assert_eq!(
        outcome_of([("command", Value::from("dns-tooling check"))]),
        CallOutcome::Echo
    );
    assert_eq!(
        outcome_of([("echo", Value::from("dns-tooling check"))]),
        CallOutcome::Echo
    );
}

#[test]
fn every_outcome_has_a_wire_form_that_reads_back() {
    for outcome in [
        CallOutcome::Echo,
        CallOutcome::Executed,
        CallOutcome::Failed,
        CallOutcome::Refused,
    ] {
        assert_eq!(CallOutcome::parse(outcome.as_str()), Some(outcome));
        assert_eq!(outcome.to_string(), outcome.as_str());
    }
    assert_eq!(CallOutcome::parse("ran"), None);
    assert!(CallOutcome::Executed.executed());
    assert!(CallOutcome::Failed.executed());
    assert!(!CallOutcome::Echo.executed());
    assert!(!CallOutcome::Refused.executed());
}

/// The record's document with one key taken out, so two records can be compared field by field.
fn without(record: &Record, key: &str) -> Map {
    let mut fields = record
        .to_value()
        .as_object()
        .cloned()
        .expect("an object record");
    fields.remove(key);
    fields
}

#[test]
fn confidence_changes_nothing_but_the_confidence_field() {
    let calls = vec![
        support::echo_call(),
        support::gate_refusal(),
        support::execution(0),
        support::execution(9),
    ];
    let at_zero = support::record_of(
        support::model_with(calls.clone()).with_confidence(Value::number(0.0).expect("finite")),
    );
    let at_one = support::record_of(
        support::model_with(calls).with_confidence(Value::number(1.0).expect("finite")),
    );

    assert_eq!(at_zero.outcome(), at_one.outcome());
    assert_eq!(at_zero.calls(), at_one.calls());
    assert_eq!(
        at_zero.outcome(),
        &proposal_record::RecordOutcome::Calls(vec![
            CallOutcome::Echo,
            CallOutcome::Refused,
            CallOutcome::Executed,
            CallOutcome::Failed,
        ])
    );
    assert_eq!(
        without(&at_zero, "confidence"),
        without(&at_one, "confidence"),
        "the rest of the record is untouched by the model's confidence"
    );
}

#[test]
fn a_string_confidence_moves_nothing_either() {
    let calls = vec![support::execution(0), support::execution(2)];
    let text =
        support::record_of(support::model_with(calls.clone()).with_confidence(Value::from("high")));
    let absent = support::record_of(support::model_with(calls));
    assert_eq!(text.outcome(), absent.outcome());
    assert_eq!(without(&text, "confidence"), without(&absent, "confidence"));
    assert_eq!(absent.confidence(), &Value::Null);
}

#[test]
fn the_record_outcome_is_the_calls_outcomes_in_order() {
    let record = support::record_of(support::model_with(vec![
        support::plan_refusal(),
        support::execution(0),
        support::echo_call(),
        support::execution(4),
        support::gate_refusal(),
    ]));
    let expected = vec![
        CallOutcome::Refused,
        CallOutcome::Executed,
        CallOutcome::Echo,
        CallOutcome::Failed,
        CallOutcome::Refused,
    ];
    assert_eq!(record.outcome().outcomes(), expected.as_slice());
    let derived: Vec<CallOutcome> = record.calls().iter().map(|call| call.outcome()).collect();
    assert_eq!(derived, expected);
}

#[test]
fn a_no_proposal_record_has_no_outcomes_and_an_empty_call_list() {
    let record = support::record_of(ModelResult::empty());
    assert_eq!(record.outcome().outcomes(), &[]);
    assert!(record.outcome().is_no_proposal());
    assert!(record.calls().is_empty());
}
