//! A cooldown for one fault class never masks another on the same subject.
//!
//! Hysteresis exists to stop an agent from acting on the same fault twice in a row. Its failure
//! mode, if the key were the subject instead of the pair, is that it also stops the agent from
//! acting on a *different* fault that appears on that subject while the first one is cooling down:
//! a second, real failure goes unanswered while the log says it was already handled.
//!
//! These cases pin the pair key from every angle: a sibling fault, a sibling subject, a pair whose
//! two halves would collide if the key were one joined string, and a flapping fault running
//! alongside a fault class that appears partway through.

use std::time::Duration;

use decision_cache_hysteresis::{Hysteresis, Instant, TestClock};

const COOLDOWN: Duration = Duration::from_secs(300);
const SUBJECT: &str = "subject-7";

fn clock() -> TestClock {
    TestClock::from_duration(Duration::ZERO)
}

fn hysteresis() -> Hysteresis {
    Hysteresis::new(COOLDOWN, 64).expect("a cooldown of five minutes holding sixty-four pairs")
}

/// The property the crate exists for: the pair is the key, so a cooldown on one fault class leaves
/// every other fault class on the same subject free to be acted on.
#[test]
fn a_cooldown_for_one_fault_does_not_suppress_another_fault_on_the_same_subject() {
    let clock = clock();
    let mut hysteresis = hysteresis();
    hysteresis.record_action(&clock, SUBJECT, "fault:a");

    assert!(
        hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:a"),
        "the pair that was acted on is not suppressed"
    );
    assert!(
        !hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:b"),
        "a cooldown for fault:a masked fault:b on the same subject"
    );
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, "fault:b"),
        None,
        "fault:b has no cooldown of its own to wait out"
    );
}

#[test]
fn the_second_fault_stays_free_for_the_whole_of_the_first_fault_cooldown() {
    let clock = clock();
    let mut hysteresis = hysteresis();
    hysteresis.record_action(&clock, SUBJECT, "fault:a");
    for second in [0_u64, 1, 150, 299] {
        clock.set(Instant::from_duration(Duration::from_secs(second)));
        assert!(
            hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:a"),
            "fault:a should still be cooling down at {second}s"
        );
        assert!(
            !hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:b"),
            "fault:b was masked at {second}s"
        );
    }
}

#[test]
fn recording_a_second_fault_leaves_the_first_fault_cooldown_where_it_was() {
    let clock = clock();
    let mut hysteresis = hysteresis();
    hysteresis.record_action(&clock, SUBJECT, "fault:a");
    clock.advance(Duration::from_secs(100));
    hysteresis.record_action(&clock, SUBJECT, "fault:b");

    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, "fault:a"),
        Some(Duration::from_secs(200)),
        "acting on fault:b must not re-arm fault:a"
    );
    assert_eq!(
        hysteresis.remaining_suppression(&clock, SUBJECT, "fault:b"),
        Some(COOLDOWN)
    );
    assert_eq!(hysteresis.len(), 2);
}

#[test]
fn the_two_fault_cooldowns_end_at_their_own_instants() {
    let clock = clock();
    let mut hysteresis = hysteresis();
    hysteresis.record_action(&clock, SUBJECT, "fault:a");
    clock.advance(Duration::from_secs(100));
    hysteresis.record_action(&clock, SUBJECT, "fault:b");

    // fault:a was recorded first, so it ends first, and fault:b is still held.
    clock.advance(Duration::from_secs(200));
    assert!(!hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:a"));
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:b"));
    clock.advance(Duration::from_secs(100));
    assert!(!hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:b"));
}

#[test]
fn a_cooldown_for_one_subject_does_not_suppress_another_subject() {
    let clock = clock();
    let mut hysteresis = hysteresis();
    hysteresis.record_action(&clock, SUBJECT, "fault:a");

    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:a"));
    assert!(
        !hysteresis.is_action_suppressed_by_hysteresis(&clock, "subject-8", "fault:a"),
        "the same fault on another subject is another pair"
    );
    assert_eq!(hysteresis.len(), 1);
}

#[test]
fn a_pair_key_is_two_fields_and_not_a_joined_string() {
    let clock = clock();
    let mut hysteresis = hysteresis();
    hysteresis.record_action(&clock, "s", "a:b");

    assert!(
        !hysteresis.is_action_suppressed_by_hysteresis(&clock, "s:a", "b"),
        "the two fields must not be joined, or these two pairs would collide"
    );
    hysteresis.record_action(&clock, "s:a", "b");
    assert_eq!(hysteresis.len(), 2);
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, "s", "a:b"));
    assert!(hysteresis.is_action_suppressed_by_hysteresis(&clock, "s:a", "b"));
}

#[test]
fn a_flapping_fault_stays_quiet_while_a_new_fault_class_is_answered() {
    let clock = clock();
    let mut hysteresis = hysteresis();
    let mut fault_a_actions = 0;
    let mut fault_b_actions = 0;
    let mut fault_b_first_action = None;

    for tick in 0..10 {
        clock.set(Instant::from_duration(Duration::from_secs(tick)));
        if !hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:a") {
            fault_a_actions += 1;
            hysteresis.record_action(&clock, SUBJECT, "fault:a");
        }
        // fault:b appears at tick 5 and must be answered once, at the tick it appears.
        if tick >= 5 && !hysteresis.is_action_suppressed_by_hysteresis(&clock, SUBJECT, "fault:b") {
            fault_b_actions += 1;
            if fault_b_first_action.is_none() {
                fault_b_first_action = Some(tick);
            }
            hysteresis.record_action(&clock, SUBJECT, "fault:b");
        }
    }

    assert_eq!(
        fault_a_actions, 1,
        "the flapping fault was acted on more than once inside one cooldown"
    );
    assert_eq!(
        fault_b_actions, 1,
        "the new fault class was answered repeatedly inside its own cooldown"
    );
    assert_eq!(
        fault_b_first_action,
        Some(5),
        "the new fault class had to wait for the first one's cooldown"
    );
    assert_eq!(hysteresis.len(), 2, "one record per pair");
}
