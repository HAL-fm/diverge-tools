//! Instants, passed in by the caller.
//!
//! Nothing in this crate reads a clock. An [`Instant`] is a whole number of seconds since the Unix
//! epoch, and the caller supplies the one that applies: the test suite pins it, a replay uses the
//! instant it was recorded at, and a live deployment reads its own clock at the edge. That is what lets
//! a commission expiry be a decision a reviewer can reproduce instead of a race against the second
//! boundary.
//!
//! Whole seconds are deliberate. The source compared timestamps parsed from text, and a sub-second
//! difference between two clocks turned an expiry that was meant to be "now" into a miss. An expiry is
//! an administrative bound, not a schedule, so a second of granularity is enough and it makes the
//! comparison exact.

use std::fmt;

/// An instant, in whole seconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Instant(i64);

impl Instant {
    /// The instant at the Unix epoch.
    pub const EPOCH: Self = Self(0);

    /// An instant from whole seconds since the Unix epoch.
    ///
    /// Negative values are instants before the epoch and are not refused: a signed number is how a
    /// comparison stays total, and a deployment with a wildly wrong clock is a clock problem, not a
    /// reason to refuse an authority decision.
    #[must_use]
    pub const fn from_seconds(seconds: i64) -> Self {
        Self(seconds)
    }

    /// Whole seconds since the Unix epoch.
    #[must_use]
    pub const fn seconds(self) -> i64 {
        self.0
    }

    /// Whether this instant is at or after `other`.
    ///
    /// Used for expiry, where the bound is inclusive: a commission expiring exactly at the instant of
    /// the request is still unexpired, which is the source's comparison kept.
    #[must_use]
    pub const fn at_or_after(self, other: Self) -> bool {
        self.0 >= other.0
    }
}

impl From<i64> for Instant {
    fn from(seconds: i64) -> Self {
        Self(seconds)
    }
}

impl fmt::Display for Instant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}
