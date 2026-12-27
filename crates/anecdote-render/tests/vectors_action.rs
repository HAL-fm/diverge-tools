//! The `action_required` vectors: what a decision can raise, what it can lower, and where the
//! bounds are.

mod support;

use anecdote_render::{Anecdote, Answer, Decision, Event, Request, synthesize};
use support::{event, templates};

/// Render one message with one decision.
fn action(message: &str, decision: &Decision<'_>) -> Anecdote {
    let event = event(message);
    synthesize(&Request::new(&event, &templates(), "").with_decision(decision))
        .expect("the vector renders")
}

/// A decision that ran, did nothing, and named a reason, with the given scores.
fn gate(
    reason: &'static str,
    help: Answer<'static>,
    discards: Answer<'static>,
) -> Decision<'static> {
    Decision {
        evaluated: true,
        action: Some("none"),
        reason_code: Some(reason),
        restart_would_help: help,
        restart_discards_state: discards,
        ..Decision::default()
    }
}

#[test]
fn an_action_other_than_none_asks_for_action_even_when_the_reason_withholds() {
    // Measured: the action beats the reason code.
    let decision = Decision {
        evaluated: true,
        action: Some("restart_container"),
        reason_code: Some("threshold_failed"),
        ..Decision::default()
    };
    assert!(action("pq: too many connections", &decision).action_required);
}

#[test]
fn a_satisfied_threshold_asks_for_action() {
    let decision = gate("thresholds_satisfied", Answer::Absent, Answer::Absent);
    assert!(action("pq: too many connections", &decision).action_required);
}

#[test]
fn an_action_the_gate_would_have_taken_asks_for_action() {
    for would_be in ["restart_container", "alert"] {
        let decision = Decision {
            evaluated: true,
            action: Some("none"),
            reason_code: Some("gate_disabled"),
            would_be_action: Some(would_be),
            ..Decision::default()
        };
        assert!(action("pq: too many connections", &decision).action_required);
    }
}

#[test]
fn an_empty_or_absent_would_be_action_leaves_the_default() {
    for would_be in [Some(""), Some("none"), None] {
        let decision = Decision {
            evaluated: true,
            action: Some("none"),
            reason_code: Some("gate_disabled"),
            would_be_action: would_be,
            ..Decision::default()
        };
        // The database class's default is "no action", so the default is visible.
        assert!(
            !action("pq: too many connections", &decision).action_required,
            "would_be_action {would_be:?}"
        );
        // The panic class's default is "action", so the same decision leaves that alone too.
        assert!(
            action("panic: nil dereference", &decision).action_required,
            "would_be_action {would_be:?}"
        );
    }
}

#[test]
fn each_withholding_reason_lowers_the_default() {
    for reason in [
        "threshold_failed",
        "severity_not_permitted",
        "threshold_failed_and_severity_not_permitted",
    ] {
        let decision = gate(reason, Answer::Noul(0.9), Answer::Noul(0.1));
        assert!(
            !action("panic: nil dereference", &decision).action_required,
            "reason {reason} withholds even a class that defaults to action"
        );
    }
}

#[test]
fn another_reason_leaves_the_default() {
    let decision = gate("gate_disabled", Answer::Absent, Answer::Absent);
    assert!(!action("pq: too many connections", &decision).action_required);
    assert!(action("panic: nil dereference", &decision).action_required);
}

#[test]
fn the_two_scores_decide_at_their_bounds() {
    // Both scores present: help at least 0.7 and discards at most 0.3.
    let cases = [
        (0.70, 0.30, true),
        (0.69, 0.30, false),
        (0.70, 0.31, false),
        (0.90, 0.05, true),
        (0.0, 1.0, false),
        (1.0, 0.0, true),
    ];
    for (help, discards, expected) in cases {
        let decision = gate("gate_disabled", Answer::Noul(help), Answer::Noul(discards));
        assert_eq!(
            action("pq: too many connections", &decision).action_required,
            expected,
            "help {help}, discards {discards}"
        );
    }
}

#[test]
fn one_score_without_the_other_leaves_the_default() {
    let help_only = gate("gate_disabled", Answer::Noul(0.9), Answer::Absent);
    assert!(!action("pq: too many connections", &help_only).action_required);
    assert!(action("panic: nil dereference", &help_only).action_required);

    let discards_only = gate("gate_disabled", Answer::Absent, Answer::Noul(0.1));
    assert!(!action("pq: too many connections", &discards_only).action_required);
    assert!(action("panic: nil dereference", &discards_only).action_required);
}

#[test]
fn a_gate_that_did_not_run_leaves_the_default() {
    let decision = Decision {
        evaluated: false,
        action: Some("restart_container"),
        reason_code: Some("thresholds_satisfied"),
        ..Decision::default()
    };
    assert!(!action("pq: too many connections", &decision).action_required);
    assert!(action("panic: nil dereference", &decision).action_required);
}

#[test]
fn no_gate_leaves_every_default() {
    let defaults = [
        ("pq: too many connections", false),
        ("fatal error: runtime: out of memory", false),
        ("401 unauthorized: jwt expired", true),
        ("504 gateway timeout", false),
        ("panic: nil dereference", true),
        ("bridge sync failed", true),
        ("arbitrary application log text", false),
    ];
    for (message, expected) in defaults {
        assert_eq!(
            action(message, &Decision::default()).action_required,
            expected,
            "message {message:?}"
        );
    }
    let unclassified = Event::new("arbitrary application log text");
    let anecdote =
        synthesize(&Request::new(&unclassified, &templates(), "").with_fault_class("unclassified"))
            .expect("the vector renders");
    assert!(!anecdote.action_required);
}

#[test]
fn the_default_is_visible_for_a_decision_that_answers_nothing() {
    // A decision that ran, took no action and named no reason, with no scores: the pattern default
    // stands, which is the reference's `else` branch.
    let decision = Decision {
        evaluated: true,
        ..Decision::default()
    };
    assert!(!action("pq: too many connections", &decision).action_required);
    assert!(action("401 unauthorized: jwt expired", &decision).action_required);
}
