//! Instants and spans, as data.
//!
//! There is no clock in this crate. Every call that needs the time takes an [`Instant`] from the
//! caller: the instant a session was started, the instant a heartbeat landed, the instant a sweep
//! ran. Freshness is the comparison of two of them, so a lifecycle can be replayed at the instants
//! it was recorded with, and no test can flake on a millisecond boundary.
//!
//! Arithmetic between instants is done in `i128` nanoseconds. The wider type is the point: two
//! instants at opposite ends of the `i64` seconds range are about 5.8e29 nanoseconds apart, which
//! does not fit in an `i64` or a `u64`. Nothing in this module can overflow, so no caller-supplied
//! instant can make a sweep wrap into expiring a session that is not stale.

use std::fmt;

/// How many nanoseconds one second holds.
pub const NANOS_PER_SECOND: u32 = 1_000_000_000;

/// A point in time: whole seconds and a sub-second part since the Unix epoch.
///
/// The value is `secs + nanos / 1e9`, and `nanos` is always below one second, so the derived
/// ordering is chronological for instants before the epoch as well as after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Instant {
    secs: i64,
    nanos: u32,
}

impl Instant {
    /// The Unix epoch.
    pub const EPOCH: Self = Self { secs: 0, nanos: 0 };

    /// An instant at whole seconds since the epoch.
    #[must_use]
    pub const fn from_secs(secs: i64) -> Self {
        Self { secs, nanos: 0 }
    }

    /// An instant from whole seconds and a sub-second part.
    ///
    /// A sub-second part of a second or more is carried into the seconds rather than refused: the
    /// result is the same instant the caller asked for, in the one representation this type has.
    #[must_use]
    pub const fn from_parts(secs: i64, nanos: u32) -> Self {
        // `u32` to `i64` is a widening cast and loses nothing for any input.
        let carry = (nanos / NANOS_PER_SECOND) as i64;
        Self {
            secs: secs.saturating_add(carry),
            nanos: nanos % NANOS_PER_SECOND,
        }
    }

    /// Whole seconds since the epoch.
    #[must_use]
    pub const fn secs(self) -> i64 {
        self.secs
    }

    /// The sub-second part, below one second.
    #[must_use]
    pub const fn nanos(self) -> u32 {
        self.nanos
    }

    /// Nanoseconds from `earlier` to this instant, negative when this instant is the earlier one.
    ///
    /// Computed in `i128`, so no pair of instants this type can hold is out of range.
    #[must_use]
    pub fn nanos_since(self, earlier: Self) -> i128 {
        let later = i128::from(self.secs) * i128::from(NANOS_PER_SECOND) + i128::from(self.nanos);
        let prior =
            i128::from(earlier.secs) * i128::from(NANOS_PER_SECOND) + i128::from(earlier.nanos);
        later - prior
    }
}

impl fmt::Display for Instant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:09}s after the epoch", self.secs, self.nanos)
    }
}

/// How long a session may go without a heartbeat before a sweep expires it.
///
/// Nanoseconds, unsigned: a span is a length of time, and a negative one is not a length. A zero
/// span is representable and refused by the sweep, because "expire everything the moment it is
/// created" is a mistake far more often than it is an intention.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ttl {
    nanos: u64,
}

impl Ttl {
    /// The span the reference's watchdog substituted for a non-positive one (L260-262).
    ///
    /// This crate never substitutes it silently: a caller that wants the reference's behaviour asks
    /// for this value, and a sweep handed a zero span refuses instead of picking one. The
    /// reference's other default, a five second tick between sweeps (L263-265), is not here at all:
    /// the tick is the caller's.
    pub const DEFAULT: Self = Self::from_secs(30);

    /// A span of `nanos` nanoseconds.
    #[must_use]
    pub const fn from_nanos(nanos: u64) -> Self {
        Self { nanos }
    }

    /// A span of `secs` seconds, saturating at the top of the range.
    #[must_use]
    pub const fn from_secs(secs: u64) -> Self {
        Self {
            nanos: secs.saturating_mul(1_000_000_000),
        }
    }

    /// A span of `minutes` minutes, saturating at the top of the range.
    #[must_use]
    pub const fn from_minutes(minutes: u64) -> Self {
        Self::from_secs(minutes.saturating_mul(60))
    }

    /// The span in nanoseconds.
    #[must_use]
    pub const fn nanos(self) -> u64 {
        self.nanos
    }

    /// Whether the span is longer than no time at all.
    #[must_use]
    pub const fn is_positive(self) -> bool {
        self.nanos > 0
    }
}

impl fmt::Display for Ttl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}ns", self.nanos)
    }
}
