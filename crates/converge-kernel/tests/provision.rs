//! Driving the declaration: the provision and teardown paths, and what each one records.
//!
//! The ported cases come from the reference's convergence-kernel tests. The cases below them are
//! the ones this crate owes its own contract: a declaration naming a procedure that does not
//! resolve is recorded and not driven, a seam that faults stops one system and no other, and a
//! procedure that declares a success state other than `ok` never reads as converged.

mod support;

use converge_kernel::{
    ChainOutcome, ChainRefusal, DesiredState, EndState, Fault, Manifest, Operation,
    ProvisionReport, Transition, confirm_chains, run_provision, run_teardown,
};
use support::{Provisioner, Reaper, announcement, build, desired, ids, procedure, shipped};

fn one_system(fields: &[&str], announced: bool) -> Manifest {
    let mut declared = procedure("cache.provision", Operation::Provision);
    if announced {
        declared = declared.with_announcements([announcement("tenant.cache.created")]);
    }
    build(
        &[("cache", desired("cache", fields, "cache.provision"))],
        &[("cache.provision", declared)],
    )
}

// --------------------------------------------------------------------------- #
// provision
// --------------------------------------------------------------------------- #

// ported: tests/test_converge.py::test_drives_every_desired_system
#[test]
fn drives_every_declared_system() {
    let manifest = shipped();
    let seams = Provisioner::new();
    let report = run_provision(&manifest, &seams);

    assert!(manifest.admit().is_ok());
    assert_eq!(
        seams.asked().len(),
        manifest.desired().len(),
        "every declared system is driven once"
    );
    let driven: Vec<&str> = report
        .transitions()
        .iter()
        .filter(|transition| !transition.is_chained())
        .map(Transition::system)
        .collect();
    assert_eq!(driven.len(), manifest.desired().len());
}

// ported: tests/test_converge.py::test_only_declared_systems_are_driven
#[test]
fn only_declared_systems_are_driven() {
    let seams = Provisioner::new();
    let report = run_provision(&one_system(&[], false), &seams);
    assert_eq!(seams.asked(), ["cache"]);
    assert_eq!(report.transitions().len(), 1);
}

// ported: tests/test_converge.py::test_wrapper_calls_the_engine_adapter
#[test]
fn the_run_calls_the_seam_and_records_what_it_said() {
    let seams = Provisioner::new().answering("cache", ids(&[("endpoint", "x")]));
    let report = run_provision(&one_system(&["endpoint"], true), &seams);

    assert_eq!(seams.calls(), 1, "the crate does not reimplement the work");
    let transition = report.transition("cache").expect("a declared system");
    assert_eq!(transition.procedure(), "cache.provision");
    assert_eq!(transition.operation(), Operation::Provision);
    assert_eq!(transition.declared_success(), EndState::Ok);
    assert_eq!(transition.achieved().as_str(), "converged");
    assert_eq!(
        transition.identifiers().get("endpoint").map(String::as_str),
        Some("x")
    );
    assert!(transition.fault().is_none());
    assert!(report.converged());
}

// ported: tests/test_converge.py::test_announcements_collected_on_success
#[test]
fn announcements_are_collected_on_success() {
    let report = run_provision(
        &shipped(),
        &Provisioner::new().answering(
            "identity",
            ids(&[("realm", "r"), ("client", "c"), ("issuer", "i")]),
        ),
    );
    assert!(
        report
            .announcements()
            .contains(&"tenant.identity.created".to_owned()),
        "{:?}",
        report.announcements()
    );
    let mut sorted = report.announcements();
    sorted.sort();
    sorted.dedup();
    assert_eq!(
        sorted.len(),
        report.announcements().len(),
        "an event is collected exactly once"
    );
}

#[test]
fn a_seam_fault_is_recorded_and_stops_only_that_system() {
    let manifest = build(
        &[
            ("alpha", desired("alpha", &[], "alpha.provision")),
            ("beta", desired("beta", &[], "beta.provision")),
            ("gamma", desired("gamma", &[], "gamma.provision")),
        ],
        &[
            (
                "alpha.provision",
                procedure("alpha.provision", Operation::Provision),
            ),
            (
                "beta.provision",
                procedure("beta.provision", Operation::Provision),
            ),
            (
                "gamma.provision",
                procedure("gamma.provision", Operation::Provision),
            ),
        ],
    );
    let seams = Provisioner::new().erroring(
        "beta",
        Fault::detailed("refused", "the platform said no").expect("a fault"),
    );
    let report = run_provision(&manifest, &seams);

    assert_eq!(seams.asked(), ["alpha", "beta", "gamma"]);
    let failed = report.transition("beta").expect("a declared system");
    assert_eq!(failed.achieved().as_str(), "failed");
    assert_eq!(failed.fault().map(Fault::code), Some("refused"));
    assert!(!failed.converged());
    assert!(
        report
            .transition("alpha")
            .expect("a declared system")
            .converged()
    );
    assert!(
        report
            .transition("gamma")
            .expect("a declared system")
            .converged()
    );
    assert!(!report.converged());
}

#[test]
fn identifiers_that_do_not_satisfy_the_declaration_fail_and_announce_nothing() {
    let report = run_provision(
        &one_system(&["endpoint"], true),
        &Provisioner::new().answering("cache", ids(&[("other", "x")])),
    );
    let transition = report.transition("cache").expect("a declared system");
    assert_eq!(transition.achieved().as_str(), "failed");
    assert!(transition.announced().is_empty());
    assert!(report.announcements().is_empty());
    assert!(!report.converged());
}

#[test]
fn a_declaration_naming_no_procedure_is_recorded_and_not_driven() {
    let manifest = build(&[("cache", desired("cache", &[], "cache.provision"))], &[]);
    let seams = Provisioner::new();
    let report = run_provision(&manifest, &seams);

    assert_eq!(seams.calls(), 0, "there is nothing to call");
    let transition = report.transition("cache").expect("a declared system");
    assert_eq!(transition.procedure(), "cache.provision");
    assert_eq!(transition.achieved().as_str(), "failed");
    assert_eq!(
        transition.fault().map(Fault::code),
        Some("procedure_not_in_registry")
    );
    assert!(!manifest.is_valid(), "the declaration was also invalid");
}

#[test]
fn a_system_whose_declaration_names_no_procedure_is_recorded_under_its_own_code() {
    let manifest = build(&[("cache", desired("cache", &[], "cache.provision"))], &[]);
    let mut unset = Manifest::new();
    unset.insert_desired("cache", DesiredState::new("cache").expect("a system"));
    let report = run_provision(&unset, &Provisioner::new());
    assert_eq!(
        report
            .transition("cache")
            .expect("a declared system")
            .fault()
            .map(Fault::code),
        Some("procedure_not_declared"),
        "an unset procedure and an unresolvable one are two different coded faults"
    );
    assert_eq!(report.transitions().len(), 1);
    assert_eq!(manifest.desired().len(), 1);
}

#[test]
fn a_declared_success_other_than_ok_never_reads_as_converged() {
    let manifest = build(
        &[("cache", desired("cache", &[], "cache.provision"))],
        &[(
            "cache.provision",
            procedure("cache.provision", Operation::Provision).with_success(EndState::Skipped),
        )],
    );
    let report = run_provision(&manifest, &Provisioner::new());
    let transition = report.transition("cache").expect("a declared system");

    assert_eq!(
        transition.achieved().as_str(),
        "converged",
        "the seam did what it was asked"
    );
    assert!(
        !transition.converged(),
        "a declared success this kernel cannot measure is not a converge"
    );
    assert!(!report.converged());
}

#[test]
fn a_report_with_no_transition_converged_nothing() {
    let empty = run_provision(&Manifest::new(), &Provisioner::new());
    assert!(empty.transitions().is_empty());
    assert!(!empty.converged());
    assert!(empty.announcements().is_empty());
    assert!(empty.confirmations().is_empty());
    let default: ProvisionReport = ProvisionReport::default();
    assert_eq!(default, empty);
}

// --------------------------------------------------------------------------- #
// teardown
// --------------------------------------------------------------------------- #

// ported: tests/test_converge.py::test_reverses_the_declared_systems
#[test]
fn teardown_reverses_every_declared_system() {
    let manifest = build(
        &[
            ("alpha", desired("alpha", &[], "alpha.provision")),
            ("beta", desired("beta", &[], "beta.provision")),
            ("gamma", desired("gamma", &[], "gamma.provision")),
        ],
        &[
            (
                "alpha.provision",
                procedure("alpha.provision", Operation::Provision),
            ),
            (
                "beta.provision",
                procedure("beta.provision", Operation::Provision),
            ),
            (
                "gamma.provision",
                procedure("gamma.provision", Operation::Provision),
            ),
        ],
    );
    let seams = Reaper::new();
    let report = run_teardown(&manifest, &seams);

    assert_eq!(
        seams.asked(),
        ["gamma", "beta", "alpha"],
        "teardown runs the declared order in reverse"
    );
    assert!(report.converged());
    for transition in report.transitions() {
        assert_eq!(transition.operation(), Operation::Teardown);
        assert!(
            transition.announced().is_empty(),
            "a teardown announces nothing"
        );
    }
}

#[test]
fn a_teardown_fault_is_recorded_against_its_system() {
    let manifest = build(
        &[("cache", desired("cache", &[], "cache.provision"))],
        &[(
            "cache.provision",
            procedure("cache.provision", Operation::Provision),
        )],
    );
    let seams = Reaper::new().erroring("cache", Fault::new("refused").expect("a fault"));
    let report = run_teardown(&manifest, &seams);
    let transition = report.transition("cache").expect("a declared system");
    assert_eq!(transition.achieved().as_str(), "failed");
    assert_eq!(transition.fault().map(Fault::code), Some("refused"));
    assert!(!report.converged());
}

#[test]
fn a_teardown_of_an_unresolvable_declaration_is_recorded_and_not_driven() {
    let manifest = build(&[("cache", desired("cache", &[], "cache.provision"))], &[]);
    let seams: Reaper = Reaper::new();
    let report = run_teardown(&manifest, &seams);
    assert_eq!(seams.asked().len(), 0);
    assert_eq!(
        report
            .transition("cache")
            .expect("a declared system")
            .fault()
            .map(Fault::code),
        Some("procedure_not_in_registry")
    );
    // The same declaration with the procedure unset answers the other coded fault.
    let mut unset = Manifest::new();
    unset.insert_desired("cache", DesiredState::new("cache").expect("a system"));
    let report = run_teardown(&unset, &Reaper::new());
    assert_eq!(
        report
            .transition("cache")
            .expect("a declared system")
            .fault()
            .map(Fault::code),
        Some("procedure_not_declared")
    );
}

#[test]
fn a_transition_reads_its_own_message() {
    let report = run_provision(
        &one_system(&[], true),
        &Provisioner::new().answering("cache", ids(&[])),
    );
    let transition = report.transition("cache").expect("a declared system");
    assert_eq!(transition.to_string(), "cache cache.provision -> converged");
    assert!(transition.to_string().bytes().all(|byte| byte.is_ascii()));
}

/// A declared success other than `ok` announces nothing, confirms no chain, and replays the same way.
///
/// The transition-level rule is covered above. What this adds is the three places it has to hold for
/// a chain: the run must not announce an event it did not earn, its child must resolve to
/// parent-not-converged rather than confirming on it, and replaying the report's own records must
/// reach that same answer - which it cannot if the record kept the seam's verdict instead of the
/// procedure's.
#[test]
fn a_declared_success_other_than_ok_announces_nothing_and_confirms_no_chain() {
    let manifest = build(
        &[("cache", desired("cache", &[], "cache.provision"))],
        &[
            (
                "cache.provision",
                procedure("cache.provision", Operation::Provision)
                    .with_success(EndState::Skipped)
                    .with_announcements([announcement("tenant.cache.created")])
                    .with_chain(["cache.index"]),
            ),
            (
                "cache.index",
                procedure("cache.index", Operation::Provision),
            ),
        ],
    );

    let report = run_provision(&manifest, &Provisioner::new());
    let transition = report.transition("cache").expect("a declared system");
    assert_eq!(transition.achieved().as_str(), "converged");
    assert!(
        transition.announced().is_empty(),
        "an event the run did not earn is not announced"
    );
    assert!(
        report.announcements().is_empty(),
        "the report collects only announcements that were earned"
    );

    let confirmation = report
        .confirmations()
        .iter()
        .find(|confirmation| confirmation.target() == "cache.index")
        .expect("the chain target is confirmed or refused");
    assert_eq!(
        confirmation.outcome(),
        ChainOutcome::Unconfirmed(ChainRefusal::ParentNotConverged),
        "a parent that never reached its declared success does not confirm a chain"
    );

    // Replay reads the report's own records rather than the run, so it agrees only if the record kept
    // the procedure's answer.
    let replayed = confirm_chains(&manifest, &report.records());
    assert_eq!(
        replayed,
        report.confirmations().to_vec(),
        "replaying the records reaches the same confirmations"
    );
}

/// A chain whose target declares a success other than `ok` is never confirmed, and announces nothing.
///
/// The parent converges, so the adopt rule would otherwise confirm the target on the parent's
/// convergence - but the parent reaching *its* declared success says nothing about whether the target
/// reached the state **it** was declared to reach. An event is a claim of exactly that, so a target
/// the kernel cannot show converged announces nothing either.
#[test]
fn a_chain_to_a_target_that_declares_skipped_is_not_confirmed() {
    let manifest = build(
        &[("cache", desired("cache", &[], "cache.provision"))],
        &[
            (
                "cache.provision",
                procedure("cache.provision", Operation::Provision)
                    .with_announcements([announcement("tenant.cache.created")])
                    .with_chain(["cache.index"]),
            ),
            (
                "cache.index",
                procedure("cache.index", Operation::Provision)
                    .with_success(EndState::Skipped)
                    .with_announcements([announcement("tenant.cache.indexed")]),
            ),
        ],
    );

    let report = run_provision(&manifest, &Provisioner::new());
    let parent = report.transition("cache").expect("a declared system");
    assert!(
        parent.converged(),
        "the parent reached its declared success"
    );

    let confirmation = report
        .confirmations()
        .iter()
        .find(|confirmation| confirmation.target() == "cache.index")
        .expect("the chain target is confirmed or refused");
    assert_eq!(
        confirmation.outcome(),
        ChainOutcome::Unconfirmed(ChainRefusal::TargetSuccessUnobservable),
        "a target whose declared success cannot be observed is not confirmed by adoption"
    );

    let announced = report.announcements();
    assert!(
        announced
            .iter()
            .any(|event| event == "tenant.cache.created"),
        "the parent still announces what it earned: {announced:?}"
    );
    assert!(
        !announced
            .iter()
            .any(|event| event == "tenant.cache.indexed"),
        "a target that was not shown to converge announces nothing: {announced:?}"
    );

    // Replay reads the manifest, so it reaches the same answer from the same records.
    let replayed = confirm_chains(&manifest, &report.records());
    assert_eq!(
        replayed,
        report.confirmations().to_vec(),
        "replaying the records reaches the same confirmations"
    );
}
