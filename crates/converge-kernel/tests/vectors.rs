//! The pinned values, checked against the crate.
//!
//! `tests/vectors/reference.txt` holds what the reference implementation answered when it was run
//! over each scenario (see the file's header for what was stubbed and how the estate's own names were
//! kept out of it). Each test below rebuilds the scenario with generic role names, asks this crate
//! the same question, and compares the answer to the pinned value. A value that moves has to move in
//! the vector and in the port together, which is the whole reason the file exists.

mod support;

use std::collections::BTreeMap;

use converge_kernel::{
    Announcement, DesiredState, EndState, Finding, Manifest, Observation, Operation, Procedure,
    Verdict, confirm_chains, decide, run_provision,
};
use support::{Observer, Provisioner, announcement, build, desired, ids, procedure, shipped};

/// The vector table, keyed by section and key.
fn table() -> BTreeMap<(String, String), String> {
    let text = include_str!("vectors/reference.txt");
    let mut rows = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.splitn(3, '|');
        let section = parts.next().expect("a section").to_owned();
        let key = parts.next().expect("a key").to_owned();
        let value = parts.next().unwrap_or("").to_owned();
        rows.insert((section, key), value);
    }
    rows
}

fn pin<'a>(rows: &'a BTreeMap<(String, String), String>, section: &str, key: &str) -> &'a str {
    rows.get(&(section.to_owned(), key.to_owned()))
        .map(String::as_str)
        .unwrap_or_else(|| panic!("the vectors hold no {section}/{key}"))
}

fn codes(manifest: &Manifest) -> Vec<&'static str> {
    manifest.validate().iter().map(Finding::code_str).collect()
}

// --------------------------------------------------------------------------- #
// A. the shipped shape validates clean
// --------------------------------------------------------------------------- #

#[test]
fn the_shipped_shape_matches_its_pinned_values() {
    let rows = table();
    let manifest = shipped();

    assert_eq!(
        format!("{:?}", manifest.validate()),
        pin(&rows, "valid", "manifest.validate")
    );
    assert_eq!(
        manifest.is_valid().to_string(),
        pin(&rows, "valid", "manifest.is_valid")
    );
    assert_eq!(
        manifest.desired().len().to_string(),
        pin(&rows, "valid", "manifest.desired.count")
    );
    assert_eq!(
        manifest.procedures().len().to_string(),
        pin(&rows, "valid", "manifest.procedures.count")
    );
    let chained = manifest
        .procedures()
        .values()
        .filter(|declared| !declared.chain().is_empty())
        .count();
    assert_eq!(
        chained.to_string(),
        pin(&rows, "valid", "manifest.chained_parents")
    );
    assert_eq!(
        manifest.desired()["secrets"].fields().len().to_string(),
        pin(&rows, "valid", "manifest.secrets.fields.count")
    );
    assert_eq!(
        manifest.desired()["identity"].fields().len().to_string(),
        pin(&rows, "valid", "manifest.identity.fields.count")
    );
    assert_eq!(
        manifest.procedures()["secrets.provision"]
            .chain()
            .len()
            .to_string(),
        pin(&rows, "valid", "manifest.secrets.chain.count")
    );
    assert_eq!(
        manifest.procedures()["secrets.provision"]
            .announcements()
            .len()
            .to_string(),
        pin(&rows, "valid", "manifest.secrets.announces.count")
    );
    assert_eq!(
        manifest.procedures()["database.provision"]
            .announcements()
            .len()
            .to_string(),
        pin(&rows, "valid", "manifest.database.announces.count")
    );
}

// --------------------------------------------------------------------------- #
// B. one problem at a time
// --------------------------------------------------------------------------- #

#[test]
fn one_problem_at_a_time_matches_its_pinned_count_and_code() {
    let rows = table();

    let dangling = build(
        &[(
            "secrets",
            desired("secrets", &["mount"], "no.such.procedure"),
        )],
        &[(
            "secrets.provision",
            procedure("secrets.provision", Operation::Provision),
        )],
    );
    assert_eq!(
        dangling.validate().len().to_string(),
        pin(&rows, "one_finding", "dangling_procedure.count")
    );
    assert_eq!(
        codes(&dangling).join(","),
        pin(&rows, "one_finding", "dangling_procedure.codes")
    );

    let dangling_chain = build(
        &[(
            "secrets",
            desired("secrets", &["mount"], "secrets.provision"),
        )],
        &[(
            "secrets.provision",
            procedure("secrets.provision", Operation::Provision).with_chain(["does.not.exist"]),
        )],
    );
    assert_eq!(
        dangling_chain.validate().len().to_string(),
        pin(&rows, "one_finding", "dangling_chain.count")
    );
    assert_eq!(
        codes(&dangling_chain).join(","),
        pin(&rows, "one_finding", "dangling_chain.codes")
    );

    let mismatch = build(
        &[("typo", desired("secrets", &["mount"], "secrets.provision"))],
        &[(
            "secrets.provision",
            procedure("secrets.provision", Operation::Provision),
        )],
    );
    assert_eq!(
        mismatch.validate().len().to_string(),
        pin(&rows, "one_finding", "system_key_mismatch.count")
    );
    assert_eq!(
        codes(&mismatch).join(","),
        pin(&rows, "one_finding", "system_key_mismatch.codes")
    );

    let registry = build(
        &[(
            "secrets",
            desired("secrets", &["mount"], "secrets.provision"),
        )],
        &[(
            "wrong.key",
            procedure("secrets.provision", Operation::Provision),
        )],
    );
    assert_eq!(
        registry.validate().len().to_string(),
        pin(&rows, "one_finding", "registry_key_mismatch.count")
    );
    assert_eq!(
        codes(&registry).join(","),
        pin(&rows, "one_finding", "registry_key_mismatch.codes")
    );

    let mute = build(
        &[(
            "workspace",
            desired("workspace", &[], "workspace.provision"),
        )],
        &[(
            "workspace.provision",
            procedure("workspace.provision", Operation::Provision)
                .with_announcements([Announcement::declared("")]),
        )],
    );
    assert_eq!(
        mute.validate().len().to_string(),
        pin(&rows, "one_finding", "empty_announcement.count")
    );
    assert_eq!(
        codes(&mute).join(","),
        pin(&rows, "one_finding", "empty_announcement.codes")
    );

    let fieldless = build(
        &[(
            "secrets",
            desired("secrets", &["mount", " "], "secrets.provision"),
        )],
        &[(
            "secrets.provision",
            procedure("secrets.provision", Operation::Provision),
        )],
    );
    assert_eq!(
        fieldless.validate().len().to_string(),
        pin(&rows, "one_finding", "empty_field_name.count")
    );
    assert_eq!(
        codes(&fieldless).join(","),
        pin(&rows, "one_finding", "empty_field_name.codes")
    );
}

// --------------------------------------------------------------------------- #
// C. several problems at once
// --------------------------------------------------------------------------- #

#[test]
fn several_problems_at_once_answers_the_pinned_multiset_of_codes() {
    let rows = table();
    let manifest = build(
        &[
            ("typo", desired("secrets", &[], "secrets.provision")),
            (
                "ingress",
                desired("ingress", &["", "router"], "no.such.procedure"),
            ),
            ("mesh", desired("mesh", &[], "mesh.provision")),
            (
                "repository",
                desired("repository", &[], "repository.provision"),
            ),
        ],
        &[
            (
                "secrets.provision",
                procedure("secrets.provision", Operation::Provision),
            ),
            (
                "wrong.key",
                procedure("mesh.node.provision", Operation::Provision),
            ),
            (
                "mesh.provision",
                procedure("mesh.provision", Operation::Provision)
                    .with_chain(["mesh.node.provision"]),
            ),
            (
                "repository.provision",
                procedure("repository.provision", Operation::Provision)
                    .with_chain(["absent.one", "absent.two"])
                    .with_announcements([Announcement::declared("")]),
            ),
        ],
    );

    assert_eq!(
        manifest.validate().len().to_string(),
        pin(&rows, "many_findings", "count")
    );

    let mut port_codes = codes(&manifest);
    port_codes.sort_unstable();
    let mut pinned: Vec<&str> = pin(&rows, "many_findings", "codes").split(',').collect();
    pinned.sort_unstable();
    assert_eq!(
        port_codes, pinned,
        "the pinned list is the reference's order; the multiset is what both implementations agree on"
    );

    // The order rule is the port's, and it is what makes the refusal stable.
    let selected = manifest.refusal().expect("a finding");
    assert_eq!(selected.subject(), "ingress");
    assert_eq!(selected.code_str(), "empty_field_name");
}

// --------------------------------------------------------------------------- #
// D. the desired-state predicate
// --------------------------------------------------------------------------- #

#[test]
fn the_desired_state_predicate_matches_its_pinned_answers() {
    let rows = table();
    let state = DesiredState::new("secrets")
        .expect("a system")
        .with_fields(["mount", "role"]);

    assert_eq!(
        state
            .satisfied_by(&ids(&[("mount", "a/kv"), ("role", "acme")]))
            .to_string(),
        pin(&rows, "satisfied", "all_present")
    );
    assert_eq!(
        state.satisfied_by(&ids(&[("mount", "a/kv")])).to_string(),
        pin(&rows, "satisfied", "one_absent")
    );
    assert_eq!(
        state.satisfied_by(&ids(&[])).to_string(),
        pin(&rows, "satisfied", "empty_map")
    );
    assert_eq!(
        state
            .satisfied_by(&ids(&[("mount", ""), ("role", "acme")]))
            .to_string(),
        pin(&rows, "satisfied", "empty_value")
    );
    assert_eq!(
        DesiredState::new("database")
            .expect("a system")
            .satisfied_by(&ids(&[]))
            .to_string(),
        pin(&rows, "satisfied", "no_fields")
    );
}

// --------------------------------------------------------------------------- #
// E. procedure construction
// --------------------------------------------------------------------------- #

#[test]
fn procedure_construction_matches_its_pinned_refusals() {
    let rows = table();

    let unknown = Procedure::declared("x.bad", "explode").expect_err("a refusal");
    assert_eq!(
        unknown.code(),
        pin(&rows, "procedure", "unknown_operation.code")
    );
    assert_eq!("refused", pin(&rows, "procedure", "unknown_operation"));

    let blank = Procedure::declared("  ", "provision").expect_err("a refusal");
    assert_eq!(blank.code(), pin(&rows, "procedure", "blank_name.code"));
    assert_eq!("refused", pin(&rows, "procedure", "blank_name"));

    let announcement = Announcement::new("tenant.mesh.network.created")
        .expect("an event")
        .with_schema("mesh.v1")
        .expect("a schema");
    assert_eq!(
        if announcement.schema().is_some() {
            "carried"
        } else {
            "dropped"
        },
        pin(&rows, "procedure", "announcement.schema")
    );
}

// --------------------------------------------------------------------------- #
// F. detect: the three-valued observe, arm by arm
// --------------------------------------------------------------------------- #

/// One system, one required field, so each detect arm differs only in the observation.
fn detect_manifest() -> Manifest {
    build(
        &[("mesh", desired("mesh", &["network"], "mesh.provision"))],
        &[(
            "mesh.provision",
            procedure("mesh.provision", Operation::Provision),
        )],
    )
}

fn verdict_of(observation: Observation) -> (Verdict, usize, usize, usize) {
    let observer = Observer::new().answering("mesh", observation);
    let decision = decide(&detect_manifest(), &observer);
    let outcome = decision.outcome("mesh").expect("a declared system");
    (
        decision.verdict(),
        decision.unknown_systems().len(),
        outcome.missing_fields().len(),
        observer.asked().len(),
    )
}

#[test]
fn the_detect_arms_match_their_pinned_verdicts() {
    let rows = table();

    let (verdict, unknown, missing, asked) =
        verdict_of(Observation::present(ids(&[("network", "n-1")])));
    assert_eq!(
        verdict.as_str(),
        pin(&rows, "detect", "present_converged.verdict")
    );
    assert_eq!(
        unknown.to_string(),
        pin(&rows, "detect", "present_converged.unknown")
    );
    assert_eq!(missing, 0);
    assert_eq!(
        asked.to_string(),
        pin(&rows, "detect", "present_converged.observations"),
        "one observation per declared system"
    );

    let (verdict, unknown, missing, _) = verdict_of(Observation::present(ids(&[("network", "")])));
    assert_eq!(
        verdict.as_str(),
        pin(&rows, "detect", "present_missing_field.verdict")
    );
    assert_eq!(
        missing.to_string(),
        pin(&rows, "detect", "present_missing_field.missing.count")
    );
    assert_eq!(
        unknown.to_string(),
        pin(&rows, "detect", "present_missing_field.unknown")
    );

    let (verdict, unknown, _, _) = verdict_of(Observation::absent());
    assert_eq!(verdict.as_str(), pin(&rows, "detect", "absent.verdict"));
    assert_eq!(unknown.to_string(), pin(&rows, "detect", "absent.unknown"));

    let (verdict, unknown, _, _) = verdict_of(Observation::unknown());
    assert_eq!(
        verdict.as_str(),
        pin(&rows, "detect", "exists_none.verdict")
    );
    assert_eq!(
        unknown.to_string(),
        pin(&rows, "detect", "exists_none.unknown")
    );
    assert!(!verdict.is_converged(), "unknown was read as converged");
    assert_eq!(
        verdict.as_str(),
        pin(&rows, "detect", "no_exists_key.verdict"),
        "an answer with no value is the same unknown as one the source could not give"
    );

    let observer = Observer::new().erroring(
        "mesh",
        converge_kernel::Fault::new("unreachable").expect("a fault"),
    );
    let decision = decide(&detect_manifest(), &observer);
    assert_eq!(
        decision.verdict().as_str(),
        pin(&rows, "detect", "raises.verdict")
    );
    assert_eq!(
        decision.unknown_systems().len().to_string(),
        pin(&rows, "detect", "raises.unknown")
    );
    assert!(!decision.converged());
}

// --------------------------------------------------------------------------- #
// G. chains
// --------------------------------------------------------------------------- #

/// One system, one parent, one chain, and the announcements both declare.
fn chain_manifest() -> Manifest {
    build(
        &[("cache", desired("cache", &[], "cache.provision"))],
        &[
            (
                "cache.provision",
                procedure("cache.provision", Operation::Provision).with_chain(["cache.creds.vend"]),
            ),
            (
                "cache.creds.vend",
                procedure("cache.creds.vend", Operation::Observe)
                    .with_announcements([announcement("tenant.cache.creds.vended")]),
            ),
        ],
    )
}

#[test]
fn the_chain_arms_match_their_pinned_answers() {
    let rows = table();
    let manifest = chain_manifest();
    let seams = Provisioner::new();

    let records = converge_kernel::Records::holding("cache", "cache.provision", Verdict::Converged);
    let confirmations = confirm_chains(&manifest, &records);
    let confirmation = &confirmations[0];
    assert_eq!(
        confirmation.confirmed().to_string(),
        pin(&rows, "chain", "record_ok.confirmed")
    );
    assert_eq!(
        confirmation.evidence().expect("evidence").as_str(),
        pin(&rows, "chain", "record_ok.port.evidence")
    );
    assert_eq!(
        manifest.procedures()["cache.creds.vend"]
            .announcements()
            .len()
            .to_string(),
        pin(&rows, "chain", "record_ok.announced.count")
    );
    assert_eq!(
        seams.calls().to_string(),
        pin(&rows, "chain", "record_ok.adapter.calls"),
        "confirmation calls no seam"
    );

    // The reference re-ran the operation when the recorded status was not ok; the port does not.
    for (key, status) in [
        ("record_failed", Verdict::Failed),
        ("record_pending", Verdict::Unknown),
    ] {
        let records = converge_kernel::Records::holding("cache", "cache.provision", status);
        let confirmation = &confirm_chains(&manifest, &records)[0];
        assert_eq!(
            confirmation.confirmed().to_string(),
            pin(&rows, "chain", &format!("{key}.port.confirmed"))
        );
        assert_eq!(
            confirmation.refusal().expect("a refusal").as_str(),
            pin(&rows, "chain", &format!("{key}.port.refusal"))
        );
        assert_eq!(
            seams.calls().to_string(),
            pin(&rows, "chain", &format!("{key}.port.adapter.calls"))
        );
    }

    let undeclared = build(
        &[("cache", desired("cache", &[], "cache.provision"))],
        &[(
            "cache.provision",
            procedure("cache.provision", Operation::Provision).with_chain(["cache.absent"]),
        )],
    );
    let confirmation = &confirm_chains(&undeclared, &converge_kernel::Records::new())[0];
    assert_eq!(
        confirmation.refusal().expect("a refusal").as_str(),
        pin(&rows, "chain", "undeclared_target.port.refusal")
    );
    assert!(
        confirmation.evidence().is_none(),
        "an unconfirmed chain confirmed nothing, and collected {} announcements",
        pin(&rows, "chain", "undeclared_target.announced.count")
    );
}

// --------------------------------------------------------------------------- #
// H. provision
// --------------------------------------------------------------------------- #

fn provision_manifest() -> Manifest {
    build(
        &[("cache", desired("cache", &["endpoint"], "cache.provision"))],
        &[(
            "cache.provision",
            procedure("cache.provision", Operation::Provision)
                .with_announcements([announcement("tenant.cache.created")]),
        )],
    )
}

#[test]
fn the_provision_arms_match_their_pinned_answers() {
    let rows = table();
    let manifest = provision_manifest();

    let report = run_provision(
        &manifest,
        &Provisioner::new().answering("cache", ids(&[("endpoint", "x")])),
    );
    let transition = report.transition("cache").expect("a declared system");
    assert_eq!(
        transition.achieved().as_str(),
        pin(&rows, "provision", "ids_satisfy.verdict")
    );
    assert_eq!(
        transition.announced().len().to_string(),
        pin(&rows, "provision", "ids_satisfy.announced.count")
    );
    assert_eq!(
        report.announcements().len().to_string(),
        pin(&rows, "provision", "ids_satisfy.announcements.count")
    );
    assert_eq!(
        report.converged().to_string(),
        pin(&rows, "provision", "ids_satisfy.success")
    );

    let report = run_provision(
        &manifest,
        &Provisioner::new().answering("cache", ids(&[("other", "x")])),
    );
    let transition = report.transition("cache").expect("a declared system");
    assert_eq!(
        transition.achieved().as_str(),
        pin(&rows, "provision", "ids_missing.verdict")
    );
    assert_eq!(
        transition.announced().len().to_string(),
        pin(&rows, "provision", "ids_missing.port.announced.count"),
        "the reference listed the declared event here; the port does not"
    );
    assert_eq!(
        report.announcements().len().to_string(),
        pin(&rows, "provision", "ids_missing.port.announcements.count")
    );

    let report = run_provision(
        &manifest,
        &Provisioner::new().erroring(
            "cache",
            converge_kernel::Fault::new("refused").expect("a fault"),
        ),
    );
    let transition = report.transition("cache").expect("a declared system");
    assert_eq!(
        transition.achieved().as_str(),
        pin(&rows, "provision", "seam_error.verdict")
    );
    assert_eq!(
        transition.announced().len().to_string(),
        pin(&rows, "provision", "seam_error.announced.count")
    );
    assert_eq!(
        if transition.fault().is_some() {
            "carried"
        } else {
            "dropped"
        },
        pin(&rows, "provision", "seam_error.fault")
    );

    let empty = run_provision(&Manifest::new(), &Provisioner::new());
    assert_eq!(
        empty.converged().to_string(),
        pin(&rows, "provision", "empty_manifest.success")
    );
    assert_eq!(
        empty.transitions().len().to_string(),
        pin(&rows, "provision", "empty_manifest.transitions")
    );
    assert_eq!(
        decide(&Manifest::new(), &Observer::new())
            .verdict()
            .as_str(),
        pin(&rows, "provision", "empty_manifest.port.verdict")
    );
}

// --------------------------------------------------------------------------- #
// I. what the port adds to the declaration surface
// --------------------------------------------------------------------------- #

#[test]
fn a_declaration_read_from_text_names_its_end_states() {
    assert_eq!(EndState::parse("ok"), Ok(EndState::Ok));
    assert_eq!(EndState::parse("failed"), Ok(EndState::Failed));
    assert_eq!(EndState::parse("skipped"), Ok(EndState::Skipped));
    assert_eq!(EndState::parse("pending"), Ok(EndState::Pending));
    assert_eq!(
        EndState::parse("nonsense").expect_err("a refusal").code(),
        "unknown_operation"
    );
}
