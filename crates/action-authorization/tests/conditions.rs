//! The five conditions, one at a time, and the conjunction over them.
//!
//! Each condition is an independent reason to refuse: a test breaks exactly one and asserts that
//! the refusal names that one and that every other condition still held. That is what makes the
//! unlock conjunctive rather than a sequence of early returns.

mod support;

use action_authorization::{
    Check, GateVerdict, LastAction, Mode, Policy, Reading, Refusal, Request, Severity, State,
    Withheld, authorize,
};
use support::{ACTION, NOW, check, holding, policy, refusal, request_of, request_with, verdict};

/// The conditions that did not hold, in the crate's order.
fn broken_checks(outcome: &action_authorization::Outcome) -> Vec<Check> {
    Check::ORDER
        .into_iter()
        .filter(|check| outcome.checks().state(*check) != State::Held)
        .collect()
}

// --------------------------------------------------------------------------- #
// The conjunction
// --------------------------------------------------------------------------- #

// ported: tests/test_enforce_semantics.py::"happy: exactly one restart call"
#[test]
fn every_condition_holding_authorizes_the_action() {
    let outcome = authorize(&holding());
    assert!(outcome.is_authorized());
    assert_eq!(outcome.action(), Some(ACTION));
    assert_eq!(outcome.code(), "authorized");
    assert!(outcome.refusal().is_none());
    assert!(outcome.checks().is_authorized());
    for check in Check::ORDER {
        assert_eq!(outcome.checks().state(check), State::Held, "check {check}");
    }
    assert_eq!(
        outcome.checks().to_string(),
        "policy=held reported=held gate=held cooldown=held budget=held"
    );
}

// ported: tests/test_enforce_semantics.py::"gate check: count below cap may fire"
#[test]
fn each_condition_failing_alone_refuses_for_its_own_reason() {
    let cases: [(Check, Request, &str); 5] = [
        (
            Check::Policy,
            request_with(policy().with_remediation(false)),
            "policy_withheld",
        ),
        (
            Check::Reported,
            request_of(policy(), verdict(), Severity::Error),
            "reported_below_floor",
        ),
        (
            Check::Gate,
            request_of(policy(), GateVerdict::unavailable(), Severity::Critical),
            "gate_withheld",
        ),
        (
            Check::Cooldown,
            holding().with_last_action(Reading::known(LastAction::At(NOW - 60))),
            "cooldown_active",
        ),
        (
            Check::Budget,
            holding().with_actions_this_hour(Reading::known(3)),
            "budget_exhausted",
        ),
    ];

    for (condition, request, expected) in cases {
        let outcome = authorize(&request);
        assert!(
            !outcome.is_authorized(),
            "{condition} was expected to refuse"
        );
        assert_eq!(outcome.code(), expected, "{condition}");
        assert_eq!(check(&outcome), condition, "{condition}");
        assert_eq!(outcome.action(), None, "{condition}");
        // Exactly one condition failed: the other four are independent of it.
        assert_eq!(broken_checks(&outcome), vec![condition], "{condition}");
    }
}

#[test]
fn every_condition_is_named_by_the_order_the_crate_declares() {
    assert_eq!(
        Check::ORDER.map(Check::name),
        ["policy", "reported", "gate", "cooldown", "budget"]
    );
    assert_eq!(Check::ORDER.len(), 5);
}

// --------------------------------------------------------------------------- #
// 1. The policy grant
// --------------------------------------------------------------------------- #

// ported: tests/test_primary_input.py::"status withheld"
// ported: tests/test_primary_input.py::"reason names the missing authority"
#[test]
fn a_policy_without_gate_authority_grants_nothing() {
    for policy in [
        policy().with_authority(false),
        policy().with_shadow(true),
        policy().with_mode(Mode::Shadow),
        Policy::shadowed(ACTION),
        Policy::enforcing(ACTION)
            .with_max_actions_per_hour(3)
            .with_shadow(true),
    ] {
        let outcome = authorize(&request_with(policy.clone()));
        assert_eq!(outcome.code(), "policy_withheld", "{policy:?}");
        assert_eq!(
            refusal(&outcome),
            &Refusal::PolicyWithheld {
                cause: Withheld::AuthorityNotGranted
            }
        );
        assert_eq!(outcome.action(), None);
    }
}

// ported: tests/test_primary_input.py::"shipped policies are not the adoption" ("stays shadow")
#[test]
fn authority_needs_all_three_statements() {
    let base = || Policy::enforcing(ACTION);
    assert!(base().authority_granted());
    assert!(!base().with_authority(false).authority_granted());
    assert!(!base().with_shadow(true).authority_granted());
    assert!(!base().with_mode(Mode::Shadow).authority_granted());
    // A shadow flag with a non-enforcing mode is a shadow period twice over.
    assert!(
        !base()
            .with_shadow(true)
            .with_mode(Mode::Shadow)
            .authority_granted()
    );
}

// ported: tests/test_enforce_semantics.py::"remediation disabled: no restart even if the stub would approve"
#[test]
fn remediation_disabled_withholds_even_when_everything_else_agrees() {
    let outcome = authorize(&request_with(policy().with_remediation(false)));
    assert_eq!(
        refusal(&outcome),
        &Refusal::PolicyWithheld {
            cause: Withheld::RemediationDisabled
        }
    );
    assert!(outcome.checks().state(Check::Reported) == State::Held);
    assert!(outcome.checks().state(Check::Gate) == State::Held);
}

#[test]
fn a_policy_that_names_no_action_grants_nothing() {
    for action in ["", "none"] {
        let outcome = authorize(&request_with(
            Policy::enforcing(action).with_max_actions_per_hour(3),
        ));
        assert_eq!(
            refusal(&outcome),
            &Refusal::PolicyWithheld {
                cause: Withheld::NoTargetAction
            },
            "{action:?}"
        );
        assert_eq!(outcome.action(), None);
    }
}

#[test]
fn the_grant_is_answered_in_its_own_order() {
    // All three statements false: authority is the outermost, so it is the answer.
    let all_off = || {
        Policy::enforcing("")
            .with_authority(false)
            .with_remediation(false)
    };
    assert_eq!(all_off().withheld(), Some(Withheld::AuthorityNotGranted));
    // Authority restored: remediation is the next stratum.
    assert_eq!(
        all_off().with_authority(true).withheld(),
        Some(Withheld::RemediationDisabled)
    );
    // Both restored: the action is the last.
    assert_eq!(
        all_off()
            .with_authority(true)
            .with_remediation(true)
            .withheld(),
        Some(Withheld::NoTargetAction)
    );
    assert_eq!(
        Policy::enforcing(ACTION).withheld(),
        None,
        "a grant that holds answers no cause"
    );
}

#[test]
fn the_action_the_gate_is_judged_against_defaults_to_none() {
    // A policy that names no action is judged against `none`, so a verdict that itself says `none`
    // and reports its thresholds satisfied does not fail the gate condition. The policy condition
    // is checked first, so the refusal does not move; only the explanation does.
    let request = Request::new(
        Policy::enforcing("none").with_max_actions_per_hour(3),
        GateVerdict::satisfied("none"),
        Severity::Critical,
    )
    .at(NOW)
    .with_actions_this_hour(Reading::known(0))
    .with_last_action(Reading::known(LastAction::Never));

    assert_eq!(request.policy().judged_action(), "none");
    let outcome = authorize(&request);
    assert_eq!(outcome.code(), "policy_withheld");
    assert_eq!(outcome.checks().state(Check::Gate), State::Held);
}

#[test]
fn a_whitespace_only_action_is_still_an_action_the_policy_named() {
    // Kept from the reference: the action is compared as spelled, with no trimming.
    let policy = Policy::enforcing(" ").with_max_actions_per_hour(3);
    assert_eq!(policy.granted_action(), Some(" "));
    let outcome = authorize(&request_with(policy));
    assert!(!outcome.is_authorized());
    // The policy grant held; the gate's verdict named a different action.
    assert_eq!(outcome.code(), "gate_withheld");
    assert_eq!(outcome.checks().state(Check::Policy), State::Held);
}

// --------------------------------------------------------------------------- #
// 2. The reported floor
// --------------------------------------------------------------------------- #

// ported: tests/test_enforce_semantics.py::"reported error is not restarted just because the gate says critical"
#[test]
fn the_reported_floor_is_critical_and_the_gate_cannot_lower_it() {
    assert_eq!(Severity::FLOOR, Severity::Critical);
    assert_eq!(
        authorize(&holding()).action(),
        Some(ACTION),
        "a reported critical clears the floor"
    );

    for reported in [Severity::Error, Severity::Warning, Severity::Info] {
        // The gate agrees, the policy grants, the budget is open - and the floor still refuses.
        let outcome = authorize(&request_of(policy(), verdict(), reported));
        assert_eq!(outcome.code(), "reported_below_floor", "{reported}");
        assert_eq!(refusal(&outcome), &Refusal::ReportedBelowFloor { reported });
        assert_eq!(outcome.action(), None);
        assert_eq!(broken_checks(&outcome), vec![Check::Reported]);
    }
}

#[test]
fn the_floor_is_read_from_a_rank_and_not_from_the_declaration_order() {
    assert!(Severity::Critical.meets(Severity::FLOOR));
    assert!(!Severity::Error.meets(Severity::FLOOR));
    assert!(Severity::Critical.rank() > Severity::Error.rank());
    assert!(Severity::Error.rank() > Severity::Warning.rank());
    assert!(Severity::Warning.rank() > Severity::Info.rank());
}

#[test]
fn a_severity_that_cannot_be_placed_does_not_reach_the_floor() {
    assert_eq!(Severity::from_name("critical"), Some(Severity::Critical));
    assert_eq!(Severity::from_name("error"), Some(Severity::Error));
    assert_eq!(Severity::from_name("CRITICAL"), None);
    assert_eq!(Severity::from_name("fatal"), None);
    assert_eq!(Severity::from_name(""), None);
}

// --------------------------------------------------------------------------- #
// 3. The gate's verdict
// --------------------------------------------------------------------------- #

// ported: tests/test_enforce_semantics.py::"model contradicts policy"
#[test]
fn a_verdict_for_another_action_does_not_carry_the_grant() {
    let outcome = authorize(&request_of(
        policy(),
        GateVerdict::satisfied("scale_out"),
        Severity::Critical,
    ));
    assert_eq!(outcome.code(), "gate_withheld");
    assert_eq!(
        refusal(&outcome),
        &Refusal::GateWithheld {
            cause: action_authorization::GateWithheld::OtherAction {
                granted: ACTION.to_owned(),
                named: "scale_out".to_owned(),
            }
        }
    );
    assert_eq!(outcome.action(), None);
}

#[test]
fn a_verdict_that_withheld_does_not_carry_the_grant() {
    let withheld = GateVerdict::satisfied(ACTION).with_satisfied(false);
    let outcome = authorize(&request_of(policy(), withheld, Severity::Critical));
    assert_eq!(outcome.code(), "gate_withheld");
    assert_eq!(
        refusal(&outcome),
        &Refusal::GateWithheld {
            cause: action_authorization::GateWithheld::NotSatisfied
        }
    );
}

#[test]
fn a_verdict_that_reports_itself_satisfied_without_naming_an_action_does_not_carry_it() {
    let unnamed = GateVerdict::satisfied(ACTION).with_action("");
    let outcome = authorize(&request_of(policy(), unnamed, Severity::Critical));
    // An empty name is a name, and it is not the one the policy grants.
    assert_eq!(outcome.code(), "gate_withheld");
}

#[test]
fn the_gate_causes_are_answered_widest_first() {
    let unavailable = GateVerdict::unavailable();
    assert_eq!(
        unavailable.withheld_because(ACTION),
        Some(action_authorization::GateWithheld::Unavailable)
    );
    // Unavailable outranks every other cause, even a satisfied verdict for another action.
    let contradictory = GateVerdict::satisfied("scale_out").with_available(false);
    assert_eq!(
        contradictory.withheld_because(ACTION),
        Some(action_authorization::GateWithheld::Unavailable)
    );
    assert_eq!(
        GateVerdict::satisfied(ACTION).withheld_because(ACTION),
        None
    );
}

// --------------------------------------------------------------------------- #
// 4. The cooldown
// --------------------------------------------------------------------------- #

// ported: tests/test_enforce_semantics.py::"happy: exactly one restart call"
#[test]
fn a_cooldown_inside_its_window_refuses() {
    let outcome = authorize(&holding().with_last_action(Reading::known(LastAction::At(NOW - 60))));
    assert_eq!(outcome.code(), "cooldown_active");
    assert_eq!(
        refusal(&outcome),
        &Refusal::CooldownActive {
            elapsed: 60,
            window: 3600
        }
    );
    assert_eq!(outcome.action(), None);
    assert_eq!(broken_checks(&outcome), vec![Check::Cooldown]);
}

#[test]
fn a_cooldown_window_that_has_passed_holds() {
    // Exactly at the window the cooldown has passed: the comparison is strictly inside.
    for elapsed in [3600, 3601, 86_400] {
        let outcome =
            authorize(&holding().with_last_action(Reading::known(LastAction::At(NOW - elapsed))));
        assert!(outcome.is_authorized(), "{elapsed}s after the last action");
    }
}

#[test]
fn a_scope_that_never_acted_has_no_cooldown_in_force() {
    let outcome = authorize(&holding().with_last_action(Reading::known(LastAction::Never)));
    assert!(outcome.is_authorized());
    assert_eq!(outcome.checks().state(Check::Cooldown), State::Held);
}

#[test]
fn a_zero_window_is_no_cooldown() {
    let policy = Policy::enforcing(ACTION)
        .with_max_actions_per_hour(3)
        .with_cooldown_seconds(0);
    let outcome =
        authorize(&request_with(policy).with_last_action(Reading::known(LastAction::At(NOW))));
    assert!(outcome.is_authorized());
}

#[test]
fn an_instant_in_the_future_keeps_the_cooldown_in_force() {
    let outcome = authorize(&holding().with_last_action(Reading::known(LastAction::At(NOW + 600))));
    assert_eq!(
        refusal(&outcome),
        &Refusal::CooldownActive {
            elapsed: 0,
            window: 3600
        }
    );
}

#[test]
fn a_policy_with_no_cooldown_window_never_asks_for_one() {
    let policy = Policy::enforcing(ACTION).with_max_actions_per_hour(3);
    // Even an unread count cannot matter when no window is declared.
    let outcome = authorize(&request_with(policy).with_last_action(Reading::unread()));
    assert!(outcome.is_authorized());
    assert_eq!(outcome.checks().state(Check::Cooldown), State::Held);
}

// --------------------------------------------------------------------------- #
// 5. The budget
// --------------------------------------------------------------------------- #

// ported: tests/test_enforce_semantics.py::"gate check: count == cap does not fire"
#[test]
fn a_count_at_the_cap_refuses() {
    let outcome = authorize(&holding().with_actions_this_hour(Reading::known(3)));
    assert_eq!(outcome.code(), "budget_exhausted");
    assert_eq!(
        refusal(&outcome),
        &Refusal::BudgetExhausted { count: 3, cap: 3 }
    );
    assert_eq!(outcome.action(), None);
    assert_eq!(broken_checks(&outcome), vec![Check::Budget]);
}

// ported: tests/test_enforce_semantics.py::"router: budget exhausted withholds the restart"
#[test]
fn a_count_past_the_cap_refuses_with_the_measured_number() {
    let outcome = authorize(&holding().with_actions_this_hour(Reading::known(9)));
    assert_eq!(
        refusal(&outcome),
        &Refusal::BudgetExhausted { count: 9, cap: 3 }
    );
}

// ported: tests/test_enforce_semantics.py::"gate check: count below cap may fire"
#[test]
fn a_count_below_the_cap_holds() {
    for count in [0, 1, 2] {
        let outcome = authorize(&holding().with_actions_this_hour(Reading::known(count)));
        assert!(outcome.is_authorized(), "count {count} of 3");
    }
}

#[test]
fn a_cap_of_zero_refuses_a_count_of_zero() {
    let policy = Policy::enforcing(ACTION).with_max_actions_per_hour(0);
    let outcome = authorize(&request_with(policy).with_actions_this_hour(Reading::known(0)));
    assert_eq!(
        refusal(&outcome),
        &Refusal::BudgetExhausted { count: 0, cap: 0 }
    );
}

// --------------------------------------------------------------------------- #
// The answer is one action, from the policy
// --------------------------------------------------------------------------- #

#[test]
fn the_action_is_the_one_the_policy_grants() {
    let policy = Policy::enforcing("drain_pool").with_max_actions_per_hour(3);
    let request = request_of(
        policy,
        GateVerdict::satisfied("drain_pool"),
        Severity::Critical,
    );
    let outcome = authorize(&request);
    assert_eq!(outcome.action(), Some("drain_pool"));
    assert_eq!(outcome.checks().action(), Some("drain_pool"));
    assert_eq!(outcome.to_string(), "authorized: drain_pool");
}
