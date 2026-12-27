//! The decision, arm by arm: the four ways one system is decided, and the aggregate over them.
//!
//! Every arm the crate documents is one test here, and the rule the story turns on - unknown is
//! never converged - is asserted in each of the two ways a system can end up unknown.

mod support;

use converge_kernel::{
    Decision, Fault, Manifest, Observation, Operation, SystemOutcome, Verdict, decide,
};
use support::{Observer, announcement, build, desired, ids, procedure};

/// Two systems, one with a required field and one without.
fn two_systems() -> Manifest {
    build(
        &[
            ("cache", desired("cache", &["endpoint"], "cache.provision")),
            ("queue", desired("queue", &[], "queue.provision")),
        ],
        &[
            (
                "cache.provision",
                procedure("cache.provision", Operation::Provision)
                    .with_announcements([announcement("tenant.cache.created")]),
            ),
            (
                "queue.provision",
                procedure("queue.provision", Operation::Provision),
            ),
        ],
    )
}

// ported: tests/test_converge.py::test_reports_every_system_converged
#[test]
fn a_present_system_with_every_field_converges() {
    let observer = Observer::new()
        .answering(
            "cache",
            Observation::present(ids(&[("endpoint", "cache.internal:6379")])),
        )
        .answering("queue", Observation::present(ids(&[])));

    let decision = decide(&two_systems(), &observer);
    assert_eq!(decision.verdict(), Verdict::Converged);
    assert!(decision.converged());
    assert_eq!(decision.converged_systems(), ["cache", "queue"]);
    assert!(decision.failed_systems().is_empty());
    assert!(decision.unknown_systems().is_empty());
}

#[test]
fn a_present_system_missing_a_field_fails_and_names_it() {
    let observer = Observer::new()
        .answering("cache", Observation::present(ids(&[("endpoint", "")])))
        .answering("queue", Observation::present(ids(&[])));

    let decision = decide(&two_systems(), &observer);
    assert_eq!(decision.verdict(), Verdict::Failed);
    assert_eq!(decision.failed_systems(), ["cache"]);
    let outcome = decision.outcome("cache").expect("a declared system");
    assert_eq!(outcome.missing_fields(), ["endpoint"]);
    assert!(outcome.fault().is_none());
}

// ported: tests/test_reconcile.py::test_actually_missing_is_still_drift_and_heals
#[test]
fn an_absent_system_fails() {
    let observer = Observer::new()
        .answering("cache", Observation::absent())
        .answering("queue", Observation::present(ids(&[])));

    let decision = decide(&two_systems(), &observer);
    assert_eq!(decision.verdict(), Verdict::Failed);
    assert_eq!(decision.failed_systems(), ["cache"]);
    let outcome = decision.outcome("cache").expect("a declared system");
    assert!(
        outcome.missing_fields().is_empty(),
        "an absent system has no field list: nothing was checked"
    );
}

// ported: tests/test_reconcile.py::test_unreachable_is_not_reported_as_drift
#[test]
fn an_unobserved_system_is_unknown_and_never_converged() {
    let observer = Observer::new()
        .answering("cache", Observation::unknown())
        .answering("queue", Observation::present(ids(&[])));

    let decision = decide(&two_systems(), &observer);
    assert_eq!(decision.verdict(), Verdict::Unknown);
    assert!(!decision.converged(), "unknown was read as converged");
    assert_eq!(decision.unknown_systems(), ["cache"]);
    assert!(decision.failed_systems().is_empty());
    assert_eq!(
        decision.converged_systems(),
        ["queue"],
        "the observed systems are still reported; the aggregate is what refuses"
    );
}

// ported: tests/test_converge.py::test_unknown_systems_not_healed
#[test]
fn an_erroring_observation_is_unknown_and_never_converged() {
    let observer = Observer::new()
        .erroring(
            "cache",
            Fault::detailed("unreachable", "connection refused").expect("a fault"),
        )
        .answering("queue", Observation::present(ids(&[])));

    let decision = decide(&two_systems(), &observer);
    assert_eq!(decision.verdict(), Verdict::Unknown);
    assert!(!decision.converged());
    assert_eq!(decision.unknown_systems(), ["cache"]);
    let outcome = decision.outcome("cache").expect("a declared system");
    assert_eq!(
        outcome.fault().map(Fault::code),
        Some("unreachable"),
        "an erroring observation leaves the fault on the record"
    );
    assert!(outcome.missing_fields().is_empty());
}

#[test]
fn an_system_with_no_declared_fields_still_has_to_be_observed() {
    let observer = Observer::new().answering("queue", Observation::present(ids(&[])));
    let manifest = build(
        &[("queue", desired("queue", &[], "queue.provision"))],
        &[(
            "queue.provision",
            procedure("queue.provision", Operation::Provision),
        )],
    );
    let decision = decide(&manifest, &observer);
    assert_eq!(decision.verdict(), Verdict::Converged);

    let unobserved = decide(&manifest, &Observer::new());
    assert_eq!(unobserved.verdict(), Verdict::Unknown);
    assert!(!unobserved.converged());
}

#[test]
fn a_manifest_that_declares_nothing_converges_nothing() {
    let observer = Observer::new();
    let decision = decide(&Manifest::new(), &observer);
    assert_eq!(decision.verdict(), Verdict::Unknown);
    assert!(!decision.converged());
    assert!(decision.outcomes().is_empty());
    assert!(decision.unknown_systems().is_empty());
    // The observer was not asked anything, because nothing was declared.
    assert!(observer.asked().is_empty());
}

// ported: tests/test_reconcile.py::test_a_failing_system_does_not_abort_the_sweep
#[test]
fn an_erroring_system_does_not_stop_the_others_being_decided() {
    let observer = Observer::new()
        .answering("cache", Observation::present(ids(&[("endpoint", "x")])))
        .erroring("queue", Fault::new("unreachable").expect("a fault"));
    let decision = decide(&two_systems(), &observer);

    assert_eq!(decision.outcomes().len(), 2, "both systems were decided");
    assert_eq!(decision.converged_systems(), ["cache"]);
    assert_eq!(decision.unknown_systems(), ["queue"]);
    assert_eq!(
        decision.verdict(),
        Verdict::Unknown,
        "and neither is converged"
    );
}

#[test]
fn a_known_failure_outranks_an_unanswered_question() {
    let observer = Observer::new()
        .answering("cache", Observation::absent())
        .answering("queue", Observation::unknown());
    let decision = decide(&two_systems(), &observer);
    assert_eq!(decision.verdict(), Verdict::Failed);
    assert_eq!(decision.failed_systems(), ["cache"]);
    assert_eq!(decision.unknown_systems(), ["queue"]);
    assert!(!decision.converged());
}

#[test]
fn every_declared_system_is_observed_exactly_once_in_ascending_order() {
    let observer = Observer::new();
    let decision = decide(&two_systems(), &observer);
    assert_eq!(observer.asked(), ["cache", "queue"]);
    assert_eq!(
        decision
            .outcomes()
            .iter()
            .map(SystemOutcome::system)
            .collect::<Vec<&str>>(),
        ["cache", "queue"]
    );
}

#[test]
fn a_verdict_reads_its_own_spelling() {
    assert_eq!(Verdict::Converged.as_str(), "converged");
    assert_eq!(Verdict::Failed.as_str(), "failed");
    assert_eq!(Verdict::Unknown.as_str(), "unknown");
    assert!(Verdict::Converged.is_converged());
    assert!(!Verdict::Failed.is_converged());
    assert!(!Verdict::Unknown.is_converged());
    assert_eq!(Verdict::default(), Verdict::Unknown);
}

#[test]
fn an_observation_reads_its_own_value() {
    assert!(Observation::present(ids(&[("a", "b")])).is_present());
    assert!(Observation::absent().is_absent());
    assert!(Observation::unknown().is_unknown());
    assert_eq!(Observation::absent().identifiers(), None);
    assert_eq!(Observation::unknown().identifiers(), None);
    assert_eq!(
        Observation::present(ids(&[("a", "b")]))
            .identifiers()
            .expect("identifiers")
            .get("a")
            .map(String::as_str),
        Some("b")
    );
}

#[test]
fn the_decision_displays_its_shape() {
    let observer = Observer::new()
        .answering("cache", Observation::present(ids(&[("endpoint", "x")])))
        .answering("queue", Observation::absent());
    let decision: Decision = decide(&two_systems(), &observer);
    assert_eq!(
        decision.to_string(),
        "failed (1 converged, 1 failed, 0 unknown)"
    );
    assert_eq!(decision.outcomes().len(), 2);
}
