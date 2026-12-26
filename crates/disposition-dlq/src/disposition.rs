//! The one decision about one outcome, and the view of that outcome.
//!
//! A dead-letter queue is only useful if "what was decided" has one answer. Two decisions about the
//! same outcome - one written at 10:00 by the person on call, one written at 10:05 by a job that
//! retried a timer - is not a richer record, it is a record whose meaning depends on which row a
//! reader happens to select. So a [`Disposition`] is keyed by outcome, the store refuses a second
//! one for that outcome ([`Refusal::DuplicateDisposition`](crate::Refusal::DuplicateDisposition)),
//! and the decision is append-only: it is written once and never replaced.
//!
//! # The view
//!
//! [`DispositionView`] is what a person reads when they ask about an outcome, and it answers the
//! three questions in order: what it was (the chain of records, original first), why it landed here
//! (the original's [`Reason`]), and what was decided (the disposition, when there is one). It is
//! assembled from the queue on demand rather than stored, for the same reason a claim index is: a
//! second copy of a fact is a second thing that can disagree with the first.

use crate::record::{DeadLetter, Reason};
use crate::time;
use crate::{Refusal, check_token};

/// What was decided about an outcome.
///
/// Two decisions and no third. "Another attempt" and "no further attempt" are the only two things a
/// queue can do with an outcome it could not complete, and a vocabulary with a third word - defer,
/// escalate, ignore - would be a vocabulary whose meaning lives in the caller's documentation
/// rather than in this crate's types.
///
/// The decision is the *record of* the decision. It does not perform it: [`Decision::Requeued`] says
/// another attempt was asked for, and the attempt itself is the retry
/// [`DeadLetters::requeue`](crate::DeadLetters::requeue) appended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Decision {
    /// Another attempt was asked for.
    Requeued,
    /// No further attempt will be made.
    Abandoned,
}

impl Decision {
    /// A stable code for this decision.
    ///
    /// A consumer routes on this string and a log line carries it, exactly as it does for a
    /// [`Refusal`](crate::Refusal).
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Requeued => "requeued",
            Self::Abandoned => "abandoned",
        }
    }

    /// Whether this decision is a decision not to try again.
    #[must_use]
    pub const fn is_abandonment(self) -> bool {
        matches!(self, Self::Abandoned)
    }
}

impl std::fmt::Display for Decision {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

/// The one decision about one outcome.
///
/// Constructed with [`Disposition::new`], stored once with
/// [`DeadLetters::decide`](crate::DeadLetters::decide), and never replaced. There is no `setter` and
/// no `replace`: a decision that can be rewritten is a decision that can be made to have always been
/// something else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Disposition {
    outcome: String,
    decision: Decision,
    decided_at: String,
}

impl Disposition {
    /// A decision about an outcome, taken at an instant.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] or [`Refusal::InvalidToken`] for an outcome that is empty or not a
    /// printable ASCII identifier, or [`Refusal::InvalidTimestamp`] for a malformed instant.
    pub fn new(
        outcome: impl Into<String>,
        decision: Decision,
        decided_at: impl Into<String>,
    ) -> Result<Self, Refusal> {
        let outcome = outcome.into();
        let decided_at = decided_at.into();
        check_token("outcome", &outcome)?;
        time::check("decided_at", &decided_at)?;
        Ok(Self {
            outcome,
            decision,
            decided_at,
        })
    }

    /// The outcome this decision is about.
    #[must_use]
    pub fn outcome(&self) -> &str {
        &self.outcome
    }

    /// What was decided.
    #[must_use]
    pub fn decision(&self) -> Decision {
        self.decision
    }

    /// When it was decided, as text.
    #[must_use]
    pub fn decided_at(&self) -> &str {
        &self.decided_at
    }
}

/// The view of one outcome: what it was, why it landed here, and what was decided.
///
/// Assembled by [`Queue::view`](crate::Queue::view) from the records the queue holds under one
/// outcome, in attempt order. The decision is `None` until one is taken, which is a normal state -
/// an outcome nobody has decided about is exactly why a queue exists - while a decision, once taken,
/// is the only one there is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispositionView {
    outcome: String,
    records: Vec<DeadLetter>,
    disposition: Option<Disposition>,
}

impl DispositionView {
    /// Assemble a view. Crate-private: a view is a reading of the queue, not a thing a caller makes.
    pub(crate) fn new(
        outcome: String,
        records: Vec<DeadLetter>,
        disposition: Option<Disposition>,
    ) -> Self {
        Self {
            outcome,
            records,
            disposition,
        }
    }

    /// The outcome this view is about.
    #[must_use]
    pub fn outcome(&self) -> &str {
        &self.outcome
    }

    /// Every record of the outcome, in attempt order: the original first, then its retries.
    #[must_use]
    pub fn records(&self) -> &[DeadLetter] {
        &self.records
    }

    /// The original record, which is what "what it was" starts from.
    #[must_use]
    pub fn root(&self) -> Option<&DeadLetter> {
        self.records.first()
    }

    /// Why the outcome landed here: the original record's reason.
    #[must_use]
    pub fn reason(&self) -> Option<&Reason> {
        self.root().map(DeadLetter::reason)
    }

    /// What was decided, when a decision has been taken.
    #[must_use]
    pub fn disposition(&self) -> Option<&Disposition> {
        self.disposition.as_ref()
    }

    /// What was decided, as a value, when a decision has been taken.
    #[must_use]
    pub fn decision(&self) -> Option<Decision> {
        self.disposition.as_ref().map(Disposition::decision)
    }

    /// Whether a decision has been taken.
    #[must_use]
    pub fn is_decided(&self) -> bool {
        self.disposition.is_some()
    }
}
