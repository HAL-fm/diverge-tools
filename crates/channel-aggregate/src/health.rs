//! Health, as a snapshot the caller supplies, and what a channel reports over it.
//!
//! This crate probes nothing. No socket is opened, no timer is set, no file is read: a
//! [`HealthSnapshot`] is a list of readings the caller took, and every verdict in this crate is a
//! function of that list. That is what lets the same channel and the same snapshot be replayed
//! under an emulated `aarch64` and answer the same bytes.
//!
//! # Unmeasured is not healthy
//!
//! `BridgeState::Unmeasured` is a first-class state, not an absent field: a bridge the snapshot does
//! not mention, and a bridge the snapshot reports as unmeasured, are both unmeasured. Neither is
//! healthy, and neither takes the healthy path. Treating "nobody measured it" as "it is fine" is the
//! failure this layer exists to prevent - a channel whose bridge panel never reported looks exactly
//! like a channel whose bridges are all green, and only one of those is a reason to trust the
//! timeline. So unmeasured is handled with exactly the same code as offline: dropped or annotated on
//! the read path, rerouted or refused on the write path, whichever the source declared.
//!
//! # The overall verdict
//!
//! [`HealthStatus`] is chosen in a fixed order, worst first:
//!
//! | the active sources | the status |
//! |---|---|
//! | any whose bridge is offline | [`HealthStatus::Offline`] |
//! | any whose bridge is unmeasured | [`HealthStatus::Unmeasured`] |
//! | any whose bridge is degraded | [`HealthStatus::Degraded`] |
//! | at least one, all healthy | [`HealthStatus::Healthy`] |
//! | none at all | [`HealthStatus::Unmeasured`] |
//!
//! Unmeasured ranks above degraded because it is the state that takes the offline path: a degraded
//! bridge still answers, an unmeasured one has not been shown to. The last row is the same rule as
//! the empty fleet in the health crates: a channel that declares nothing to be well about is not a
//! healthy channel, and calling it one is vacuous truth.

use std::collections::BTreeMap;
use std::fmt;

use crate::channel::Channel;
use crate::refusal::Refusal;
use crate::source::SourceType;
use crate::token::{BridgeId, ChannelId, MAX_NAME_LEN, Name, SourceId, read_text};

/// What one bridge was reported to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BridgeState {
    /// The bridge answered as well as the snapshot records.
    Healthy,
    /// The bridge answers, too slowly or with an error it recovered from.
    Degraded,
    /// The bridge did not answer as a bridge.
    Offline,
    /// Nothing establishes that the bridge is well: no reading was supplied for it.
    Unmeasured,
}

impl BridgeState {
    /// The state's stable name: `"healthy"`, `"degraded"`, `"offline"` or `"unmeasured"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Offline => "offline",
            Self::Unmeasured => "unmeasured",
        }
    }

    /// Whether this state says the bridge is healthy. True for [`Self::Healthy`] and nothing else.
    ///
    /// This is the one predicate, and every read and write path branches on it: there is no second
    /// notion of "well enough" for a state to sneak through.
    #[must_use]
    pub const fn is_healthy(self) -> bool {
        matches!(self, Self::Healthy)
    }

    /// Whether the bridge is not healthy, so an offline, degraded or unmeasured state.
    #[must_use]
    pub const fn is_unavailable(self) -> bool {
        !self.is_healthy()
    }
}

impl fmt::Display for BridgeState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One bridge's reading: its state, and what was wrong with it when something was.
///
/// The note is the caller's, and it is what an annotation prints. It is not optional in the sense
/// that matters: [`BridgeReport::reason`] always returns text, and when the caller supplied no note
/// the reason says so rather than leaving a reader to guess that nothing was wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeReport {
    bridge: BridgeId,
    state: BridgeState,
    note: Option<String>,
}

impl BridgeReport {
    /// A reading of one bridge, with no note.
    #[must_use]
    pub fn new(bridge: BridgeId, state: BridgeState) -> Self {
        Self {
            bridge,
            state,
            note: None,
        }
    }

    /// A reading of a bridge that was never measured.
    #[must_use]
    pub fn unmeasured(bridge: BridgeId) -> Self {
        Self::new(bridge, BridgeState::Unmeasured)
    }

    /// Add the caller's note: what the probe saw, in the caller's words.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedText`] when the note is blank, carries a control or non-ASCII byte, is
    /// longer than [`MAX_NAME_LEN`] bytes, or begins or ends with a space. A note with a newline in
    /// it would split the annotation it is printed on.
    pub fn noted(mut self, note: &str) -> Result<Self, Refusal> {
        self.note = Some(read_text("note", note, MAX_NAME_LEN)?);
        Ok(self)
    }

    /// The bridge this reading is about.
    #[must_use]
    pub fn bridge(&self) -> &BridgeId {
        &self.bridge
    }

    /// The state it reports.
    #[must_use]
    pub const fn state(&self) -> BridgeState {
        self.state
    }

    /// The caller's note, when one was supplied.
    #[must_use]
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// What was wrong, as a clause that can be printed after "the bridge is reported <state>".
    ///
    /// Never empty. A caller that supplied no note gets a sentence saying the snapshot carried no
    /// detail, and an unmeasured bridge gets the sentence that says why it is not evidence, because
    /// a reader must not mistake silence for a clean bill of health.
    #[must_use]
    pub fn reason(&self) -> String {
        match (self.state, self.note.as_deref()) {
            (BridgeState::Unmeasured, Some(note)) => format!("no reading for it was supplied ({note})"),
            (BridgeState::Unmeasured, None) => {
                "no reading for it was supplied with the snapshot, so nothing establishes that it is \
                 well"
                    .to_owned()
            }
            (_, Some(note)) => note.to_owned(),
            (_, None) => format!(
                "the snapshot carried no detail beyond the {} state",
                self.state
            ),
        }
    }
}

impl fmt::Display for BridgeReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}: {}", self.bridge, self.state, self.reason())
    }
}

/// The caller's readings, at the instant they were taken.
///
/// Held sorted by bridge identifier and unique: two readings for one bridge would make its state
/// ambiguous, so they are refused instead of one being silently preferred. A bridge with no reading
/// is not an error - it is [`BridgeState::Unmeasured`], answered by [`HealthSnapshot::report`], so
/// there is no way to ask this snapshot a question and get "fine" back for a bridge nobody read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthSnapshot {
    reports: BTreeMap<BridgeId, BridgeReport>,
}

impl HealthSnapshot {
    /// A snapshot over a list of readings.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateMeasurement`] naming the lowest-sorting bridge reported twice.
    pub fn new(reports: Vec<BridgeReport>) -> Result<Self, Refusal> {
        let mut held: BTreeMap<BridgeId, BridgeReport> = BTreeMap::new();
        let mut duplicates = Vec::new();
        for report in reports {
            let bridge = report.bridge().clone();
            if held.insert(bridge.clone(), report).is_some() {
                duplicates.push(bridge);
            }
        }
        duplicates.sort();
        if let Some(bridge) = duplicates.into_iter().next() {
            return Err(Refusal::DuplicateMeasurement { bridge });
        }
        Ok(Self { reports: held })
    }

    /// A snapshot that reports nothing, so every bridge is unmeasured.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            reports: BTreeMap::new(),
        }
    }

    /// The reading for a bridge: the supplied one, or an
    /// [`Unmeasured`](BridgeState::Unmeasured) reading naming it.
    #[must_use]
    pub fn report(&self, bridge: &BridgeId) -> BridgeReport {
        self.reports
            .get(bridge)
            .cloned()
            .unwrap_or_else(|| BridgeReport::unmeasured(bridge.clone()))
    }

    /// The state of a bridge: the supplied one, or
    /// [`Unmeasured`](BridgeState::Unmeasured).
    #[must_use]
    pub fn state(&self, bridge: &BridgeId) -> BridgeState {
        self.reports
            .get(bridge)
            .map_or(BridgeState::Unmeasured, BridgeReport::state)
    }

    /// Every supplied reading, in bridge identifier order.
    pub fn reports(&self) -> impl Iterator<Item = &BridgeReport> {
        self.reports.values()
    }

    /// How many bridges the snapshot reports. Bridges it does not report are unmeasured, and are not
    /// counted here: a count of readings is not a count of bridges.
    #[must_use]
    pub fn len(&self) -> usize {
        self.reports.len()
    }

    /// Whether the snapshot reports no bridge at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.reports.is_empty()
    }
}

/// A channel's overall health.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HealthStatus {
    /// Every active source is healthy.
    Healthy,
    /// No source is offline or unmeasured, and at least one is degraded.
    Degraded,
    /// At least one active source is offline.
    Offline,
    /// At least one active source is unmeasured, and none is offline.
    Unmeasured,
}

impl HealthStatus {
    /// The status's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Healthy => "healthy",
            Self::Degraded => "degraded",
            Self::Offline => "offline",
            Self::Unmeasured => "unmeasured",
        }
    }

    /// Whether this status is healthy.
    #[must_use]
    pub const fn is_healthy(self) -> bool {
        matches!(self, Self::Healthy)
    }
}

impl fmt::Display for HealthStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A channel's health at one snapshot: the verdict, and the sources behind it, each named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelHealthSummary {
    channel: ChannelId,
    name: Name,
    status: HealthStatus,
    healthy: Vec<SourceId>,
    degraded: Vec<BridgeReport>,
    offline: Vec<BridgeReport>,
    unmeasured: Vec<BridgeReport>,
    inactive: Vec<SourceId>,
    stream: Vec<SourceId>,
}

impl ChannelHealthSummary {
    /// The channel's identifier.
    #[must_use]
    pub fn channel(&self) -> &ChannelId {
        &self.channel
    }

    /// The channel's label.
    #[must_use]
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// The verdict.
    #[must_use]
    pub const fn status(&self) -> HealthStatus {
        self.status
    }

    /// Whether the verdict is healthy.
    #[must_use]
    pub const fn is_healthy(&self) -> bool {
        self.status.is_healthy()
    }

    /// The active sources with no bridge, or with a healthy one, in identifier order.
    #[must_use]
    pub fn healthy(&self) -> &[SourceId] {
        &self.healthy
    }

    /// The readings behind degraded sources, in bridge identifier order.
    #[must_use]
    pub fn degraded(&self) -> &[BridgeReport] {
        &self.degraded
    }

    /// The readings behind offline sources, in bridge identifier order.
    #[must_use]
    pub fn offline(&self) -> &[BridgeReport] {
        &self.offline
    }

    /// The readings behind unmeasured sources, in bridge identifier order.
    #[must_use]
    pub fn unmeasured(&self) -> &[BridgeReport] {
        &self.unmeasured
    }

    /// The declared sources that are inactive, in identifier order.
    #[must_use]
    pub fn inactive(&self) -> &[SourceId] {
        &self.inactive
    }

    /// The active sources whose kind is [`SourceType::Stream`], in identifier order.
    ///
    /// A stream has no bridge of its own to be well or unwell in this model, so it is named here
    /// rather than either counted as healthy - which would be a claim nothing measured - or
    /// dropped.
    #[must_use]
    pub fn stream(&self) -> &[SourceId] {
        &self.stream
    }
}

impl Channel {
    /// The channel's health over a snapshot.
    ///
    /// Inactive sources are named, not counted. A stream source is named, not counted. Every other
    /// active source lands in exactly one of the four lists, and the verdict is chosen by the order
    /// documented at the top of this module.
    #[must_use]
    pub fn health(&self, snapshot: &HealthSnapshot) -> ChannelHealthSummary {
        let mut healthy = Vec::new();
        let mut degraded = Vec::new();
        let mut offline = Vec::new();
        let mut unmeasured = Vec::new();
        let mut inactive = Vec::new();
        let mut stream = Vec::new();

        let mut sources: Vec<&crate::source::ChannelSource> = self.sources().iter().collect();
        sources.sort_by(|left, right| left.id().cmp(right.id()));

        for source in sources {
            if !source.is_active() {
                inactive.push(source.id().clone());
                continue;
            }
            if source.kind() == SourceType::Stream {
                stream.push(source.id().clone());
                continue;
            }
            match source.bridge() {
                None => healthy.push(source.id().clone()),
                Some(bridge) => {
                    let report = snapshot.report(bridge);
                    match report.state() {
                        BridgeState::Healthy => healthy.push(source.id().clone()),
                        BridgeState::Degraded => degraded.push(report),
                        BridgeState::Offline => offline.push(report),
                        BridgeState::Unmeasured => unmeasured.push(report),
                    }
                }
            }
        }

        let status = if !offline.is_empty() {
            HealthStatus::Offline
        } else if !unmeasured.is_empty() {
            HealthStatus::Unmeasured
        } else if !degraded.is_empty() {
            HealthStatus::Degraded
        } else if healthy.is_empty() {
            HealthStatus::Unmeasured
        } else {
            HealthStatus::Healthy
        };

        ChannelHealthSummary {
            channel: self.id().clone(),
            name: self.name().clone(),
            status,
            healthy,
            degraded,
            offline,
            unmeasured,
            inactive,
            stream,
        }
    }
}

impl fmt::Display for ChannelHealthSummary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({}): {}", self.channel, self.name, self.status)?;
        let list = |ids: &[SourceId]| {
            ids.iter()
                .map(SourceId::as_str)
                .collect::<Vec<&str>>()
                .join(", ")
        };
        let readings = |reports: &[BridgeReport]| {
            reports
                .iter()
                .map(BridgeReport::to_string)
                .collect::<Vec<String>>()
                .join("; ")
        };
        if !self.healthy.is_empty() {
            write!(f, "\n  healthy: {}", list(&self.healthy))?;
        }
        if !self.degraded.is_empty() {
            write!(f, "\n  degraded: {}", readings(&self.degraded))?;
        }
        if !self.offline.is_empty() {
            write!(f, "\n  offline: {}", readings(&self.offline))?;
        }
        if !self.unmeasured.is_empty() {
            write!(f, "\n  unmeasured: {}", readings(&self.unmeasured))?;
        }
        if !self.stream.is_empty() {
            write!(f, "\n  stream (no bridge): {}", list(&self.stream))?;
        }
        if !self.inactive.is_empty() {
            write!(f, "\n  inactive: {}", list(&self.inactive))?;
        }
        Ok(())
    }
}
