//! The clock seam: an instant is a value, and the shipped test clock is the only time source.
//!
//! Every test in this crate that has a notion of "later" moves a [`TestClock`] to the instant it
//! means. There is no wall clock anywhere in the crate to make one of them flake, which is why
//! these four cases are enough to characterise the seam.

use std::time::Duration;

use decision_cache_hysteresis::{Clock, Instant, TestClock};

#[test]
fn an_instant_holds_the_time_since_the_origin() {
    let instant = Instant::from_duration(Duration::from_millis(1_500));
    assert_eq!(instant.since_origin(), Duration::from_millis(1_500));
    assert_eq!(Instant::ZERO.since_origin(), Duration::ZERO);
    assert!(Instant::ZERO < instant);
}

#[test]
fn the_test_clock_reads_the_instant_it_was_built_with() {
    let clock = TestClock::from_duration(Duration::from_secs(42));
    assert_eq!(clock.now(), Instant::from_duration(Duration::from_secs(42)));
    assert_eq!(TestClock::default().now(), Instant::ZERO);
    assert_eq!(TestClock::new(Instant::ZERO).now(), Instant::ZERO);
}

#[test]
fn advancing_the_test_clock_moves_it_forward_by_exactly_the_step() {
    let clock = TestClock::from_duration(Duration::from_secs(10));
    clock.advance(Duration::from_nanos(1));
    assert_eq!(
        clock.now(),
        Instant::from_duration(Duration::from_nanos(10_000_000_001))
    );
}

#[test]
fn the_test_clock_can_be_set_backwards() {
    let clock = TestClock::from_duration(Duration::from_secs(10));
    clock.set(Instant::from_duration(Duration::from_secs(3)));
    assert_eq!(clock.now(), Instant::from_duration(Duration::from_secs(3)));
}

#[test]
fn a_clock_that_would_overflow_stops_at_the_largest_representable_instant() {
    let clock = TestClock::from_duration(Duration::MAX);
    clock.advance(Duration::from_secs(1));
    assert_eq!(clock.now(), Instant::from_duration(Duration::MAX));
}
