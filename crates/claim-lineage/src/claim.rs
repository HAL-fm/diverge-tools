//! A claim, and the revocation that withdraws one.
//!
//! Both are records. A [`Claim`] is what somebody said about a subject: an identifier, the subject,
//! the statement, the instant it was recorded, and the identifier of the claim it supersedes, if it
//! supersedes one. A [`Revocation`] is a separate record naming one claim and the coded reason it was
//! withdrawn for.
//!
//! Neither type has a field for the other's fact. A claim carries no `revoked` flag, because nothing
//! is written into a claim after it is recorded; a revocation carries no `superseded` flag, because
//! supersession is a property of the link a later claim carries. The two facts are computed from the
//! records by [`Lineage::status`](crate::Lineage::status) and never stored as one flag.
//!
//! # Nothing here resolves a link
//!
//! [`Claim::new`] and [`Claim::superseding`] check the shape of what they are given and nothing else.
//! Whether the predecessor exists, whether it is about the same subject and whether the link closes a
//! cycle are questions about a lineage, and [`Lineage::append`](crate::Lineage::append) answers them.
//! A claim built here is a well-formed record, not yet a true one.

use std::fmt;

use crate::time;
use crate::{Refusal, STATEMENT_MAX_BYTES, check_name, check_token};

/// One claim: what was said, about what, when, and which earlier claim it supersedes.
///
/// Built with [`Claim::new`] for a claim that supersedes nothing, or [`Claim::superseding`] for one
/// that names a predecessor, and appended with [`Lineage::append`](crate::Lineage::append) or
/// [`Claims::record`](crate::Claims::record). There is no setter and no rebuild: a claim is recorded
/// once, and a later claim is a new record beside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claim {
    id: String,
    subject: String,
    statement: String,
    supersedes: Option<String>,
    recorded_at: String,
}

impl Claim {
    /// A claim that supersedes nothing: the first claim about its subject, or an independent one.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] or [`Refusal::InvalidToken`] for an identifier or a subject that is
    /// empty, carries whitespace or a control character, or is longer than
    /// [`IDENTIFIER_MAX_BYTES`](crate::IDENTIFIER_MAX_BYTES); [`Refusal::InvalidStatement`] for a
    /// statement that is empty, whitespace only, carries a control character or is too long;
    /// [`Refusal::InvalidTimestamp`] for a malformed instant.
    pub fn new(
        id: impl Into<String>,
        subject: impl Into<String>,
        statement: impl Into<String>,
        recorded_at: impl Into<String>,
    ) -> Result<Self, Refusal> {
        let id = id.into();
        let subject = subject.into();
        let statement = statement.into();
        let recorded_at = recorded_at.into();
        check_token("claim id", &id)?;
        check_token("subject", &subject)?;
        check_statement(&statement)?;
        time::check("recorded_at", &recorded_at)?;
        Ok(Self {
            id,
            subject,
            statement,
            supersedes: None,
            recorded_at,
        })
    }

    /// A claim that supersedes `predecessor`: the same subject, a later instant, a new statement.
    ///
    /// The predecessor is a reference and not resolved here, so this constructor cannot tell you
    /// whether the link is good - [`Lineage::append`](crate::Lineage::append) does, and refuses a
    /// predecessor that is not held and a predecessor about another subject.
    ///
    /// # Errors
    ///
    /// As [`Claim::new`], plus [`Refusal::EmptyField`] or [`Refusal::InvalidToken`] for a predecessor
    /// identifier that is not a valid identifier.
    pub fn superseding(
        predecessor: impl Into<String>,
        id: impl Into<String>,
        subject: impl Into<String>,
        statement: impl Into<String>,
        recorded_at: impl Into<String>,
    ) -> Result<Self, Refusal> {
        let mut claim = Self::new(id, subject, statement, recorded_at)?;
        let predecessor = predecessor.into();
        check_token("claim id", &predecessor)?;
        claim.supersedes = Some(predecessor);
        Ok(claim)
    }

    /// This claim's identifier: what a successor links to, and what a revocation names.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The subject the claim is about, compared byte for byte and never normalised.
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.subject
    }

    /// The statement: what was said about the subject.
    #[must_use]
    pub fn statement(&self) -> &str {
        &self.statement
    }

    /// The identifier of the claim this one supersedes, if it supersedes one.
    ///
    /// This is the whole of supersession as a stored fact. A claim is superseded when another claim
    /// names it here, and nothing is written into it when that happens.
    #[must_use]
    pub fn supersedes(&self) -> Option<&str> {
        self.supersedes.as_deref()
    }

    /// When it was recorded, as text.
    #[must_use]
    pub fn recorded_at(&self) -> &str {
        &self.recorded_at
    }
}

impl fmt::Display for Claim {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.supersedes() {
            Some(predecessor) => write!(
                f,
                "claim {} on {} at {} supersedes {predecessor}",
                self.id, self.subject, self.recorded_at
            ),
            None => write!(
                f,
                "claim {} on {} at {}",
                self.id, self.subject, self.recorded_at
            ),
        }
    }
}

/// The withdrawal of one claim: which claim, a coded reason, and when.
///
/// A record of its own rather than a field on the claim, because a claim is append-only: writing
/// "revoked" into it would be the rewrite this crate exists to prevent, and it would make the claim's
/// recorded bytes depend on when it was read. A revocation names its claim by identifier and is
/// appended beside it.
///
/// A revocation does not say the claim was always wrong. It says the claim is withdrawn now, which is
/// a different fact from "a newer claim speaks" - see [`Refusal::DuplicateRevocation`] for the one
/// shape a second revocation would create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revocation {
    claim: String,
    reason: String,
    revoked_at: String,
}

impl Revocation {
    /// Withdraw one claim, for a coded reason, at an instant.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] or [`Refusal::InvalidToken`] for a claim identifier that is not a
    /// valid identifier; [`Refusal::EmptyField`] or [`Refusal::InvalidName`] for a reason that is not
    /// a lowercase slug; [`Refusal::InvalidTimestamp`] for a malformed instant.
    pub fn new(
        claim: impl Into<String>,
        reason: impl Into<String>,
        revoked_at: impl Into<String>,
    ) -> Result<Self, Refusal> {
        let claim = claim.into();
        let reason = reason.into();
        let revoked_at = revoked_at.into();
        check_token("claim id", &claim)?;
        check_name("revocation reason", &reason)?;
        time::check("revoked_at", &revoked_at)?;
        Ok(Self {
            claim,
            reason,
            revoked_at,
        })
    }

    /// The identifier of the claim this revocation withdraws.
    #[must_use]
    pub fn claim(&self) -> &str {
        &self.claim
    }

    /// The coded reason: `contradicted`, `withdrawn_by_author`, `key_compromised`.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// When it was withdrawn, as text.
    #[must_use]
    pub fn revoked_at(&self) -> &str {
        &self.revoked_at
    }
}

impl fmt::Display for Revocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "revocation of claim {} at {} for {reason}",
            self.claim,
            self.revoked_at,
            reason = self.reason
        )
    }
}

/// Refuse a statement that says nothing, says it in bytes nothing can read, or says too much.
fn check_statement(statement: &str) -> Result<(), Refusal> {
    if statement.trim().is_empty() {
        return Err(Refusal::InvalidStatement {
            problem: "the statement is empty or whitespace only",
        });
    }
    if statement.len() > STATEMENT_MAX_BYTES {
        return Err(Refusal::InvalidStatement {
            problem: "the statement is longer than STATEMENT_MAX_BYTES",
        });
    }
    if statement.chars().any(char::is_control) {
        return Err(Refusal::InvalidStatement {
            problem: "the statement carries a control character",
        });
    }
    Ok(())
}
