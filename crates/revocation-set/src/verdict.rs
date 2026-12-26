//! The two answers worth having, and the one type that cannot be arrived at by accident.
//!
//! A [`Verdict`] is either a [`Revocation`] or a [`Clearance`], and the difference between them is
//! not symmetry for its own sake:
//!
//! - A revocation can come from either seam. Nothing bad happens if a fast view is wrong in that
//!   direction - a denial is recoverable, and the identifier the caller was about to act on is
//!   exactly the one under suspicion.
//! - A clearance can only come from the durable source. [`Clearance`] has a private field and no
//!   public constructor, so a caller cannot write one down, and this crate builds one in exactly one
//!   place: the arm of [`RevocationSet::lookup`](crate::RevocationSet::lookup) that matched
//!   [`SourceAnswer::NotRevoked`](crate::SourceAnswer::NotRevoked). There is no `From<Cached>`, no
//!   `From<bool>` and no `Default`, so "the cache said it was fine" has no path to a
//!   [`Verdict::Clear`] at all.
//!
//! [`Evidence`] records which seam spoke, so an operator reading a decision afterwards can tell a
//! cheap answer from an authoritative one without reconstructing the call.

use std::fmt;

/// What a lookup established.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The identifier is revoked. Do not act on it.
    Revoked(Revocation),
    /// The identifier is not revoked, as the durable source answered on this call.
    Clear(Clearance),
}

impl Verdict {
    /// Whether this verdict refuses.
    ///
    /// A convenience for logging and routing. It is not the decision path: a caller that needs the
    /// clearance - to cite the revision it was granted at, or to prove one was given at all - has to
    /// match, because that is the only way the type hands one over.
    #[must_use]
    pub fn is_revoked(&self) -> bool {
        matches!(self, Self::Revoked(_))
    }

    /// The revocation, when there is one.
    #[must_use]
    pub fn revocation(&self) -> Option<&Revocation> {
        match self {
            Self::Revoked(revocation) => Some(revocation),
            Self::Clear(_) => None,
        }
    }

    /// The clearance, when the durable source gave one.
    #[must_use]
    pub fn clearance(&self) -> Option<&Clearance> {
        match self {
            Self::Revoked(_) => None,
            Self::Clear(clearance) => Some(clearance),
        }
    }

    /// The seam whose answer this verdict is.
    #[must_use]
    pub fn evidence(&self) -> Evidence {
        match self {
            Self::Revoked(revocation) => revocation.evidence(),
            Self::Clear(_) => Evidence::Source,
        }
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Revoked(revocation) => write!(f, "{revocation}"),
            Self::Clear(clearance) => write!(f, "{clearance}"),
        }
    }
}

/// A revocation, and which seam reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revocation {
    reason: String,
    evidence: Evidence,
}

impl Revocation {
    /// A revocation the fast view reported.
    #[must_use]
    pub(crate) fn from_cache(reason: String) -> Self {
        Self {
            reason,
            evidence: Evidence::Cache,
        }
    }

    /// A revocation the durable source reported.
    #[must_use]
    pub(crate) fn from_source(reason: String) -> Self {
        Self {
            reason,
            evidence: Evidence::Source,
        }
    }

    /// Why the identifier is on the list, in the reporting seam's own words.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// Which seam reported it.
    #[must_use]
    pub fn evidence(&self) -> Evidence {
        self.evidence
    }
}

impl fmt::Display for Revocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "revoked ({}): {}", self.evidence.as_str(), self.reason)
    }
}

/// A clearance: the durable source's statement that an identifier is not on the list.
///
/// The field is private and there is no public constructor. That is the whole of the type's job:
/// "not revoked" is an answer only the authority can give, so it arrives in a value only the
/// authority's answer can produce.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clearance {
    revision: String,
}

impl Clearance {
    /// A clearance built from the durable source's own answer.
    ///
    /// Crate-private on purpose. Its one caller is the fallback in
    /// [`RevocationSet::lookup`](crate::RevocationSet::lookup), in the arm that matched
    /// [`SourceAnswer::NotRevoked`](crate::SourceAnswer::NotRevoked); no cache answer, no default and
    /// no conversion reaches it.
    #[must_use]
    pub(crate) fn from_source(revision: String) -> Self {
        Self { revision }
    }

    /// The revision of the list the source answered from.
    ///
    /// Opaque to this crate: carried so that a clearance can be cited rather than asserted.
    #[must_use]
    pub fn revision(&self) -> &str {
        &self.revision
    }
}

impl fmt::Display for Clearance {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "not revoked, as the source answered at revision {}",
            self.revision
        )
    }
}

/// Which seam a verdict came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    /// The fast view, on a positive hit. Believed because refusing on it fails closed.
    Cache,
    /// The durable authority: the only seam that can clear an identifier.
    Source,
}

impl Evidence {
    /// The seam's stable name, for a log line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cache => "cache",
            Self::Source => "source",
        }
    }
}

impl fmt::Display for Evidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
