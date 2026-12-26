//! The seam: the surface is generic over the ledger, and a store that cannot answer says so.
//!
//! These are the trait's own tests. The stores here are fakes, so what is being checked is that
//! [`Claims`] asks the trait only for what the trait promises - and that a store which fails is a
//! refusal, never permission.

use std::cell::RefCell;

use event_dedupe::{
    Bound, Claims, EventLedger, LedgerError, MemoryLedger, Outcome, Recorded, Refusal, Sequence,
};

/// A store that always fails, to prove a failure is not an answer.
struct Broken;

impl EventLedger for Broken {
    fn record(&self, _event_id: &str) -> Result<Recorded, LedgerError> {
        Err(LedgerError::new("the database is unreachable"))
    }

    fn bound(&self) -> Bound {
        Bound::new(1).expect("a usable bound")
    }

    fn remembered(&self) -> usize {
        0
    }
}

/// A store that answers from a script, and records what it was asked.
struct Scripted {
    answers: RefCell<Vec<Recorded>>,
    asked: RefCell<Vec<String>>,
}

impl Scripted {
    fn new(answers: Vec<Recorded>) -> Self {
        Self {
            answers: RefCell::new(answers),
            asked: RefCell::new(Vec::new()),
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }
}

impl EventLedger for Scripted {
    fn record(&self, event_id: &str) -> Result<Recorded, LedgerError> {
        self.asked.borrow_mut().push(event_id.to_owned());
        if self.answers.borrow().is_empty() {
            return Err(LedgerError::new("the script is exhausted"));
        }
        Ok(self.answers.borrow_mut().remove(0))
    }

    fn bound(&self) -> Bound {
        Bound::new(2).expect("a usable bound")
    }

    fn remembered(&self) -> usize {
        1
    }
}

#[test]
fn a_store_failure_is_a_refused_claim_and_not_a_winner() {
    let claims = Claims::new(Broken);
    match claims.claim("evt-1") {
        Ok(outcome) => panic!("a failing store answered {outcome}"),
        Err(refusal) => {
            assert_eq!(refusal.code(), "store_failure");
            assert!(
                refusal.to_string().contains("unreachable"),
                "the refusal carries the store's message: {refusal}"
            );
        }
    }
}

#[test]
fn a_store_failure_carries_the_stores_own_message() {
    let refusal = Claims::new(Broken)
        .claim("evt-1")
        .expect_err("the store fails");
    match refusal {
        Refusal::Store(error) => assert_eq!(error.message(), "the database is unreachable"),
        other => panic!("expected a store refusal, got {other}"),
    }
}

#[test]
fn the_surface_raises_each_answer_to_its_own_type() {
    let scripted = Scripted::new(vec![
        Recorded::Fresh {
            at: Sequence::new(7),
            evicted: Some("evt-0".to_owned()),
        },
        Recorded::Known {
            first: Sequence::new(7),
            remaining: 3,
        },
    ]);
    let claims = Claims::new(scripted);

    match claims.claim("evt-7").expect("an answer") {
        Outcome::First(ticket) => {
            assert_eq!(ticket.event_id(), "evt-7");
            assert_eq!(ticket.at(), Sequence::new(7));
            assert_eq!(ticket.evicted(), Some("evt-0"));
        }
        Outcome::Duplicate(seen) => panic!("a fresh answer was raised to a duplicate: {seen}"),
    }
    match claims.claim("evt-7").expect("an answer") {
        Outcome::Duplicate(seen) => {
            assert_eq!(seen.first(), Sequence::new(7));
            assert_eq!(seen.remaining(), 3);
        }
        Outcome::First(ticket) => panic!("a known answer was raised to a win: {ticket:?}"),
    }
    assert_eq!(claims.ledger().asked(), ["evt-7", "evt-7"]);
}

#[test]
fn the_surface_refuses_a_blank_identifier_before_the_store_is_asked() {
    let scripted = Scripted::new(Vec::new());
    let claims = Claims::new(scripted);
    assert_eq!(
        claims.claim("   ").expect_err("it is refused").code(),
        "empty_identifier"
    );
    assert!(
        claims.ledger().asked().is_empty(),
        "the store must not be asked about an identifier nothing can name"
    );
}

#[test]
fn the_surface_answers_the_stores_two_numbers() {
    let scripted = Scripted::new(Vec::new());
    let claims = Claims::new(scripted);
    assert_eq!(claims.bound().capacity(), 2);
    assert_eq!(claims.remembered(), 1);
}

#[test]
fn every_refusal_has_a_stable_code() {
    assert_eq!(Refusal::EmptyIdentifier.code(), "empty_identifier");
    assert_eq!(Refusal::ZeroCapacity.code(), "zero_capacity");
    assert_eq!(
        Refusal::Store(LedgerError::new("anything")).code(),
        "store_failure"
    );
}

#[test]
fn a_win_and_a_duplicate_read_differently() {
    let claims = Claims::new(MemoryLedger::new(Bound::new(2).expect("a usable bound")));
    let win = claims.claim("evt-1").expect("a claim").to_string();
    let duplicate = claims.claim("evt-1").expect("a claim").to_string();
    assert!(win.contains("first claim"), "the win reads as: {win}");
    assert!(
        duplicate.contains("further distinct claims"),
        "the duplicate reads as: {duplicate}"
    );
    assert_ne!(win, duplicate);
}
