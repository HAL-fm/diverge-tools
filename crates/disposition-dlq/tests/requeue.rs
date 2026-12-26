//! Retries create new linked records and never mutate the original.
//!
//! The second property the crate exists for, and the one an audit depends on. The original record is
//! append-only: after two requeues it is equal, field for field, to the record that landed. The retry
//! is a new record whose `linked_id` names the original, and a requeue of a retry links to the same
//! original rather than to its sibling - the linking rule the crate states.
//!
//! `assert_eq!` on the whole record is the byte-for-byte check: `DeadLetter` derives equality over
//! every field it holds, so a difference in any one of them fails the test.

use disposition_dlq::{
    DeadLetter, DeadLetters, Decision, Disposition, MemoryStore, Queue, Reason, Refusal, State,
};

fn letters() -> DeadLetters<MemoryStore> {
    DeadLetters::new(MemoryStore::new())
}

fn reason() -> Reason {
    Reason::detailed(
        "upstream_timeout",
        "the payment service did not answer within 30s",
    )
    .expect("a coded reason")
}

fn original() -> DeadLetter {
    DeadLetter::landed(
        "out-1",
        "out-1",
        reason(),
        "2026-12-26T10:00:00Z",
        [
            ("target", "payments"),
            ("customer.note", "the receipt never arrived"),
            ("internal.trace", "tr-9f2a"),
        ],
    )
    .expect("a record")
}

fn code<T>(result: Result<T, Refusal>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(refusal) => refusal.code(),
    }
}

/// A retry is created by `requeue`, and never landed as an original.
///
/// The refusal matters twice over. First, a retry entering the queue as a root would put a record in a
/// chain with no original beneath it, which is the one shape the linking rule exists to prevent.
/// Second, the refusal has to leave the queue untouched: a refusal that consumed the outcome would make
/// the genuine original unlandable afterwards, so the check would have caused the corruption it is
/// there to stop.
#[test]
fn a_retry_cannot_be_landed_as_a_root() {
    let mut source = Queue::new();
    source.land(original()).expect("the original lands");
    let retry = source
        .requeue("out-1", "2026-12-26T10:05:00Z")
        .expect("a retry exists");

    // A fresh queue, so being a retry is the only thing wrong with this record: it cannot be refused
    // as a duplicate identifier or as a second original for an outcome that is already here.
    let mut fresh = Queue::new();
    let refusal = fresh
        .land(retry.clone())
        .expect_err("a retry is not an original");
    assert_eq!(refusal.code(), "retry_as_root");
    assert_eq!(refusal, Refusal::RetryAsRoot(retry.id().to_owned()));

    // Nothing was written, so the outcome is not poisoned and its real original still lands.
    assert_eq!(fresh.record_count(), 0, "a refused land writes nothing");
    assert_eq!(fresh.disposition_count(), 0);
    fresh
        .land(original())
        .expect("the original still lands after the refused retry");
    assert_eq!(fresh.record_count(), 1);
    assert_eq!(
        fresh.chain("out-1").len(),
        1,
        "the chain is the original alone"
    );
}

#[test]
fn the_original_is_byte_for_byte_unchanged_after_two_requeues() {
    let letters = letters();
    letters.land(original()).expect("the outcome lands");
    let before = letters.record("out-1").expect("the original is held");

    let first_retry = letters
        .requeue("out-1", "2026-12-26T11:00:00Z")
        .expect("another attempt");
    // The second requeue asks about the retry, not about the original: the chain still links to the
    // original, and the original is still not written to.
    let second_retry = letters
        .requeue(first_retry.id(), "2026-12-26T11:20:00Z")
        .expect("another attempt");

    let after = letters.record("out-1").expect("the original is held");
    assert_eq!(before, after, "the original was rewritten by a requeue");
    assert_eq!(after.attempt(), 1);
    assert_eq!(after.state(), State::Landed);
    assert_eq!(after.linked_id(), None);
    assert_eq!(after.landed_at(), "2026-12-26T10:00:00Z");

    // And the retries are records of their own, each one whole.
    assert_eq!(second_retry.attempt(), 3);
    assert_eq!(letters.store().snapshot().record_count(), 3);
}

#[test]
fn every_retry_links_to_the_original_and_never_to_its_sibling() {
    let letters = letters();
    letters.land(original()).expect("the outcome lands");

    let first_retry = letters
        .requeue("out-1", "2026-12-26T11:00:00Z")
        .expect("another attempt");
    let second_retry = letters
        .requeue(first_retry.id(), "2026-12-26T11:20:00Z")
        .expect("another attempt");

    assert_eq!(first_retry.id(), "out-1#2");
    assert_eq!(first_retry.linked_id(), Some("out-1"));
    assert_eq!(second_retry.id(), "out-1#3");
    assert_eq!(
        second_retry.linked_id(),
        Some("out-1"),
        "a retry of a retry must name the original, not the record it was requeued from"
    );
    assert_ne!(second_retry.linked_id(), Some(first_retry.id()));
    assert_eq!(second_retry.root_id(), "out-1");
    assert_eq!(first_retry.root_id(), "out-1");
}

#[test]
fn a_retry_inherits_what_the_outcome_was_and_carries_the_next_attempt() {
    let letters = letters();
    letters.land(original()).expect("the outcome lands");
    let retry = letters
        .requeue("out-1", "2026-12-26T11:00:00Z")
        .expect("another attempt");

    assert_eq!(retry.outcome(), "out-1");
    assert_eq!(retry.attempt(), 2);
    assert_eq!(retry.state(), State::Requeued);
    // The outcome did not change, so neither did why it landed or what it says about itself.
    assert_eq!(retry.reason(), original().reason());
    assert_eq!(retry.fields(), original().fields());
    // It is its own record, at its own instant.
    assert_eq!(retry.landed_at(), "2026-12-26T11:00:00Z");
    assert_ne!(retry.landed_at(), "2026-12-26T10:00:00Z");
}

#[test]
fn the_chain_is_readable_from_any_member() {
    let letters = letters();
    letters.land(original()).expect("the outcome lands");
    letters
        .requeue("out-1", "2026-12-26T11:00:00Z")
        .expect("another attempt");
    letters
        .requeue("out-1#2", "2026-12-26T11:20:00Z")
        .expect("another attempt");

    let ids = |chain: Vec<DeadLetter>| {
        chain
            .into_iter()
            .map(|r| r.id().to_owned())
            .collect::<Vec<_>>()
    };
    let expected = vec!["out-1", "out-1#2", "out-1#3"];

    assert_eq!(ids(letters.chain("out-1").expect("the chain")), expected);
    assert_eq!(ids(letters.chain("out-1#2").expect("the chain")), expected);
    assert_eq!(ids(letters.chain("out-1#3").expect("the chain")), expected);

    // The view is the same reading, with what it was and why it landed attached.
    let view = letters.view("out-1").expect("a view");
    assert_eq!(
        view.records()
            .iter()
            .map(DeadLetter::attempt)
            .collect::<Vec<u32>>(),
        vec![1, 2, 3]
    );
    assert_eq!(view.root().expect("an original").id(), "out-1");
    assert_eq!(view.reason(), Some(original().reason()));
    assert!(!view.is_decided());
}

#[test]
fn a_requeue_of_an_unknown_record_is_refused() {
    let letters = letters();
    assert_eq!(
        code(letters.requeue("out-1", "2026-12-26T11:00:00Z")),
        "unknown_record"
    );
    assert!(letters.store().snapshot().is_empty());
}

#[test]
fn a_requeue_after_an_abandonment_is_refused() {
    let letters = letters();
    letters.land(original()).expect("the outcome lands");
    letters
        .decide(
            Disposition::new("out-1", Decision::Abandoned, "2026-12-26T10:30:00Z")
                .expect("a decision"),
        )
        .expect("it is stored");

    assert_eq!(
        code(letters.requeue("out-1", "2026-12-26T11:00:00Z")),
        "outcome_abandoned"
    );
    assert_eq!(letters.store().snapshot().record_count(), 1);
}

#[test]
fn a_requeue_after_a_requeued_decision_is_allowed() {
    let letters = letters();
    letters.land(original()).expect("the outcome lands");
    letters
        .decide(
            Disposition::new("out-1", Decision::Requeued, "2026-12-26T10:30:00Z")
                .expect("a decision"),
        )
        .expect("it is stored");

    let retry = letters
        .requeue("out-1", "2026-12-26T11:00:00Z")
        .expect("another attempt");
    assert_eq!(retry.attempt(), 2);
    // A decision does not get rewritten by a retry, either.
    assert_eq!(
        letters
            .disposition("out-1")
            .expect("it reads")
            .expect("a decision")
            .decision(),
        Decision::Requeued
    );
}

#[test]
fn a_second_original_for_one_outcome_is_refused() {
    let letters = letters();
    letters.land(original()).expect("the outcome lands");
    let second = DeadLetter::landed(
        "out-1-again",
        "out-1",
        reason(),
        "2026-12-26T10:10:00Z",
        [("target", "payments")],
    )
    .expect("a record");

    // One outcome, one chain: a second root would make the attempt numbers and the reason a reader
    // sees depend on which record they found first.
    assert_eq!(code(letters.land(second)), "outcome_already_landed");
    assert_eq!(letters.store().snapshot().record_count(), 1);
}

#[test]
fn the_same_record_identifier_is_never_written_twice() {
    let letters = letters();
    letters.land(original()).expect("the outcome lands");
    let again = DeadLetter::landed(
        "out-1",
        "out-2",
        reason(),
        "2026-12-26T10:10:00Z",
        [("target", "payments")],
    )
    .expect("a record");
    assert_eq!(code(letters.land(again)), "duplicate_record");
    assert_eq!(letters.store().snapshot().record_count(), 1);
}
