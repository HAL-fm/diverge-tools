//! The receipt for one outcome: what happened, when, who did it, and what carried it to the bus.
//!
//! A receipt is a field of the subject it accounts for (`config-subject.schema.json` lines 87-101),
//! so its `action` is one of the contract's six values and its `activityRef` is the IRI of the
//! activity that carried the same outcome. The reference derives the action from a result and then
//! stamps the receipt from the machine's clock (`receipts.py` lines 121-143).

use std::fmt;

use crate::refusal::{Path, Refusal, Violation};
use crate::time;
use crate::uri;
use crate::value::{Map, Value, map};

/// The contract's `action` vocabulary: what a receipt says happened.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    /// The subject was observed.
    Observed,
    /// A dry run planned a change and applied nothing.
    Planned,
    /// An apply succeeded.
    Applied,
    /// A change was rolled back.
    RolledBack,
    /// An authority was revoked.
    Revoked,
    /// An apply failed.
    Failed,
    /// A value outside the contract's six, carried so a record can be checked and refused rather
    /// than dropped.
    Other(String),
}

impl Action {
    /// The contract's spelling.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Action::Observed => "observed",
            Action::Planned => "planned",
            Action::Applied => "applied",
            Action::RolledBack => "rolled_back",
            Action::Revoked => "revoked",
            Action::Failed => "failed",
            Action::Other(text) => text,
        }
    }

    /// Read an action, keeping a value the contract does not know as [`Action::Other`].
    #[must_use]
    pub fn parse(text: &str) -> Self {
        match text {
            "observed" => Action::Observed,
            "planned" => Action::Planned,
            "applied" => Action::Applied,
            "rolled_back" => Action::RolledBack,
            "revoked" => Action::Revoked,
            "failed" => Action::Failed,
            other => Action::Other(other.to_owned()),
        }
    }

    /// Whether the contract lists this action.
    #[must_use]
    pub fn is_known(&self) -> bool {
        !matches!(self, Action::Other(_))
    }

    /// The action an outcome is receipted as: `planned` for a dry run, `applied` for a success,
    /// `failed` otherwise (`receipts.py` lines 121-126).
    ///
    /// The order matters: a dry run that succeeded is a plan, not an apply.
    #[must_use]
    pub fn for_outcome(outcome: &Outcome) -> Self {
        if outcome.success && outcome.dry_run {
            Action::Planned
        } else if outcome.success {
            Action::Applied
        } else {
            Action::Failed
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// The counts one plan or apply produced.
///
/// Counts are `u64` and are never narrowed: they are rendered into the summary as their exact
/// decimal text, and [`Counts::parts_total`] adds them with checked arithmetic so an overflowing
/// total is `None` rather than a wrapped number.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Subjects provisioned.
    pub provisioned: u64,
    /// Subjects updated.
    pub updated: u64,
    /// Peers established.
    pub peered: u64,
    /// Subjects deprovisioned.
    pub deprovisioned: u64,
    /// The number of changes the plan or apply saw, as the caller counted them.
    pub diff: u64,
}

impl Counts {
    /// Every count at zero.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A count of changes with every part at zero.
    #[must_use]
    pub fn with_diff(diff: u64) -> Self {
        Self {
            diff,
            ..Self::default()
        }
    }

    /// The four part counts added together, or `None` if the sum does not fit a `u64`.
    ///
    /// [`Counts::diff`] is the caller's own count of changes and is not part of this sum.
    #[must_use]
    pub fn parts_total(&self) -> Option<u64> {
        self.provisioned
            .checked_add(self.updated)?
            .checked_add(self.peered)?
            .checked_add(self.deprovisioned)
    }

    /// The counts as one object, in the contract's spelling.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::Object(map([
            ("provisioned", Value::from(self.provisioned)),
            ("updated", Value::from(self.updated)),
            ("peered", Value::from(self.peered)),
            ("deprovisioned", Value::from(self.deprovisioned)),
        ]))
    }
}

/// What went wrong, and in which phase.
///
/// A phase is optional: the reference's `error_phase` may be absent, and a phase is never invented
/// to fill the gap (gotcha 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The phase the failure happened in, when the caller knows one.
    pub phase: Option<String>,
    /// What went wrong. A failure with an empty message is no explanation at all, so it cannot
    /// carry a rejection.
    pub message: String,
}

impl Failure {
    /// A failure with a message and no phase.
    #[must_use]
    pub fn new(message: &str) -> Self {
        Self {
            phase: None,
            message: message.to_owned(),
        }
    }

    /// The same failure, in a named phase.
    #[must_use]
    pub fn in_phase(self, phase: &str) -> Self {
        Self {
            phase: Some(phase.to_owned()),
            ..self
        }
    }
}

/// One plan or apply: whether it succeeded, whether it wrote anything, what it counted, and what
/// failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The tenant the cycle ran for.
    pub tenant: String,
    /// Whether the cycle succeeded.
    pub success: bool,
    /// Whether the cycle was a dry run.
    pub dry_run: bool,
    /// What the cycle counted.
    pub counts: Counts,
    /// What failed, if anything did.
    pub failure: Option<Failure>,
}

impl Outcome {
    /// A successful apply for a tenant.
    #[must_use]
    pub fn applied(tenant: &str) -> Self {
        Self {
            tenant: tenant.to_owned(),
            success: true,
            dry_run: false,
            counts: Counts::default(),
            failure: None,
        }
    }

    /// A successful dry run for a tenant.
    #[must_use]
    pub fn planned(tenant: &str) -> Self {
        Self {
            dry_run: true,
            ..Self::applied(tenant)
        }
    }

    /// A failed cycle for a tenant, carrying why.
    #[must_use]
    pub fn failed(tenant: &str, failure: Failure) -> Self {
        Self {
            success: false,
            failure: Some(failure),
            ..Self::applied(tenant)
        }
    }

    /// The same outcome with these counts.
    #[must_use]
    pub fn with_counts(self, counts: Counts) -> Self {
        Self { counts, ..self }
    }

    /// The same outcome carrying this failure.
    ///
    /// A success may carry one: the reference renders it, and the action stays a success (gotcha 8).
    #[must_use]
    pub fn with_failure(self, failure: Failure) -> Self {
        Self {
            failure: Some(failure),
            ..self
        }
    }

    /// The action this outcome is receipted as.
    #[must_use]
    pub fn action(&self) -> Action {
        Action::for_outcome(self)
    }

    /// The human-readable summary the receipt carries (`receipts.py` lines 127-135).
    ///
    /// `tenant=... success=True dry_run=False provisioned=... updated=... peered=...
    /// deprovisioned=... diff=...`, then ` error=<message>` when there is one, with
    /// `error_phase=<phase>` in front of it only when a phase was supplied. The booleans keep the
    /// reference's `True`/`False` spelling so an existing summary reads the same; a phase that is
    /// absent is left out rather than printed as `None` (gotcha 8).
    #[must_use]
    pub fn summary(&self) -> String {
        let mut text = format!(
            "tenant={} success={} dry_run={} provisioned={} updated={} peered={} deprovisioned={} diff={}",
            self.tenant,
            render_bool(self.success),
            render_bool(self.dry_run),
            self.counts.provisioned,
            self.counts.updated,
            self.counts.peered,
            self.counts.deprovisioned,
            self.counts.diff
        );
        if let Some(failure) = &self.failure
            && !failure.message.is_empty()
        {
            if let Some(phase) = &failure.phase
                && !phase.is_empty()
            {
                text.push_str(" error_phase=");
                text.push_str(phase);
            }
            text.push_str(" error=");
            text.push_str(&failure.message);
        }
        text
    }
}

/// A receipt: one outcome, at one instant, carried by one activity.
///
/// Plain data, so a caller may assemble one -- from storage, from another process, or to check a
/// value it did not build -- and [`Receipt::check`] says whether the contract admits it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// When the outcome happened: an RFC 3339 instant.
    pub at: String,
    /// Who is accountable for it. A label, not an IRI: the contract puts no format on this field
    /// (`config-subject.schema.json` line 95).
    pub actor: String,
    /// What happened.
    pub action: Action,
    /// The IRI of the activity that carries the same outcome.
    pub activity_ref: String,
    /// The summary, when the receipt carries one.
    pub result: Option<String>,
}

impl Receipt {
    /// Whether this receipt may be attached to a subject: every required field present and shaped
    /// as the contract asks (`config-subject.schema.json` lines 90-99).
    pub fn check(&self) -> Result<(), Refusal> {
        let mut violations = Vec::new();
        self.collect(&mut violations);
        refuse_if(violations)
    }

    /// The same check, appending to a list the caller already holds.
    pub(crate) fn collect(&self, violations: &mut Vec<Violation>) {
        self.collect_at(Path::root(), violations);
    }

    /// The same check, with every path rooted at `base` -- `receipts[0]`, in a subject.
    pub(crate) fn collect_at(&self, base: Path, violations: &mut Vec<Violation>) {
        let at = |key: &str| base.clone().with_key(key);
        if !time::reads_as_instant(&self.at) {
            violations.push(Violation::new(
                at("at"),
                format!(
                    "{:?} is not an RFC 3339 instant such as 2026-01-02T03:04:05.678Z",
                    self.at
                ),
            ));
        }
        if self.actor.is_empty() {
            violations.push(Violation::new(
                at("actor"),
                "is required and may not be empty",
            ));
        }
        if !self.action.is_known() {
            violations.push(Violation::new(
                at("action"),
                format!(
                    "{:?} is not one of the contract's actions: observed, planned, applied, rolled_back, revoked, failed",
                    self.action.as_str()
                ),
            ));
        }
        if !uri::is_absolute(&self.activity_ref) {
            violations.push(Violation::new(
                at("activityRef"),
                format!("{:?} is not an absolute URI", self.activity_ref),
            ));
        }
    }

    /// The receipt as a JSON object, keys in the contract's spelling.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut object: Map = map([
            ("at", Value::from(self.at.as_str())),
            ("actor", Value::from(self.actor.as_str())),
            ("action", Value::from(self.action.as_str())),
            ("activityRef", Value::from(self.activity_ref.as_str())),
        ]);
        if let Some(result) = &self.result {
            object.insert("result".to_owned(), Value::from(result.as_str()));
        }
        Value::Object(object)
    }

    /// The receipt as compact JSON, keys sorted.
    #[must_use]
    pub fn to_json(&self) -> String {
        self.to_value().to_json()
    }
}

/// The reference's `str(True)`: a summary that reads the same as the ones already in a log.
fn render_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

/// A refusal for a non-empty list of violations, or `Ok` for an empty one.
pub(crate) fn refuse_if(violations: Vec<Violation>) -> Result<(), Refusal> {
    if violations.is_empty() {
        Ok(())
    } else {
        Err(Refusal::contract(violations))
    }
}
