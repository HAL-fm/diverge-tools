//! The gate's verdict, as it arrives from the caller.
//!
//! This crate never asks a model anything. It is handed the verdict of a judgment that already
//! ran - the action the judgment named, whether it reported its thresholds satisfied, and whether
//! it produced a judgment at all - and checks it against the action the policy grants.

use std::fmt;

/// The gate's verdict: what it named, whether it was satisfied, whether it answered at all.
///
/// A verdict is one judgment about one action. It is never a grant: the best it can do is fail to
/// withhold, and the action still comes from the policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateVerdict {
    action: Option<String>,
    satisfied: bool,
    available: bool,
}

impl GateVerdict {
    /// A verdict that reported its thresholds satisfied for `action`.
    #[must_use]
    pub fn satisfied(action: impl Into<String>) -> Self {
        Self {
            action: Some(action.into()),
            satisfied: true,
            available: true,
        }
    }

    /// No verdict arrived: the judgment failed, timed out, or was never asked for.
    ///
    /// This is the arm that keeps a broken gate from reading as an agreeing one. An absent
    /// judgment withholds; it does not stand in for a satisfied one.
    #[must_use]
    pub const fn unavailable() -> Self {
        Self {
            action: None,
            satisfied: false,
            available: false,
        }
    }

    /// Set the action this verdict named.
    #[must_use]
    pub fn with_action(mut self, action: impl Into<String>) -> Self {
        self.action = Some(action.into());
        self
    }

    /// Set whether the verdict reported its thresholds satisfied.
    #[must_use]
    pub fn with_satisfied(mut self, satisfied: bool) -> Self {
        self.satisfied = satisfied;
        self
    }

    /// Set whether a verdict arrived at all.
    #[must_use]
    pub fn with_available(mut self, available: bool) -> Self {
        self.available = available;
        self
    }

    /// The action the verdict named, if it named one.
    #[must_use]
    pub fn action(&self) -> Option<&str> {
        self.action.as_deref()
    }

    /// Whether the verdict reported its thresholds satisfied.
    #[must_use]
    pub const fn thresholds_satisfied(&self) -> bool {
        self.satisfied
    }

    /// Whether a verdict arrived at all.
    #[must_use]
    pub const fn is_available(&self) -> bool {
        self.available
    }

    /// Whether this verdict withholds the action `granted`, and why.
    ///
    /// `None` means the verdict did not withhold: it arrived, it was satisfied, and it named this
    /// action. The causes are answered in one fixed order, widest first - an absent judgment, then
    /// a judgment that withheld, then a judgment for a different action - so the cause a caller
    /// reads is a property of the verdict and not of the order the checks were written in.
    #[must_use]
    pub fn withheld_because(&self, granted: &str) -> Option<GateWithheld> {
        if !self.available {
            return Some(GateWithheld::Unavailable);
        }
        if !self.satisfied {
            return Some(GateWithheld::NotSatisfied);
        }
        match self.action() {
            Some(action) if action == granted => None,
            Some(action) => Some(GateWithheld::OtherAction {
                granted: granted.to_owned(),
                named: action.to_owned(),
            }),
            // A verdict that reports itself satisfied without naming an action has not answered
            // the question that was asked of it.
            None => Some(GateWithheld::NotSatisfied),
        }
    }
}

/// Why the gate's verdict did not carry the action.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GateWithheld {
    /// No verdict arrived. Unknown, and unknown withholds.
    Unavailable,
    /// The verdict arrived and did not report its thresholds satisfied, or named no action.
    NotSatisfied,
    /// The verdict was satisfied, for an action the policy does not grant.
    OtherAction {
        /// The action the policy grants.
        granted: String,
        /// The action the verdict named.
        named: String,
    },
}

impl GateWithheld {
    /// A stable code for this cause.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::Unavailable => "unavailable",
            Self::NotSatisfied => "not_satisfied",
            Self::OtherAction { .. } => "other_action",
        }
    }
}

impl fmt::Display for GateWithheld {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("no verdict arrived to carry the action"),
            Self::NotSatisfied => {
                f.write_str("the verdict did not report its thresholds satisfied for an action")
            }
            Self::OtherAction { granted, named } => {
                write!(f, "the verdict named action {named:?}, not {granted:?}")
            }
        }
    }
}
