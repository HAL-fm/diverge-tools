//! Every refusal this crate can answer, reachable through the surface, with a stable code.
//!
//! A refusal is consumed by a caller that has to route it, so the code is a contract: one code per
//! reason, none of them empty, and a message a person can read. The table builds each one the way a
//! caller would, so a variant that stopped being reachable - or that started sharing a code with
//! another - fails here rather than in somebody's routing table.

mod support;

use std::collections::BTreeSet;

use converge_kernel::{
    Announcement, Fault, Manifest, Observation, Operation, Procedure, Records, Refusal, Verdict,
};
use support::desired;

/// A declaration that is refused for one reason every time it is asked.
fn broken_manifest() -> Manifest {
    let mut manifest = Manifest::new();
    manifest.insert_desired("cache", desired("cache", &[], "missing.procedure"));
    manifest
}

fn refused<T>(result: Result<T, Refusal>) -> Refusal {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(refusal) => refusal,
    }
}

#[test]
fn every_refusal_code_is_reachable() {
    let mut seen: Vec<Refusal> = Vec::new();

    seen.push(refused(Procedure::new("", Operation::Provision)));
    seen.push(refused(Fault::new("Not A Code")));
    seen.push(refused(Procedure::declared("cache.provision", "explode")));

    let mut manifest = Manifest::new();
    manifest.insert_desired("cache", desired("cache", &[], "missing.procedure"));
    seen.push(refused(manifest.admit()));

    let mut records = Records::new();
    records
        .record_observation("cache", Observation::absent())
        .expect("a first observation");
    seen.push(refused(
        records.record_observation("cache", Observation::unknown()),
    ));

    let codes: Vec<&'static str> = seen.iter().map(Refusal::code).collect();
    assert_eq!(codes.len(), 5, "one case per refusal");
    let unique: BTreeSet<&str> = codes.iter().copied().collect();
    assert_eq!(unique.len(), codes.len(), "no two refusals share a code");
    assert!(unique.iter().all(|code| !code.is_empty()));
    for refusal in &seen {
        let message = refusal.to_string();
        assert!(!message.is_empty(), "{} has no message", refusal.code());
        assert!(
            message.bytes().all(|byte| byte.is_ascii()),
            "{} has a non-ASCII message",
            refusal.code()
        );
    }
}

#[test]
fn the_refusal_codes_are_the_documented_strings() {
    let expected = [
        "empty_field",
        "invalid_name",
        "unknown_operation",
        "invalid_manifest",
        "duplicate_record",
    ];
    let mut records = Records::new();
    records
        .record_observation("cache", Observation::absent())
        .expect("a first observation");

    let produced = [
        refused(Procedure::new("", Operation::Provision)).code(),
        refused(Fault::new("Not A Code")).code(),
        refused(Procedure::declared("cache.provision", "explode")).code(),
        refused(broken_manifest().admit()).code(),
        refused(records.record_observation("cache", Observation::unknown())).code(),
    ];

    assert_eq!(produced, expected);
}

#[test]
fn a_refusal_names_the_field_it_refused() {
    assert_eq!(
        refused(Procedure::new("", Operation::Provision)),
        Refusal::EmptyField("procedure name".to_owned())
    );
    assert_eq!(
        refused(Announcement::new("")),
        Refusal::EmptyField("announcement event".to_owned())
    );
    assert_eq!(
        refused(Fault::new("Two Words")),
        Refusal::InvalidName {
            kind: "fault code".to_owned(),
            name: "Two Words".to_owned(),
        }
    );
    assert_eq!(
        refused(Procedure::declared("cache.provision", "explode")),
        Refusal::UnknownOperation("explode".to_owned())
    );
    assert_eq!(
        refused(Fault::detailed("refused", "  ")),
        Refusal::EmptyField("fault detail".to_owned())
    );
}

#[test]
fn a_refused_manifest_carries_the_whole_list_and_selects_one() {
    let mut manifest = Manifest::new();
    manifest.insert_desired("beta", desired("beta", &[], "missing.b"));
    manifest.insert_desired("alpha", desired("alpha", &[], "missing.a"));
    let refusal = refused(manifest.admit());

    assert_eq!(refusal.code(), "invalid_manifest");
    assert_eq!(refusal.findings().len(), 2);
    assert_eq!(
        refusal.selected().map(|finding| finding.subject()),
        Some("alpha"),
        "the selection is the finding order's first"
    );
    assert!(!refusal.to_string().is_empty());
}

#[test]
fn any_other_refusal_selects_no_finding() {
    let refusal = refused(Procedure::new("", Operation::Provision));
    assert!(refusal.findings().is_empty());
    assert!(refusal.selected().is_none());
}

#[test]
fn a_fault_carries_a_code_and_an_optional_detail() {
    let coded = Fault::new("unreachable").expect("a fault");
    assert_eq!(coded.code(), "unreachable");
    assert_eq!(coded.detail(), None);
    assert_eq!(coded.to_string(), "unreachable");

    let detailed = Fault::detailed("unreachable", "connection refused").expect("a fault");
    assert_eq!(detailed.detail(), Some("connection refused"));
    assert!(detailed.to_string().contains("connection refused"));
    assert!(detailed.to_string().bytes().all(|byte| byte.is_ascii()));
}

#[test]
fn the_duplicate_record_refusal_names_the_key_it_protected() {
    let mut records = Records::new();
    records
        .record_transition("cache", "cache.provision", Verdict::Converged)
        .expect("a first record");
    let refusal = refused(records.record_transition("cache", "cache.provision", Verdict::Failed));
    assert_eq!(
        refusal,
        Refusal::DuplicateRecord {
            kind: "transition",
            subject: "cache/cache.provision".to_owned(),
        }
    );
    assert!(refusal.to_string().contains("cache/cache.provision"));
    assert_eq!(
        records.transition("cache", "cache.provision"),
        Some(Verdict::Converged)
    );
}

#[test]
fn a_procedure_named_with_whitespace_is_refused_and_one_with_a_slug_is_not() {
    assert!(Procedure::new("  ", Operation::Observe).is_err());
    assert!(Procedure::new("a.b_c-d", Operation::Observe).is_ok());
}
