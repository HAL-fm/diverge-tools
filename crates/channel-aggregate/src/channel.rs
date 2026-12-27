//! A compound channel: an identifier, a label, and the sources bound into it.
//!
//! A channel is a declaration. Building one checks the one thing a list of sources cannot check for
//! itself - that no two sources share an identifier - and refuses rather than keeping both, because
//! two sources under one identifier make every downstream statement about "source X" ambiguous.

use std::collections::BTreeSet;
use std::fmt;

use crate::refusal::Refusal;
use crate::source::ChannelSource;
use crate::token::{ChannelId, Name, SourceId};

/// A channel over caller-supplied sources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    id: ChannelId,
    name: Name,
    sources: Vec<ChannelSource>,
}

impl Channel {
    /// Build a channel.
    ///
    /// The sources are kept in the order they were declared, because that order is the caller's -
    /// but nothing in this crate reads it. Aggregation and routing both sort by source identifier
    /// first, so a channel built from the same sources in another order produces the same timeline,
    /// the same dispatch plan and the same renderings.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateSource`] naming the lowest-sorting duplicated identifier, so the refusal
    /// does not depend on the order the sources were declared in.
    pub fn new(id: ChannelId, name: Name, sources: Vec<ChannelSource>) -> Result<Self, Refusal> {
        let mut seen = BTreeSet::new();
        let mut duplicates = BTreeSet::new();
        for source in &sources {
            if !seen.insert(source.id().clone()) {
                duplicates.insert(source.id().clone());
            }
        }
        if let Some(source) = duplicates.into_iter().next() {
            return Err(Refusal::DuplicateSource {
                channel: id,
                source,
            });
        }
        Ok(Self { id, name, sources })
    }

    /// The channel's identifier.
    #[must_use]
    pub fn id(&self) -> &ChannelId {
        &self.id
    }

    /// The channel's label.
    #[must_use]
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// Every declared source, in declaration order.
    #[must_use]
    pub fn sources(&self) -> &[ChannelSource] {
        &self.sources
    }

    /// The source with this identifier, when the channel declares one.
    #[must_use]
    pub fn source(&self, id: &SourceId) -> Option<&ChannelSource> {
        self.sources.iter().find(|source| source.id() == id)
    }

    /// How many sources the channel declares, active or not.
    #[must_use]
    pub fn len(&self) -> usize {
        self.sources.len()
    }

    /// Whether the channel declares no source at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.id, self.name)
    }
}
