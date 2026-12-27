//! What the rule that actually ran did, and the agreement computed against it.
//!
//! # Two facts, one value
//!
//! A [`RuleOutcome`] is the router's own record of what it dispatched while the shadow decision was
//! being made but not acted on. It is a *required* argument of every line: there is no builder that
//! will produce a line saying the decision agreed with something without naming that something, so
//! an agreement claim is always accompanied by the evidence for it. A line that says `agreement`
//! and does not say what it agreed with is not evidence; this crate has no way to write one.
//!
//! The outcome is a set of destinations, and whether the rule acted is derived from that set - a
//! destination whose name carries the rule's own remediation prefix is a remediation the rule
//! triggered. The flag is therefore not a second fact a caller can state inconsistently with the
//! list: it is the list, read.
//!
//! # Order
//!
//! Destinations are held sorted and duplicate-free, so "restart and page" and "page and restart" are
//! the same outcome and produce the same line. The dispatch order is not evidence of anything a
//! calibration reads; what is evidence is *which* destinations the rule reached.
//!
//! # Agreement
//!
//! [`Agreement::between`] compares a [`Verdict`] with that outcome, and it is three-valued:
//!
//! - the gate would have acted and the rule acted, or the gate would have withheld and the rule
//!   idled: [`Agreement::Agree`];
//! - the rule acted and the gate would not have: [`Disagreement::GateWithholds`], which is the
//!   over-activity a threshold is raised to stop;
//! - the gate would have acted and the rule did not: [`Disagreement::GateWouldAct`], the missed
//!   incident a threshold is lowered to catch;
//! - the gate produced no verdict at all: [`Agreement::Unknown`]. A gate that failed did not decide
//!   that the rule was wrong, and booking its failure as a disagreement would put a failure into the
//!   same bucket as over-activity and calibrate a threshold against it.

use std::fmt;

use crate::Refusal;
use crate::decision::Verdict;
use crate::text::Token;

/// The prefix a rule's own destination names carry when it triggered remediation.
///
/// A destination that begins with this is an action the rule took; anything else - a notification, a
/// ticket, a page - is a dispatch that changes no state, and does not make the rule "acted".
pub const REMEDIATION_ACTION_PREFIX: &str = "triggered_remediation_";

/// What the rule that actually ran did.
///
/// Private fields and one constructor: an outcome is built from the destinations the router reported,
/// sorted and deduplicated, and whether it acted is read from them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleOutcome {
    dispatched: Vec<Token>,
    actions: Vec<Token>,
}

impl RuleOutcome {
    /// An outcome built from the destinations the rule dispatched to.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedValue`] with `field: "token"`, when a destination is not one token.
    pub fn from_dispatched<I, S>(dispatched: I) -> Result<Self, Refusal>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut destinations: Vec<Token> = Vec::new();
        for destination in dispatched {
            destinations.push(Token::parse(destination.as_ref())?);
        }
        destinations.sort();
        destinations.dedup();
        let actions = destinations
            .iter()
            .filter(|destination| destination.as_str().starts_with(REMEDIATION_ACTION_PREFIX))
            .cloned()
            .collect();
        Ok(Self {
            dispatched: destinations,
            actions,
        })
    }

    /// An outcome where the rule dispatched nothing.
    #[must_use]
    pub fn idle() -> Self {
        Self {
            dispatched: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// Every destination the rule reached, sorted.
    #[must_use]
    pub fn dispatched(&self) -> &[Token] {
        &self.dispatched
    }

    /// The destinations that were remediations, sorted.
    #[must_use]
    pub fn remediation_actions(&self) -> &[Token] {
        &self.actions
    }

    /// Whether the rule acted, which is to say whether it triggered any remediation at all.
    #[must_use]
    pub fn acted(&self) -> bool {
        !self.actions.is_empty()
    }
}

/// Which way a shadow decision and the rule that ran disagreed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disagreement {
    /// The rule acted and the gate would not have.
    GateWithholds,
    /// The gate would have acted and the rule did not.
    GateWouldAct,
}

impl Disagreement {
    /// The word the line carries for this disagreement.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::GateWithholds => "gate_withholds",
            Self::GateWouldAct => "gate_would_act",
        }
    }
}

impl fmt::Display for Disagreement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// Whether the shadow decision and the rule that ran agreed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agreement {
    /// They reached the same conclusion about acting.
    Agree,
    /// They did not, and this is which way.
    Disagree(Disagreement),
    /// The gate produced no verdict, so there is nothing to compare.
    Unknown,
}

impl Agreement {
    /// Compare a verdict with the outcome of the rule that ran.
    ///
    /// This is the whole of the calculation, and it takes the rule's outcome as an argument rather
    /// than reading it from the decision: a verdict re-derived from a decision would agree with
    /// itself.
    #[must_use]
    pub fn between(verdict: &Verdict, rule: &RuleOutcome) -> Self {
        if !verdict.is_available() {
            return Self::Unknown;
        }
        if verdict.would_act() == rule.acted() {
            return Self::Agree;
        }
        if rule.acted() {
            Self::Disagree(Disagreement::GateWithholds)
        } else {
            Self::Disagree(Disagreement::GateWouldAct)
        }
    }

    /// Whether the two agreed, or nothing when the gate gave no verdict.
    ///
    /// This is the `agreement` field: `true`, `false`, or absent.
    #[must_use]
    pub const fn as_flag(&self) -> Option<bool> {
        match self {
            Self::Agree => Some(true),
            Self::Disagree(_) => Some(false),
            Self::Unknown => None,
        }
    }

    /// Which way they disagreed, or nothing when they did not.
    #[must_use]
    pub const fn disagreement(&self) -> Option<Disagreement> {
        match self {
            Self::Disagree(disagreement) => Some(*disagreement),
            _ => None,
        }
    }

    /// The word the line carries for the disagreement, or nothing.
    ///
    /// This is the `disagreement_type` field.
    #[must_use]
    pub const fn disagreement_type(&self) -> Option<&'static str> {
        match self.disagreement() {
            Some(disagreement) => Some(disagreement.label()),
            None => None,
        }
    }
}

impl std::fmt::Display for Agreement {
    /// A word for an operator reading a report, not the value a line carries.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Agree => f.write_str("agree"),
            Self::Disagree(disagreement) => write!(f, "disagree ({disagreement})"),
            Self::Unknown => f.write_str("unknown"),
        }
    }
}
