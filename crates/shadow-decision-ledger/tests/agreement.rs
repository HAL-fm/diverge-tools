//! Agreement, and the rule it is computed against.
//!
//! The claim under test is that a line's agreement is evidence rather than an assertion: it names the
//! rule that actually ran, it is computed from that rule's own record rather than from the decision,
//! and it can be recomputed by a reader from the line alone.

mod support;

use shadow_decision_ledger::{
    Agreement, Decision, Disagreement, Field, LedgerLine, Refusal, RuleOutcome, Value, Verdict,
};
use support::*;

/// The verdicts a decision can carry.
fn verdicts() -> Vec<Verdict> {
    vec![
        Verdict::act("restart").expect("an action label"),
        Verdict::withhold(),
        Verdict::unavailable(),
    ]
}

/// The outcomes a rule can have.
fn outcomes() -> Vec<RuleOutcome> {
    vec![rule_acted(), rule_idle(), rule_mixed()]
}

#[test]
fn the_two_disagreements_carry_one_bucket_each() {
    // The over-activity a threshold is raised to stop, and the missed incident a threshold is
    // lowered to catch. Nothing else is a disagreement.
    let withholding = Agreement::between(&Verdict::withhold(), &rule_acted());
    assert_eq!(
        withholding,
        Agreement::Disagree(Disagreement::GateWithholds)
    );
    assert_eq!(withholding.disagreement_type(), Some("gate_withholds"));

    let would_act = Agreement::between(
        &Verdict::act("restart").expect("an action label"),
        &rule_idle(),
    );
    assert_eq!(would_act, Agreement::Disagree(Disagreement::GateWouldAct));
    assert_eq!(would_act.disagreement_type(), Some("gate_would_act"));

    // An agreement names no disagreement, because there is not one.
    assert_eq!(
        Agreement::between(&Verdict::withhold(), &rule_idle()),
        Agreement::Agree
    );
    assert_eq!(
        Agreement::between(&Verdict::act("restart").expect("a label"), &rule_acted()),
        Agreement::Agree
    );
    assert_eq!(Agreement::Agree.disagreement_type(), None);
    assert_eq!(Agreement::Agree.as_flag(), Some(true));
}

// ported: tests/test_shadow_wiring.py::main - "agreement is a boolean everywhere"
// ported: tests/test_shadow_wiring.py::main - "classification is a known value or absent"
#[test]
fn agreement_is_a_flag_or_absent_and_a_classification_is_known_or_absent() {
    for verdict in verdicts() {
        for rule in outcomes() {
            let agreement = Agreement::between(&verdict, &rule);
            // Three answers, and the third is not a boolean: a gate that did not answer has nothing
            // to agree or disagree with.
            assert!(
                matches!(agreement.as_flag(), Some(true) | Some(false) | None),
                "agreement is a flag or absent: {agreement}"
            );
            assert!(
                matches!(
                    agreement.disagreement_type(),
                    None | Some("gate_withholds") | Some("gate_would_act")
                ),
                "a classification is one of two known values or absent"
            );
            // A flag of true and a disagreement cannot both be recorded.
            if agreement.as_flag() == Some(true) {
                assert_eq!(agreement.disagreement_type(), None);
            }
            // And nothing is invented for the rule that did not answer.
            if !verdict.is_available() {
                assert_eq!(agreement, Agreement::Unknown);
                assert_eq!(agreement.as_flag(), None);
            }
        }
    }
}

// ported: tests/test_shadow_wiring.py::main - "a disagreement is counted in one bucket or the other"
// ported: tests/test_shadow_wiring.py::main - "with permissive answers the gate agrees wherever the
// rule acts"
#[test]
fn every_line_is_in_one_bucket_and_permissive_answers_never_disagree_with_an_acting_rule() {
    let permissive = Verdict::act("restart").expect("an action label");
    let mut agreed = 0_usize;
    let mut withheld = 0_usize;
    let mut would_act = 0_usize;
    let mut unknown = 0_usize;
    let mut lines = 0_usize;
    let mut permissive_lines = 0_usize;

    for rule in outcomes() {
        for (index, verdict) in verdicts().into_iter().enumerate() {
            let decision = Decision {
                verdict: verdict.clone(),
                decision_id: Some(token(&format!("dec-{index}"))),
                ..Decision::default()
            };
            let line = LedgerLine::build(&decision, &rule, &bare_envelope()).expect("a line");
            lines += 1;
            match line.agreement() {
                Agreement::Agree => agreed += 1,
                Agreement::Disagree(Disagreement::GateWithholds) => withheld += 1,
                Agreement::Disagree(Disagreement::GateWouldAct) => would_act += 1,
                Agreement::Unknown => unknown += 1,
            }

            // A permissive gate agrees wherever the rule acted. That is the direction a low
            // threshold is tuned from, so it must not be an accident.
            if verdict == permissive {
                permissive_lines += 1;
                if rule.acted() {
                    assert_eq!(
                        line.agreement(),
                        Agreement::Agree,
                        "a permissive answer disagrees with an acting rule"
                    );
                }
            }
        }
    }

    assert_eq!(lines, 9);
    assert_eq!(agreed + withheld + would_act + unknown, lines);
    assert_eq!(unknown, 3, "one line per unavailable verdict");
    assert_eq!(permissive_lines, 3);
}

#[test]
fn the_rule_that_ran_is_a_required_argument_and_its_action_is_read_from_its_destinations() {
    // A decision with nothing filled in still produces a line that names the rule, because there is
    // no way to build one that does not.
    let line =
        LedgerLine::build(&Decision::default(), &rule_acted(), &bare_envelope()).expect("a line");
    let outcome = line
        .field(Field::RuleOutcome)
        .and_then(Value::as_object)
        .expect("the rule that ran is in the line");
    let read = |key: &str| {
        outcome
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    };
    assert_eq!(
        read("remediation_triggered").and_then(Value::as_flag),
        Some(true)
    );
    assert_eq!(
        read("dispatched_to")
            .and_then(Value::as_list)
            .map(<[Value]>::len),
        Some(1)
    );

    // Whether the rule acted is read from the destinations, so an outcome cannot claim to have
    // acted while having dispatched nothing, or the reverse.
    assert!(!rule_idle().acted());
    assert!(rule_acted().acted());
    assert_eq!(rule_acted().remediation_actions().len(), 1);
    assert_eq!(rule_mixed().remediation_actions().len(), 2);
    assert_eq!(
        rule_mixed().dispatched().len(),
        3,
        "a notification is a dispatch, not an action"
    );
}

#[test]
fn a_reader_can_recompute_the_agreement_from_the_line_alone() {
    // This is what "unevidenced" means: if a reader cannot recompute the answer from the line, the
    // answer is a claim. The verdict is in `would_be_action` and `decision_unavailable`, the rule is
    // in `rule_outcome`, so the reader has both halves.
    for rule in outcomes() {
        for verdict in verdicts() {
            let decision = Decision {
                verdict: verdict.clone(),
                ..Decision::default()
            };
            let line = LedgerLine::build(&decision, &rule, &bare_envelope()).expect("a line");

            let recorded_action = line.field(Field::WouldBeAction).and_then(Value::as_text);
            let recorded_unavailable = line
                .field(Field::DecisionUnavailable)
                .and_then(Value::as_flag)
                .unwrap_or(false);
            let rebuilt_verdict = match (recorded_action, recorded_unavailable) {
                (_, true) => Verdict::unavailable(),
                (Some("none"), _) => Verdict::withhold(),
                (Some(label), _) => Verdict::act(label).expect("an action label"),
                (None, _) => Verdict::unavailable(),
            };
            let dispatched: Vec<&str> = line
                .field(Field::RuleOutcome)
                .and_then(Value::as_object)
                .and_then(|outcome| {
                    outcome
                        .iter()
                        .find(|(name, _)| name == "dispatched_to")
                        .and_then(|(_, value)| value.as_list())
                })
                .expect("a destination list")
                .iter()
                .filter_map(Value::as_text)
                .collect();
            let rebuilt_rule = RuleOutcome::from_dispatched(&dispatched).expect("destinations");

            assert_eq!(
                Agreement::between(&rebuilt_verdict, &rebuilt_rule),
                line.agreement(),
                "a reader recomputes the line's agreement from the line"
            );
        }
    }
}

#[test]
fn agreement_does_not_depend_on_the_order_the_decision_arrived_in() {
    // The same three destinations, handed over in every order: one outcome, one answer, one line.
    let orders: [[&str; 3]; 6] = [
        [
            "notify",
            "triggered_remediation_restart",
            "triggered_remediation_scale",
        ],
        [
            "notify",
            "triggered_remediation_scale",
            "triggered_remediation_restart",
        ],
        [
            "triggered_remediation_restart",
            "notify",
            "triggered_remediation_scale",
        ],
        [
            "triggered_remediation_restart",
            "triggered_remediation_scale",
            "notify",
        ],
        [
            "triggered_remediation_scale",
            "notify",
            "triggered_remediation_restart",
        ],
        [
            "triggered_remediation_scale",
            "triggered_remediation_restart",
            "notify",
        ],
    ];
    let verdict = Verdict::withhold();
    let mut answers = Vec::new();
    let mut rendered = Vec::new();
    for order in orders {
        let rule = RuleOutcome::from_dispatched(order).expect("destinations");
        answers.push(Agreement::between(&verdict, &rule));
        let line = LedgerLine::build(&full_decision(), &rule, &envelope()).expect("a line");
        rendered.push(line.to_string());
    }
    assert!(
        answers.windows(2).all(|pair| pair[0] == pair[1]),
        "the answer moved with the arrival order"
    );
    assert!(
        rendered.windows(2).all(|pair| pair[0] == pair[1]),
        "the line moved with the arrival order"
    );

    // And the reason the answer cannot move: it is a function of two booleans, one of which is read
    // from a set.
    assert_eq!(answers[0], Agreement::Disagree(Disagreement::GateWithholds));
}

#[test]
fn a_verdict_that_says_two_things_at_once_cannot_exist() {
    // The action's label lives inside the verdict, so "withheld" and "would act, under this label"
    // are different values rather than two fields that can disagree.
    let acting = Verdict::act("restart").expect("an action label");
    assert_eq!(acting.action().map(|label| label.as_str()), Some("restart"));
    assert!(acting.would_act());
    assert!(Verdict::withhold().action().is_none());
    assert!(!Verdict::withhold().would_act());
    assert!(Verdict::unavailable().action().is_none());
    assert!(!Verdict::unavailable().is_available());

    // A label of none is a withholding spelled as an action, and a blank label is no verdict at all.
    for label in ["none", "None", ""] {
        let refusal: Refusal = Verdict::act(label).expect_err("not a label");
        assert_eq!(refusal.code(), "malformed_value");
        assert!(
            refusal.to_string().contains("action label"),
            "the refusal names the slot: {refusal}"
        );
    }
}
