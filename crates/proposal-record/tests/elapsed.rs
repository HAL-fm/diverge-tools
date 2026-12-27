//! The rounding vectors: `round(x, 2)` measured on the reference, which is half-to-even on the
//! binary value (`process`, line 131), and the refusals around it.

mod support;

use proposal_record::{Code, Elapsed};

/// `(seconds, hundredths)` -- every row measured with Python's `round(seconds, 2)` first.
const VECTORS: [(f64, i64); 10] = [
    (0.125, 12),  // exactly representable, ties to even
    (0.135, 14),  // slightly above 0.135, rounds up
    (2.675, 267), // slightly below 2.675, rounds down
    (1.005, 100), // slightly below 1.005, rounds down
    (0.0, 0),     // zero
    (2.0, 200),   // a whole number of seconds
    (0.005, 1),   // above the tie, rounds up
    (0.015, 1),   // below the tie, rounds down
    (0.375, 38),  // a tie that rounds to even: 37.5 -> 38
    (0.625, 62),  // a tie that rounds to even: 62.5 -> 62
];

#[test]
fn every_measured_rounding_vector_reproduces() {
    for (seconds, hundredths) in VECTORS {
        let elapsed = Elapsed::from_seconds(seconds).expect("a non-negative finite duration");
        assert_eq!(
            elapsed.hundredths(),
            hundredths,
            "{seconds:?} rounded to {hundredths} hundredths"
        );
    }
}

#[test]
fn the_decimal_form_has_a_fixed_scale_of_two_places() {
    assert_eq!(
        Elapsed::from_seconds(0.125).expect("valid").as_decimal(),
        "0.12"
    );
    assert_eq!(
        Elapsed::from_seconds(2.675).expect("valid").as_decimal(),
        "2.67"
    );
    assert_eq!(Elapsed::zero().as_decimal(), "0.00");
    assert_eq!(
        Elapsed::from_seconds(2.0).expect("valid").as_decimal(),
        "2.00"
    );
    assert_eq!(
        Elapsed::from_seconds(123.456).expect("valid").as_decimal(),
        "123.46"
    );
}

#[test]
fn a_negative_duration_is_refused() {
    let refusal = Elapsed::from_seconds(-0.5).expect_err("a negative duration");
    assert_eq!(refusal.code(), Code::ElapsedNegative);
    assert_eq!(refusal.code().as_str(), "elapsed_negative");
}

#[test]
fn a_non_finite_duration_is_refused() {
    for seconds in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let refusal = Elapsed::from_seconds(seconds).expect_err("a non-finite duration");
        assert_eq!(refusal.code(), Code::ElapsedNotFinite);
    }
}

#[test]
fn a_duration_beyond_the_bound_is_refused() {
    let refusal = Elapsed::from_seconds(1_000_000.5).expect_err("a duration over the bound");
    assert_eq!(refusal.code(), Code::ElapsedOutOfRange);
    assert!(Elapsed::from_seconds(999_999.999).is_ok());
}

#[test]
fn the_smallest_subnormal_rounds_to_zero() {
    let elapsed = Elapsed::from_seconds(f64::MIN_POSITIVE / 2.0).expect("a positive duration");
    assert_eq!(elapsed.hundredths(), 0);
    assert_eq!(elapsed.as_decimal(), "0.00");
}

#[test]
fn no_sub_hundredth_value_ever_rounds_to_a_wrong_hundredth() {
    // Every hundredth, through the float spelling a caller would measure, comes back exactly.
    for hundredths in 0..=10_000_i64 {
        let seconds = f64::from(i32::try_from(hundredths).expect("small")) / 100.0;
        let elapsed = Elapsed::from_seconds(seconds).expect("a non-negative duration");
        assert_eq!(
            elapsed.hundredths(),
            hundredths,
            "{hundredths} hundredths as {seconds:?}"
        );
    }
}
