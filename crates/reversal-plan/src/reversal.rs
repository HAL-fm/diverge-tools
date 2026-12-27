//! Planning the reversal of one recorded run.
//!
//! The reference's `rollback` (engine.py, lines 814-909) reads the log, refuses a run a later run for
//! the same tenant superseded (lines 848-855), recognises one already reversed (lines 839-846), and
//! reverses the recorded steps in reverse order (line 857). This module keeps that order of
//! questions and returns the answer as a value.
//!
//! Three things the reference does are not repeated here, each for a reason a gotcha names:
//!
//! - the preview is computed whether or not the act will be applied ([gotcha 1](crate#gotchas));
//! - a partial reversal is reported as partial, and the failed steps are handed back so the caller
//!   can plan them again ([gotcha 3](crate#gotchas));
//! - no step is special-cased. The reference parks the database instead of dropping it (engine.py,
//!   lines 876-883), because dropping is irreversible; here the caller's [`StepOutcome`] says what
//!   happened, so an irreversible step is the caller's to refuse rather than this crate's to
//!   rewrite.

use crate::finding::Finding;
use crate::instant::Instant;
use crate::outcome::{Completeness, StepOutcome};
use crate::receipt::{Detail, Failure, Outcome, Parts, Receipt, Retention};
use crate::refusal::Refusal;
use crate::run::{MarkBy, Runs};

/// What planning a run concluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The run can be reversed, and the plan names the steps in the order to reverse them.
    Reversible,
    /// The log says the run was already reversed, so the plan names nothing.
    ///
    /// This is a verdict rather than a refusal because the reference answers it rather than raising
    /// (engine.py, lines 839-846), and because it is checked before supersession: a run that was
    /// reversed and then superseded reports this verdict, not supersession ([gotcha
    /// 2](crate#gotchas)).
    AlreadyReversed {
        /// When the reversal was recorded, when the record carried an instant.
        at: Option<Instant>,
        /// Which record made the claim.
        by: MarkBy,
    },
}

impl Verdict {
    /// A stable code for this verdict.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Reversible => "reversible",
            Self::AlreadyReversed { .. } => "already_reversed",
        }
    }
}

/// What a reversal would do, or would have done.
///
/// The plan is the preview. [`Plan::would_reverse`] is the list of steps in the order
/// [`Plan::reverse`] will hand to the caller, computed from the run whether or not anyone applies
/// it. The reference computes it only when applying (engine.py, line 857:
/// `steps = list(reversed(run.actions)) if apply else []`), so its dry run - the default, and the
/// operator's only preview - previews nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    run_id: String,
    tenant: String,
    verdict: Verdict,
    steps: Vec<String>,
    findings: Vec<Finding>,
}

impl Plan {
    /// The run the plan is about.
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// The tenant the run belongs to.
    #[must_use]
    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    /// What planning concluded.
    #[must_use]
    pub const fn verdict(&self) -> Verdict {
        self.verdict
    }

    /// The steps to reverse, in the order to reverse them: the recorded order, reversed.
    ///
    /// Duplicates are kept, because a step recorded twice was done twice and has to be undone twice.
    /// A run with no recorded steps has an empty list, and reversing it is complete by definition
    /// ([gotcha 5](crate#gotchas)).
    #[must_use]
    pub fn would_reverse(&self) -> &[String] {
        &self.steps
    }

    /// Whether this plan names steps that can be reversed.
    #[must_use]
    pub const fn is_reversible(&self) -> bool {
        matches!(self.verdict, Verdict::Reversible)
    }

    /// What the rebuild found about this run.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// Turn the outcomes the caller's adapters reported into the result and the receipt.
    ///
    /// `outcomes` arrives positionally, one per entry of [`Plan::would_reverse`], because a step
    /// recorded twice is planned twice and one of the two attempts can fail.
    ///
    /// # Errors
    ///
    /// [`Refusal::PlanNotReversible`] when this plan names nothing to reverse, and
    /// [`Refusal::OutcomeCount`] when the outcome list is not the length of the plan. Both are
    /// refusals rather than a shortened receipt: a receipt that silently dropped a planned step
    /// would report an act that did not happen.
    pub fn reverse(
        &self,
        outcomes: &[StepOutcome],
        actor: &str,
        at: Instant,
        retention: Option<Retention>,
    ) -> Result<Reversal, Refusal> {
        if !self.is_reversible() {
            return Err(Refusal::PlanNotReversible {
                run: self.run_id.clone(),
                verdict: self.verdict.code(),
            });
        }
        if outcomes.len() != self.steps.len() {
            return Err(Refusal::OutcomeCount {
                planned: self.steps.len(),
                supplied: outcomes.len(),
            });
        }

        let mut reversed: Vec<String> = Vec::new();
        let mut failed: Vec<Failure> = Vec::new();
        for (step, outcome) in self.steps.iter().zip(outcomes) {
            match outcome {
                StepOutcome::Done => reversed.push(step.clone()),
                StepOutcome::Failed { reason } => failed.push(Failure::new(step, reason)),
            }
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
        let receipt = Receipt::new(Parts {
            at,
            actor: actor.to_owned(),
            activity_ref: self.run_id.clone(),
            result,
            tenant: self.tenant.clone(),
            systems: self.steps.clone(),
            reason: None,
            detail: Detail::Reversal {
                reversed: reversed.clone(),
                failed: failed.clone(),
            },
            retention,
        });

        Ok(Reversal {
            run_id: self.run_id.clone(),
            tenant: self.tenant.clone(),
            attempted: self.steps.clone(),
            reversed,
            failed,
            completeness,
            receipt,
            findings: self.findings.clone(),
        })
    }
}

impl Runs {
    /// Plan the reversal of one recorded run.
    ///
    /// # Errors
    ///
    /// [`Refusal::UnknownRun`] when no record starts this run, and [`Refusal::Superseded`] when a
    /// later run for the same tenant started after it.
    pub fn plan_reversal(&self, run_id: &str) -> Result<Plan, Refusal> {
        let run = self.run(run_id).ok_or_else(|| Refusal::UnknownRun {
            run: run_id.to_owned(),
        })?;
        let findings = self.findings_for(run_id);

        if let Some(mark) = run.mark() {
            return Ok(Plan {
                run_id: run_id.to_owned(),
                tenant: run.tenant().to_owned(),
                verdict: Verdict::AlreadyReversed {
                    at: mark.at(),
                    by: mark.by(),
                },
                steps: Vec::new(),
                findings,
            });
        }

        if let Some(newer) = self.superseded_by(run_id) {
            return Err(Refusal::Superseded {
                run: run_id.to_owned(),
                by: newer.run_id().to_owned(),
                started_at: newer.started_at(),
            });
        }

        Ok(Plan {
            run_id: run_id.to_owned(),
            tenant: run.tenant().to_owned(),
            verdict: Verdict::Reversible,
            steps: run.steps().iter().rev().cloned().collect(),
            findings,
        })
    }
}

/// What a reversal did.
#[derive(Debug, Clone, PartialEq)]
pub struct Reversal {
    run_id: String,
    tenant: String,
    attempted: Vec<String>,
    reversed: Vec<String>,
    failed: Vec<Failure>,
    completeness: Completeness,
    receipt: Receipt,
    findings: Vec<Finding>,
}

impl Reversal {
    /// The run that was reversed.
    #[must_use]
    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// The tenant the run belongs to.
    #[must_use]
    pub fn tenant(&self) -> &str {
        &self.tenant
    }

    /// The steps the plan named, in the order they were attempted.
    #[must_use]
    pub fn attempted(&self) -> &[String] {
        &self.attempted
    }

    /// The steps that were reversed, in the order they succeeded.
    #[must_use]
    pub fn reversed(&self) -> &[String] {
        &self.reversed
    }

    /// The steps that failed, with the caller's reason for each.
    #[must_use]
    pub fn failed(&self) -> &[Failure] {
        &self.failed
    }

    /// How much of the plan was carried out.
    #[must_use]
    pub const fn completeness(&self) -> Completeness {
        self.completeness
    }

    /// Whether every planned step was reversed.
    ///
    /// This is the condition under which the caller should append the explicit reversal marker. The
    /// reference marks regardless of the outcome (engine.py, line 899), which is why a retry of a
    /// half-reversed run reports itself as already reversed ([gotcha 3](crate#gotchas)).
    #[must_use]
    pub const fn is_complete(&self) -> bool {
        matches!(self.completeness, Completeness::Complete)
    }

    /// The receipt for this act, ready for the caller to write.
    #[must_use]
    pub const fn receipt(&self) -> &Receipt {
        &self.receipt
    }

    /// What the rebuild found about this run.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        &self.findings
    }

    /// A plan for the steps that failed, in the order they were attempted.
    ///
    /// A partial reversal cannot be finished by planning the run again - a caller that wrote the
    /// marker would be told the run is already reversed - so the remaining work is planned from what
    /// failed ([gotcha 3](crate#gotchas)). [`Plan::reverse`] does not consult the run's mark, which
    /// is what makes a retry plan usable.
    #[must_use]
    pub fn retry_plan(&self) -> Plan {
        Plan {
            run_id: self.run_id.clone(),
            tenant: self.tenant.clone(),
            verdict: Verdict::Reversible,
            steps: self
                .failed
                .iter()
                .map(|failure| failure.step().to_owned())
                .collect(),
            findings: self.findings.clone(),
        }
    }
}
