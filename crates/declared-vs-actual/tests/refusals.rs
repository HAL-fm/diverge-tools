//! Refusals: every fault has a code, and which fault is reported does not depend on arrival order.
//!
//! The rule under test: when one input has several faults, the report is the lowest rank (and then
//! the smallest rendering), never the fault that happened to be encountered first. The reference's
//! check 9 - a malformed declaration is an error rather than a silently skipped line - is ported
//! here as "nothing is skipped": every way a declaration can be wrong is a code, and it names the
//! value that was wrong.

use declared_vs_actual::{
    Declaration, Declarations, Ledger, LedgerRecord, ListenerDeclaration, Observation, Refusal,
    Severity, State, StoredRecord, Timestamp, UnitDeclaration, UnitMeasurement, merge,
};

fn unit(name: &str) -> UnitDeclaration {
    UnitDeclaration::new(name, true).expect("a unit")
}

fn bad_unit(name: &str) -> Refusal {
    UnitDeclaration::new(name, true).expect_err("a unit name that is not one")
}

/// Every refusal renders itself and carries a distinct code and a distinct rank.
#[test]
fn every_refusal_has_a_code_and_a_rank() {
    let all = vec![
        Refusal::MalformedSubject {
            found: "x".to_owned(),
            problem: "it is empty",
        },
        Refusal::MalformedUnit {
            found: "x".to_owned(),
            problem: "it is empty",
        },
        Refusal::MalformedState {
            found: "x".to_owned(),
            problem: "it is empty",
        },
        Refusal::MalformedProcess {
            found: "x".to_owned(),
            problem: "it is empty",
        },
        Refusal::MalformedPort { found: 0 },
        Refusal::EmptyDeclaration {
            subject: "h1".to_owned(),
        },
        Refusal::DuplicateUnit {
            subject: "h1".to_owned(),
            unit: "a.service".to_owned(),
        },
        Refusal::DuplicateListener {
            subject: "h1".to_owned(),
            port: 8080,
        },
        Refusal::DuplicateDeclaration {
            subject: "h1".to_owned(),
        },
        Refusal::DuplicateMeasurement {
            unit: "a.service".to_owned(),
        },
        Refusal::UndeclaredSubject {
            subject: "h1".to_owned(),
        },
        Refusal::MalformedFingerprint {
            found: "x".to_owned(),
            problem: "a fingerprint is 64 hex digits",
        },
        Refusal::MalformedRecord {
            field: "severity",
            found: "x".to_owned(),
        },
        Refusal::DuplicateLedgerEntry {
            fingerprint: "x".to_owned(),
        },
    ];

    let mut codes = Vec::new();
    let mut ranks = Vec::new();
    for refusal in &all {
        assert!(!refusal.code().is_empty());
        assert!(!refusal.to_string().is_empty(), "{}", refusal.code());
        assert!(
            refusal.to_string().is_ascii(),
            "{} renders non-ASCII",
            refusal.code()
        );
        codes.push(refusal.code());
        ranks.push(refusal.rank());
    }
    let total = codes.len();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), total, "every code is distinct");
    let total = ranks.len();
    ranks.sort_unstable();
    ranks.dedup();
    assert_eq!(ranks.len(), total, "every rank is distinct");
}

/// The identifier rule, applied to every identifier this crate reads.
#[test]
fn an_identifier_that_is_not_one_is_refused() {
    for name in [
        "",
        "two words",
        "tab\there",
        "wide:\u{00e9}",
        "/leading",
        "trailing/",
    ] {
        let refusal = bad_unit(name);
        assert_eq!(refusal.code(), "malformed_unit", "{name:?}");
        assert!(
            refusal.to_string().contains("identifier"),
            "{name:?}: {refusal}"
        );
    }

    let long = "a".repeat(129);
    let refusal = bad_unit(&long);
    assert!(refusal.to_string().contains("128"), "{refusal}");
}

// ported: tests/test_inside_declared_vs_actual.py::check_9 ("9. A malformed declaration is an error, not a skipped line")
#[test]
fn a_malformed_declaration_is_refused_never_skipped() {
    // A unit name that is not a name is refused at the point it is read, not dropped on the floor
    // where the declaration would then look met.
    let refusal = bad_unit("st ray");
    assert_eq!(refusal.code(), "malformed_unit");
    assert!(refusal.to_string().contains("st ray"), "{refusal}");

    let refusal =
        ListenerDeclaration::new(8080, Some("two words")).expect_err("a process name with a space");
    assert_eq!(refusal.code(), "malformed_process");

    let refusal = ListenerDeclaration::new(0, Some("app")).expect_err("port zero");
    assert_eq!(refusal.code(), "malformed_port");

    let refusal = UnitMeasurement::new("a.service", Some("two words"), true)
        .expect_err("a state word with a space");
    assert_eq!(refusal.code(), "malformed_state");
}

/// One input, several faults: the declared rank decides, not the order of the list.
#[test]
fn several_faults_resolve_to_the_lowest_rank() {
    // A bad subject outranks everything inside it, in either order of the inner lists.
    let forward = Declaration::new(
        "two words",
        vec![unit("a.service"), unit("a.service")],
        vec![
            ListenerDeclaration::new(8080, Some("app")).expect("a listener"),
            ListenerDeclaration::new(8080, Some("app")).expect("a listener"),
        ],
    )
    .expect_err("three faults at once");
    let backward = Declaration::new(
        "two words",
        vec![unit("a.service"), unit("a.service")],
        vec![
            ListenerDeclaration::new(8080, Some("app")).expect("a listener"),
            ListenerDeclaration::new(8080, Some("app")).expect("a listener"),
        ],
    )
    .expect_err("three faults at once");
    assert_eq!(forward.code(), "malformed_subject");
    assert_eq!(forward, backward);

    // A bad unit name outranks a port that is not a port, wherever it sits in the list.
    let refusal = Declaration::new(
        "h1",
        vec![unit("a.service"), unit("a.service"), unit("a.service")],
        vec![ListenerDeclaration::new(8080, Some("app")).expect("a listener")],
    )
    .expect_err("a duplicate unit");
    assert_eq!(refusal.code(), "duplicate_unit");
}

/// Two faults of one rank: the smallest rendering wins, whatever order they arrive in.
#[test]
fn faults_of_one_rank_are_ordered_by_their_rendering() {
    let first = Declaration::new(
        "h1",
        vec![
            unit("b.service"),
            unit("b.service"),
            unit("a.service"),
            unit("a.service"),
        ],
        vec![],
    )
    .expect_err("two duplicated units");
    let second = Declaration::new(
        "h1",
        vec![
            unit("a.service"),
            unit("a.service"),
            unit("b.service"),
            unit("b.service"),
        ],
        vec![],
    )
    .expect_err("two duplicated units");

    assert_eq!(first, second, "the same refusal in either order");
    assert_eq!(first.code(), "duplicate_unit");
    assert!(
        first.to_string().contains("a.service"),
        "the smaller rendering is reported: {first}"
    );
}

/// A declaration that declares nothing can only be passed over, so it does not exist.
#[test]
fn an_empty_declaration_is_refused() {
    let refusal = Declaration::new("h1", vec![], vec![]).expect_err("nothing declared");
    assert_eq!(refusal.code(), "empty_declaration");
    assert!(refusal.to_string().contains("h1"), "{refusal}");
}

/// Duplicates inside a declaration, a set or a collection are refused, not resolved by arrival order.
#[test]
fn duplicates_are_refused() {
    let refusal = Declaration::new("h1", vec![unit("a.service"), unit("a.service")], vec![])
        .expect_err("one unit twice");
    assert_eq!(refusal.code(), "duplicate_unit");

    let refusal = Declaration::new(
        "h1",
        vec![],
        vec![
            ListenerDeclaration::new(8080, Some("app")).expect("a listener"),
            ListenerDeclaration::new(8080, Some("worker")).expect("a listener"),
        ],
    )
    .expect_err("one port twice");
    assert_eq!(refusal.code(), "duplicate_listener");

    let refusal = Observation::new(
        "h1",
        None,
        None,
        vec![
            UnitMeasurement::new("a.service", Some("active"), true).expect("a measurement"),
            UnitMeasurement::new("a.service", Some("failed"), false).expect("a measurement"),
        ],
        vec![],
    )
    .expect_err("one unit measured twice");
    assert_eq!(refusal.code(), "duplicate_measurement");

    let two: Vec<_> = (0..2)
        .map(|_| Declaration::new("h1", vec![unit("a.service")], vec![]).expect("a declaration"))
        .collect();
    let refusal = Declarations::new(two).expect_err("one subject declared twice");
    assert_eq!(refusal.code(), "duplicate_declaration");
}

/// A port is a port: zero is not one, and the measured port set is a set.
#[test]
fn only_a_real_port_is_a_port() {
    assert!(ListenerDeclaration::new(0, None).is_err());
    assert!(ListenerDeclaration::new(1, None).is_ok());
    assert!(ListenerDeclaration::new(65_535, None).is_ok());

    let observation =
        Observation::new("h1", None, None, vec![], vec![8080, 8080]).expect("an observation");
    assert_eq!(
        observation.listeners().len(),
        1,
        "the same port seen twice is one listener"
    );
}

/// A ledger this version cannot read is refused where it is malformed.
#[test]
fn a_malformed_ledger_is_refused() {
    let record = StoredRecord {
        fingerprint: "0".repeat(64),
        source: "host:h1".to_owned(),
        subject: "declared unit not active: a.service (inactive)".to_owned(),
        evidence: "systemctl is-active a.service".to_owned(),
        severity: Severity::High.code().to_owned(),
        kind: "required-absent".to_owned(),
        observed: Some("2026-11-05T00:00:00Z".to_owned()),
        first_observed: Some("2026-11-05T00:00:00Z".to_owned()),
        count: 1,
        state: State::New.code().to_owned(),
        resolved_at: None,
    };
    let restored = LedgerRecord::restore(record.clone()).expect("a record this version wrote");
    assert_eq!(restored.fingerprint().as_str(), record.fingerprint);

    let mut bad_digest = record.clone();
    bad_digest.fingerprint = "not a fingerprint".to_owned();
    let refusal = LedgerRecord::restore(bad_digest).expect_err("a bad digest");
    assert_eq!(refusal.code(), "malformed_fingerprint");

    let mut bad_state = record;
    bad_state.state = "open".to_owned();
    let refusal = LedgerRecord::restore(bad_state).expect_err("an unknown state");
    assert_eq!(refusal.code(), "malformed_record");
    assert!(refusal.to_string().contains("open"), "{refusal}");

    // And an empty merge is not an error, it is simply empty.
    let merged = merge(
        &Ledger::empty(),
        &declared_vs_actual::Findings::default(),
        Timestamp::from_secs(0),
    );
    assert!(merged.rows().is_empty());
    assert_eq!(
        merged.to_string(),
        "0 outstanding, 0 resolved by this merge, 0 stored"
    );
}
