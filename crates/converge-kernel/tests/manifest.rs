//! The declaration half: construction, the desired-state predicate, and every finding a broken
//! declaration earns.
//!
//! The ported cases cite the reference test they came from. The cases below them are the ones this
//! crate adds: the finding codes as a table, the order the findings come back in, and the refusal
//! selection over it.

mod support;

use std::collections::BTreeSet;

use converge_kernel::{
    Announcement, DesiredState, EndState, Finding, FindingCode, Manifest, Operation, Procedure,
    Refusal,
};
use support::{announcement, build, desired, ids, procedure, shipped};

fn refused<T>(result: Result<T, Refusal>) -> Refusal {
    match result {
        Ok(_) => unreachable!("expected a refusal"),
        Err(refusal) => refusal,
    }
}

// --------------------------------------------------------------------------- #
// Procedure declaration
// --------------------------------------------------------------------------- #

// ported: tests/test_manifest.py::test_requires_an_operation
#[test]
fn requires_an_operation() {
    let refusal = refused(Procedure::declared("x.bad", "explode"));
    assert_eq!(refusal, Refusal::UnknownOperation("explode".to_owned()));
    assert_eq!(refusal.code(), "unknown_operation");
}

// ported: tests/test_manifest.py::test_requires_a_name
#[test]
fn requires_a_name() {
    let refusal = refused(Procedure::declared("  ", "provision"));
    assert_eq!(refusal, Refusal::EmptyField("procedure name".to_owned()));
    assert_eq!(refusal.code(), "empty_field");
}

// ported: tests/test_manifest.py::test_success_failure_chain_announcements_are_declarations
#[test]
fn success_failure_chain_and_announcements_are_declarations() {
    let declared = Procedure::declared("secrets.namespace.provision", "provision")
        .expect("a declaration")
        .with_success(EndState::Ok)
        .with_failure(EndState::Failed)
        .with_chain(["secrets.creds.vend"])
        .with_announcements([announcement("tenant.secrets.namespace.created")]);

    assert_eq!(declared.operation(), Operation::Provision);
    assert_eq!(declared.chain(), ["secrets.creds.vend"]);
    assert_eq!(
        declared.announcements()[0].event(),
        "tenant.secrets.namespace.created"
    );
    assert_eq!(declared.success(), EndState::Ok);
    assert_eq!(declared.failure(), EndState::Failed);
}

// ported: tests/test_manifest.py::test_announcement_is_the_sm182_hook
#[test]
fn an_announcement_is_a_declared_side_effect_not_a_runtime_action() {
    let declared = Announcement::new("tenant.mesh.network.created")
        .expect("an event")
        .with_schema("mesh.v1")
        .expect("a schema");
    assert_eq!(declared.event(), "tenant.mesh.network.created");
    assert_eq!(declared.schema(), Some("mesh.v1"));

    let nameless = refused(Announcement::new("   "));
    assert_eq!(nameless.code(), "empty_field");
    let bare = Announcement::new("tenant.mesh.network.created").expect("an event");
    assert_eq!(bare.schema(), None);
}

// --------------------------------------------------------------------------- #
// DesiredState end-state predicate
// --------------------------------------------------------------------------- #

// ported: tests/test_manifest.py::test_satisfied_when_all_declared_fields_present
#[test]
fn satisfied_when_every_declared_field_is_present() {
    let state = DesiredState::new("secrets")
        .expect("a system")
        .with_fields(["mount", "role"]);
    assert!(state.satisfied_by(&ids(&[("mount", "a/kv"), ("role", "acme")])));
    assert!(!state.satisfied_by(&ids(&[])));
}

// ported: tests/test_manifest.py::test_empty_or_none_field_means_not_converged
#[test]
fn an_absent_or_empty_field_means_not_converged() {
    let state = DesiredState::new("mesh")
        .expect("a system")
        .with_fields(["network"]);
    assert!(!state.satisfied_by(&ids(&[])));
    assert!(!state.satisfied_by(&ids(&[("network", "")])));
    assert!(!state.satisfied_by(&ids(&[("network", "   ")])));
    assert_eq!(state.unsatisfied_fields(&ids(&[])), ["network"]);
}

// ported: tests/test_manifest.py::test_no_fields_means_trivially_converged
#[test]
fn no_declared_fields_is_trivially_satisfied() {
    let state = DesiredState::new("database").expect("a system");
    assert!(state.satisfied_by(&ids(&[])));
}

// --------------------------------------------------------------------------- #
// Validation, both directions
// --------------------------------------------------------------------------- #

// ported: tests/test_manifest.py::test_default_manifest_is_valid
#[test]
fn the_shipped_shape_validates_clean() {
    let manifest = shipped();
    assert_eq!(manifest.validate(), Vec::<Finding>::new());
    assert!(manifest.is_valid());
    assert!(manifest.admit().is_ok());
    assert!(!manifest.procedures().is_empty());
    assert!(!manifest.desired().is_empty());
}

// ported: tests/test_manifest.py::test_all_provision_steps_are_declared
#[test]
fn every_declared_system_names_a_declared_procedure() {
    let manifest = shipped();
    assert_eq!(manifest.desired().len(), 10);
    for (system, state) in manifest.desired() {
        let named = state.procedure().expect("a declared procedure");
        assert!(
            manifest.procedures().contains_key(named),
            "{system} names {named}, which is not in the registry"
        );
    }
}

// ported: tests/test_manifest.py::test_chain_targets_all_resolve
#[test]
fn every_chain_target_resolves() {
    let manifest = shipped();
    for procedure in manifest.procedures().values() {
        for target in procedure.chain() {
            assert!(manifest.procedures().contains_key(target));
        }
    }
}

// ported: tests/test_manifest.py::test_flags_a_dangling_desired_procedure
#[test]
fn flags_a_dangling_desired_procedure() {
    let mut manifest = shipped();
    manifest.replace_desired(
        "secrets",
        desired("secrets", &["mount"], "no.such.procedure"),
    );
    assert!(!manifest.is_valid());
    let findings = manifest.validate();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code(), FindingCode::UndeclaredProcedure);
    assert_eq!(findings[0].subject(), "secrets");
    assert_eq!(findings[0].code_str(), "undeclared_procedure");
}

// ported: tests/test_manifest.py::test_flags_a_dangling_chain_target
#[test]
fn flags_a_dangling_chain_target() {
    let mut manifest = shipped();
    manifest.replace_procedure(
        "secrets.provision",
        procedure("secrets.provision", Operation::Provision).with_chain(["does.not.exist"]),
    );
    assert!(!manifest.is_valid());
    let findings = manifest.validate();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code(), FindingCode::UndeclaredChainTarget);
    assert_eq!(findings[0].subject(), "secrets.provision");
}

// ported: tests/test_manifest.py::test_flags_mismatched_key_vs_system
#[test]
fn flags_a_key_that_does_not_name_its_system() {
    let manifest = build(
        &[("typo", desired("secrets", &["mount"], "secrets.provision"))],
        &[(
            "secrets.provision",
            procedure("secrets.provision", Operation::Provision),
        )],
    );
    assert!(!manifest.is_valid());
    let findings = manifest.validate();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code(), FindingCode::SystemKeyMismatch);
    assert_eq!(findings[0].subject(), "typo");
}

// ported: tests/test_manifest.py::test_flags_mismatched_registry_key_vs_name
#[test]
fn flags_a_registry_key_that_does_not_name_its_procedure() {
    let manifest = build(
        &[(
            "secrets",
            desired("secrets", &["mount"], "secrets.provision"),
        )],
        &[(
            "wrong.key",
            procedure("secrets.provision", Operation::Provision),
        )],
    );
    assert!(!manifest.is_valid());
    let findings = manifest.validate();
    let codes: Vec<&'static str> = findings.iter().map(Finding::code_str).collect();
    // Two findings, as the reference answered: the desired entry names a procedure the registry
    // does not hold, and the registry key does not name the procedure it holds.
    assert_eq!(
        codes,
        ["undeclared_procedure", "procedure_key_mismatch"],
        "a wrong registry key breaks the declaration in both directions"
    );
}

// ported: tests/test_manifest.py::test_flags_empty_announcement_event
#[test]
fn flags_an_empty_announcement_event() {
    let mut manifest = shipped();
    manifest.replace_procedure(
        "workspace.provision",
        procedure("workspace.provision", Operation::Provision).with_announcements([]),
    );
    assert!(manifest.is_valid(), "an empty list is not an empty event");

    // A document can carry a blank event name; the declaration accepts it and validate reports it.
    manifest.replace_procedure(
        "workspace.provision",
        procedure("workspace.provision", Operation::Provision)
            .with_announcements([Announcement::declared("")]),
    );
    assert!(!manifest.is_valid());
    let findings = manifest.validate();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code(), FindingCode::EmptyAnnouncement);
    assert_eq!(findings[0].subject(), "workspace.provision");
}

#[test]
fn flags_a_blank_field_name() {
    let mut manifest = shipped();
    manifest.replace_desired(
        "names",
        desired("names", &["intent", "  "], "names.provision"),
    );
    assert!(!manifest.is_valid());
    let findings = manifest.validate();
    assert_eq!(findings.len(), 1);
    assert_eq!(findings[0].code(), FindingCode::EmptyFieldName);
}

// --------------------------------------------------------------------------- #
// The finding table, its order, and the refusal selection
// --------------------------------------------------------------------------- #

#[test]
fn every_finding_code_is_reachable_and_distinct() {
    let manifest = build(
        &[
            ("k", desired("other", &[], "p")),
            ("fields", desired("fields", &[""], "p")),
            ("dangling", desired("dangling", &[], "missing")),
        ],
        &[
            ("renamed", procedure("declared", Operation::Provision)),
            (
                "p",
                procedure("p", Operation::Provision)
                    .with_chain(["absent"])
                    .with_announcements([Announcement::declared("")]),
            ),
        ],
    );

    let findings = manifest.validate();
    let codes: BTreeSet<&'static str> = findings.iter().map(Finding::code_str).collect();
    let expected: BTreeSet<&'static str> = [
        "system_key_mismatch",
        "empty_field_name",
        "undeclared_procedure",
        "procedure_key_mismatch",
        "undeclared_chain_target",
        "empty_announcement",
    ]
    .into_iter()
    .collect();
    assert_eq!(codes, expected, "{findings:?}");
    assert_eq!(findings.len(), 6, "one finding per code, none shared");
    for finding in &findings {
        assert!(
            !finding.detail().is_empty(),
            "{} has no message",
            finding.code_str()
        );
        assert!(finding.to_string().bytes().all(|byte| byte.is_ascii()));
    }
}

#[test]
fn findings_come_back_sorted_by_subject_then_code() {
    let mut manifest = Manifest::new();
    manifest.insert_desired("zeta", desired("zeta", &[""], "missing.z"));
    manifest.insert_desired("alpha", desired("alpha", &[""], "missing.a"));
    manifest.insert_desired("mid", desired("mid", &[], ""));

    let findings = manifest.validate();
    let subjects: Vec<&str> = findings.iter().map(Finding::subject).collect();
    assert!(
        subjects.windows(2).all(|pair| pair[0] <= pair[1]),
        "not sorted by subject: {subjects:?}"
    );
    let alpha: Vec<&'static str> = findings
        .iter()
        .filter(|finding| finding.subject() == "alpha")
        .map(Finding::code_str)
        .collect();
    assert_eq!(
        alpha,
        ["empty_field_name", "undeclared_procedure"],
        "one subject's findings are ordered by code"
    );
}

#[test]
fn the_refusal_is_the_least_finding() {
    let mut manifest = Manifest::new();
    manifest.insert_desired("beta", desired("beta", &[], "missing.b"));
    manifest.insert_desired("alpha", desired("alpha", &[], "missing.a"));

    let selected = manifest.refusal().expect("a finding");
    assert_eq!(selected.subject(), "alpha");
    assert_eq!(selected.code_str(), "undeclared_procedure");

    let refusal = manifest.admit().expect_err("a refused declaration");
    assert_eq!(refusal.code(), "invalid_manifest");
    assert_eq!(refusal.findings().len(), 2);
    assert_eq!(refusal.selected(), Some(&selected));
    assert!(!refusal.to_string().is_empty());
    assert!(refusal.to_string().bytes().all(|byte| byte.is_ascii()));
}

#[test]
fn a_sound_declaration_has_no_refusal() {
    let manifest = shipped();
    assert!(manifest.refusal().is_none());
    assert!(manifest.admit().is_ok());
}

#[test]
fn procedure_text_parses_its_operation_and_end_states() {
    assert_eq!(Operation::parse("observe"), Ok(Operation::Observe));
    assert_eq!(Operation::parse("provision"), Ok(Operation::Provision));
    assert_eq!(Operation::parse("teardown"), Ok(Operation::Teardown));
    assert_eq!(Operation::ALL.len(), 3);
    assert_eq!(EndState::parse("skipped"), Ok(EndState::Skipped));
    assert_eq!(
        refused(EndState::parse("exploded")),
        Refusal::UnknownOperation("exploded".to_owned())
    );
    for operation in Operation::ALL {
        assert_eq!(Operation::parse(operation.as_str()), Ok(operation));
    }
}

#[test]
fn a_manifest_keyed_by_its_declarations_cannot_carry_a_key_mismatch() {
    let manifest = build(
        &[(
            "secrets",
            desired("secrets", &["mount"], "secrets.provision"),
        )],
        &[(
            "secrets.provision",
            procedure("secrets.provision", Operation::Provision),
        )],
    );
    assert!(manifest.is_valid());
    assert_eq!(manifest.systems().collect::<Vec<&str>>(), ["secrets"]);
}

// --------------------------------------------------------------------------- #
// A key declared twice
// --------------------------------------------------------------------------- #

/// A system declared twice is a finding, not a silent overwrite.
///
/// A map keeps the last declaration and drops the first, so before this the document validated was
/// not the document written and nothing said so.
#[test]
fn a_system_declared_twice_is_refused() {
    let mut manifest = Manifest::new();
    manifest.insert_desired("cache", desired("cache", &[], "cache.provision"));
    manifest.insert_desired("cache", desired("cache", &["mount"], "cache.provision"));

    assert!(!manifest.is_valid());
    let findings = manifest.validate();
    let duplicate = findings
        .iter()
        .find(|finding| finding.code() == FindingCode::DuplicateSystem)
        .expect("the duplicate is reported");
    assert_eq!(duplicate.subject(), "cache");
    assert_eq!(duplicate.code_str(), "duplicate_system");
}

/// A procedure declared twice is a finding on the same terms.
#[test]
fn a_procedure_declared_twice_is_refused() {
    let mut manifest = Manifest::new();
    manifest.insert_procedure(
        "cache.provision",
        procedure("cache.provision", Operation::Provision),
    );
    manifest.insert_procedure(
        "cache.provision",
        procedure("cache.provision", Operation::Provision).with_chain(["other.provision"]),
    );

    assert!(!manifest.is_valid());
    let findings = manifest.validate();
    let duplicate = findings
        .iter()
        .find(|finding| finding.code() == FindingCode::DuplicateProcedure)
        .expect("the duplicate is reported");
    assert_eq!(duplicate.subject(), "cache.provision");
    assert_eq!(duplicate.code_str(), "duplicate_procedure");
}

/// The finding set does not depend on the order the duplicated keys arrived in.
#[test]
fn the_duplicate_findings_do_not_depend_on_declaration_order() {
    fn with(order: &[&str]) -> Manifest {
        let mut manifest = Manifest::new();
        for key in order {
            manifest.insert_desired(*key, desired(key, &[], "cache.provision"));
            manifest.insert_desired(*key, desired(key, &[], "cache.provision"));
        }
        manifest
    }

    let forward = with(&["alpha", "beta"]);
    let backward = with(&["beta", "alpha"]);
    assert_eq!(
        forward.validate(),
        backward.validate(),
        "the same duplicates in the other order earn the same findings"
    );
    assert_eq!(
        forward
            .validate()
            .iter()
            .filter(|finding| finding.code() == FindingCode::DuplicateSystem)
            .count(),
        2,
        "one duplicate finding per duplicated key"
    );
}

/// Amending a declaration is not declaring it twice: the same key may be replaced without a finding.
#[test]
fn replacing_a_declaration_is_not_a_duplicate() {
    let mut manifest = shipped();
    assert!(manifest.is_valid(), "the fixture is sound");

    manifest.replace_desired("names", desired("names", &["intent"], "names.provision"));
    manifest.replace_procedure(
        "names.provision",
        procedure("names.provision", Operation::Provision),
    );

    assert!(
        manifest.is_valid(),
        "an amendment carries no duplicate finding: {:?}",
        manifest.validate()
    );
}
