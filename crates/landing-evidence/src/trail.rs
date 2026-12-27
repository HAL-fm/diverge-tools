//! What a plan did when it ran: one report per step, and the state that follows.
//!
//! A [`Plan`] is what should happen. A [`Trail`] is what did: the plan, plus one [`StepStatus`] for
//! each step an executor reported, in order. The [`Outcome`] is derived from the trail every time it is
//! asked for, and nothing is stored, so no cached state can drift from the reports behind it.
//!
//! # The ordering rule
//!
//! [`Trail::advance`] reports the *next* step and no other: it takes no step argument, because the plan
//! already says which one is next. So a step cannot be reported out of order, and it cannot be reported
//! twice. After a step whose [`Step::on_failure`] says [`OnFailure::Stop`] fails, [`Trail::advance`]
//! refuses every further report with [`Refusal::Halted`]. That is the whole of "a push failure stops
//! before the pull request, the comment and the closure", and it is a property of this type rather than
//! a rule an executor has to remember.
//!
//! # Evidence, not a boolean
//!
//! The state of a hand-off is two three-valued facts, not one flag: was there a pull request, and was
//! the receipt posted. Each is [`Evidence::Present`], [`Evidence::Absent`] or [`Evidence::Unknown`], so
//! a landing that could not post its receipt and a landing whose receipt list nobody could read are
//! different states, and neither is a completed hand-off.

use std::fmt;

use crate::Refusal;
use crate::plan::{Plan, PlanKind, SkipReason, Step};

/// What a failure of one step does to the rest of the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OnFailure {
    /// Nothing after the failure can be honest, so nothing after it may be reported.
    Stop,
    /// The landing carries on, and the outcome says what is missing.
    Continue,
}

/// The stage of a landing a step belongs to, which is what a failure names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Stage {
    /// The tree: staging, unstaging, committing.
    Worktree,
    /// The push.
    Push,
    /// The pull request.
    PullRequest,
    /// The receipt comment.
    Receipt,
    /// Recording a checkpoint sha on the session.
    Record,
    /// The closure write.
    Close,
    /// The story's workflow state.
    StoryMove,
}

impl Stage {
    /// The stage's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Worktree => "worktree",
            Self::Push => "push",
            Self::PullRequest => "pull-request",
            Self::Receipt => "receipt",
            Self::Record => "record",
            Self::Close => "close",
            Self::StoryMove => "story-move",
        }
    }
}

impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What one step did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepStatus {
    /// The step happened. The value is what it produced: a commit's short sha, a pull request's
    /// address, or nothing.
    Done(Option<String>),
    /// The step did not happen, and why.
    Failed(String),
}

impl StepStatus {
    /// A step that happened and produced nothing to report.
    #[must_use]
    pub fn done() -> Self {
        Self::Done(None)
    }

    /// A step that happened and produced this: a sha, an address.
    #[must_use]
    pub fn produced(value: impl Into<String>) -> Self {
        Self::Done(Some(value.into()))
    }

    /// A step that did not happen, for this reason.
    #[must_use]
    pub fn failed(detail: impl Into<String>) -> Self {
        Self::Failed(detail.into())
    }

    /// What the step produced, if anything.
    #[must_use]
    pub fn produced_value(&self) -> Option<&str> {
        match self {
            Self::Done(value) => value.as_deref(),
            Self::Failed(_) => None,
        }
    }

    /// Whether the step failed.
    #[must_use]
    pub fn is_failed(&self) -> bool {
        matches!(self, Self::Failed(_))
    }
}

/// One step and what it did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepResult {
    step: Step,
    status: StepStatus,
}

impl StepResult {
    /// The step that was reported.
    #[must_use]
    pub fn step(&self) -> &Step {
        &self.step
    }

    /// What it did.
    #[must_use]
    pub fn status(&self) -> &StepStatus {
        &self.status
    }

    /// Whether it failed.
    #[must_use]
    pub fn is_failed(&self) -> bool {
        self.status.is_failed()
    }
}

impl fmt::Display for StepResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.status {
            StepStatus::Done(None) => write!(f, "done: {}", self.step),
            StepStatus::Done(Some(value)) => write!(f, "done: {} -> {value}", self.step),
            StepStatus::Failed(detail) => write!(f, "failed: {}: {detail}", self.step),
        }
    }
}

/// Whether the landing holds one thing: a pull request, a receipt.
///
/// `Unknown` is a separate answer from `Absent`, because a fact nobody could read is not a fact that is
/// not there. Rendering is never used to tell them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Evidence {
    /// It is there.
    Present,
    /// It is not there, and that is known.
    Absent,
    /// Nobody could find out.
    Unknown,
}

impl Evidence {
    /// The evidence's stable name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Absent => "absent",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for Evidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Every way this crate's answer differs from a plain landing, in the one order it reports them.
///
/// Some are known when the plan is made (`RuntimeOnlyIsNoChange`, `BaseUnconfirmed`,
/// `PullRequestListUnknown`) and some only when it runs (`PullRequestAbsent`, `ReceiptAbsent`,
/// `ReceiptUnknown`, `StoryNotMoved`, `CheckpointUnrecorded`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Deviation {
    /// The tree held nothing but runtime artifacts and nothing was ahead, so this landing is
    /// no-change rather than a push and a pull request containing a run's log. A change from the
    /// reference, which lands such a tree.
    RuntimeOnlyIsNoChange,
    /// The preferred base could not be checked, so the fallback was used.
    BaseUnconfirmed {
        /// The branch that could not be checked.
        branch: String,
        /// What the seam said.
        detail: String,
    },
    /// The open pull requests could not be listed, so this plan opens one and may find a duplicate.
    PullRequestListUnknown {
        /// What the seam said.
        detail: String,
    },
    /// The landing finished with no pull request in hand.
    PullRequestAbsent {
        /// What the pull request step said, or that the forge returned no address.
        detail: String,
    },
    /// The landing finished with no receipt posted, for the stated reason.
    ReceiptAbsent {
        /// Why nothing was posted.
        reason: SkipReason,
    },
    /// The comment list could not be read, so a receipt that might already be on the story was not
    /// posted again.
    ReceiptUnknown {
        /// What the seam said.
        detail: String,
    },
    /// The story was not moved to review.
    StoryNotMoved {
        /// What the move said.
        detail: String,
    },
    /// The checkpoint commit was made and pushed, and the short sha did not reach the session.
    CheckpointUnrecorded,
}

impl Deviation {
    /// The order deviations are reported in, which is this enum's own order and nothing else.
    #[must_use]
    pub const fn rank(&self) -> u8 {
        match self {
            Self::RuntimeOnlyIsNoChange => 0,
            Self::BaseUnconfirmed { .. } => 1,
            Self::PullRequestListUnknown { .. } => 2,
            Self::PullRequestAbsent { .. } => 3,
            Self::ReceiptAbsent { .. } => 4,
            Self::ReceiptUnknown { .. } => 5,
            Self::StoryNotMoved { .. } => 6,
            Self::CheckpointUnrecorded => 7,
        }
    }

    /// A stable name for this deviation.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::RuntimeOnlyIsNoChange => "runtime-only-is-no-change",
            Self::BaseUnconfirmed { .. } => "base-unconfirmed",
            Self::PullRequestListUnknown { .. } => "pull-request-list-unknown",
            Self::PullRequestAbsent { .. } => "pull-request-absent",
            Self::ReceiptAbsent { .. } => "receipt-absent",
            Self::ReceiptUnknown { .. } => "receipt-unknown",
            Self::StoryNotMoved { .. } => "story-not-moved",
            Self::CheckpointUnrecorded => "checkpoint-unrecorded",
        }
    }
}

impl fmt::Display for Deviation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RuntimeOnlyIsNoChange => f.write_str(
                "the tree held only runtime artifacts and nothing was ahead, so this is no-change \
                 rather than a push",
            ),
            Self::BaseUnconfirmed { branch, detail } => write!(
                f,
                "the preferred base {branch} could not be checked ({detail}), so the fallback was used"
            ),
            Self::PullRequestListUnknown { detail } => write!(
                f,
                "the open pull requests could not be listed ({detail}), so this plan opens one"
            ),
            Self::PullRequestAbsent { detail } => {
                write!(f, "no pull request is in hand: {detail}")
            }
            Self::ReceiptAbsent { reason } => {
                write!(f, "no receipt was posted: {}", reason.as_str())
            }
            Self::ReceiptUnknown { detail } => write!(
                f,
                "the comment list could not be read ({detail}), so no receipt was posted"
            ),
            Self::StoryNotMoved { detail } => {
                write!(f, "the story was not moved to review: {detail}")
            }
            Self::CheckpointUnrecorded => f.write_str(
                "the checkpoint was committed and pushed, and its short sha did not reach the session",
            ),
        }
    }
}

/// The state a landing or a checkpoint ends in.
///
/// Derived from the reports on every call. `handed-off` with both pieces of evidence present is a
/// completed hand-off and nothing else is; [`Outcome::landed`] is a wider question, because a landing
/// that closed its session without a pull request did land.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing has been reported yet.
    Planned,
    /// Some steps done, none failed, not all reported: a partial landing a re-run finishes.
    InProgress,
    /// There was nothing to land, and the session closed done with target no-change.
    NoChange,
    /// The session closed handed off, with whatever evidence the landing actually holds.
    HandedOff {
        /// Whether a pull request is in hand.
        pull_request: Evidence,
        /// Whether a receipt was posted.
        receipt: Evidence,
    },
    /// A checkpoint committed and pushed, recording this short sha when it had one.
    Checkpointed {
        /// The short sha the session was told, when it was told one.
        sha: Option<String>,
    },
    /// A checkpoint found nothing of its own to record: the tree was clean, or held only runtime state.
    NothingToCheckpoint,
    /// A step whose failure stops the landing failed, before the closure.
    Stopped {
        /// The stage that stopped it.
        at: Stage,
        /// What it said.
        detail: String,
    },
    /// The closure write was refused: the session is still running and the story did not move.
    CloseRefused {
        /// What the ledger said.
        detail: String,
    },
}

impl Outcome {
    /// The state's stable name.
    ///
    /// A hand-off is named for the evidence it actually holds, because a landing without a pull request
    /// and a landing without a receipt are different things to an operator and one name would hide
    /// one of them. `handed-off` alone means a completed hand-off: both pieces of evidence present.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::HandedOff {
                pull_request,
                receipt,
            } => match (pull_request, receipt) {
                (Evidence::Present, Evidence::Present) => "handed-off",
                (Evidence::Present, Evidence::Absent) => "handed-off-without-receipt",
                (Evidence::Present, Evidence::Unknown) => "handed-off-with-unknown-receipt",
                (Evidence::Absent, Evidence::Present) => "handed-off-without-pull-request",
                (Evidence::Absent, Evidence::Absent) => {
                    "handed-off-without-pull-request-or-receipt"
                }
                (Evidence::Absent, Evidence::Unknown) => {
                    "handed-off-without-pull-request-and-unknown-receipt"
                }
                (Evidence::Unknown, Evidence::Present) => "handed-off-with-unknown-pull-request",
                (Evidence::Unknown, Evidence::Absent) => {
                    "handed-off-with-unknown-pull-request-and-without-receipt"
                }
                (Evidence::Unknown, Evidence::Unknown) => "handed-off-unconfirmed",
            },
            Self::Planned => "planned",
            Self::InProgress => "in-progress",
            Self::NoChange => "no-change",
            Self::Checkpointed { .. } => "checkpointed",
            Self::NothingToCheckpoint => "nothing-to-checkpoint",
            Self::Stopped { .. } => "stopped",
            Self::CloseRefused { .. } => "close-refused",
        }
    }

    /// Whether the session was closed as handed off: the landing did happen, whatever it is short of.
    #[must_use]
    pub const fn landed(&self) -> bool {
        matches!(self, Self::HandedOff { .. })
    }

    /// Whether this is a completed hand-off: pushed, a pull request in hand, a receipt posted, the
    /// session closed and the story moved.
    ///
    /// A landing without a pull request is not one, and neither is a landing without a receipt.
    #[must_use]
    pub const fn is_complete_handoff(&self) -> bool {
        matches!(
            self,
            Self::HandedOff {
                pull_request: Evidence::Present,
                receipt: Evidence::Present,
            }
        )
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())?;
        match self {
            Self::HandedOff {
                pull_request,
                receipt,
            } => write!(f, " (pull request {pull_request}, receipt {receipt})"),
            Self::Checkpointed { sha: Some(sha) } => write!(f, " at {sha}"),
            Self::Stopped { at, detail } => write!(f, " at {at}: {detail}"),
            Self::CloseRefused { detail } => write!(f, ": {detail}"),
            _ => Ok(()),
        }
    }
}

/// A plan and the reports it earned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trail {
    plan: Plan,
    results: Vec<StepResult>,
    halted: bool,
}

impl Trail {
    /// Start a plan that has not been reported on.
    #[must_use]
    pub fn start(plan: Plan) -> Self {
        Self {
            plan,
            results: Vec::new(),
            halted: false,
        }
    }

    /// The plan being reported on.
    #[must_use]
    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    /// The reports so far, in the plan's order.
    #[must_use]
    pub fn results(&self) -> &[StepResult] {
        &self.results
    }

    /// The step an executor should perform next: the next unreported one, or nothing when the plan is
    /// complete or the landing has stopped.
    #[must_use]
    pub fn next(&self) -> Option<&Step> {
        if self.halted {
            return None;
        }
        self.plan.steps().get(self.results.len())
    }

    /// Whether a step whose failure stops the landing has failed.
    #[must_use]
    pub fn is_halted(&self) -> bool {
        self.halted
    }

    /// The steps that were never reported: everything after a stop, or everything after the last report.
    #[must_use]
    pub fn unreported(&self) -> &[Step] {
        self.plan.steps().get(self.results.len()..).unwrap_or(&[])
    }

    /// Report what the next step did.
    ///
    /// # Errors
    ///
    /// [`Refusal::Halted`] when an earlier step's failure stopped the landing, and
    /// [`Refusal::TrailComplete`] when every step has already been reported. Both are refusals rather
    /// than silent no-ops: an executor that reports a step after a stop believes it landed something it
    /// did not.
    pub fn advance(&mut self, status: StepStatus) -> Result<(), Refusal> {
        if self.halted {
            let at = self
                .results
                .iter()
                .find(|result| result.is_failed())
                .map_or(Stage::Worktree, |result| result.step.kind());
            return Err(Refusal::Halted { at });
        }
        let Some(step) = self.plan.steps().get(self.results.len()).cloned() else {
            return Err(Refusal::TrailComplete);
        };
        let stops = status.is_failed() && step.on_failure() == OnFailure::Stop;
        self.results.push(StepResult { step, status });
        if stops {
            self.halted = true;
        }
        Ok(())
    }

    /// The state this trail has reached, derived from its reports.
    #[must_use]
    pub fn outcome(&self) -> Outcome {
        if self.results.is_empty() {
            return Outcome::Planned;
        }
        if let Some(failed) = self
            .results
            .iter()
            .find(|result| result.is_failed() && result.step().on_failure() == OnFailure::Stop)
        {
            let detail = match failed.status() {
                StepStatus::Failed(detail) => detail.clone(),
                StepStatus::Done(_) => String::new(),
            };
            return match failed.step().kind() {
                Stage::Close => Outcome::CloseRefused { detail },
                at => Outcome::Stopped { at, detail },
            };
        }
        if self.results.len() < self.plan.steps().len() {
            return Outcome::InProgress;
        }
        match self.plan.kind() {
            PlanKind::NoChange => Outcome::NoChange,
            PlanKind::Landing => Outcome::HandedOff {
                pull_request: self.pull_request_evidence(),
                receipt: self.receipt_evidence(),
            },
            // A checkpoint that made a commit is a checkpoint, whether or not the short sha reached
            // the session; a checkpoint that committed nothing recorded nothing.
            PlanKind::Checkpoint => {
                let committed = self
                    .plan
                    .steps()
                    .iter()
                    .any(|step| matches!(step, Step::Commit { .. }));
                if committed {
                    Outcome::Checkpointed {
                        sha: self.checkpoint_sha(),
                    }
                } else {
                    Outcome::NothingToCheckpoint
                }
            }
        }
    }

    /// The short sha the checkpoint recorded, when it recorded one at all.
    #[must_use]
    pub fn checkpoint_sha(&self) -> Option<String> {
        self.results.iter().find_map(|result| match result.step() {
            Step::RecordCheckpoint { .. } => result.status().produced_value().map(str::to_owned),
            _ => None,
        })
    }

    /// Whether the story was moved to review.
    #[must_use]
    pub fn story_moved(&self) -> bool {
        self.results
            .iter()
            .any(|result| matches!(result.step(), Step::MoveStoryToReview) && !result.is_failed())
    }

    /// Everything about this landing that differs from a plain one: what the plan knew, and what the
    /// reports added, in one fixed order.
    #[must_use]
    pub fn deviations(&self) -> Vec<Deviation> {
        let mut deviations = self.plan.deviations().to_vec();
        deviations.extend(self.runtime_deviations());
        deviations.sort_by_key(Deviation::rank);
        deviations.dedup();
        deviations
    }

    /// Whether a pull request is in hand.
    fn pull_request_evidence(&self) -> Evidence {
        for result in &self.results {
            match result.step() {
                Step::ReusePullRequest { .. } => {
                    if result.is_failed() {
                        return Evidence::Absent;
                    }
                    return Evidence::Present;
                }
                Step::OpenPullRequest { .. } => {
                    return match result.status() {
                        StepStatus::Done(Some(address)) if !address.trim().is_empty() => {
                            Evidence::Present
                        }
                        _ => Evidence::Absent,
                    };
                }
                _ => {}
            }
        }
        Evidence::Unknown
    }

    /// Whether a receipt was posted.
    fn receipt_evidence(&self) -> Evidence {
        for result in &self.results {
            match result.step() {
                Step::PostReceiptComment { .. } => {
                    return if result.is_failed() {
                        Evidence::Absent
                    } else {
                        Evidence::Present
                    };
                }
                Step::ReceiptCommentExists { .. } => return Evidence::Present,
                Step::SkipReceiptComment { reason, .. } => {
                    return match reason {
                        SkipReason::ReceiptUnknown => Evidence::Unknown,
                        SkipReason::NoStory | SkipReason::StoryUnreadable => Evidence::Absent,
                    };
                }
                _ => {}
            }
        }
        Evidence::Unknown
    }

    /// The deviations the reports add to the plan's own.
    fn runtime_deviations(&self) -> Vec<Deviation> {
        let mut deviations = Vec::new();
        for result in &self.results {
            match result.step() {
                Step::ReusePullRequest { .. } | Step::OpenPullRequest { .. } => {
                    match result.status() {
                        StepStatus::Failed(detail) => {
                            deviations.push(Deviation::PullRequestAbsent {
                                detail: detail.clone(),
                            });
                        }
                        StepStatus::Done(None) => {
                            deviations.push(Deviation::PullRequestAbsent {
                                detail: "the forge returned no address".to_owned(),
                            });
                        }
                        StepStatus::Done(Some(_)) => {}
                    }
                }
                Step::SkipReceiptComment { reason, detail } => match reason {
                    SkipReason::ReceiptUnknown => {
                        deviations.push(Deviation::ReceiptUnknown {
                            detail: detail.clone(),
                        });
                    }
                    reason => deviations.push(Deviation::ReceiptAbsent { reason: *reason }),
                },
                Step::MoveStoryToReview => {
                    if let StepStatus::Failed(detail) = result.status() {
                        deviations.push(Deviation::StoryNotMoved {
                            detail: detail.clone(),
                        });
                    }
                }
                Step::RecordCheckpoint { .. } if result.is_failed() => {
                    deviations.push(Deviation::CheckpointUnrecorded);
                }
                _ => {}
            }
        }
        let records = self
            .plan
            .steps()
            .iter()
            .any(|step| matches!(step, Step::RecordCheckpoint { .. }));
        if self.plan.kind() == PlanKind::Checkpoint
            && records
            && self.results.len() == self.plan.steps().len()
            && self.checkpoint_sha().is_none()
        {
            deviations.push(Deviation::CheckpointUnrecorded);
        }
        deviations
    }
}

impl fmt::Display for Trail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.outcome(), self.plan)?;
        for result in &self.results {
            write!(f, "\n  {result}")?;
        }
        for step in self.unreported() {
            write!(f, "\n  unreported: {step}")?;
        }
        Ok(())
    }
}
