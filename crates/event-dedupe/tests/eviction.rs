//! The bound and the eviction rule: first in, first out, by the ledger's own sequence.
//!
//! A caller has to be able to reason about how long a duplicate is still caught, so every claim in
//! this file is either the rule being exercised or the number that describes it.

use event_dedupe::{AlreadyClaimed, Bound, ClaimTicket, Claims, MemoryLedger, Outcome, Sequence};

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

fn first(ticket: &Outcome) -> &ClaimTicket {
    match ticket {
        Outcome::First(ticket) => ticket,
        Outcome::Duplicate(seen) => panic!("expected a first claim, got a duplicate: {seen}"),
    }
}

fn duplicate(seen: &Outcome) -> &AlreadyClaimed {
    match seen {
        Outcome::Duplicate(seen) => seen,
        Outcome::First(ticket) => panic!("expected a duplicate, got a first claim: {ticket:?}"),
    }
}

#[test]
fn the_ledger_never_remembers_more_than_its_bound() {
    let claims = claims(3);
    for id in ["a", "b", "c", "d", "e"] {
        remember(&claims, id);
        assert!(claims.remembered() <= 3, "the bound was exceeded");
    }
    assert_eq!(claims.remembered(), 3);
    assert_eq!(claims.ledger().evictions(), 2);
}

#[test]
fn the_ledger_evicts_in_the_order_identifiers_were_remembered() {
    let claims = claims(3);
    for id in ["a", "b", "c"] {
        remember(&claims, id);
    }
    assert_eq!(claims.ledger().identifiers(), vec!["a", "b", "c"]);

    // The fourth fresh identifier forgets the first, and the ticket says which one.
    let evicted = claims.claim("d").expect("a claim");
    assert_eq!(first(&evicted).evicted(), Some("a"));
    assert_eq!(claims.ledger().identifiers(), vec!["b", "c", "d"]);

    // Every eviction is one identifier, and it is always the oldest.
    let evicted = claims.claim("e").expect("a claim");
    assert_eq!(first(&evicted).evicted(), Some("b"));
    assert_eq!(claims.ledger().identifiers(), vec!["c", "d", "e"]);
    assert_eq!(claims.ledger().evictions(), 2);
}

#[test]
fn an_evicted_identifier_is_no_longer_considered_seen() {
    let claims = claims(2);
    remember(&claims, "a");
    remember(&claims, "b");
    assert!(matches!(
        claims.claim("a").expect("a claim"),
        Outcome::Duplicate(_)
    ));

    // "c" pushes "a" out of the window; from here on a redelivery of "a" would act again.
    remember(&claims, "c");
    match claims.claim("a").expect("a claim") {
        Outcome::First(ticket) => assert_eq!(ticket.at(), Sequence::new(3)),
        Outcome::Duplicate(seen) => panic!("an evicted identifier was still remembered: {seen}"),
    }
}

#[test]
fn a_duplicate_does_not_refresh_its_position() {
    // The difference between insertion order and recency order, stated as a test: an identifier that
    // is redelivered a hundred times is not held any longer than one that is not.
    let claims = claims(2);
    remember(&claims, "a");
    remember(&claims, "b");
    for _ in 0..100 {
        assert!(matches!(
            claims.claim("a").expect("a claim"),
            Outcome::Duplicate(_)
        ));
    }
    // One fresh identifier is enough, because "a" is still the oldest.
    assert_eq!(
        first(&claims.claim("c").expect("a claim")).evicted(),
        Some("a")
    );
    assert_eq!(claims.remembered(), 2);
}

#[test]
fn one_identifier_is_still_caught_at_a_bound_of_one() {
    let claims = claims(1);
    assert!(matches!(
        claims.claim("a").expect("a claim"),
        Outcome::First(_)
    ));
    assert!(matches!(
        claims.claim("a").expect("a claim"),
        Outcome::Duplicate(_)
    ));
    assert_eq!(
        first(&claims.claim("b").expect("a claim")).evicted(),
        Some("a")
    );
    assert!(matches!(
        claims.claim("a").expect("a claim"),
        Outcome::First(_)
    ));
}

#[test]
fn the_remaining_count_says_how_many_more_distinct_claims_are_caught() {
    let claims = claims(3);
    remember(&claims, "a");

    // One of three slots used: "a" survives the next three fresh claims, the third of which is the
    // one that forgets it.
    assert_eq!(
        duplicate(&claims.claim("a").expect("a claim")).remaining(),
        3
    );

    remember(&claims, "b");
    assert_eq!(
        duplicate(&claims.claim("a").expect("a claim")).remaining(),
        2
    );

    remember(&claims, "c");
    assert_eq!(
        duplicate(&claims.claim("a").expect("a claim")).remaining(),
        1
    );

    // The last of the three: "a" is forgotten by the identifier that fills the window past it.
    assert_eq!(
        first(&claims.claim("d").expect("a claim")).evicted(),
        Some("a")
    );
    assert!(matches!(
        claims.claim("a").expect("a claim"),
        Outcome::First(_)
    ));
}

#[test]
fn the_remaining_count_counts_fresh_claims_and_not_redeliveries() {
    let claims = claims(2);
    remember(&claims, "a");
    let before = duplicate(&claims.claim("a").expect("a claim")).remaining();
    for _ in 0..50 {
        remember(&claims, "a");
    }
    let after = duplicate(&claims.claim("a").expect("a claim")).remaining();
    assert_eq!(before, after, "a redelivery must not consume the window");
}

#[test]
fn the_newest_identifier_of_a_full_ledger_is_still_caught() {
    let claims = claims(2);
    remember(&claims, "a");
    remember(&claims, "b");
    let seen = claims.claim("b").expect("a claim");
    assert_eq!(duplicate(&seen).remaining(), 2);
    assert_eq!(duplicate(&seen).first(), Sequence::new(1));
}

#[test]
fn a_bound_of_one_evicts_on_every_fresh_claim() {
    let claims = claims(1);
    for (index, id) in ["a", "b", "c"].iter().enumerate() {
        let outcome = claims.claim(id).expect("a claim");
        let expected = if index == 0 {
            None
        } else {
            Some(["a", "b"][index - 1])
        };
        assert_eq!(first(&outcome).evicted(), expected);
    }
    assert_eq!(claims.ledger().evictions(), 2);
}
