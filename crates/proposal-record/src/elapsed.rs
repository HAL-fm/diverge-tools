//! The elapsed time of one model call, rounded to two decimals exactly.

use crate::refusal::{Code, Refusal};

/// The largest elapsed time this crate represents, in seconds.
///
/// A proposal is one model call; a day is already generous (86,400) and a thousand days is not a
/// measurement. The bound exists so the exact integer rounding below is total rather than
/// accidentally depending on the size of a `u128`.
pub const MAX_SECONDS: f64 = 1_000_000.0;

/// A duration in hundredths of a second.
///
/// The reference rounds with `round(elapsed, 2)` (`process`, line 131), which is Python's
/// round-half-to-even applied to the **binary** value: `0.125` is exactly representable and ties to
/// `0.12`, while `0.135`, `2.675` and `1.005` are all slightly off their decimal spelling and round
/// by what the float actually holds (`0.14`, `2.67`, `1.0`). Those four vectors are pinned in the
/// tests.
///
/// This crate reproduces that rule without a float multiplication, which is where a naive
/// `(x * 100.0).round()` disagrees: the mantissa and exponent of the `f64` are taken apart, the
/// exact rational `m * 2^e * 100` is formed in `u128`, and the quotient and remainder give the
/// rounding exactly -- half-to-even at the third decimal, on the binary value. Negative, non-finite
/// and out-of-range inputs are refused, so a duration here is always a non-negative exact number of
/// hundredths.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Elapsed {
    hundredths: i64,
}

impl Elapsed {
    /// Zero seconds.
    #[must_use]
    pub fn zero() -> Self {
        Self { hundredths: 0 }
    }

    /// Round a measured number of seconds to hundredths, half-to-even on the binary value.
    pub fn from_seconds(seconds: f64) -> Result<Self, Refusal> {
        if !seconds.is_finite() {
            return Err(Refusal::new(
                Code::ElapsedNotFinite,
                format!("{seconds:?} is not a finite number of seconds"),
            ));
        }
        if seconds < 0.0 {
            return Err(Refusal::new(
                Code::ElapsedNegative,
                format!("{seconds:?} is negative"),
            ));
        }
        if seconds > MAX_SECONDS {
            return Err(Refusal::new(
                Code::ElapsedOutOfRange,
                format!("{seconds:?} is larger than {MAX_SECONDS} seconds"),
            ));
        }
        let hundredths = round_hundredths(seconds).ok_or_else(|| {
            Refusal::new(
                Code::ElapsedOutOfRange,
                format!("{seconds:?} is larger than {MAX_SECONDS} seconds"),
            )
        })?;
        Ok(Self { hundredths })
    }

    /// The duration in hundredths of a second.
    #[must_use]
    pub fn hundredths(self) -> i64 {
        self.hundredths
    }

    /// The duration as decimal text with exactly two places, `S.hh`: `elapsed_s` is a fixed scale
    /// here, so the same duration always serialises to the same bytes and the same log line.
    ///
    /// The value is never negative: [`Elapsed::from_seconds`] refuses a negative duration, so no
    /// sign is written.
    #[must_use]
    pub fn as_decimal(self) -> String {
        let whole = self.hundredths / 100;
        let fraction = self.hundredths % 100;
        format!("{whole}.{fraction:02}")
    }
}

/// The exact number of hundredths in `seconds`, rounded half-to-even.
///
/// `seconds` is finite, non-negative and at most [`MAX_SECONDS`]; `None` means the exact result did
/// not fit, which cannot happen inside that bound.
fn round_hundredths(seconds: f64) -> Option<i64> {
    let bits = seconds.to_bits();
    let biased = i64::try_from((bits >> 52) & 0x7ff).ok()?;
    let mantissa = u128::from(bits & 0x000f_ffff_ffff_ffff);
    let (mantissa, exponent) = if biased == 0 {
        // Subnormal: no implicit leading one.
        (mantissa, -1074_i64)
    } else {
        (mantissa | (1_u128 << 52), biased.checked_sub(1075)?)
    };

    let scaled = mantissa.checked_mul(100)?;
    let hundredths = if exponent >= 0 {
        let shift = u32::try_from(exponent).ok()?;
        scaled.checked_shl(shift)?
    } else {
        let shift = u32::try_from(exponent.checked_neg()?).ok()?;
        if shift >= 128 {
            // The denominator is beyond a `u128`, so the quotient is zero and the remainder is
            // smaller than half of it by a wide margin: no tie, round down.
            0
        } else {
            let denominator = 1_u128 << shift;
            let quotient = scaled / denominator;
            let remainder = scaled % denominator;
            let twice = remainder.checked_mul(2)?;
            if twice > denominator || (twice == denominator && quotient % 2 == 1) {
                quotient.checked_add(1)?
            } else {
                quotient
            }
        }
    };
    i64::try_from(hundredths).ok()
}

impl Default for Elapsed {
    fn default() -> Self {
        Self::zero()
    }
}

impl std::fmt::Display for Elapsed {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.as_decimal())
    }
}
