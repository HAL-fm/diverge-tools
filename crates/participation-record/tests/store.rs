//! The store seam: a revision that moves on every write, and a conflict instead of a clobber.
//!
//! The first two tests are the trait's contract, the rest exercise it through [`Records`].

use std::cell::Cell;

use naming_profile::Profile;
use participation_record::{
    Contract, Error, IdentityClaim, Kind, Ledger, MemoryStore, Participant, ParticipationEvent,
    RecordStore, Records, Rules, Status, StoreError, StoreRevision,
};

const PLACEMENT: &str = "diverge:subject.placement:workshop";

fn rules() -> Rules {
    Rules::new(Profile::default_profile(), Contract::default())
        .expect("the default profile declares participant and event")
}

fn code<T>(result: Result<T, Error>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(error) => error.code(),
    }
}

fn named(rules: &Rules, slug: &str, label: &str) -> Participant {
    Participant::new(rules, slug, Kind::Human, label).expect("a participant")
}

fn ada(rules: &Rules) -> Participant {
    named(rules, "ada", "Ada Lovelace")
        .with_claim(IdentityClaim::new("chat", "ada@chat.example").expect("a claim"))
}

fn event_for(rules: &Rules, slug: &str, participant: &str, at: &str) -> ParticipationEvent {
    ParticipationEvent::new(
        rules,
        slug,
        participant,
        "task-completed",
        at,
        PLACEMENT,
        "succeeded",
    )
    .expect("an event")
}

#[test]
fn an_empty_store_is_empty_at_the_initial_revision() {
    let store = MemoryStore::new();
    let (ledger, at) = store.load().expect("it loads");
    assert!(ledger.is_empty());
    assert_eq!(ledger.participant_count(), 0);
    assert_eq!(ledger.event_count(), 0);
    assert_eq!(ledger.claimant("chat", "ada@chat.example"), None);
    assert_eq!(at, StoreRevision::initial());
    assert_eq!(at.value(), 0);
    assert_eq!(store.revision(), StoreRevision::initial());
}

#[test]
fn every_save_advances_the_revision() {
    let store = MemoryStore::new();
    let (ledger, at) = store.load().expect("it loads");
    assert!(store.save(&ledger, at).expect("it saves"));
    assert_eq!(store.revision().value(), 1);
    // A save counts even when it writes the same thing: the revision counts writes, not changes.
    assert!(store.save(&ledger, store.revision()).expect("it saves"));
    assert_eq!(store.revision().value(), 2);
}

#[test]
fn a_stale_revision_does_not_write() {
    let store = MemoryStore::new();
    let (ledger, at) = store.load().expect("it loads");
    assert!(store.save(&ledger, at).expect("it saves"));
    assert!(
        !store.save(&ledger, at).expect("the compare succeeds"),
        "a stale token must not write"
    );
    assert_eq!(store.revision().value(), 1, "a refused save writes nothing");
}

/// A store whose first save loses a race: another writer lands between load and save.
#[derive(Debug)]
struct RacingStore {
    inner: MemoryStore,
    raced: Cell<bool>,
}

impl RacingStore {
    fn new() -> Self {
        Self {
            inner: MemoryStore::new(),
            raced: Cell::new(false),
        }
    }
}

impl RecordStore for RacingStore {
    fn load(&self) -> Result<(Ledger, StoreRevision), StoreError> {
        self.inner.load()
    }

    fn save(&self, ledger: &Ledger, expected: StoreRevision) -> Result<bool, StoreError> {
        if !self.raced.replace(true) {
            let (_, at) = self.inner.load()?;
            self.inner.save(&Ledger::new(), at)?;
        }
        self.inner.save(ledger, expected)
    }
}

/// A store that cannot answer at all.
#[derive(Debug)]
struct BrokenStore;

impl RecordStore for BrokenStore {
    fn load(&self) -> Result<(Ledger, StoreRevision), StoreError> {
        Err(StoreError::new("the disk is not answering"))
    }

    fn save(&self, _: &Ledger, _: StoreRevision) -> Result<bool, StoreError> {
        Err(StoreError::new("the disk is not answering"))
    }
}

#[test]
fn a_lost_race_is_a_conflict_and_the_decision_is_not_applied() {
    let records = Records::new(rules(), RacingStore::new());
    let rules = rules();
    let error = records.add_participant(ada(&rules)).expect_err("a refusal");
    assert_eq!(error.code(), "store_conflict");
    assert_eq!(error, Error::Conflict);
    assert_eq!(
        records.store().inner.revision().value(),
        1,
        "only the racing write landed"
    );
}

#[test]
fn a_store_failure_is_not_swallowed() {
    let records = Records::new(rules(), BrokenStore);
    let rules = rules();
    let error = records
        .add_participant(named(&rules, "ada", "Ada"))
        .expect_err("a refusal");
    assert_eq!(error.code(), "store_failure");
    assert!(matches!(error, Error::Store(_)));
    assert!(error.to_string().contains("the disk is not answering"));
    assert_eq!(code(records.participants()), "store_failure");
}

#[test]
fn a_participant_is_written_atomically() {
    let records = Records::new(rules(), MemoryStore::new());
    let rules = rules();
    let participant = ada(&rules);
    records
        .add_participant(participant.clone())
        .expect("it records");
    assert_eq!(records.store().revision().value(), 1);
    assert_eq!(
        records.participant(&participant.id).expect("it reads"),
        Some(participant.clone())
    );
    assert_eq!(
        records
            .participant("diverge:participant:nobody")
            .expect("it reads"),
        None
    );

    let before = records.store().revision();
    assert_eq!(
        code(records.add_participant(participant)),
        "duplicate_participant"
    );
    assert_eq!(
        records.store().revision(),
        before,
        "a refused write claims no revision"
    );
}

#[test]
fn a_claim_resolves_through_the_record_surface() {
    let records = Records::new(rules(), MemoryStore::new());
    let rules = rules();
    records.add_participant(ada(&rules)).expect("it records");
    records
        .add_participant(named(&rules, "grace", "Grace Hopper"))
        .expect("it records");
    assert_eq!(
        records
            .claimant("chat", "ada@chat.example")
            .expect("it reads"),
        Some("diverge:participant:ada".to_owned())
    );
    assert_eq!(records.claimant("forge", "nobody").expect("it reads"), None);
    assert_eq!(records.participants().expect("it reads").len(), 2);
}

#[test]
fn events_of_returns_only_that_participants_events_in_order() {
    let records = Records::new(rules(), MemoryStore::new());
    let rules = rules();
    records.add_participant(ada(&rules)).expect("it records");
    records
        .add_participant(named(&rules, "grace", "Grace Hopper"))
        .expect("it records");
    records
        .record_event(event_for(
            &rules,
            "late",
            "diverge:participant:ada",
            "2026-12-26T12:00:00Z",
        ))
        .expect("it records");
    records
        .record_event(event_for(
            &rules,
            "early",
            "diverge:participant:ada",
            "2026-12-26T09:00:00Z",
        ))
        .expect("it records");
    records
        .record_event(event_for(
            &rules,
            "other",
            "diverge:participant:grace",
            "2026-12-26T10:00:00Z",
        ))
        .expect("it records");

    let events = records
        .events_of("diverge:participant:ada")
        .expect("it reads");
    assert_eq!(
        events
            .iter()
            .map(|event| event.id.as_str())
            .collect::<Vec<_>>(),
        vec!["diverge:event:early", "diverge:event:late"]
    );
    assert_eq!(
        records
            .events_of("diverge:participant:grace")
            .expect("it reads")
            .len(),
        1
    );
    assert_eq!(records.store().snapshot().event_count(), 3);
}

// An event cites a participant by identifier, so a participant a past event cites must keep
// resolving. There is no delete on this surface, and a second insert of the same identifier is a
// refusal rather than an overwrite.
#[test]
fn a_participant_that_past_events_cite_stays_resolvable() {
    let records = Records::new(rules(), MemoryStore::new());
    let rules = rules();
    let participant = ada(&rules);
    records
        .add_participant(participant.clone())
        .expect("it records");
    records
        .record_event(event_for(
            &rules,
            "task-completed",
            &participant.id,
            "2026-12-26T10:00:00Z",
        ))
        .expect("it records");
    let renamed = Participant {
        name: "Ada".to_owned(),
        ..participant.clone()
    };
    assert_eq!(
        code(records.add_participant(renamed)),
        "duplicate_participant",
        "an update is not an insert; the ledger would otherwise hold two records for one id"
    );
    assert_eq!(
        records
            .participant(&participant.id)
            .expect("it reads")
            .expect("it resolves")
            .name,
        "Ada Lovelace"
    );
    assert_eq!(
        records.events_of(&participant.id).expect("it reads").len(),
        1
    );
}

// A label moves and the identifier does not. That is what makes the lifecycle fields mutable without
// making every citation of the participant ambiguous.
#[test]
fn an_update_keeps_the_identifier_and_moves_the_rest() {
    let records = Records::new(rules(), MemoryStore::new());
    let rules = rules();
    let participant = ada(&rules);
    records
        .add_participant(participant.clone())
        .expect("it records");
    records
        .record_event(event_for(
            &rules,
            "task-completed",
            &participant.id,
            "2026-12-26T10:00:00Z",
        ))
        .expect("it records");

    let archived = Participant {
        name: "Ada L".to_owned(),
        status: Status::Archived,
        ..participant.clone()
    };
    records.update_participant(archived).expect("it updates");
    let held = records
        .participant(&participant.id)
        .expect("it reads")
        .expect("it resolves");
    assert_eq!(
        held.id, participant.id,
        "the identifier is what was not updated"
    );
    assert_eq!(held.name, "Ada L");
    assert_eq!(held.status, Status::Archived);
    assert_eq!(
        records.store().revision().value(),
        3,
        "the insert, the event and the update each claim one revision"
    );
    assert_eq!(
        records.events_of(&participant.id).expect("it reads").len(),
        1,
        "the events a rename would have orphaned still resolve"
    );
}

#[test]
fn an_update_is_not_an_insert() {
    let records = Records::new(rules(), MemoryStore::new());
    let rules = rules();
    assert_eq!(
        code(records.update_participant(ada(&rules))),
        "unknown_participant"
    );
    assert_eq!(
        records.store().revision(),
        StoreRevision::initial(),
        "a refused update writes nothing"
    );
}

#[test]
fn an_update_cannot_take_another_participants_claim() {
    let records = Records::new(rules(), MemoryStore::new());
    let rules = rules();
    let participant = ada(&rules);
    records
        .add_participant(participant.clone())
        .expect("it records");
    records
        .add_participant(
            named(&rules, "grace", "Grace Hopper")
                .with_claim(IdentityClaim::new("forge", "grace").expect("a claim")),
        )
        .expect("it records");
    let thief = Participant {
        claims: vec![IdentityClaim::new("forge", "grace").expect("a claim")],
        ..participant.clone()
    };
    let error = records.update_participant(thief).expect_err("a refusal");
    assert_eq!(error.code(), "conflicting_claim");
    assert_eq!(
        records
            .participant(&participant.id)
            .expect("it reads")
            .expect("it resolves")
            .claims
            .len(),
        1,
        "the refused update changed nothing"
    );
}
