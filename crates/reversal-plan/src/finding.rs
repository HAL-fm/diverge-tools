//! The findings a rebuild and a plan carry, so nothing is dropped in silence.
//!
//! Every finding is something the reference handles without saying so: an action whose step cannot
//! be read is dropped (activity.py, lines 246-248), a duplicate `run_start` quietly rewrites the run
//! and appends it twice (lines 230-241), a partial reversal is recorded as a reversal (engine.py,
//! line 899), and an unreadable tenant is planned as if it had every path (engine.py, lines 925-941).

use std::fmt;

use crate::instant::Instant;

/// Why an action did not yield a step name.
///
/// The reference's rule is `parts = action.split(".")` and `if len(parts) >= 2: append(parts[1])`
/// (activity.py, lines 246-248): an action with no separator is dropped, and `provision.` appends an
/// empty string. Here both are findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionFault {
    /// The action holds no separator, so it has no step token.
    NoSeparator,
    /// The action's step token is empty. An empty step name is refused rather than carried.
    EmptyStep,
}

impl ActionFault {
    /// A stable code for this fault.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NoSeparator => "no_separator",
            Self::EmptyStep => "empty_step",
        }
    }
}

impl fmt::Display for ActionFault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSeparator => formatter.write_str("the action holds no separator"),
            Self::EmptyStep => formatter.write_str("the action's step token is empty"),
        }
    }
}

/// Something found while rebuilding a log or planning an operation.
///
/// A finding never stops a plan. It is the difference between "there was nothing here" and "there
/// was something here that this crate could not read", reported beside the plan rather than instead
/// of it.
#[derive(Debug, Clone, PartialEq)]
pub enum Finding {
    /// An action's step could not be read, so the action is not in the run's steps.
    UnparseableAction {
        /// The run the action names.
        run_id: String,
        /// The action as recorded.
        action: String,
        /// The action's position in the supplied log, counted from zero.
        position: usize,
        /// What was wrong with it.
        fault: ActionFault,
    },
    /// A second `run_start` for a run id the log already holds.
    ///
    /// The reference overwrites the run and appends the id a second time, so the log lists one run
    /// twice (measured: both entries carry the later start time and only the later actions). Here
    /// one run id is one run: the later start wins, the earlier actions are cleared, and this
    /// finding records what was rewritten ([gotcha 10](crate#gotchas)).
    DuplicateStart {
        /// The tenant the run belongs to.
        tenant: String,
        /// The run id recorded twice.
        run_id: String,
        /// The start instant the duplicate replaced.
        previous: Instant,
        /// The start instant that won.
        kept: Instant,
        /// How many recorded steps were cleared.
        dropped_steps: usize,
    },
    /// A rollback receipt reported a partial reversal.
    ///
    /// A receipt with `result = "partial"` is not treated as a reversal marker here, so a run whose
    /// reversal failed halfway stays plannable ([gotcha 3](crate#gotchas)). The reference writes the
    /// marker after a partial reversal too (engine.py, line 899), which is why a retry of a
    /// half-reversed run reports itself as already reversed.
    PartialReversal {
        /// The run the receipt names.
        run_id: String,
        /// When the receipt was written, when it carried an instant.
        at: Option<Instant>,
    },
    /// The caller could not read the tenant, so every declared path was planned.
    StoreUnavailable {
        /// The tenant the isolation is for.
        tenant: String,
        /// How many paths were planned.
        paths: usize,
    },
    /// The tenant was read and has no access path in a state that can be closed.
    NoOpenPaths {
        /// The tenant the operation is for.
        tenant: String,
    },
}

impl Finding {
    /// A stable code for this finding.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::UnparseableAction { .. } => "unparseable_action",
            Self::DuplicateStart { .. } => "duplicate_start",
            Self::PartialReversal { .. } => "partial_reversal",
            Self::StoreUnavailable { .. } => "store_unavailable",
            Self::NoOpenPaths { .. } => "no_open_paths",
        }
    }

    /// The run this finding is about, when it is about one.
    #[must_use]
    pub fn run_id(&self) -> Option<&str> {
        match self {
            Self::UnparseableAction { run_id, .. } | Self::DuplicateStart { run_id, .. } => {
                Some(run_id)
            }
            Self::PartialReversal { run_id, .. } => Some(run_id),
            Self::StoreUnavailable { .. } | Self::NoOpenPaths { .. } => None,
        }
    }
}

impl fmt::Display for Finding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnparseableAction {
                run_id,
                action,
                position,
                fault,
            } => write!(
                formatter,
                "record {position} names run {run_id} with action {action:?}, which yields no step \
                 name: {fault}"
            ),
            Self::DuplicateStart {
                tenant,
                run_id,
                previous,
                kept,
                dropped_steps,
            } => write!(
                formatter,
                "run {run_id} for {tenant} was started twice: the start at {previous} was replaced \
                 by {kept} and {dropped_steps} recorded steps were cleared"
            ),
            Self::PartialReversal { run_id, at } => match at {
                Some(instant) => write!(
                    formatter,
                    "run {run_id} has a rollback receipt at {instant} reporting a partial reversal, \
                     which is not a reversal mark"
                ),
                None => write!(
                    formatter,
                    "run {run_id} has a rollback receipt reporting a partial reversal, which is not \
                     a reversal mark"
                ),
            },
            Self::StoreUnavailable { tenant, paths } => write!(
                formatter,
                "the store could not be read for {tenant}, so all {paths} declared access paths were \
                 planned; an unreachable store cannot be told from a tenant that does not exist"
            ),
            Self::NoOpenPaths { tenant } => write!(
                formatter,
                "{tenant} has no access path in a state that can be acted on, so nothing is planned"
            ),
        }
    }
}
