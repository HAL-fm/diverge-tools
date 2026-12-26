//! The authority: the list itself, and the only seam whose word this crate presents as final.
//!
//! [`RevocationSource`] is the durable store the caller supplies - a database, a signed list pulled
//! and verified elsewhere, a service that owns the truth. It is slower than the cache, it is asked
//! whenever the cache could not refuse on its own, and its two answers are the two sentences the
//! crate is able to say with confidence:
//!
//! - [`SourceAnswer::Revoked`] - the identifier is on the list.
//! - [`SourceAnswer::NotRevoked`] - the identifier is not, *as of the revision the source names*.
//!
//! The second carries the revision on purpose. A clearance is a statement about a moment in the
//! list's history, and a caller holding one for an audit wants to be able to say which revision it
//! was cleared against rather than "some time last week". The crate does not judge the revision - it
//! has no clock and no ordering over somebody else's list - it only refuses to produce a clearance
//! that does not carry the source's own word for it.
//!
//! # A failure is not an absence
//!
//! A source that cannot be read returns a [`SourceError`] and the lookup is refused
//! ([`Refusal::SourceFailed`](crate::Refusal::SourceFailed)). It must not answer
//! [`SourceAnswer::NotRevoked`] to cover an outage: the cache has already been consulted and was not
//! enough, so the two failures together would leave nothing at all behind a "not revoked", which is
//! exactly the silent empty set this crate exists to prevent.

use std::fmt;

use crate::Identifier;

/// The durable authority a revocation lookup is confirmed against.
///
/// # The contract
///
/// 1. **An answer is a statement about the list, not about the call.** [`SourceAnswer::NotRevoked`]
///    means the source held no revocation for the identifier at the revision it names.
///    [`SourceAnswer::Revoked`] means it held one.
/// 2. **Failure is a third answer.** A read that did not complete is a [`SourceError`]. There is no
///    third value of [`SourceAnswer`] for "I could not tell", because a value that a caller has to
///    remember to treat like an error is a value somebody will eventually treat like a clearance.
/// 3. **Asked once per lookup.** This crate does not retry a source. A source that wants to retry
///    inside its own read does so there, with its own timeouts, in its own error vocabulary.
pub trait RevocationSource {
    /// Ask the authority about one identifier.
    ///
    /// # Errors
    ///
    /// [`SourceError`] when the authority cannot be read. The lookup is then refused: this crate has
    /// no default, no empty set and no fallback behind the fallback.
    fn lookup(&self, identifier: &Identifier) -> Result<SourceAnswer, SourceError>;
}

/// What the durable authority says about one identifier.
///
/// The only type from which a final verdict is built: [`Clearance`](crate::Clearance) is
/// constructed in one place in this crate, and that place matches on [`Self::NotRevoked`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceAnswer {
    /// The authority holds a revocation for the identifier.
    Revoked {
        /// The authority's own reason, carried through to
        /// [`Revocation::reason`](crate::Revocation::reason).
        reason: String,
    },
    /// The authority holds no revocation for the identifier, as of `revision`.
    NotRevoked {
        /// The revision of the list this answer was read from - a version, a commit, a sequence
        /// number, whatever the source calls it. Opaque here: carried, never interpreted.
        revision: String,
    },
}

impl SourceAnswer {
    /// The answer's stable name, for a log line.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Revoked { .. } => "revoked",
            Self::NotRevoked { .. } => "not_revoked",
        }
    }
}

impl fmt::Display for SourceAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Revoked { reason } => write!(f, "revoked: {reason}"),
            Self::NotRevoked { revision } => {
                write!(f, "not revoked at revision {revision}")
            }
        }
    }
}

/// Why the durable authority could not be read.
///
/// A newtype for the same reason as [`CacheError`](crate::CacheError): the store is the caller's,
/// and its failure vocabulary is not this crate's to enumerate. [`SourceError::new`] is public so an
/// implementation can build one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceError(String);

impl SourceError {
    /// Wrap a description.
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    /// The description.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SourceError {}
