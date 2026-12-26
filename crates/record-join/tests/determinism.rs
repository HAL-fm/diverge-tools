//! Determinism: the same records in any order, the same bytes out.
//!
//! Every test here builds the same set of records twice, in two different insertion orders, and
//! asserts that the two projections are equal and render to identical bytes. That is the property a
//! reader of a view depends on: an answer that moves when a source is resharded is not an answer.

use record_join::{
    MemoryRecords, PlacementRecord, Projection, PurposeRecord, ReadinessRecord, RecordSources,
    Rules, SourceError,
};

const ADA: &str = "urn:diverge:chat:person:ada";
const GRACE: &str = "urn:diverge:chat:person:grace";
const ALAN: &str = "urn:diverge:chat:person:alan";
const AT: &str = "2026-12-26T12:00:00Z";

fn rules() -> Rules {
    Rules::for_estate("diverge").expect("the default profile")
}

fn placement(id: &str, subject: &str, zone: &str) -> PlacementRecord {
    PlacementRecord::new(
        format!("diverge:subject.placement:{id}"),
        subject,
        zone,
        "seated",
        "2026-12-26T09:00:00Z",
    )
}

fn readiness(id: &str, subject: &str, state: &str, criteria: &str) -> ReadinessRecord {
    ReadinessRecord::new(
        format!("diverge:subject.readiness:{id}"),
        subject,
        state,
        "2026-12-26T10:00:00Z",
        criteria,
    )
}

fn purpose(id: &str, subject: &str, intent: &str) -> PurposeRecord {
    PurposeRecord::new(
        format!("diverge:subject.purpose:{id}"),
        subject,
        intent,
        "2026-12-26T08:00:00Z",
    )
}

/// The same records, supplied in the order the slice lists them.
fn build(items: &[u8]) -> MemoryRecords {
    let mut records = MemoryRecords::new();
    for item in items {
        let stored = match item {
            0 => records.insert_placement(placement("ada-1", ADA, "workshop")),
            1 => records.insert_readiness(readiness("ada-1", ADA, "ready", "hygiene, lighting")),
            2 => records.insert_purpose(purpose("ada-1", ADA, "keep the collection mapped")),
            3 => records.insert_placement(placement("ada-2", ADA, "annex")),
            4 => records.insert_placement(placement("grace-1", GRACE, "library")),
            5 => records.insert_purpose(purpose("grace-1", GRACE, "answer questions")),
            6 => records.insert_readiness(readiness("alan-1", ALAN, "pending", "rota")),
            7 => records.insert_placement(placement("alan-1", ALAN, "workshop")),
            other => panic!("no record {other}"),
        };
        stored.expect("distinct identifiers, so every insert lands");
    }
    records
}

#[test]
fn the_same_records_in_any_order_render_byte_identically() {
    let forward = build(&[0, 1, 2, 3, 4, 5, 6, 7]);
    let backward = build(&[7, 6, 5, 4, 3, 2, 1, 0]);
    let scrambled = build(&[3, 7, 1, 5, 0, 6, 2, 4]);

    let rules = rules();
    let first = Projection::read(&forward, &rules, AT).expect("it reads");
    let second = Projection::read(&backward, &rules, AT).expect("it reads");
    let third = Projection::read(&scrambled, &rules, AT).expect("it reads");

    assert_eq!(first, second);
    assert_eq!(first, third);
    assert_eq!(
        first.render(),
        second.render(),
        "two insertion orders must render to the same bytes"
    );
    assert_eq!(first.render(), third.render());

    // The view is also non-trivial: three subjects, and the ambiguous placement is reported.
    assert_eq!(first.subject_count(), 3);
    assert_eq!(
        first
            .view(ADA)
            .expect("a view")
            .placement
            .reason()
            .map(record_join::Reason::code),
        Some("ambiguous")
    );
}

#[test]
fn ambiguous_records_are_listed_in_a_stable_order() {
    let forwards = build(&[0, 3]);
    let backwards = build(&[3, 0]);
    let rules = rules();
    for records in [forwards, backwards] {
        let projection = Projection::read(&records, &rules, AT).expect("it reads");
        let ada = projection.view(ADA).expect("a view");
        let reason = ada.placement.reason().expect("a reason");
        assert_eq!(reason.code(), "ambiguous");
        assert_eq!(
            reason.records(),
            vec![
                "diverge:subject.placement:ada-1",
                "diverge:subject.placement:ada-2"
            ],
            "the competing records are listed in identifier order, not arrival order"
        );
    }
}

#[test]
fn the_order_inside_the_criteria_string_does_not_reach_the_view() {
    let mut one = MemoryRecords::new();
    one.insert_readiness(readiness("ada-1", ADA, "ready", "hygiene, lighting, rota"))
        .expect("it stores");
    let mut other = MemoryRecords::new();
    other
        .insert_readiness(readiness("ada-1", ADA, "ready", "rota,lighting,  hygiene"))
        .expect("it stores");

    let rules = rules();
    let first = Projection::read(&one, &rules, AT).expect("it reads");
    let second = Projection::read(&other, &rules, AT).expect("it reads");
    assert_eq!(first, second);
    assert_eq!(
        first
            .view(ADA)
            .expect("a view")
            .readiness
            .value()
            .expect("a readiness")
            .criteria,
        vec!["hygiene", "lighting", "rota"]
    );
}

/// A source outside this crate that hands the same identifier over twice, with two different bodies.
///
/// Nothing forbids it, and a projection that picked whichever arrived last would produce a view that
/// depends on a reshard. So the records are ordered by their whole value and reduced to one, which
/// makes the answer a property of the records rather than of the delivery.
struct Twice {
    records: Vec<PlacementRecord>,
}

impl RecordSources for Twice {
    fn placements(&self) -> Result<Vec<PlacementRecord>, SourceError> {
        Ok(self.records.clone())
    }

    fn readiness(&self) -> Result<Vec<ReadinessRecord>, SourceError> {
        Ok(Vec::new())
    }

    fn purposes(&self) -> Result<Vec<PurposeRecord>, SourceError> {
        Ok(Vec::new())
    }
}

#[test]
fn a_repeated_identifier_does_not_depend_on_which_copy_arrived_first() {
    let alpha = placement("ada-1", ADA, "annex");
    let zulu = placement("ada-1", ADA, "zulu");
    let rules = rules();

    let forwards = Twice {
        records: vec![alpha.clone(), zulu.clone()],
    };
    let backwards = Twice {
        records: vec![zulu, alpha],
    };
    let first = Projection::read(&forwards, &rules, AT).expect("it reads");
    let second = Projection::read(&backwards, &rules, AT).expect("it reads");
    assert_eq!(first, second);
    assert_eq!(first.render(), second.render());
    assert_eq!(
        first
            .view(ADA)
            .expect("a view")
            .placement
            .value()
            .expect("the smaller record wins, and it wins in either order")
            .site,
        "annex"
    );
}

#[test]
fn unattributed_records_are_listed_in_a_stable_order() {
    let mut forwards = MemoryRecords::new();
    forwards
        .insert_placement(placement("b-1", "urn:elsewhere:chat:person:b", "workshop"))
        .expect("it stores");
    forwards
        .insert_placement(placement("a-1", "urn:elsewhere:chat:person:a", "workshop"))
        .expect("it stores");
    let mut backwards = MemoryRecords::new();
    backwards
        .insert_placement(placement("a-1", "urn:elsewhere:chat:person:a", "workshop"))
        .expect("it stores");
    backwards
        .insert_placement(placement("b-1", "urn:elsewhere:chat:person:b", "workshop"))
        .expect("it stores");

    let rules = rules();
    let first = Projection::read(&forwards, &rules, AT).expect("it reads");
    let second = Projection::read(&backwards, &rules, AT).expect("it reads");
    assert_eq!(first.render(), second.render());
    let subjects: Vec<&str> = first
        .unattributed()
        .iter()
        .map(|record| record.subject.as_str())
        .collect();
    assert_eq!(
        subjects,
        vec!["urn:elsewhere:chat:person:a", "urn:elsewhere:chat:person:b"]
    );
}
