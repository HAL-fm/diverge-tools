//! The surface: read the fast view, and let only the authority finish the sentence.
//!
//! [`RevocationSet`] is the whole of the crate's control flow, and it is deliberately short enough
//! to read in one sitting. One match over the cache's answer either returns a revocation or produces
//! the [`CacheNote`] that says why the lookup is still going; one match over the source's answer
//! either returns a verdict or refuses.
//!
//! # Why the fallback is a structure and not a rule to remember
//!
//! The dangerous shape of this code is a `match` with a convenient `_ =>` arm, or an `if cache said
//! not revoked { return not revoked }` that reads as a fast path and is a permission granted by a
//! replica. Three things stop it here:
//!
//! 1. **The match is exhaustive over the cache's answer.** `Cached::Revoked` is the only arm that
//!    returns. The other three (the cache's clearance claim, its unsupported answer and its
//!    failure) each bind a [`CacheNote`] and fall through to the source by the same code path, so
//!    no arm lets a cache result return a verdict other than a revocation.
//! 2. **There is nowhere for a clearance to come from.** `Clearance::from_source` is crate-private
//!    and appears once in the crate, inside the [`SourceAnswer::NotRevoked`] arm. A cache answer
//!    cannot be passed to it because its argument is the source's revision, and nothing in
//!    [`Cached`] carries one.
//! 3. **A source failure is a refusal, not a fallback.** `Err` from the source becomes
//!    [`Refusal::SourceFailed`] and the function returns. There is no `unwrap_or`, no `Default`, and
//!    no branch that turns an outage into an empty set.

use std::fmt;

use crate::verdict::{Clearance, Revocation, Verdict};
use crate::{
    CacheNote, Cached, Identifier, Refusal, RevocationCache, RevocationSource, SourceAnswer,
};

/// A revocation set, looked up through a fast view and confirmed against the authority.
///
/// The two seams are the caller's: this crate holds no storage and reaches for none. Both are owned
/// by the set, so a caller who wants to keep a handle on theirs passes a reference-wrapper or reads
/// it back through [`Self::cache`] and [`Self::source`].
#[derive(Debug)]
pub struct RevocationSet<C, S> {
    cache: C,
    source: S,
}

impl<C: RevocationCache, S: RevocationSource> RevocationSet<C, S> {
    /// A set over a fast view and the authority behind it.
    #[must_use]
    pub fn new(cache: C, source: S) -> Self {
        Self { cache, source }
    }

    /// The fast view, for a caller that wants to inspect or warm it.
    #[must_use]
    pub fn cache(&self) -> &C {
        &self.cache
    }

    /// The authority, for a caller that wants to read the list directly.
    #[must_use]
    pub fn source(&self) -> &S {
        &self.source
    }

    /// Is this identifier revoked?
    ///
    /// The cache is read once. A revocation from it is the answer, and the source is not consulted
    /// at all: a fast view that says "revoked" is worth believing because believing it can only deny.
    /// Everything else the cache does - claim the identifier is clear, admit it cannot answer, or
    /// fail - is not evidence, and the source is asked. The source's revocation or clearance is the
    /// verdict; its failure is a [`Refusal`].
    ///
    /// # Errors
    ///
    /// [`Refusal::SourceFailed`] when the durable source cannot answer. Never a clearance, never a
    /// default and never an empty set: an unreachable authority has not said the identifier is safe.
    pub fn lookup(&self, identifier: &Identifier) -> Result<Verdict, Refusal> {
        // The one place a cache answer can end a lookup. Note what this arm is: a *revocation*.
        // A cache claiming a clearance would have to reach the source to become one, and it does:
        // by the only code path out of this match that continues.
        let note = match self.cache.lookup(identifier) {
            Ok(Cached::Revoked { reason }) => {
                return Ok(Verdict::Revoked(Revocation::from_cache(reason)));
            }
            Ok(Cached::NotRevoked) => CacheNote::NotRevoked,
            Ok(Cached::Unsupported) => CacheNote::Unsupported,
            Err(error) => CacheNote::Failed(error),
        };

        // Reached by all three cache outcomes above and by nothing else. The source's word is the
        // only thing that can produce a `Clearance`, and its failure is the only thing that can
        // produce a refusal from here.
        match self.source.lookup(identifier) {
            Ok(SourceAnswer::Revoked { reason }) => {
                Ok(Verdict::Revoked(Revocation::from_source(reason)))
            }
            Ok(SourceAnswer::NotRevoked { revision }) => {
                Ok(Verdict::Clear(Clearance::from_source(revision)))
            }
            Err(problem) => Err(Refusal::SourceFailed {
                cache: note,
                problem,
            }),
        }
    }
}

impl<C, S> fmt::Display for RevocationSet<C, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a revocation set: a fast view over a durable source")
    }
}
