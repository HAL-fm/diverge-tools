//! The convergence decision: one verdict per declared system, and the aggregate over them.
//!
//! [`decide`] asks the caller's [`Observe`] seam about every declared system, in ascending system
//! order, and turns each answer into a [`Verdict`] by one rule. The rules are the module's whole
//! content, and they are stated once in the crate docs and once here so neither can drift:
//!
//! * present and every declared field satisfied -> [`Verdict::Converged`];
//! * present and some declared field missing or empty -> [`Verdict::Failed`], naming the fields;
//! * absent -> [`Verdict::Failed`], because the system was observed and it is not there;
//! * unknown, or a seam that errored -> [`Verdict::Unknown`], because nothing was observed;
//! * no declared system at all -> [`Verdict::Unknown`], because nothing was observed either.
//!
//! The aggregate [`Decision::verdict`] is [`Verdict::Converged`] only when there is at least one
//! outcome and all of them converged. Otherwise it is [`Verdict::Failed`] when any outcome failed,
//! and [`Verdict::Unknown`] when none failed but some could not be checked. A failure outranks an
//! unanswered question: both refuse a converge, and reporting the failure is the report with more
//! information in it.

use std::fmt;

use crate::manifest::{DesiredState, Manifest};
use crate::observation::{Fault, Observation, Observe};

/// What one system came to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Verdict {
    /// Observed, present, and every declared field satisfied.
    Converged,
    /// Observed and not converged: absent, or present without a declared field.
    Failed,
    /// Not observed, or observed by a source that could not say. Never treated as converged.
    #[default]
    Unknown,
}

impl Verdict {
    /// The contract spelling, for a record or a log line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Converged => "converged",
            Self::Failed => "failed",
            Self::Unknown => "unknown",
        }
    }

    /// Whether this verdict is the converged one.
    ///
    /// Only [`Verdict::Converged`] answers `true`: a failure and an unknown both answer `false`,
    /// which is what makes "unknown is never treated as converged" a property of the type rather
    /// than a convention.
    #[must_use]
    pub const fn is_converged(self) -> bool {
        matches!(self, Self::Converged)
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One declared system's verdict, with what the rule read to reach it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemOutcome {
    system: String,
    verdict: Verdict,
    missing_fields: Vec<String>,
    fault: Option<Fault>,
}

impl SystemOutcome {
    /// The system this outcome is about.
    #[must_use]
    pub fn system(&self) -> &str {
        &self.system
    }

    /// What the system came to.
    #[must_use]
    pub fn verdict(&self) -> Verdict {
        self.verdict
    }

    /// The declared fields the observation did not satisfy, in the order the declaration names them.
    ///
    /// Empty unless the system was observed present and something it should have carried was
    /// missing: an absent or unknown system has no field list to report, and inventing one would
    /// read as though the fields had been checked.
    #[must_use]
    pub fn missing_fields(&self) -> &[String] {
        &self.missing_fields
    }

    /// The fault the observe seam answered with, when it answered with one.
    #[must_use]
    pub fn fault(&self) -> Option<&Fault> {
        self.fault.as_ref()
    }

    /// Whether this system is the converged one.
    #[must_use]
    pub fn converged(&self) -> bool {
        self.verdict.is_converged()
    }
}

impl fmt::Display for SystemOutcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.system, self.verdict)?;
        if !self.missing_fields.is_empty() {
            write!(f, " (missing {})", self.missing_fields.join(", "))?;
        }
        if let Some(fault) = &self.fault {
            write!(f, " [{fault}]")?;
        }
        Ok(())
    }
}

/// The decision over one manifest: one outcome per declared system, and the aggregate verdict.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decision {
    outcomes: Vec<SystemOutcome>,
    verdict: Verdict,
    converged: Vec<String>,
    failed: Vec<String>,
    unknown: Vec<String>,
}

impl Decision {
    /// Every outcome, in ascending system order.
    #[must_use]
    pub fn outcomes(&self) -> &[SystemOutcome] {
        &self.outcomes
    }

    /// The outcome for the system named `system`, when it was declared.
    ///
    /// Looked up by name rather than by position, because the position is an ordering detail and a
    /// caller asking about a system is asking about the system.
    #[must_use]
    pub fn outcome(&self, system: &str) -> Option<&SystemOutcome> {
        self.outcomes
            .iter()
            .find(|outcome| outcome.system == system)
    }

    /// The aggregate verdict.
    ///
    /// [`Verdict::Converged`] only when there is at least one outcome and every one converged.
    #[must_use]
    pub fn verdict(&self) -> Verdict {
        self.verdict
    }

    /// Whether the whole manifest is converged.
    ///
    /// The question this crate exists to answer, and it is answered `false` for an unknown system,
    /// for a failed one, and for a manifest that declared nothing.
    #[must_use]
    pub fn converged(&self) -> bool {
        self.verdict.is_converged()
    }

    /// The systems that converged, ascending.
    #[must_use]
    pub fn converged_systems(&self) -> &[String] {
        &self.converged
    }

    /// The systems that were observed not converged, ascending.
    #[must_use]
    pub fn failed_systems(&self) -> &[String] {
        &self.failed
    }

    /// The systems that could not be checked, ascending. Never a subset of the converged ones.
    #[must_use]
    pub fn unknown_systems(&self) -> &[String] {
        &self.unknown
    }
}

impl fmt::Display for Decision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({} converged, {} failed, {} unknown)",
            self.verdict,
            self.converged.len(),
            self.failed.len(),
            self.unknown.len()
        )
    }
}

/// Decide every declared system against the caller's observations.
///
/// The systems are visited in ascending name order, so the outcomes, the grouped lists and the
/// aggregate are independent of the order the manifest was assembled in. Each system is observed
/// exactly once.
#[must_use]
pub fn decide<O>(manifest: &Manifest, observer: &O) -> Decision
where
    O: Observe + ?Sized,
{
    let mut decision = Decision::default();
    for (system, state) in manifest.desired() {
        let outcome = decide_one(system, state, observer.observe(system));
        match outcome.verdict {
            Verdict::Converged => decision.converged.push(system.clone()),
            Verdict::Failed => decision.failed.push(system.clone()),
            Verdict::Unknown => decision.unknown.push(system.clone()),
        }
        decision.outcomes.push(outcome);
    }
    decision.verdict = aggregate(&decision.outcomes);
    decision
}

/// Decide one system from one answer. The four arms, in one match.
fn decide_one(
    system: &str,
    state: &DesiredState,
    observed: Result<Observation, Fault>,
) -> SystemOutcome {
    let (verdict, missing_fields, fault) = match observed {
        Ok(Observation::Present(identifiers)) => {
            let missing = state.unsatisfied_fields(&identifiers);
            if missing.is_empty() {
                (Verdict::Converged, Vec::new(), None)
            } else {
                (Verdict::Failed, missing, None)
            }
        }
        Ok(Observation::Absent) => (Verdict::Failed, Vec::new(), None),
        Ok(Observation::Unknown) => (Verdict::Unknown, Vec::new(), None),
        Err(fault) => (Verdict::Unknown, Vec::new(), Some(fault)),
    };
    SystemOutcome {
        system: system.to_owned(),
        verdict,
        missing_fields,
        fault,
    }
}

/// The aggregate over the outcomes: converged, else failed, else unknown.
///
/// Order-independent by construction: "some" and "all" do not care what order they are asked in, so
/// the aggregate is a property of the set of verdicts and not of the list they arrived in.
fn aggregate(outcomes: &[SystemOutcome]) -> Verdict {
    if outcomes.is_empty() {
        return Verdict::Unknown;
    }
    if outcomes
        .iter()
        .any(|outcome| outcome.verdict == Verdict::Failed)
    {
        Verdict::Failed
    } else if outcomes
        .iter()
        .any(|outcome| outcome.verdict == Verdict::Unknown)
    {
        Verdict::Unknown
    } else {
        Verdict::Converged
    }
}
