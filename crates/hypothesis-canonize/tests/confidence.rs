//! Consensus confidence: the four pinned answers, the halfway points, and the case that separates
//! rounding the binary value from rounding the exact ratio.

use hypothesis_canonize::{calculate_confidence, render_probability};

// ported: tests/test_research.py::test_calculate_confidence
#[test]
fn confidence_is_laplace_smoothed() {
    // Laplace smoothing: (up + 1) / (up + down + 2).
    assert_eq!(calculate_confidence(0, 0), 0.5);
    assert_eq!(calculate_confidence(9, 1), 0.83); // 10 / 12 = 0.8333...
    assert_eq!(calculate_confidence(1, 9), 0.17); // 2 / 12 = 0.1666...
    assert_eq!(calculate_confidence(10, 0), 0.92); // 11 / 12 = 0.9166...
}

#[test]
fn a_half_rounds_to_the_even_digit() {
    // Gotcha 4: each of these ratios is exactly representable, so the second decimal place is a half
    // and the reference rounded it to the even digit rather than away from zero.
    assert_eq!(calculate_confidence(0, 6), 0.12); // 1 / 8 = 0.125 -> 0.12
    assert_eq!(calculate_confidence(2, 4), 0.38); // 3 / 8 = 0.375 -> 0.38
    assert_eq!(calculate_confidence(4, 2), 0.62); // 5 / 8 = 0.625 -> 0.62
    assert_eq!(calculate_confidence(6, 0), 0.88); // 7 / 8 = 0.875 -> 0.88
    assert_eq!(calculate_confidence(0, 14), 0.06); // 1 / 16 = 0.0625 -> 0.06
}

#[test]
fn the_binary_value_is_rounded_and_not_the_exact_ratio() {
    // Gotcha 4, the case that tells the two rules apart. The exact ratio is 2^51 / (2^54 - 1), which
    // is above one eighth, but it is exactly half a unit in the last place from 0.125, so the nearest
    // double is 0.125 and the reference rounded *that*: 0.12, not 0.13. An implementation that rounded
    // the exact ratio would answer 0.13 here and pass every other test in this file.
    let upvotes = (1_i64 << 51) - 1;
    let downvotes = (1_i64 << 54) - (1_i64 << 51) - 2;
    assert_eq!(calculate_confidence(upvotes, downvotes), 0.12);
    // The ratio really is above one eighth: eight times the numerator is one more than the
    // denominator.
    let numerator = u128::try_from(upvotes).unwrap() + 1;
    let denominator = u128::try_from(upvotes + downvotes).unwrap() + 2;
    assert!(numerator * 8 > denominator);
    assert_eq!(numerator * 8 - denominator, 1);
}

#[test]
fn the_whole_range_of_counts_answers_without_overflowing() {
    // Gotcha 5: the sums are formed in i128, so the widest counts this crate accepts do not wrap.
    assert_eq!(calculate_confidence(i64::MAX, i64::MAX), 0.5);
    assert_eq!(calculate_confidence(i64::MAX, 0), 1.0);
    assert_eq!(calculate_confidence(0, i64::MAX), 0.0);
    assert_eq!(calculate_confidence(0, 1000), 0.0);
}

#[test]
fn a_negative_count_is_treated_as_no_vote() {
    // Gotcha 5: a negative count is not a number of votes. The formula reads it as zero; the metrics
    // still report what was supplied.
    assert_eq!(
        calculate_confidence(-5, 0),
        calculate_confidence(0, 0),
        "a negative upvote count is no upvote"
    );
    assert_eq!(
        calculate_confidence(9, -1),
        calculate_confidence(9, 0),
        "a negative downvote count is no downvote"
    );
    assert_eq!(calculate_confidence(i64::MIN, i64::MIN), 0.5);
}

#[test]
fn a_probability_renders_the_way_the_reference_printed_it() {
    // The reference's f-string printed `0.5`, `0.83`, `1.0` and `0.0`; Rust's Display prints `1`
    // for one and `0` for zero, so the renderer keeps the decimal point.
    assert_eq!(render_probability(0.5), "0.5");
    assert_eq!(render_probability(0.83), "0.83");
    assert_eq!(render_probability(0.88), "0.88");
    assert_eq!(render_probability(0.0), "0.0");
    assert_eq!(render_probability(1.0), "1.0");
    assert_eq!(render_probability(0.9166), "0.9166");
}
