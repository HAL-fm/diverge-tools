//! Freshness: how old a measurement may be before it stops being evidence.
//!
//! The window is declared per bridge, in the [`Declaration`](crate::Declaration), and the instant it
//! is judged against is supplied by the caller. There is no clock here: age is the difference between
//! two instants the caller handed over, never a subtraction from the system time.

use std::fmt;

use crate::Instant;

/// How long a measurement stays evidence.
///
/// The window is inclusive at its far end: a measurement exactly `secs` seconds old is fresh, and one
/// a nanosecond older is not. A zero window is legal and means "only a measurement at exactly the
/// instant supplied", which is a statement a caller is entitled to make; it is not a default and it
/// is not what an absent window means, because an absent window is not accepted anywhere in this
/// crate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Window {
    secs: u64,
}

impl Window {
    /// A window of whole seconds.
    #[must_use]
    pub const fn from_secs(secs: u64) -> Self {
        Self { secs }
    }

    /// The window in whole seconds.
    #[must_use]
    pub const fn secs(self) -> u64 {
        self.secs
    }

    /// Why a measurement observed at `observed` is not evidence at `now`, or [`None`] when it is.
    ///
    /// Two things make a measurement unfresh, and both are reported rather than rounded away:
    ///
    /// - [`Staleness::Older`]: it was observed more than the window ago, so it says nothing about
    ///   now.
    /// - [`Staleness::Ahead`]: it is dated after `now`. The crate does not assume the skew is small
    ///   and does not treat a future measurement as fresh; whoever wrote that instant and whoever is
    ///   judging it do not agree about the time, and until they do the measurement corroborates
    ///   nothing.
    #[must_use]
    pub fn staleness(self, observed: Instant, now: Instant) -> Option<Staleness> {
        if now.is_before(observed) {
            return Some(Staleness::Ahead {
                lead_secs: observed.secs().saturating_sub(now.secs()) as u64,
            });
        }
        if observed.plus_secs(window_delta(self.secs)).is_before(now) {
            return Some(Staleness::Older {
                age_secs: now.secs().saturating_sub(observed.secs()) as u64,
            });
        }
        None
    }

    /// Whether a measurement observed at `observed` is still evidence at `now`.
    #[must_use]
    pub fn is_fresh(self, observed: Instant, now: Instant) -> bool {
        self.staleness(observed, now).is_none()
    }
}

impl fmt::Display for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}s", self.secs)
    }
}

/// The window as a signed span, saturating rather than wrapping.
///
/// A window too large for an [`Instant`] offset means "as far in the future as this type reaches",
/// which is the only faithful reading of it: clamping it to a smaller number would expire
/// measurements the caller declared fresh.
fn window_delta(secs: u64) -> i64 {
    if secs > i64::MAX as u64 {
        i64::MAX
    } else {
        secs as i64
    }
}

/// Why a measurement is not evidence at the instant the caller supplied.
///
/// Whole seconds, truncated: the instant comparison itself is exact to the nanosecond, and these
/// numbers are for a report line rather than for a decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Staleness {
    /// Observed more than the window ago.
    Older {
        /// How far past the window the measurement is, in whole seconds.
        age_secs: u64,
    },
    /// Dated after the instant the report was judged at.
    Ahead {
        /// How far ahead of that instant it is dated, in whole seconds.
        lead_secs: u64,
    },
}

impl Staleness {
    /// A stable code for this reason: `"older_than_window"` or `"ahead_of_instant"`.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Older { .. } => "older_than_window",
            Self::Ahead { .. } => "ahead_of_instant",
        }
    }
}

impl fmt::Display for Staleness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Older { age_secs } => write!(
                f,
                "observed {age_secs}s before the instant judged, past its window"
            ),
            Self::Ahead { lead_secs } => write!(
                f,
                "dated {lead_secs}s after the instant judged, which is not corroboration"
            ),
        }
    }
}
