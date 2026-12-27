//! The record's fields and the four call shapes, field for field.

mod support;

use proposal_record::{
    CallOutcome, Code, Message, ModelResult, Proposal, Record, RecordOutcome, RunMode, Source,
    Timestamp, Value,
};

fn published(record: &Record) -> proposal_record::Map {
    record
        .to_value()
        .as_object()
        .cloned()
        .expect("a record serialises as an object")
}

fn field(record: &Record, name: &str) -> Value {
    record
        .to_value()
        .as_object()
        .and_then(|fields| fields.get(name))
        .cloned()
        .expect("the field")
}

#[test]
fn a_record_carries_every_field_the_brief_names() {
    let record = support::record_of(support::model_with(vec![support::echo_call()]));
    // Keys are sorted by the value type, so this also pins the serialised key set.
    let keys: Vec<String> = published(&record).keys().cloned().collect();
    assert_eq!(
        keys,
        vec![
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
            "subject",
        ]
    );
    assert_eq!(record.event(), "tool_call");
    assert_eq!(record.at().as_str(), support::AT);
    assert_eq!(record.from(), "sender@example.com");
    assert_eq!(record.subject(), "hello");
    assert_eq!(record.query(), "please check the authority");
    assert_eq!(record.run_mode(), RunMode::EchoOnly);
    assert_eq!(record.elapsed().as_decimal(), "0.13");
    assert_eq!(record.calls().len(), 1);
    assert_eq!(record.malformed_results(), 0);
    assert_eq!(
        record.outcome(),
        &RecordOutcome::Calls(vec![CallOutcome::Echo])
    );
    assert_eq!(record.source(), None);
}

#[test]
fn an_echo_carries_the_command_and_says_it_did_not_run() {
    // Measured shape: {tool, command, mode, executed: false, echo} (executor.py, line 82).
    let record = support::record_of(support::model_with(vec![support::echo_call()]));
    let call = support::call(&record, 0);
    assert_eq!(call.outcome(), CallOutcome::Echo);
    assert_eq!(support::call_outcome(&record, 0), "echo");
    assert_eq!(call.tool(), Some("dns_check"));
    assert_eq!(
        call.command(),
        Some("dns-tooling check --host ns1.example.com")
    );
    assert_eq!(call.executed_flag(), Some(false));
    assert_eq!(
        call.field("echo").and_then(Value::as_str),
        Some("dns-tooling check --host ns1.example.com"),
        "an echo carries the rendered command it would have run"
    );
    assert_eq!(
        call.field("mode").and_then(Value::as_str),
        Some("echo-only")
    );
    assert_eq!(call.refused(), None);
    assert_eq!(call.rc(), None);
    assert!(!call.outcome().executed());
}

#[test]
fn a_gate_refusal_is_the_echo_shape_plus_a_refusal() {
    // Measured shape: {tool, command, mode, executed: false, refused} (executor.py, lines 85-90).
    let record = support::record_of(support::model_with(vec![support::gate_refusal()]));
    let call = support::call(&record, 0);
    assert_eq!(call.outcome(), CallOutcome::Refused);
    assert_eq!(support::call_outcome(&record, 0), "refused");
    assert_eq!(
        call.refused(),
        Some("dns_apply is not in the allowed list (dns_check)")
    );
    assert_eq!(
        call.command(),
        Some("dns-tooling apply --host ns2.example.com")
    );
    assert_eq!(call.executed_flag(), Some(false));
    assert!(!call.outcome().executed());
}

#[test]
fn an_execution_carries_its_exit_code_and_output() {
    // Measured shape: {tool, command, mode, executed: true, rc, ok, stdout, stderr} (lines 99-106).
    let record = support::record_of(support::model_with(vec![support::execution(0)]));
    let call = support::call(&record, 0);
    assert_eq!(call.outcome(), CallOutcome::Executed);
    assert_eq!(support::call_outcome(&record, 0), "executed");
    assert_eq!(call.executed_flag(), Some(true));
    assert_eq!(call.rc(), Some(&Value::from(0)));
    assert_eq!(call.field("ok").and_then(Value::as_bool), Some(true));
    assert_eq!(
        call.field("stdout").and_then(Value::as_str),
        Some("ns1.example.com: consistent\n")
    );
    assert_eq!(call.field("stderr").and_then(Value::as_str), Some(""));
    assert!(call.outcome().executed());
}

#[test]
fn an_execution_with_a_non_zero_exit_code_is_failed() {
    // `rc=3` is reported, not raised (the reference's own rule: `ok = rc == 0`).
    let record = support::record_of(support::model_with(vec![support::execution(3)]));
    let call = support::call(&record, 0);
    assert_eq!(call.outcome(), CallOutcome::Failed);
    assert_eq!(support::call_outcome(&record, 0), "failed");
    assert_eq!(call.rc(), Some(&Value::from(3)));
    assert_eq!(call.field("ok").and_then(Value::as_bool), Some(false));
}

#[test]
fn a_plan_refusal_has_no_command() {
    // Measured shape: {tool, executed: false, refused} (make_caller, lines 80-82).
    let record = support::record_of(support::model_with(vec![support::plan_refusal()]));
    let call = support::call(&record, 0);
    assert_eq!(call.outcome(), CallOutcome::Refused);
    assert_eq!(call.command(), None);
    assert_eq!(
        call.field("command"),
        None,
        "the reference never renders one"
    );
    assert_eq!(call.refused(), Some("host is not in the declared set"));
}

#[test]
fn command_not_found_and_timeout_are_refusals_that_did_not_run() {
    let record = support::record_of(support::model_with(vec![
        support::command_not_found(),
        support::timed_out(),
    ]));
    for index in [0, 1] {
        let call = support::call(&record, index);
        assert_eq!(call.outcome(), CallOutcome::Refused);
        assert_eq!(call.executed_flag(), Some(false));
        assert!(call.command().is_some(), "the command that was attempted");
    }
    assert_eq!(
        support::call(&record, 0).refused(),
        Some("command not found: dns-tooling")
    );
    assert_eq!(
        support::call(&record, 1).refused(),
        Some("timed out after 120s")
    );
}

#[test]
fn a_missing_confidence_reasoning_or_function_calls_is_null() {
    let answer = support::obj([("results", Value::Array(vec![]))]);
    let model = ModelResult::from_object(&answer).expect("a readable answer");
    assert_eq!(model.confidence(), &Value::Null);
    assert_eq!(model.reasoning(), &Value::Null);
    assert_eq!(model.function_calls(), &Value::Null);

    let record = support::record_of(model);
    assert!(field(&record, "confidence").is_null());
    assert!(field(&record, "reasoning").is_null());
    assert!(field(&record, "function_calls").is_null());
    assert!(record.to_json().contains("\"confidence\":null"));
}

#[test]
fn a_string_confidence_is_copied_as_it_arrived() {
    let answer = support::obj([
        ("results", Value::Array(vec![])),
        ("confidence", Value::from("high")),
        (
            "reasoning",
            Value::from("two tools matched, neither is armed"),
        ),
        (
            "function_calls",
            Value::Array(vec![support::objv([("name", Value::from("dns_check"))])]),
        ),
    ]);
    let record = support::record_of(ModelResult::from_object(&answer).expect("readable"));
    assert_eq!(record.confidence(), &Value::from("high"));
    assert_eq!(
        record.reasoning(),
        &Value::from("two tools matched, neither is armed")
    );
    assert!(
        record.function_calls().as_object().is_none(),
        "function_calls is copied as it arrived, not reinterpreted"
    );
    assert!(record.to_json().contains("\"confidence\":\"high\""));
}

#[test]
fn extra_keys_in_the_model_answer_are_ignored() {
    let answer = support::obj([
        ("results", Value::Array(vec![])),
        ("steps", Value::from(4)),
        ("usage", support::objv([("tokens", Value::from(120))])),
        ("confidence", Value::from("low")),
    ]);
    let record = support::record_of(ModelResult::from_object(&answer).expect("readable"));
    assert_eq!(record.confidence(), &Value::from("low"));
    assert_eq!(
        record.calls().len(),
        0,
        "`steps` is not a call and is not a field"
    );
    let keys: Vec<String> = published(&record).keys().cloned().collect();
    assert!(!keys.contains(&"steps".to_owned()));
    assert!(!keys.contains(&"usage".to_owned()));
}

#[test]
fn calls_keep_the_order_the_model_produced() {
    // The order is what the model said; sorting it would be a different proposal.
    let record = support::record_of(support::model_with(vec![
        support::obj([
            ("tool", Value::from("z_tool")),
            ("command", Value::from("z")),
        ]),
        support::obj([
            ("tool", Value::from("a_tool")),
            ("command", Value::from("a")),
        ]),
        support::obj([
            ("tool", Value::from("m_tool")),
            ("command", Value::from("m")),
        ]),
    ]));
    let tools: Vec<&str> = record
        .calls()
        .iter()
        .filter_map(proposal_record::Call::tool)
        .collect();
    assert_eq!(tools, vec!["z_tool", "a_tool", "m_tool"]);
    assert_eq!(
        record.outcome(),
        &RecordOutcome::Calls(vec![
            CallOutcome::Echo,
            CallOutcome::Echo,
            CallOutcome::Echo
        ])
    );
}

#[test]
fn the_record_says_which_mode_was_in_force() {
    for (text, mode) in [
        ("echo-only", RunMode::EchoOnly),
        ("execute", RunMode::Execute),
    ] {
        let proposal = Proposal::new(
            support::timestamp(),
            support::message(),
            RunMode::parse(text).expect("a known mode"),
            ModelResult::empty(),
            support::elapsed(0),
        );
        let record = Record::new(&proposal);
        assert_eq!(record.run_mode(), mode);
        assert!(
            record
                .to_json()
                .contains(&format!("\"run_mode\":\"{text}\""))
        );
    }
}

#[test]
fn a_mode_that_is_not_a_mode_is_refused_with_a_stable_code() {
    // The reference records whatever string it was handed (`process`, line 126); gotcha 6.
    for text in ["whatever", "", "Echo-Only", " execute", "execute "] {
        let refusal = RunMode::parse(text).expect_err("an unknown mode");
        assert_eq!(refusal.code(), Code::UnknownRunMode);
    }
    let refusal = RunMode::parse("whatever").expect_err("an unknown mode");
    assert_eq!(refusal.code().as_str(), "unknown_run_mode");
    assert!(refusal.detail().contains("whatever"));
    assert_eq!(RunMode::default(), RunMode::EchoOnly);
    assert_eq!(RunMode::all().len(), 2);
}

#[test]
fn a_record_with_no_calls_says_no_proposal() {
    let record = support::record_of(ModelResult::empty());
    assert!(record.outcome().is_no_proposal());
    assert_eq!(record.outcome().outcomes(), &[]);
    assert!(record.to_json().contains("\"outcome\":\"no_proposal\""));
    assert!(record.to_json().contains("\"calls\":[]"));
}

#[test]
fn a_source_is_present_only_when_the_caller_supplies_one() {
    let anonymous = support::record_of(ModelResult::empty());
    assert_eq!(anonymous.source(), None);
    assert!(!published(&anonymous).contains_key("source"));

    let attributed = Record::new(
        &support::proposal(ModelResult::empty())
            .with_source(Source::parse("proposal-recorder").expect("a label")),
    );
    assert_eq!(
        attributed.source().map(Source::as_str),
        Some("proposal-recorder")
    );
    assert_eq!(
        published(&attributed).get("source").and_then(Value::as_str),
        Some("proposal-recorder")
    );
}

#[test]
fn a_message_with_neither_body_nor_subject_records_the_placeholder() {
    let proposal = Proposal::new(
        support::timestamp(),
        Message::parse(""),
        RunMode::EchoOnly,
        ModelResult::empty(),
        support::elapsed(0),
    );
    let record = Record::new(&proposal);
    assert_eq!(record.from(), "unknown");
    assert_eq!(record.subject(), "");
    assert_eq!(record.query(), "(empty)");
}

#[test]
fn a_timestamp_that_is_not_an_instant_is_refused() {
    for text in [
        "",
        "banana",
        "2026-01-02",
        "2026-13-02T03:04:05Z",
        "2026-01-02T25:04:05Z",
    ] {
        let refusal = Timestamp::parse(text).expect_err("not an instant");
        assert_eq!(refusal.code(), Code::TimestampNotInstant, "{text:?}");
    }
    let long = "2".repeat(41);
    let refusal = Timestamp::parse(&long).expect_err("too long");
    assert_eq!(refusal.code(), Code::TimestampTooLong);
}

#[test]
fn an_instant_with_a_fraction_or_an_offset_is_accepted() {
    for text in [
        "2026-01-02T03:04:05Z",
        "2026-01-02t03:04:05z",
        "2026-01-02T03:04:05.123456+00:00",
        "2026-01-02T03:04:05.1-05:30",
    ] {
        let timestamp = Timestamp::parse(text).expect("an RFC 3339 instant");
        assert_eq!(timestamp.as_str(), text);
    }
}

#[test]
fn a_source_label_must_be_a_label() {
    assert_eq!(
        Source::parse("").expect_err("empty").code(),
        Code::SourceEmpty
    );
    assert_eq!(
        Source::parse("   ").expect_err("blank").code(),
        Code::SourceEmpty
    );
    assert_eq!(
        Source::parse(" padded").expect_err("padded").code(),
        Code::SourceNotPrintable
    );
    assert_eq!(
        Source::parse("caf\u{e9}").expect_err("non-ASCII").code(),
        Code::SourceNotPrintable
    );
    assert_eq!(
        Source::parse(&"a".repeat(65)).expect_err("too long").code(),
        Code::SourceNotPrintable
    );
    assert!(Source::parse("proposal recorder 1").is_ok());
}
