//! Purity, order and the two modes.
//!
//! The reference's `plan` mutates the registry it is handed (lines 168-176 write into `wards`), so a
//! second call on the same map reports no changes: the caller cannot review a plan and then apply it,
//! because reading the plan already applied it. A plan here is a value. These tests are what says so.

mod support;

use entitlement_derive::{Coverage, LaneEntry, Record, Registry, derive, plan, plan_records};
use support::{grant, lanes};

/// A registry built in an order that is not the sorted one, holding the same lanes.
fn shuffled_registry() -> Registry {
    Registry::new([
        LaneEntry::new("lane-r", Vec::<&str>::new()).expect("a lane name"),
        LaneEntry::new("lane-h", ["bob"]).expect("a lane name"),
        LaneEntry::new("lane-c", Vec::<&str>::new()).expect("a lane name"),
        LaneEntry::new("lane-b", ["bob"]).expect("a lane name"),
        LaneEntry::new("lane-a", ["alice", "bob"]).expect("a lane name"),
        LaneEntry::new("lane-d", Vec::<&str>::new()).expect("a lane name"),
    ])
    .expect("the test registry is valid")
}

// The plan is a function of the registry and the derivation, not of either's order.
#[test]
fn reordering_the_records_and_the_registry_gives_the_same_plan() {
    let policy = support::policy();
    let registry = support::registry();
    let records = support::records();

    let as_read =
        plan_records(&registry, &records, &policy, Coverage::Complete, false).expect("a plan");

    let mut reversed_records = records.clone();
    reversed_records.reverse();
    let reordered = plan_records(
        &shuffled_registry(),
        &reversed_records,
        &policy,
        Coverage::Complete,
        false,
    )
    .expect("a plan");

    assert_eq!(as_read, reordered);
    assert_eq!(
        as_read
            .lanes()
            .iter()
            .map(entitlement_derive::LanePlan::lane)
            .collect::<Vec<&str>>(),
        ["lane-a", "lane-b", "lane-c", "lane-d", "lane-h", "lane-r"],
        "registry lanes are reported ascending"
    );
}

// The reference mutates; this crate does not. Both inputs are compared by value after the call.
#[test]
fn the_plan_does_not_touch_the_registry_or_the_records_it_read() {
    let policy = support::policy();
    let registry = support::registry();
    let records = support::records();
    let registry_before = registry.clone();
    let records_before = records.clone();

    let first =
        plan_records(&registry, &records, &policy, Coverage::Complete, true).expect("a plan");
    let second =
        plan_records(&registry, &records, &policy, Coverage::Complete, true).expect("a plan");

    assert_eq!(registry, registry_before, "the registry is untouched");
    assert_eq!(records, records_before, "the records are untouched");
    assert!(first.changes().count() > 0, "the plan is not empty");
    assert_eq!(first, second, "a second call sees what the first call saw");

    // And the registry the plan would store is a new value that the caller could write.
    let stored = first.updated_registry().expect("a registry");
    assert_ne!(stored, registry, "the plan changes something");
}

// A plan applied twice is a plan with nothing left to do, which is what makes a half-applied write a
// difference rather than a change that never lands.
#[test]
fn applying_a_plan_to_its_own_registry_leaves_nothing_to_change() {
    let policy = support::policy();
    let records = support::records();
    let registry = support::registry();

    for prune in [false, true] {
        let planned =
            plan_records(&registry, &records, &policy, Coverage::Complete, prune).expect("a plan");
        let stored = planned.updated_registry().expect("a registry");
        let again =
            plan_records(&stored, &records, &policy, Coverage::Complete, prune).expect("a plan");
        assert_eq!(
            again.changes().count(),
            0,
            "a second plan over the stored registry changes nothing (prune = {prune})"
        );
    }
}

// Prune is the mode that makes a revoked grant lose access. Union keeps the participant the store
// already held, and reports that lane unchanged.
#[test]
fn a_revoked_grant_is_removed_only_by_prune() {
    let policy = support::policy();
    let registry = support::registry();
    let derivation =
        derive(&support::records(), &policy, Coverage::Complete).expect("a derivation");

    let unioned = plan(&registry, &derivation, false).expect("a plan");
    let kept = unioned
        .lanes()
        .iter()
        .find(|lane| lane.lane() == support::PRIMARY_LANE)
        .expect("the primary lane");
    assert_eq!(kept.after(), lanes(&["alice", "bob"]));
    assert!(
        !kept.changed(),
        "a union over a kept participant is no change"
    );

    let pruned = plan(&registry, &derivation, true).expect("a plan");
    let revoked = pruned
        .lanes()
        .iter()
        .find(|lane| lane.lane() == support::PRIMARY_LANE)
        .expect("the primary lane");
    assert_eq!(revoked.before(), lanes(&["alice", "bob"]));
    assert_eq!(
        revoked.after(),
        lanes(&["alice"]),
        "the retired participant loses the lane and nobody takes his place"
    );
}

// A store that lists an allowlist in another order says the same thing, so it is not a change: the
// canonical form is what gets written back. Union mode, so that nothing is withdrawn either.
#[test]
fn an_allowlist_in_another_order_is_not_a_change() {
    let policy = support::policy();
    let registry = Registry::new([
        LaneEntry::new("lane-c", ["zoe", "alice"]).expect("a lane name"),
        LaneEntry::new("lane-a", ["bob", "alice"]).expect("a lane name"),
    ])
    .expect("a registry");
    let records = vec![
        Record::new("p:alice").with_grants([grant(":model:local-2")]),
        Record::new("p:bob").with_grants([grant(":model:review-alias")]),
        Record::new("p:zoe").with_grants([grant(":model:local-3")]),
    ];
    let planned =
        plan_records(&registry, &records, &policy, Coverage::Complete, false).expect("a plan");

    assert!(
        planned.changes().count() == 0,
        "nothing was added or removed: {:?}",
        support::changes(&planned)
    );
    let lane_c = planned
        .lanes()
        .iter()
        .find(|lane| lane.lane() == "lane-c")
        .expect("lane-c is in the registry");
    assert_eq!(
        lane_c.before(),
        lanes(&["alice", "zoe"]),
        "canonical, not stored"
    );
}

// Every list a plan answers is ascending, so two runs over the same data answer byte for byte the
// same report.
#[test]
fn every_list_a_plan_answers_is_ascending() {
    let policy = support::policy();
    let registry = support::registry();
    let honest = Registry::new([
        LaneEntry::new("lane-a", ["zoe", "bob", "alice"]).expect("a lane name"),
        LaneEntry::new("lane-b", ["bob"]).expect("a lane name"),
        LaneEntry::new("lane-c", Vec::<&str>::new()).expect("a lane name"),
        LaneEntry::new("lane-d", Vec::<&str>::new()).expect("a lane name"),
        LaneEntry::new("lane-r", Vec::<&str>::new()).expect("a lane name"),
        LaneEntry::new("lane-h", ["bob", "bob"]).expect("a lane name"),
    ])
    .expect("a registry");
    let records = vec![
        Record::new("p:zoe").with_grants([grant("/*")]),
        Record::new("p:alice").with_grants([grant(":model:alias-x")]),
        Record::new("p:bob")
            .with_status("retired")
            .with_grants([grant("/*")]),
        Record::new("p:carol").with_runtime("runtime-a"),
        Record::anonymous().with_runtime("runtime-a"),
    ];
    let planned =
        plan_records(&honest, &records, &policy, Coverage::Complete, true).expect("a plan");
    assert_eq!(
        registry,
        support::registry(),
        "the other registry is untouched"
    );

    let mut entitlements = planned.entitlements().to_vec();
    entitlements.sort();
    assert_eq!(entitlements, planned.entitlements());

    let mut gaps = planned.gaps().to_vec();
    gaps.sort();
    assert_eq!(gaps, planned.gaps());

    let mut findings = planned.findings().to_vec();
    findings.sort();
    assert_eq!(findings, planned.findings());

    for lane in planned.lanes() {
        let mut before = lane.before().to_vec();
        let mut after = lane.after().to_vec();
        before.sort();
        before.dedup();
        after.sort();
        assert_eq!(before, lane.before(), "before is ascending without repeats");
        assert_eq!(after, lane.after(), "after is ascending");
    }
}

// A plan with no record at all is a plan, not an error: it says that every allowlist a prune would
// write is empty, which is the truthful answer to "nobody is entitled to anything".
#[test]
fn an_empty_record_set_prunes_every_lane_to_empty() {
    let policy = support::policy();
    let registry = support::registry();
    let planned = plan_records(&registry, &[], &policy, Coverage::Complete, true).expect("a plan");

    assert_eq!(
        planned.changes().count(),
        3,
        "lane-a, lane-b and lane-h held a participant; the empty lanes were already empty"
    );
    for lane in planned.lanes() {
        assert!(lane.after().is_empty(), "{} is emptied", lane.lane());
    }
    assert!(planned.gaps().is_empty());
    assert!(planned.findings().is_empty());
}
