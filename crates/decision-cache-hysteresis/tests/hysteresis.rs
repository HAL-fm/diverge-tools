//! The cooldown itself: the half-open window, re-arming, a clock that steps back, and the bound.
//!
//! The window is `recorded <= now < recorded + cooldown`. Everything here is an assertion about
//! which side of that boundary an instant falls on, so every instant is supplied by a test clock
//! rather than measured.

use std::time::Duration;

use decision_cache_hysteresis::{Hysteresis, Instant, Refusal, TestClock};

const COOLDOWN: Duration = Duration::from_secs(60);
const CAPACITY: usize = 8;
const SUBJECT: &str = "subject-7";
const FAULT: &str = "fault:a";

fn clock_at(seconds: u64) -> TestClock {
    TestClock::from_duration(Duration::from_secs(seconds))
}

fn cooldown() -> Hysteresis {
    Hysteresis::new(COOLDOWN, CAPACITY).expect("a cooldown of one minute holding eight pairs")
}

#[test]
fn a_pair_that_was_never_recorded_is_not_suppressed() {
    let clock = clock_at(0);
    let hysteresis = cooldown();
    assert!(!hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, FAULT));
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, FAULT),
        None
    );
    assert!(hysteresis.is_empty());
    assert_eq!(hysteresis.len(), 0);
    assert_eq!(hysteresis.cooldown(), COOLDOWN);
    assert_eq!(hysteresis.capacity(), CAPACITY);
}

#[test]
fn a_recorded_pair_is_suppressed_at_the_instant_it_was_recorded() {
    let clock = clock_at(1_000);
    let mut hysteresis = cooldown();
    hysteresis.record_action(&clock, SUBJECT, FAULT);
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, FAULT));
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, FAULT),
        Some(COOLDOWN)
    );
    assert_eq!(hysteresis.len(), 1);
    assert!(!hysteresis.is_empty());
}

#[test]
fn a_suppression_holds_one_nanosecond_before_the_cooldown_elapses() {
    let clock = clock_at(0);
    let mut hysteresis = cooldown();
    hysteresis.record_action(&clock, SUBJECT, FAULT);
    clock.advance(COOLDOWN - Duration::from_nanos(1));
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, FAULT));
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, FAULT),
        Some(Duration::from_nanos(1))
    );
}

#[test]
fn a_suppression_ends_exactly_when_the_cooldown_elapses() {
    let clock = clock_at(0);
    let mut hysteresis = cooldown();
    hysteresis.record_action(&clock, SUBJECT, FAULT);
    clock.advance(COOLDOWN);
    assert!(
        !hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, FAULT),
        "the window is half-open: the instant it elapses is not suppressed"
    );
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, FAULT),
        None
    );
}

#[test]
fn an_elapsed_pair_stays_unsuppressed_and_keeps_its_record() {
    let clock = clock_at(0);
    let mut hysteresis = cooldown();
    hysteresis.record_action(&clock, SUBJECT, FAULT);
    clock.advance(COOLDOWN * 3);
    assert!(!hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, FAULT));
    assert_eq!(
        hysteresis.len(),
        1,
        "an elapsed record is still stored, and is the first thing eviction drops"
    );
}

#[test]
fn recording_again_re_arms_the_cooldown_from_the_new_instant() {
    let clock = clock_at(0);
    let mut hysteresis = cooldown();
    hysteresis.record_action(&clock, SUBJECT, FAULT);
    clock.advance(Duration::from_secs(30));
    hysteresis.record_action(&clock, SUBJECT, FAULT);
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, FAULT),
        Some(COOLDOWN),
        "the second action restarts the window rather than leaving what was left of the first"
    );
    clock.advance(COOLDOWN - Duration::from_nanos(1));
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, FAULT));
    clock.advance(Duration::from_nanos(1));
    assert!(!hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, FAULT));
    assert_eq!(hysteresis.len(), 1);
}

#[test]
fn the_remaining_suppression_counts_down_as_the_clock_moves() {
    let clock = clock_at(0);
    let mut hysteresis = cooldown();
    hysteresis.record_action(&clock, SUBJECT, FAULT);
    clock.advance(Duration::from_secs(20));
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, FAULT),
        Some(Duration::from_secs(40))
    );
    clock.advance(Duration::from_secs(20));
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, FAULT),
        Some(Duration::from_secs(20))
    );
    clock.advance(Duration::from_secs(20));
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, FAULT),
        None
    );
}

#[test]
fn a_clock_that_steps_back_cannot_end_a_cooldown() {
    let clock = clock_at(100);
    let mut hysteresis = cooldown();
    hysteresis.record_action(&clock, SUBJECT, FAULT);
    clock.set(Instant::from_duration(Duration::from_secs(90)));
    assert!(
        hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, FAULT),
        "a backwards step must not release the suppression early"
    );
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, FAULT),
        Some(Duration::from_secs(70))
    );
}

#[test]
fn a_cooldown_of_zero_is_refused_with_a_stable_code() {
    let refusal =
        Hysteresis::new(Duration::ZERO, CAPACITY).expect_err("a zero cooldown is refused");
    assert_eq!(refusal, Refusal::ZeroCooldown);
    assert_eq!(refusal.code(), "zero-cooldown");
    assert_eq!(refusal.to_string(), "a cooldown of zero suppresses nothing");
}

#[test]
fn a_capacity_of_zero_is_refused_with_a_stable_code() {
    let refusal = Hysteresis::new(COOLDOWN, 0).expect_err("a zero capacity is refused");
    assert_eq!(refusal, Refusal::ZeroCapacity);
    assert_eq!(refusal.code(), "zero-capacity");
    assert_eq!(refusal.to_string(), "a capacity of zero suppresses nothing");
}

#[test]
fn the_oldest_record_is_evicted_at_capacity() {
    let clock = clock_at(0);
    let mut hysteresis = Hysteresis::new(COOLDOWN, 2).expect("a cooldown holding two pairs");
    hysteresis.record_action(&clock, SUBJECT, "fault:a");
    clock.advance(Duration::from_secs(1));
    hysteresis.record_action(&clock, SUBJECT, "fault:b");
    assert_eq!(hysteresis.len(), 2);
    clock.advance(Duration::from_secs(1));
    hysteresis.record_action(&clock, SUBJECT, "fault:c");
    assert_eq!(hysteresis.len(), 2);
    assert!(
        !hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:a"),
        "the oldest record should have been dropped"
    );
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:b"));
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:c"));
}

#[test]
fn a_tie_on_the_instant_is_broken_by_the_pair() {
    // Both records share one instant, so the choice cannot be made on time. It is made on the pair,
    // in byte order, which means the smaller one goes however the two were inserted.
    let clock = clock_at(0);
    let mut hysteresis = Hysteresis::new(COOLDOWN, 2).expect("a cooldown holding two pairs");
    hysteresis.record_action(&clock, SUBJECT, "fault:b");
    hysteresis.record_action(&clock, SUBJECT, "fault:a");
    hysteresis.record_action(&clock, SUBJECT, "fault:c");
    assert_eq!(hysteresis.len(), 2);
    assert!(!hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:a"));
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:b"));
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:c"));
}

#[test]
fn refreshing_a_pair_at_capacity_drops_nothing() {
    let clock = clock_at(0);
    let mut hysteresis = Hysteresis::new(COOLDOWN, 2).expect("a cooldown holding two pairs");
    hysteresis.record_action(&clock, SUBJECT, "fault:a");
    hysteresis.record_action(&clock, SUBJECT, "fault:b");
    clock.advance(Duration::from_secs(5));
    hysteresis.record_action(&clock, SUBJECT, "fault:a");
    assert_eq!(hysteresis.len(), 2);
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:a"));
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:b"));
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, "fault:b"),
        Some(Duration::from_secs(55))
    );
}

#[test]
fn the_bound_is_never_exceeded() {
    let clock = clock_at(0);
    let mut hysteresis = Hysteresis::new(COOLDOWN, 3).expect("a cooldown holding three pairs");
    for index in 0..20 {
        clock.advance(Duration::from_secs(1));
        hysteresis.record_action(&clock, &format!("subject-{index}"), FAULT);
        assert!(hysteresis.len() <= 3, "the bound was exceeded at {index}");
    }
    assert_eq!(hysteresis.len(), 3);
}
