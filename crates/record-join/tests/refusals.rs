//! Every way a read or a record can be refused, and the code a caller routes on.

use std::cell::Cell;
use std::collections::BTreeMap;

use naming_profile::{Profile, RoleBinding};
use record_join::{
    Dialect, Error, MemoryRecords, PlacementRecord, Projection, PurposeRecord, ReadinessRecord,
    Reason, RecordSources, Rules, SUBJECT_ROLE, Section, SourceError,
};

const ADA: &str = "urn:diverge:chat:person:ada";
const AT: &str = "2026-12-26T12:00:00Z";

fn rules() -> Rules {
    Rules::for_estate("diverge").expect("the default profile")
}

fn placement(subject: &str) -> PlacementRecord {
    PlacementRecord::new(
        "diverge:subject.placement:ada-1",
        subject,
        "workshop",
        "seated",
        "2026-12-26T09:00:00Z",
    )
}

fn readiness_for(subject: &str) -> ReadinessRecord {
    ReadinessRecord::new(
        "diverge:subject.readiness:ada-1",
        subject,
        "ready",
        "2026-12-26T10:00:00Z",
        "hygiene",
    )
}

fn purpose_for(subject: &str) -> PurposeRecord {
    PurposeRecord::new(
        "diverge:subject.purpose:ada-1",
        subject,
        "keep the collection mapped",
        "2026-12-26T08:00:00Z",
    )
}

/// The section's refusal, when the section was refused, or a panic naming what it found instead.
fn refusal<T>(section: &Section<T>) -> &Error {
    match section.reason() {
        Some(Reason::Unreadable { refusal, .. }) => refusal,
        other => panic!("expected an unreadable section, found {other:?}"),
    }
}

#[test]
fn every_refusal_has_a_stable_code() {
    let cases: Vec<(Error, &str)> = vec![
        (Error::MissingField("zone"), "missing_field"),
        (
            Error::InvalidIdentifier {
                role: "subject".to_owned(),
                token: "diverge:participant:ada".to_owned(),
                detail: "not this role".to_owned(),
            },
            "invalid_identifier",
        ),
        (
            Error::UndeclaredRole("subject".to_owned()),
            "undeclared_role",
        ),
        (
            Error::UnknownWord {
                dialect: Dialect::Readiness,
                field: "readiness.state",
                word: "nearly".to_owned(),
            },
            "unknown_word",
        ),
        (
            Error::InvalidTimestamp {
                field: "as_of",
                text: "yesterday".to_owned(),
                problem: "not shaped like YYYY-MM-DDTHH:MM:SS",
            },
            "invalid_timestamp",
        ),
        (
            Error::Malformed {
                field: "readiness.criteria",
                detail: "empty member".to_owned(),
            },
            "malformed",
        ),
        (
            Error::DuplicateRecord("diverge:subject.placement:ada-1".to_owned()),
            "duplicate_record",
        ),
        (
            Error::Source(SourceError::new("the export is being rewritten")),
            "source_failure",
        ),
    ];
    for (error, code) in cases {
        assert_eq!(error.code(), code, "{error:?}");
        assert!(!error.to_string().is_empty());
    }
}

#[test]
fn a_profile_without_a_dialect_role_is_refused() {
    let subject_only = Profile {
        roles: BTreeMap::from([(
            SUBJECT_ROLE.to_owned(),
            RoleBinding {
                prefix: "urn:acme:".to_owned(),
                aliases: Vec::new(),
                pattern: "^urn:acme:[a-z0-9][a-z0-9.\\-]*:[a-z0-9\\-]+:[a-z0-9][a-z0-9._\\-]*$"
                    .to_owned(),
            },
        )]),
    };
    let error = Rules::new(subject_only).expect_err("a profile that cannot classify a dialect");
    assert_eq!(error.code(), "undeclared_role");
    assert_eq!(error, Error::UndeclaredRole("subject.placement".to_owned()));
}

#[test]
fn a_profile_without_the_subject_role_is_refused() {
    let placement_only = Profile {
        roles: BTreeMap::from([(
            "subject.placement".to_owned(),
            RoleBinding {
                prefix: "party:placement:".to_owned(),
                aliases: Vec::new(),
                pattern: "^party:placement:[a-z0-9][a-z0-9._-]*$".to_owned(),
            },
        )]),
    };
    let error = Rules::new(placement_only).expect_err("a profile with no subject root");
    assert_eq!(error.code(), "undeclared_role");
}

#[test]
fn the_instant_the_view_is_taken_for_must_be_an_instant() {
    let records = MemoryRecords::new();
    let error = Projection::read(&records, &rules(), "yesterday").expect_err("a refusal");
    assert_eq!(error.code(), "invalid_timestamp");
    let error = Projection::read(&records, &rules(), "2026-12-26T12:00:00").expect_err("a refusal");
    assert_eq!(
        error.code(),
        "invalid_timestamp",
        "an instant with no offset is a fact about the machine, not about the record"
    );
}

/// A source that records whether it was read.
struct Counting {
    reads: Cell<usize>,
}

impl RecordSources for Counting {
    fn placements(&self) -> Result<Vec<PlacementRecord>, SourceError> {
        self.reads.set(self.reads.get() + 1);
        Ok(Vec::new())
    }

    fn readiness(&self) -> Result<Vec<ReadinessRecord>, SourceError> {
        self.reads.set(self.reads.get() + 1);
        Ok(Vec::new())
    }

    fn purposes(&self) -> Result<Vec<PurposeRecord>, SourceError> {
        self.reads.set(self.reads.get() + 1);
        Ok(Vec::new())
    }
}

#[test]
fn a_bad_instant_is_refused_before_any_source_is_read() {
    let sources = Counting {
        reads: Cell::new(0),
    };
    let error = Projection::read(&sources, &rules(), "yesterday").expect_err("a refusal");
    assert_eq!(error.code(), "invalid_timestamp");
    assert_eq!(sources.reads.get(), 0, "nothing was read");
}

/// A source that cannot answer for one dialect.
struct HalfBroken;

impl RecordSources for HalfBroken {
    fn placements(&self) -> Result<Vec<PlacementRecord>, SourceError> {
        Ok(vec![placement(ADA)])
    }

    fn readiness(&self) -> Result<Vec<ReadinessRecord>, SourceError> {
        Err(SourceError::new("the readiness export is being rewritten"))
    }

    fn purposes(&self) -> Result<Vec<PurposeRecord>, SourceError> {
        Ok(Vec::new())
    }
}

#[test]
fn a_source_that_cannot_be_read_is_a_source_failure_not_a_half_view() {
    let error = Projection::read(&HalfBroken, &rules(), AT).expect_err("a refusal");
    assert_eq!(error.code(), "source_failure");
    let Error::Source(source) = &error else {
        panic!("the refusal must keep the source's own description");
    };
    assert!(source.message().contains("being rewritten"));
    assert!(error.to_string().contains("being rewritten"));
}

#[test]
fn the_memory_adapter_refuses_a_repeated_identifier() {
    let mut records = MemoryRecords::new();
    records.insert_placement(placement(ADA)).expect("it stores");
    let error = records
        .insert_placement(placement(ADA))
        .expect_err("a second record under the same identifier is a silent overwrite");
    assert_eq!(error.code(), "duplicate_record");
    assert_eq!(records.placement_count(), 1);

    records
        .insert_readiness(readiness_for(ADA))
        .expect("a distinct dialect");
    assert_eq!(
        records
            .insert_readiness(readiness_for(ADA))
            .expect_err("a refusal")
            .code(),
        "duplicate_record"
    );
    records
        .insert_purpose(purpose_for(ADA))
        .expect("a distinct dialect");
    assert_eq!(
        records
            .insert_purpose(purpose_for(ADA))
            .expect_err("a refusal")
            .code(),
        "duplicate_record"
    );
}

#[test]
fn an_empty_field_is_a_missing_field() {
    let rules = rules();
    let mut records = MemoryRecords::new();
    records
        .insert_placement(PlacementRecord::new(
            "diverge:subject.placement:ada-1",
            ADA,
            "   ",
            "seated",
            "2026-12-26T09:00:00Z",
        ))
        .expect("the adapter stores what it was given");
    let projection = Projection::read(&records, &rules, AT).expect("it reads");
    let ada = projection.view(ADA).expect("a view");
    assert_eq!(refusal(&ada.placement).code(), "missing_field");

    let error = PlacementRecord::new(
        "diverge:subject.placement:ada-1",
        ADA,
        "workshop",
        "seated",
        "2026-12-26T09:00:00Z",
    )
    .normalise(&rules)
    .and_then(|_| {
        PurposeRecord::new(
            "diverge:subject.purpose:ada-1",
            ADA,
            "",
            "2026-12-26T08:00:00Z",
        )
        .normalise(&rules)
        .map(|_| ())
    })
    .expect_err("an empty intent is a missing field");
    assert_eq!(error, Error::MissingField("purpose.intent"));
}

#[test]
fn a_criteria_list_with_a_hole_or_a_repeat_is_refused() {
    let rules = rules();
    for criteria in ["hygiene,,lighting", "hygiene, ,lighting", "hygiene,hygiene"] {
        let error = ReadinessRecord::new(
            "diverge:subject.readiness:ada-1",
            ADA,
            "ready",
            "2026-12-26T10:00:00Z",
            criteria,
        )
        .normalise(&rules)
        .expect_err("a malformed list");
        assert_eq!(error.code(), "malformed", "{criteria:?}");
    }
}

#[test]
fn a_timestamp_that_is_prose_is_refused() {
    let rules = rules();
    let error = PlacementRecord::new(
        "diverge:subject.placement:ada-1",
        ADA,
        "workshop",
        "seated",
        "yesterday",
    )
    .normalise(&rules)
    .expect_err("an instant nobody can parse");
    assert_eq!(error.code(), "invalid_timestamp");
    assert!(matches!(
        error,
        Error::InvalidTimestamp {
            field: "placement.seated_at",
            ..
        }
    ));
}

#[test]
fn an_estate_name_that_is_not_a_label_is_refused() {
    for estate in ["Acme", "", "ac me", "a/b"] {
        let error = Rules::for_estate(estate).expect_err("an estate name is a DNS-shaped label");
        assert_eq!(error.code(), "malformed", "{estate:?}");
    }
    Rules::for_estate("acme").expect("a label");
}

#[test]
fn a_record_with_a_padded_identifier_is_refused() {
    let rules = rules();
    let error = PlacementRecord::new(
        " diverge:subject.placement:ada-1",
        ADA,
        "workshop",
        "seated",
        "2026-12-26T09:00:00Z",
    )
    .normalise(&rules)
    .expect_err("surrounding whitespace");
    assert_eq!(error.code(), "invalid_identifier");
}
