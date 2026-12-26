//! The join: three dialects, one view per subject, and an explicit hole where a section is missing.

use record_join::{
    Dialect, MemoryRecords, PlacementRecord, Projection, PurposeRecord, ReadinessRecord,
    ReadinessState, Reason, Rules, Section, Unresolved,
};

const ADA: &str = "urn:diverge:chat:person:ada";
const GRACE: &str = "urn:diverge:chat:person:grace";
const AT: &str = "2026-12-26T12:00:00Z";

fn rules() -> Rules {
    Rules::for_estate("diverge").expect("the default profile declares every role this crate needs")
}

fn placement(id: &str, subject: &str) -> PlacementRecord {
    PlacementRecord::new(
        format!("diverge:subject.placement:{id}"),
        subject,
        "workshop",
        "seated",
        "2026-12-26T09:00:00Z",
    )
    .on("node-3")
}

fn readiness(id: &str, subject: &str, state: &str) -> ReadinessRecord {
    ReadinessRecord::new(
        format!("diverge:subject.readiness:{id}"),
        subject,
        state,
        "2026-12-26T10:00:00Z",
        "lighting, hygiene",
    )
}

fn purpose(id: &str, subject: &str) -> PurposeRecord {
    PurposeRecord::new(
        format!("diverge:subject.purpose:{id}"),
        subject,
        "keep the collection mapped",
        "2026-12-26T08:00:00Z",
    )
    .by("diverge:participant:curator")
}

#[test]
fn three_dialects_join_into_one_view_per_subject() {
    let mut records = MemoryRecords::new();
    records
        .insert_placement(placement("ada-1", ADA))
        .expect("it stores");
    records
        .insert_readiness(readiness("ada-1", ADA, "not-ready"))
        .expect("it stores");
    records
        .insert_purpose(purpose("ada-1", ADA))
        .expect("it stores");

    let projection = Projection::read(&records, &rules(), AT).expect("it reads");
    assert_eq!(projection.subject_count(), 1);
    assert_eq!(projection.as_of(), AT);
    assert_eq!(projection.unresolved_count(), 0);
    assert_eq!(projection.unattributed().len(), 0);

    let ada = projection.view(ADA).expect("one view for the one subject");
    assert!(ada.is_complete());

    // The dialect says zone; the view says site.
    let placement = ada.placement.value().expect("a placement");
    assert_eq!(placement.site, "workshop");
    assert_eq!(placement.host.as_deref(), Some("node-3"));
    // The dialect says seated; the view says active.
    assert_eq!(placement.state.as_str(), "active");
    assert_eq!(placement.recorded_at, "2026-12-26T09:00:00Z");

    // The dialect writes one comma-separated field; the view holds a sorted list.
    let readiness = ada.readiness.value().expect("a readiness");
    assert_eq!(readiness.state, ReadinessState::NotReady);
    assert_eq!(readiness.criteria, vec!["hygiene", "lighting"]);

    // The dialect says intent; the view says statement.
    let purpose = ada.purpose.value().expect("a purpose");
    assert_eq!(purpose.statement, "keep the collection mapped");
    assert_eq!(
        purpose.declared_by.as_deref(),
        Some("diverge:participant:curator")
    );
}

/// The property the crate exists for: "no readiness record" and "recorded as not ready" are two
/// different values, and a caller can tell them apart.
#[test]
fn an_absent_readiness_record_is_not_a_not_ready_one() {
    let mut records = MemoryRecords::new();
    records
        .insert_placement(placement("ada-1", ADA))
        .expect("it stores");
    records
        .insert_purpose(purpose("ada-1", ADA))
        .expect("it stores");
    records
        .insert_readiness(readiness("grace-1", GRACE, "not-ready"))
        .expect("it stores");

    let projection = Projection::read(&records, &rules(), AT).expect("it reads");
    let ada = projection.view(ADA).expect("a view");
    let grace = projection.view(GRACE).expect("a view");

    // Ada has no readiness record at all.
    assert_eq!(
        ada.readiness,
        Section::Unresolved(Unresolved {
            dialect: Dialect::Readiness,
            reason: Reason::Absent,
        })
    );
    assert_eq!(ada.readiness_state(), None);
    assert_eq!(ada.readiness.reason().map(Reason::code), Some("absent"));

    // Grace was recorded, and the record says no.
    assert!(grace.readiness.is_resolved());
    assert_eq!(grace.readiness_state(), Some(ReadinessState::NotReady));
    assert_eq!(
        grace.readiness.value().map(|ready| ready.state.as_str()),
        Some("not-ready")
    );

    assert_ne!(
        ada.readiness, grace.readiness,
        "unrecorded and recorded-not-ready must not collapse into one value"
    );
    assert_eq!(
        projection.incomplete_count(),
        2,
        "neither subject is complete"
    );
    assert_eq!(
        projection.unresolved_count(),
        3,
        "ada's readiness and grace's placement and purpose"
    );
}

#[test]
fn a_subject_known_only_to_one_dialect_lists_the_other_two_as_absent() {
    let mut records = MemoryRecords::new();
    records
        .insert_purpose(purpose("grace-1", GRACE))
        .expect("it stores");

    let projection = Projection::read(&records, &rules(), AT).expect("it reads");
    let grace = projection
        .view(GRACE)
        .expect("a view, from the one record that named it");
    assert_eq!(grace.placement.reason().map(Reason::code), Some("absent"));
    assert_eq!(grace.readiness.reason().map(Reason::code), Some("absent"));
    assert!(grace.purpose.is_resolved());
    let listed: Vec<&str> = grace.unresolved().map(Unresolved::code).collect();
    assert_eq!(listed, vec!["absent", "absent"]);
    assert!(!grace.is_complete());
}

#[test]
fn a_missing_host_stays_missing_rather_than_becoming_an_empty_string() {
    let mut records = MemoryRecords::new();
    records
        .insert_placement(PlacementRecord::new(
            "diverge:subject.placement:ada-1",
            ADA,
            "workshop",
            "seated",
            "2026-12-26T09:00:00Z",
        ))
        .expect("it stores");

    let projection = Projection::read(&records, &rules(), AT).expect("it reads");
    let ada = projection.view(ADA).expect("a view");
    let placement = ada.placement.value().expect("a placement");
    assert_eq!(
        placement.host, None,
        "the record named no host, and the view does not invent one"
    );
    assert!(projection.render().contains("host=none"));
}

#[test]
fn an_unknown_word_is_unresolved_with_the_refusal_kept() {
    let mut records = MemoryRecords::new();
    records
        .insert_placement(placement("ada-1", ADA))
        .expect("it stores");
    records
        .insert_readiness(readiness("ada-1", ADA, "nearly"))
        .expect("it stores");

    let projection = Projection::read(&records, &rules(), AT).expect("it reads");
    let ada = projection.view(ADA).expect("a view");
    let reason = ada.readiness.reason().expect("a reason");
    assert_eq!(reason.code(), "unreadable");
    assert_eq!(reason.records(), vec!["diverge:subject.readiness:ada-1"]);
    let Reason::Unreadable { refusal, .. } = reason else {
        panic!("an unreadable section must keep the refusal");
    };
    assert_eq!(refusal.code(), "unknown_word");
    assert!(refusal.to_string().contains("nearly"));
    // The placement beside it still joined: one unreadable section does not spoil the view.
    assert!(ada.placement.is_resolved());
}

#[test]
fn a_record_carrying_another_dialects_identifier_is_refused_not_joined() {
    let mut records = MemoryRecords::new();
    records
        .insert_placement(PlacementRecord::new(
            "diverge:subject.readiness:ada-1",
            ADA,
            "workshop",
            "seated",
            "2026-12-26T09:00:00Z",
        ))
        .expect("it stores");

    let projection = Projection::read(&records, &rules(), AT).expect("it reads");
    let ada = projection.view(ADA).expect("a view");
    let reason = ada.placement.reason().expect("a reason");
    assert_eq!(reason.code(), "unreadable");
    let Reason::Unreadable { refusal, .. } = reason else {
        panic!("a mislabelled record must keep the refusal");
    };
    assert_eq!(refusal.code(), "invalid_identifier");
    assert_eq!(
        ada.readiness.reason().map(Reason::code),
        Some("absent"),
        "the readiness section is empty: the record was never a readiness record"
    );
}

#[test]
fn two_records_for_one_section_are_ambiguous_and_the_projection_picks_neither() {
    let mut records = MemoryRecords::new();
    records
        .insert_placement(placement("ada-1", ADA))
        .expect("it stores");
    records
        .insert_placement(placement("ada-2", ADA))
        .expect("it stores");

    let projection = Projection::read(&records, &rules(), AT).expect("it reads");
    let ada = projection.view(ADA).expect("a view");
    assert_eq!(
        ada.placement,
        Section::Unresolved(Unresolved {
            dialect: Dialect::Placement,
            reason: Reason::Ambiguous {
                records: vec![
                    "diverge:subject.placement:ada-1".to_owned(),
                    "diverge:subject.placement:ada-2".to_owned(),
                ],
            },
        })
    );
    assert_eq!(ada.placement.value(), None);
}

#[test]
fn a_record_with_an_unclassifiable_subject_is_listed_rather_than_dropped() {
    let mut records = MemoryRecords::new();
    records
        .insert_placement(placement("ada-1", "diverge:participant:ada"))
        .expect("it stores");

    let projection = Projection::read(&records, &rules(), AT).expect("it reads");
    assert_eq!(projection.subject_count(), 0, "no subject was named");
    let unattributed = projection.unattributed();
    assert_eq!(unattributed.len(), 1);
    assert_eq!(unattributed[0].dialect, Dialect::Placement);
    assert_eq!(unattributed[0].subject, "diverge:participant:ada");
    assert_eq!(unattributed[0].code(), "invalid_identifier");
    assert!(
        projection
            .render()
            .contains("unattributed subject.placement")
    );
}

#[test]
fn the_estate_root_is_the_operators_choice() {
    let acme = Rules::for_estate("acme").expect("a coherent profile");
    let mut records = MemoryRecords::new();
    records
        .insert_placement(placement("ada-1", ADA))
        .expect("it stores");
    records
        .insert_placement(placement("bob-1", "urn:acme:chat:person:bob"))
        .expect("it stores");

    let projection = Projection::read(&records, &acme, AT).expect("it reads");
    assert_eq!(projection.subject_count(), 1);
    assert_eq!(projection.subjects()[0].subject, "urn:acme:chat:person:bob");
    assert_eq!(
        projection.unattributed().len(),
        1,
        "a subject minted under another estate is not this deployment's subject"
    );
}

#[test]
fn an_empty_source_set_projects_nothing_and_says_so() {
    let records = MemoryRecords::new();
    let projection = Projection::read(&records, &rules(), AT).expect("it reads");
    assert!(projection.is_empty());
    assert_eq!(projection.subject_count(), 0);
    assert_eq!(projection.unresolved_count(), 0);
    let rendered = projection.render();
    assert!(rendered.starts_with("record-join.view/v1\nas-of 2026-12-26T12:00:00Z\n"));
    assert!(
        rendered.ends_with("subjects 0 incomplete 0 unresolved 0 unattributed 0\n"),
        "the rendering states its totals: {rendered:?}"
    );
}

#[test]
fn the_rendering_is_one_fact_per_line_and_states_what_is_missing() {
    let mut records = MemoryRecords::new();
    records
        .insert_placement(placement("ada-1", ADA))
        .expect("it stores");
    records
        .insert_readiness(readiness("ada-1", ADA, "not-ready"))
        .expect("it stores");
    records
        .insert_purpose(purpose("ada-1", ADA))
        .expect("it stores");
    records
        .insert_purpose(purpose("grace-1", GRACE))
        .expect("it stores");

    let projection = Projection::read(&records, &rules(), AT).expect("it reads");
    // The golden rendering: one fact per line, sections in dialect order, and the absent ones
    // named rather than left out.
    let expected = "\
record-join.view/v1
as-of 2026-12-26T12:00:00Z
subject urn:diverge:chat:person:ada
  placement resolved diverge:subject.placement:ada-1 site=workshop host=node-3 state=active at=2026-12-26T09:00:00Z
  readiness resolved diverge:subject.readiness:ada-1 state=not-ready checked=2026-12-26T10:00:00Z criteria=hygiene,lighting
  purpose resolved diverge:subject.purpose:ada-1 statement=keep the collection mapped by=diverge:participant:curator at=2026-12-26T08:00:00Z
subject urn:diverge:chat:person:grace
  placement unresolved absent
  readiness unresolved absent
  purpose resolved diverge:subject.purpose:grace-1 statement=keep the collection mapped by=diverge:participant:curator at=2026-12-26T08:00:00Z
subjects 2 incomplete 1 unresolved 2 unattributed 0
";
    assert_eq!(projection.render(), expected);
}

#[test]
fn the_projection_does_not_consume_the_sources() {
    let mut records = MemoryRecords::new();
    records
        .insert_placement(placement("ada-1", ADA))
        .expect("it stores");
    let rules = rules();
    let first = Projection::read(&records, &rules, AT).expect("it reads");
    let second = Projection::read(&records, &rules, AT).expect("it reads again");
    assert_eq!(first, second);
    assert_eq!(records.placement_count(), 1, "reading wrote nothing");
}
