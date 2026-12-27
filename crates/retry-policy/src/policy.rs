//! The policy value, the delay it produces, and the decision it answers with.
//!
//! A [`RetryPolicy`] holds three validated numbers: a base delay, a cap and an attempt budget. It
//! answers two questions: whether a failed [`Attempt`] is worth repeating
//! ([`RetryPolicy::should_retry`]) and how long to wait before the next attempt
//! ([`RetryPolicy::delay_for`]). [`RetryPolicy::decide`] answers both at once.

use std::cmp::Ordering;
use std::fmt;

use crate::attempt::Attempt;
use crate::error::Refusal;
use crate::retry_after::RetryAfter;

/// Why a failed attempt was not repeated.
///
/// The reasons are checked in this order, which is the reference's order: the attempt budget, then
/// whether the outcome is transient, then whether the method may be repeated. An attempt that is
/// out of budget and also not transient reads as [`AttemptsExhausted`](Self::AttemptsExhausted),
/// because the budget is the first thing the caller can do nothing about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StopReason {
    /// The attempt number reached the budget; the next attempt would be attempt `max_attempts + 1`.
    AttemptsExhausted,
    /// Neither the status nor the error family is probably transient, so this is a verdict.
    NotTransient,
    /// The method is not idempotent by definition and the caller did not declare it safe to repeat.
    NotIdempotent,
}

impl fmt::Display for StopReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AttemptsExhausted => f.write_str("the attempt budget is spent"),
            Self::NotTransient => f.write_str("the outcome is not probably transient"),
            Self::NotIdempotent => f.write_str("repeating this method is not declared safe"),
        }
    }
}

/// What to do after a failed attempt.
///
/// The delay is present exactly when the answer is to repeat: a [`Decision`] cannot say `Retry`
/// without saying how long to wait, and cannot say `Stop` while carrying a delay nobody reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Repeat, after this delay.
    Retry {
        /// The delay before the next attempt, already capped.
        after: Delay,
    },
    /// Do not repeat, for this reason.
    Stop {
        /// Why the attempt is not worth repeating.
        reason: StopReason,
    },
}

impl Decision {
    /// Whether this decision repeats the attempt.
    #[must_use]
    pub const fn is_retry(&self) -> bool {
        matches!(self, Self::Retry { .. })
    }

    /// The delay to wait, when this decision repeats the attempt.
    #[must_use]
    pub const fn after(&self) -> Option<Delay> {
        match self {
            Self::Retry { after } => Some(*after),
            Self::Stop { .. } => None,
        }
    }

    /// Why the attempt is not repeated, when this decision stops.
    #[must_use]
    pub const fn reason(&self) -> Option<StopReason> {
        match self {
            Self::Retry { .. } => None,
            Self::Stop { reason } => Some(*reason),
        }
    }
}

/// A number of seconds this crate will act on: finite and not negative.
///
/// The only way to hold one is to have produced it here, so no caller can put a `NaN`, an infinity
/// or a negative number where a delay is expected. Ordering and equality are by
/// [`f64::total_cmp`], which is a total order over every value this type admits.
#[derive(Debug, Clone, Copy)]
pub struct Delay(f64);

impl Delay {
    /// Zero seconds.
    pub const ZERO: Self = Self(0.0);

    /// Half a second, the default base delay.
    const HALF_SECOND: Self = Self(0.5);

    /// Thirty seconds, the default cap.
    const THIRTY_SECONDS: Self = Self(30.0);

    /// A delay whose producer has already established finiteness and a non-negative value.
    ///
    /// Crate-internal. Every caller is a path that checked the number: a parsed header saturated to
    /// a finite value, a product of two finite non-negative numbers, or a table constant.
    pub(crate) const fn from_checked(value: f64) -> Self {
        Self(value)
    }

    /// The delay in seconds.
    #[must_use]
    pub const fn as_secs_f64(self) -> f64 {
        self.0
    }

    /// The checked constructor: finite first, then non-negative.
    fn checked(value: f64) -> Result<Self, DelayFault> {
        if !value.is_finite() {
            return Err(DelayFault::NotFinite);
        }
        if value < 0.0 {
            return Err(DelayFault::Negative);
        }
        Ok(Self(value))
    }

    /// The smaller of `value` and `cap`.
    ///
    /// Both are finite and non-negative by the time this is called, so the answer is too. Written
    /// as a comparison rather than `f64::min` so the type's invariant does not rest on `min`'s
    /// `NaN` behaviour.
    fn at_most(value: f64, cap: Self) -> Self {
        if value < cap.0 { Self(value) } else { cap }
    }
}

impl PartialEq for Delay {
    fn eq(&self, other: &Self) -> bool {
        self.0.total_cmp(&other.0).is_eq()
    }
}

impl Eq for Delay {}

impl PartialOrd for Delay {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Delay {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// Why a candidate delay value was refused. Internal: the policy turns it into the refusal that
/// names the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DelayFault {
    /// The value is `NaN` or infinite.
    NotFinite,
    /// The value is below zero.
    Negative,
}

/// A jitter fraction in the unit interval, supplied by the caller.
///
/// The reference drew its own sample with an injected callable and trusted whatever came back: a
/// negative draw became a negative delay and a `NaN` draw became a `NaN` delay. Here the sample is
/// a value that can only exist inside `[0, 1]`, so the delay it scales is never negative and never
/// non-finite. The randomness stays with the caller: drawing the sample is the only part of full
/// jitter this crate does not do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JitterSample(f64);

impl JitterSample {
    /// No jitter: the delay is zero.
    pub const ZERO: Self = Self(0.0);

    /// Full jitter: the delay is the whole cap. This is the identity jitter the reference's tests
    /// injected, and it is what an audit replay uses to reproduce a policy's cap.
    pub const FULL: Self = Self(1.0);

    /// A sample of `value`, which must be finite and inside `[0, 1]`.
    ///
    /// # Errors
    ///
    /// [`Refusal::JitterSampleNotFinite`] for `NaN` and the infinities,
    /// [`Refusal::JitterSampleBelowZero`] below zero, [`Refusal::JitterSampleAboveOne`] above one.
    pub fn new(value: f64) -> Result<Self, Refusal> {
        if !value.is_finite() {
            return Err(Refusal::JitterSampleNotFinite);
        }
        if value < 0.0 {
            return Err(Refusal::JitterSampleBelowZero);
        }
        if value > 1.0 {
            return Err(Refusal::JitterSampleAboveOne);
        }
        Ok(Self(value))
    }

    /// The fraction, in `[0, 1]`.
    #[must_use]
    pub const fn value(self) -> f64 {
        self.0
    }
}

/// Exponential backoff with full jitter, bounded by the server's Retry-After and by a cap.
///
/// The defaults are the reference's: a base of 0.5 seconds, a cap of 30 seconds and four attempts.
/// Both delays may be zero, which means "repeat immediately"; neither may be negative or
/// non-finite, and the attempt budget may not be below one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    base_delay: Delay,
    max_delay: Delay,
    max_attempts: u32,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            base_delay: Delay::HALF_SECOND,
            max_delay: Delay::THIRTY_SECONDS,
            max_attempts: 4,
        }
    }
}

impl RetryPolicy {
    /// A policy with the given base delay and cap, in seconds, and the given attempt budget.
    ///
    /// # Errors
    ///
    /// The fields are checked in a fixed order: [`Refusal::BaseDelayNotFinite`],
    /// [`Refusal::BaseDelayNegative`], [`Refusal::MaxDelayNotFinite`],
    /// [`Refusal::MaxDelayNegative`], [`Refusal::MaxAttemptsBelowOne`].
    pub fn new(base_delay: f64, max_delay: f64, max_attempts: u32) -> Result<Self, Refusal> {
        let base_delay = Delay::checked(base_delay).map_err(|fault| match fault {
            DelayFault::NotFinite => Refusal::BaseDelayNotFinite,
            DelayFault::Negative => Refusal::BaseDelayNegative,
        })?;
        let max_delay = Delay::checked(max_delay).map_err(|fault| match fault {
            DelayFault::NotFinite => Refusal::MaxDelayNotFinite,
            DelayFault::Negative => Refusal::MaxDelayNegative,
        })?;
        if max_attempts < 1 {
            return Err(Refusal::MaxAttemptsBelowOne);
        }
        Ok(Self {
            base_delay,
            max_delay,
            max_attempts,
        })
    }

    /// The same policy with a different attempt budget.
    ///
    /// # Errors
    ///
    /// [`Refusal::MaxAttemptsBelowOne`] when `max_attempts` is 0.
    pub fn with_max_attempts(self, max_attempts: u32) -> Result<Self, Refusal> {
        if max_attempts < 1 {
            return Err(Refusal::MaxAttemptsBelowOne);
        }
        Ok(self.with_validated_max_attempts(max_attempts))
    }

    /// The same policy with a budget the caller has already established is at least one.
    ///
    /// Crate-internal: used by class resolution, where the budget is the minimum of two values
    /// that are each at least one.
    pub(crate) const fn with_validated_max_attempts(self, max_attempts: u32) -> Self {
        Self {
            max_attempts,
            ..self
        }
    }

    /// The base delay: the wait before attempt 2.
    #[must_use]
    pub const fn base_delay(&self) -> Delay {
        self.base_delay
    }

    /// The cap on any single delay, including one derived from Retry-After.
    #[must_use]
    pub const fn max_delay(&self) -> Delay {
        self.max_delay
    }

    /// The attempt budget. Attempt `max_attempts` is the last one that is made, so it is also the
    /// last one that is not repeated.
    #[must_use]
    pub const fn max_attempts(&self) -> u32 {
        self.max_attempts
    }

    /// Whether this failed attempt is worth repeating.
    ///
    /// This is the reference's question, answered the same way: an attempt at or past the budget is
    /// not repeated, an outcome that is not transient is not repeated, and a method that is neither
    /// idempotent by definition nor declared safe by the caller is not repeated.
    #[must_use]
    pub fn should_retry(&self, attempt: &Attempt<'_>) -> bool {
        self.stop_reason(attempt).is_none()
    }

    /// The reason this attempt would not be repeated, or `None` when it would be.
    fn stop_reason(&self, attempt: &Attempt<'_>) -> Option<StopReason> {
        if attempt.number() >= self.max_attempts {
            return Some(StopReason::AttemptsExhausted);
        }
        if !attempt.is_transient() {
            return Some(StopReason::NotTransient);
        }
        if !attempt.method().is_idempotent() && !attempt.is_declared_idempotent() {
            return Some(StopReason::NotIdempotent);
        }
        None
    }

    /// The full decision: repeat after a delay, or stop for a reason.
    ///
    /// The delay is computed only when the answer is to repeat, so a stopped attempt does not
    /// consult the jitter sample at all.
    ///
    /// # Errors
    ///
    /// None in practice: [`Attempt`] refuses attempt 0 at construction, so the delay it asks for is
    /// always a 1-based one. The `Result` propagates [`RetryPolicy::delay_for`]'s check rather than
    /// duplicating it, so a caller that holds an `Attempt` can treat the answer as infallible and a
    /// caller that built one from a raw number has already been told.
    pub fn decide(
        &self,
        attempt: &Attempt<'_>,
        retry_after: Option<RetryAfter>,
        sample: JitterSample,
    ) -> Result<Decision, Refusal> {
        if let Some(reason) = self.stop_reason(attempt) {
            return Ok(Decision::Stop { reason });
        }
        let after = self.delay_for(attempt.number(), retry_after, sample)?;
        Ok(Decision::Retry { after })
    }

    /// Seconds to wait before `attempt`, 1-based; attempt 1 has already failed.
    ///
    /// A Retry-After wins when the server sent one and it is a positive number of seconds: the
    /// server knows better than the exponent does. It is still capped, because a mistaken or
    /// hostile `Retry-After: 86400` must not park the caller for a day. A Retry-After of zero is
    /// not a wait, so it falls through to the backoff exactly as the reference's `> 0` gate did.
    ///
    /// Without one, the delay is `sample * min(cap, base * 2 ** (attempt - 1))`: exponential with
    /// full jitter, capped. The exponent is computed by doubling with a saturation check, so an
    /// attempt number too large to raise stops at the cap instead of overflowing. The product of a
    /// sample in `[0, 1]` and a finite cap is finite, and it is clamped to the cap, so every delay
    /// this function returns is finite and inside `[0, max_delay]`.
    ///
    /// # Errors
    ///
    /// [`Refusal::AttemptNotOneBased`] when `attempt` is 0.
    pub fn delay_for(
        &self,
        attempt: u32,
        retry_after: Option<RetryAfter>,
        sample: JitterSample,
    ) -> Result<Delay, Refusal> {
        if attempt == 0 {
            return Err(Refusal::AttemptNotOneBased { attempt });
        }
        if let Some(server) = retry_after {
            let secs = server.as_secs_f64();
            if secs > 0.0 {
                return Ok(Delay::at_most(secs, self.max_delay));
            }
        }
        let cap = self.cap_for(attempt);
        Ok(Delay::at_most(sample.value() * cap, self.max_delay))
    }

    /// `base * 2 ** (attempt - 1)`, saturated at the largest finite `f64`.
    ///
    /// Doubling rather than `2f64.powi` because the exponent is a `u32` and a cast to `i32` would
    /// wrap it. The loop stops as soon as doubling again could overflow, so it runs at most about
    /// two thousand iterations however large the attempt number is, and a base of zero returns
    /// without looping at all.
    fn cap_for(&self, attempt: u32) -> f64 {
        let base = self.base_delay.as_secs_f64();
        if base == 0.0 {
            return 0.0;
        }
        let mut cap = base;
        let mut doublings = attempt.saturating_sub(1);
        while doublings > 0 {
            if cap >= f64::MAX / 2.0 {
                return f64::MAX;
            }
            cap *= 2.0;
            doublings -= 1;
        }
        cap
    }
}
