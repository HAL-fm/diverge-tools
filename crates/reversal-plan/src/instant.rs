//! The instant a log record carries, and the instant a receipt is stamped with.
//!
//! The reference reads `rec.get("at", 0.0)` for a run's start (activity.py, line 234) and compares
//! two runs' start times to decide supersession (activity.py, line 304). A record whose `at` is a
//! string raises `TypeError` at that comparison. This crate keeps the comparison and refuses the
//! malformed record, which is [gotcha 9](crate#gotchas).
//!
//! There is no clock here: the instant a receipt is stamped with is supplied by the caller.

use std::cmp::Ordering;
use std::fmt;

use crate::refusal::Refusal;

/// An instant in seconds, finite by construction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Instant(f64);

impl Instant {
    /// Zero.
    ///
    /// A `run_start` record with no `at` reads as zero, because the reference's `rec.get("at",
    /// 0.0)` supplies exactly that default.
    pub const ZERO: Self = Self(0.0);

    /// Accept a finite number of seconds.
    ///
    /// # Errors
    ///
    /// [`Refusal::NotFiniteInstant`] when the value is NaN or infinite: arithmetic on a
    /// non-finite instant has no total order, and every decision here is an ordering decision.
    pub fn new(seconds: f64) -> Result<Self, Refusal> {
        if seconds.is_finite() {
            Ok(Self(seconds))
        } else {
            Err(Refusal::NotFiniteInstant {
                found: format!("{seconds}"),
            })
        }
    }

    /// The number of seconds, exactly as supplied.
    #[must_use]
    pub const fn seconds(self) -> f64 {
        self.0
    }
}

impl fmt::Display for Instant {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl Ord for Instant {
    fn cmp(&self, other: &Self) -> Ordering {
        // Both sides are finite by construction, so the partial comparison always holds; the
        // fallback exists so that no comparison in this crate can panic.
        match self.0.partial_cmp(&other.0) {
            Some(order) => order,
            None => Ordering::Equal,
        }
    }
}

impl PartialOrd for Instant {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

// Equality is reflexive here because the constructor refuses NaN and the infinities: every `Instant`
// that exists is a finite number, so the partial comparison above is total over the values that can
// be built. That is what lets a plan, a verdict and a receipt compare with `Eq`.
impl Eq for Instant {}

/// The `at` a log record carried, as the caller's parse read it.
///
/// The caller parses the JSONL line and hands in what it found: a number, nothing, or something
/// that is not a number. A missing `at` is not the same thing as an unreadable one, and neither is
/// guessed at here.
#[derive(Debug, Clone, PartialEq)]
pub enum Stamp {
    /// The record carried a number.
    At(Instant),
    /// The record carried no `at` at all.
    Absent,
    /// The record carried something that is not a number.
    Unreadable(String),
}

impl Stamp {
    /// A record that carried this instant.
    #[must_use]
    pub const fn at(instant: Instant) -> Self {
        Self::At(instant)
    }

    /// A record that carried this number of seconds.
    ///
    /// # Errors
    ///
    /// [`Refusal::NotFiniteInstant`] for NaN or an infinity.
    pub fn at_seconds(seconds: f64) -> Result<Self, Refusal> {
        Ok(Self::At(Instant::new(seconds)?))
    }

    /// A record that carried no `at`.
    #[must_use]
    pub const fn absent() -> Self {
        Self::Absent
    }

    /// A record that carried something which is not a number, exactly as it arrived.
    #[must_use]
    pub fn unreadable(found: &str) -> Self {
        Self::Unreadable(found.to_owned())
    }

    /// The instant this stamp dates, or `None` when the record carried none.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnreadableInstant`], naming the record's position, when the caller's parse could
    /// not read the value. An undated record cannot be placed in time, and the placement is what
    /// decides supersession, so there is no safe default to fall back on.
    pub fn resolve(&self, position: usize) -> Result<Option<Instant>, Refusal> {
        match self {
            Self::At(instant) => Ok(Some(*instant)),
            Self::Absent => Ok(None),
            Self::Unreadable(found) => Err(Refusal::UnreadableInstant {
                position,
                found: found.clone(),
            }),
        }
    }
}

/// The instant a stamp dates, or `fallback` when it dates none.
///
/// # Errors
///
/// As [`Stamp::resolve`].
pub(crate) fn dated_or(
    stamp: &Stamp,
    position: usize,
    fallback: Instant,
) -> Result<Instant, Refusal> {
    match stamp.resolve(position)? {
        Some(instant) => Ok(instant),
        None => Ok(fallback),
    }
}
