//! One test per gotcha, written as the behaviour the fix promises, plus purity and determinism.
//!
//! The RED case for this story is [`one_record_serves_both_the_file_and_the_log`]: with `source`
//! dropped from the returned record, that test is the one that fails.

mod support;

use proposal_record::{Call, Code, ModelResult, Proposal, Record, RunMode, Source, Value};

fn json_of(record: &Record) -> String {
    record.to_json()
}

// --- gotcha 1: one record, two layouts --------------------------------------------------------

#[test]
fn one_record_serves_both_the_file_and_the_log() {
    // The reference writes the file at lines 134-136 and only then calls `emit`, which adds
    // `source` (lines 51-53): the file has no source and the log line does. Here the same record is
    // rendered twice, so a supplied source is in both.
    let record = Record::new(
        &support::proposal(support::model_with(vec![support::echo_call()]))
            .with_source(support::source()),
    );
    let log = record.to_json();
    let file = record.to_json_pretty();

    assert!(
        log.contains("\"source\":\"proposal-recorder\""),
        "the log line carries the source: {log}"
    );
    assert!(
        file.contains("\"source\": \"proposal-recorder\""),
        "and so does the file the caller writes: {file}"
    );
    for key in [
        "at",
        "calls",
        "confidence",
        "elapsed_s",
        "event",
        "from",
        "function_calls",
        "malformed_results",
        "outcome",
        "query",
        "reasoning",
        "run_mode",
        "source",
        "subject",
    ] {
        assert!(
            log.contains(&format!("\"{key}\":")),
            "{key} in the log line"
        );
        assert!(file.contains(&format!("\"{key}\":")), "{key} in the file");
    }
    // Two layouts of one document, not two documents: both are the rendering of `to_value`.
    assert_eq!(log, record.to_value().to_json());
    assert_eq!(file, record.to_value().to_json_pretty());
}

#[test]
fn the_compact_and_indented_layouts_are_the_same_values_in_the_same_order() {
    let record = support::record_of(support::model_with(vec![
        support::echo_call(),
        support::execution(0),
    ]));
    let compact = record.to_json();
    let pretty = record.to_json_pretty();
    assert!(!compact.contains('\n'), "a log line is one line");
    assert!(pretty.contains("\n  "), "the file layout is indented");
    assert!(compact.starts_with('{') && compact.ends_with('}'));
    assert!(pretty.starts_with('{') && pretty.ends_with('}'));
    // Every compact field name survives the different spacing.
    assert_eq!(
        compact.matches("\"outcome\"").count(),
        pretty.matches("\"outcome\"").count()
    );
}

// --- gotcha 3: `results: null` ---------------------------------------------------------------

#[test]
fn results_that_are_absent_null_or_empty_are_all_no_results() {
    for answer in [
        support::obj([]),
        support::obj([("results", Value::Null)]),
        support::obj([("results", Value::Array(vec![]))]),
    ] {
        let model =
            ModelResult::from_object(&answer).expect("an absent or null results is not an error");
        assert!(model.calls().is_empty());
        assert_eq!(model.malformed_results(), 0);
        assert!(model.proposed_nothing());
    }
}

#[test]
fn results_that_are_not_a_list_are_refused_with_a_stable_code() {
    for results in [
        Value::from("nope"),
        Value::from(3),
        Value::from(true),
        support::objv([("tool", Value::from("dns_check"))]),
    ] {
        let answer = support::obj([("results", results)]);
        let refusal = ModelResult::from_object(&answer).expect_err("not a list of calls");
        assert_eq!(refusal.code(), Code::ResultsNotArray);
        assert_eq!(refusal.code().as_str(), "results_not_array");
        assert!(refusal.detail().contains("not a list of calls"));
    }
}

// --- gotcha 4: non-dict results --------------------------------------------------------------

#[test]
fn a_result_that_is_not_an_object_is_counted_rather_than_vanished() {
    let answer = support::obj([(
        "results",
        Value::Array(vec![
            Value::Object(support::echo_call()),
            Value::from(3),
            Value::from("x"),
            Value::Null,
            Value::Object(support::execution(0)),
        ]),
    )]);
    let model = ModelResult::from_object(&answer).expect("a readable answer");
    assert_eq!(model.calls().len(), 2, "the two objects are calls");
    assert_eq!(model.malformed_results(), 3, "the three others are counted");

    let record = support::record_of(model);
    assert_eq!(record.malformed_results(), 3);
    assert!(json_of(&record).contains("\"malformed_results\":3"));
}

#[test]
fn a_proposal_of_nothing_readable_is_not_a_clean_no_proposal() {
    let unreadable = Record::new(&Proposal::new(
        support::timestamp(),
        support::message(),
        RunMode::EchoOnly,
        ModelResult::from_object(&support::obj([(
            "results",
            Value::Array(vec![Value::from(1), Value::from(2)]),
        )]))
        .expect("a readable answer"),
        support::elapsed(13),
    ));
    let clean = support::record_of(ModelResult::empty());
    assert!(unreadable.outcome().is_no_proposal());
    assert!(clean.outcome().is_no_proposal());
    assert_eq!(unreadable.malformed_results(), 2);
    assert_eq!(clean.malformed_results(), 0);
    assert_ne!(json_of(&unreadable), json_of(&clean));
}

// --- gotcha 6: the mode is validated ---------------------------------------------------------

#[test]
fn a_record_can_only_name_a_mode_that_exists() {
    let recorded = [
        RunMode::parse("echo-only").expect("a mode"),
        RunMode::parse("execute").expect("a mode"),
    ];
    assert_eq!(recorded, RunMode::all());
    for mode in recorded {
        assert_eq!(RunMode::parse(mode.as_str()), Ok(mode));
    }
    assert!(RunMode::parse("execute-all").is_err());
}

// --- gotcha 7: the confidence is advisory ----------------------------------------------------

#[test]
fn a_confidence_that_is_not_a_number_is_still_recorded_and_still_advisory() {
    let record = support::record_of(
        support::model_with(vec![support::execution(0)])
            .with_confidence(support::objv([
                ("label", Value::from("low")),
                ("value", Value::number(0.1).expect("a finite number")),
            ]))
            .with_reasoning(Value::Array(vec![Value::from("a")])),
    );
    assert!(record.confidence().as_object().is_some());
    assert_eq!(record.calls().len(), 1);
    assert_eq!(
        record.outcome().outcomes(),
        [proposal_record::CallOutcome::Executed]
    );
}

// --- gotcha 8: the instant and the file name -------------------------------------------------

#[test]
fn the_instant_is_the_one_the_caller_supplied_and_nothing_else() {
    let first = support::record_of(support::model_with(vec![support::echo_call()]));
    let second = support::record_of(support::model_with(vec![support::echo_call()]));
    assert_eq!(first.at().as_str(), support::AT);
    assert_eq!(
        first.to_json(),
        second.to_json(),
        "no clock is read: same inputs, same bytes"
    );

    let later = Record::new(&Proposal::new(
        proposal_record::Timestamp::parse("2027-12-31T23:59:59Z").expect("an instant"),
        support::message(),
        RunMode::EchoOnly,
        support::model_with(vec![support::echo_call()]),
        support::elapsed(0),
    ));
    assert_ne!(first.to_json(), later.to_json());
    assert!(later.to_json().contains("\"at\":\"2027-12-31T23:59:59Z\""));
}

#[test]
fn the_record_names_no_file_and_no_path() {
    // Naming the result file is the caller's business; the reference took it from the clock
    // (line 134), which is how two records in one microsecond collide.
    let record = support::record_of(support::model_with(vec![support::echo_call()]));
    let fields = record.to_value();
    let keys = fields
        .as_object()
        .expect("an object")
        .keys()
        .cloned()
        .collect::<Vec<String>>();
    for key in keys {
        assert!(!key.contains("file"), "{key} names a file");
        assert!(!key.contains("path"), "{key} names a path");
        assert!(!key.contains("stamp"), "{key} names a stamp");
    }
}

// --- gotcha 9: no default source -------------------------------------------------------------

#[test]
fn no_source_is_invented_when_the_caller_supplies_none() {
    let record = support::record_of(support::model_with(vec![support::echo_call()]));
    assert_eq!(record.source(), None);
    assert!(
        !record.to_json().contains("\"source\""),
        "an absent source is an absent key, not a product name"
    );
    assert!(!record.to_json_pretty().contains("\"source\""));
}

// --- the reserved field ----------------------------------------------------------------------

#[test]
fn a_call_that_already_carries_an_outcome_is_refused() {
    let mut fields = support::echo_call();
    fields.insert("outcome".to_owned(), Value::from("model-said-so"));
    let refusal = ModelResult::empty()
        .with_call(fields)
        .expect_err("the derived outcome would collide");
    assert_eq!(refusal.code(), Code::ReservedCallField);
    assert_eq!(refusal.code().as_str(), "reserved_call_field");
    assert!(refusal.detail().contains("dns_check"));
}

#[test]
fn a_call_that_carries_no_tool_is_still_refused_for_the_reserved_field() {
    let mut fields = support::obj([("executed", Value::from(false))]);
    fields.insert("outcome".to_owned(), Value::from("echo"));
    let refusal = ModelResult::empty()
        .with_call(fields)
        .expect_err("the derived outcome would collide");
    assert_eq!(refusal.code(), Code::ReservedCallField);
}

// --- purity ----------------------------------------------------------------------------------

#[test]
fn building_a_record_does_not_touch_its_inputs() {
    // The reference's `emit` mutates the record it is given (line 52); a builder that did the same
    // to the call objects would quietly change what the caller still holds.
    let proposal = support::proposal(support::model_with(vec![
        support::echo_call(),
        support::plan_refusal(),
    ]))
    .with_source(Source::parse("proposal-recorder").expect("a label"));
    let untouched = proposal.clone();

    let record = Record::new(&proposal);
    assert_eq!(proposal, untouched, "the proposal is unchanged");

    let call: &Call = support::call(&record, 0);
    assert!(
        call.fields().get("outcome").is_none(),
        "the call's own fields do not gain the derived outcome"
    );
    assert!(
        call.to_value()
            .as_object()
            .is_some_and(|fields| fields.contains_key("outcome")),
        "the published call does carry it"
    );
    assert_eq!(
        call.fields().len(),
        5,
        "the echo shape keeps exactly its five fields"
    );
}

// --- determinism -----------------------------------------------------------------------------

#[test]
fn the_same_inputs_give_byte_identical_records() {
    let build = || {
        support::record_of(
            support::model_with(vec![
                support::echo_call(),
                support::gate_refusal(),
                support::execution(0),
                support::plan_refusal(),
            ])
            .with_confidence(Value::number(0.62).expect("a finite number"))
            .with_reasoning(Value::from("two tools matched"))
            .with_function_calls(Value::Array(vec![support::objv([(
                "name",
                Value::from("dns_check"),
            )])])),
        )
    };
    let first = build();
    let second = build();
    assert_eq!(first, second);
    assert_eq!(first.to_json(), second.to_json());
    assert_eq!(first.to_json_pretty(), second.to_json_pretty());
}

#[test]
fn reordering_calls_changes_the_record_because_order_is_meaning() {
    let echo = support::echo_call();
    let refusal = support::gate_refusal();
    let forward = support::record_of(support::model_with(vec![echo.clone(), refusal.clone()]));
    let backward = support::record_of(support::model_with(vec![refusal, echo]));
    assert_ne!(forward.to_json(), backward.to_json());
    assert_eq!(
        forward.outcome().outcomes(),
        [
            proposal_record::CallOutcome::Echo,
            proposal_record::CallOutcome::Refused
        ]
    );
    assert_eq!(
        backward.outcome().outcomes(),
        [
            proposal_record::CallOutcome::Refused,
            proposal_record::CallOutcome::Echo
        ]
    );
}

// --- the document ----------------------------------------------------------------------------

#[test]
fn the_document_is_valid_json_shaped_text_with_sorted_keys_and_no_trailing_newline() {
    let record = support::record_of(support::model_with(vec![
        support::echo_call(),
        support::execution(3),
    ]));
    let text = record.to_json();
    assert!(!text.contains('\n'));
    assert!(!text.ends_with('\n'));
    assert!(text.starts_with('{') && text.ends_with('}'));
    assert!(text.contains("\"elapsed_s\":0.13"), "fixed scale: {text}");

    let keys: Vec<String> = record
        .to_value()
        .as_object()
        .expect("an object")
        .keys()
        .cloned()
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted, "keys are sorted");
}
