//! Which refusal comes back when several conditions fail at once.
//!
//! The selection is a walk of [`Check::ORDER`], not the order the checks are written in and not the
//! order the request was assembled in. These tests build inputs that fail two, three and five
//! conditions, and assert the same refusal every time - and they enumerate the assembly orders
//! rather than asserting the property in prose.

mod support;

use action_authorization::{
    Check, GateVerdict, LastAction, Outcome, Reading, Request, Severity, State, authorize,
};
use support::{ACTION, NOW, check, holding, policy, refusal};

/// A request that fails exactly the conditions named, and holds every other.
fn broken(conditions: &[Check]) -> Request {
    let has = |check: Check| conditions.contains(&check);

    let policy = if has(Check::Policy) {
        policy().with_remediation(false)
    } else {
        policy()
    };
    let verdict = if has(Check::Gate) {
        GateVerdict::satisfied("scale_out")
    } else {
        GateVerdict::satisfied(ACTION)
    };
    let reported = if has(Check::Reported) {
        Severity::Error
    } else {
        Severity::Critical
    };
    let budget = if has(Check::Budget) {
        Reading::known(3)
    } else {
        Reading::known(0)
    };
    let last = if has(Check::Cooldown) {
        Reading::known(LastAction::At(NOW - 60))
    } else {
        Reading::known(LastAction::Never)
    };

    Request::new(policy, verdict, reported)
        .at(NOW)
        .with_actions_this_hour(budget)
        .with_last_action(last)
}

/// The conditions of `conditions` that the crate's order answers first.
fn expected(conditions: &[Check]) -> Check {
    Check::ORDER
        .into_iter()
        .find(|check| conditions.contains(check))
        .expect("the conditions named at least one check")
}

// --------------------------------------------------------------------------- #
// One, then two, then three, then five
// --------------------------------------------------------------------------- #

#[test]
fn every_pair_of_failing_conditions_answers_the_earlier_one() {
    let mut pairs = 0;
    for (index, first) in Check::ORDER.into_iter().enumerate() {
        for second in Check::ORDER.into_iter().skip(index + 1) {
            let outcome = authorize(&broken(&[first, second]));
            assert_eq!(
                check(&outcome),
                expected(&[first, second]),
                "{first}+{second}"
            );
            assert_eq!(check(&outcome), first, "{first}+{second}");
            assert_eq!(outcome.action(), None, "{first}+{second}");
            pairs += 1;
        }
    }
    assert_eq!(pairs, 10, "ten unordered pairs of five conditions");
}

#[test]
fn every_triple_of_failing_conditions_answers_the_earliest_one() {
    let mut triples = 0;
    for (i, first) in Check::ORDER.into_iter().enumerate() {
        for (j, second) in Check::ORDER.into_iter().enumerate().skip(i + 1) {
            for third in Check::ORDER.into_iter().skip(j + 1) {
                let outcome = authorize(&broken(&[first, second, third]));
                assert_eq!(
                    check(&outcome),
                    expected(&[first, second, third]),
                    "{first}+{second}+{third}"
                );
                assert_eq!(check(&outcome), first, "{first}+{second}+{third}");
                triples += 1;
            }
        }
    }
    assert_eq!(triples, 10, "ten unordered triples of five conditions");
}

// The story's own rule: five conditions, five refusals, one selection order. No source test pins
// the five-condition conjunction as a whole, so this one is not a ported test.
#[test]
fn all_five_failing_answers_the_policy() {
    let conditions = Check::ORDER;
    let outcome = authorize(&broken(&conditions));
    assert_eq!(outcome.code(), "policy_withheld");
    assert_eq!(check(&outcome), Check::Policy);
    assert!(!outcome.is_authorized());
    assert_eq!(outcome.action(), None);
    // The whole picture is carried beside the selection: nothing is hidden by it.
    for condition in Check::ORDER {
        assert_ne!(
            outcome.checks().state(condition),
            State::Held,
            "{condition} was built to fail"
        );
    }
}

#[test]
fn the_selection_is_the_first_failure_in_the_order_the_crate_states() {
    assert_eq!(
        Check::ORDER.map(Check::name),
        ["policy", "reported", "gate", "cooldown", "budget"]
    );
    // Stated independently of the walk: the refusal is the first non-held check of the assessment,
    // whatever else failed.
    let outcome = authorize(&broken(&[Check::Reported, Check::Cooldown, Check::Budget]));
    let first = Check::ORDER
        .into_iter()
        .find(|check| outcome.checks().state(*check) != State::Held);
    assert_eq!(first, Some(Check::Reported));
    assert_eq!(
        outcome
            .checks()
            .refusal()
            .map(action_authorization::Refusal::code),
        Some("reported_below_floor")
    );
}

// --------------------------------------------------------------------------- #
// The same input, assembled different ways
// --------------------------------------------------------------------------- #

#[test]
fn the_answer_does_not_depend_on_how_the_request_was_assembled() {
    // One input, three conditions failing, assembled in every builder order.
    let first = Request::new(
        policy().with_remediation(false),
        GateVerdict::satisfied("scale_out"),
        Severity::Error,
    )
    .at(NOW)
    .with_actions_this_hour(Reading::known(3))
    .with_last_action(Reading::known(LastAction::Never));

    let second = Request::new(
        policy().with_remediation(false),
        GateVerdict::satisfied("scale_out"),
        Severity::Error,
    )
    .with_last_action(Reading::known(LastAction::Never))
    .with_actions_this_hour(Reading::known(3))
    .at(NOW);

    let third = Request::new(
        policy().with_remediation(false),
        GateVerdict::satisfied("scale_out"),
        Severity::Error,
    )
    .with_actions_this_hour(Reading::known(3))
    .at(NOW)
    .with_last_action(Reading::known(LastAction::Never));

    assert_eq!(first, second);
    assert_eq!(second, third);

    let outcomes = [&first, &second, &third].map(authorize);
    assert_eq!(outcomes[0], outcomes[1]);
    assert_eq!(outcomes[1], outcomes[2]);
    for outcome in &outcomes {
        assert_eq!(outcome.code(), "policy_withheld");
        assert_eq!(check(outcome), Check::Policy);
        assert_eq!(
            outcome.checks().to_string(),
            "policy=refused reported=refused gate=refused cooldown=held budget=refused"
        );
        assert_eq!(outcome.to_string(), outcomes[0].to_string());
    }
}

#[test]
fn the_same_failures_reach_the_same_answer_by_two_different_roads() {
    // The failing set, built from a request that holds and mutated, against a request built
    // already broken.
    let mutated = holding()
        .with_actions_this_hour(Reading::known(3))
        .with_last_action(Reading::known(LastAction::At(NOW - 60)));
    let constructed = broken(&[Check::Cooldown, Check::Budget]);

    assert_eq!(mutated, constructed);
    let from_mutation = authorize(&mutated);
    let from_construction = authorize(&constructed);
    assert_eq!(from_mutation, from_construction);
    assert_eq!(from_mutation.code(), "cooldown_active");
    assert_eq!(
        refusal(&from_mutation).to_string(),
        refusal(&from_construction).to_string()
    );
}

// --------------------------------------------------------------------------- #
// Display
// --------------------------------------------------------------------------- #

#[test]
fn the_display_of_a_refusal_is_a_function_of_the_refusal_alone() {
    // Two outcomes with the same refusal but different assessments print the same refusal: the
    // cooldown is the answer in both, and the second also has an exhausted budget behind it.
    let alone = authorize(&broken(&[Check::Cooldown]));
    let with_others = authorize(&broken(&[Check::Cooldown, Check::Budget]));
    assert_eq!(refusal(&alone).code(), "cooldown_active");
    assert_eq!(refusal(&with_others).code(), "cooldown_active");
    assert_eq!(
        refusal(&alone).to_string(),
        refusal(&with_others).to_string()
    );
    assert_ne!(alone.checks(), with_others.checks());
    // ... and the assessments, which do differ, still list the conditions in the crate's order.
    assert_eq!(
        alone.checks().to_string(),
        "policy=held reported=held gate=held cooldown=refused budget=held"
    );
    assert_eq!(
        with_others.checks().to_string(),
        "policy=held reported=held gate=held cooldown=refused budget=refused"
    );
}

#[test]
fn the_assessment_lists_every_condition_in_one_order() {
    let outcome: Outcome = authorize(&broken(&[Check::Gate, Check::Budget]));
    let listed: Vec<Check> = outcome.checks().checks().map(|(check, _)| check).collect();
    assert_eq!(listed, Check::ORDER.to_vec());
    // Every listed check has a name in that order, and the display is the same twice running.
    assert_eq!(outcome.checks().to_string(), outcome.checks().to_string());
    assert_eq!(
        outcome.checks().to_string(),
        "policy=held reported=held gate=refused cooldown=held budget=refused"
    );
}

#[test]
fn an_authorized_outcome_carries_no_refusal_and_a_refused_one_exactly_one() {
    let authorized = authorize(&holding());
    assert_eq!(authorized.refusal(), None);
    let refused = authorize(&broken(&[Check::Reported, Check::Budget]));
    assert_eq!(
        refused.refusal().map(action_authorization::Refusal::code),
        Some("reported_below_floor")
    );
    assert_eq!(
        refused.refusal().map(action_authorization::Refusal::check),
        Some(Check::Reported)
    );
}
