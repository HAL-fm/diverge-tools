//! The fast view: what it is allowed to say, and what its saying is worth.
//!
//! [`RevocationCache`] is one read and no writing. A cache is a replica, a memo or a local table,
//! and the crate treats it as exactly that: an optimisation that can shorten a lookup and can never
//! extend a permission.
//!
//! # The asymmetry, stated once
//!
//! [`Cached::Revoked`] is useful. [`Cached::NotRevoked`] is a claim, and this crate does not read
//! claims as answers - a cache that was populated an hour ago is a cache that has not heard about
//! the revocation that landed ten minutes ago, and "not revoked" is precisely the answer that
//! stale data gets wrong in the direction that hurts. So the two are not the same kind of thing:
//! one is a reason to refuse, the other is a reason to ask somebody who knows.
//!
//! An implementation is asked about an [`Identifier`] it was handed, never about raw text, and it
//! owes one honest answer: [`Cached::Unsupported`] or a [`CacheError`] when it cannot speak to the
//! identifier, and never [`Cached::NotRevoked`] in place of a read it could not perform. A cache
//! that cannot look must say it cannot look, because the alternative is a clearance invented by a
//! component that never saw the list.
//!
//! [`CacheNote`] is how that honesty is preserved into a refusal: when the source fails too, the
//! caller is told what the cache had offered, so that "we could not reach the authority and the
//! cache was down" and "we could not reach the authority and the cache claimed a clearance" are
//! different sentences in a log rather than the same one.

use std::fmt;

use crate::Identifier;

/// A fast, possibly unreliable view of the revocation set.
///
/// # The contract
///
/// 1. **No inventing.** An answer of [`Cached::NotRevoked`] means the view holds no revocation for
///    the identifier, and nothing else. A view that could not complete a read returns a
///    [`CacheError`]; it never reports an absence it did not observe.
/// 2. **No side effects on the answer.** The view may refresh itself, but what it returns is what it
///    knew when it was asked. This crate makes no second attempt at a failed read, so a cache that
///    wants a retry owns it inside `lookup`.
/// 3. **A positive hit is a refusal.** A view that says revoked is believed on the spot, without
///    the source being consulted, so an implementation that can be wrong in that direction should
///    say [`Cached::Unsupported`] instead. A wrongly-reported revocation costs a denial; a wrongly
///    reported clearance costs the thing revocations exist to prevent.
pub trait RevocationCache {
    /// Look an identifier up in the fast view.
    ///
    /// # Errors
    ///
    /// [`CacheError`] when the view cannot be read. The caller will fall back to the durable
    /// source, so a failure here is not itself a refusal - but it is not a clearance either, and a
    /// view that cannot read must say so rather than answering [`Cached::NotRevoked`].
    fn lookup(&self, identifier: &Identifier) -> Result<Cached, CacheError>;
}

/// What a fast view says about one identifier.
///
/// Deliberately not a [`Verdict`](crate::Verdict): nothing here can become one. [`Self::NotRevoked`]
/// is the cache's opinion and carries no clearance, which is why the only way to obtain a
/// [`Clearance`](crate::Clearance) is to reach the durable source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cached {
    /// The view holds a revocation for the identifier.
    ///
    /// Trusted as it stands: refusing on the strength of a fast view fails closed.
    Revoked {
        /// The view's own reason, carried through to
        /// [`Revocation::reason`](crate::Revocation::reason).
        reason: String,
    },
    /// The view holds no revocation for the identifier, which is not evidence that there is none.
    ///
    /// This variant exists to be *refused as an answer*: it sends the lookup to the durable source
    /// exactly as [`Self::Unsupported`] and a [`CacheError`] do. It is modelled at all because a
    /// cache that says "fine" is the ordinary case, and the crate's job is to say plainly that the
    /// ordinary case is still not a clearance.
    NotRevoked,
    /// The view cannot speak to this identifier: it was never populated for it, or not for its
    /// class, or not since it was last emptied.
    ///
    /// No different from [`Self::NotRevoked`] in consequence - both ask the source - and different
    /// in what a log says afterwards.
    Unsupported,
}

impl Cached {
    /// The cache answer's stable name, for a log line.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Revoked { .. } => "revoked",
            Self::NotRevoked => "not_revoked",
            Self::Unsupported => "unsupported",
        }
    }
}

impl fmt::Display for Cached {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Revoked { reason } => write!(f, "the cache holds a revocation: {reason}"),
            Self::NotRevoked => f.write_str("the cache holds no revocation for it"),
            Self::Unsupported => f.write_str("the cache cannot answer for it"),
        }
    }
}

/// Why the fast view could not be read.
///
/// A newtype: the view is implemented outside this crate, and a file, a memo and a database have
/// nothing in common to enumerate. [`CacheError::new`] is public so an implementation can build one
/// from its own failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheError(String);

impl CacheError {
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

impl fmt::Display for CacheError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CacheError {}

/// What the cache had contributed when the lookup fell through to the source.
///
/// Carried on [`Refusal::SourceFailed`](crate::Refusal::SourceFailed) so that a failure which
/// combined "the cache claimed a clearance" with "the source is unreachable" reads differently from
/// one that combined "the cache was down" with the same outage. None of the three values is an
/// answer; they are the reasons the crate kept asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheNote {
    /// The cache claimed no revocation was held. Not evidence, and now recorded as a claim.
    NotRevoked,
    /// The cache could not speak to the identifier.
    Unsupported,
    /// The cache could not be read.
    Failed(CacheError),
}

impl CacheNote {
    /// The note's stable name, for a log line.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NotRevoked => "cache_claimed_not_revoked",
            Self::Unsupported => "cache_unsupported",
            Self::Failed(_) => "cache_failed",
        }
    }
}

impl fmt::Display for CacheNote {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRevoked => f.write_str("claimed that it held no revocation"),
            Self::Unsupported => f.write_str("no answer for this identifier at all"),
            Self::Failed(error) => write!(f, "a failed read ({error})"),
        }
    }
}
