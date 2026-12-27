//! Chained procedures, confirmed from what was recorded rather than by running anything again.
//!
//! A chain says "after this procedure succeeds, that one runs on the same system". The naive way to
//! honour a chain is to run it, and that is the way this crate refuses. The parent's coarse success
//! has usually already realised the whole system, so running a provision-shaped follow-on would
//! collide on idempotency at best, and at worst do the work twice. So a chain is **confirmed**: the
//! crate reads a [`Records`] set - recorded transitions and recorded observations, handed in by the
//! caller - and answers a [`Confirmation`] with the [`Evidence`] it confirmed on, or the
//! [`ChainRefusal`] that stopped it. No seam is called, and there is no code path in this module
//! that could call one.
//!
//! [`run_provision`](crate::run_provision) applies the same rule to the transitions it has just
//! recorded, so the live path and the after-the-fact path cannot disagree: the confirmations a
//! report carries are exactly what [`confirm_chains`] answers for that report's own records, which
//! is a property the tests check rather than assert in prose.
//!
//! # The rule, in order
//!
//! For the chain `parent -> target` on system `S`:
//!
//! 1. the target must be declared in the registry, or the answer is
//!    [`ChainRefusal::UndeclaredTarget`];
//! 2. a recorded observation of `S` that is absent or unknown vetoes the confirmation
//!    ([`ChainRefusal::ObservedAbsent`], [`ChainRefusal::ObservedUnknown`]): a chain is not confirmed
//!    on a system somebody just looked at and could not see;
//! 3. a recorded transition for `(S, target)` that converged confirms it ([`Evidence::RecordedTarget`]);
//!    a recorded transition for `(S, target)` that did not is [`ChainRefusal::TargetNotConverged`];
//! 4. otherwise a recorded transition for `(S, parent)` that converged confirms it
//!    ([`Evidence::ConvergedParent`]): the parent's success on that system is the chain's proof, which
//!    is exactly the rule the reference applied when it adopted an already-satisfied step instead of
//!    re-running it;
//! 5. a recorded transition for `(S, parent)` that did not converge is
//!    [`ChainRefusal::ParentNotConverged`], and no record at all is [`ChainRefusal::NoRecord`].
//!
//! The rule is fail-closed in the one direction that matters: it confirms only on positive evidence.
//! The absence of an observation is not a veto, because nobody looking is not the same as somebody
//! looking and seeing nothing.

use std::collections::BTreeMap;
use std::fmt;

use crate::Refusal;
use crate::decision::Verdict;
use crate::manifest::{EndState, Manifest};
use crate::observation::Observation;

/// What confirmed a chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Evidence {
    /// A recorded transition for the chained procedure itself, converged.
    RecordedTarget,
    /// A recorded transition for the parent on the same system, converged.
    ConvergedParent,
}

impl Evidence {
    /// The contract spelling, for a record or a log line.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RecordedTarget => "recorded_target",
            Self::ConvergedParent => "converged_parent",
        }
    }
}

impl fmt::Display for Evidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a chain was not confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChainRefusal {
    /// The chained procedure is not declared in the registry.
    UndeclaredTarget,
    /// The chained procedure declares a success state this kernel cannot observe.
    ///
    /// A procedure is converged only when it reached a converged state **and** its declared success
    /// is `ok`. A target declaring anything else cannot be shown to have converged, so a chain to it
    /// is not confirmed - not by the target's own record and not by adopting the parent's
    /// convergence, which says the parent reached *its* declared success and nothing about this one.
    TargetSuccessUnobservable,
    /// The chained procedure has a record and it did not converge.
    TargetNotConverged,
    /// The parent has a record and it did not converge.
    ParentNotConverged,
    /// Neither the parent nor the target has a record for this system.
    NoRecord,
    /// The system was recorded as absent.
    ObservedAbsent,
    /// The system was recorded as unknown.
    ObservedUnknown,
}

impl ChainRefusal {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UndeclaredTarget => "undeclared_target",
            Self::TargetSuccessUnobservable => "target_success_unobservable",
            Self::TargetNotConverged => "target_not_converged",
            Self::ParentNotConverged => "parent_not_converged",
            Self::NoRecord => "no_record",
            Self::ObservedAbsent => "observed_absent",
            Self::ObservedUnknown => "observed_unknown",
        }
    }
}

impl fmt::Display for ChainRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a chain came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChainOutcome {
    /// Confirmed, on this evidence.
    Confirmed(Evidence),
    /// Not confirmed, for this reason.
    Unconfirmed(ChainRefusal),
}

impl ChainOutcome {
    /// Whether the chain was confirmed.
    #[must_use]
    pub const fn confirmed(self) -> bool {
        matches!(self, Self::Confirmed(_))
    }

    /// The evidence, when the chain was confirmed.
    #[must_use]
    pub const fn evidence(self) -> Option<Evidence> {
        match self {
            Self::Confirmed(evidence) => Some(evidence),
            Self::Unconfirmed(_) => None,
        }
    }

    /// The refusal, when the chain was not confirmed.
    #[must_use]
    pub const fn refusal(self) -> Option<ChainRefusal> {
        match self {
            Self::Confirmed(_) => None,
            Self::Unconfirmed(refusal) => Some(refusal),
        }
    }
}

/// One declared chain, and what it came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmation {
    system: String,
    parent: String,
    target: String,
    outcome: ChainOutcome,
}

impl Confirmation {
    /// The system both procedures run against.
    #[must_use]
    pub fn system(&self) -> &str {
        &self.system
    }

    /// The procedure that declares the chain.
    #[must_use]
    pub fn parent(&self) -> &str {
        &self.parent
    }

    /// The chained procedure.
    #[must_use]
    pub fn target(&self) -> &str {
        &self.target
    }

    /// What the chain came to.
    #[must_use]
    pub fn outcome(&self) -> ChainOutcome {
        self.outcome
    }

    /// Whether the chain was confirmed.
    #[must_use]
    pub fn confirmed(&self) -> bool {
        self.outcome.confirmed()
    }

    /// The evidence, when it was confirmed.
    #[must_use]
    pub fn evidence(&self) -> Option<Evidence> {
        self.outcome.evidence()
    }

    /// The refusal, when it was not confirmed.
    #[must_use]
    pub fn refusal(&self) -> Option<ChainRefusal> {
        self.outcome.refusal()
    }
}

impl fmt::Display for Confirmation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} -> {}", self.parent, self.target)?;
        match self.outcome {
            ChainOutcome::Confirmed(evidence) => write!(f, ": confirmed ({evidence})"),
            ChainOutcome::Unconfirmed(refusal) => write!(f, ": {refusal}"),
        }
    }
}

/// What was recorded: one transition per `(system, procedure)`, and one observation per system.
///
/// A set, not a log. A second record for a key is refused rather than resolved, because the crate
/// reads the record of what happened and two records for one step is an ambiguity - not something to
/// settle by arrival order, by recency or by which outcome looks better. That is also what makes the
/// answer independent of the order the records were offered in: there is at most one of each, and the
/// traversal is ordered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Records {
    transitions: BTreeMap<(String, String), Verdict>,
    observations: BTreeMap<String, Observation>,
}

impl Records {
    /// No records at all.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records holding one converged transition for `(system, procedure)`.
    ///
    /// The infallible constructor, for a caller that has exactly one fact to offer - which is what a
    /// provision run has when it confirms the chain it just earned.
    #[must_use]
    pub fn holding(system: &str, procedure: &str, verdict: Verdict) -> Self {
        let mut records = Self::new();
        records
            .transitions
            .insert((system.to_owned(), procedure.to_owned()), verdict);
        records
    }

    /// Record that `procedure` on `system` came to `verdict`.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateRecord`] when a transition is already held for that key.
    pub fn record_transition(
        &mut self,
        system: &str,
        procedure: &str,
        verdict: Verdict,
    ) -> Result<(), Refusal> {
        let key = (system.to_owned(), procedure.to_owned());
        if self.transitions.contains_key(&key) {
            return Err(Refusal::DuplicateRecord {
                kind: "transition",
                subject: format!("{system}/{procedure}"),
            });
        }
        self.transitions.insert(key, verdict);
        Ok(())
    }

    /// Record that `system` was observed as `observation`.
    ///
    /// # Errors
    ///
    /// [`Refusal::DuplicateRecord`] when an observation is already held for that system.
    pub fn record_observation(
        &mut self,
        system: &str,
        observation: Observation,
    ) -> Result<(), Refusal> {
        if self.observations.contains_key(system) {
            return Err(Refusal::DuplicateRecord {
                kind: "observation",
                subject: system.to_owned(),
            });
        }
        self.observations.insert(system.to_owned(), observation);
        Ok(())
    }

    /// The verdict recorded for `(system, procedure)`, when one was.
    #[must_use]
    pub fn transition(&self, system: &str, procedure: &str) -> Option<Verdict> {
        self.transitions
            .get(&(system.to_owned(), procedure.to_owned()))
            .copied()
    }

    /// The observation recorded for `system`, when one was.
    #[must_use]
    pub fn observation(&self, system: &str) -> Option<&Observation> {
        self.observations.get(system)
    }

    /// Record a transition unless that key is already held.
    ///
    /// For replaying a run's own facts, where a key is driven once and a second entry for it is the
    /// same fact rather than a second one.
    pub(crate) fn insert_once(&mut self, key: (String, String), verdict: Verdict) {
        self.transitions.entry(key).or_insert(verdict);
    }

    /// Every recorded transition, by system then procedure.
    pub fn transitions(&self) -> impl Iterator<Item = (&str, &str, Verdict)> {
        self.transitions
            .iter()
            .map(|((system, procedure), verdict)| (system.as_str(), procedure.as_str(), *verdict))
    }

    /// Every recorded observation, by system.
    pub fn observations(&self) -> impl Iterator<Item = (&str, &Observation)> {
        self.observations
            .iter()
            .map(|(system, observation)| (system.as_str(), observation))
    }
}

/// Confirm every declared chain against `records`.
///
/// One confirmation per declared chain, in ascending system order and then in the order the parent
/// declared its chains. Nothing is executed: this function has no seam to call.
#[must_use]
pub fn confirm_chains(manifest: &Manifest, records: &Records) -> Vec<Confirmation> {
    let mut confirmations = Vec::new();
    for (system, state) in manifest.desired() {
        let Some(parent) = state.procedure() else {
            continue;
        };
        let Some(procedure) = manifest.procedures().get(parent) else {
            continue;
        };
        for target in procedure.chain() {
            confirmations.push(confirm_one(manifest, records, system, parent, target));
        }
    }
    confirmations
}

/// The rule, for one chain. Public so a caller can ask about one chain without building a manifest
/// wide answer; the crate uses it for both the recorded path and the live one.
#[must_use]
pub fn confirm_one(
    manifest: &Manifest,
    records: &Records,
    system: &str,
    parent: &str,
    target: &str,
) -> Confirmation {
    let outcome = decide_chain(manifest, records, system, parent, target);
    Confirmation {
        system: system.to_owned(),
        parent: parent.to_owned(),
        target: target.to_owned(),
        outcome,
    }
}

/// The rule itself, in the order the module docs state.
fn decide_chain(
    manifest: &Manifest,
    records: &Records,
    system: &str,
    parent: &str,
    target: &str,
) -> ChainOutcome {
    if !manifest.procedures().contains_key(target) {
        return ChainOutcome::Unconfirmed(ChainRefusal::UndeclaredTarget);
    }
    // A target whose declared success the kernel cannot observe is never confirmed. Its own record
    // already reads as failed under the rule, but the adopt rule below would otherwise confirm it on
    // the parent's convergence - and a parent reaching *its* declared success says nothing about
    // whether this target reached the state it was declared to reach.
    if manifest
        .procedures()
        .get(target)
        .is_some_and(|procedure| procedure.success() != EndState::Ok)
    {
        return ChainOutcome::Unconfirmed(ChainRefusal::TargetSuccessUnobservable);
    }
    match records.observation(system) {
        Some(Observation::Absent) => {
            return ChainOutcome::Unconfirmed(ChainRefusal::ObservedAbsent);
        }
        Some(Observation::Unknown) => {
            return ChainOutcome::Unconfirmed(ChainRefusal::ObservedUnknown);
        }
        Some(Observation::Present(_)) | None => {}
    }
    if let Some(verdict) = records.transition(system, target) {
        return if verdict.is_converged() {
            ChainOutcome::Confirmed(Evidence::RecordedTarget)
        } else {
            ChainOutcome::Unconfirmed(ChainRefusal::TargetNotConverged)
        };
    }
    match records.transition(system, parent) {
        Some(verdict) if verdict.is_converged() => {
            ChainOutcome::Confirmed(Evidence::ConvergedParent)
        }
        Some(_) => ChainOutcome::Unconfirmed(ChainRefusal::ParentNotConverged),
        None => ChainOutcome::Unconfirmed(ChainRefusal::NoRecord),
    }
}
