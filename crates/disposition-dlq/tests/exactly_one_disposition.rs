//! Exactly one disposition per outcome: not zero, and not two.
//!
//! The property this file pins is the first of the two the crate exists for. A queue whose "what was
//! decided" can be answered two ways is a queue where the answer depends on which row a reader
//! selects, so the second decision is refused and the first is left exactly as it was written.
//!
//! The refusal code is asserted rather than the message: a caller routes on the code.

use disposition_dlq::{
    DeadLetter, DeadLetters, Decision, Disposition, MemoryStore, Reason, Refusal, State,
};

fn letters() -> DeadLetters<MemoryStore> {
    DeadLetters::new(MemoryStore::new())
}

fn reason() -> Reason {
    Reason::new("upstream_timeout").expect("a coded reason")
}

fn land(letters: &DeadLetters<MemoryStore>, outcome: &str) {
    let record = DeadLetter::landed(
        outcome,
        outcome,
        reason(),
        "2026-12-26T10:00:00Z",
        [("target", "payments")],
    )
    .expect("a record");
    letters.land(record).expect("the outcome lands");
}

fn code<T>(result: Result<T, Refusal>) -> &'static str {
    match result {
        Ok(_) => panic!("expected a refusal"),
        Err(refusal) => refusal.code(),
    }
}

#[test]
fn a_first_disposition_is_stored_and_there_is_exactly_one() {
    let letters = letters();
    land(&letters, "out-1");

    // Not zero: a landed outcome is undecided, which is a state and not a decision.
    assert_eq!(letters.disposition("out-1").expect("it reads"), None);
    assert_eq!(letters.store().snapshot().disposition_count(), 0);
    assert!(!letters.view("out-1").expect("a view").is_decided());

    let disposition =
        Disposition::new("out-1", Decision::Requeued, "2026-12-26T10:05:00Z").expect("a decision");
    letters
        .decide(disposition.clone())
        .expect("the first decision is stored");

    assert_eq!(
        letters.disposition("out-1").expect("it reads"),
        Some(disposition.clone())
    );
    assert_eq!(letters.store().snapshot().disposition_count(), 1);
    let view = letters.view("out-1").expect("a view");
    assert!(view.is_decided());
    assert_eq!(view.decision(), Some(Decision::Requeued));
}

#[test]
fn a_second_disposition_for_the_same_outcome_is_refused_and_the_first_stands() {
    let letters = letters();
    land(&letters, "out-1");

    let first =
        Disposition::new("out-1", Decision::Abandoned, "2026-12-26T10:05:00Z").expect("a decision");
    let second =
        Disposition::new("out-1", Decision::Requeued, "2026-12-26T10:09:00Z").expect("a decision");

    letters
        .decide(first.clone())
        .expect("the first decision is stored");
    let refused = letters.decide(second);
    assert_eq!(code(refused), "duplicate_disposition");

    // The refusal wrote nothing, and the decision that stands is the first one - not the second,
    // and not some merge of the two.
    assert_eq!(letters.disposition("out-1").expect("it reads"), Some(first));
    assert_eq!(letters.store().snapshot().disposition_count(), 1);
    assert_eq!(
        letters
            .view("out-1")
            .expect("a view")
            .disposition()
            .expect("a decision")
            .decided_at(),
        "2026-12-26T10:05:00Z"
    );
}

#[test]
fn a_third_attempt_at_the_same_disposition_is_refused_the_same_way() {
    let letters = letters();
    land(&letters, "out-1");
    letters
        .decide(
            Disposition::new("out-1", Decision::Abandoned, "2026-12-26T10:05:00Z").expect("one"),
        )
        .expect("it is stored");
    for attempt in ["2026-12-26T10:06:00Z", "2026-12-26T10:07:00Z"] {
        let again = Disposition::new("out-1", Decision::Requeued, attempt).expect("a decision");
        assert_eq!(code(letters.decide(again)), "duplicate_disposition");
    }
    assert_eq!(letters.store().snapshot().disposition_count(), 1);
}

#[test]
fn a_disposition_is_keyed_by_outcome_and_not_by_record() {
    let letters = letters();
    land(&letters, "out-1");
    land(&letters, "out-2");

    // A retry of out-1 does not create a second subject: the outcome is still out-1.
    let retry = letters
        .requeue("out-1", "2026-12-26T10:02:00Z")
        .expect("a retry");
    assert_eq!(retry.outcome(), "out-1");
    assert_eq!(retry.state(), State::Requeued);

    letters
        .decide(Disposition::new("out-1", Decision::Requeued, "2026-12-26T10:05:00Z").expect("one"))
        .expect("outcome one is decided");
    letters
        .decide(
            Disposition::new("out-2", Decision::Abandoned, "2026-12-26T10:06:00Z").expect("two"),
        )
        .expect("outcome two is decided");

    // One outcome, one disposition - and two outcomes, two dispositions.
    assert_eq!(letters.store().snapshot().disposition_count(), 2);
    assert_eq!(
        letters
            .disposition("out-1")
            .expect("it reads")
            .map(|d| d.decision()),
        Some(Decision::Requeued)
    );
    assert_eq!(
        letters
            .disposition("out-2")
            .expect("it reads")
            .map(|d| d.decision()),
        Some(Decision::Abandoned)
    );
}

#[test]
fn a_decision_about_an_outcome_nobody_landed_is_refused() {
    let letters = letters();
    let disposition =
        Disposition::new("out-9", Decision::Abandoned, "2026-12-26T10:05:00Z").expect("a decision");
    assert_eq!(code(letters.decide(disposition)), "unknown_outcome");
    assert_eq!(letters.store().snapshot().disposition_count(), 0);
}

#[test]
fn the_two_decisions_are_told_apart_by_code() {
    assert_eq!(Decision::Requeued.code(), "requeued");
    assert_eq!(Decision::Abandoned.code(), "abandoned");
    assert!(!Decision::Requeued.is_abandonment());
    assert!(Decision::Abandoned.is_abandonment());
}
