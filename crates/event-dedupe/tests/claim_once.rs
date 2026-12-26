//! One claim wins, and every later claim of the same identifier is a duplicate.
//!
//! This is the whole property: claim once, claim again, and exactly one of the answers says "act".
//! The rest of the file is the input refusals and the shape of the two answers.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use event_dedupe::{Bound, Claims, MemoryLedger, Outcome, Refusal, Sequence};

fn claims(capacity: usize) -> Claims<MemoryLedger> {
    Claims::new(MemoryLedger::new(
        Bound::new(capacity).expect("a usable bound"),
    ))
}

/// Claim an identifier whose answer this test does not read.
///
/// The `Outcome` is `#[must_use]` on purpose, so a test that wants to set the ledger up without
/// looking at the answer says so once, here, rather than at every call site.
fn remember(claims: &Claims<MemoryLedger>, event_id: &str) {
    let _ = claims.claim(event_id).expect("a claim");
}

fn code(result: Result<Outcome, Refusal>) -> &'static str {
    match result {
        Ok(outcome) => panic!("expected a refusal, got {outcome}"),
        Err(refusal) => refusal.code(),
    }
}

#[test]
fn the_first_claim_wins_and_the_second_does_not() {
    let claims = claims(8);
    match claims.claim("evt-1").expect("the first claim is answered") {
        Outcome::First(ticket) => {
            assert_eq!(ticket.event_id(), "evt-1");
            assert_eq!(ticket.at(), Sequence::FIRST);
            assert_eq!(ticket.evicted(), None);
        }
        Outcome::Duplicate(seen) => panic!("the first claim was answered as a duplicate: {seen}"),
    }
    match claims.claim("evt-1").expect("the second claim is answered") {
        Outcome::Duplicate(seen) => {
            assert_eq!(seen.event_id(), "evt-1");
            assert_eq!(seen.first(), Sequence::FIRST);
        }
        Outcome::First(ticket) => panic!("the redelivery acted a second time: {ticket:?}"),
    }
}

#[test]
fn a_thousand_redeliveries_produce_exactly_one_winner() {
    let claims = claims(8);
    let mut winners = 0;
    for _ in 0..1000 {
        if let Outcome::First(_) = claims.claim("evt-1").expect("a claim") {
            winners += 1;
        }
    }
    assert_eq!(winners, 1);
    // A duplicate never moves its identifier out of the ledger, so it is still there.
    assert_eq!(claims.remembered(), 1);
}

#[test]
fn concurrent_claims_of_one_identifier_produce_exactly_one_winner() {
    let claims = Arc::new(claims(16));
    let winners = Arc::new(AtomicUsize::new(0));
    let mut handles = Vec::new();
    for _ in 0..8 {
        let claims = Arc::clone(&claims);
        let winners = Arc::clone(&winners);
        handles.push(thread::spawn(move || {
            if let Outcome::First(ticket) = claims.claim("evt-1").expect("a claim") {
                assert_eq!(ticket.event_id(), "evt-1");
                winners.fetch_add(1, Ordering::SeqCst);
            }
        }));
    }
    for handle in handles {
        handle.join().expect("the claiming thread does not panic");
    }
    assert_eq!(winners.load(Ordering::SeqCst), 1);
}

#[test]
fn an_empty_identifier_is_refused() {
    let claims = claims(8);
    assert_eq!(code(claims.claim("")), "empty_identifier");
    assert_eq!(claims.remembered(), 0);
}

#[test]
fn a_whitespace_identifier_is_refused() {
    let claims = claims(8);
    assert_eq!(code(claims.claim(" \t")), "empty_identifier");
    assert_eq!(claims.remembered(), 0);
}

#[test]
fn identifiers_are_compared_as_exact_bytes() {
    // No trimming and no case folding: the crate refuses to guess which of these is the same event,
    // because merging two of them would silently drop work.
    let claims = claims(8);
    let mut winners = 0;
    for id in ["evt-1", " evt-1", "evt-1 ", "EVT-1"] {
        if let Outcome::First(_) = claims.claim(id).expect("a claim") {
            winners += 1;
        }
    }
    assert_eq!(winners, 4);
    assert_eq!(claims.remembered(), 4);
}

#[test]
fn a_zero_capacity_ledger_is_refused() {
    match Bound::new(0) {
        Ok(bound) => panic!("a bound of zero was accepted: {bound}"),
        Err(refusal) => assert_eq!(refusal.code(), "zero_capacity"),
    }
}

#[test]
fn the_claims_surface_answers_its_bound() {
    let claims = claims(4);
    assert_eq!(claims.bound().capacity(), 4);
    assert_eq!(claims.remembered(), 0);
    remember(&claims, "evt-1");
    assert_eq!(claims.remembered(), 1);
    assert_eq!(claims.ledger().evictions(), 0);
}

#[test]
fn every_sequence_is_handed_out_once_and_in_order() {
    let claims = claims(8);
    let mut seen = Vec::new();
    for id in ["a", "b", "c"] {
        match claims.claim(id).expect("a claim") {
            Outcome::First(ticket) => seen.push(ticket.at()),
            Outcome::Duplicate(other) => panic!("a fresh identifier was a duplicate: {other}"),
        }
    }
    assert_eq!(
        seen,
        vec![Sequence::new(0), Sequence::new(1), Sequence::new(2)]
    );
}
