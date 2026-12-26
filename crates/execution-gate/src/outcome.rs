//! What a planned action became, exactly three ways.

use std::fmt;

use crate::action::Action;

/// Execution output, capped.
///
/// A runner can produce any amount of text and a decision record cannot. The gate copies back at most
/// the configured number of bytes, taken on a character boundary so the result is always valid UTF-8,
/// and says how much the runner produced and whether anything was cut. A cap of zero is defined:
/// nothing is carried back, and `truncated` is true whenever the runner produced anything at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoundedOutput {
    /// The bytes carried back. At most the cap, and never a partial character.
    pub text: String,
    /// How many bytes the runner produced, before the cap.
    pub produced_bytes: usize,
    /// Whether the cap cut the output.
    pub truncated: bool,
}

impl BoundedOutput {
    /// Cap a runner's output at `limit` bytes.
    ///
    /// The cut is moved back to a character boundary, so no index outside one is ever taken and the
    /// result cannot split a character or panic.
    #[must_use]
    pub fn cap(text: &str, limit: usize) -> Self {
        let produced_bytes = text.len();
        if produced_bytes <= limit {
            return Self {
                text: text.to_owned(),
                produced_bytes,
                truncated: false,
            };
        }
        let mut end = limit;
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        Self {
            text: text[..end].to_owned(),
            produced_bytes,
            truncated: true,
        }
    }
}

/// What one pass through the gate produced.
///
/// The three shapes are the whole contract, and the difference between them is what a caller may do
/// next: render an echo, report a refusal, or read an execution. [`Outcome::withheld`] is the one
/// question that covers the first two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Withheld, renderable, no side effect: the gate is not armed, so the action was not evaluated
    /// against the allowlist and no runner was asked to do anything.
    Echo {
        /// The action that was withheld, exactly as it arrived, so a caller can render it.
        action: Action,
    },
    /// Withheld, with a typed and coded reason.
    Refused(Refusal),
    /// Performed by the runner.
    Executed {
        /// The exit code the runner reported, carried verbatim.
        rc: i32,
        /// Whether the runner considered the action successful.
        ok: bool,
        /// What it produced, capped and marked if it was cut.
        output: BoundedOutput,
    },
}

impl Outcome {
    /// The shape's name: `"echo"`, `"refused"` or `"executed"`.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Echo { .. } => "echo",
            Self::Refused(_) => "refused",
            Self::Executed { .. } => "executed",
        }
    }

    /// Whether nothing was performed. True for an echo and for a refusal, false only for an execution.
    #[must_use]
    pub const fn withheld(&self) -> bool {
        !matches!(self, Self::Executed { .. })
    }

    /// The refusal, when this outcome is one.
    #[must_use]
    pub fn refusal(&self) -> Option<&Refusal> {
        match self {
            Self::Refused(refusal) => Some(refusal),
            Self::Echo { .. } | Self::Executed { .. } => None,
        }
    }
}

/// Why an action was withheld after the gate was armed, or why an armed execution did not report.
///
/// A mode that is not execute is not a refusal: it is an [`Outcome::Echo`], because nothing was asked
/// and nothing was declined. Every variant here carries a stable [`code`](Self::code).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The action names no tool.
    EmptyTool,
    /// The tool is not on the allowlist.
    NotAllowlisted {
        /// The tool that was asked for.
        tool: String,
    },
    /// An extra condition withheld the action.
    ConditionFailed {
        /// The condition's [`name`](crate::Condition::name).
        name: &'static str,
    },
    /// The runner could not perform or report the action. This is not an execution: the crate does not
    /// invent an exit code, and a caller must treat an unknown result as unknown. A runner that may have
    /// acted before failing is the deployment's to make idempotent.
    RunnerFailed {
        /// What the runner reported.
        detail: String,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyTool => "empty_tool",
            Self::NotAllowlisted { .. } => "tool_not_allowlisted",
            Self::ConditionFailed { .. } => "condition_failed",
            Self::RunnerFailed { .. } => "runner_failed",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyTool => f.write_str("the action names no tool"),
            Self::NotAllowlisted { tool } => {
                write!(f, "tool {tool:?} is not on the allowlist")
            }
            Self::ConditionFailed { name } => {
                write!(f, "condition {name:?} withheld the action")
            }
            Self::RunnerFailed { detail } => write!(f, "runner could not report: {detail}"),
        }
    }
}

impl std::error::Error for Refusal {}
