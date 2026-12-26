//! The adjudication rule: a measurement, two declared latency thresholds, and a level.
//!
//! There is no default threshold anywhere in this crate. [`Thresholds::new`] takes both numbers from
//! the caller and refuses a pair that could not judge anything, because a threshold that is filled
//! in by the library is a health claim nobody declared.

use std::fmt;

use crate::{Latency, Measurement, Refusal};

/// How well a bridge is doing, from least to most severe.
///
/// The ordering is part of the API: `Healthy < Degraded < Offline`, so "the worst of these two"
/// is `a.max(b)`. That is what the report uses to resolve two measurements taken at the same
/// instant, and it is stated here rather than left to the variant order by accident.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// The bridge answered, successfully, inside the declared degrade threshold.
    Healthy,
    /// The bridge answered successfully, but slowly.
    Degraded,
    /// The bridge did not answer as a bridge, or answered too slowly to be usable.
    Offline,
}

impl Level {
    /// The level's stable name: `"healthy"`, `"degraded"` or `"offline"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Offline => "offline",
        }
    }

    /// Whether this level is healthy. Only [`Level::Healthy`] is.
    #[must_use]
    pub const fn is_healthy(self) -> bool {
        matches!(self, Self::Healthy)
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A measurement and the level the declared thresholds gave it.
///
/// The verdict carries the measurement it came from, so a report line or a log entry needs nothing
/// else to be checkable: the status code, the latency, the instant and the origin are all in the
/// value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Adjudication {
    /// Successful and inside the degrade threshold.
    Healthy(Measurement),
    /// Successful and at or above the degrade threshold, below the offline one.
    Degraded(Measurement),
    /// Not successful, or at or above the offline threshold.
    Offline(Measurement),
}

impl Adjudication {
    /// The level this adjudication reached.
    #[must_use]
    pub const fn level(&self) -> Level {
        match self {
            Self::Healthy(_) => Level::Healthy,
            Self::Degraded(_) => Level::Degraded,
            Self::Offline(_) => Level::Offline,
        }
    }

    /// The measurement this adjudication came from.
    #[must_use]
    pub const fn measurement(&self) -> &Measurement {
        match self {
            Self::Healthy(measurement)
            | Self::Degraded(measurement)
            | Self::Offline(measurement) => measurement,
        }
    }

    /// Give the measurement back, for a caller that wants to keep it.
    #[must_use]
    pub fn into_measurement(self) -> Measurement {
        match self {
            Self::Healthy(measurement)
            | Self::Degraded(measurement)
            | Self::Offline(measurement) => measurement,
        }
    }

    /// Whether this adjudication is healthy.
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        matches!(self, Self::Healthy(_))
    }
}

impl fmt::Display for Adjudication {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.level(), self.measurement())
    }
}

/// The two latency thresholds that judge a measurement, both supplied by the caller.
///
/// `degrade_from` is the latency at which a successful answer stops being healthy;
/// `offline_from` is the latency at which it stops being usable at all. Both comparisons are
/// inclusive at the boundary: a measurement exactly at `degrade_from` is degraded, and one exactly at
/// `offline_from` is offline. A boundary that flips between releases is a threshold nobody can plan
/// against, so it is stated here and pinned by a test.
///
/// Nothing looks at the measurement's [`Origin`](crate::Origin): a loopback is judged by exactly
/// these numbers, and there is no second rule hidden behind "it was only a loopback".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thresholds {
    degrade_from: Latency,
    offline_from: Latency,
}

impl Thresholds {
    /// A threshold pair, refusing one that could not judge anything.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedThresholds`] when either threshold is zero - a zero degrade threshold
    /// leaves no measurement healthy, and a zero offline threshold declares every bridge offline -
    /// or when `degrade_from` is not strictly below `offline_from`, which would leave no band in
    /// which a bridge could be [`Level::Degraded`] and make the pair self-contradictory.
    pub fn new(degrade_from: Latency, offline_from: Latency) -> Result<Self, Refusal> {
        if degrade_from.micros() == 0 {
            return Err(Refusal::MalformedThresholds {
                problem: "the degrade threshold is zero, so no measurement could ever be healthy",
            });
        }
        if offline_from.micros() == 0 {
            return Err(Refusal::MalformedThresholds {
                problem: "the offline threshold is zero, so every measurement would be offline",
            });
        }
        if degrade_from >= offline_from {
            return Err(Refusal::MalformedThresholds {
                problem: "the degrade threshold is not below the offline threshold, so nothing could \
                          be degraded",
            });
        }
        Ok(Self {
            degrade_from,
            offline_from,
        })
    }

    /// The latency at which a successful answer stops being healthy.
    #[must_use]
    pub const fn degrade_from(self) -> Latency {
        self.degrade_from
    }

    /// The latency at which an answer stops being usable.
    #[must_use]
    pub const fn offline_from(self) -> Latency {
        self.offline_from
    }

    /// Judge a measurement, without taking it.
    ///
    /// The order is the rule, and it is short on purpose: a non-success status is offline before any
    /// latency is looked at, so a fast rejection cannot pass for health. Then the offline threshold,
    /// then the degrade threshold, then healthy.
    #[must_use]
    pub fn level(&self, measurement: &Measurement) -> Level {
        if !measurement.status().is_success() {
            return Level::Offline;
        }
        if measurement.latency() >= self.offline_from {
            Level::Offline
        } else if measurement.latency() >= self.degrade_from {
            Level::Degraded
        } else {
            Level::Healthy
        }
    }

    /// Judge a measurement, and hand it back inside the verdict.
    ///
    /// This is the whole adjudication rule of the crate, and every measurement goes through it -
    /// probe, loopback, synthetic roundtrip from a bridge to itself. There is no other path to a
    /// [`Level`].
    #[must_use]
    pub fn adjudicate(&self, measurement: Measurement) -> Adjudication {
        match self.level(&measurement) {
            Level::Healthy => Adjudication::Healthy(measurement),
            Level::Degraded => Adjudication::Degraded(measurement),
            Level::Offline => Adjudication::Offline(measurement),
        }
    }
}

impl fmt::Display for Thresholds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "degraded at {}, offline at {}",
            self.degrade_from, self.offline_from
        )
    }
}
