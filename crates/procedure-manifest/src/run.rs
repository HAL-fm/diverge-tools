//! Running one step: the declared pre-hooks, the work, the declared post-hooks, and the record.
//!
//! # The order of a run, stated
//!
//! [`Runner::run`] does exactly this, and stops at the first thing that refuses:
//!
//! 1. Look the step up in the declaration. An undeclared name is [`Refusal::UndeclaredStep`] and
//!    nothing else happens - not even a queue entry, because there is no step to record.
//! 2. Run the pre-hooks in declared order.
//! 3. Run the step's own work, once.
//! 4. Run the post-hooks in declared order.
//!
//! The first refusal stops the run: a pre-hook that refuses means the work never starts, and a hook
//! that refuses means the hooks declared after it do not run either. That is what "stops the step"
//! means here, and it is tested by a runner that counts what it was asked to do.
//!
//! # Every endpoint is an outcome, and every outcome has evidence
//!
//! A step that gets as far as step 2 answers a [`StepOutcome`], whether it completes or fails there.
//! A failed outcome is enqueued in the [`BackflowStore`] before it is answered, and a queue that
//! refuses the write answers [`Refusal::BackflowUnrecorded`] carrying the outcome, so a failure is
//! never answered as a success and a step's evidence is never dropped because a store misbehaved.
//!
//! # The two seams
//!
//! [`HookRunner`] is asked to run one declared hook with the step it belongs to; [`StepBody`] is
//! asked to do the step's work. Neither is implemented here, and neither is given anything but the
//! declaration: a deployment decides what a hook name means, and this crate never learns it.

use crate::Refusal;
use crate::backflow::{BackflowEntry, BackflowStore};
use crate::manifest::{Hook, Plan, Procedure, Stage, StepRef};
use crate::outcome::{Evidence, Fault, StepOutcome};

/// Runs one declared hook.
///
/// The hook arrives with the stage it was declared in and the step it belongs to, so an
/// implementation can map a name onto its own behaviour without this crate knowing any name. A
/// refusal is a [`Fault`], because a hook that refuses has to say why in a way a log line and a
/// metric can carry.
pub trait HookRunner {
    /// Run `hook`, declared in `stage` on `step`.
    ///
    /// # Errors
    ///
    /// [`Fault`] when the hook refuses, which fails the step it was declared on.
    fn run(&self, step: &StepRef<'_>, stage: Stage, hook: &Hook) -> Result<(), Fault>;
}

/// Does the work of one step.
pub trait StepBody {
    /// Perform `step`'s work.
    ///
    /// # Errors
    ///
    /// [`Fault`] when the work could not be completed, which fails the step.
    fn perform(&self, step: &StepRef<'_>) -> Result<(), Fault>;
}

/// A procedure and the queue its failures go to.
///
/// Borrows both: a runner holds no state of its own, so two runs over one declaration against two
/// queues are independent, and a run cannot change the declaration it runs against.
#[derive(Debug)]
pub struct Runner<'a, S: BackflowStore> {
    procedure: &'a Procedure,
    backflow: &'a S,
}

impl<'a, S: BackflowStore> Runner<'a, S> {
    /// A runner over `procedure`, queueing failures in `backflow`.
    #[must_use]
    pub fn new(procedure: &'a Procedure, backflow: &'a S) -> Self {
        Self {
            procedure,
            backflow,
        }
    }

    /// The procedure being run.
    #[must_use]
    pub fn procedure(&self) -> &'a Procedure {
        self.procedure
    }

    /// The queue failures are written to.
    #[must_use]
    pub fn backflow(&self) -> &'a S {
        self.backflow
    }

    /// The plan of the step declared under `name`.
    ///
    /// # Errors
    ///
    /// [`Refusal::UndeclaredStep`] when the procedure does not declare that step.
    pub fn plan(&self, name: &str) -> Result<Plan<'a>, Refusal> {
        self.procedure.plan(name)
    }

    /// Run the step declared under `name`.
    ///
    /// # Errors
    ///
    /// [`Refusal::UndeclaredStep`] when the procedure does not declare that step - a refusal, with
    /// no outcome and no queue entry - or [`Refusal::BackflowUnrecorded`] when the step failed and
    /// the entry could not be queued, carrying the outcome whose evidence would otherwise be lost.
    pub fn run(
        &self,
        name: &str,
        hooks: &dyn HookRunner,
        body: &dyn StepBody,
    ) -> Result<StepOutcome, Refusal> {
        let reference = self.procedure.step(name)?;
        let plan = reference.plan();

        for hook in plan.pre() {
            if let Err(fault) = hooks.run(&reference, Stage::Pre, hook) {
                let evidence =
                    Evidence::refused_by_hook(reference.identity(), Stage::Pre, hook, &fault);
                return self.fail(evidence);
            }
        }

        if let Err(fault) = body.perform(&reference) {
            return self.fail(Evidence::failed(reference.identity(), &fault));
        }

        for hook in plan.post() {
            if let Err(fault) = hooks.run(&reference, Stage::Post, hook) {
                let evidence =
                    Evidence::refused_by_hook(reference.identity(), Stage::Post, hook, &fault);
                return self.fail(evidence);
            }
        }

        Ok(StepOutcome::recorded(Evidence::completed(
            reference.identity(),
        )))
    }

    /// Record a failed outcome, queue it, and answer it.
    ///
    /// The queue is written first and the outcome answered second, so an answer never says "failed"
    /// while the queue says nothing happened. If the write fails the outcome travels out inside the
    /// refusal instead of being discarded.
    fn fail(&self, evidence: Evidence) -> Result<StepOutcome, Refusal> {
        let outcome = StepOutcome::recorded(evidence);
        if let Some(entry) = BackflowEntry::from_outcome(&outcome)
            && let Err(error) = self.backflow.enqueue(entry)
        {
            return Err(Refusal::BackflowUnrecorded {
                outcome: Box::new(outcome),
                error,
            });
        }
        Ok(outcome)
    }
}
