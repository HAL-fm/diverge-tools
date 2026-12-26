//! Instants, as data.
//!
//! There is no clock in this crate. An [`Instant`] is supplied by the caller: the instant a
//! measurement was observed at, and the instant a report is judged at. Freshness is the comparison
//! of the two, so a decision can be replayed at the instant it was recorded and no test can flake on
//! a second boundary.

use std::fmt;

/// How many nanoseconds one second holds.
pub const NANOS_PER_SECOND: u32 = 1_000_000_000;

/// An instant, in seconds and nanoseconds since the Unix epoch.
///
/// The two fields are kept normalised: `nanos` is always below one second, so the derived ordering
/// is chronological for instants before the epoch as well as after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant {
    secs: i64,
    nanos: u32,
}

impl Instant {
    /// The Unix epoch.
    pub const EPOCH: Self = Self { secs: 0, nanos: 0 };

    /// An instant at whole seconds since the Unix epoch.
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
        let carry = (nanos / NANOS_PER_SECOND) as i64;
        Self {
            secs: secs.saturating_add(carry),
            nanos: nanos % NANOS_PER_SECOND,
        }
    }

    /// Whole seconds since the Unix epoch.
    #[must_use]
    pub const fn secs(self) -> i64 {
        self.secs
    }

    /// The sub-second part, below one second.
    #[must_use]
    pub const fn nanos(self) -> u32 {
        self.nanos
    }

    /// This instant moved by `delta` seconds, saturating at the ends of the range.
    #[must_use]
    pub const fn plus_secs(self, delta: i64) -> Self {
        Self {
            secs: self.secs.saturating_add(delta),
            nanos: self.nanos,
        }
    }

    /// Whether this instant is at or after `other`.
    #[must_use]
    pub const fn is_at_or_after(self, other: Self) -> bool {
        self.secs > other.secs || (self.secs == other.secs && self.nanos >= other.nanos)
    }

    /// Whether this instant is strictly before `other`.
    #[must_use]
    pub const fn is_before(self, other: Self) -> bool {
        !self.is_at_or_after(other)
    }
}

impl fmt::Display for Instant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{:09}s after the epoch", self.secs, self.nanos)
    }
}
