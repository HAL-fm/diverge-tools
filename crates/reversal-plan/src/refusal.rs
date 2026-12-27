//! Why a plan, a reversal or an isolation was refused.

use std::fmt;

use crate::instant::Instant;

/// Why nothing was planned, or why a plan could not be carried into a receipt.
///
/// A refusal means no step was named and no receipt exists. Every variant carries a stable
/// [`code`](Self::code); none is renamed once it has shipped.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// The isolation reason was absent, empty or whitespace only.
    MissingReason,
    /// No record in the supplied log starts a run with this id.
    UnknownRun {
        /// The run that was asked for.
        run: String,
    },
    /// A later run for the same tenant supersedes this one, so reversing it would undo the wrong
    /// cycle.
    Superseded {
        /// The run that was asked for.
        run: String,
        /// The later run that supersedes it.
        by: String,
        /// When that later run started.
        started_at: Instant,
    },
    /// [`Plan::reverse`](crate::Plan::reverse) was called on a plan that plans nothing.
    PlanNotReversible {
        /// The run the plan is about.
        run: String,
        /// The verdict the plan carries.
        verdict: &'static str,
    },
    /// The caller supplied a number of step outcomes that is not the number of planned steps.
    OutcomeCount {
        /// How many steps the plan names.
        planned: usize,
        /// How many outcomes arrived.
        supplied: usize,
    },
    /// A log record carried an `at` that is not a number.
    UnreadableInstant {
        /// The record's position in the supplied log, counted from zero.
        position: usize,
        /// What arrived instead of a number.
        found: String,
    },
    /// An instant was not a finite number of seconds.
    NotFiniteInstant {
        /// What arrived.
        found: String,
    },
    /// One access path was declared twice in one store view.
    DuplicatePath {
        /// The path declared twice.
        path: String,
    },
    /// An access-path name was blank.
    EmptyPath {
        /// The path's position in the declared list, counted from zero.
        position: usize,
    },
    /// The store was unavailable and the caller declared no paths to fall back on.
    NoDeclaredPaths,
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingReason => "missing_reason",
            Self::UnknownRun { .. } => "unknown_run",
            Self::Superseded { .. } => "superseded",
            Self::PlanNotReversible { .. } => "plan_not_reversible",
            Self::OutcomeCount { .. } => "outcome_count",
            Self::UnreadableInstant { .. } => "unreadable_instant",
            Self::NotFiniteInstant { .. } => "not_finite_instant",
            Self::DuplicatePath { .. } => "duplicate_path",
            Self::EmptyPath { .. } => "empty_path",
            Self::NoDeclaredPaths => "no_declared_paths",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingReason => formatter.write_str(
                "isolation requires a reason: an unexplained isolation is a mystery to whoever \
                 reads the receipt six months from now",
            ),
            Self::UnknownRun { run } => write!(formatter, "no recorded run {run:?}"),
            Self::Superseded {
                run,
                by,
                started_at,
            } => write!(
                formatter,
                "run {run} was superseded by {by} at {started_at}, so reversing it would undo the \
                 later cycle's work; reverse {by} instead, or reconcile to the intended state"
            ),
            Self::PlanNotReversible { run, verdict } => write!(
                formatter,
                "the plan for run {run} is {verdict}, so it names nothing to reverse"
            ),
            Self::OutcomeCount { planned, supplied } => write!(
                formatter,
                "the plan names {planned} steps but {supplied} outcomes were supplied"
            ),
            Self::UnreadableInstant { position, found } => write!(
                formatter,
                "log record {position} carries at {found:?}, which is not a number, so its place \
                 in time is unknown"
            ),
            Self::NotFiniteInstant { found } => {
                write!(
                    formatter,
                    "instant {found} is not a finite number of seconds"
                )
            }
            Self::DuplicatePath { path } => write!(
                formatter,
                "access path {path:?} is declared twice, so closing it once and reopening it once \
                 would disagree with the receipt"
            ),
            Self::EmptyPath { position } => {
                write!(formatter, "access path {position} has a blank name")
            }
            Self::NoDeclaredPaths => formatter.write_str(
                "the store was unavailable and no access path was declared, so nothing can be \
                 planned and an empty plan would read as a closed tenant",
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// The blank check every caller-supplied reason passes through.
///
/// The reference writes `if not (reason or "").strip()` (isolation.py, line 49), which refuses a
/// missing reason and a whitespace-only one with the same branch.
pub(crate) fn blank(text: &str) -> bool {
    text.trim().is_empty()
}
