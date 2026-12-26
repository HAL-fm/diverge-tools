//! `claim-lineage` -- claims that supersede one another, and the lineage they form.
//!
//! A claim is a statement somebody made about a subject at a time. Claims get superseded: a later
//! claim says something better, or something different, about the same subject. Three things go wrong
//! in the usual way of storing that, and this crate is built around not getting them wrong.
//!
//! * **The old claim is overwritten.** A row updated in place loses what was said, so an audit that
//!   reads it later reads the newest claim's version of history. Here a claim is never rewritten and
//!   never deleted: [`Lineage::append`] only adds, a successor names its predecessor, and a superseded
//!   claim stays exactly as it was recorded.
//! * **Superseded is treated as wrong.** One flag for "not the current claim" cannot say whether a
//!   newer claim speaks or whether the claim was withdrawn, and those are different facts. A
//!   superseded claim was true when it was made and remains valid history; a revoked claim was
//!   withdrawn. [`Status`] carries the two facts separately.
//! * **A fork is resolved by picking one.** Two claims that both supersede the same predecessor are
//!   both current, and taking the first, the newest or the highest identifier invents a winner that
//!   nothing in the record chose. [`Lineage::resolve`] answers [`Resolution::Forked`] and
//!   [`ForkReport`] names the claims, so the decision is the caller's and never this crate's.
//!
//! # The shapes
//!
//! - A [`Claim`] is one record: an identifier, the subject it is about, the statement, the instant it
//!   was recorded at, and the identifier of the claim it supersedes, if any.
//! - A [`Revocation`] is a separate record that withdraws one claim, with a coded reason and the
//!   instant it was withdrawn. It is not a field on a claim, because nothing is written into a claim
//!   after it is recorded.
//! - A [`Lineage`] holds the claims and the revocations and enforces the rules between them.
//! - A [`Status`] is the standing of one claim: [`Status::superseded`] and [`Status::revoked`], two
//!   flags set by two different kinds of record, plus [`Status::current`] and
//!   [`Status::valid_history`] derived from them.
//! - A [`ForkReport`] is the answer for one subject: the current claims, and every group of two or
//!   more current claims that share a predecessor, each named as a [`Fork`].
//!
//! Behind all of them is one seam: [`ClaimStore`], two methods - load the lineage at a revision, save
//! it conditionally on that revision - with [`MemoryStore`] as the in-memory implementation and
//! [`Claims`] as the surface that loads, applies and commits.
//!
//! # Supersession and revocation are not one flag
//!
//! Supersession is a fact about a **link**: a claim is superseded when another claim in the lineage
//! names it as its predecessor. Nothing is written into the superseded claim to say so, so the fact
//! cannot be un-said by editing it either. Revocation is a fact about a **record of its own**:
//! [`Lineage::revoke`] appends a [`Revocation`] naming the claim.
//!
//! Because they are two facts, the four combinations all exist and all mean what they say:
//!
//! ```text
//! superseded  revoked   status code             what it means
//!     no         no     current                 this claim speaks
//!    yes         no     superseded              a newer claim speaks; this one is valid history
//!     no        yes     revoked                 this claim was withdrawn, and nothing replaced it
//!    yes        yes     superseded_and_revoked  a newer claim speaks and this one was withdrawn
//! ```
//!
//! A revoked claim can still be superseded, and a superseded claim can still be revoked: neither
//! operation is refused for it, because both are true things that happened. What neither operation
//! does is touch the other's flag.
//!
//! One consequence is stated rather than discovered: when a successor is itself revoked, the claim it
//! superseded stays superseded and the subject reports [`Resolution::NoCurrent`]. Falling back to the
//! predecessor would be a rewrite of the record - it would say the predecessor speaks again because
//! its successor was withdrawn - so it is not done, and the honest answer is that no claim speaks.
//!
//! # A fork is reported
//!
//! [`Lineage::resolve`] answers three things and no fourth: exactly one current claim
//! ([`Resolution::Current`]), two or more ([`Resolution::Forked`], carrying the report), or a subject
//! whose claims are all superseded or revoked ([`Resolution::NoCurrent`]). A subject nothing is
//! recorded about is [`Refusal::UnknownSubject`] rather than an empty resolution, because "nobody said
//! anything" and "somebody said something that no longer speaks" are different answers.
//!
//! A fork is grouped by the predecessor its members share, so "both supersede the same predecessor"
//! is one fork over that predecessor. Current claims that supersede nothing - competing first claims
//! about one subject - are one fork with no predecessor, because leaving them out would resolve them
//! by omission.
//!
//! # What fails closed
//!
//! - **A missing predecessor** - [`Refusal::UnknownPredecessor`]. A link to a claim the lineage does
//!   not hold is not repaired by creating the predecessor, and not ignored.
//! - **A link across subjects** - [`Refusal::CrossSubjectLink`]. The subject is compared byte for
//!   byte: not trimmed, not case-folded, not normalised. A successor about another subject starts a
//!   new lineage rather than continuing this one.
//! - **A cycle** - [`Refusal::Cycle`]. A claim naming itself is refused by [`Lineage::append`], and a
//!   longer cycle is refused by [`Lineage::assemble`], which is the door a set of records read from
//!   elsewhere comes through.
//! - **A second claim under one identifier, a second revocation of one claim** -
//!   [`Refusal::DuplicateClaim`], [`Refusal::DuplicateRevocation`]. A record is append-only, so a
//!   duplicate is not an update.
//! - **A statement that says nothing** - [`Refusal::InvalidStatement`]: empty, whitespace only,
//!   carrying a control character, or longer than [`STATEMENT_MAX_BYTES`].
//! - **A malformed identifier, name or instant** - [`Refusal::EmptyField`],
//!   [`Refusal::InvalidToken`], [`Refusal::InvalidName`], [`Refusal::InvalidTimestamp`].
//! - **A lost write** - [`Refusal::Conflict`]. The store is a compare-and-swap seam: two writers that
//!   raced produce one winner and one refusal, never one silent overwrite.
//!
//! # No ambient authority
//!
//! No clock, no environment, no socket, no filesystem, no `unsafe`. Instants arrive as parameters and
//! are checked for shape; the store is whatever the caller passes in. That is what lets the same
//! tests run under qemu on arm64.
//!
//! ```
//! use claim_lineage::{Claim, Claims, MemoryStore, Resolution};
//!
//! # fn main() -> Result<(), claim_lineage::Refusal> {
//! let claims = Claims::new(MemoryStore::new());
//! claims.record(Claim::new("c1", "subject-1", "the gate is open", "2026-12-26T10:00:00Z")?)?;
//! claims.record(Claim::superseding(
//!     "c1",
//!     "c2",
//!     "subject-1",
//!     "the gate is closed",
//!     "2026-12-26T11:00:00Z",
//! )?)?;
//!
//! // The superseded claim is still recorded, and still valid history.
//! let superseded = claims.standing("c1")?;
//! assert!(superseded.superseded());
//! assert!(!superseded.revoked());
//! assert!(superseded.valid_history());
//! assert_eq!(claims.recorded("c1")?.statement(), "the gate is open");
//!
//! // One current claim, so the subject resolves to it.
//! assert!(matches!(claims.resolve("subject-1")?, Resolution::Current(_)));
//!
//! // A second successor of the same predecessor forks the subject, and is reported.
//! claims.record(Claim::superseding(
//!     "c1",
//!     "c3",
//!     "subject-1",
//!     "the gate is ajar",
//!     "2026-12-26T12:00:00Z",
//! )?)?;
//! let resolution = claims.resolve("subject-1")?;
//! assert!(matches!(resolution, Resolution::Forked(_)));
//! # Ok(())
//! # }
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod claim;
pub mod lineage;
pub mod store;

mod time;

pub use claim::{Claim, Revocation};
pub use lineage::{Fork, ForkReport, Lineage, Resolution, Status};
pub use store::{ClaimStore, Claims, LineageRevision, MemoryStore, StoreError};

/// The longest identifier this crate accepts, in bytes.
///
/// A claim identifier is a key in a map and appears in every log line about that claim, and a subject
/// identifier is what a report is keyed by. A cap keeps a store from being filled with one enormous
/// identifier and keeps a listing readable.
pub const IDENTIFIER_MAX_BYTES: usize = 128;

/// The longest name (a revocation reason) this crate accepts, in bytes.
pub const NAME_MAX_BYTES: usize = 63;

/// The longest statement this crate accepts, in bytes.
pub const STATEMENT_MAX_BYTES: usize = 512;

/// Why an operation was refused.
///
/// Every variant carries a stable [`code`](Self::code): a refusal is read by a caller that has to route
/// it - retry, report, ask a person - and a code that moves between releases is a routing table that
/// silently stops working. A new refusal gets a new code; none is renamed.
///
/// A refusal is never a maybe. It means the lineage holds nothing it did not already hold, so the
/// caller has no permission to act on the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A required string was empty or whitespace only.
    EmptyField(String),
    /// An identifier was empty, carried whitespace or a control character, or was too long.
    InvalidToken {
        /// The field the token was in.
        field: String,
        /// The token itself.
        token: String,
    },
    /// A name (a revocation reason) was not a lowercase slug.
    InvalidName {
        /// What kind of name it was, for the message.
        kind: String,
        /// The name itself.
        name: String,
    },
    /// An instant was not an RFC 3339 timestamp with a real date, a real time and an offset.
    InvalidTimestamp {
        /// The field the instant was in.
        field: String,
        /// The text itself.
        text: String,
        /// The first thing wrong with it.
        problem: &'static str,
    },
    /// A statement said nothing, carried a control character, or said more than the bound allows.
    InvalidStatement {
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A claim identifier the lineage already holds was recorded again.
    ///
    /// A claim is append-only: a second claim under one identifier would be an edit of the first one,
    /// which is the rewrite this crate cannot express.
    DuplicateClaim(String),
    /// A successor named a predecessor the lineage does not hold.
    UnknownPredecessor {
        /// The claim that carried the link.
        successor: String,
        /// The identifier it named.
        predecessor: String,
    },
    /// A successor named a predecessor recorded against another subject.
    CrossSubjectLink {
        /// The claim that carried the link.
        successor: String,
        /// The identifier it named.
        predecessor: String,
        /// The subject the successor is about.
        successor_subject: String,
        /// The subject the predecessor is about.
        predecessor_subject: String,
    },
    /// A link closed a chain back on itself.
    Cycle {
        /// The subject the cycle was found under.
        subject: String,
        /// The identifiers of the cycle in link order, starting and ending at the same claim.
        path: Vec<String>,
    },
    /// A claim identifier nothing in the lineage holds was asked about, or revoked.
    UnknownClaim(String),
    /// A subject nothing in the lineage holds was asked about.
    UnknownSubject(String),
    /// A claim that was already withdrawn was withdrawn again.
    DuplicateRevocation(String),
    /// Another write landed first, so this one was not applied.
    Conflict,
    /// The store behind the lineage could not be read or written.
    Store(StoreError),
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyField(_) => "empty_field",
            Self::InvalidToken { .. } => "invalid_token",
            Self::InvalidName { .. } => "invalid_name",
            Self::InvalidTimestamp { .. } => "invalid_timestamp",
            Self::InvalidStatement { .. } => "invalid_statement",
            Self::DuplicateClaim(_) => "duplicate_claim",
            Self::UnknownPredecessor { .. } => "unknown_predecessor",
            Self::CrossSubjectLink { .. } => "cross_subject_link",
            Self::Cycle { .. } => "cycle",
            Self::UnknownClaim(_) => "unknown_claim",
            Self::UnknownSubject(_) => "unknown_subject",
            Self::DuplicateRevocation(_) => "duplicate_revocation",
            Self::Conflict => "conflict",
            Self::Store(_) => "store_failure",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField(field) => {
                write!(
                    f,
                    "the required field {field:?} is empty or whitespace only"
                )
            }
            Self::InvalidToken { field, token } => write!(
                f,
                "{field} {token:?} is not a non-empty printable ASCII token of at most \
                 {IDENTIFIER_MAX_BYTES} bytes with no spaces"
            ),
            Self::InvalidName { kind, name } => write!(
                f,
                "the {kind} {name:?} is not a lowercase slug of at most {NAME_MAX_BYTES} bytes"
            ),
            Self::InvalidTimestamp {
                field,
                text,
                problem,
            } => write!(
                f,
                "{field} {text:?} is not an RFC 3339 timestamp: {problem}"
            ),
            Self::InvalidStatement { problem } => write!(f, "the statement is refused: {problem}"),
            Self::DuplicateClaim(id) => write!(
                f,
                "a claim {id} is already held; a claim is append-only and is never rewritten, so a \
                 later claim is a new record beside it"
            ),
            Self::UnknownPredecessor {
                successor,
                predecessor,
            } => write!(
                f,
                "the claim {successor} supersedes {predecessor}, which the lineage does not hold; a \
                 link must resolve rather than create its predecessor"
            ),
            Self::CrossSubjectLink {
                successor,
                predecessor,
                successor_subject,
                predecessor_subject,
            } => write!(
                f,
                "the claim {successor} is about {successor_subject:?} and supersedes {predecessor}, \
                 which is about {predecessor_subject:?}; a successor must share its predecessor's \
                 subject exactly"
            ),
            Self::Cycle { subject, path } => write!(
                f,
                "a supersession cycle on subject {subject:?}: {}",
                path.join(" -> ")
            ),
            Self::UnknownClaim(id) => {
                write!(f, "no claim {id} in the lineage; a reference must resolve")
            }
            Self::UnknownSubject(subject) => {
                write!(f, "no claim about subject {subject:?} in the lineage")
            }
            Self::DuplicateRevocation(id) => write!(
                f,
                "the claim {id} was already withdrawn; a second revocation would make when and why \
                 ambiguous, so it is refused"
            ),
            Self::Conflict => f.write_str(
                "another write landed first, so this one was not applied; reload and record again",
            ),
            Self::Store(error) => write!(f, "the lineage could not be used: {error}"),
        }
    }
}

impl std::error::Error for Refusal {}

impl From<StoreError> for Refusal {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

/// Refuse an empty required string, naming the field.
pub(crate) fn require(field: &str, value: &str) -> Result<(), Refusal> {
    if value.trim().is_empty() {
        Err(Refusal::EmptyField(field.to_owned()))
    } else {
        Ok(())
    }
}

/// Refuse a token that is not a printable ASCII identifier: non-empty, no whitespace, bounded.
pub(crate) fn check_token(field: &str, token: &str) -> Result<(), Refusal> {
    require(field, token)?;
    let valid = token.len() <= IDENTIFIER_MAX_BYTES
        && token.bytes().all(|byte| (0x21..=0x7e).contains(&byte));
    if valid {
        Ok(())
    } else {
        Err(Refusal::InvalidToken {
            field: field.to_owned(),
            token: token.to_owned(),
        })
    }
}

/// Refuse a name that is not a lowercase slug: `[a-z0-9][a-z0-9._-]*`, bounded.
pub(crate) fn check_name(kind: &str, name: &str) -> Result<(), Refusal> {
    require(kind, name)?;
    let mut bytes = name.bytes();
    let starts_well = bytes
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit());
    let rest_well = bytes.all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
    });
    if starts_well && rest_well && name.len() <= NAME_MAX_BYTES {
        Ok(())
    } else {
        Err(Refusal::InvalidName {
            kind: kind.to_owned(),
            name: name.to_owned(),
        })
    }
}
