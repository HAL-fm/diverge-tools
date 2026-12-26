//! The verified principal: the only place a backed value comes from.
//!
//! Verification is not this crate's job and not its business. It happens behind
//! [`PrincipalAttestation`], a seam the caller implements, and whatever that seam answers is treated
//! as the verified identity's own statement about itself. That is the boundary this crate needs: the
//! claims a caller *supplies* arrive as [`crate::Claim`]s, which are untrusted input, and the
//! attributes a principal *holds* arrive from the seam, which is where the caller has already decided
//! who the identity is.
//!
//! A [`Held`] attribute is one of those statements: a qualifier and a value. The crate reads them
//! once per projection, keeps them keyed by qualifier, and consults them for exactly one decision -
//! whether a derived assertion may be admitted.
//!
//! # Fail closed
//!
//! - The seam failing is [`crate::Refusal::AttestationFailed`] and the projection produces nothing.
//!   A projection is about a verified identity; if the identity could not be verified there is no
//!   subject for the output to be about, and an empty output would read as "this identity holds
//!   nothing", which is a different and untrue sentence.
//! - The seam answering two different values for one qualifier is
//!   [`crate::Refusal::ContradictoryAttestation`]. The principal gets to say what it holds, but not
//!   two things at once.
//! - There is no default, no empty attestation and no way to skip the seam. A caller who wants to
//!   project has to say who the identity is.

use std::collections::BTreeMap;
use std::fmt;

use crate::Refusal;
use crate::SubjectId;
use crate::claim::{Qualifier, Value};

/// One attribute the verified principal itself holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    qualifier: Qualifier,
    value: Value,
}

impl Held {
    /// An attribute the principal holds, with its value.
    #[must_use]
    pub const fn new(qualifier: Qualifier, value: Value) -> Self {
        Self { qualifier, value }
    }

    /// The attribute the principal holds.
    #[must_use]
    pub const fn qualifier(&self) -> &Qualifier {
        &self.qualifier
    }

    /// The value the principal holds for it.
    #[must_use]
    pub const fn value(&self) -> &Value {
        &self.value
    }
}

/// Why an identity could not be verified.
///
/// The seam's own words, carried through so a refusal can be routed to whoever owns the
/// verification rather than being flattened into "denied".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttestationError {
    message: String,
}

impl AttestationError {
    /// A verification failure, in the seam's own words.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// What went wrong.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for AttestationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AttestationError {}

/// The seam a verified principal arrives through.
///
/// The implementation is the caller's verification: it decides who a subject is and answers with the
/// attributes that identity holds. This crate never asks it whether something is *true* in the
/// abstract, only what the identity holds, and it asks once per projection.
///
/// # Errors
///
/// [`AttestationError`] when the identity could not be verified. The projection then refuses with
/// [`crate::Refusal::AttestationFailed`] and no output is produced.
pub trait PrincipalAttestation {
    /// The attributes the principal holds for a subject.
    ///
    /// # Errors
    ///
    /// [`AttestationError`] when the identity could not be verified.
    fn held_attributes(&self, subject: &SubjectId) -> Result<Vec<Held>, AttestationError>;
}

/// The principal's answer, keyed by attribute.
///
/// Crate-private: it exists so the seam is read once and consulted by lookup, and so that the
/// answer can be checked for self-contradiction before anything is projected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Attestation {
    held: BTreeMap<Qualifier, Value>,
}

impl Attestation {
    /// Read the seam's answer into a lookup, refusing a principal that contradicts itself.
    ///
    /// # Errors
    ///
    /// [`Refusal::ContradictoryAttestation`] when two held attributes share a qualifier and differ
    /// in value. Repeating the same qualifier at the same value is one answer, and is accepted.
    pub(crate) fn new(entries: Vec<Held>) -> Result<Self, Refusal> {
        let mut held: BTreeMap<Qualifier, Value> = BTreeMap::new();
        for entry in entries {
            if let Some(existing) = held.get(&entry.qualifier) {
                if existing != &entry.value {
                    return Err(Refusal::ContradictoryAttestation {
                        qualifier: entry.qualifier,
                    });
                }
                continue;
            }
            held.insert(entry.qualifier, entry.value);
        }
        Ok(Self { held })
    }

    /// The value the principal holds for a qualifier, when it holds one.
    pub(crate) fn value_of(&self, qualifier: &Qualifier) -> Option<&Value> {
        self.held.get(qualifier)
    }
}
