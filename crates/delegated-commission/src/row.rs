//! One commission as the ledger stores it, and the lease selection over a set of rows.
//!
//! The row is the authority. A token names it and proves the naming was not edited; everything that
//! decides anything - the agent, the grantor, the acts, the scope, the caps, the expiry and the
//! revocation - is read here.
//!
//! # An empty act list grants nothing
//!
//! The reference read an empty act list as "every act". That is gotcha 2, and this crate inverts it:
//! an empty list grants nothing, and a row that means every act says so with the wildcard `*`. The
//! difference matters because the failure mode of an omitted field is a grant nobody wrote down.
//!
//! # A cap of zero means none
//!
//! A daily cap is an integer count per act. A cap of zero admits nothing, a cap the row does not
//! name admits everything the act list allows, and the comparison is on integers. There is no
//! coercion from text, no truncation of a fraction, and no fallback from a malformed value to "no
//! cap": the row type holds integers, so a caller that reads a fractional or textual cap has to
//! refuse the row rather than coerce it.

use std::collections::BTreeMap;

use crate::scope::Scope;

/// The wildcard an act list uses to mean every act.
pub const ALL_ACTS: &str = "*";

/// A commission, as the ledger holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommissionRow {
    /// The ledger's own row identifier.
    ///
    /// A number, and the tie-break for lease selection: two rows that expire at the same instant are
    /// ordered by this identifier, never by any rendered text.
    pub id: u64,
    /// The identifier the signed claim names.
    pub uid: String,
    /// The agent the commission was granted to.
    pub actor: String,
    /// The person who granted it.
    pub granted_by: String,
    /// The act class the live-lease lookup filters on.
    ///
    /// Distinct from `actions`: this is the row's own kind (a publication lease, a review lease),
    /// and it is deployment vocabulary, so the caller supplies the value it looks up.
    pub act: String,
    /// The acts this commission covers. Empty covers nothing; `*` covers every act.
    pub actions: Vec<String>,
    /// What the commission reaches.
    pub scope: Scope,
    /// Daily caps by act. An absent act has no cap; a cap of zero admits nothing.
    pub daily_caps: BTreeMap<String, u64>,
    /// When the lease expires, in epoch seconds. The row is expired at this instant, not after it.
    pub lease_expires_at: i64,
    /// When the commission was revoked, in epoch seconds. Revocation is final and needs no expiry.
    pub revoked_at: Option<i64>,
}

impl CommissionRow {
    /// Whether the row has neither been revoked nor expired at `now`.
    ///
    /// The lease query requires `lease_expires_at > now`, while enforcement expires at
    /// `lease_expires_at <= now`. Both are the reference's, and the asymmetry is deliberate: a
    /// lease that ends exactly now is not live for a new lookup and is expired for a decision
    /// already in hand.
    #[must_use]
    pub const fn is_live(&self, now: i64) -> bool {
        self.revoked_at.is_none() && self.lease_expires_at > now
    }

    /// Whether the row's act list covers an act.
    #[must_use]
    pub fn permits(&self, action: &str) -> bool {
        self.actions
            .iter()
            .any(|listed| listed == ALL_ACTS || listed == action)
    }

    /// The daily cap for an act, when the row names one.
    #[must_use]
    pub fn cap_for(&self, action: &str) -> Option<u64> {
        self.daily_caps.get(action).copied()
    }
}

/// The live leases among `rows`, newest expiry first, ties by row identifier ascending.
///
/// Revoked rows and rows that expire at or before `now` are dropped. The order is total: an expiry
/// instant and a numeric row identifier cannot tie two distinct rows, so the answer does not depend
/// on the order the ledger returned its rows in. A ledger that repeats an identifier for different
/// rows is malformed, and the stable sort then keeps the order it was given - the only input the
/// order can depend on is one the ledger's own uniqueness rule forbids.
#[must_use]
pub fn live_leases(mut rows: Vec<CommissionRow>, now: i64) -> Vec<CommissionRow> {
    rows.retain(|row| row.is_live(now));
    rows.sort_by(|left, right| {
        right
            .lease_expires_at
            .cmp(&left.lease_expires_at)
            .then_with(|| left.id.cmp(&right.id))
    });
    rows
}
