//! The participant registry: who exists, what status they hold, and which grants they carry.
//!
//! A [`ParticipantRegistry`] is the source of truth for identity, and it is a seam: the crate declares
//! the trait and ships an in-memory implementation for tests and single-process deployments. A caller
//! with a database, a directory service or a file of records implements it once and gets the same gate
//! behaviour, because the gate asks exactly one question -- "is there a record for this id?" -- and reads
//! nothing else from it.
//!
//! # What the registry does not decide
//!
//! It does not authorise, and it does not resolve an actor. It reports a record or reports nothing.
//! [`Standing`] is a fact about the record, and the gate is what refuses anything not
//! [`Standing::Active`]. That split is deliberate: an implementation that returned `None` for a
//! suspended participant would collapse "this person is suspended" into "nobody has ever heard of this
//! person", and the two refusals need to stay distinguishable in a log.
//!
//! # No ambient authority
//!
//! An implementation may read whatever its deployment gives it -- that is the point of the seam -- but
//! the trait as declared takes nothing but an id. No environment variable is read here, no path is
//! resolved here, and the in-memory implementation holds its records in a map the caller built.

use std::collections::BTreeMap;

use crate::trimmed;

/// The status a participant record carries.
///
/// The comparison is case-sensitive and exact, because a status is a word a registry wrote rather than
/// something to be interpreted. `Active` is the only status that authorises anything; every other
/// value, including one this crate has no name for, is inactive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Standing {
    /// The participant may act, subject to grants.
    Active,
    /// Access is paused; the record exists and grants nothing.
    Suspended,
    /// Access was withdrawn.
    Revoked,
    /// A status this crate does not name.
    ///
    /// Reading it as inactive is the fail-closed choice: a registry that grows a new status -- `pending`,
    /// `probation`, a typo -- must not thereby hand out authority the crate has never been taught to
    /// recognise.
    Unrecognised,
}

impl Standing {
    /// Every status, in the order a report should list them.
    pub const ALL: [Self; 4] = [
        Self::Active,
        Self::Suspended,
        Self::Revoked,
        Self::Unrecognised,
    ];

    /// The standing a status word names.
    ///
    /// Unknown words are [`Standing::Unrecognised`], not an error: a registry's vocabulary is allowed to
    /// be larger than this crate's, and the refusal that follows says so by naming the word it could not
    /// read.
    #[must_use]
    pub fn from_status(status: &str) -> Self {
        match trimmed(status) {
            "active" => Self::Active,
            "suspended" => Self::Suspended,
            "revoked" => Self::Revoked,
            _ => Self::Unrecognised,
        }
    }

    /// The status word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Suspended => "suspended",
            Self::Revoked => "revoked",
            Self::Unrecognised => "unrecognised",
        }
    }

    /// Whether this status permits the participant to act.
    ///
    /// Only [`Standing::Active`] does. Written as a method rather than a comparison at each call site so
    /// the one place that decides is the one place a reviewer reads.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Active)
    }
}

impl std::fmt::Display for Standing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One participant record: an id, a status, and the grants it carries.
///
/// `grants` holds grant strings as the registry wrote them, untrimmed, because a grant that carries
/// stray whitespace should be visible in a refusal rather than silently repaired. Coverage is decided by
/// [`crate::covers`], which trims at the point of comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// The id the record is filed under.
    pub id: String,
    /// The status the record carries.
    pub standing: Standing,
    /// The grant strings the record carries.
    pub grants: Vec<String>,
}

impl Participant {
    /// An active participant with no grants.
    ///
    /// No grants is a real state: a participant can be registered before it is given anything to do,
    /// and the gate refuses it with [`crate::Refusal::MissingGrant`] rather than treating "nothing listed" as
    /// "everything allowed".
    #[must_use]
    pub fn active(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            standing: Standing::Active,
            grants: Vec::new(),
        }
    }

    /// The same record with a different status.
    #[must_use]
    pub fn with_standing(mut self, standing: Standing) -> Self {
        self.standing = standing;
        self
    }

    /// The same record with these grants, replacing whatever it carried.
    #[must_use]
    pub fn with_grants<I, G>(mut self, grants: I) -> Self
    where
        I: IntoIterator<Item = G>,
        G: Into<String>,
    {
        self.grants = grants.into_iter().map(Into::into).collect();
        self
    }

    /// The same record with one more grant.
    #[must_use]
    pub fn granting(mut self, grant: impl Into<String>) -> Self {
        self.grants.push(grant.into());
        self
    }
}

/// A registry of participant records.
///
/// Implementations return the record, or `None` when there is none. They must not refuse on the basis of
/// standing -- see the module docs -- and they must be total: no panics, no clocks, no lookups that depend
/// on the order a caller happens to ask.
///
/// A record for an inactive participant must still be returned. The gate is what refuses it, and the
/// refusal is what names the status.
pub trait ParticipantRegistry {
    /// The record filed under `id`, or `None`.
    fn participant(&self, id: &str) -> Option<&Participant>;
}

/// A registry that holds its records in memory.
///
/// This is the default implementation the tests use, and it is also a legitimate deployment for a
/// single-process service whose participant set arrives as configuration. Aliases are supported so a
/// deployment can express the source's prefix-stripping as data rather than as an implicit rule inside
/// the gate: `declare_alias("urn:diverge:agent:sparky", "sparky")` makes a producer id arriving with its
/// namespace resolve to the record filed under the bare id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InMemoryRegistry {
    participants: BTreeMap<String, Participant>,
    aliases: BTreeMap<String, String>,
}

impl InMemoryRegistry {
    /// A registry holding these records.
    ///
    /// A later record with the same id replaces an earlier one, so the last declaration wins -- the same
    /// rule a map insert follows, stated here so it is not a surprise.
    #[must_use]
    pub fn new<I>(participants: I) -> Self
    where
        I: IntoIterator<Item = Participant>,
    {
        let mut registry = Self::default();
        for participant in participants {
            registry.declare(participant);
        }
        registry
    }

    /// A registry holding one record.
    #[must_use]
    pub fn with(participant: Participant) -> Self {
        let mut registry = Self::default();
        registry.declare(participant);
        registry
    }

    /// Add or replace a record.
    pub fn declare(&mut self, participant: Participant) {
        self.participants
            .insert(participant.id.clone(), participant);
    }

    /// Add or replace a record, for chaining.
    #[must_use]
    pub fn declaring(mut self, participant: Participant) -> Self {
        self.declare(participant);
        self
    }

    /// Point `alias` at the record filed under `id`.
    ///
    /// One hop only: an alias is not followed to another alias. A chain would make the resolution depend
    /// on the order aliases were declared, and a naming translation that can loop is not one a reviewer
    /// can check by eye.
    #[must_use]
    pub fn declare_alias(mut self, alias: impl Into<String>, id: impl Into<String>) -> Self {
        self.aliases.insert(alias.into(), id.into());
        self
    }

    /// The ids this registry files records under.
    pub fn ids(&self) -> impl Iterator<Item = &str> {
        self.participants.keys().map(String::as_str)
    }

    /// How many records this registry holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.participants.len()
    }

    /// Whether this registry holds no records.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.participants.is_empty()
    }
}

impl ParticipantRegistry for InMemoryRegistry {
    fn participant(&self, id: &str) -> Option<&Participant> {
        let key = id.trim();
        let key = self.aliases.get(key).map_or(key, String::as_str);
        self.participants.get(key)
    }
}
