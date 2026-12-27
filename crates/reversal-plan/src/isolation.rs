//! Planning the emergency isolation of one tenant's access paths, and the resume that undoes it.
//!
//! The reference's `Isolator` (isolation.py) closes every access path a tenant actually has, in a
//! declared order (lines 28-30, 103-118), continues past a failing path, then marks the tenant
//! suspended and records a store failure beside the paths that failed (lines 66-79). `resume` undoes
//! it in the opposite order (line 153). Both are dry runs unless applied (lines 57-64, 141-147).
//!
//! This module keeps all of that and changes four things the gotchas name:
//!
//! - the access-path list is the caller's, in the caller's order, rather than a built-in tuple, so
//!   the deployment's vocabulary never enters the crate;
//! - a resume preview shows the order the resume will act in, which is the reverse of the closed
//!   order ([gotcha 1](crate#gotchas), same defect as the rollback preview);
//! - an unreadable store arrives as [`StoreView::Unavailable`] rather than as a stub the crate
//!   invents, and the result says which case applied ([gotcha 6](crate#gotchas));
//! - the crate does not check that a tenant was isolated before resuming it
//!   ([gotcha 7](crate#gotchas)); see [`IsolationRequest::plan`].

use crate::finding::Finding;
use crate::instant::Instant;
use crate::outcome::{Completeness, StepOutcome};
use crate::receipt::{Action, Detail, Failure, Outcome, Parts, Receipt, Retention};
use crate::refusal::{Refusal, blank};

/// The name a store failure is recorded under, in the reference's own words (isolation.py, line 79).
///
/// It is not an access path: it is the tenant record write, which happens after the paths. The two
/// are reported in one list because both mean "this part of the act did not happen", and the caller
/// needs one place to read that.
pub const STORE: &str = "store";

/// A path's recorded state.
///
/// A path the tenant does not have is not listed at all, which is how the reference's `getattr(...,
/// None)` check reads (isolation.py, lines 110-117). `pending`, `failed` and `skipped` are present
/// and not closable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathStatus {
    /// The path is in place and can be closed.
    Ok,
    /// The path is recorded but not settled.
    Pending,
    /// The path is recorded and in a failed state.
    Failed,
    /// The path was recorded as skipped.
    Skipped,
}

impl PathStatus {
    /// A stable word for this state.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Pending => "pending",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }
}

/// One access path and its recorded state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathState {
    name: String,
    status: PathStatus,
}

impl PathState {
    /// A path with its state.
    ///
    /// A blank name is not refused here but at the list, where its position is known:
    /// [`StoreView::read`]. An unnamed path would enter a receipt as an empty field and read as a
    /// step that ran.
    #[must_use]
    pub fn new(name: &str, status: PathStatus) -> Self {
        Self {
            name: name.to_owned(),
            status,
        }
    }

    /// The path's name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The path's recorded state.
    #[must_use]
    pub const fn status(&self) -> PathStatus {
        self.status
    }
}

/// What the caller could see of the tenant when it planned the operation.
///
/// The reference asks its store, and when the store is down it substitutes a stub that marks every
/// known path `ok`, so an isolation during an outage attempts everything (engine.py, lines 911-941).
/// That is deliberate, and it cannot tell an unreachable store from a tenant that does not exist
/// ([gotcha 6](crate#gotchas)). Here the caller says which of the two worlds it is in:
///
/// - [`StoreView::Read`]: the tenant was read, and these are its paths in declared order. A path not
///   listed is a path the tenant does not have.
/// - [`StoreView::Unavailable`]: the tenant could not be read, and these are the paths the
///   deployment declares. All of them are planned, and the plan carries a
///   [`Finding::StoreUnavailable`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreView {
    /// The tenant was read.
    Read(Vec<PathState>),
    /// The tenant could not be read; every declared path is planned.
    Unavailable(Vec<String>),
}

impl StoreView {
    /// The tenant was read.
    ///
    /// # Errors
    ///
    /// [`Refusal::EmptyPath`] for a blank name, naming its position, and
    /// [`Refusal::DuplicatePath`] when one name is listed twice: closing it twice and reopening it
    /// twice would disagree with a receipt that names it twice in one scope.
    pub fn read(paths: Vec<PathState>) -> Result<Self, Refusal> {
        for (position, path) in paths.iter().enumerate() {
            if blank(path.name()) {
                return Err(Refusal::EmptyPath { position });
            }
        }
        refuse_duplicates(paths.iter().map(|path| path.name()))?;
        Ok(Self::Read(paths))
    }

    /// The tenant could not be read, so every declared path is planned.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicatePath`] for a repeated name, [`Refusal::EmptyPath`] for a blank one, and
    /// [`Refusal::NoDeclaredPaths`] for an empty list: an unavailable store with nothing declared
    /// would plan an empty closure and read as a tenant that was isolated.
    pub fn unavailable(paths: Vec<String>) -> Result<Self, Refusal> {
        if paths.is_empty() {
            return Err(Refusal::NoDeclaredPaths);
        }
        for (position, name) in paths.iter().enumerate() {
            if blank(name) {
                return Err(Refusal::EmptyPath { position });
            }
        }
        refuse_duplicates(paths.iter().map(String::as_str))?;
        Ok(Self::Unavailable(paths))
    }

    /// Whether the tenant was read.
    #[must_use]
    pub const fn is_read(&self) -> bool {
        matches!(self, Self::Read(_))
    }

    /// The paths that can be acted on, in declared order.
    fn plannable(&self) -> Vec<String> {
        match self {
            Self::Read(paths) => paths
                .iter()
                .filter(|path| path.status == PathStatus::Ok)
                .map(|path| path.name.clone())
                .collect(),
            Self::Unavailable(paths) => paths.clone(),
        }
    }
}

/// Which world the plan was made in, carried on the plan and the result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    /// The tenant was read.
    Read,
    /// The tenant could not be read, so every declared path was planned.
    Unavailable,
}

impl ViewKind {
    /// A stable word for this view.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Unavailable => "unavailable",
        }
    }
}

/// What is being done to the paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// Close them, in declared order.
    Isolate,
    /// Reopen them, in reverse declared order.
    Resume,
}

impl Operation {
    /// A stable word for this operation.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Isolate => "isolate",
            Self::Resume => "resume",
        }
    }

    /// The receipt action this operation records.
    #[must_use]
    pub const fn action(self) -> Action {
        match self {
            Self::Isolate => Action::Isolate,
            Self::Resume => Action::Resume,
        }
    }
}

/// What the caller's adapter reported for the tenant record write.
///
/// The reference sets the tenant's status and calls the store, and records the failure in `failed`
/// under `store` (isolation.py, lines 75-79) rather than raising: an isolation that closed every path
/// but could not write the record has still closed every path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreOutcome {
    /// The tenant record was written.
    Written,
    /// The tenant record could not be written.
    Failed {
        /// What the store said.
        reason: String,
    },
}

impl StoreOutcome {
    /// A failed write carrying this reason.
    #[must_use]
    pub fn failed(reason: &str) -> Self {
        Self::Failed {
            reason: reason.to_owned(),
        }
    }
}

/// A request to isolate or resume one tenant, with everything the crate needs to plan it.
#[derive(Debug, Clone, PartialEq)]
pub struct IsolationRequest {
    tenant: String,
    reason: String,
    actor: String,
    view: StoreView,
    at: Instant,
    activity_ref: Option<String>,
    retention: Option<Retention>,
}

impl IsolationRequest {
    /// A request for one tenant.
    ///
    /// # Errors
    ///
    /// [`Refusal::MissingReason`] when the reason is absent, empty or whitespace only. The reference
    /// refuses it in the same words (isolation.py, lines 49-54).
    pub fn new(
        tenant: &str,
        reason: &str,
        actor: &str,
        view: StoreView,
        at: Instant,
    ) -> Result<Self, Refusal> {
        if blank(reason) {
            return Err(Refusal::MissingReason);
        }
        Ok(Self {
            tenant: tenant.to_owned(),
            reason: reason.to_owned(),
            actor: actor.to_owned(),
            view,
            at,
            activity_ref: None,
            retention: None,
        })
    }

    /// The reference the receipt carries. Defaults to `isolate:<tenant>`, as the reference does
    /// (isolation.py, line 85).
    #[must_use]
    pub fn under(mut self, reference: &str) -> Self {
        self.activity_ref = Some(reference.to_owned());
        self
    }

    /// The retention class the receipt carries. Absent unless the caller supplies one
    /// ([gotcha 11](crate#gotchas)).
    #[must_use]
    pub fn with_retention(mut self, retention: Retention) -> Self {
        self.retention = Some(retention);
        self
    }

    /// The tenant.
    #[must_use]
    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    /// The reason.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// The reference the receipt will carry.
    #[must_use]
    pub fn activity_ref(&self) -> String {
        match &self.activity_ref {
            Some(reference) => reference.clone(),
            None => format!("isolate:{}", self.tenant),
        }
    }

    /// The paths this operation would act on, in the order it would act on them.
    ///
    /// This is the preview, and it is computed the same way whether or not anyone applies it: a
    /// resume names its paths in reverse declared order, which is the order it reopens them
    /// (isolation.py, line 153). The reference's own dry run returns the declared order for a resume
    /// (line 143) while it reopens in reverse, so its preview shows an order the act does not use.
    ///
    /// Nothing here checks that the tenant was isolated before a resume
    /// ([gotcha 7](crate#gotchas)): resuming a tenant that was never isolated reopens paths it
    /// already has, and the caller's adapter outcomes say what that did. The receipt records the act
    /// either way, which is what makes a mistaken resume visible.
    #[must_use]
    pub fn plan(&self, operation: Operation) -> IsolationPlan {
        let plannable = self.view.plannable();
        let mut findings = Vec::new();
        if let StoreView::Unavailable(paths) = &self.view {
            findings.push(Finding::StoreUnavailable {
                tenant: self.tenant.clone(),
                paths: paths.len(),
            });
        }
        if plannable.is_empty() {
            findings.push(Finding::NoOpenPaths {
                tenant: self.tenant.clone(),
            });
        }
        let view = if self.view.is_read() {
            ViewKind::Read
        } else {
            ViewKind::Unavailable
        };
        let steps = match operation {
            Operation::Isolate => plannable,
            Operation::Resume => plannable.into_iter().rev().collect(),
        };
        IsolationPlan {
            tenant: self.tenant.clone(),
            operation,
            view,
            steps,
            findings,
        }
    }

    /// The record of the act, from the outcomes the caller's adapters reported.
    ///
    /// # Errors
    ///
    /// [`Refusal::OutcomeCount`] when the outcome list is not the length of the plan. Every planned
    /// path is attempted, so a short list is a caller bug rather than a partial act.
    pub fn apply(
        &self,
        operation: Operation,
        outcomes: &[StepOutcome],
        store: &StoreOutcome,
    ) -> Result<Isolation, Refusal> {
        let plan = self.plan(operation);
        if outcomes.len() != plan.steps.len() {
            return Err(Refusal::OutcomeCount {
                planned: plan.steps.len(),
                supplied: outcomes.len(),
            });
        }

        let mut acted: Vec<String> = Vec::new();
        let mut failed: Vec<Failure> = Vec::new();
        for (path, outcome) in plan.steps.iter().zip(outcomes) {
            match outcome {
                StepOutcome::Done => acted.push(path.clone()),
                StepOutcome::Failed { reason } => failed.push(Failure::new(path, reason)),
            }
        }
        if let StoreOutcome::Failed { reason } = store {
            failed.push(Failure::new(STORE, reason));
        }

        let completeness = if failed.is_empty() {
            Completeness::Complete
        } else {
            Completeness::Partial
        };
        let result = if failed.is_empty() {
            Outcome::Ok
        } else {
            Outcome::Partial
        };
        let detail = match operation {
            Operation::Isolate => Detail::Isolation {
                closed: acted.clone(),
                failed: failed.clone(),
            },
            Operation::Resume => Detail::Resume {
                reopened: acted.clone(),
                failed: failed.clone(),
            },
        };
        let receipt = Receipt::new(Parts {
            at: self.at,
            actor: self.actor.clone(),
            activity_ref: self.activity_ref(),
            result,
            tenant: self.tenant.clone(),
            systems: plan.steps.clone(),
            reason: Some(self.reason.clone()),
            detail,
            retention: self.retention.clone(),
        });

        Ok(Isolation {
            tenant: plan.tenant.clone(),
            operation,
            view: plan.view,
            planned: plan.steps.clone(),
            acted,
            failed,
            completeness,
            receipt,
            findings: plan.findings.clone(),
        })
    }
}

/// What an isolation or a resume would do.
#[derive(Debug, Clone, PartialEq)]
pub struct IsolationPlan {
    tenant: String,
    operation: Operation,
    view: ViewKind,
    steps: Vec<String>,
    findings: Vec<Finding>,
}

impl IsolationPlan {
    /// The tenant.
    #[must_use]
    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    /// Whether this is an isolation or a resume.
    #[must_use]
    pub const fn operation(&self) -> Operation {
        self.operation
    }

    /// Which world the plan was made in.
    #[must_use]
    pub const fn view(&self) -> ViewKind {
        self.view
    }

    /// The paths the operation would act on, in the order it would act on them:
    /// `would_close` for an isolation, `would_reopen` for a resume.
    #[must_use]
    pub fn steps(&self) -> &[String] {
        &self.steps
    }

    /// What the plan found.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }
}

/// What an isolation or a resume did.
#[derive(Debug, Clone, PartialEq)]
pub struct Isolation {
    tenant: String,
    operation: Operation,
    view: ViewKind,
    planned: Vec<String>,
    acted: Vec<String>,
    failed: Vec<Failure>,
    completeness: Completeness,
    receipt: Receipt,
    findings: Vec<Finding>,
}

impl Isolation {
    /// The tenant.
    #[must_use]
    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    /// Whether this was an isolation or a resume.
    #[must_use]
    pub const fn operation(&self) -> Operation {
        self.operation
    }

    /// Which world the act was planned in.
    #[must_use]
    pub const fn view(&self) -> ViewKind {
        self.view
    }

    /// The paths the act was planned over, in the order it acted on them.
    #[must_use]
    pub fn planned(&self) -> &[String] {
        &self.planned
    }

    /// The paths that were closed, or reopened, in the order they succeeded.
    #[must_use]
    pub fn acted(&self) -> &[String] {
        &self.acted
    }

    /// The paths that failed, plus the store when its write failed.
    #[must_use]
    pub fn failed(&self) -> &[Failure] {
        &self.failed
    }

    /// The store write's failure, when there was one.
    #[must_use]
    pub fn store_failure(&self) -> Option<&Failure> {
        self.failed.iter().find(|failure| failure.step() == STORE)
    }

    /// How much of the plan was carried out.
    #[must_use]
    pub const fn completeness(&self) -> Completeness {
        self.completeness
    }

    /// Whether every planned path was acted on and the store accepted the tenant record.
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        matches!(self.completeness, Completeness::Complete)
    }

    /// The receipt for this act, ready for the caller to write.
    #[must_use]
    pub const fn receipt(&self) -> &Receipt {
        &self.receipt
    }

    /// What the plan found.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }
}

/// Refuse the first repeated name, in declared order.
///
/// The list's order is the caller's declaration, so the first repeat is a stable answer; no ranking
/// table is needed to make this deterministic.
fn refuse_duplicates<'a>(names: impl Iterator<Item = &'a str>) -> Result<(), Refusal> {
    let mut seen: Vec<&str> = Vec::new();
    for name in names {
        if seen.contains(&name) {
            return Err(Refusal::DuplicatePath {
                path: name.to_owned(),
            });
        }
        seen.push(name);
    }
    Ok(())
}
