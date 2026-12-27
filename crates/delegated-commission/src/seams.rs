//! The four things this crate does not do itself.
//!
//! A decision needs a signature check, a ledger, a usage count and a group membership lookup. None
//! of them is performed here: each arrives behind a trait the caller implements, so the crate has no
//! environment, no socket, no file, no clock and no key of its own.
//!
//! # An unavailable source is a refusal
//!
//! Every source returns a `Result`. An error is reported as its own refusal -
//! [`Refusal::LedgerUnavailable`](crate::Refusal::LedgerUnavailable),
//! [`Refusal::UsageUnavailable`](crate::Refusal::UsageUnavailable),
//! [`Refusal::MembershipUnavailable`](crate::Refusal::MembershipUnavailable) - and never as an
//! allow. A source that could not answer says nothing about whether the commission holds, so the
//! answer is no.
//!
//! # Token verification is somebody else's work
//!
//! This crate takes claims that are already accepted as coming from the token they arrived in. It
//! checks only the commission's own signature, which is what stops the naming inside the token
//! being edited. Verifying the token itself, its issuer, its audience and its lifetime is the
//! adapter's seam, not this one.

use std::fmt;

use crate::keys::PublicKey;
use crate::row::CommissionRow;

/// Checks a signature over message bytes with one public key.
///
/// There is no signature implementation in this crate and none in this workspace. A caller with an
/// Ed25519 implementation implements this trait over it and passes it to
/// [`ClaimVerifier`](crate::ClaimVerifier). Returning `false` for a signature that does not verify
/// is the whole contract; an implementation that cannot answer must also return `false`, because a
/// commission is never accepted on an unanswered question.
pub trait Verifier {
    /// Whether `signature` is this key's signature over `message`.
    fn verify(&self, key: &PublicKey, message: &[u8], signature: &[u8]) -> bool;
}

/// The commission ledger: a row by identifier, and the rows for a live-lease lookup.
pub trait CommissionLedger {
    /// The row a claim names, or `None` when no row has that identifier.
    ///
    /// # Errors
    ///
    /// [`Unavailable`] when the ledger could not be read. This is a refusal, never an absence.
    fn row(&self, uid: &str) -> Result<Option<CommissionRow>, Unavailable>;

    /// Every row for an agent, a grantor and an act class, revoked and expired ones included.
    ///
    /// The crate applies the liveness rule itself so the boundary is testable in one place; a source
    /// that filters early is still correct as long as it keeps `lease_expires_at > now` and the
    /// revocation rule, but it cannot be checked by this crate's tests.
    ///
    /// # Errors
    ///
    /// [`Unavailable`] when the ledger could not be read.
    fn leases(
        &self,
        actor: &str,
        granted_by: &str,
        act: &str,
    ) -> Result<Vec<CommissionRow>, Unavailable>;
}

/// How much a commission has already used of an act's daily cap.
pub trait UsageCounter {
    /// The uses already counted for one commission and one act.
    ///
    /// Counted per commission, not per person: the reference keyed its count by the person, so a
    /// person's own uses and every other commission that person granted shared one budget. That is
    /// gotcha 5. A counter that cannot count returns [`Unavailable`], which refuses.
    ///
    /// # Errors
    ///
    /// [`Unavailable`] when the count could not be read.
    fn counted(&self, commission_uid: &str, action: &str) -> Result<u64, Unavailable>;
}

/// The group memberships a person holds, as the deployment's membership paths.
pub trait GroupMembership {
    /// Every membership path the person holds.
    ///
    /// # Errors
    ///
    /// [`Unavailable`] when membership could not be read. A scope that needs membership is then
    /// refused rather than assumed to cover.
    fn groups_of(&self, person: &str) -> Result<Vec<String>, Unavailable>;
}

/// A source that could not answer.
///
/// The reason is for the caller's log. It never reaches a decision: the refusal code is fixed by
/// which source failed, so a source cannot talk its way into an allow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unavailable {
    reason: String,
}

impl Unavailable {
    /// Record why a source could not answer.
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }

    /// The recorded reason.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }
}

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "source unavailable: {}", self.reason)
    }
}

impl std::error::Error for Unavailable {}
