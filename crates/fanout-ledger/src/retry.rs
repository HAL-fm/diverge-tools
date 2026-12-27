//! A bounded attempt budget, a delay the caller computes, and a sleep that belongs to the caller.
//!
//! Nothing here reads a clock and nothing here waits. [`Delay`] is an amount of milliseconds, not an
//! instant; [`Backoff`] is a pure function from a failed attempt to a [`Delay`]; [`Sleeper`] is the
//! seam that would wait, and the caller implements it. A test can therefore run a policy whose delay
//! is an hour and finish immediately, which is the difference between a retry test that runs in CI
//! and one that does not.

use std::fmt;

use crate::{Markers, Refusal};

/// A wait, in milliseconds.
///
/// Not an instant and not a duration measured against anything: a number this crate can add, double
/// and hand to a caller's [`Sleeper`]. Saturating on every operation, so a policy cannot wrap into a
/// zero wait and turn a backoff into a tight loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Delay(u64);

impl Delay {
    /// No wait at all.
    pub const ZERO: Self = Self(0);

    /// A wait of `millis` milliseconds.
    #[must_use]
    pub const fn from_millis(millis: u64) -> Self {
        Self(millis)
    }

    /// A wait of `secs` seconds, saturating at the largest representable wait.
    #[must_use]
    pub const fn from_secs(secs: u64) -> Self {
        Self(secs.saturating_mul(1_000))
    }

    /// The wait in milliseconds.
    #[must_use]
    pub const fn millis(self) -> u64 {
        self.0
    }

    /// Twice this wait, saturating at the largest representable wait.
    #[must_use]
    pub const fn saturating_double(self) -> Self {
        Self(self.0.saturating_mul(2))
    }
}

impl fmt::Display for Delay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}ms", self.0)
    }
}

/// How long to wait before the next attempt, given the attempt that just failed.
///
/// The argument counts attempts, so the first failure is `1`. The crate asks exactly once per retry
/// and only when the retry will happen, so an implementation may be as expensive as it likes.
pub trait Backoff {
    /// The wait before the attempt after `failed_attempt`.
    fn delay(&self, failed_attempt: u32) -> Delay;
}

/// The reference's curve: the base wait, then twice that, then twice again.
///
/// `delay(1)` is the base, `delay(2)` is twice the base, and so on, saturating at the largest
/// representable wait rather than wrapping. [`DoublingBackoff::new`] takes the base from the caller
/// and supplies no default, because a wait this crate picked is a wait an operator never agreed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DoublingBackoff {
    base: Delay,
}

impl DoublingBackoff {
    /// A doubling curve with `base` as the wait before the second attempt.
    #[must_use]
    pub const fn new(base: Delay) -> Self {
        Self { base }
    }

    /// The base wait.
    #[must_use]
    pub const fn base(self) -> Delay {
        self.base
    }
}

impl Backoff for DoublingBackoff {
    fn delay(&self, failed_attempt: u32) -> Delay {
        // One failure has doubled nothing; attempt 0 never happens and is read as 1 so that the
        // answer is still defined rather than special-cased.
        let doublings = failed_attempt.saturating_sub(1);
        if doublings >= 64 {
            return Delay::from_millis(u64::MAX);
        }
        Delay::from_millis(self.base.millis().saturating_mul(1_u64 << doublings))
    }
}

/// The seam that waits.
///
/// The crate calls this and returns. An implementation that really waits owes the caller a real
/// timer and, therefore, a real clock; an implementation that records the delays owes nothing and is
/// what the tests here use. Either way the crate is the same, which is the point.
pub trait Sleeper {
    /// Wait for `delay`, or do whatever this implementation does instead.
    fn sleep(&mut self, delay: Delay);
}

/// How many attempts are permitted, and by what rule a failure earns another one.
///
/// The budget counts **attempts**, so three means at most three writes and two retries. The
/// reference calls the same number `max_retries` and counts the same way; the name here is the one
/// that matches the number, and the value is pinned against the reference's in `tests/vectors/`.
///
/// The [`Markers`] live here because they answer the same question the budget does: is this failure
/// worth another attempt. Classification is still available on its own - [`Markers::classify`] -
/// for a caller that wants to judge a failure without a policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetryPolicy<B> {
    max_attempts: u32,
    backoff: B,
    markers: Markers,
}

impl<B> RetryPolicy<B> {
    /// A policy of at most `max_attempts` attempts per target.
    ///
    /// # Errors
    ///
    /// [`Refusal::ZeroAttempts`] when `max_attempts` is zero: a fan-out with no attempt would write
    /// nothing and report every target abandoned without a write behind it, which is a refusal
    /// dressed as an outcome.
    pub fn new(max_attempts: u32, backoff: B, markers: Markers) -> Result<Self, Refusal> {
        if max_attempts == 0 {
            return Err(Refusal::ZeroAttempts);
        }
        Ok(Self {
            max_attempts,
            backoff,
            markers,
        })
    }

    /// The number of attempts permitted per target, at least one.
    #[must_use]
    pub const fn max_attempts(&self) -> u32 {
        self.max_attempts
    }

    /// The backoff curve.
    #[must_use]
    pub const fn backoff(&self) -> &B {
        &self.backoff
    }

    /// The failure vocabulary.
    #[must_use]
    pub const fn markers(&self) -> &Markers {
        &self.markers
    }
}

impl<B: Backoff> fmt::Display for RetryPolicy<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "at most {} attempts, waiting {} after the first failure, over {}",
            self.max_attempts,
            self.backoff.delay(1),
            self.markers
        )
    }
}
