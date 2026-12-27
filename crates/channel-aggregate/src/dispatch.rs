//! Outbound dispatch routing: where a channel's post goes, and what happens when a bridge is down.
//!
//! A dispatch is what a channel writes outward. Each active source is one dispatch destination, and
//! every destination resolves to exactly one [`Route`] - never to nothing. The route says one of
//! three things:
//!
//! | the bridge | the source's policy | the route |
//! |---|---|---|
//! | healthy, or no bridge declared | any | [`Route::Direct`] |
//! | degraded | any | [`Route::Direct`], with a [`Warning`] on the plan |
//! | offline or unmeasured | [`RoutePolicy::Reroute`] | [`Route::Fallback`] to the declared native backend |
//! | offline or unmeasured | [`RoutePolicy::Refuse`] | [`Route::Refused`], naming the bridge and its state |
//!
//! # Unmeasured takes the offline path
//!
//! A bridge with no reading is not a bridge that is fine. It is rerouted or refused by the same code
//! that handles offline, because the alternative - addressing a dispatch to a backend nothing has
//! confirmed is answering - is the failure this crate was written to prevent. The reference returned
//! `"healthy"` for a source with no readings and delivered into it; that is the divergence this
//! module is built around.
//!
//! # A dispatch is never silently dropped
//!
//! Every source appears exactly once on the plan: delivered ([`Route::Direct`]), delivered elsewhere
//! ([`Route::Fallback`]), refused with a code ([`Route::Refused`]), or excluded with a reason
//! ([`Exclusion`], for a stream source or an inactive one). [`DispatchPlan::is_complete`] states the
//! accounting, and the tests check it by count.
//!
//! # Degraded delivery, kept from the reference
//!
//! A degraded bridge still answers, so the dispatch is delivered and the plan carries a warning with
//! the reading's own note. Refusing it would be a stronger policy than any the reference applied, and
//! the contract asks for fallback on offline and unmeasured, so degraded is delivered and reported.
//! A caller that wants a degraded bridge treated as offline declares that source with no bridge, and
//! routes it natively by hand.
//!
//! # Order
//!
//! Routes, warnings and exclusions are sorted by source identifier, so a plan over the same sources
//! is the same plan whichever order the channel declared them in.

use std::fmt;

use crate::channel::Channel;
use crate::health::{BridgeReport, BridgeState, HealthSnapshot};
use crate::source::{ChannelSource, RoutePolicy, SourceType};
use crate::token::{Backend, BridgeId, ChannelId, Community, Name, SourceId};

/// Where a dispatch is addressed: a backend, a bridge, a community, each declared or absent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    backend: Option<Backend>,
    bridge: Option<BridgeId>,
    community: Option<Community>,
}

impl Target {
    fn of(source: &ChannelSource) -> Self {
        Self {
            backend: source.backend().cloned(),
            bridge: source.bridge().cloned(),
            community: source.community().cloned(),
        }
    }

    /// The backend the dispatch is addressed to, when the source declares one.
    #[must_use]
    pub fn backend(&self) -> Option<&Backend> {
        self.backend.as_ref()
    }

    /// The bridge the dispatch would cross, when the source declares one.
    #[must_use]
    pub fn bridge(&self) -> Option<&BridgeId> {
        self.bridge.as_ref()
    }

    /// The community the dispatch is posted in, when the source declares one.
    #[must_use]
    pub fn community(&self) -> Option<&Community> {
        self.community.as_ref()
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "backend={} bridge={} community={}",
            self.backend.as_ref().map_or("-", Backend::as_str),
            self.bridge.as_ref().map_or("-", BridgeId::as_str),
            self.community.as_ref().map_or("-", Community::as_str)
        )
    }
}

/// Why a dispatch was refused, and which bridge refused it.
///
/// A refusal is typed and coded, not a warning on a delivered route. A caller that sees a refusal
/// knows nothing was written; a caller that saw only a warning would have to guess whether something
/// was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteRefusal {
    bridge: BridgeId,
    state: BridgeState,
    reason: String,
}

impl RouteRefusal {
    fn new(report: &BridgeReport) -> Self {
        Self {
            bridge: report.bridge().clone(),
            state: report.state(),
            reason: report.reason(),
        }
    }

    /// The bridge that could not carry the dispatch.
    #[must_use]
    pub fn bridge(&self) -> &BridgeId {
        &self.bridge
    }

    /// What the snapshot said about it.
    #[must_use]
    pub const fn state(&self) -> BridgeState {
        self.state
    }

    /// What was wrong, in words.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// A stable code for the refusal: `"bridge_offline"` or `"bridge_unmeasured"`.
    ///
    /// Only those two states are refused. The other two arms exist so that the mapping is total over
    /// [`BridgeState`]; a refusal carrying either would be a bug in this crate rather than a state a
    /// caller can provoke.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self.state {
            BridgeState::Offline => "bridge_offline",
            BridgeState::Unmeasured => "bridge_unmeasured",
            BridgeState::Degraded => "bridge_degraded",
            BridgeState::Healthy => "bridge_healthy",
        }
    }
}

impl fmt::Display for RouteRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "refused ({}): bridge {} is reported {} ({})",
            self.code(),
            self.bridge,
            self.state,
            self.reason
        )
    }
}

/// A delivered dispatch whose bridge is degraded: it went, and it may be slow or partial.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    source: SourceId,
    report: BridgeReport,
}

impl Warning {
    /// The source the dispatch was addressed to.
    #[must_use]
    pub fn source(&self) -> &SourceId {
        &self.source
    }

    /// The bridge that is degraded.
    #[must_use]
    pub fn bridge(&self) -> &BridgeId {
        self.report.bridge()
    }

    /// What was wrong, in words.
    #[must_use]
    pub fn reason(&self) -> String {
        self.report.reason()
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "source {}: bridge {} is reported degraded ({}); the dispatch is delivered and may be \
             slow or partial",
            self.source,
            self.report.bridge(),
            self.report.reason()
        )
    }
}

/// One source's resolved destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    /// The dispatch goes to the source's own target.
    Direct {
        /// The source it is for.
        source: SourceId,
        /// Where it goes.
        target: Target,
    },
    /// The dispatch goes to a native backend instead of the bridge.
    Fallback {
        /// The source it is for.
        source: SourceId,
        /// The target the source declared.
        target: Target,
        /// The bridge that could not carry it.
        from: BridgeId,
        /// The native backend that carries it instead.
        to: Backend,
        /// What the snapshot said about the bridge.
        because: BridgeState,
        /// What was wrong, in words.
        reason: String,
    },
    /// Nothing is written, and the refusal says why.
    Refused {
        /// The source it is for.
        source: SourceId,
        /// The target the source declared.
        target: Target,
        /// The refusal.
        refusal: RouteRefusal,
    },
}

impl Route {
    /// The source this route is for.
    #[must_use]
    pub fn source(&self) -> &SourceId {
        match self {
            Self::Direct { source, .. }
            | Self::Fallback { source, .. }
            | Self::Refused { source, .. } => source,
        }
    }

    /// The target the source declared.
    #[must_use]
    pub fn target(&self) -> &Target {
        match self {
            Self::Direct { target, .. }
            | Self::Fallback { target, .. }
            | Self::Refused { target, .. } => target,
        }
    }

    /// A stable code for the outcome: `"direct"`, `"fallback"` or `"refused"`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Direct { .. } => "direct",
            Self::Fallback { .. } => "fallback",
            Self::Refused { .. } => "refused",
        }
    }

    /// Whether the dispatch is written anywhere.
    #[must_use]
    pub const fn is_delivered(&self) -> bool {
        matches!(self, Self::Direct { .. } | Self::Fallback { .. })
    }

    /// The native backend that carries it, when it was rerouted.
    #[must_use]
    pub fn fallback_to(&self) -> Option<&Backend> {
        match self {
            Self::Fallback { to, .. } => Some(to),
            Self::Direct { .. } | Self::Refused { .. } => None,
        }
    }

    /// The refusal, when it was refused.
    #[must_use]
    pub fn refusal(&self) -> Option<&RouteRefusal> {
        match self {
            Self::Refused { refusal, .. } => Some(refusal),
            Self::Direct { .. } | Self::Fallback { .. } => None,
        }
    }
}

impl fmt::Display for Route {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Direct { source, target } => {
                write!(f, "{} direct: {target}", source)
            }
            Self::Fallback {
                source,
                target,
                from,
                to,
                because,
                reason,
            } => write!(
                f,
                "{source} fallback: bridge {from} is reported {because} ({reason}), so the dispatch \
                 goes to native {to} (was {target})"
            ),
            Self::Refused {
                source,
                target,
                refusal,
            } => write!(f, "{source} {refusal} (target {target})"),
        }
    }
}

/// A source that produced no route, and the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exclusion {
    source: SourceId,
    reason: &'static str,
}

impl Exclusion {
    /// The source that produced no route.
    #[must_use]
    pub fn source(&self) -> &SourceId {
        &self.source
    }

    /// Why: `"inactive"` or `"stream_source_has_no_outbound_dispatch"`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.reason
    }
}

impl fmt::Display for Exclusion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} excluded: {}", self.source, self.reason)
    }
}

/// Where every source of a channel dispatches to, over one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchPlan {
    channel: ChannelId,
    name: Name,
    routes: Vec<Route>,
    warnings: Vec<Warning>,
    excluded: Vec<Exclusion>,
    declared: usize,
}

impl DispatchPlan {
    /// The channel the plan is for.
    #[must_use]
    pub fn channel(&self) -> &ChannelId {
        &self.channel
    }

    /// The channel's label.
    #[must_use]
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// Every route, in source identifier order.
    #[must_use]
    pub fn routes(&self) -> &[Route] {
        &self.routes
    }

    /// The degraded deliveries, in source identifier order.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// The sources that produced no route, in source identifier order.
    #[must_use]
    pub fn excluded(&self) -> &[Exclusion] {
        &self.excluded
    }

    /// The refused routes, in source identifier order.
    #[must_use]
    pub fn refusals(&self) -> Vec<&Route> {
        self.routes
            .iter()
            .filter(|route| !route.is_delivered())
            .collect()
    }

    /// How many routes were rerouted to a native backend.
    #[must_use]
    pub fn fallbacks(&self) -> usize {
        self.routes
            .iter()
            .filter(|route| route.fallback_to().is_some())
            .count()
    }

    /// How many of the channel's sources the plan accounts for.
    ///
    /// Routes plus exclusions. [`Self::is_complete`] is the same number compared with the channel's
    /// declaration, and it is what makes "a route never silently drops a dispatch" checkable.
    #[must_use]
    pub fn accounted(&self) -> usize {
        self.routes.len() + self.excluded.len()
    }

    /// Whether every declared source appears exactly once, as a route or an exclusion.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.accounted() == self.declared
    }
}

impl Channel {
    /// Resolve every source's outbound destination over a snapshot.
    ///
    /// Stream sources and inactive sources are excluded with a reason; every other source resolves
    /// to a route, and no route is ever absent.
    #[must_use]
    pub fn dispatch(&self, snapshot: &HealthSnapshot) -> DispatchPlan {
        let mut sources: Vec<&ChannelSource> = self.sources().iter().collect();
        sources.sort_by(|left, right| left.id().cmp(right.id()));

        let mut routes = Vec::new();
        let mut warnings = Vec::new();
        let mut excluded = Vec::new();

        for source in sources {
            if !source.is_active() {
                excluded.push(Exclusion {
                    source: source.id().clone(),
                    reason: "inactive",
                });
                continue;
            }
            if source.kind() == SourceType::Stream {
                excluded.push(Exclusion {
                    source: source.id().clone(),
                    reason: "stream_source_has_no_outbound_dispatch",
                });
                continue;
            }
            let target = Target::of(source);
            let Some(bridge) = source.bridge() else {
                routes.push(Route::Direct {
                    source: source.id().clone(),
                    target,
                });
                continue;
            };
            let report = snapshot.report(bridge);
            match report.state() {
                BridgeState::Healthy => routes.push(Route::Direct {
                    source: source.id().clone(),
                    target,
                }),
                BridgeState::Degraded => {
                    warnings.push(Warning {
                        source: source.id().clone(),
                        report: report.clone(),
                    });
                    routes.push(Route::Direct {
                        source: source.id().clone(),
                        target,
                    });
                }
                BridgeState::Offline | BridgeState::Unmeasured => match source.route_policy() {
                    RoutePolicy::Reroute { native } => routes.push(Route::Fallback {
                        source: source.id().clone(),
                        target,
                        from: bridge.clone(),
                        to: native.clone(),
                        because: report.state(),
                        reason: report.reason(),
                    }),
                    RoutePolicy::Refuse => routes.push(Route::Refused {
                        source: source.id().clone(),
                        target,
                        refusal: RouteRefusal::new(&report),
                    }),
                },
            }
        }

        DispatchPlan {
            channel: self.id().clone(),
            name: self.name().clone(),
            routes,
            warnings,
            excluded,
            declared: self.sources().len(),
        }
    }
}

impl fmt::Display for DispatchPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({}): {} sources, {} routes, {} refused, {} fallback, {} warnings, {} excluded",
            self.channel,
            self.name,
            self.declared,
            self.routes.len(),
            self.routes
                .iter()
                .filter(|route| !route.is_delivered())
                .count(),
            self.fallbacks(),
            self.warnings.len(),
            self.excluded.len()
        )?;
        for route in &self.routes {
            write!(f, "\n  {route}")?;
        }
        for warning in &self.warnings {
            write!(f, "\n  {warning}")?;
        }
        for exclusion in &self.excluded {
            write!(f, "\n  {exclusion}")?;
        }
        Ok(())
    }
}
