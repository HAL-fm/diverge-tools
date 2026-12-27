//! Determinism: the same decision is the same bytes, and the order of a caller's parts is not one of
//! the things a line records.
//!
//! A ledger is read months later, by someone who has the line and nothing else. Two things have to
//! hold for that reading to be possible: the field order has to be a declaration rather than whatever
//! order a map or a struct happened to produce, and the lists have to be ordered by something a
//! reader can see rather than by the order the router reported them in.

mod support;

use shadow_decision_ledger::{
    Answer, Decision, Field, LedgerLine, MAX_LINE_CHARS, RuleOutcome, Value,
};
use support::*;

/// The field names of a rendered line, in order.
fn rendered_keys(line: &LedgerLine) -> Vec<&'static str> {
    line.fields().map(|(field, _)| field.name()).collect()
}

#[test]
fn two_lines_from_the_same_decision_are_the_same_bytes() {
    let first = LedgerLine::build(&full_decision(), &rule_mixed(), &envelope()).expect("a line");
    let second = LedgerLine::build(&full_decision(), &rule_mixed(), &envelope()).expect("a line");
    assert_eq!(first, second);
    assert_eq!(first.to_string(), second.to_string());

    // Byte-identical across a clone as well, so nothing is a handle to shared mutable state.
    let cloned = first.clone();
    assert_eq!(cloned.to_string(), first.to_string());
}

#[test]
fn the_field_order_is_declared_and_not_an_alphabet() {
    let line = LedgerLine::build(&full_decision(), &rule_acted(), &envelope()).expect("a line");
    let declared = Field::ALL
        .iter()
        .map(|field| field.name())
        .collect::<Vec<_>>();
    assert_eq!(rendered_keys(&line), declared);

    let mut sorted = declared.clone();
    sorted.sort_unstable();
    assert_ne!(declared, sorted, "the declaration is not alphabetical");

    // And it is not the order the reference's builder used either, which is why the vectors record
    // both: the format's order is a decision, taken once.
    assert_ne!(declared[4], "archive_source");

    // The rendering follows the slots, so the order in the bytes is the same declaration.
    let rendered = line.to_string();
    let mut at = 0;
    for name in &declared {
        let key = format!("\"{name}\":");
        let found = rendered[at..]
            .find(&key)
            .unwrap_or_else(|| panic!("{name} is not in the line after byte {at}"));
        at += found + key.len();
    }
    assert!(at <= rendered.len());
}

#[test]
fn every_list_is_sorted_and_duplicate_free() {
    // Checks, thresholds and answers arrive in whatever order the gate produced them. The line holds
    // them in one order, so two runs of the same decision are one line.
    let decision = full_decision();
    let mut reordered = decision.clone();
    reordered.failed_checks = vec![
        token("restart_discards_state"),
        token("capacity_headroom"),
        token("restart_would_help"),
        token("capacity_headroom"),
    ];
    let mut original = decision.clone();
    original.failed_checks = vec![
        token("capacity_headroom"),
        token("restart_discards_state"),
        token("restart_would_help"),
    ];

    let a = LedgerLine::build(&original, &rule_acted(), &envelope()).expect("a line");
    let b = LedgerLine::build(&reordered, &rule_acted(), &envelope()).expect("a line");
    assert_eq!(
        a.to_string(),
        b.to_string(),
        "the arrival order is not recorded"
    );

    let checks = a
        .field(Field::FailedChecks)
        .and_then(Value::as_list)
        .expect("a check list");
    let names: Vec<&str> = checks.iter().filter_map(Value::as_text).collect();
    assert_eq!(
        names,
        [
            "capacity_headroom",
            "restart_discards_state",
            "restart_would_help"
        ],
        "sorted, and the repeated check named once"
    );

    // The same for the answers, and for the destinations the rule reported.
    let mut two_answers = Decision {
        answers: vec![
            Answer::new(token("is_transient"), token("no")),
            Answer::new(token("restart_would_help"), token("yes")),
            Answer::new(token("severity"), token("critical")),
        ],
        ..Decision::default()
    };
    two_answers.answers.reverse();
    let line = LedgerLine::build(&two_answers, &rule_idle(), &bare_envelope()).expect("a line");
    let questions: Vec<&str> = line
        .field(Field::Answers)
        .and_then(Value::as_list)
        .expect("answers")
        .iter()
        .filter_map(|answer| {
            answer
                .as_object()
                .and_then(|entries| entries.iter().find(|(name, _)| name == "question"))
                .and_then(|(_, value)| value.as_text())
        })
        .collect();
    assert_eq!(
        questions,
        ["is_transient", "restart_would_help", "severity"],
        "answers are in question order, not arrival order"
    );

    let destinations = RuleOutcome::from_dispatched([
        "triggered_remediation_zulu",
        "notify",
        "triggered_remediation_alpha",
        "notify",
    ])
    .expect("destinations");
    let names: Vec<&str> = destinations
        .dispatched()
        .iter()
        .map(shadow_decision_ledger::Token::as_str)
        .collect();
    assert_eq!(
        names,
        [
            "notify",
            "triggered_remediation_alpha",
            "triggered_remediation_zulu"
        ]
    );
    let actions: Vec<&str> = destinations
        .remediation_actions()
        .iter()
        .map(shadow_decision_ledger::Token::as_str)
        .collect();
    assert_eq!(
        actions,
        ["triggered_remediation_alpha", "triggered_remediation_zulu"]
    );
}

#[test]
fn a_line_over_the_bound_is_refused_rather_than_written_in_pieces() {
    let mut fat = full_decision();
    fat.answers = (0..40)
        .map(|index| {
            let question = format!("q{index:02}");
            Answer::new(token(&question), token(&"x".repeat(120)))
        })
        .collect();
    let refusal = LedgerLine::build(&fat, &rule_acted(), &envelope()).expect_err("over the bound");
    assert_eq!(refusal.code(), "line_over_bound");
    assert!(
        refusal.to_string().contains(&MAX_LINE_CHARS.to_string()),
        "the refusal says what the bound is: {refusal}"
    );

    // The caller drops what does not fit and builds again: nothing is half-written, and no field is
    // invented to say that something was dropped.
    let trimmed = LedgerLine::build(&fat.without_answers(), &rule_acted(), &envelope())
        .expect("a line without its answers");
    assert!(trimmed.to_string().len() <= MAX_LINE_CHARS);
    assert_eq!(
        trimmed.field(Field::Answers),
        Some(&Value::List(Vec::new())),
        "an empty answer set is an empty list, not a missing field"
    );

    // The bound is the rendered length, so the line never grows past it silently.
    assert!(trimmed.to_string().len() < MAX_LINE_CHARS);
}

#[test]
fn a_line_is_one_ascii_json_object_whatever_the_values_hold() {
    // Quotes and backslashes are escaped rather than ending the line, and a control character cannot
    // be written at all: the shapes refuse it long before the renderer sees it.
    let decision = Decision {
        reason_summary: Some(prose("a \"quoted\" summary with a \\ in it")),
        reason_code: Some(token("severity_gate")),
        ..Decision::default()
    };
    let line = LedgerLine::build(&decision, &rule_idle(), &bare_envelope()).expect("a line");
    let rendered = line.to_string();
    assert!(rendered.contains("\\\"quoted\\\""), "{rendered}");
    assert!(rendered.contains("\\\\ in it"), "{rendered}");
    assert!(rendered.is_ascii(), "a line is ASCII");
    assert!(!rendered.contains('\n'), "a line is one line");
    let parsed: serde_json::Value = serde_json::from_str(&rendered).expect("valid JSON");
    assert_eq!(
        parsed["reason_summary"].as_str(),
        Some("a \"quoted\" summary with a \\ in it"),
        "the escaping is lossless"
    );

    // A real renders in its shortest round-tripping form, and nothing in a line is a number that is
    // not a number.
    assert_eq!(Value::real(0.95).expect("a real").to_string(), "0.95");
    assert_eq!(Value::real(1.0).expect("a real").to_string(), "1");
    assert!(Value::real(f64::NAN).is_none());
    assert!(Value::real(f64::INFINITY).is_none());
}
