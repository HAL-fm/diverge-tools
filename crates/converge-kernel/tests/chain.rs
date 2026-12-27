//! Chains: confirmed from the record, in the order the module states, and never by running anything.
//!
//! The seam counter in these tests is not a formality. A confirmation path that reached for a seam
//! would show up as a call, and the whole point of the rule is that it cannot: the crate is handed
//! records and answers from them.

mod support;

use converge_kernel::{
    ChainOutcome, ChainRefusal, Evidence, Manifest, Observation, Operation, Records, Refusal,
    Verdict, confirm_chains, confirm_one, run_provision,
};
use support::{Provisioner, announcement, build, desired, ids, procedure};

/// One system, one parent, one chain.
fn chained() -> Manifest {
    build(
        &[("cache", desired("cache", &["endpoint"], "cache.provision"))],
        &[
            (
                "cache.provision",
                procedure("cache.provision", Operation::Provision)
                    .with_announcements([announcement("tenant.cache.created")])
                    .with_chain(["cache.creds.vend"]),
            ),
            (
                "cache.creds.vend",
                procedure("cache.creds.vend", Operation::Observe)
                    .with_announcements([announcement("tenant.cache.creds.vended")]),
            ),
        ],
    )
}

fn converged_parent() -> Records {
    Records::holding("cache", "cache.provision", Verdict::Converged)
}

#[test]
fn a_converged_parent_confirms_its_chain_without_running_it() {
    let seams = Provisioner::new().answering("cache", ids(&[("endpoint", "x")]));
    let confirmations = confirm_chains(&chained(), &converged_parent());

    assert_eq!(confirmations.len(), 1);
    let confirmation = &confirmations[0];
    assert_eq!(confirmation.system(), "cache");
    assert_eq!(confirmation.parent(), "cache.provision");
    assert_eq!(confirmation.target(), "cache.creds.vend");
    assert!(confirmation.confirmed());
    assert_eq!(confirmation.evidence(), Some(Evidence::ConvergedParent));
    assert_eq!(confirmation.refusal(), None);
    assert_eq!(
        seams.calls(),
        0,
        "confirmation must not ask a provision seam for anything"
    );
}

#[test]
fn a_converged_target_confirms_on_its_own_record() {
    let mut records = converged_parent();
    records
        .record_transition("cache", "cache.creds.vend", Verdict::Converged)
        .expect("a record");
    let confirmations = confirm_chains(&chained(), &records);
    assert_eq!(
        confirmations[0].evidence(),
        Some(Evidence::RecordedTarget),
        "the target's own record is the stronger evidence, and is preferred"
    );
}

#[test]
fn a_recorded_target_that_did_not_converge_is_not_confirmed() {
    let mut records = converged_parent();
    records
        .record_transition("cache", "cache.creds.vend", Verdict::Failed)
        .expect("a record");
    let confirmations = confirm_chains(&chained(), &records);
    assert!(!confirmations[0].confirmed());
    assert_eq!(
        confirmations[0].refusal(),
        Some(ChainRefusal::TargetNotConverged),
        "a target that says it failed outranks a parent that says it succeeded"
    );
}

#[test]
fn a_parent_that_did_not_converge_does_not_confirm_its_chain() {
    let records = Records::holding("cache", "cache.provision", Verdict::Failed);
    let confirmations = confirm_chains(&chained(), &records);
    assert!(!confirmations[0].confirmed());
    assert_eq!(
        confirmations[0].refusal(),
        Some(ChainRefusal::ParentNotConverged)
    );
}

#[test]
fn no_record_at_all_confirms_nothing() {
    let confirmations = confirm_chains(&chained(), &Records::new());
    assert!(!confirmations[0].confirmed());
    assert_eq!(confirmations[0].refusal(), Some(ChainRefusal::NoRecord));
}

#[test]
fn an_observation_that_is_absent_vetoes_a_converged_record() {
    let mut records = converged_parent();
    records
        .record_observation("cache", Observation::absent())
        .expect("an observation");
    let confirmations = confirm_chains(&chained(), &records);
    assert!(!confirmations[0].confirmed());
    assert_eq!(
        confirmations[0].refusal(),
        Some(ChainRefusal::ObservedAbsent)
    );
}

#[test]
fn an_observation_that_is_unknown_vetoes_a_converged_record() {
    let mut records = converged_parent();
    records
        .record_observation("cache", Observation::unknown())
        .expect("an observation");
    let confirmations = confirm_chains(&chained(), &records);
    assert!(!confirmations[0].confirmed());
    assert_eq!(
        confirmations[0].refusal(),
        Some(ChainRefusal::ObservedUnknown)
    );
}

#[test]
fn an_observation_that_is_present_does_not_veto_anything() {
    let mut records = converged_parent();
    records
        .record_observation("cache", Observation::present(ids(&[("endpoint", "x")])))
        .expect("an observation");
    let confirmations = confirm_chains(&chained(), &records);
    assert!(confirmations[0].confirmed());
}

#[test]
fn a_chain_to_an_undeclared_procedure_is_not_confirmed() {
    let manifest = build(
        &[("cache", desired("cache", &["endpoint"], "cache.provision"))],
        &[(
            "cache.provision",
            procedure("cache.provision", Operation::Provision).with_chain(["cache.absent"]),
        )],
    );
    // A valid declaration cannot carry this (validate reports it), but the rule is still total.
    let confirmations = confirm_chains(&manifest, &converged_parent());
    assert_eq!(
        confirmations[0].refusal(),
        Some(ChainRefusal::UndeclaredTarget)
    );
}

#[test]
fn a_second_record_for_one_step_is_refused_rather_than_resolved() {
    let mut records = Records::new();
    records
        .record_transition("cache", "cache.provision", Verdict::Converged)
        .expect("a first record");
    let refusal = records
        .record_transition("cache", "cache.provision", Verdict::Failed)
        .expect_err("a second record for one key");
    assert_eq!(refusal.code(), "duplicate_record");
    assert_eq!(
        refusal,
        Refusal::DuplicateRecord {
            kind: "transition",
            subject: "cache/cache.provision".to_owned(),
        }
    );
    assert_eq!(
        records.transition("cache", "cache.provision"),
        Some(Verdict::Converged),
        "the first record stands: the second was not allowed to overwrite it"
    );

    let mut observations = Records::new();
    observations
        .record_observation("cache", Observation::absent())
        .expect("a first observation");
    let refusal = observations
        .record_observation("cache", Observation::unknown())
        .expect_err("a second observation for one system");
    assert_eq!(refusal.code(), "duplicate_record");
}

#[test]
fn a_confirmation_reads_its_own_vocabulary() {
    assert_eq!(Evidence::RecordedTarget.as_str(), "recorded_target");
    assert_eq!(Evidence::ConvergedParent.as_str(), "converged_parent");
    assert_eq!(ChainRefusal::UndeclaredTarget.as_str(), "undeclared_target");
    assert_eq!(
        ChainRefusal::TargetNotConverged.as_str(),
        "target_not_converged"
    );
    assert_eq!(
        ChainRefusal::ParentNotConverged.as_str(),
        "parent_not_converged"
    );
    assert_eq!(ChainRefusal::NoRecord.as_str(), "no_record");
    assert_eq!(ChainRefusal::ObservedAbsent.as_str(), "observed_absent");
    assert_eq!(ChainRefusal::ObservedUnknown.as_str(), "observed_unknown");

    let confirmed = ChainOutcome::Confirmed(Evidence::RecordedTarget);
    assert!(confirmed.confirmed());
    assert_eq!(confirmed.evidence(), Some(Evidence::RecordedTarget));
    assert_eq!(confirmed.refusal(), None);
    let unconfirmed = ChainOutcome::Unconfirmed(ChainRefusal::NoRecord);
    assert!(!unconfirmed.confirmed());
    assert_eq!(unconfirmed.evidence(), None);
    assert_eq!(unconfirmed.refusal(), Some(ChainRefusal::NoRecord));
}

#[test]
fn confirm_chains_answers_one_per_declared_chain_in_declared_order() {
    let manifest = build(
        &[
            ("cache", desired("cache", &[], "cache.provision")),
            ("queue", desired("queue", &[], "queue.provision")),
        ],
        &[
            (
                "cache.provision",
                procedure("cache.provision", Operation::Provision)
                    .with_chain(["cache.first", "cache.second"]),
            ),
            (
                "queue.provision",
                procedure("queue.provision", Operation::Provision).with_chain(["queue.only"]),
            ),
            ("cache.first", procedure("cache.first", Operation::Observe)),
            (
                "cache.second",
                procedure("cache.second", Operation::Observe),
            ),
            ("queue.only", procedure("queue.only", Operation::Observe)),
        ],
    );
    let mut records = Records::new();
    records
        .record_transition("cache", "cache.provision", Verdict::Converged)
        .expect("a record");
    records
        .record_transition("queue", "queue.provision", Verdict::Converged)
        .expect("a record");

    let confirmations = confirm_chains(&manifest, &records);
    assert_eq!(
        confirmations
            .iter()
            .map(|confirmation| confirmation.target())
            .collect::<Vec<&str>>(),
        ["cache.first", "cache.second", "queue.only"]
    );
    assert!(
        confirmations
            .iter()
            .all(|confirmation| confirmation.confirmed())
    );
}

#[test]
fn a_system_that_declares_no_procedure_declares_no_chain() {
    let manifest = build(
        &[("orphan", desired("orphan", &[], "absent.procedure"))],
        &[],
    );
    assert!(confirm_chains(&manifest, &Records::new()).is_empty());
}

#[test]
fn one_chain_can_be_asked_about_without_a_manifest_wide_answer() {
    let manifest = chained();
    let confirmation = confirm_one(
        &manifest,
        &converged_parent(),
        "cache",
        "cache.provision",
        "cache.creds.vend",
    );
    assert!(confirmation.confirmed());
    assert_eq!(
        confirmation.to_string(),
        "cache.provision -> cache.creds.vend: confirmed (converged_parent)"
    );
}

// --------------------------------------------------------------------------- #
// The live path and the recorded path agree
// --------------------------------------------------------------------------- #

// ported: tests/test_converge.py::test_chains_run_on_success
#[test]
fn a_chain_on_a_converged_system_is_confirmed_not_rerun() {
    let seams = Provisioner::new().answering("cache", ids(&[("endpoint", "x")]));
    let report = run_provision(&chained(), &seams);

    assert_eq!(
        seams.calls(),
        1,
        "one seam call, for the one declared system"
    );
    let confirmation = &report.confirmations()[0];
    assert!(confirmation.confirmed());
    assert_eq!(confirmation.evidence(), Some(Evidence::ConvergedParent));

    let chained_transition = report
        .transitions()
        .iter()
        .find(|transition| transition.procedure() == "cache.creds.vend")
        .expect("a transition for the confirmed chain");
    assert!(chained_transition.is_chained());
    assert_eq!(
        chained_transition.evidence(),
        Some(Evidence::ConvergedParent)
    );
    assert_eq!(
        chained_transition.announced(),
        ["tenant.cache.creds.vended"]
    );
    assert!(report.converged());
}

#[test]
fn replaying_a_reports_own_records_reproduces_its_confirmations() {
    let seams = Provisioner::new()
        .answering("cache", ids(&[("endpoint", "x")]))
        .answering("queue", ids(&[]));
    let manifest = build(
        &[
            ("cache", desired("cache", &["endpoint"], "cache.provision")),
            ("queue", desired("queue", &[], "queue.provision")),
        ],
        &[
            (
                "cache.provision",
                procedure("cache.provision", Operation::Provision).with_chain(["cache.creds.vend"]),
            ),
            (
                "queue.provision",
                procedure("queue.provision", Operation::Provision).with_chain(["queue.only"]),
            ),
            (
                "cache.creds.vend",
                procedure("cache.creds.vend", Operation::Observe),
            ),
            ("queue.only", procedure("queue.only", Operation::Observe)),
        ],
    );
    let report = run_provision(&manifest, &seams);
    let replayed = confirm_chains(&manifest, &report.records());

    assert_eq!(
        replayed,
        report.confirmations(),
        "the recorded path and the live path are one rule, not two"
    );
    assert!(replayed.iter().all(|confirmation| confirmation.confirmed()));
}

#[test]
fn a_parent_that_fails_confirms_no_chain_and_announces_nothing() {
    let seams = Provisioner::new().answering("cache", ids(&[]));
    let report = run_provision(&chained(), &seams);

    assert!(!report.converged());
    assert_eq!(
        report.confirmations()[0].refusal(),
        Some(ChainRefusal::ParentNotConverged)
    );
    assert!(
        report.announcements().is_empty(),
        "nothing converged, so nothing is announced"
    );
    assert!(
        report
            .transitions()
            .iter()
            .all(|transition| transition.procedure() != "cache.creds.vend"),
        "an unconfirmed chain contributes no transition"
    );
}
