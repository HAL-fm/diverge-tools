//! Consensus confidence: Laplace smoothing, and the reference's rounding reproduced exactly.
//!
//! # The formula
//!
//! `(upvotes + 1) / (upvotes + downvotes + 2)`, rounded to two decimals. One vote for each outcome
//! is added before the division, so an item nobody has voted on sits at `0.5` rather than at an
//! undefined ratio.
//!
//! # Rounding is the reference's, which is not the textbook's
//!
//! Two things the reference's `round(value, 2)` does that a plain `(value * 100).round() / 100` does
//! not:
//!
//! 1. **A half rounds to the even digit**, not away from zero. `0.125` becomes `0.12` and `0.375`
//!    becomes `0.38`.
//! 2. **It rounds the binary value, not the decimal one it prints.** The ratio is a division of two
//!    integers, so it is first rounded to the nearest double, and *that* double is rounded to two
//!    decimals. When the exact ratio sits just above a half but the nearest double is exactly the
//!    half, the result rounds down. The pinned case: `up = 2^51 - 1` and `down = 2^54 - 2^51 - 2`
//!    give the exact ratio `2^51 / (2^54 - 1)`, which is above `1/8`, while the nearest double is
//!    exactly `0.125` - so the answer is `0.12`, not `0.13`. A test asserts that number, and a
//!    second implementation that rounds the exact ratio would fail it.
//!
//! [`calculate_confidence`] therefore does both steps in integer arithmetic: the ratio is rounded to
//! the nearest double with ties-to-even, and that double's exact binary value is rounded to a whole
//! number of hundredths with ties-to-even. There is no floating-point step before the final division
//! by 100, which is itself correctly rounded, so the returned double is the one the reference
//! produced - bit for bit, as `tests/vectors/reference.json` records.
//!
//! # Counts that are not counts
//!
//! A count is a whole number of votes. A negative one is not a number of votes, so it is treated as
//! zero inside the formula rather than refused: one malformed count should not make a whole
//! deliberation impossible to record, and the metrics block still reports the value the caller
//! supplied so the discrepancy is visible rather than hidden. The sums are formed in `i128`, so no
//! pair of `i64` counts can overflow, and the scaling inside the rounding is bounded by the range
//! the counts can reach.
//!
//! # The one place a double can differ from arbitrary-precision division
//!
//! The reference divided Python integers, which are arbitrary-precision, so its ratio was the
//! correctly rounded double of the exact rational for any counts at all. This crate's ratio is the
//! correctly rounded double of the exact rational too, up to the point where the two integer sums
//! exceed `2^65`: the sums are `i64` counts widened to `i128`, and the rounding step shifts a
//! numerator of at most `2^117`, which is exact. No double is formed until the final division, so
//! the two agree for every pair of `i64` counts, which is the widest input the crate accepts.

/// Laplace-smoothed consensus confidence, rounded to two decimals.
///
/// See the module documentation for the rounding rule and the treatment of negative counts.
#[must_use]
pub fn calculate_confidence(upvotes: i64, downvotes: i64) -> f64 {
    let up = u128::try_from(upvotes.max(0)).unwrap_or(0);
    let down = u128::try_from(downvotes.max(0)).unwrap_or(0);
    let numerator = up + 1;
    let denominator = up + down + 2;
    let ratio = nearest_double(numerator, denominator);
    let hundredths = round_to_hundredths(ratio);
    f64::from(hundredths) / 100.0
}

/// `numerator / denominator` as the nearest double, ties to even, for `0 <= numerator <= denominator`.
///
/// The quotient is computed to 53 significant bits with the remainder kept, so the rounding decision
/// is exact rather than a second floating-point guess.
fn nearest_double(numerator: u128, denominator: u128) -> f64 {
    debug_assert!(denominator > 0);
    debug_assert!(numerator <= denominator);
    if numerator == 0 {
        return 0.0;
    }
    if numerator == denominator {
        return 1.0;
    }
    // Shift the numerator until the ratio is in [1, 2), remembering how far it moved.
    let mut shifted = numerator;
    let mut exponent = 0_i32;
    while shifted < denominator {
        shifted <<= 1;
        exponent -= 1;
    }
    // 53 significant bits, plus the remainder that decides the rounding.
    let scaled = shifted << 52;
    let mut quotient = scaled / denominator;
    let remainder = scaled % denominator;
    let twice = remainder * 2;
    if twice > denominator || (twice == denominator && quotient & 1 == 1) {
        quotient += 1;
    }
    let mut mantissa = quotient;
    let mut scale = exponent - 52;
    if quotient == 1 << 53 {
        mantissa = 1 << 52;
        scale += 1;
    }
    // `scale` is between -116 and -52 here: the counts are `i64`, so a denominator is at most 2^64
    // and a numerator at least 1, and every power of two in that range is a normal double.
    debug_assert!((-117..=-52).contains(&scale));
    let power = f64::from_bits(((scale + 1023) as u64) << 52);
    (mantissa as f64) * power
}

/// Round a double in `0.0..=1.0` to a whole number of hundredths, ties to even.
///
/// The double's exact value is `mantissa * 2^exponent`; multiplying by 100 is exact in integers, and
/// the comparison against half a unit decides the rounding without forming a float.
fn round_to_hundredths(value: f64) -> u32 {
    debug_assert!(value.is_finite());
    debug_assert!((0.0..=1.0).contains(&value));
    let bits = value.to_bits();
    let exponent_field = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1_u64 << 52) - 1);
    let (mantissa, power) = if exponent_field == 0 {
        (u128::from(fraction), -1074_i32)
    } else {
        (
            u128::from(fraction) | (1_u128 << 52),
            exponent_field - 1023 - 52,
        )
    };
    let scaled = mantissa * 100;
    if power >= 0 {
        let shift = power as u32;
        let integer = if shift >= 128 {
            u128::MAX
        } else {
            scaled.checked_shl(shift).unwrap_or(u128::MAX)
        };
        return u32::try_from(integer.min(100)).unwrap_or(100);
    }
    let shift = (-power) as u32;
    if shift >= 128 {
        // The value is below one hundredth by far more than half of one.
        return 0;
    }
    let whole = scaled >> shift;
    let remainder = scaled & ((1_u128 << shift) - 1);
    let half = 1_u128 << (shift - 1);
    let rounded = if remainder > half || (remainder == half && whole & 1 == 1) {
        whole + 1
    } else {
        whole
    };
    u32::try_from(rounded.min(100)).unwrap_or(100)
}

/// Render a probability the way the reference's float formatting did.
///
/// A value that is a whole number keeps a decimal point (`1.0`, not `1`), which is the one place
/// Rust's and the reference's formatting of a probability disagree. A value below `1e-4` is printed
/// in decimal here and in exponent notation there; no value this crate produces reaches that range,
/// because [`calculate_confidence`] rounds to hundredths, and a caller-supplied confidence that
/// small is outside what a document about a settled consensus means.
#[must_use]
pub fn render_probability(value: f64) -> String {
    let mut text = format!("{value}");
    if !text.contains('.') && !text.contains('e') && !text.contains("inf") && !text.contains("NaN")
    {
        text.push_str(".0");
    }
    text
}
