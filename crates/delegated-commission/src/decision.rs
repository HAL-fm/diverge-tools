//! The decision: no commission, accepted under the row's terms, or refused with one code.
//!
//! # Three answers, not two
//!
//! A caller that carries no commission is not refused. It simply is not acting under a commission,
//! and [`Decision::Uncommissioned`] says so: the caller goes on under whatever authority its roles
//! already gave it. That is different from [`Decision::Refused`], which says a commission was
//! presented and does not hold. A claim that is present but cannot be read is a refusal
//! ([`Refusal::Unreadable`]), never an absence - gotcha 4 - because otherwise a malformed claim
//! would silently skip the narrowing the token was supposed to carry.
//!
//! # The ladder
//!
//! Each step refuses with one code, and an earlier step always wins:
//!
//! 1. no claim at all - no decision; nothing below runs.
//! 2. no readable claim, or a claim with no identifier - [`Refusal::Unreadable`].
//! 3. the signature does not cover the naming under any honoured key - [`Refusal::Unsigned`].
//! 4. no ledger row for the named identifier - [`Refusal::Unknown`]. A missing row is never a pass:
//!    the reference skipped its scope check when the row was missing (gotcha 6).
//! 5. the row is revoked - [`Refusal::Revoked`].
//! 6. `lease_expires_at <= now` - [`Refusal::Expired`].
//! 7. the row names a different agent or grantor than the claim - [`Refusal::Mismatch`].
//!    The caller's agent identity must equal the row's agent too: the reference compared the row with
//!    the claim and never with the agent actually acting (gotcha 3).
//! 8. the row was granted by somebody other than the calling person - [`Refusal::NotYours`].
//! 9. the act list does not cover the act - [`Refusal::DoesNotCover`]. An empty act list covers
//!    nothing (gotcha 2).
//! 10. a cap is named for the act and counted use has reached it - [`Refusal::DailyCap`]. The cap is
//!     an integer per act, counted per commission, and zero admits nothing (gotcha 5).
//! 11. the row's scope does not reach the object - [`Refusal::ScopeDoesNotCover`].
//! 12. otherwise [`Decision::Accepted`], with the row's terms.
//!
//! The scope step is the reference's publish-time check, which ran after enforcement and is kept
//! there. It is only performed when the request names an object; an act that names none, like a
//! review, is governed by the row's acts and caps alone.
//!
//! # Terms come from the row
//!
//! The claim's act list is signed content and is never consulted for a decision. A claim that lists
//! fewer acts than the row does not narrow it, and a claim that lists more does not widen it. The
//! signature protects the naming, the ledger decides the terms.

use crate::claim::{Claim, ClaimVerifier};
use crate::keys::{KeyRing, SignatureScheme};
use crate::row::{CommissionRow, live_leases};
use crate::scope::{GroupVocabulary, ObjectRef};
use crate::seams::{CommissionLedger, GroupMembership, UsageCounter};

/// The party presenting the claim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// The person the token speaks for. This is the grantor whose commission may be used.
    pub handle: String,
    /// The agent the token speaks as, when the token is delegated.
    ///
    /// A commission is authority delegated to an agent, so a caller with no agent identity cannot
    /// act under one; the decision refuses it as [`Refusal::Mismatch`]. The reference never looked at
    /// this field when enforcing a commission (gotcha 3).
    pub actor: Option<String>,
}

impl Caller {
    /// A person acting for themselves.
    pub fn person(handle: impl Into<String>) -> Self {
        Self {
            handle: handle.into(),
            actor: None,
        }
    }

    /// An agent acting on a person's behalf.
    pub fn agent(handle: impl Into<String>, actor: impl Into<String>) -> Self {
        Self {
            handle: handle.into(),
            actor: Some(actor.into()),
        }
    }
}

/// The commission field the caller's token carried.
///
/// The adapter reads the token and classifies the field into these three states. It has to: a field
/// that is present but is not an object is not the same fact as a field that is absent, and the
/// reference collapsed the two into "no commission" (gotcha 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delegation {
    /// The token carried no commission field at all.
    Absent,
    /// The token carried a commission field that could not be read: not JSON, not an object, or no
    /// identifier in it.
    Unreadable,
    /// A readable claim, with the signature exactly as it arrived on the wire.
    Claim {
        /// The claim's fields.
        claim: Claim,
        /// The signature, in the form [`SignatureScheme`] expects.
        signature: String,
    },
}

impl Delegation {
    /// A readable claim with its signature.
    pub fn claim(claim: Claim, signature: impl Into<String>) -> Self {
        Self::Claim {
            claim,
            signature: signature.into(),
        }
    }
}

/// What a decision is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommissionRequest<'a> {
    /// The act being attempted, in the deployment's vocabulary.
    pub action: &'a str,
    /// The caller's clock, in epoch seconds.
    pub now: i64,
    /// The object the act is about, when it names one.
    pub object: Option<ObjectRef<'a>>,
}

impl<'a> CommissionRequest<'a> {
    /// A request for an act at an instant, naming no object.
    pub const fn new(action: &'a str, now: i64) -> Self {
        Self {
            action,
            now,
            object: None,
        }
    }

    /// Name the object the act is about.
    #[must_use]
    pub const fn on(mut self, object: ObjectRef<'a>) -> Self {
        self.object = Some(object);
        self
    }
}

/// Which row term disagreed with the claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Term {
    /// The agent: the row's actor against the claim's actor, or against the agent actually acting.
    Actor,
    /// The grantor: the row's grantor against the claim's `on_behalf_of`.
    Grantor,
}

/// Why a commission was refused.
///
/// Each variant is one code. The codes are the contract; the payload is for a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A commission field was present but could not be read, or named no commission.
    Unreadable,
    /// The signature does not cover the claim under any honoured key.
    Unsigned,
    /// The ledger has no row for the identifier the claim names.
    Unknown {
        /// The identifier the claim named.
        uid: String,
    },
    /// The commission was revoked. Revocation wins over expiry.
    Revoked {
        /// The identifier of the revoked commission.
        uid: String,
    },
    /// The lease expired at or before the caller's instant.
    Expired {
        /// The identifier of the expired commission.
        uid: String,
        /// When the lease expired.
        lease_expires_at: i64,
        /// The caller's instant.
        now: i64,
    },
    /// A row term disagrees with the claim, or the caller is not the agent the row names.
    Mismatch {
        /// The term that disagreed.
        term: Term,
    },
    /// The commission was granted by somebody other than the calling person.
    NotYours,
    /// The row's act list does not cover the act.
    DoesNotCover {
        /// The act that was requested.
        action: String,
    },
    /// The act's daily cap has been reached.
    DailyCap {
        /// The act that was requested.
        action: String,
        /// The cap the row names.
        cap: u64,
        /// The counted use.
        used: u64,
    },
    /// The row's scope does not reach the object.
    ScopeDoesNotCover,
    /// The ledger could not be read.
    LedgerUnavailable,
    /// The usage counter could not be read.
    UsageUnavailable,
    /// Group membership could not be read.
    MembershipUnavailable,
}

impl Refusal {
    /// The stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unreadable => "unreadable",
            Self::Unsigned => "unsigned",
            Self::Unknown { .. } => "unknown",
            Self::Revoked { .. } => "revoked",
            Self::Expired { .. } => "expired",
            Self::Mismatch { .. } => "mismatch",
            Self::NotYours => "not_yours",
            Self::DoesNotCover { .. } => "does_not_cover",
            Self::DailyCap { .. } => "daily_cap",
            Self::ScopeDoesNotCover => "scope_does_not_cover",
            Self::LedgerUnavailable => "ledger_unavailable",
            Self::UsageUnavailable => "usage_unavailable",
            Self::MembershipUnavailable => "membership_unavailable",
        }
    }
}

/// A commission that holds, with the row terms it was accepted under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    /// The ledger identifier.
    pub uid: String,
    /// The agent, from the row.
    pub actor: String,
    /// The grantor, from the row.
    pub granted_by: String,
    /// The act that was accepted.
    pub action: String,
    /// The row's expiry, so a caller can see the lease it acted under.
    pub lease_expires_at: i64,
    /// The act's daily cap, when the row names one and it was counted.
    pub cap: Option<u64>,
}

/// What the gate decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// No commission was presented: no decision was taken and none was needed.
    Uncommissioned,
    /// A commission holds, under the row's terms.
    Accepted(Accepted),
    /// A commission was presented and refused.
    Refused(Refusal),
}

impl Decision {
    /// The shape's name: `"uncommissioned"`, `"accepted"` or `"refused"`.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Uncommissioned => "uncommissioned",
            Self::Accepted(_) => "accepted",
            Self::Refused(_) => "refused",
        }
    }

    /// Whether a commission was accepted.
    #[must_use]
    pub const fn is_accepted(&self) -> bool {
        matches!(self, Self::Accepted(_))
    }

    /// Whether a commission was refused.
    #[must_use]
    pub const fn is_refused(&self) -> bool {
        matches!(self, Self::Refused(_))
    }

    /// Whether no commission was presented at all.
    #[must_use]
    pub const fn is_uncommissioned(&self) -> bool {
        matches!(self, Self::Uncommissioned)
    }

    /// The refusal's stable code, when this decision is a refusal.
    #[must_use]
    pub fn code(&self) -> Option<&'static str> {
        self.refusal().map(Refusal::code)
    }

    /// The refusal, when this decision is one.
    #[must_use]
    pub const fn refusal(&self) -> Option<&Refusal> {
        match self {
            Self::Refused(refusal) => Some(refusal),
            _ => None,
        }
    }

    /// The acceptance, when this decision is one.
    #[must_use]
    pub const fn accepted(&self) -> Option<&Accepted> {
        match self {
            Self::Accepted(accepted) => Some(accepted),
            _ => None,
        }
    }

    const fn refused(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

/// The four seams and the two pieces of configuration a decision needs.
///
/// A gate borrows its sources; it owns nothing and reads nothing ambient. Build it once per request
/// or keep it for the life of a process, as the caller prefers.
pub struct Gate<'a> {
    ledger: &'a dyn CommissionLedger,
    usage: &'a dyn UsageCounter,
    membership: &'a dyn GroupMembership,
    verifier: ClaimVerifier<'a>,
    vocabulary: &'a GroupVocabulary,
}

impl<'a> Gate<'a> {
    /// Wire the seams together.
    #[must_use]
    pub fn new(
        ledger: &'a dyn CommissionLedger,
        usage: &'a dyn UsageCounter,
        membership: &'a dyn GroupMembership,
        verifier: ClaimVerifier<'a>,
        vocabulary: &'a GroupVocabulary,
    ) -> Self {
        Self {
            ledger,
            usage,
            membership,
            verifier,
            vocabulary,
        }
    }

    /// Convenience constructor for the common case: a ring, a scheme and a signature implementation.
    #[must_use]
    pub fn with_verifier(
        ledger: &'a dyn CommissionLedger,
        usage: &'a dyn UsageCounter,
        membership: &'a dyn GroupMembership,
        ring: &'a KeyRing,
        scheme: &'a SignatureScheme,
        verifier: &'a dyn crate::seams::Verifier,
        vocabulary: &'a GroupVocabulary,
    ) -> Self {
        Self::new(
            ledger,
            usage,
            membership,
            ClaimVerifier::new(ring, scheme, verifier),
            vocabulary,
        )
    }

    /// Decide one act, under one carried commission.
    ///
    /// See the module documentation for the ladder and for why an earlier refusal wins.
    #[must_use]
    pub fn decide(
        &self,
        delegation: &Delegation,
        caller: &Caller,
        request: &CommissionRequest<'_>,
    ) -> Decision {
        let (claim, signature) = match delegation {
            Delegation::Absent => return Decision::Uncommissioned,
            Delegation::Unreadable => return Decision::refused(Refusal::Unreadable),
            Delegation::Claim { claim, signature } => (claim, signature),
        };
        if claim.uid.is_empty() {
            return Decision::refused(Refusal::Unreadable);
        }
        if !self.verifier.verify(claim, signature) {
            return Decision::refused(Refusal::Unsigned);
        }
        let row = match self.ledger.row(&claim.uid) {
            Ok(Some(row)) => row,
            Ok(None) => {
                return Decision::refused(Refusal::Unknown {
                    uid: claim.uid.clone(),
                });
            }
            Err(_) => return Decision::refused(Refusal::LedgerUnavailable),
        };
        if row.revoked_at.is_some() {
            return Decision::refused(Refusal::Revoked {
                uid: row.uid.clone(),
            });
        }
        if row.lease_expires_at <= request.now {
            return Decision::refused(Refusal::Expired {
                uid: row.uid.clone(),
                lease_expires_at: row.lease_expires_at,
                now: request.now,
            });
        }
        if row.actor != claim.actor {
            return Decision::refused(Refusal::Mismatch { term: Term::Actor });
        }
        if row.granted_by != claim.on_behalf_of {
            return Decision::refused(Refusal::Mismatch {
                term: Term::Grantor,
            });
        }
        if caller.actor.as_deref() != Some(row.actor.as_str()) {
            return Decision::refused(Refusal::Mismatch { term: Term::Actor });
        }
        if row.granted_by != caller.handle {
            return Decision::refused(Refusal::NotYours);
        }
        if !row.permits(request.action) {
            return Decision::refused(Refusal::DoesNotCover {
                action: request.action.to_owned(),
            });
        }
        let mut cap = None;
        if let Some(limit) = row.cap_for(request.action) {
            let used = match self.usage.counted(&row.uid, request.action) {
                Ok(used) => used,
                Err(_) => return Decision::refused(Refusal::UsageUnavailable),
            };
            if used >= limit {
                return Decision::refused(Refusal::DailyCap {
                    action: request.action.to_owned(),
                    cap: limit,
                    used,
                });
            }
            cap = Some(limit);
        }
        if let Some(object) = request.object {
            let mut covered = row.scope.covers(&object, &[], self.vocabulary);
            if !covered && row.scope.requires_membership(&object) {
                let held = match self.membership.groups_of(&caller.handle) {
                    Ok(held) => held,
                    Err(_) => return Decision::refused(Refusal::MembershipUnavailable),
                };
                covered = row.scope.covers(&object, &held, self.vocabulary);
            }
            if !covered {
                return Decision::refused(Refusal::ScopeDoesNotCover);
            }
        }
        Decision::Accepted(Accepted {
            uid: row.uid,
            actor: row.actor,
            granted_by: row.granted_by,
            action: request.action.to_owned(),
            lease_expires_at: row.lease_expires_at,
            cap,
        })
    }

    /// The live leases for an agent, a grantor and an act class, newest expiry first.
    ///
    /// # Errors
    ///
    /// [`Refusal::LedgerUnavailable`] when the ledger could not be read.
    pub fn live_leases(
        &self,
        actor: &str,
        granted_by: &str,
        act: &str,
        now: i64,
    ) -> Result<Vec<CommissionRow>, Refusal> {
        let rows = self
            .ledger
            .leases(actor, granted_by, act)
            .map_err(|_| Refusal::LedgerUnavailable)?;
        Ok(live_leases(rows, now))
    }

    /// The newest live lease for an agent, a grantor and an act class.
    ///
    /// # Errors
    ///
    /// [`Refusal::LedgerUnavailable`] when the ledger could not be read.
    pub fn newest_lease(
        &self,
        actor: &str,
        granted_by: &str,
        act: &str,
        now: i64,
    ) -> Result<Option<CommissionRow>, Refusal> {
        Ok(self
            .live_leases(actor, granted_by, act, now)?
            .into_iter()
            .next())
    }
}
