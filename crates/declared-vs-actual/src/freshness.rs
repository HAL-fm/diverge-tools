//! Freshness: whether a measurement is evidence at the instant the caller supplied.
//!
//! # The rule
//!
//! **Absence of evidence is never health.** A measurement corroborates what it measured only when a
//! measurement exists, carries a timestamp, that timestamp parses, and it lies inside the window
//! ending at the instant the caller judged at. Every other case is reported as a reason, and no
//! reason reads as healthy:
//!
//! | what arrived | [`Freshness`] | code |
//! |---|---|---|
//! | a measurement, with a timestamp, parsed, `age <= window` | [`Freshness::Fresh`] | - |
//! | a measurement, with a timestamp, parsed, `age > window` | not evidence | `older_than_window` |
//! | a measurement, with a timestamp, dated after the instant judged | not evidence | `ahead_of_instant` |
//! | a measurement, with no timestamp at all | not evidence | `missing_timestamp` |
//! | a measurement, with a timestamp that does not parse | not evidence | `unreadable_timestamp` |
//! | no measurement of the subject at all | not evidence | `unmeasured_subject` |
//!
//! The window is inclusive at its far end: a measurement exactly `window` seconds old is still
//! inside it, one second older is not. A zero window is legal and means "a measurement at exactly
//! the instant judged", which is a statement a caller is entitled to make.
//!
//! # Why a future timestamp is not fresh
//!
//! A measurement dated after the instant it is judged at means the writer and the reader disagree
//! about the time. The difference is not known to be small and is not rounded away: until the two
//! agree, the measurement corroborates nothing. Reporting it as stale with its own reason keeps the
//! disagreement visible, where clamping it to zero age would hide a clock skewed by an hour behind a
//! green result.
//!
//! # No clock
//!
//! `now` is a [`Timestamp`] the caller supplies. This module never reads a clock, which is what
//! lets a check be replayed at the instant it was recorded and gives the same answer on any host.

use std::fmt;

use crate::timestamp::{Timestamp, TimestampFault};

/// How old a measurement may be before it stops being evidence.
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

    /// Judge one subject's evidence at `now`.
    #[must_use]
    pub fn judge(self, now: Timestamp, evidence: Evidence<'_>) -> Freshness {
        let carried = match evidence {
            Evidence::Unmeasured => {
                return Freshness::NotEvidence(NotEvidence::Unmeasured);
            }
            Evidence::Measured { observed: None } => {
                return Freshness::NotEvidence(NotEvidence::MissingTimestamp);
            }
            Evidence::Measured {
                observed: Some(text),
            } => text,
        };
        let observed = match Timestamp::parse(carried) {
            Ok(observed) => observed,
            Err(fault) => return Freshness::NotEvidence(NotEvidence::Unreadable { fault }),
        };
        if now.is_before(observed) {
            return Freshness::NotEvidence(NotEvidence::Ahead {
                lead_secs: observed.secs().saturating_sub(now.secs()) as u64,
            });
        }
        let age = observed.age_secs(now);
        if age > i64::try_from(self.secs).unwrap_or(i64::MAX) {
            return Freshness::NotEvidence(NotEvidence::Older {
                age_secs: age as u64,
            });
        }
        Freshness::Fresh
    }

    /// Whether a subject's evidence is fresh at `now`.
    #[must_use]
    pub fn is_fresh(self, now: Timestamp, evidence: Evidence<'_>) -> bool {
        self.judge(now, evidence).is_fresh()
    }
}

impl fmt::Display for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}s", self.secs)
    }
}

/// What arrived about one subject.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence<'a> {
    /// A measurement of the subject, carrying the timestamp the collection wrote, if it wrote one.
    Measured {
        /// The raw `observed` text, exactly as it was carried.
        observed: Option<&'a str>,
    },
    /// No measurement of the subject arrived at all.
    Unmeasured,
}

impl<'a> Evidence<'a> {
    /// A measurement that carried this timestamp text.
    #[must_use]
    pub const fn measured(observed: &'a str) -> Self {
        Self::Measured {
            observed: Some(observed),
        }
    }
}

/// Whether a measurement is evidence at the instant it was judged at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Freshness {
    /// A present, parseable, in-window measurement. The only state that is health.
    Fresh,
    /// Everything else, with the reason.
    NotEvidence(NotEvidence),
}

impl Freshness {
    /// Whether this is [`Freshness::Fresh`].
    #[must_use]
    pub fn is_fresh(&self) -> bool {
        matches!(self, Self::Fresh)
    }

    /// The reason it is not fresh, or [`None`] when it is.
    #[must_use]
    pub fn not_evidence(&self) -> Option<&NotEvidence> {
        match self {
            Self::Fresh => None,
            Self::NotEvidence(reason) => Some(reason),
        }
    }

    /// A stable code: `"fresh"` or the code of the reason.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::NotEvidence(reason) => reason.code(),
        }
    }
}

impl fmt::Display for Freshness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fresh => f.write_str("fresh"),
            Self::NotEvidence(reason) => write!(f, "not evidence: {reason}"),
        }
    }
}

/// Why a measurement is not evidence.
///
/// Every variant is a distinct fault with its own code, because they route differently: an
/// unmeasured subject is a collector that did not cover a declaration, a missing timestamp is a
/// collector that measured but did not date, an unreadable one is a producer writing a shape nobody
/// agreed on, and an out-of-window one is a check that arrived too late.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotEvidence {
    /// No measurement of the subject arrived.
    Unmeasured,
    /// The measurement carried no timestamp.
    MissingTimestamp,
    /// The measurement carried a timestamp that is not a UTC instant.
    Unreadable {
        /// The parse fault, carrying the text and what was wrong with it.
        fault: TimestampFault,
    },
    /// The measurement is older than the window.
    Older {
        /// How old it is, in whole seconds.
        age_secs: u64,
    },
    /// The measurement is dated after the instant it was judged at.
    Ahead {
        /// How far ahead it is dated, in whole seconds.
        lead_secs: u64,
    },
}

impl NotEvidence {
    /// A stable code for this reason.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unmeasured => "unmeasured_subject",
            Self::MissingTimestamp => "missing_timestamp",
            Self::Unreadable { .. } => "unreadable_timestamp",
            Self::Older { .. } => "older_than_window",
            Self::Ahead { .. } => "ahead_of_instant",
        }
    }
}

impl fmt::Display for NotEvidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unmeasured => f.write_str("no measurement of the subject arrived"),
            Self::MissingTimestamp => f.write_str("the measurement carries no timestamp"),
            Self::Unreadable { fault } => write!(f, "{fault}"),
            Self::Older { age_secs } => {
                write!(f, "the measurement is {age_secs}s old, past the window")
            }
            Self::Ahead { lead_secs } => write!(
                f,
                "the measurement is dated {lead_secs}s after the instant judged, which is not corroboration"
            ),
        }
    }
}
