//! The one seam that could perform a side effect, and a recorder that performs none.

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Mutex, PoisonError};

use crate::action::Action;

/// What a runner reports about an action it performed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// The exit code the runner observed, or its deployment's equivalent. Carried verbatim.
    pub rc: i32,
    /// Whether the runner considers the action successful.
    pub ok: bool,
    /// What it produced. The gate caps this before it reaches an [`Outcome`](crate::Outcome).
    pub output: String,
}

impl Report {
    /// A report as the runner saw it.
    #[must_use]
    pub fn new(rc: i32, ok: bool, output: impl Into<String>) -> Self {
        Self {
            rc,
            ok,
            output: output.into(),
        }
    }

    /// A successful report, exit code zero.
    #[must_use]
    pub fn success(output: impl Into<String>) -> Self {
        Self::new(0, true, output)
    }
}

/// Why a runner could not report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerError {
    /// What went wrong, in one line.
    pub detail: String,
}

impl RunnerError {
    /// A runner failure.
    #[must_use]
    pub fn new(detail: impl Into<String>) -> Self {
        Self {
            detail: detail.into(),
        }
    }
}

impl fmt::Display for RunnerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "runner: {}", self.detail)
    }
}

impl std::error::Error for RunnerError {}

/// Performs an action the gate has permitted.
///
/// This is the crate's only seam that could touch the world, and it is injected: nothing in this crate
/// has a process, an environment, a filesystem, a socket or a clock. A deployment implements this over
/// whatever it is allowed to do; a test implements it as a [`RecordingRunner`].
///
/// A runner is handed one action at a time and reports what happened. It is never asked to decide
/// anything: by the time it is called, the mode, the allowlist, the action's tool and every extra
/// condition have already permitted it.
pub trait Runner: Send + Sync {
    /// Perform one action.
    ///
    /// # Errors
    ///
    /// Any failure to perform or to report. A runner error never becomes an executed outcome; the gate
    /// reports [`Refusal::RunnerFailed`](crate::Refusal::RunnerFailed) carrying the detail.
    fn run(&self, action: &Action) -> Result<Report, RunnerError>;
}

/// A runner that performs nothing: it records what it was asked to do and replays queued reports.
///
/// Every `run` is one call, whether or not this runner has a report queued for it, so "was the runner
/// ever reached" is a question a test can answer with [`calls`](Self::calls) rather than by reading the
/// outcome. When the queue is empty the runner reports success with no output, which keeps a test that
/// only cares about the decision short.
#[derive(Debug, Default)]
pub struct RecordingRunner {
    state: Mutex<Recorded>,
}

#[derive(Debug, Default)]
struct Recorded {
    actions: Vec<Action>,
    queued: VecDeque<Report>,
}

impl RecordingRunner {
    /// A recorder with nothing queued.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Queue a report to be returned by the next call, after any already queued.
    #[must_use]
    pub fn with_report(self, report: Report) -> Self {
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.queued.push_back(report);
        }
        self
    }

    /// The actions the gate handed to this runner, in the order it handed them over.
    #[must_use]
    pub fn actions(&self) -> Vec<Action> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.actions.clone()
    }

    /// How many times this runner was asked to run something.
    #[must_use]
    pub fn calls(&self) -> usize {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.actions.len()
    }
}

impl Runner for RecordingRunner {
    fn run(&self, action: &Action) -> Result<Report, RunnerError> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.actions.push(action.clone());
        Ok(state
            .queued
            .pop_front()
            .unwrap_or_else(|| Report::success(String::new())))
    }
}
