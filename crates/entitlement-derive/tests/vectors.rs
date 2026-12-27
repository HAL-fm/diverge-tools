//! The vectors: sixteen `lanes_for` outcomes and both plan modes.
//!
//! Every expectation in this file was produced by running the reference's
//! `derive_entitlements.py::lanes_for` (lines 109-137) and `plan` (lines 145-178) and renaming its
//! deployment vocabulary to the generic one in `support`. Two expectations differ from the
//! reference on purpose and say so where they are: an embedded grant (the reference searches the
//! grant text, lines 41 and 119) and the duplicate participant in the plan vectors (the reference
//! keeps the last record it read, line 166).

mod support;

use entitlement_derive::{Coverage, Entitlement, Record, derive, lanes_for, plan};
use support::{ROLE, grant, lanes};

/// Assert one `lanes_for` vector: the lanes, ascending, and the basis as a reader sees it.
fn vector(record: &Record, expected: &[&str], basis: &str) {
    let policy = support::policy();
    let (derived, decided) = lanes_for(record, &policy).expect("a well-formed record");
    assert_eq!(derived, lanes(expected), "lanes for {record:?}");
    assert_eq!(decided.to_string(), basis, "basis for {record:?}");
}

// ported: derive_entitlements.py::lanes_for lines 109-137, case 1
#[test]
fn a_wildcard_grant_admits_every_wildcard_lane() {
    vector(
        &Record::new("p:anyone").with_grants([grant("/*")]),
        &support::WILDCARD,
        "grant gateway/*",
    );
}

// ported: derive_entitlements.py::lanes_for lines 128-129, case 2
#[test]
fn a_local_alias_admits_the_local_lane_alone() {
    vector(
        &Record::new("p:anyone").with_grants([grant(":model:local-7b")]),
        &[support::LOCAL_LANE],
        "grant gateway/model:local-7b",
    );
}

// ported: derive_entitlements.py::lanes_for lines 130-131, case 3
#[test]
fn the_reviewer_pool_alias_admits_the_primary_lane_alone() {
    vector(
        &Record::new("p:anyone").with_grants([grant(":model:review-alias")]),
        &[support::PRIMARY_LANE],
        "grant gateway/model:review-alias",
    );
}

// ported: derive_entitlements.py::lanes_for lines 132-133, case 4
#[test]
fn a_model_scope_admits_the_worker_lanes() {
    vector(
        &Record::new("p:anyone").with_grants([grant(":model:alias-x")]),
        &support::WORKER,
        "grant gateway/model:alias-x",
    );
}

// ported: derive_entitlements.py::lanes_for lines 132-133, case 5
#[test]
fn a_model_scope_adds_the_reviewer_lane_when_the_role_is_held() {
    vector(
        &Record::new("p:anyone")
            .with_roles([ROLE])
            .with_grants([grant(":model:alias-x")]),
        &["lane-a", "lane-b", "lane-c", "lane-d", "lane-r"],
        "grant gateway/model:alias-x",
    );
}

// ported: derive_entitlements.py::lanes_for lines 135-136, case 6
#[test]
fn the_reviewer_role_alone_admits_the_reviewer_lane() {
    vector(
        &Record::new("p:anyone").with_roles([ROLE]),
        &[support::REVIEWER_LANE],
        "role example:role:reviewer",
    );
}

// ported: derive_entitlements.py::lanes_for lines 113-115, case 7
#[test]
fn an_explicit_profile_list_wins_over_a_wildcard_grant() {
    vector(
        &Record::new("p:anyone")
            .with_profiles(["lane-b"])
            .with_grants([grant("/*")]),
        &["lane-b"],
        "explicit inference.profiles",
    );
}

// ported: derive_entitlements.py::lanes_for line 114, case 8: an empty list is not truthy
#[test]
fn an_empty_explicit_profile_list_falls_through_to_the_grant() {
    vector(
        &Record::new("p:anyone")
            .with_profiles(Vec::<&str>::new())
            .with_grants([grant("/*")]),
        &support::WILDCARD,
        "grant gateway/*",
    );
}

// ported: derive_entitlements.py::lanes_for lines 118-134, case 9: the first match decides
#[test]
fn the_first_matching_grant_decides() {
    vector(
        &Record::new("p:anyone").with_grants([grant(":model:local-1"), grant("/*")]),
        &[support::LOCAL_LANE],
        "grant gateway/model:local-1",
    );
}

// ported: derive_entitlements.py::GRANT_RE line 41: either separator opens the scope
#[test]
fn a_slash_separator_is_a_grant_too() {
    vector(
        &Record::new("p:anyone").with_grants([grant("/model:alias-x")]),
        &support::WORKER,
        "grant gateway/model:alias-x",
    );
}

// ported: derive_entitlements.py::GRANT_RE line 41, case 11: a colon before the wildcard
#[test]
fn a_colon_wildcard_admits_every_wildcard_lane() {
    vector(
        &Record::new("p:anyone").with_grants([grant(":*")]),
        &support::WILDCARD,
        "grant gateway/*",
    );
}

// ported: derive_entitlements.py::lanes_for lines 123-124, case 12: the wildcard path never tests
// the role, so it never adds the reviewer lane
#[test]
fn a_wildcard_grant_never_adds_the_reviewer_lane() {
    vector(
        &Record::new("p:anyone")
            .with_roles([ROLE])
            .with_grants([grant("/*")]),
        &support::WILDCARD,
        "grant gateway/*",
    );
}

// ported: derive_entitlements.py::lanes_for lines 128-129, case 13
#[test]
fn a_local_alias_with_the_role_holds_the_local_lane_alone() {
    vector(
        &Record::new("p:anyone")
            .with_roles([ROLE])
            .with_grants([grant(":model:local-1")]),
        &[support::LOCAL_LANE],
        "grant gateway/model:local-1",
    );
}

// ported: derive_entitlements.py::lanes_for line 128, case 14: the prefix test is case-sensitive
#[test]
fn the_local_prefix_test_is_case_sensitive() {
    vector(
        &Record::new("p:anyone").with_grants([grant(":model:Local-1")]),
        &support::WORKER,
        "grant gateway/model:Local-1",
    );
}

// ported: derive_entitlements.py::GRANT_RE line 41, case 15: `model:` needs an alias
#[test]
fn an_empty_alias_is_not_a_grant() {
    vector(
        &Record::new("p:anyone").with_grants([grant(":model:")]),
        &[],
        "no inference grant",
    );
}

// Deviation 4. The reference searches the grant text (`GRANT_RE.search`, lines 41 and 119), so this
// record is entitled to every lane - a grant that says `deny` grants. Here the whole text is matched,
// so it is not a grant at all and the record falls through to no inference grant.
#[test]
fn a_grant_embedded_in_a_sentence_is_not_a_grant() {
    vector(
        &Record::new("p:anyone").with_grants([format!("deny {} please", grant("/*"))]),
        &[],
        "no inference grant",
    );
}

// Deviation 4, the other shape: a word that merely ends in the head. The reference's search finds
// `...inference:` inside `x...inference:` and grants every lane (line 119).
#[test]
fn a_word_ending_in_the_head_is_not_a_grant() {
    vector(
        &Record::new("p:anyone").with_grants([format!("x{}", grant("/*"))]),
        &[],
        "no inference grant",
    );
}

// ported: derive_entitlements.py::plan lines 152-166 and 168-176, union mode
#[test]
fn the_union_plan_reports_the_four_changes_the_reference_reports() {
    let policy = support::policy();
    let registry = support::registry();
    let derivation =
        derive(&support::records(), &policy, Coverage::Complete).expect("a derivation");
    let planned = plan(&registry, &derivation, false).expect("a plan");

    assert_eq!(
        support::changes(&planned),
        vec![
            (
                "lane-b".to_owned(),
                lanes(&["bob"]),
                lanes(&["alice", "bob"])
            ),
            ("lane-c".to_owned(), lanes(&[]), lanes(&["alice", "erin"])),
            ("lane-d".to_owned(), lanes(&[]), lanes(&["alice"])),
            ("lane-r".to_owned(), lanes(&[]), lanes(&["dave"])),
        ]
    );
    // The wildcard lane keeps both participants: bob is retired, and a union adds without removing.
    let wildcard = planned
        .lanes()
        .iter()
        .find(|lane| lane.lane() == support::PRIMARY_LANE)
        .expect("the primary lane is in the registry");
    assert!(!wildcard.changed());
    assert_eq!(wildcard.after(), lanes(&["alice", "bob"]));
}

// ported: derive_entitlements.py::plan lines 168-176, prune mode. Six changes, not five: the lane
// the registry carries that no rule can reach is emptied, and the participant who held it by union
// does not hand it to anyone.
#[test]
fn the_prune_plan_reports_the_six_changes_the_reference_reports() {
    let policy = support::policy();
    let registry = support::registry();
    let derivation =
        derive(&support::records(), &policy, Coverage::Complete).expect("a derivation");
    let planned = plan(&registry, &derivation, true).expect("a plan");

    assert_eq!(
        support::changes(&planned),
        vec![
            (
                "lane-a".to_owned(),
                lanes(&["alice", "bob"]),
                lanes(&["alice"])
            ),
            ("lane-b".to_owned(), lanes(&["bob"]), lanes(&["alice"])),
            ("lane-c".to_owned(), lanes(&[]), lanes(&["alice", "erin"])),
            ("lane-d".to_owned(), lanes(&[]), lanes(&["alice"])),
            ("lane-h".to_owned(), lanes(&["bob"]), lanes(&[])),
            ("lane-r".to_owned(), lanes(&[]), lanes(&["dave"])),
        ]
    );
    // The lane no rule can reach comes out empty: that empty allowlist is what makes prune a
    // revocation, and pinning it as `[alice]` would be a plan that hands a revoked lane on.
    let store_only = planned
        .lanes()
        .iter()
        .find(|lane| lane.lane() == support::STORE_ONLY_LANE)
        .expect("the store-only lane is in the registry");
    assert!(store_only.after().is_empty());
}

// Deviation 2. The reference's plan keeps the last record it read for a name (line 166), so the
// wildcard record below decides and alice holds all eight lanes; reordering the two records changes
// who may use what, silently. Here both records are reported and the lanes are the intersection -
// the four worker lanes the narrower record grants - which is the same lane set the change lists
// above were verified against.
#[test]
fn a_duplicate_participant_is_the_intersection_of_what_both_records_grant() {
    let policy = support::policy();
    let registry = support::registry();
    let derivation =
        derive(&support::records(), &policy, Coverage::Complete).expect("a derivation");
    let planned = plan(&registry, &derivation, false).expect("a plan");

    assert_eq!(
        support::entitlements(&planned),
        vec![
            (
                "alice".to_owned(),
                lanes(&support::WORKER),
                "grant gateway/model:alias-x".to_owned(),
                "agent".to_owned()
            ),
            (
                "dave".to_owned(),
                lanes(&["lane-r"]),
                format!("role {ROLE}"),
                "agent".to_owned()
            ),
            (
                "erin".to_owned(),
                lanes(&["lane-c"]),
                "grant gateway/model:local-2".to_owned(),
                "agent".to_owned()
            ),
        ]
    );
    let conflicts: Vec<&str> = planned
        .findings()
        .iter()
        .filter(|finding| finding.code() == "duplicate_participant")
        .filter_map(|finding| finding.participant())
        .collect();
    assert_eq!(conflicts, ["alice"]);
}

// ported: derive_entitlements.py::plan lines 162-164: the gap report
#[test]
fn the_gap_report_names_the_one_participant_that_consumes_inference_and_holds_nothing() {
    let policy = support::policy();
    let registry = support::registry();
    let derivation =
        derive(&support::records(), &policy, Coverage::Complete).expect("a derivation");

    for prune in [false, true] {
        let planned = plan(&registry, &derivation, prune).expect("a plan");
        assert_eq!(
            support::gaps(&planned),
            vec![(
                "carol".to_owned(),
                "agent".to_owned(),
                "no inference grant".to_owned()
            )],
            "gaps with prune = {prune}"
        );
    }
}

// ported: derive_entitlements.py::plan lines 155 and 160-161: a nameless record is dropped, and the
// gap list stays empty. This crate drops it too - an allowlist is a list of names - but reports it,
// because the reference's silence is how a record holding a wildcard grant disappears unnoticed.
#[test]
fn a_nameless_record_is_dropped_from_the_lanes_and_reported_once() {
    let policy = support::policy();
    let registry = support::registry();
    let derivation =
        derive(&support::records(), &policy, Coverage::Complete).expect("a derivation");
    let planned = plan(&registry, &derivation, false).expect("a plan");

    let unnamed: Vec<_> = planned
        .findings()
        .iter()
        .filter(|finding| finding.code() == "unidentifiable_record")
        .collect();
    assert_eq!(unnamed.len(), 1);
    assert_eq!(
        unnamed.first().map(|finding| finding.to_string()),
        Some("a record with no identifier holds 0 grant(s) and consumes inference".to_owned())
    );
    assert!(
        planned
            .gaps()
            .iter()
            .all(|gap| !gap.participant().is_empty()),
        "a gap is a named participant"
    );
}

// ported: derive_entitlements.py::plan line 155, with the case the story pins
#[test]
fn the_status_filter_skips_archived_and_retired_but_not_a_status_with_a_trailing_space() {
    let policy = support::policy();
    let records = vec![
        Record::new("p:archived")
            .with_status("Archived")
            .with_grants([grant("/*")]),
        Record::new("p:retired")
            .with_status("RETIRED")
            .with_grants([grant("/*")]),
        Record::new("p:spaced")
            .with_status("retired ")
            .with_grants([grant("/*")]),
        Record::new("p:active").with_grants([grant("/*")]),
    ];
    let derivation = derive(&records, &policy, Coverage::Complete).expect("a derivation");
    let names: Vec<&str> = derivation
        .entitlements()
        .iter()
        .map(Entitlement::participant)
        .collect();
    assert_eq!(names, ["active", "spaced"]);
}

// ported: derive_entitlements.py::plan line 158: the kind is carried from the record and defaults to
// `agent` when the record declares none.
#[test]
fn the_kind_is_carried_from_the_record_and_defaults_to_agent() {
    let policy = support::policy();
    let registry = support::registry();
    let records = vec![
        Record::new("p:alice")
            .with_kind("service")
            .with_grants([grant(":model:local-9")]),
        Record::new("p:erin").with_grants([grant(":model:local-8")]),
    ];
    let planned =
        entitlement_derive::plan_records(&registry, &records, &policy, Coverage::Complete, false)
            .expect("a plan");
    assert_eq!(
        support::entitlements(&planned)
            .into_iter()
            .map(|(participant, _, _, kind)| (participant, kind))
            .collect::<Vec<(String, String)>>(),
        [
            ("alice".to_owned(), "service".to_owned()),
            ("erin".to_owned(), "agent".to_owned())
        ]
    );
}
