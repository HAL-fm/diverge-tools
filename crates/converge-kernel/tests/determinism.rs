//! Determinism: every list, every order, and the refusal selection, under every assembly order.
//!
//! This is the test the story asks for by name. Each case rebuilds the same declaration from every
//! permutation of its two input slices and asserts the answer is identical - the findings, the
//! refusal a caller reads, the decision's outcomes and grouped lists, the confirmations, the
//! collected announcements, and the order the seam is asked in. A list that leaked insertion order
//! anywhere would differ on at least one of the 576 assemblies below.

mod support;

use converge_kernel::{
    Confirmation, Decision, DesiredState, Fault, Finding, Manifest, Observation, Operation,
    Procedure, Records, Verdict, confirm_chains, decide, run_provision,
};
use support::{Observer, Provisioner, announcement, build, desired, ids, permutations, procedure};

/// One side of a declaration: entries keyed explicitly, in a caller-chosen order.
type Entries<T> = Vec<(&'static str, T)>;

/// Four systems, three of which carry a finding, so a refusal has a selection to make.
fn broken_parts() -> (Entries<DesiredState>, Entries<Procedure>) {
    let desired_states = vec![
        ("cache", desired("cache", &[], "missing.a")),
        ("queue", desired("queue", &[""], "queue.provision")),
        ("index", desired("other", &[], "index.provision")),
        ("store", desired("store", &[], "store.provision")),
    ];
    let procedures = vec![
        (
            "queue.provision",
            procedure("queue.provision", Operation::Provision),
        ),
        (
            "index.provision",
            procedure("index.provision", Operation::Provision),
        ),
        (
            "store.provision",
            procedure("store.provision", Operation::Provision),
        ),
        (
            "cache.provision",
            procedure("cache.provision", Operation::Provision),
        ),
    ];
    (desired_states, procedures)
}

/// Every assembly of the four-by-four declaration above.
fn every_assembly() -> Vec<Manifest> {
    let (desired_states, procedures) = broken_parts();
    let desired_orders = permutations(&[0, 1, 2, 3]);
    let procedure_orders = permutations(&[0, 1, 2, 3]);
    let mut assemblies = Vec::new();
    for desired_order in &desired_orders {
        for procedure_order in &procedure_orders {
            let mut permuted_desired = Vec::new();
            let mut permuted_procedures = Vec::new();
            for index in desired_order {
                permuted_desired.push(desired_states[*index].clone());
            }
            for index in procedure_order {
                permuted_procedures.push(procedures[*index].clone());
            }
            assemblies.push(build(&permuted_desired, &permuted_procedures));
        }
    }
    assemblies
}

#[test]
fn the_findings_do_not_depend_on_the_assembly_order() {
    let assemblies = every_assembly();
    assert_eq!(assemblies.len(), 576);

    let first: Vec<Finding> = assemblies[0].validate();
    assert_eq!(first.len(), 3, "{first:?}");
    for assembly in &assemblies {
        assert_eq!(
            assembly.validate(),
            first,
            "the finding list moved when the declaration was assembled in another order"
        );
    }
}

#[test]
fn the_refusal_does_not_depend_on_the_assembly_order() {
    let assemblies = every_assembly();
    let first = assemblies[0].refusal().expect("a finding");
    assert_eq!(first.subject(), "cache");
    assert_eq!(first.code_str(), "undeclared_procedure");

    for assembly in &assemblies {
        assert_eq!(
            assembly.refusal(),
            Some(first.clone()),
            "the refusal a caller reads moved with the assembly order"
        );
        let refusal = assembly.admit().expect_err("a refused declaration");
        assert_eq!(refusal.selected(), Some(&first));
        assert_eq!(
            refusal.findings(),
            assemblies[0].admit().unwrap_err().findings()
        );
        assert_eq!(refusal.code(), "invalid_manifest");
    }
}

#[test]
fn the_selected_refusal_is_the_least_finding_and_not_the_first_declared() {
    // `index` is declared first here, so a selection that took the first finding would answer it.
    let manifest = build(
        &[
            ("index", desired("other", &[], "index.provision")),
            ("cache", desired("cache", &[], "missing.a")),
        ],
        &[(
            "index.provision",
            procedure("index.provision", Operation::Provision),
        )],
    );
    let selected = manifest.refusal().expect("a finding");
    assert_eq!(
        selected.subject(),
        "cache",
        "the selection is the finding order's first, not the declaration's"
    );
}

fn clean_parts() -> (Entries<DesiredState>, Entries<Procedure>) {
    let desired_states = vec![
        ("alpha", desired("alpha", &["id"], "alpha.provision")),
        ("beta", desired("beta", &["id"], "beta.provision")),
        ("gamma", desired("gamma", &[], "gamma.provision")),
        ("delta", desired("delta", &[], "delta.provision")),
    ];
    let procedures = vec![
        (
            "alpha.provision",
            procedure("alpha.provision", Operation::Provision)
                .with_announcements([announcement("tenant.alpha.created")]),
        ),
        (
            "beta.provision",
            procedure("beta.provision", Operation::Provision)
                .with_announcements([announcement("tenant.beta.created")]),
        ),
        (
            "gamma.provision",
            procedure("gamma.provision", Operation::Provision),
        ),
        (
            "delta.provision",
            procedure("delta.provision", Operation::Provision),
        ),
    ];
    (desired_states, procedures)
}

fn every_clean_assembly() -> Vec<Manifest> {
    let (desired_states, procedures) = clean_parts();
    let desired_orders = permutations(&[0, 1, 2, 3]);
    let procedure_orders = permutations(&[0, 1, 2, 3]);
    let mut assemblies = Vec::new();
    for desired_order in &desired_orders {
        for procedure_order in &procedure_orders {
            let mut permuted_desired = Vec::new();
            let mut permuted_procedures = Vec::new();
            for index in desired_order {
                permuted_desired.push(desired_states[*index].clone());
            }
            for index in procedure_order {
                permuted_procedures.push(procedures[*index].clone());
            }
            assemblies.push(build(&permuted_desired, &permuted_procedures));
        }
    }
    assemblies
}

fn observer() -> Observer {
    Observer::new()
        .answering("alpha", Observation::present(ids(&[("id", "a")])))
        .answering("beta", Observation::present(ids(&[])))
        .answering("gamma", Observation::absent())
        .erroring("delta", Fault::new("unreachable").expect("a fault"))
}

#[test]
fn the_decision_does_not_depend_on_the_assembly_order() {
    let assemblies = every_clean_assembly();
    let first: Decision = decide(&assemblies[0], &observer());
    assert_eq!(first.verdict(), Verdict::Failed);
    assert_eq!(first.converged_systems(), ["alpha"]);
    assert_eq!(first.failed_systems(), ["beta", "gamma"]);
    assert_eq!(first.unknown_systems(), ["delta"]);

    for assembly in &assemblies {
        let decision = decide(assembly, &observer());
        assert_eq!(decision.outcomes(), first.outcomes());
        assert_eq!(decision.verdict(), first.verdict());
        assert_eq!(decision.converged_systems(), first.converged_systems());
        assert_eq!(decision.failed_systems(), first.failed_systems());
        assert_eq!(decision.unknown_systems(), first.unknown_systems());
    }
}

#[test]
fn the_observer_is_asked_in_ascending_order_whatever_the_assembly_order() {
    for assembly in every_clean_assembly() {
        let observer = observer();
        let _ = decide(&assembly, &observer);
        assert_eq!(observer.asked(), ["alpha", "beta", "delta", "gamma"]);
    }
}

#[test]
fn the_confirmations_do_not_depend_on_the_assembly_order() {
    let mut records = Records::new();
    records
        .record_transition("alpha", "alpha.provision", Verdict::Converged)
        .expect("a record");
    records
        .record_transition("beta", "beta.provision", Verdict::Failed)
        .expect("a record");

    let mut first: Option<Vec<Confirmation>> = None;
    for assembly in every_clean_assembly() {
        let confirmations = confirm_chains(&assembly, &records);
        match &first {
            None => first = Some(confirmations),
            Some(expected) => assert_eq!(&confirmations, expected),
        }
    }
}

#[test]
fn the_collected_announcements_do_not_depend_on_the_assembly_order() {
    let seams = Provisioner::new()
        .answering("alpha", ids(&[("id", "a")]))
        .answering("beta", ids(&[("id", "b")]));
    let mut first: Option<Vec<String>> = None;
    for assembly in every_clean_assembly() {
        let report = run_provision(&assembly, &seams);
        assert!(
            report.converged(),
            "every system now satisfies its declaration"
        );
        match &first {
            None => first = Some(report.announcements()),
            Some(expected) => assert_eq!(&report.announcements(), expected),
        }
    }
    assert_eq!(
        first.expect("an answer"),
        ["tenant.alpha.created", "tenant.beta.created"]
    );
}

#[test]
fn the_order_a_refusal_reports_its_findings_in_is_the_documented_one() {
    let assembly = &every_assembly()[0];
    let findings = assembly.validate();
    let subjects: Vec<&str> = findings.iter().map(Finding::subject).collect();
    assert_eq!(subjects, ["cache", "index", "queue"]);
    for pair in findings.windows(2) {
        assert!(pair[0] <= pair[1], "{findings:?}");
    }
    let refusal = assembly.admit().expect_err("a refusal");
    assert_eq!(refusal.findings(), findings);
}

#[test]
fn the_same_declaration_and_seams_answer_the_same_report_twice() {
    // Nothing in the crate holds state between runs, so this is the weakest form of the property
    // and the one that would fail first.
    let manifest = support::shipped();
    let seams = Provisioner::new().answering("identity", ids(&[("realm", "r")]));
    let first = run_provision(&manifest, &seams);
    let second = run_provision(&manifest, &seams);
    assert_eq!(first, second);
    assert_eq!(
        seams.asked().len(),
        20,
        "ten systems, driven once per run, and no chain re-run"
    );
}
