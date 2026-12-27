//! The aggregated timeline: one entry per post, one order, and a record of what is missing.
//!
//! [`Timeline::aggregate`] answers one question over a channel, a health snapshot and a pool of
//! posts: what does this channel's timeline read like, right now? It is a value, not a stream. Every
//! entry says which sources carried it and, when a bridge was not healthy, what was wrong.
//!
//! # Per source, then merged
//!
//! Each active source selects from the pool with its own scope and its own filters. A post admitted
//! by two sources is one entry, not two: the merge key is `(backend, id)`. A post admitted by no
//! source is not in the timeline at all, which is a different fact from a post that was dropped for
//! a bridge and is reported as an [`Omission`].
//!
//! # Which copy wins, when two sources carry one post
//!
//! The winner is stated, and it is not "whichever was seen first":
//!
//! 1. the copy carrying more of the optional parts wins - optional parts present, then tag count,
//!    then body length;
//! 2. on a tie in all three, the copy whose [`Post::render`] sorts lower, byte order, wins.
//!
//! The rendering covers every field, so two copies tie only when they are the same bytes, and the
//! survivor then carries the same rendering either way. The source that carried the other copy is
//! still named in [`Entry::sources`], and its annotation, if it had one, is still on the entry, so
//! losing the copy never loses the fact that another source saw the post.
//!
//! # The order
//!
//! Newest first by `published_at`, then by [`DedupeKey`] ascending byte order. The key is unique
//! within a timeline, so the order is total and no pair of entries is left to the sort's stability.
//! Two posts at the same instant are therefore ordered by their identity, not by which source or
//! which position in the pool happened to come first.
//!
//! # What is not silently missing
//!
//! A source whose bridge is offline, degraded or unmeasured is handled by its declared
//! [`OnUnavailable`] policy:
//!
//! - [`OnUnavailable::Drop`]: none of its posts are contributed, and one [`Omission`] names the
//!   source, the bridge, the state and the reason. A dropped source renders on the timeline.
//! - [`OnUnavailable::Annotate`]: its posts are contributed, and every entry it contributed carries
//!   an [`Annotation`] naming the source, the bridge, the state and the reason.
//!
//! Unmeasured is on that list on purpose. The reference let a bridge with no reading through
//! unannotated, which is the exact failure this crate exists to prevent: absence of evidence read as
//! evidence of health.
//!
//! A stream source contributes no post at all: it is a linear feed, and the reference's aggregation
//! had no arm for it either. It is a source a channel can declare and read the health of, and it is
//! named in the health summary and in the dispatch plan's exclusions - it is not a contributor of
//! posts, and treating an unscoped one as a wildcard that admits every post would make a stream the
//! widest source in the channel by accident.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::channel::Channel;
use crate::health::{BridgeReport, BridgeState, HealthSnapshot};
use crate::post::{DedupeKey, Post};
use crate::source::{ChannelSource, OnUnavailable, SourceType};
use crate::token::{BridgeId, SourceId};

/// A note on an entry: the source it came through, the bridge, and what was wrong with the bridge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotation {
    source: SourceId,
    report: BridgeReport,
}

impl Annotation {
    fn new(source: SourceId, report: BridgeReport) -> Self {
        Self { source, report }
    }

    /// The source whose bridge was not healthy.
    #[must_use]
    pub fn source(&self) -> &SourceId {
        &self.source
    }

    /// The bridge that was not healthy.
    #[must_use]
    pub fn bridge(&self) -> &BridgeId {
        self.report.bridge()
    }

    /// What the snapshot said about it.
    #[must_use]
    pub const fn state(&self) -> BridgeState {
        self.report.state()
    }

    /// What was wrong, in words: the caller's note, or the sentence saying why there is none.
    #[must_use]
    pub fn reason(&self) -> String {
        self.report.reason()
    }
}

impl fmt::Display for Annotation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "source {} arrived through bridge {}, which is reported {} ({}); the timeline may be \
             missing posts from it",
            self.source,
            self.report.bridge(),
            self.report.state(),
            self.report.reason()
        )
    }
}

/// A source that contributed nothing because its bridge was not healthy, and the policy that dropped
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Omission {
    source: SourceId,
    report: BridgeReport,
}

impl Omission {
    fn new(source: SourceId, report: BridgeReport) -> Self {
        Self { source, report }
    }

    /// The source that was dropped.
    #[must_use]
    pub fn source(&self) -> &SourceId {
        &self.source
    }

    /// The bridge that was not healthy.
    #[must_use]
    pub fn bridge(&self) -> &BridgeId {
        self.report.bridge()
    }

    /// What the snapshot said about it.
    #[must_use]
    pub const fn state(&self) -> BridgeState {
        self.report.state()
    }

    /// What was wrong, in words.
    #[must_use]
    pub fn reason(&self) -> String {
        self.report.reason()
    }
}

impl fmt::Display for Omission {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "source {} dropped: bridge {} is reported {} ({}); none of its posts are in this \
             timeline",
            self.source,
            self.report.bridge(),
            self.report.state(),
            self.report.reason()
        )
    }
}

/// One post in the timeline, with every source that carried it and every bridge warning about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    post: Post,
    sources: Vec<SourceId>,
    annotations: Vec<Annotation>,
}

impl Entry {
    fn new(post: Post, sources: Vec<SourceId>, annotations: Vec<Annotation>) -> Self {
        Self {
            post,
            sources,
            annotations,
        }
    }

    /// The post, being the winning copy when several sources carried it.
    #[must_use]
    pub fn post(&self) -> &Post {
        &self.post
    }

    /// Every source that carried this post, in identifier order.
    #[must_use]
    pub fn sources(&self) -> &[SourceId] {
        &self.sources
    }

    /// Every warning attached to it, in source identifier order.
    #[must_use]
    pub fn annotations(&self) -> &[Annotation] {
        &self.annotations
    }

    /// Whether any source arrived through a bridge that was not healthy.
    #[must_use]
    pub fn is_annotated(&self) -> bool {
        !self.annotations.is_empty()
    }
}

impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sources = self
            .sources
            .iter()
            .map(SourceId::as_str)
            .collect::<Vec<&str>>()
            .join(", ");
        write!(
            f,
            "{} {} by {} \"{}\" [sources: {sources}]",
            self.post.published_at(),
            self.post.dedupe_key(),
            self.post.author(),
            self.post.content()
        )?;
        for annotation in &self.annotations {
            write!(f, " [annotated: {annotation}]")?;
        }
        Ok(())
    }
}

/// A channel's timeline, newest first, over one snapshot and one pool of posts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Timeline {
    entries: Vec<Entry>,
    omissions: Vec<Omission>,
}

impl Timeline {
    /// Aggregate a channel's timeline.
    ///
    /// The source list and the post pool are treated as sets: the same channel and the same posts
    /// produce the same timeline however each of them is ordered. See the module documentation for
    /// the winner rule and the sort key.
    #[must_use]
    pub fn aggregate(channel: &Channel, snapshot: &HealthSnapshot, posts: &[Post]) -> Self {
        let mut sources: Vec<&ChannelSource> = channel
            .sources()
            .iter()
            .filter(|source| source.is_active() && source.kind() != SourceType::Stream)
            .collect();
        sources.sort_by(|left, right| left.id().cmp(right.id()));

        let mut candidates: BTreeMap<DedupeKey, Candidate> = BTreeMap::new();
        let mut omissions = Vec::new();

        for source in sources {
            let unavailable = source
                .bridge()
                .map(|bridge| snapshot.report(bridge))
                .filter(|report| report.state().is_unavailable());
            if let Some(report) = &unavailable
                && source.on_unavailable() == OnUnavailable::Drop
            {
                omissions.push(Omission::new(source.id().clone(), report.clone()));
                continue;
            }
            let annotation = unavailable.map(|report| Annotation::new(source.id().clone(), report));

            for post in posts {
                if !source.admits(post) {
                    continue;
                }
                candidates
                    .entry(post.dedupe_key())
                    .or_insert_with(|| Candidate::new(post.clone()))
                    .add(source.id(), annotation.clone(), post);
            }
        }

        let mut entries: Vec<Entry> = candidates.into_values().map(Candidate::finish).collect();
        entries.sort_by(|left, right| {
            right
                .post()
                .published_at()
                .cmp(&left.post().published_at())
                .then_with(|| left.post().dedupe_key().cmp(&right.post().dedupe_key()))
        });
        omissions.sort_by(|left, right| left.source().cmp(right.source()));

        Self { entries, omissions }
    }

    /// The entries, newest first.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The entry for one post identity, when the timeline holds it.
    #[must_use]
    pub fn entry(&self, key: &DedupeKey) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|entry| &entry.post().dedupe_key() == key)
    }

    /// The sources dropped because their bridge was not healthy, in source identifier order.
    #[must_use]
    pub fn omissions(&self) -> &[Omission] {
        &self.omissions
    }

    /// How many entries the timeline holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the timeline holds no entry at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl fmt::Display for Timeline {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} entries (newest first)", self.entries.len())?;
        for (index, entry) in self.entries.iter().enumerate() {
            write!(f, "\n{}. {entry}", index + 1)?;
        }
        if !self.omissions.is_empty() {
            write!(f, "\n{} sources dropped", self.omissions.len())?;
            for omission in &self.omissions {
                write!(f, "\n  {omission}")?;
            }
        }
        Ok(())
    }
}

/// One post identity while it is being merged: the winning copy so far, and everything every source
/// said about it.
#[derive(Debug, Clone)]
struct Candidate {
    post: Post,
    sources: BTreeSet<SourceId>,
    annotations: BTreeMap<SourceId, Annotation>,
}

impl Candidate {
    fn new(post: Post) -> Self {
        Self {
            post,
            sources: BTreeSet::new(),
            annotations: BTreeMap::new(),
        }
    }

    fn add(&mut self, source: &SourceId, annotation: Option<Annotation>, post: &Post) {
        self.sources.insert(source.clone());
        if let Some(annotation) = annotation {
            self.annotations.insert(source.clone(), annotation);
        }
        if candidate_wins(&self.post, post) {
            self.post = post.clone();
        }
    }

    fn finish(self) -> Entry {
        Entry::new(
            self.post,
            self.sources.into_iter().collect(),
            self.annotations.into_values().collect(),
        )
    }
}

/// Whether the candidate copy displaces the current winner. Stated once, here.
///
/// More of the optional parts first, then [`Post::canonical_cmp`]: a total order over every field,
/// presence and absence included. Two copies that compare equal there are the same post, so the
/// answer is irrelevant for them and the current copy is kept.
///
/// The comparison is deliberately not [`Post::render`]. The rendering writes an absent optional part
/// as `-`, so a post whose title is literally `-` renders exactly like one with no title and a `-`
/// elsewhere; two such copies tied on completeness and rendered identically, and the winner was
/// whichever the pool happened to present first.
fn candidate_wins(current: &Post, candidate: &Post) -> bool {
    let candidate_completeness = candidate.completeness();
    let current_completeness = current.completeness();
    if candidate_completeness != current_completeness {
        return candidate_completeness > current_completeness;
    }
    candidate.canonical_cmp(current) == Ordering::Less
}
