//! A line's recorded verdict slots must not contradict each other or its agreement.
//!
//! `Verdict::Act` is a public tuple variant, so a caller can build an acting verdict that never went
//! through `Verdict::act` and carry `none` - the spelling of a withholding - as an action label. A
//! line recording that says the gate acted under an action it named `none` while its agreement was
//! computed from a verdict that acted: one line, two answers, and a reader recomputing from the slots
//! would reach a different verdict from the recorded one.
//!
//! The variant's payload cannot be made private without changing the type, so the one place a line is
//! written is where it is refused - and these tests are about that boundary rather than about
//! `Verdict::act`, which already refuses the same label.

mod support;

use shadow_decision_ledger::{
    Decision, Field, LedgerLine, Refusal, RuleOutcome, Token, Value, Verdict,
};
use support::*;

/// The refusal a decision earns, or a panic naming the line it should not have produced.
fn refusal(decision: &Decision, rule: &RuleOutcome) -> Refusal {
    match LedgerLine::build(decision, rule, &envelope()) {
        Ok(line) => panic!("expected a refusal, but a line was written: {line}"),
        Err(refusal) => refusal,
    }
}

/// An acting verdict assembled without `Verdict::act`, the way a caller bypassing it would.
fn acting_as(label: &str) -> Verdict {
    Verdict::Act(Token::parse(label).expect("a token"))
}

/// Every spelling of `none` is refused as an action label, whichever way the rule went.
///
/// Case is folded because a label is an identifier a human types: `None` and `NONE` are the same
/// claim as `none`, and a check that only caught the lowercase spelling would be a check a caller
/// trips by accident rather than one that holds.
#[test]
fn an_acting_verdict_that_names_none_is_refused_whatever_the_rule_did() {
    for spelling in ["none", "None", "NONE", "nOnE"] {
        for (label, rule) in [
            ("the rule acted", rule_acted()),
            ("the rule was idle", rule_idle()),
        ] {
            let mut decision = full_decision();
            decision.verdict = acting_as(spelling);
            let refusal = refusal(&decision, &rule);
            assert_eq!(
                refusal.code(),
                "malformed_value",
                "an action label of {spelling:?} must be refused when {label}"
            );
            assert!(
                refusal.to_string().contains("action label"),
                "the refusal names the field: {refusal}"
            );
        }
    }
}

/// A verdict that answered cannot be recorded beside a flag saying it did not.
///
/// The two are one contradiction, and it is refused rather than quietly rewritten: a caller that
/// disagrees with its own verdict has a bug that a silent repair would hide.
#[test]
fn an_available_verdict_cannot_say_the_gate_was_unavailable() {
    for (label, verdict, rule) in [
        ("an acting verdict", acting_as("restart"), rule_acted()),
        ("a withholding verdict", Verdict::withhold(), rule_idle()),
    ] {
        let mut decision = full_decision();
        decision.verdict = verdict;
        decision.decision_unavailable = Some(true);
        let refusal = refusal(&decision, &rule);
        assert_eq!(
            refusal.code(),
            "malformed_value",
            "{label} with decision_unavailable true must be refused"
        );
        assert!(
            refusal.to_string().contains("decision_unavailable"),
            "the refusal names the field: {refusal}"
        );
    }
}

/// A verdict of no-answer always records that it was unavailable, whatever the flag said.
///
/// The verdict is the fact the agreement was computed from, so the slot follows it rather than the
/// flag beside it. A line whose verdict is missing has to say why it is missing, or a reader would
/// take it for a gate that withheld.
#[test]
fn an_unavailable_verdict_always_records_that_it_was_unavailable() {
    for flag in [None, Some(false), Some(true)] {
        let mut decision = full_decision();
        decision.verdict = Verdict::unavailable();
        decision.decision_unavailable = flag;
        let line = LedgerLine::build(&decision, &rule_idle(), &envelope())
            .expect("an unavailable verdict builds a line");
        assert_eq!(
            line.field(Field::DecisionUnavailable)
                .and_then(Value::as_flag),
            Some(true),
            "decision_unavailable was {flag:?}, and the verdict still records true"
        );
        assert_eq!(
            line.field(Field::WouldBeAction).and_then(Value::as_text),
            None,
            "an unavailable verdict names no action, not even none"
        );
    }
}

/// The control: an ordinary acting verdict still builds, so the refusals above are not a wall.
#[test]
fn an_ordinary_acting_verdict_still_builds() {
    let line = LedgerLine::build(&full_decision(), &rule_acted(), &envelope())
        .expect("the fixture is a sound line");
    assert_eq!(
        line.field(Field::WouldBeAction).and_then(Value::as_text),
        Some("restart")
    );
    assert_eq!(
        line.field(Field::DecisionUnavailable)
            .and_then(Value::as_flag),
        Some(false)
    );
}
