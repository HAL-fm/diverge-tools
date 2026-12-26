//! What an executed step produced, and the record of it that always exists.
//!
//! # One constructor, and it is not public
//!
//! [`StepOutcome`] holds its [`Evidence`] by value, and the only way to build one anywhere is
//! [`StepOutcome::recorded`], which takes an `Evidence` and is not exported. There is no `new`, no
//! `Default`, no public field and no builder: outside this crate a `StepOutcome` cannot be
//! constructed at all, and inside it cannot be constructed without the evidence. A success path that
//! forgot to record something would not compile, which is a different guarantee from a comment that
//! asks it not to. The tests exercise every branch a run can take and check the record on each,
//! rather than asserting the property in prose.
//!
//! # Both outcomes are recorded, and neither is a special case
//!
//! [`Evidence`] carries the step identity, the [`Status`], a coded reason, an optional detail, and
//! the hook that refused when a hook did. A completed step records the code `completed`; a step that
//! failed records the code the seam gave it. A hook refusal is a failure whose evidence names the
//! hook and the [`Stage`] it was declared in, so "the authority hook refused before the work" and
//! "the work itself failed" are two different records and never one ambiguous one.

use std::fmt;

use crate::identity::StepIdentity;
use crate::manifest::{Hook, Stage};
use crate::{Refusal, check_name, require};

/// Why a step could not be completed, as the seam that ran it reported it.
///
/// A code and an optional detail, like every refusal in this workspace: the code is what a routing
/// table and a metric are written against, and the detail is the sentence a person needs. Nothing
/// here invents a code - a seam that cannot name its fault cannot be routed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    code: String,
    detail: Option<String>,
}

impl Fault {
    /// A fault with a coded reason and no detail.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyField`] when the code is empty, or [`Refusal::InvalidName`] when it is not a
    /// lowercase slug.
    pub fn new(code: impl Into<String>) -> Result<Self, Refusal> {
        let code = code.into();
        check_name("fault code", &code)?;
        Ok(Self { code, detail: None })
    }

    /// A fault with a coded reason and a detail.
    ///
    /// # Errors
    ///
    /// As [`Fault::new`], plus [`Refusal::EmptyField`] when the detail is empty or whitespace only:
    /// a detail that says nothing is not a detail.
    pub fn detailed(code: impl Into<String>, detail: impl Into<String>) -> Result<Self, Refusal> {
        let mut fault = Self::new(code)?;
        let detail = detail.into();
        require("fault detail", &detail)?;
        fault.detail = Some(detail);
        Ok(fault)
    }

    /// The coded reason.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The detail, when the seam supplied one.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{}: {detail}", self.code),
            None => f.write_str(&self.code),
        }
    }
}

/// What an executed step came to.
///
/// Two states and no third. A step either completed, which means every declared pre-hook ran, the
/// work did not fault and every declared post-hook ran, or it failed somewhere on that path and the
/// evidence says where.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Status {
    /// Every declared hook and the work itself completed.
    Succeeded,
    /// Something on the path refused.
    Failed,
}

impl Status {
    /// The contract spelling, for a log line or a receipt.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
        }
    }

    /// Whether this is the failure state.
    #[must_use]
    pub const fn is_failure(self) -> bool {
        matches!(self, Self::Failed)
    }
}

impl fmt::Display for Status {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The hook that refused, and the stage it was declared in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookRecord {
    stage: Stage,
    hook: Hook,
}

impl HookRecord {
    /// The stage the hook was declared in.
    #[must_use]
    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// The hook.
    #[must_use]
    pub fn hook(&self) -> &Hook {
        &self.hook
    }
}

impl fmt::Display for HookRecord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} hook {}", self.stage, self.hook)
    }
}

/// The record of one executed step.
///
/// Always present on an outcome, and never narrowed: the fields are read by a caller that has to
/// show what happened, and none of them is optional except the two that can legitimately be absent -
/// a detail a seam did not supply, and the hook that refused when no hook did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    step: StepIdentity,
    status: Status,
    code: String,
    detail: Option<String>,
    hook: Option<HookRecord>,
}

impl Evidence {
    /// The record of a step that completed.
    #[must_use]
    pub fn completed(step: &StepIdentity) -> Self {
        Self {
            step: step.clone(),
            status: Status::Succeeded,
            code: "completed".to_owned(),
            detail: None,
            hook: None,
        }
    }

    /// The record of a step whose own work faulted.
    #[must_use]
    pub fn failed(step: &StepIdentity, fault: &Fault) -> Self {
        Self {
            step: step.clone(),
            status: Status::Failed,
            code: fault.code.clone(),
            detail: fault.detail.clone(),
            hook: None,
        }
    }

    /// The record of a step a hook refused, in the stage it was declared in.
    #[must_use]
    pub fn refused_by_hook(step: &StepIdentity, stage: Stage, hook: &Hook, fault: &Fault) -> Self {
        Self {
            step: step.clone(),
            status: Status::Failed,
            code: fault.code.clone(),
            detail: fault.detail.clone(),
            hook: Some(HookRecord {
                stage,
                hook: hook.clone(),
            }),
        }
    }

    /// The identity of the step this record is about.
    #[must_use]
    pub fn step(&self) -> &StepIdentity {
        &self.step
    }

    /// What the step came to.
    #[must_use]
    pub fn status(&self) -> Status {
        self.status
    }

    /// The coded reason: `completed`, or the code the seam reported.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The detail, when the seam supplied one.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// The hook that refused, when a hook did.
    ///
    /// `None` on a failure means the step's own work faulted: a body failure and a hook refusal are
    /// told apart here and nowhere else, so neither can be read as the other.
    #[must_use]
    pub fn hook(&self) -> Option<&HookRecord> {
        self.hook.as_ref()
    }
}

impl fmt::Display for Evidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}: {}", self.step, self.status, self.code)
    }
}

/// What one executed step produced.
///
/// See the [module docs](self): there is exactly one constructor, it takes an [`Evidence`], and it
/// is not public. That is what makes "no step outcome without an evidence record" a property of the
/// type rather than a promise in a comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepOutcome {
    evidence: Evidence,
}

impl StepOutcome {
    /// Record an outcome from its evidence. The only constructor there is.
    pub(crate) fn recorded(evidence: Evidence) -> Self {
        Self { evidence }
    }

    /// The record of this step.
    #[must_use]
    pub fn evidence(&self) -> &Evidence {
        &self.evidence
    }

    /// What the step came to, as its evidence states it.
    #[must_use]
    pub fn status(&self) -> Status {
        self.evidence.status
    }

    /// Whether the step failed.
    #[must_use]
    pub fn is_failure(&self) -> bool {
        self.evidence.status.is_failure()
    }
}

impl fmt::Display for StepOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.evidence)
    }
}
