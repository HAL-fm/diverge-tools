//! The gate itself: the two base conditions, then every extra one, then the single line that executes.

use std::fmt;

use crate::action::Action;
use crate::condition::Condition;
use crate::config::Config;
use crate::mode::Mode;
use crate::outcome::{BoundedOutput, Outcome, Refusal};
use crate::runner::Runner;

/// A gate that decides whether a planned action may run.
///
/// The gate holds a validated [`Config`] and zero or more extra [`Condition`]s. Both are fixed when the
/// gate is built: there is no setter that changes the mode or the allowlist after construction, so a
/// deployment arms a gate once and a caller cannot re-arm it.
#[derive(Default)]
pub struct Gate {
    config: Config,
    conditions: Vec<Box<dyn Condition>>,
}

impl Gate {
    /// Build a gate from a configuration that has already been validated.
    ///
    /// This cannot fail, and that is the point: [`Config`] cannot be constructed in an invalid state, so
    /// there is no gate to ask whose mode or allowlist is a guess.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            config,
            conditions: Vec::new(),
        }
    }

    /// Add a further withholding condition, evaluated after the two base conditions.
    ///
    /// Conditions append and each one narrows. There is no method that replaces the base conditions, no
    /// method that removes one, and no method that combines conditions with anything other than "all of
    /// them", so adding one here is incapable of turning a withheld action into an executed one. See
    /// [`Condition`].
    #[must_use]
    pub fn with_condition(mut self, condition: impl Condition + 'static) -> Self {
        self.conditions.push(Box::new(condition));
        self
    }

    /// The configuration in force.
    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.config
    }

    /// The mode the gate is in.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.config.mode()
    }

    /// The extra conditions' names, in the order they are consulted.
    pub fn conditions(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.conditions.iter().map(|condition| condition.name())
    }

    /// Whether this action would be executed, without running it.
    ///
    /// False in echo mode, whatever the allowlist says. This mirrors [`Gate::run`]'s conditions so a
    /// caller can label an action before asking for it; it is not a token that permits anything, since
    /// [`Gate::run`] evaluates the same conditions again.
    #[must_use]
    pub fn would_execute(&self, action: &Action) -> bool {
        self.mode().is_armed() && self.permit(action).is_ok()
    }

    /// Decide what becomes of `action`, and run it only if every condition holds.
    ///
    /// The runner is not consulted at all unless the gate is armed, the action names a tool, the tool is
    /// allowlisted and every extra condition permits it, so a withheld outcome never reaches the one
    /// seam that could have a side effect.
    #[must_use]
    pub fn run(&self, runner: &dyn Runner, action: &Action) -> Outcome {
        if !self.mode().is_armed() {
            return Outcome::Echo {
                action: action.clone(),
            };
        }
        if let Err(refusal) = self.permit(action) {
            return Outcome::Refused(refusal);
        }
        match runner.run(action) {
            Ok(report) => Outcome::Executed {
                rc: report.rc,
                ok: report.ok,
                output: BoundedOutput::cap(&report.output, self.config.max_output_bytes()),
            },
            Err(error) => Outcome::Refused(Refusal::RunnerFailed {
                detail: error.detail,
            }),
        }
    }

    /// The withholding conditions alone, in order, stopping at the first that does not permit.
    ///
    /// This is the strict conjunction, and it is the only composition this crate offers: every check
    /// returns early with a refusal, so the only value that reaches the caller is `Ok(())` after all of
    /// them have passed. A `false` from an extra condition is indistinguishable, here, from a tool that
    /// was never allowlisted -- both withhold.
    fn permit(&self, action: &Action) -> Result<(), Refusal> {
        if !action.names_a_tool() {
            return Err(Refusal::EmptyTool);
        }
        if !self.config.allows(&action.tool) {
            return Err(Refusal::NotAllowlisted {
                tool: action.tool.clone(),
            });
        }
        for condition in &self.conditions {
            if !condition.permits(action) {
                return Err(Refusal::ConditionFailed {
                    name: condition.name(),
                });
            }
        }
        Ok(())
    }
}

impl fmt::Debug for Gate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gate")
            .field("mode", &self.config.mode())
            .field("allowlist", &self.config.allowlist().collect::<Vec<_>>())
            .field("conditions", &self.conditions().collect::<Vec<_>>())
            .field("max_output_bytes", &self.config.max_output_bytes())
            .finish()
    }
}
