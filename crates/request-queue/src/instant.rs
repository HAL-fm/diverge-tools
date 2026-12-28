//! Instants, as data.
//!
//! There is no clock in this crate. Every instant arrives from the caller: the instant a queue is
//! listed at, the instant an answer is given at, the instant a send is attempted at, and the
//! instants already in the send log. A decision can therefore be replayed at the instant it was
//! recorded, and no test can flake on a second boundary.

use std::fmt;

use crate::refusal::Refusal;

/// How many nanoseconds one second holds.
pub const NANOS_PER_SECOND: u32 = 1_000_000_000;

/// The same second, as the wide integer the rate window computes in.
pub(crate) const NANOS_PER_SECOND_WIDE: i128 = 1_000_000_000;

/// An instant, in seconds and nanoseconds since the Unix epoch.
///
/// The two fields are kept normalised: `nanos` is always below one second, so the derived ordering
/// is chronological before the epoch as well as after it.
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
    /// A sub-second part of a second or more is carried into the seconds. The carry is checked: an
    /// instant that does not fit the representable range is refused rather than wrapped.
    pub fn from_parts(secs: i64, nanos: u32) -> Result<Self, Refusal> {
        let carry = i64::from(nanos / NANOS_PER_SECOND);
        let secs = secs.checked_add(carry).ok_or(Refusal::InstantOutOfRange)?;
        Ok(Self {
            secs,
            nanos: nanos % NANOS_PER_SECOND,
        })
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

    /// The instant as one wide integer of nanoseconds since the epoch.
    ///
    /// The widening conversions are exact for every representable instant, and the arithmetic the
    /// rate window does on the result cannot overflow the wide type.
    pub(crate) fn as_nanos_wide(self) -> i128 {
        i128::from(self.secs) * NANOS_PER_SECOND_WIDE + i128::from(self.nanos)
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
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}.{:09}s after the epoch",
            self.secs, self.nanos
        )
    }
}
