//! Unknown is never zero.
//!
//! Every arm where the measured side fails to arrive refuses, and each refuses with a code of its
//! own so a caller can tell "nothing spent" from "nobody answered". The reference had no such
//! state - a store it could not read answered zero, or answered "no cooldown" - and that is the
//! one thing this port refuses to reproduce. Each test below holds a measured zero beside an unread
//! reading so the two answers are visible on the same line.

mod support;

use action_authorization::{
    Check, GateVerdict, LastAction, Outcome, Policy, Reading, Refusal, Request, Severity, State,
    authorize,
};
use support::{ACTION, NOW, check, holding, policy, refusal, request_of, request_with};

/// A request against a policy with a one hour cooldown window, so the cooldown is in play.
fn with_cooldown() -> Request {
    request_with(policy())
}

// --------------------------------------------------------------------------- #
// The budget count
// --------------------------------------------------------------------------- #

// ported: tests/test_enforce_semantics.py::"file counter: first call fires once"
#[test]
fn a_measured_zero_budget_authorizes_and_an_unread_one_does_not() {
    let measured = authorize(&holding().with_actions_this_hour(Reading::known(0)));
    assert!(measured.is_authorized(), "a store that answered zero");

    let unread = authorize(&holding().with_actions_this_hour(Reading::unread()));
    assert!(!unread.is_authorized(), "a store that did not answer");
    assert_eq!(unread.code(), "budget_unread");
    assert_eq!(refusal(&unread), &Refusal::BudgetUnread { cap: 3 });
    assert_eq!(unread.action(), None);
    assert!(unread.checks().state(Check::Budget) == State::Unknown);
    assert_eq!(
        unread.checks().to_string(),
        "policy=held reported=held gate=held cooldown=held budget=unknown"
    );
}

#[test]
fn an_unread_budget_is_not_the_same_fact_as_an_exhausted_one() {
    let unread = authorize(&holding().with_actions_this_hour(Reading::unread()));
    let exhausted = authorize(&holding().with_actions_this_hour(Reading::known(3)));
    assert!(!unread.is_authorized() && !exhausted.is_authorized());
    assert!(refusal(&unread).is_unknown());
    assert!(!refusal(&exhausted).is_unknown());
    assert_ne!(unread.code(), exhausted.code());
}

// ported: tests/test_enforce_semantics.py::"gate check: a missing cap is not assumed unlimited"
#[test]
fn a_cap_the_policy_never_declared_is_not_an_unlimited_cap() {
    let policy = Policy::enforcing(ACTION);
    assert_eq!(policy.max_actions_per_hour(), None);
    let outcome = authorize(&request_with(policy).with_actions_this_hour(Reading::known(0)));
    assert_eq!(outcome.code(), "budget_cap_missing");
    assert_eq!(refusal(&outcome), &Refusal::BudgetCapMissing);
    assert_eq!(outcome.action(), None);
    // The cap is a policy defect, not a store that went quiet, and it is not an unread count.
    assert!(!refusal(&outcome).is_unknown());
    assert_eq!(outcome.checks().state(Check::Budget), State::Refused);
}

// ported: tests/test_enforce_semantics.py::"router: a missing cap is not assumed unlimited"
#[test]
fn an_undeclared_cap_is_answered_before_an_unread_count() {
    // Both arms of the budget are missing at once: the undeclared cap is the answer, because it is
    // the fact a human can act on.
    let request = Request::new(
        Policy::enforcing(ACTION),
        GateVerdict::satisfied(ACTION),
        Severity::Critical,
    )
    .at(NOW);
    let outcome = authorize(&request);
    assert_eq!(outcome.code(), "budget_cap_missing");
}

// --------------------------------------------------------------------------- #
// The cooldown count
// --------------------------------------------------------------------------- #

#[test]
fn a_measured_never_authorizes_and_an_unread_cooldown_does_not() {
    // The store looked and found nothing: no cooldown can be in force.
    let measured = authorize(&with_cooldown().with_last_action(Reading::known(LastAction::Never)));
    assert!(measured.is_authorized());

    // The store said nothing at all. A cooldown may well be in force, and this crate will not
    // assume it is not.
    let unread = authorize(&with_cooldown().with_last_action(Reading::unread()));
    assert!(!unread.is_authorized());
    assert_eq!(unread.code(), "cooldown_unread");
    assert_eq!(refusal(&unread), &Refusal::CooldownUnread { window: 3600 });
    assert!(refusal(&unread).is_unknown());
    assert_eq!(unread.checks().state(Check::Cooldown), State::Unknown);
    assert_eq!(unread.action(), None);
}

#[test]
fn the_three_cooldown_facts_stay_three() {
    assert_eq!(LastAction::Never.instant(), None);
    assert_eq!(LastAction::At(NOW).instant(), Some(NOW));
    assert!(Reading::<LastAction>::unread().is_unread());
    assert_eq!(Reading::known(LastAction::Never).to_string(), "known never");
    assert_eq!(Reading::<LastAction>::unread().to_string(), "unread");
}

// --------------------------------------------------------------------------- #
// The gate's verdict
// --------------------------------------------------------------------------- #

#[test]
fn an_absent_judgment_is_not_an_agreeing_one() {
    let outcome = authorize(&request_of(
        policy(),
        GateVerdict::unavailable(),
        Severity::Critical,
    ));
    assert!(!outcome.is_authorized());
    assert_eq!(outcome.code(), "gate_withheld");
    assert_eq!(
        refusal(&outcome),
        &Refusal::GateWithheld {
            cause: action_authorization::GateWithheld::Unavailable
        }
    );
    // A verdict that never arrived is not a decision against the action: the condition could not
    // be decided, and it refuses on that ground.
    assert_eq!(outcome.checks().state(Check::Gate), State::Unknown);
    assert!(refusal(&outcome).is_unknown());
}

// --------------------------------------------------------------------------- #
// Readings, and what a default one says
// --------------------------------------------------------------------------- #

#[test]
fn a_default_reading_is_unread_and_not_a_zero() {
    let reading: Reading<u64> = Reading::default();
    assert!(reading.is_unread());
    assert_eq!(reading.value(), None);
    assert!(!reading.is_known());
    assert_eq!(reading.to_string(), "unread");
    assert_eq!(Reading::known(0).to_string(), "known 0");
    assert_ne!(Reading::<u64>::default(), Reading::known(0));
}

#[test]
fn a_request_that_states_no_readings_refuses() {
    let request = Request::new(policy(), GateVerdict::satisfied(ACTION), Severity::Critical);
    assert!(request.actions_this_hour().is_unread());
    assert!(request.last_action().is_unread());
    let outcome: Outcome = authorize(&request);
    // The policy declares a cooldown window, so the unread cooldown is the first measured arm: the
    // cooldown condition is asked before the budget in the crate's order.
    assert_eq!(outcome.code(), "cooldown_unread");
    assert_eq!(check(&outcome), Check::Cooldown);
    assert_eq!(outcome.action(), None);
}

#[test]
fn every_unknown_arm_names_itself() {
    let cases: [(&str, Refusal); 2] = [
        ("budget_unread", Refusal::BudgetUnread { cap: 3 }),
        ("cooldown_unread", Refusal::CooldownUnread { window: 3600 }),
    ];
    for (code, refusal) in cases {
        assert_eq!(refusal.code(), code);
        assert!(refusal.is_unknown(), "{code}");
    }
}
