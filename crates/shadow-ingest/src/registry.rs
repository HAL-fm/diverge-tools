//! The caller's watch list: add, remove, get, and list in a stated order.
//!
//! A registry holds the targets one deployment watches. It is caller-owned state kept in memory:
//! nothing here reads, writes or reaches for anything outside the value it holds. Adding a target
//! never dispatches a follow, a subscription or a contact request; there is no such method, and
//! [`crate::guard`] is where an action that is not a read is refused.
//!
//! # Order is stated, not incidental
//!
//! [`Registry::add`] keeps targets in a map keyed by id, and [`Registry::list`] returns them sorted
//! by creation time and then by id. The reference returned whatever its dictionary happened to hold,
//! which was insertion order, so the same set of targets listed in a different order after a
//! restart - or after an insertion the caller did not think about - and two callers comparing
//! listings disagreed about a set they agreed on. The order here depends on the targets' fields
//! only: two registries built by adding the same targets in opposite orders list them identically,
//! and the id breaks a tie on creation time by byte order rather than by arrival.
//!
//! # Refusals
//!
//! `add` refuses two things, because the id and the creation time are now the caller's: an empty id,
//! which cannot be addressed, and an id already present, which the reference silently replaced. A
//! collision is either the same target added twice or two targets that answer to one name; neither
//! is a thing to do silently.
//!
//! `remove` refuses, by returning `false`, a target that a different user owns - the reference's
//! ownership check, kept.

use std::collections::BTreeMap;
use std::fmt;

use crate::record::Source;
use crate::target::Target;

/// Something a registry refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// The target's id is empty.
    EmptyId,
    /// A target with this id is already registered.
    DuplicateId {
        /// The id that is already present.
        id: String,
    },
}

impl RegistryError {
    /// The stable code: `empty_id` or `duplicate_id`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyId => "empty_id",
            Self::DuplicateId { .. } => "duplicate_id",
        }
    }
}

impl fmt::Display for RegistryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyId => {
                formatter.write_str("empty_id: a target needs an id to be addressed by")
            }
            Self::DuplicateId { id } => {
                write!(formatter, "duplicate_id: {id} is already registered")
            }
        }
    }
}

impl std::error::Error for RegistryError {}

/// Which targets [`Registry::list`] returns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Filter<'a> {
    /// Only targets watched as this payload shape.
    pub platform: Option<Source>,
    /// Only targets filed under this channel.
    pub channel_id: Option<&'a str>,
}

impl<'a> Filter<'a> {
    /// A filter that narrows nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            platform: None,
            channel_id: None,
        }
    }

    /// The same filter, narrowed to one platform.
    #[must_use]
    pub const fn platform(mut self, platform: Source) -> Self {
        self.platform = Some(platform);
        self
    }

    /// The same filter, narrowed to one channel.
    #[must_use]
    pub const fn channel(mut self, channel_id: &'a str) -> Self {
        self.channel_id = Some(channel_id);
        self
    }
}

/// The caller's watch list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Registry {
    targets: BTreeMap<String, Target>,
}

impl Registry {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a target, trimming its handle.
    ///
    /// The handle is stored trimmed, so two registrations that differ only in surrounding
    /// whitespace are the same handle. Nothing else about the target is changed: the id and the
    /// creation time are the caller's, and `is_active`, the tags and the channels are kept as
    /// given.
    ///
    /// # Errors
    ///
    /// [`RegistryError::EmptyId`] when the id is empty, and [`RegistryError::DuplicateId`] when it is
    /// already registered.
    pub fn add(&mut self, mut target: Target) -> Result<(), RegistryError> {
        if target.id.is_empty() {
            return Err(RegistryError::EmptyId);
        }
        if self.targets.contains_key(&target.id) {
            return Err(RegistryError::DuplicateId {
                id: target.id.clone(),
            });
        }
        target.handle = target.handle.trim().to_owned();
        self.targets.insert(target.id.clone(), target);
        Ok(())
    }

    /// Remove a target if the user owns it.
    ///
    /// Returns whether a target was removed. A target owned by another user is left in place, which
    /// is the ownership check the reference made.
    pub fn remove(&mut self, user_id: u64, target_id: &str) -> bool {
        match self.targets.get(target_id) {
            Some(target) if target.user_id == user_id => {
                self.targets.remove(target_id);
                true
            }
            _ => false,
        }
    }

    /// One target by id.
    #[must_use]
    pub fn get(&self, target_id: &str) -> Option<&Target> {
        self.targets.get(target_id)
    }

    /// The active targets one user owns, in a stated total order: creation time, then id.
    ///
    /// # Order
    ///
    /// Ascending creation time, ties broken by the id's byte order. Insertion order is not a term:
    /// two registries holding the same targets list them the same way however they were built.
    #[must_use]
    pub fn list(&self, user_id: u64, filter: &Filter<'_>) -> Vec<&Target> {
        let mut selected = self
            .targets
            .values()
            .filter(|target| target.user_id == user_id && target.is_active)
            .filter(|target| {
                filter
                    .platform
                    .is_none_or(|platform| target.platform == platform)
            })
            .filter(|target| {
                filter
                    .channel_id
                    .is_none_or(|channel| target.channel_ids.iter().any(|own| own == channel))
            })
            .collect::<Vec<&Target>>();
        selected.sort_by(|left, right| {
            left.created_at
                .cmp(&right.created_at)
                .then_with(|| left.id.cmp(&right.id))
        });
        selected
    }

    /// How many targets are registered, active or not.
    #[must_use]
    pub fn len(&self) -> usize {
        self.targets.len()
    }

    /// Whether no target is registered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.targets.is_empty()
    }
}
