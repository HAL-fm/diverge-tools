//! Driving the declaration: provision, teardown, and the record of what each system came to.
//!
//! Every effect goes through a seam the caller implements - [`Provision`] and [`Teardown`] here,
//! [`Observe`](crate::Observe) for the read-only half - and this module only decides what to ask and
//! what to record. It has no system list, no host, no default manifest and no credentials: a system
//! is asked about because the manifest declares it, and the answer is the seam's.
//!
//! # What a run leaves behind
//!
//! A [`Transition`] per declared system, in ascending system order, each carrying the verdict, the
//! identifiers the seam reported, the fault if the seam answered with one, and the announcements the
//! procedure declares **only when the transition reached its declared success**. That last part is
//! deliberate: a report that listed an event for a system that did not converge would be a report
//! naming an announcement nobody emitted.
//!
//! A converged parent's declared chain is confirmed from the transitions the run has just recorded -
//! see [`chain`](crate::chain) - and a confirmed chain contributes its own transition, carrying
//! [`Evidence`] and its declared announcements. A chain that is not confirmed contributes a
//! [`Confirmation`] saying why, and no transition and no announcement.
//!
//! # Failure is per system, not per run
//!
//! A seam that faults, or identifiers that do not satisfy the declared state, halt forward progress
//! on that system and on nothing else: every other declared system is still driven. That is the
//! reference's behaviour and it is kept, because the caller's report is more useful when it says
//! which systems failed than when it says only that one did.

use std::fmt;

use crate::chain::{Confirmation, Evidence, Records, confirm_one};
use crate::decision::Verdict;
use crate::manifest::{DesiredState, EndState, Identifiers, Manifest, Operation, Procedure};
use crate::observation::Fault;

/// The caller's ability to bring a system into its declared state.
///
/// The crate calls this once per declared system. What "bring into declared state" means is the
/// caller's business; the crate holds no platform, no address and no credential and could not act on
/// one if it did.
pub trait Provision {
    /// Provision the system named `system`, answering the identifiers it now carries.
    ///
    /// # Errors
    ///
    /// A [`Fault`] when the attempt failed. The transition records it and the run continues with the
    /// next system.
    fn provision(&self, system: &str) -> Result<Identifiers, Fault>;
}

/// The caller's ability to reverse a system's declared state.
pub trait Teardown {
    /// Tear the system named `system` down.
    ///
    /// # Errors
    ///
    /// A [`Fault`] when the attempt failed. The transition records it and the run continues.
    fn teardown(&self, system: &str) -> Result<(), Fault>;
}

/// One system's record within a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transition {
    system: String,
    procedure: String,
    operation: Operation,
    declared_success: EndState,
    achieved: Verdict,
    identifiers: Identifiers,
    announced: Vec<String>,
    fault: Option<Fault>,
    evidence: Option<Evidence>,
}

impl Transition {
    /// A headline transition: what the seam did for one system.
    pub(crate) fn headline(
        system: &str,
        procedure: &Procedure,
        achieved: Verdict,
        identifiers: Identifiers,
        fault: Option<Fault>,
    ) -> Self {
        // An announcement is what the run emitted, so it exists only when the procedure reached its
        // declared success: a run that converged on a state the declaration does not accept emitted
        // nothing that can be announced.
        let announced = if achieved.is_converged() && procedure.success() == EndState::Ok {
            procedure
                .announcements()
                .iter()
                .map(|announcement| announcement.event().to_owned())
                .collect()
        } else {
            Vec::new()
        };
        Self {
            system: system.to_owned(),
            procedure: procedure.name().to_owned(),
            operation: procedure.operation(),
            declared_success: procedure.success(),
            achieved,
            identifiers,
            announced,
            fault,
            evidence: None,
        }
    }

    /// A transition for a system the declaration does not name a procedure for.
    pub(crate) fn undeclared(
        system: &str,
        procedure: &str,
        operation: Operation,
        fault: Fault,
    ) -> Self {
        Self {
            system: system.to_owned(),
            procedure: procedure.to_owned(),
            operation,
            declared_success: EndState::Ok,
            achieved: Verdict::Failed,
            identifiers: Identifiers::new(),
            announced: Vec::new(),
            fault: Some(fault),
            evidence: None,
        }
    }

    /// A transition for a chain the run confirmed rather than ran.
    pub(crate) fn chained(system: &str, procedure: &Procedure, evidence: Evidence) -> Self {
        Self {
            system: system.to_owned(),
            procedure: procedure.name().to_owned(),
            operation: procedure.operation(),
            declared_success: procedure.success(),
            achieved: Verdict::Converged,
            identifiers: Identifiers::new(),
            // A chained procedure announces nothing unless it declares `ok` as its success, on the
            // same rule as the headline path: an event is a claim that the procedure reached the
            // state it was declared to reach, and the kernel cannot make that claim for a success it
            // cannot observe. A chain to such a target is not confirmed at all, so this is the guard
            // for a caller that builds one directly.
            announced: if procedure.success() == EndState::Ok {
                procedure
                    .announcements()
                    .iter()
                    .map(|announcement| announcement.event().to_owned())
                    .collect()
            } else {
                Vec::new()
            },
            fault: None,
            evidence: Some(evidence),
        }
    }

    /// A teardown transition: what the teardown seam did for one system.
    pub(crate) fn torn_down(
        system: &str,
        procedure: &Procedure,
        achieved: Verdict,
        fault: Option<Fault>,
    ) -> Self {
        Self {
            system: system.to_owned(),
            procedure: procedure.name().to_owned(),
            operation: Operation::Teardown,
            declared_success: procedure.success(),
            achieved,
            identifiers: Identifiers::new(),
            announced: Vec::new(),
            fault,
            evidence: None,
        }
    }

    /// The system this transition is about.
    #[must_use]
    pub fn system(&self) -> &str {
        &self.system
    }

    /// The procedure that produced it.
    #[must_use]
    pub fn procedure(&self) -> &str {
        &self.procedure
    }

    /// The operation the declaration names.
    #[must_use]
    pub fn operation(&self) -> Operation {
        self.operation
    }

    /// The success state the procedure declares.
    #[must_use]
    pub fn declared_success(&self) -> EndState {
        self.declared_success
    }

    /// What actually happened.
    #[must_use]
    pub fn achieved(&self) -> Verdict {
        self.achieved
    }

    /// The identifiers the seam reported, and never a credential: the crate carries what the
    /// declaration's predicate needs and nothing else.
    #[must_use]
    pub fn identifiers(&self) -> &Identifiers {
        &self.identifiers
    }

    /// The declared announcements collected for this transition, in declared order.
    ///
    /// Empty unless the transition reached its declared success.
    #[must_use]
    pub fn announced(&self) -> &[String] {
        &self.announced
    }

    /// The fault the seam answered with, when it answered with one.
    #[must_use]
    pub fn fault(&self) -> Option<&Fault> {
        self.fault.as_ref()
    }

    /// The evidence this transition was confirmed on, when it records a confirmed chain rather than
    /// a seam call.
    #[must_use]
    pub fn evidence(&self) -> Option<Evidence> {
        self.evidence
    }

    /// Whether this transition records a confirmed chain rather than a seam call.
    #[must_use]
    pub fn is_chained(&self) -> bool {
        self.evidence.is_some()
    }

    /// Whether the transition reached its declared success.
    ///
    /// The achieved verdict must be [`Verdict::Converged`] **and** the declared success must be
    /// [`EndState::Ok`], the only success this crate's three-valued world can observe. A procedure
    /// that declares some other success state is therefore never read as converged here: the
    /// declaration asks for a state the kernel cannot measure, so the answer is the fail-closed one.
    #[must_use]
    pub fn converged(&self) -> bool {
        self.achieved.is_converged() && self.declared_success == EndState::Ok
    }

    /// The verdict this transition leaves in the record.
    ///
    /// A run that reached a converged state under a procedure whose declared success is something
    /// else has **not** converged that procedure: the declaration is the contract, so the record says
    /// failed rather than converged. Anything else would let a chain confirm on a parent that never
    /// reached the state it was declared to reach.
    fn recorded(&self) -> Verdict {
        if self.converged() {
            Verdict::Converged
        } else if self.achieved.is_converged() {
            Verdict::Failed
        } else {
            self.achieved
        }
    }
}

impl fmt::Display for Transition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} -> {}", self.system, self.procedure, self.achieved)?;
        if let Some(evidence) = self.evidence {
            write!(f, " (confirmed: {evidence})")?;
        }
        if let Some(fault) = &self.fault {
            write!(f, " [{fault}]")?;
        }
        Ok(())
    }
}

/// What a run produced: the transitions it recorded, and what every declared chain came to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProvisionReport {
    transitions: Vec<Transition>,
    confirmations: Vec<Confirmation>,
}

impl ProvisionReport {
    /// Every transition, in report order: systems ascending, each followed by the chains it
    /// confirmed.
    #[must_use]
    pub fn transitions(&self) -> &[Transition] {
        &self.transitions
    }

    /// The first transition recorded for `system`, which is its headline one.
    #[must_use]
    pub fn transition(&self, system: &str) -> Option<&Transition> {
        self.transitions
            .iter()
            .find(|transition| transition.system == system)
    }

    /// Every declared chain and what it came to, in ascending system order and then in declared
    /// chain order.
    #[must_use]
    pub fn confirmations(&self) -> &[Confirmation] {
        &self.confirmations
    }

    /// The announcements the run collected: the declared events of every transition that reached its
    /// declared success, in report order, deduplicated on the event name.
    ///
    /// Deduplicated on the name because an event name is the emission unit and two declarations that
    /// differ only in their schema hint are one event to emit. The declared set, including the
    /// schemas, is [`Manifest::announcements`].
    #[must_use]
    pub fn announcements(&self) -> Vec<String> {
        let mut collected: Vec<String> = Vec::new();
        for transition in &self.transitions {
            for event in &transition.announced {
                if !collected.contains(event) {
                    collected.push(event.clone());
                }
            }
        }
        collected
    }

    /// Whether every transition in the report reached its declared success.
    ///
    /// `false` for a report with no transition at all: a run that drove nothing converged nothing.
    #[must_use]
    pub fn converged(&self) -> bool {
        !self.transitions.is_empty() && self.transitions.iter().all(Transition::converged)
    }

    /// The head-line transitions as a record set, so a caller can replay this report's own facts
    /// through [`confirm_chains`](crate::confirm_chains).
    ///
    /// A confirmed chain's transition is not replayed: it is derived from the record, and replaying
    /// it would make the chain its own evidence. The first record for a key wins, which cannot lose
    /// information here because a run drives each declared system once.
    #[must_use]
    pub fn records(&self) -> Records {
        let mut records = Records::new();
        for transition in &self.transitions {
            if transition.is_chained() {
                continue;
            }
            let key = (transition.system.clone(), transition.procedure.clone());
            records.insert_once(key, transition.recorded());
        }
        records
    }
}

/// Drive every declared system to its declared procedure's success state.
///
/// Systems are visited in ascending name order. A system whose declaration names no procedure, or
/// names one the registry does not hold, records a failed transition with a coded fault and is not
/// driven; no seam is called for it, because there is nothing to call.
#[must_use]
pub fn run_provision<P>(manifest: &Manifest, seams: &P) -> ProvisionReport
where
    P: Provision + ?Sized,
{
    let mut report = ProvisionReport::default();
    for (system, state) in manifest.desired() {
        let transition = provision_one(manifest, seams, system, state);
        // What a chain reads is what this run records, not what the seam answered: a procedure whose
        // declared success is not `ok` has not converged, so its chain resolves to
        // parent-not-converged rather than confirming on it.
        let achieved = transition.recorded();
        let procedure = transition.procedure.clone();
        report.transitions.push(transition);

        let Some(declared) = manifest.procedures().get(&procedure) else {
            continue;
        };
        let records = Records::holding(system, declared.name(), achieved);
        for target in declared.chain() {
            let confirmation = confirm_one(manifest, &records, system, declared.name(), target);
            if let Some(evidence) = confirmation.evidence()
                && let Some(chained) = manifest.procedures().get(target)
            {
                report
                    .transitions
                    .push(Transition::chained(system, chained, evidence));
            }
            report.confirmations.push(confirmation);
        }
    }
    report
}

/// Reverse every declared system's procedure, in the reverse of the order provision visits them.
///
/// No announcement is collected on this path: a teardown reverses a declaration rather than reaching
/// one. A system whose declaration names no procedure, or one the registry does not hold, records a
/// failed transition with a coded fault, like the provision path.
#[must_use]
pub fn run_teardown<T>(manifest: &Manifest, seams: &T) -> ProvisionReport
where
    T: Teardown + ?Sized,
{
    let mut report = ProvisionReport::default();
    for (system, state) in manifest.desired().iter().rev() {
        let Some(procedure_name) = state.procedure() else {
            report.transitions.push(Transition::undeclared(
                system,
                "",
                Operation::Teardown,
                Fault::internal("procedure_not_declared"),
            ));
            continue;
        };
        let Some(procedure) = manifest.procedures().get(procedure_name) else {
            report.transitions.push(Transition::undeclared(
                system,
                procedure_name,
                Operation::Teardown,
                Fault::internal("procedure_not_in_registry"),
            ));
            continue;
        };
        let transition = match seams.teardown(system) {
            Ok(()) => Transition::torn_down(system, procedure, Verdict::Converged, None),
            Err(fault) => Transition::torn_down(system, procedure, Verdict::Failed, Some(fault)),
        };
        report.transitions.push(transition);
    }
    report
}

/// Drive one declared system, or record why it was not driven.
fn provision_one<P>(
    manifest: &Manifest,
    seams: &P,
    system: &str,
    state: &DesiredState,
) -> Transition
where
    P: Provision + ?Sized,
{
    let Some(procedure_name) = state.procedure() else {
        return Transition::undeclared(
            system,
            "",
            Operation::Provision,
            Fault::internal("procedure_not_declared"),
        );
    };
    let Some(procedure) = manifest.procedures().get(procedure_name) else {
        return Transition::undeclared(
            system,
            procedure_name,
            Operation::Provision,
            Fault::internal("procedure_not_in_registry"),
        );
    };
    match seams.provision(system) {
        Err(fault) => Transition::headline(
            system,
            procedure,
            Verdict::Failed,
            Identifiers::new(),
            Some(fault),
        ),
        Ok(identifiers) => {
            let achieved = if state.satisfied_by(&identifiers) {
                Verdict::Converged
            } else {
                Verdict::Failed
            };
            Transition::headline(system, procedure, achieved, identifiers, None)
        }
    }
}
