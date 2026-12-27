//! A source bound into a compound channel: what it selects, and what it declares about failure.
//!
//! A source is a declaration, not a connection. It names one identifier, one label, one kind, the
//! posts it is allowed to contribute, and - separately for the read path and the write path - what
//! the channel does when the bridge in front of it is not well.
//!
//! # Selection is scope plus filters
//!
//! A source contributes a post when the post is in the source's scope (its backend, its bridge, its
//! community, each declared or absent) **and** passes the source's filters. Filters are per source
//! and there is no global one: two sources in one channel select two different intersections, which
//! is the whole reason a channel is compound.
//!
//! # The four filters
//!
//! | filter | selects |
//! |---|---|
//! | tags | a post carrying at least one declared tag, compared ignoring ASCII case |
//! | minimum score | a post whose score is at least the declared value |
//! | epistemic states | a post whose asserted state is one of the declared ones |
//! | bots only | a post whose author is a bot |
//!
//! An absent filter selects everything it could have narrowed. A *declared empty* epistemic list is
//! the same as an absent one, and so is a declared empty tag list: neither has ever meant "select
//! nothing", and reading it that way would quietly empty a source.
//!
//! # Two declared policies, because they are two decisions
//!
//! [`OnUnavailable`] is what the read path does with a post that arrived through a bridge that is not
//! healthy: keep it and annotate it, or drop it and record the omission. [`RoutePolicy`] is what the
//! write path does with a dispatch destined for a bridge that is not healthy: reroute it to a native
//! backend, or refuse it. Both are the source's to declare, there is no global switch, and there is
//! no default: [`ChannelSource::new`] takes both.

use std::fmt;

use crate::post::{Epistemic, Post};
use crate::token::{Backend, BridgeId, Community, Name, SourceId, Tag};

/// The category of feed a source is.
///
/// The kind is a label and one routing fact: a [`SourceType::Stream`] source carries no outbound
/// dispatch, so the dispatch plan excludes it and says so. Nothing else in this crate branches on
/// the kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SourceType {
    /// A federated feed.
    Federated,
    /// A read-only follow of an account elsewhere.
    Shadow,
    /// A linear stream or a camera.
    Stream,
    /// A trace of an agent's steps.
    AgentTrace,
}

impl SourceType {
    /// The kind's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Federated => "federated",
            Self::Shadow => "shadow",
            Self::Stream => "stream",
            Self::AgentTrace => "agent_trace",
        }
    }
}

impl fmt::Display for SourceType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the read path does with posts that arrived through a bridge that is not healthy.
///
/// There is no third value and no default. A channel that has not decided is refused at construction
/// rather than being given one of these silently: dropping is a completeness claim and annotating is
/// a caveat, and a reader is owed the one the operator meant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OnUnavailable {
    /// Drop every post from that source, and record the omission on the timeline.
    Drop,
    /// Keep the posts, and annotate each entry with what was wrong.
    Annotate,
}

impl OnUnavailable {
    /// The policy's stable name: `"drop"` or `"annotate"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Drop => "drop",
            Self::Annotate => "annotate",
        }
    }
}

impl fmt::Display for OnUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What the write path does with a dispatch destined for a bridge that is not healthy.
///
/// Offline and unmeasured both take this path. A rerouted dispatch names the native backend that
/// carries it instead; a refused dispatch names the bridge and what was wrong with it. Neither
/// silently drops the dispatch, because a dispatch that reached no backend and reported no refusal
/// is a message an operator believes was delivered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoutePolicy {
    /// Carry the dispatch through a native backend instead.
    Reroute {
        /// The native backend that carries it.
        native: Backend,
    },
    /// Refuse the dispatch, naming the bridge and its state.
    Refuse,
}

impl RoutePolicy {
    /// A policy that reroutes to a native backend.
    #[must_use]
    pub fn rerouting(native: Backend) -> Self {
        Self::Reroute { native }
    }

    /// The policy's stable name: `"reroute"` or `"refuse"`.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Reroute { .. } => "reroute",
            Self::Refuse => "refuse",
        }
    }
}

impl fmt::Display for RoutePolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reroute { native } => write!(f, "reroute to {native}"),
            Self::Refuse => f.write_str("refuse"),
        }
    }
}

/// The narrowing filters a source declares.
///
/// Built with [`Filters::none`] and narrowed with the builder methods. Each method declares one
/// filter; an undeclared filter narrows nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filters {
    tags: Vec<Tag>,
    min_score: Option<i64>,
    epistemic: Vec<Epistemic>,
    bots_only: bool,
}

impl Filters {
    /// No filter at all: every post in the source's scope is contributed.
    #[must_use]
    pub const fn none() -> Self {
        Self {
            tags: Vec::new(),
            min_score: None,
            epistemic: Vec::new(),
            bots_only: false,
        }
    }

    /// Admit a post carrying at least one of these tags.
    #[must_use]
    pub fn tagging(mut self, tags: Vec<Tag>) -> Self {
        self.tags = tags;
        self
    }

    /// Admit a post whose score is at least this value. A negative value is a real threshold.
    #[must_use]
    pub fn scoring_at_least(mut self, score: i64) -> Self {
        self.min_score = Some(score);
        self
    }

    /// Admit a post whose asserted epistemic state is one of these.
    #[must_use]
    pub fn asserting(mut self, states: Vec<Epistemic>) -> Self {
        self.epistemic = states;
        self
    }

    /// Admit only posts whose author is a bot.
    #[must_use]
    pub fn bots_only(mut self) -> Self {
        self.bots_only = true;
        self
    }

    /// The tags this source admits, any of.
    #[must_use]
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// The minimum score, when one is declared.
    #[must_use]
    pub const fn min_score(&self) -> Option<i64> {
        self.min_score
    }

    /// The epistemic states this source admits, any of.
    #[must_use]
    pub fn epistemic(&self) -> &[Epistemic] {
        &self.epistemic
    }

    /// Whether only bot posts are admitted.
    #[must_use]
    pub const fn is_bots_only(&self) -> bool {
        self.bots_only
    }

    /// Whether a post passes the filters. Scope is checked separately, by the source.
    #[must_use]
    pub fn admits(&self, post: &Post) -> bool {
        if let Some(minimum) = self.min_score
            && post.score() < minimum
        {
            return false;
        }
        if !self.epistemic.is_empty()
            && !post
                .epistemic()
                .is_some_and(|state| self.epistemic.contains(&state))
        {
            return false;
        }
        if self.bots_only && !post.is_bot() {
            return false;
        }
        if !self.tags.is_empty()
            && !post
                .tags()
                .iter()
                .any(|tag| self.tags.iter().any(|declared| declared.matches(tag)))
        {
            return false;
        }
        true
    }
}

/// One feed or stream bound into a compound channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSource {
    id: SourceId,
    name: Name,
    kind: SourceType,
    backend: Option<Backend>,
    bridge: Option<BridgeId>,
    community: Option<Community>,
    filters: Filters,
    on_unavailable: OnUnavailable,
    route: RoutePolicy,
    active: bool,
}

impl ChannelSource {
    /// A source, with the two failure policies the channel is not allowed to leave undecided.
    #[must_use]
    pub fn new(
        id: SourceId,
        name: Name,
        kind: SourceType,
        on_unavailable: OnUnavailable,
        route: RoutePolicy,
    ) -> Self {
        Self {
            id,
            name,
            kind,
            backend: None,
            bridge: None,
            community: None,
            filters: Filters::none(),
            on_unavailable,
            route,
            active: true,
        }
    }

    /// Contribute only posts from this backend.
    #[must_use]
    pub fn of_backend(mut self, backend: Backend) -> Self {
        self.backend = Some(backend);
        self
    }

    /// Replace the source's kind.
    ///
    /// A kind is a label and one routing fact - a stream carries no outbound dispatch - so replacing
    /// it changes nothing about selection. It exists so a fixture, or a caller assembling a source
    /// from parts, can say what the feed is without rebuilding the declaration.
    #[must_use]
    pub fn of_kind(mut self, kind: SourceType) -> Self {
        self.kind = kind;
        self
    }

    /// Contribute only posts that arrived through this bridge.
    #[must_use]
    pub fn through(mut self, bridge: BridgeId) -> Self {
        self.bridge = Some(bridge);
        self
    }

    /// Contribute only posts from this community.
    #[must_use]
    pub fn in_community(mut self, community: Community) -> Self {
        self.community = Some(community);
        self
    }

    /// Narrow the source with these filters.
    #[must_use]
    pub fn filtered_by(mut self, filters: Filters) -> Self {
        self.filters = filters;
        self
    }

    /// Declare the source inactive. An inactive source contributes nothing and routes nothing, and
    /// the health summary names it rather than counting it either way.
    #[must_use]
    pub fn inactive(mut self) -> Self {
        self.active = false;
        self
    }

    /// The source's identifier.
    #[must_use]
    pub fn id(&self) -> &SourceId {
        &self.id
    }

    /// The source's label.
    #[must_use]
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// The source's kind.
    #[must_use]
    pub const fn kind(&self) -> SourceType {
        self.kind
    }

    /// The backend this source is scoped to, when it declares one.
    #[must_use]
    pub fn backend(&self) -> Option<&Backend> {
        self.backend.as_ref()
    }

    /// The bridge in front of this source, when it declares one.
    #[must_use]
    pub fn bridge(&self) -> Option<&BridgeId> {
        self.bridge.as_ref()
    }

    /// The community this source is scoped to, when it declares one.
    #[must_use]
    pub fn community(&self) -> Option<&Community> {
        self.community.as_ref()
    }

    /// The filters this source declares.
    #[must_use]
    pub fn filters(&self) -> &Filters {
        &self.filters
    }

    /// What the read path does when the bridge is not healthy.
    #[must_use]
    pub const fn on_unavailable(&self) -> OnUnavailable {
        self.on_unavailable
    }

    /// What the write path does when the bridge is not healthy.
    #[must_use]
    pub fn route_policy(&self) -> &RoutePolicy {
        &self.route
    }

    /// Whether the source is active.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.active
    }

    /// Whether the post is in this source's scope and passes its filters.
    ///
    /// Scope is what the source binds: a post from another backend, through another bridge, or in
    /// another community is not this source's post and is not judged by this source's filters. The
    /// comparison is exact, because two communities that differ by a case are two communities.
    #[must_use]
    pub fn admits(&self, post: &Post) -> bool {
        if let Some(backend) = &self.backend
            && post.backend() != backend
        {
            return false;
        }
        if let Some(bridge) = &self.bridge
            && post.bridge() != Some(bridge)
        {
            return false;
        }
        if let Some(community) = &self.community
            && post.community() != Some(community)
        {
            return false;
        }
        self.filters.admits(post)
    }
}

impl fmt::Display for ChannelSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} ({}, {})",
            self.id, self.name, self.kind, self.on_unavailable
        )?;
        if let Some(bridge) = &self.bridge {
            write!(f, " via {bridge}")?;
        }
        if !self.active {
            write!(f, " [inactive]")?;
        }
        Ok(())
    }
}
