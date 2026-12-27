//! The per-target ledger of one fan-out, and the one status derived from it.
//!
//! A ledger is as long as the request: one row per requested target, in target order, whether or not
//! that target produced a result. That is what makes "no result" a row rather than a gap, and what
//! makes the status a question about every target the caller asked for rather than about the ones
//! that answered.
//!
//! # The aggregate rule
//!
//! Applied in order, first match wins:
//!
//! | the ledger | [`SubmissionStatus`] |
//! |---|---|
//! | no requested targets | `pending` |
//! | every requested target accepted | `posted` |
//! | some accepted, some not | `partial` |
//! | none accepted, at least one unreported | `pending` |
//! | none accepted, every target reported | `failed` |
//!
//! `partial` is the state this crate exists for: some targets accepted while others refused or were
//! abandoned. It cannot be read as success, because at least one target did not accept, and it
//! cannot be read as failure, because at least one did.
//!
//! The one place the reference differs is "accepted plus unreported": it answers `pending`, this
//! port answers `partial`. A target that has accepted is published whatever happens to the rest, and
//! `pending` invites a retry of a submission that has already landed somewhere. The two answers are
//! recorded on one line in `tests/vectors/aggregate.json`.

use std::collections::BTreeMap;
use std::fmt;

use crate::{Outcome, Refusal, Target, TargetResult};

/// The status of a submission, derived from its per-target rows.
///
/// Four states, and no fifth for "unknown": an unknown target is a target with an
/// [`Outcome::Unreported`] row, and the aggregate answers `pending` for a submission where nothing
/// has been accepted and something has not been reported. Unknown is never `posted`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SubmissionStatus {
    /// Nothing has been accepted, and at least one target has no result: no evidence either way.
    Pending,
    /// Some targets accepted and some did not.
    Partial,
    /// Every requested target accepted, and at least one target was requested.
    Posted,
    /// No target accepted, and every requested target reported an outcome.
    Failed,
}

impl SubmissionStatus {
    /// The status's stable name: `"pending"`, `"partial"`, `"posted"` or `"failed"`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Partial => "partial",
            Self::Posted => "posted",
            Self::Failed => "failed",
        }
    }

    /// Whether this status claims a publication of every requested target. Only `posted` does.
    #[must_use]
    pub const fn is_complete(self) -> bool {
        matches!(self, Self::Posted)
    }
}

impl fmt::Display for SubmissionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How many rows of each kind a ledger holds.
///
/// The five counts always sum to the number of requested targets, which is the property a reader
/// leans on when a summary line says "3 targets" and lists four numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    accepted: u32,
    refused: u32,
    abandoned: u32,
    skipped: u32,
    unreported: u32,
}

impl Counts {
    /// Rows where the target accepted.
    #[must_use]
    pub const fn accepted(&self) -> u32 {
        self.accepted
    }

    /// Rows where the target refused permanently, or no writer could be obtained for it.
    #[must_use]
    pub const fn refused(&self) -> u32 {
        self.refused
    }

    /// Rows where the attempt budget ran out on a transient fault.
    #[must_use]
    pub const fn abandoned(&self) -> u32 {
        self.abandoned
    }

    /// Rows that were never attempted.
    #[must_use]
    pub const fn skipped(&self) -> u32 {
        self.skipped
    }

    /// Rows with no result at all.
    #[must_use]
    pub const fn unreported(&self) -> u32 {
        self.unreported
    }

    /// Every row.
    #[must_use]
    pub const fn total(&self) -> u32 {
        self.accepted + self.refused + self.abandoned + self.skipped + self.unreported
    }
}

impl fmt::Display for Counts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} accepted, {} refused, {} abandoned, {} skipped, {} unreported",
            self.accepted, self.refused, self.abandoned, self.skipped, self.unreported
        )
    }
}

/// One fan-out's per-target outcome, in target order, and the status that follows from it.
///
/// Built by [`fan_out`](crate::fan_out), or from rows a caller already has with
/// [`Ledger::from_results`]. Both go through the same rules: the requested list and the rows are
/// sorted by target, a requested target with no row gets an [`Outcome::Unreported`] row, and two rows
/// for one target or a row for a target nobody requested are refused rather than resolved.
///
/// Equality and rendering are over the sorted rows, so two ledgers assembled from the same rows in
/// different orders are the same ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ledger {
    requested: Vec<Target>,
    results: Vec<TargetResult>,
}

impl Ledger {
    /// Build a ledger from the requested targets and the rows that came back.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateTarget`] when the request lists one target twice;
    /// [`Refusal::UnexpectedResult`] when a row names a target that was not requested;
    /// [`Refusal::DuplicateResult`] when one target has two rows. Each of these is a question the
    /// aggregate could only answer by picking a winner, and a picked winner is not a ledger.
    pub fn from_results(
        requested: &[Target],
        results: impl IntoIterator<Item = TargetResult>,
    ) -> Result<Self, Refusal> {
        let mut wanted: Vec<Target> = Vec::with_capacity(requested.len());
        for target in requested {
            if wanted.contains(target) {
                return Err(Refusal::DuplicateTarget(target.clone()));
            }
            wanted.push(target.clone());
        }
        wanted.sort();

        let mut rows: BTreeMap<Target, TargetResult> = BTreeMap::new();
        for row in results {
            let target = row.target().clone();
            if !wanted.binary_search(&target).is_ok() {
                return Err(Refusal::UnexpectedResult(target));
            }
            if rows.insert(target.clone(), row).is_some() {
                return Err(Refusal::DuplicateResult(target));
            }
        }
        for target in &wanted {
            if !rows.contains_key(target) {
                rows.insert(target.clone(), TargetResult::unreported(target.clone()));
            }
        }

        Ok(Self {
            requested: wanted,
            results: rows.into_values().collect(),
        })
    }

    /// The status derived from the rows, computed on every call.
    ///
    /// Nothing is stored, so no cached status can drift from the rows it claims to summarise.
    #[must_use]
    pub fn status(&self) -> SubmissionStatus {
        if self.requested.is_empty() {
            return SubmissionStatus::Pending;
        }
        let counts = self.counts();
        if counts.accepted == counts.total() {
            SubmissionStatus::Posted
        } else if counts.accepted > 0 {
            SubmissionStatus::Partial
        } else if counts.unreported > 0 {
            SubmissionStatus::Pending
        } else {
            SubmissionStatus::Failed
        }
    }

    /// The targets the caller asked for, sorted.
    #[must_use]
    pub fn requested(&self) -> &[Target] {
        &self.requested
    }

    /// One row per requested target, sorted by target.
    #[must_use]
    pub fn results(&self) -> &[TargetResult] {
        &self.results
    }

    /// How many rows of each kind.
    #[must_use]
    pub fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for row in &self.results {
            match row.outcome() {
                Outcome::Accepted { .. } => counts.accepted += 1,
                Outcome::Refused { .. } => counts.refused += 1,
                Outcome::Abandoned { .. } => counts.abandoned += 1,
                Outcome::Skipped { .. } => counts.skipped += 1,
                Outcome::Unreported => counts.unreported += 1,
            }
        }
        counts
    }

    /// The requested targets that produced no result, sorted.
    pub fn unreported(&self) -> impl Iterator<Item = &Target> {
        self.results
            .iter()
            .filter(|row| matches!(row.outcome(), Outcome::Unreported))
            .map(TargetResult::target)
    }

    /// The rows where the target accepted, sorted.
    pub fn accepted(&self) -> impl Iterator<Item = &TargetResult> {
        self.results.iter().filter(|row| row.is_accepted())
    }

    /// The row for one target, if the target was requested.
    #[must_use]
    pub fn result_for(&self, target: &Target) -> Option<&TargetResult> {
        self.results
            .binary_search_by(|row| row.target().cmp(target))
            .ok()
            .map(|index| &self.results[index])
    }
}

impl fmt::Display for Ledger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Every part of this line is derived from sorted rows and summed counts, so the same ledger
        // renders the same bytes whatever order it was assembled in.
        write!(
            f,
            "submission {}: {} targets ({})",
            self.status(),
            self.requested.len(),
            self.counts()
        )?;
        for row in &self.results {
            write!(f, "\n  {row}")?;
        }
        Ok(())
    }
}
