//! A revocation lookup, answered by a fast view and confirmed by the authority behind it.
//!
//! A revocation set names the identifiers that must not be acted on: a credential that was
//! withdrawn, a grant that was taken back, a key that leaked. Looking one up is a question with
//! exactly two answers worth having and a great many arrangements of words that look like answers
//! and are not. This crate exists to keep them apart.
//!
//! Two seams, both supplied by the caller:
//!
//! - [`RevocationCache`] is a fast view: a local table, a memo, a replica. Reading it is cheap and
//!   it may be wrong in every direction - it can hold nothing for an identifier, it can be unable
//!   to answer for one at all ([`Cached::Unsupported`]), and it can fail outright ([`CacheError`]).
//! - [`RevocationSource`] is the durable authority: the list itself. It is slower, it can fail too,
//!   and it is the only thing whose answer this crate will present as final.
//!
//! [`RevocationSet::lookup`] reads the cache first and answers with a [`Verdict`] or a [`Refusal`].
//!
//! # The rule: a cache that did not answer is not evidence
//!
//! A cache that says "revoked" is believed. Refusing on the strength of a fast view fails closed:
//! the cost of being wrong is a request that was fine being denied, and the identifier is about to
//! be put to the authority anyway by whoever can afford to ask. So a positive hit short-circuits -
//! the source is not even consulted - and that is the whole of what a cache is allowed to decide.
//!
//! Every other thing a cache can do is *not* an answer:
//!
//! | the cache | what this crate does |
//! |---|---|
//! | [`Cached::Revoked`] | answers [`Verdict::Revoked`], with [`Evidence::Cache`] |
//! | [`Cached::NotRevoked`] | asks the source: a cache's clearance is its own opinion |
//! | [`Cached::Unsupported`] | asks the source: the cache never had this identifier |
//! | `Err(CacheError)` | asks the source: a read that failed said nothing |
//!
//! The second row is the trap this crate is built around, and the bottom two are the same trap
//! wearing different clothes. A cache answering "not revoked" is answering from what it has seen,
//! and what it has seen is a replica of a list that may have moved since. A cache that cannot
//! answer, or that fails, has said nothing at all. Reading either as permission is how a withdrawn
//! credential keeps working: the view is stale, or the view is down, and the caller acts on a "no"
//! that nobody gave.
//!
//! # Made hard to get wrong
//!
//! [`Verdict::Clear`] cannot be built from a cache answer. [`Clearance`] has a private field, no
//! public constructor, and no conversion from [`Cached`]; the only code in this crate that builds
//! one is the fallback inside [`RevocationSet::lookup`], in the arm where the durable source
//! answered [`SourceAnswer::NotRevoked`]. "Not revoked" is a sentence only the authority can say,
//! so it arrives in a type only the authority's answer can produce, and the two cache failure modes
//! and the cache's own clearance claim all reach that one arm because they reach it by the same
//! single path.
//!
//! # When the source fails too
//!
//! [`Refusal::SourceFailed`]: an explicit error carrying the source's own message and a
//! [`CacheNote`] recording what the cache had contributed before the fallback. The caller gets a
//! refusal and no verdict. There is no default, no empty set and no "assume not revoked" - an
//! operator who cannot reach the authority has not been told the identifier is safe, and this crate
//! will not write that sentence on the authority's behalf.
//!
//! # No clock, no ambient authority
//!
//! No time in the API and no time in the crate: nothing here expires, and nothing decides anything
//! by when it ran. No file, socket or environment is touched; both stores are the caller's
//! implementations of the two traits, passed in. That is also why the tests are deterministic and
//! why the same run happens under an emulated aarch64 as on the host.
//!
//! # Example
//!
//! ```
//! use revocation_set::{
//!     CacheError, Cached, Identifier, RevocationCache, RevocationSet, RevocationSource,
//!     SourceAnswer, SourceError, Verdict,
//! };
//!
//! /// The fast view. Note that it can return an opinion and cannot return a clearance.
//! struct Table;
//!
//! impl RevocationCache for Table {
//!     fn lookup(&self, identifier: &Identifier) -> Result<Cached, CacheError> {
//!         if identifier.as_str() == "key-9" {
//!             return Ok(Cached::Revoked {
//!                 reason: "leaked".to_owned(),
//!             });
//!         }
//!         Ok(Cached::NotRevoked)
//!     }
//! }
//!
//! /// The authority. Its word is the one that counts.
//! struct List;
//!
//! impl RevocationSource for List {
//!     fn lookup(&self, identifier: &Identifier) -> Result<SourceAnswer, SourceError> {
//!         if identifier.as_str() == "key-1" {
//!             return Ok(SourceAnswer::Revoked {
//!                 reason: "withdrawn".to_owned(),
//!             });
//!         }
//!         Ok(SourceAnswer::NotRevoked {
//!             revision: "rev-7".to_owned(),
//!         })
//!     }
//! }
//!
//! let set = RevocationSet::new(Table, List);
//! let key_1 = Identifier::parse("key-1").expect("an identifier");
//! let key_2 = Identifier::parse("key-2").expect("an identifier");
//! let key_9 = Identifier::parse("key-9").expect("an identifier");
//!
//! // The cache had nothing; the authority had it.
//! match set.lookup(&key_1) {
//!     Ok(Verdict::Revoked(revocation)) => assert_eq!(revocation.reason(), "withdrawn"),
//!     other => panic!("expected a revocation from the source: {other:?}"),
//! }
//! // The cache claimed a clearance; the authority confirmed it, and only the authority can.
//! match set.lookup(&key_2) {
//!     Ok(Verdict::Clear(clearance)) => assert_eq!(clearance.revision(), "rev-7"),
//!     other => panic!("expected a clearance from the source: {other:?}"),
//! }
//! // The cache said revoked, and was believed without the source being asked.
//! assert!(matches!(set.lookup(&key_9), Ok(Verdict::Revoked(_))));
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod cache;
pub mod lookup;
pub mod source;
pub mod verdict;

pub use cache::{CacheError, CacheNote, Cached, RevocationCache};
pub use lookup::RevocationSet;
pub use source::{RevocationSource, SourceAnswer, SourceError};
pub use verdict::{Clearance, Evidence, Revocation, Verdict};

/// The longest identifier this crate accepts.
pub const MAX_IDENTIFIER_LEN: usize = 255;

/// The identifier a revocation is looked up by.
///
/// Validated once, at the boundary, so that both seams are only ever handed something that can be
/// a key: not empty, not whitespace, no control character, no non-ASCII byte, no unbounded length.
/// Compared byte for byte and never normalised - two identifiers that differ by a case or a space
/// are two identifiers, because folding them together is how an implementation clears something
/// nobody cleared.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Identifier(String);

impl Identifier {
    /// Read an identifier, refusing anything that is not one.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedIdentifier`] naming the problem: empty, longer than
    /// [`MAX_IDENTIFIER_LEN`] bytes, a character that is not printable ASCII, or a leading or
    /// trailing `/`.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        let problem = if text.is_empty() {
            Some("the identifier is empty")
        } else if text.len() > MAX_IDENTIFIER_LEN {
            Some("the identifier is longer than 255 bytes")
        } else if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
            Some("the identifier holds whitespace, a control character or a non-ASCII byte")
        } else if text.starts_with('/') || text.ends_with('/') {
            Some("the identifier begins or ends with '/'")
        } else {
            None
        };
        match problem {
            Some(problem) => Err(Refusal::MalformedIdentifier {
                found: text.to_owned(),
                problem,
            }),
            None => Ok(Self(text.to_owned())),
        }
    }

    /// The identifier as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a lookup did not produce a verdict.
///
/// Every variant carries a stable [`code`](Self::code). A refusal is routed - retried, dead-lettered,
/// escalated to whoever owns the authority - and a code that moves between releases is a routing
/// table that silently stops working. A new refusal gets a new code; none is renamed.
///
/// A refusal is not a clearance and not a revocation: it means the crate could not establish either,
/// so a caller has no permission to act on it. `Err` here is the honest third outcome, and it is the
/// only one this crate will give when the authority cannot be reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The identifier was not an identifier.
    MalformedIdentifier {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// The durable source could not answer, so nothing could be established.
    SourceFailed {
        /// What the cache had contributed before the fallback.
        cache: CacheNote,
        /// The source's own failure.
        problem: SourceError,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MalformedIdentifier { .. } => "malformed_identifier",
            Self::SourceFailed { .. } => "source_failed",
        }
    }

    /// What the cache had contributed, when the refusal came from the fallback.
    ///
    /// `None` for a malformed identifier: that is refused before either seam is asked, so neither
    /// one has said anything to report.
    #[must_use]
    pub fn cache_note(&self) -> Option<&CacheNote> {
        match self {
            Self::MalformedIdentifier { .. } => None,
            Self::SourceFailed { cache, .. } => Some(cache),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedIdentifier { found, problem } => {
                write!(f, "identifier {found:?} is not an identifier: {problem}")
            }
            Self::SourceFailed { cache, problem } => write!(
                f,
                "the durable source could not answer ({problem}); the cache had {cache}, and a \
                 cache that did not answer is not evidence of a clearance"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
