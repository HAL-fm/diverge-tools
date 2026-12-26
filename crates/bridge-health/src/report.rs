//! The report: what the measurements say about the declared fleet, and what they do not say.
//!
//! A [`FleetReport`] is the answer to one question, asked at one instant: is every declared bridge,
//! right now, freshly healthy? It is a value, not a stream: it carries one [`BridgeHealth`] per
//! declaration in declaration order, and the [`Unknown`] measurements that named bridges nobody
//! declared.
//!
//! # The selection rule, stated once
//!
//! A bridge may have been measured more than once. The report uses **the newest measurement by
//! `observed_at`**, and when two measurements share that instant it uses **the worse level**, because
//! a disagreement about one instant is not evidence of health. A strictly newer measurement always
//! wins, whatever it says: current health is a question about now, and an older reading does not get
//! a vote. There is exactly one rule, so a report over a given set of measurements is the same report
//! however the measurements are ordered in the slice.
//!
//! # Freshness comes before adjudication
//!
//! A measurement outside its window is [`BridgeHealth::Stale`] and nothing else. The adjudication is
//! carried beside it as the last thing known, and never as the verdict: a measurement from an hour
//! ago that was healthy says that the bridge was healthy an hour ago. A bridge with no measurement at
//! all is [`BridgeHealth::Unmeasured`], which is a named state rather than an absent entry, and a
//! bridge the table does not declare cannot reach a [`BridgeHealth`] at all - it is reported as
//! [`Unknown`] and is never healthy anywhere in this crate.

use std::fmt;

use crate::table::ProbeTable;
use crate::{BridgeId, Declaration, Instant, Level, Measurement, Origin, Staleness, Thresholds};

/// What the report says about one declared bridge.
///
/// Only [`BridgeHealth::Healthy`] is healthy; [`Self::is_healthy`] is the one predicate, and it is
/// true for exactly one variant. A stale measurement is not healthy no matter what it was adjudicated
/// to, and an unmeasured bridge is not healthy because nothing was observed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeHealth {
    /// A fresh measurement, adjudicated healthy.
    Healthy(Measurement),
    /// A fresh measurement, adjudicated degraded: the bridge answers, too slowly.
    Degraded(Measurement),
    /// A fresh measurement, adjudicated offline: the bridge did not answer as a bridge.
    Offline(Measurement),
    /// A measurement that is not evidence at the instant the report was judged at.
    Stale {
        /// The measurement, carried as the last thing known rather than as a verdict.
        measurement: Measurement,
        /// Why it is not evidence.
        staleness: Staleness,
    },
    /// Declared, with no measurement at all.
    Unmeasured {
        /// The bridge that was never measured.
        bridge: BridgeId,
    },
}

impl BridgeHealth {
    /// A declared bridge with no measurement.
    #[must_use]
    pub(crate) fn unmeasured(bridge: BridgeId) -> Self {
        Self::Unmeasured { bridge }
    }

    /// The bridge this entry is about.
    #[must_use]
    pub fn bridge(&self) -> &BridgeId {
        match self {
            Self::Healthy(measurement)
            | Self::Degraded(measurement)
            | Self::Offline(measurement) => measurement.bridge(),
            Self::Stale { measurement, .. } => measurement.bridge(),
            Self::Unmeasured { bridge } => bridge,
        }
    }

    /// Whether this entry says the bridge is healthy. True for [`Self::Healthy`] and nothing else.
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        matches!(self, Self::Healthy(_))
    }

    /// The level the entry reports, when a level applies.
    ///
    /// [`None`] for [`Self::Stale`] and [`Self::Unmeasured`]: a stale measurement's level is what the
    /// bridge *was*, and an unmeasured bridge has none. A caller that wants a level for every bridge
    /// has to decide what to do about those two, which is the decision this crate will not make for
    /// it.
    #[must_use]
    pub fn level(&self) -> Option<Level> {
        match self {
            Self::Healthy(_) => Some(Level::Healthy),
            Self::Degraded(_) => Some(Level::Degraded),
            Self::Offline(_) => Some(Level::Offline),
            Self::Stale { .. } | Self::Unmeasured { .. } => None,
        }
    }

    /// The measurement behind this entry, when there is one.
    #[must_use]
    pub fn measurement(&self) -> Option<&Measurement> {
        match self {
            Self::Healthy(measurement)
            | Self::Degraded(measurement)
            | Self::Offline(measurement) => Some(measurement),
            Self::Stale { measurement, .. } => Some(measurement),
            Self::Unmeasured { .. } => None,
        }
    }

    /// Why a measurement was not evidence, when this entry is [`Self::Stale`].
    #[must_use]
    pub const fn staleness(&self) -> Option<Staleness> {
        match self {
            Self::Stale { staleness, .. } => Some(*staleness),
            _ => None,
        }
    }

    /// A stable code for this entry: `"healthy"`, `"degraded"`, `"offline"`, `"stale"` or
    /// `"unmeasured"`.
    ///
    /// A stale entry's reason is a second, finer code on [`Self::staleness`], so a report line can
    /// distinguish a measurement that aged out from one dated in the future.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Healthy(_) => "healthy",
            Self::Degraded(_) => "degraded",
            Self::Offline(_) => "offline",
            Self::Stale { .. } => "stale",
            Self::Unmeasured { .. } => "unmeasured",
        }
    }
}

impl fmt::Display for BridgeHealth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Healthy(measurement)
            | Self::Degraded(measurement)
            | Self::Offline(measurement) => {
                write!(f, "{} {}: {measurement}", self.bridge(), self.code())
            }
            Self::Stale {
                measurement,
                staleness,
            } => write!(f, "{} stale: {staleness} ({measurement})", self.bridge()),
            Self::Unmeasured { bridge } => {
                write!(f, "{bridge} unmeasured: declared, with no measurement")
            }
        }
    }
}

/// A measurement for a bridge the declaration table does not name.
///
/// An unknown bridge has no declared endpoint, no thresholds and no window, so nothing here can
/// adjudicate it and nothing here will borrow another bridge's rule to try. It is carried so that it
/// is not lost: a report that quietly dropped it would let a measurement of a bridge the fleet does
/// not know about look like a measurement the fleet accounted for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unknown {
    measurement: Measurement,
}

impl Unknown {
    /// Record an undeclared measurement.
    #[must_use]
    pub(crate) fn new(measurement: Measurement) -> Self {
        Self { measurement }
    }

    /// The bridge that was measured, as the measurement names it.
    #[must_use]
    pub fn bridge(&self) -> &BridgeId {
        self.measurement.bridge()
    }

    /// The measurement itself.
    #[must_use]
    pub const fn measurement(&self) -> &Measurement {
        &self.measurement
    }

    /// A stable code for this entry: `"unknown_bridge"`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        "unknown_bridge"
    }
}

impl fmt::Display for Unknown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} is not declared, so nothing in this report says it is well ({})",
            self.measurement.bridge(),
            self.measurement
        )
    }
}

/// The fleet's verdict, which is one bit and is meant to be read as one.
///
/// [`FleetVerdict::Healthy`] means every declared bridge had a fresh healthy measurement at the
/// instant supplied. Everything else - one degraded bridge, one offline bridge, one stale
/// measurement, one bridge never measured, or a table that declares nothing - is
/// [`FleetVerdict::NotHealthy`], and [`FleetReport::not_healthy`] names which.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FleetVerdict {
    /// Every declared bridge had a fresh healthy measurement.
    Healthy,
    /// At least one declared bridge did not, or nothing was declared at all.
    NotHealthy,
}

impl FleetVerdict {
    /// The verdict's stable name: `"healthy"` or `"not_healthy"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::NotHealthy => "not_healthy",
        }
    }

    /// Whether this verdict is healthy.
    #[must_use]
    pub const fn is_healthy(self) -> bool {
        matches!(self, Self::Healthy)
    }
}

impl fmt::Display for FleetVerdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The health of the declared fleet at one instant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FleetReport {
    judged_at: Instant,
    entries: Vec<BridgeHealth>,
    undeclared: Vec<Unknown>,
}

impl FleetReport {
    /// Build the report. Crate-private: the only caller is [`ProbeTable::report`], so a report cannot
    /// be assembled from parts that were never checked against one another.
    #[must_use]
    pub(crate) fn build(table: &ProbeTable, measurements: &[Measurement], now: Instant) -> Self {
        let mut entries = Vec::with_capacity(table.len());
        for declaration in table.iter() {
            let mut selected: Option<&Measurement> = None;
            for measurement in measurements {
                if measurement.bridge() != declaration.bridge() {
                    continue;
                }
                selected = Some(match selected {
                    None => measurement,
                    Some(current) => preferred(current, measurement, declaration.thresholds()),
                });
            }
            entries.push(match selected {
                None => BridgeHealth::unmeasured(declaration.bridge().clone()),
                Some(measurement) => state_of(declaration, measurement, now),
            });
        }

        let undeclared = measurements
            .iter()
            .filter(|measurement| !table.is_declared(measurement.bridge()))
            .map(|measurement| Unknown::new(measurement.clone()))
            .collect();

        Self {
            judged_at: now,
            entries,
            undeclared,
        }
    }

    /// The instant the report was judged at, as the caller supplied it.
    #[must_use]
    pub const fn judged_at(&self) -> Instant {
        self.judged_at
    }

    /// The fleet's verdict.
    ///
    /// Healthy requires at least one declared bridge and a fresh healthy entry for every one of them.
    /// An empty declaration is not a fleet, and "every bridge in an empty set" is not evidence.
    #[must_use]
    pub fn verdict(&self) -> FleetVerdict {
        if self.entries.is_empty() || self.entries.iter().any(|entry| !entry.is_healthy()) {
            FleetVerdict::NotHealthy
        } else {
            FleetVerdict::Healthy
        }
    }

    /// Whether the fleet is healthy. The same answer as [`Self::verdict`].
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.verdict().is_healthy()
    }

    /// One entry per declared bridge, in declaration order.
    #[must_use]
    pub fn entries(&self) -> &[BridgeHealth] {
        &self.entries
    }

    /// The entry for a declared bridge.
    #[must_use]
    pub fn entry(&self, bridge: &BridgeId) -> Option<&BridgeHealth> {
        self.entries.iter().find(|entry| entry.bridge() == bridge)
    }

    /// The declared bridges that are not healthy, in declaration order. Each one is named.
    ///
    /// This is the list a caller alerts on: it holds degraded, offline, stale and unmeasured bridges
    /// together, and each entry says which it is.
    #[must_use]
    pub fn not_healthy(&self) -> Vec<&BridgeHealth> {
        self.entries
            .iter()
            .filter(|entry| !entry.is_healthy())
            .collect()
    }

    /// The measurements that named a bridge the table does not declare.
    ///
    /// Never silently dropped and never counted as healthy. They are outside the fleet claim rather
    /// than members found wanting: the claim is over declared bridges, and a bridge with no
    /// declaration has no endpoint to probe and no windows to apply. A caller that treats the table
    /// as the fleet's membership sees the disagreement here instead of losing it.
    #[must_use]
    pub fn undeclared(&self) -> &[Unknown] {
        &self.undeclared
    }

    /// How many bridges the fleet declares.
    #[must_use]
    pub fn declared(&self) -> usize {
        self.entries.len()
    }

    /// Whether the fleet declares no bridges, in which case it is never healthy.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The declared bridges whose healthy verdict rests on loopback evidence alone.
    ///
    /// A loopback says a process answers itself. It does not say a caller outside the host can reach
    /// it, and it does not say anything behind the bridge is well. A caller whose claim is about
    /// reachability from outside can refuse these bridges; a caller whose claim is about liveness can
    /// keep them. The report does not decide between those two claims, and this list is how it stays
    /// out of the way while keeping the difference visible.
    #[must_use]
    pub fn loopback_only(&self) -> Vec<&BridgeId> {
        self.entries
            .iter()
            .filter(|entry| match entry {
                BridgeHealth::Healthy(measurement) => measurement.origin() == Origin::Loopback,
                _ => false,
            })
            .map(BridgeHealth::bridge)
            .collect()
    }
}

impl fmt::Display for FleetReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.entries.is_empty() {
            return write!(
                f,
                "not_healthy: the fleet declares no bridges, so there is nothing to be healthy about"
            );
        }
        write!(
            f,
            "{} bridges, judged at {}",
            self.entries.len(),
            self.judged_at
        )?;
        let not_healthy = self.not_healthy();
        if not_healthy.is_empty() {
            return write!(f, ": healthy");
        }
        write!(f, ": not_healthy (")?;
        for (index, entry) in not_healthy.iter().enumerate() {
            if index > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{} {}", entry.bridge(), entry.code())?;
        }
        write!(f, ")")
    }
}

/// Which of two measurements of one bridge the report prefers.
///
/// Newest wins. At the same instant the worse level wins, and on a tie in both the one seen first is
/// kept, so the choice never depends on anything but the two values.
fn preferred<'a>(
    current: &'a Measurement,
    candidate: &'a Measurement,
    thresholds: Thresholds,
) -> &'a Measurement {
    if current.observed_at().is_before(candidate.observed_at()) {
        return candidate;
    }
    if candidate.observed_at().is_before(current.observed_at()) {
        return current;
    }
    // The same instant: the worse level wins, and on a tie in both the one seen first is kept.
    if thresholds.level(candidate) > thresholds.level(current) {
        candidate
    } else {
        current
    }
}

/// Freshness first, then adjudication: the one place a report entry is built from a chosen
/// measurement.
fn state_of(declaration: &Declaration, measurement: &Measurement, now: Instant) -> BridgeHealth {
    let staleness = declaration
        .max_age()
        .staleness(measurement.observed_at(), now);
    if let Some(staleness) = staleness {
        return BridgeHealth::Stale {
            measurement: measurement.clone(),
            staleness,
        };
    }
    match declaration.thresholds().level(measurement) {
        Level::Healthy => BridgeHealth::Healthy(measurement.clone()),
        Level::Degraded => BridgeHealth::Degraded(measurement.clone()),
        Level::Offline => BridgeHealth::Offline(measurement.clone()),
    }
}
