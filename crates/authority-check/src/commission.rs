//! Declared authority to run one procedure: a commission, found by producer and procedure.
//!
//! A commission is a record written down before the work happens, naming a procedure and -- usually -- the
//! producer allowed to run it, with an expiry. It is the source's `_commission_for`: a matching, unexpired
//! commission for this `(procedure, producer)`, or nothing.
//!
//! # What a commission is not
//!
//! It is not a grant, and it does not authorise anything on its own. A commission is evidence that someone
//! declared the work in advance; the registry's grants are what decide whether the producer may act. The
//! source composed the two the same way: a commission fed the model-judgement path, and the deterministic
//! registry rule stayed the authority. So a commission can carry a request that the registry would authorise
//! anyway to a confirmed decision, and it can never carry one the registry refuses. `a_commission_cannot_authorise_a_stranger`
//! pins that.
//!
//! # Quirks kept
//!
//! - A commission with **no producer** matches every producer. It is a commission for the procedure, not
//!   for a person, and the source honoured it that way.
//! - A commission with **no expiry** never expires.
//! - A commission expiring **exactly at** the request instant is still unexpired: the source skipped a
//!   commission only when its expiry was strictly before now, and that comparison is kept.
//! - Commissions are consulted **in declaration order** and the first match is the one reported, so a table
//!   that declares two commissions for one procedure has a first and a second and says so by order.

use crate::time::Instant;
use crate::{Refusal, trimmed};

/// A declared authorisation to run one procedure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commission {
    /// The commission's id, which a verdict cites. Never empty.
    pub id: String,
    /// The procedure this covers.
    pub procedure: String,
    /// The producer it is written for, or `None` for "whoever runs it".
    pub producer: Option<String>,
    /// When it stops being valid, or `None` for "does not expire".
    ///
    /// Typed rather than textual. The source carried this as a string and skipped a commission whose text
    /// it could not parse, so a typo in an expiry silently turned a deadline into no deadline. An instant
    /// cannot fail to parse, so that widening cannot happen here.
    pub expires_at: Option<Instant>,
}

impl Commission {
    /// A commission that never expires and names no producer.
    #[must_use]
    pub fn new(id: impl Into<String>, procedure: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            procedure: procedure.into(),
            producer: None,
            expires_at: None,
        }
    }

    /// The same commission written for one producer.
    #[must_use]
    pub fn for_producer(mut self, producer: impl Into<String>) -> Self {
        self.producer = Some(producer.into());
        self
    }

    /// The same commission expiring at `instant`.
    #[must_use]
    pub fn expiring_at(mut self, instant: Instant) -> Self {
        self.expires_at = Some(instant);
        self
    }

    /// Whether this commission covers this producer at this instant.
    ///
    /// Both comparisons are inclusive where the record leaves a choice: a producer written exactly is a
    /// match, and an expiry exactly at `now` still holds.
    #[must_use]
    pub fn covers(&self, producer: &str, now: Instant) -> bool {
        let unexpired = self
            .expires_at
            .is_none_or(|expires_at| expires_at.at_or_after(now));
        let producer_matches = self
            .producer
            .as_deref()
            .is_none_or(|wanted| trimmed(wanted) == trimmed(producer));
        unexpired && producer_matches
    }
}

/// The table a gate consults for commissions.
///
/// A seam like the others: a file, a database or a configuration block is the deployment's business, and
/// the gate asks one question of it.
pub trait CommissionTable {
    /// The first commission matching `(procedure, producer)` that is unexpired at `now`, or `None`.
    fn commission_for(&self, producer: &str, procedure: &str, now: Instant) -> Option<&Commission>;
}

/// A commission table held in memory, in declaration order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InMemoryCommissions {
    commissions: Vec<Commission>,
}

impl InMemoryCommissions {
    /// A table from these commissions, in the order they should be tried.
    ///
    /// A commission with no id or no procedure is refused: it could not be cited in a verdict, and a
    /// record that cannot be named is one a reviewer cannot check against the work.
    pub fn new<I>(commissions: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = Commission>,
    {
        let commissions: Vec<Commission> = commissions.into_iter().collect();
        for (index, commission) in commissions.iter().enumerate() {
            if trimmed(&commission.id).is_empty() {
                return Err(Refusal::InvalidCommission {
                    index,
                    problem: "commission id is empty",
                });
            }
            if trimmed(&commission.procedure).is_empty() {
                return Err(Refusal::InvalidCommission {
                    index,
                    problem: "commission procedure is empty",
                });
            }
        }
        Ok(Self { commissions })
    }

    /// The commissions, in the order they are tried.
    #[must_use]
    pub fn commissions(&self) -> &[Commission] {
        &self.commissions
    }

    /// How many commissions this table holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.commissions.len()
    }

    /// Whether this table holds no commissions.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.commissions.is_empty()
    }
}

impl CommissionTable for InMemoryCommissions {
    fn commission_for(&self, producer: &str, procedure: &str, now: Instant) -> Option<&Commission> {
        let procedure = trimmed(procedure);
        self.commissions.iter().find(|commission| {
            trimmed(&commission.procedure) == procedure && commission.covers(producer, now)
        })
    }
}
