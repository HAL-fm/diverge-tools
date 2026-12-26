//! The store seam: a revision that moves on every write, and a conflict instead of a clobber.
//!
//! The first four tests are the trait's contract, exercised against [`MemoryStore`] directly; the
//! rest run it through [`DeadLetters`], which is where a caller meets it.

use disposition_dlq::{
    DeadLetter, DeadLetters, Decision, Disposition, DlqStore, MemoryStore, Queue, QueueRevision,
    Reason, Refusal, StoreError,
};

fn reason() -> Reason {
    Reason::new("upstream_timeout").expect("a coded reason")
}

fn record(id: &str, outcome: &str) -> DeadLetter {
    DeadLetter::landed(
        id,
        outcome,
        reason(),
        "2026-12-26T10:00:00Z",
        [("target", "payments")],
    )
    .expect("a record")
}

fn code<T>(result: Result<T, Refusal>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(refusal) => refusal.code(),
    }
}

#[test]
fn an_empty_store_is_empty_at_the_initial_revision() {
    let store = MemoryStore::new();
    let (queue, at) = store.load().expect("it loads");
    assert!(queue.is_empty());
    assert_eq!(queue.record_count(), 0);
    assert_eq!(queue.disposition_count(), 0);
    assert_eq!(at, QueueRevision::initial());
    assert_eq!(at.value(), 0);
    assert_eq!(store.revision(), QueueRevision::initial());
}

#[test]
fn every_save_advances_the_revision() {
    let store = MemoryStore::new();
    let (queue, at) = store.load().expect("it loads");
    assert!(store.save(&queue, at).expect("it saves"));
    assert_eq!(store.revision().value(), 1);
    // A save counts even when it writes the same thing: the revision counts writes, not changes.
    assert!(store.save(&queue, store.revision()).expect("it saves"));
    assert_eq!(store.revision().value(), 2);
}

#[test]
fn a_stale_revision_does_not_write() {
    let store = MemoryStore::new();
    let (queue, at) = store.load().expect("it loads");
    assert!(store.save(&queue, at).expect("it saves"));
    assert!(
        !store.save(&queue, at).expect("the compare succeeds"),
        "a stale token must not write"
    );
    assert_eq!(store.revision().value(), 1);
}

#[test]
fn a_save_stores_what_it_was_given() {
    let store = MemoryStore::new();
    let (mut queue, at) = store.load().expect("it loads");
    queue.land(record("out-1", "out-1")).expect("it lands");
    assert!(store.save(&queue, at).expect("it saves"));
    let (reloaded, _) = store.load().expect("it loads");
    assert_eq!(reloaded, queue);
    assert_eq!(store.snapshot(), queue);
}

/// A store that always loses the race: it loads what it holds and refuses every save, the way a
/// store behaves when another writer got there first between the compare and the write.
#[derive(Debug)]
struct Losing {
    inner: MemoryStore,
}

impl DlqStore for Losing {
    fn load(&self) -> Result<(Queue, QueueRevision), StoreError> {
        self.inner.load()
    }

    fn save(&self, _queue: &Queue, _expected: QueueRevision) -> Result<bool, StoreError> {
        Ok(false)
    }
}

#[test]
fn a_lost_write_is_a_conflict_and_writes_nothing() {
    let letters = DeadLetters::new(Losing {
        inner: MemoryStore::new(),
    });
    assert_eq!(code(letters.land(record("out-1", "out-1"))), "conflict");
    assert!(letters.store().inner.snapshot().is_empty());
}

/// A store that cannot be read at all.
#[derive(Debug)]
struct Broken;

impl DlqStore for Broken {
    fn load(&self) -> Result<(Queue, QueueRevision), StoreError> {
        Err(StoreError::new("the file is not there"))
    }

    fn save(&self, _queue: &Queue, _expected: QueueRevision) -> Result<bool, StoreError> {
        Err(StoreError::new("the file is not there"))
    }
}

#[test]
fn a_store_that_cannot_be_read_is_a_store_failure_and_not_an_empty_queue() {
    let letters = DeadLetters::new(Broken);
    assert_eq!(code(letters.chain("out-1")), "store_failure");
    assert_eq!(code(letters.view("out-1")), "store_failure");
    assert_eq!(code(letters.record("out-1")), "store_failure");
    assert_eq!(
        code(letters.requeue("out-1", "2026-12-26T11:00:00Z")),
        "store_failure"
    );
}

#[test]
fn a_reading_surface_refuses_what_it_does_not_hold() {
    let letters = DeadLetters::new(MemoryStore::new());
    letters.land(record("out-1", "out-1")).expect("it lands");
    assert_eq!(code(letters.record("out-2")), "unknown_record");
    assert_eq!(code(letters.chain("out-2")), "unknown_record");
    assert_eq!(code(letters.view("out-2")), "unknown_outcome");
    // Undecided is not unknown: it is a normal answer.
    assert_eq!(letters.disposition("out-1").expect("it reads"), None);
    assert_eq!(code(letters.disposition("out-2")), "unknown_outcome");
}

#[test]
fn records_come_out_in_identifier_order_and_chains_in_attempt_order() {
    let letters = DeadLetters::new(MemoryStore::new());
    for id in ["out-2", "out-1", "out-3"] {
        letters.land(record(id, id)).expect("it lands");
    }
    letters
        .requeue("out-1", "2026-12-26T11:00:00Z")
        .expect("another attempt");
    letters
        .requeue("out-1", "2026-12-26T11:10:00Z")
        .expect("another attempt");

    let held: Vec<String> = letters
        .store()
        .snapshot()
        .records()
        .map(|record| record.id().to_owned())
        .collect();
    assert_eq!(
        held,
        vec![
            "out-1".to_owned(),
            "out-1#2".to_owned(),
            "out-1#3".to_owned(),
            "out-2".to_owned(),
            "out-3".to_owned(),
        ]
    );
}

#[test]
fn a_decision_survives_a_reload_unchanged() {
    let letters = DeadLetters::new(MemoryStore::new());
    letters.land(record("out-1", "out-1")).expect("it lands");
    let disposition =
        Disposition::new("out-1", Decision::Abandoned, "2026-12-26T10:30:00Z").expect("a decision");
    letters
        .decide(disposition.clone())
        .expect("the decision is stored");
    assert_eq!(
        letters.disposition("out-1").expect("it reads"),
        Some(disposition)
    );
    assert_eq!(letters.store().revision().value(), 2);
}
