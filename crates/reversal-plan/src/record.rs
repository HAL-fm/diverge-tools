//! The five record shapes a reversal is planned from, as the caller's parse produced them.
//!
//! The reference's log is a JSONL file that the crate never reads (activity.py, `_records`, lines
//! 196-215). A caller reads the file, parses each line and hands the result in as a [`Record`],
//! which is why nothing here has a file, a path or a parse error.
//!
//! A line the caller cannot parse at all - a truncated tail, or a JSON value that is not an object,
//! which raises `AttributeError` in the reference's `runs_for` - never reaches this crate. Counting
//! it stays with the caller, as `corrupt_lines` does in the reference (activity.py, line 218). What
//! this crate does refuse is a record it can see and cannot place in time: see
//! [`Refusal::UnreadableInstant`](crate::Refusal::UnreadableInstant).

use crate::instant::Stamp;

/// One record from the activity log, in the shape the caller's parser found it.
#[derive(Debug, Clone, PartialEq)]
pub enum Record {
    /// A run started. `at` is when, and it is the instant supersession is decided on.
    RunStart {
        /// The tenant the run belongs to.
        tenant: String,
        /// The run's id.
        run_id: String,
        /// When the run started.
        at: Stamp,
    },
    /// One action was recorded inside a run. The step is read from `action` by the caller's
    /// vocabulary, never by this crate.
    Action {
        /// The tenant the record names.
        tenant: String,
        /// The run the action belongs to.
        run_id: String,
        /// The action as recorded, for example `provision.database` or `reconcile.host.healed`.
        action: String,
        /// When the action was recorded. Kept for completeness; the reversal order comes from file
        /// order, not from this field.
        at: Stamp,
    },
    /// A run finished.
    RunEnd {
        /// The tenant the record names.
        tenant: String,
        /// The run that finished.
        run_id: String,
        /// When it finished.
        at: Stamp,
    },
    /// A receipt was appended.
    ///
    /// A receipt record carries no `run_id`: the reference writes the run id into `activityRef`
    /// (engine.py, line 893). `activity_ref` is that field, which is how [gotcha
    /// 4](crate#gotchas) is read here.
    Receipt {
        /// The `activityRef` the receipt carries.
        activity_ref: String,
        /// The receipt's `action`, for example `rollback` or `isolate`.
        action: String,
        /// The receipt's `result`, for example `ok`, `partial` or `failed`.
        result: String,
        /// When the receipt was written.
        at: Stamp,
    },
    /// The explicit reversal marker (activity.py, line 257), which is the only record the reference
    /// writes for the purpose of saying a run was reversed.
    RolledBack {
        /// The run that was reversed.
        run_id: String,
        /// When the marker was written.
        at: Stamp,
    },
}

impl Record {
    /// A run start.
    #[must_use]
    pub fn run_start(tenant: &str, run_id: &str, at: Stamp) -> Self {
        Self::RunStart {
            tenant: tenant.to_owned(),
            run_id: run_id.to_owned(),
            at,
        }
    }

    /// An action inside a run.
    #[must_use]
    pub fn action(tenant: &str, run_id: &str, action: &str, at: Stamp) -> Self {
        Self::Action {
            tenant: tenant.to_owned(),
            run_id: run_id.to_owned(),
            action: action.to_owned(),
            at,
        }
    }

    /// A run end.
    #[must_use]
    pub fn run_end(tenant: &str, run_id: &str, at: Stamp) -> Self {
        Self::RunEnd {
            tenant: tenant.to_owned(),
            run_id: run_id.to_owned(),
            at,
        }
    }

    /// A receipt, named by the `activityRef` it carries.
    #[must_use]
    pub fn receipt(activity_ref: &str, action: &str, result: &str, at: Stamp) -> Self {
        Self::Receipt {
            activity_ref: activity_ref.to_owned(),
            action: action.to_owned(),
            result: result.to_owned(),
            at,
        }
    }

    /// The explicit reversal marker.
    #[must_use]
    pub fn rolled_back(run_id: &str, at: Stamp) -> Self {
        Self::RolledBack {
            run_id: run_id.to_owned(),
            at,
        }
    }
}
