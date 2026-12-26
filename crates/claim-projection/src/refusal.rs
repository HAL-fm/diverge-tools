//! Why a projection did not happen, or why a declaration was not accepted.
//!
//! Every variant carries a stable [`code`](Refusal::code). A refusal is routed - retried, escalated
//! to whoever owns the source, or fixed by whoever wrote the declaration - and a code that moves
//! between releases is a routing table that silently stops working. A new refusal gets a new code;
//! none is renamed.
//!
//! A refusal is never an empty projection. "This identity holds nothing" and "this crate could not
//! establish what this identity holds" are different sentences, and only the first one may be
//! written by a projection.

use std::fmt;

use crate::claim::Qualifier;
use crate::principal::AttestationError;

/// Why a declaration was not accepted, or a projection did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A group, attribute, source or segment name does not have a segment's shape.
    MalformedName {
        /// Which part of a name was being read: `segment`, `group`, `attribute` or `source`.
        kind: &'static str,
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A subject identifier is not a subject identifier.
    MalformedSubject {
        /// What arrived.
        found: String,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A claim carried no attributes.
    EmptyClaim {
        /// The source whose claim it was.
        source: String,
    },
    /// The whitelist declaration cannot be read unambiguously.
    InvalidWhitelist {
        /// What is wrong with it.
        detail: String,
    },
    /// The precedence declaration is not a total order over distinct sources.
    InvalidPrecedence {
        /// What is wrong with it.
        detail: String,
    },
    /// A claim's source is not ranked by the precedence, so no merge under that precedence is
    /// total.
    UnrankedSource {
        /// The source that is not ranked, being the first such source in sorted order so that the
        /// refusal does not depend on the order the claims arrived in.
        source: String,
    },
    /// One source asserted two different values for one attribute.
    ConflictingValues {
        /// The attribute it asserted two values for.
        qualifier: Qualifier,
        /// The source that did so.
        source: String,
    },
    /// The verified principal answered two different values for one attribute.
    ContradictoryAttestation {
        /// The attribute it answered twice.
        qualifier: Qualifier,
    },
    /// The identity could not be verified, so there is no subject for an output to be about.
    AttestationFailed {
        /// The verification seam's own failure.
        problem: AttestationError,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MalformedName { .. } => "malformed_name",
            Self::MalformedSubject { .. } => "malformed_subject",
            Self::EmptyClaim { .. } => "empty_claim",
            Self::InvalidWhitelist { .. } => "invalid_whitelist",
            Self::InvalidPrecedence { .. } => "invalid_precedence",
            Self::UnrankedSource { .. } => "unranked_source",
            Self::ConflictingValues { .. } => "conflicting_values",
            Self::ContradictoryAttestation { .. } => "contradictory_attestation",
            Self::AttestationFailed { .. } => "attestation_failed",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedName {
                kind,
                found,
                problem,
            } => write!(f, "{kind} name {found:?} is not a name: {problem}"),
            Self::MalformedSubject { found, problem } => {
                write!(
                    f,
                    "subject identifier {found:?} is not an identifier: {problem}"
                )
            }
            Self::EmptyClaim { source } => write!(
                f,
                "the claim from source {source:?} carries no attributes, so it asserts nothing"
            ),
            Self::InvalidWhitelist { detail } => write!(f, "the whitelist is refused: {detail}"),
            Self::InvalidPrecedence { detail } => write!(f, "the precedence is refused: {detail}"),
            Self::UnrankedSource { source } => write!(
                f,
                "source {source:?} is not ranked by the precedence, and a precedence that does not \
                 rank every source present is not total"
            ),
            Self::ConflictingValues { qualifier, source } => write!(
                f,
                "source {source:?} states two different values for {qualifier}, and precedence \
                 ranks sources, not a source against itself"
            ),
            Self::ContradictoryAttestation { qualifier } => write!(
                f,
                "the verified principal states two different values for {qualifier}, so there is \
                 no value for it to back"
            ),
            Self::AttestationFailed { problem } => write!(
                f,
                "the identity could not be verified ({problem}), so there is no subject to project \
                 and no output to produce"
            ),
        }
    }
}

impl std::error::Error for Refusal {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::AttestationFailed { problem } => Some(problem),
            _ => None,
        }
    }
}
