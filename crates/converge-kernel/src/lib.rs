//! A declared procedure manifest, and the convergence decision taken over it.
//!
//! This crate holds the two halves of a convergence loop that are decision, not effect: the
//! **declaration** (what a manifest says must be true, and what is wrong with it when it is wrong)
//! and the **decision** (whether each declared system is converged, and what a chain of procedures
//! comes to, judged from what was recorded rather than by doing the work again). Every effect sits
//! behind a trait the caller implements - [`Provision`], [`Teardown`], [`Observe`] - so nothing here
//! opens a socket, reads a file, reads a clock, reads the environment or spawns a process, and there
//! is no default system, host or name anywhere in the crate.
//!
//! # The three-valued decision, and the one rule that matters
//!
//! An observation is [`Observation::Present`] with the identifiers the system reported,
//! [`Observation::Absent`], or [`Observation::Unknown`]. A verdict is [`Verdict::Converged`],
//! [`Verdict::Failed`] or [`Verdict::Unknown`], one per declared system, and each arm is decided by
//! exactly one rule ([`decide`]):
//!
//! | observation | declared fields satisfied | verdict |
//! |---|---|---|
//! | present | yes | [`Verdict::Converged`] |
//! | present | no | [`Verdict::Failed`], with the fields that were missing |
//! | absent | - | [`Verdict::Failed`]: the system was observed and it is not there |
//! | unknown | - | [`Verdict::Unknown`]: the source could not say |
//! | the observe seam errored | - | [`Verdict::Unknown`], carrying the fault |
//!
//! **`unknown` is never treated as converged.** An unobserved system is unknown, not converged; an
//! observation that errors leaves the system unknown, not failed and not converged; and a manifest
//! is converged only when *every* declared system is observed-converged. [`Decision::verdict`] is
//! [`Verdict::Converged`] only if the decision holds at least one system and all of them converged.
//! A decision that holds no system at all is [`Verdict::Unknown`], because nothing was observed and
//! so nothing is known - a manifest that declares nothing converges nothing.
//!
//! When a decision holds a failure and an unknown together, the aggregate is
//! [`Verdict::Failed`]: a known failure outranks an unanswered question. Both refuse a converge, so
//! the choice between them cannot turn either into [`Verdict::Converged`].
//!
//! # Determinism, and which refusal a caller reads
//!
//! Every list this crate answers is independent of the order the declarations, records or
//! observations arrived in:
//!
//! * [`Manifest::validate`] answers its [`Finding`]s sorted ascending by subject, then code, then
//!   detail (all byte order). The maps are ordered maps, so the traversal is stable too, but the
//!   sort is what makes the answer a property of the declaration rather than of the insertion order.
//! * **When several findings exist, the refusal is the least one under that same order.** That is
//!   [`Manifest::refusal`], and it is [`Refusal::selected`]. A caller that routes on
//!   a refusal therefore routes on the same finding whatever order the manifest was built in; the
//!   whole list is carried beside it so nothing is hidden by the selection.
//! * [`decide`] answers one outcome per declared system in ascending system order;
//!   [`Manifest::announcements`] answers the declared events ordered by procedure name and then by
//!   the order each procedure declared them in; [`ProvisionReport::announcements`] answers the
//!   collected events in report order, deduplicated on the event name; and [`confirm_chains`]
//!   answers one confirmation per declared chain, system ascending, chains in declared order.
//!
//! # Chains are confirmed from the record, never re-run
//!
//! A chain is a procedure that runs after another one succeeds. Re-running a coarse provision to
//! prove a follow-on would collide on idempotency and could duplicate work, so this crate never
//! runs a chained procedure: [`confirm_chains`] reads a [`Records`] set - recorded transitions and
//! recorded observations, handed in by the caller - and answers a [`Confirmation`] for every
//! declared chain, with the [`Evidence`] it confirmed on or the [`ChainRefusal`] that stopped it.
//! [`run_provision`] uses the same rule over the transitions it has just recorded, so the live path
//! and the after-the-fact path cannot disagree: replaying a report's own transitions through
//! [`confirm_chains`] reproduces the report's confirmations exactly.
//!
//! Confirmation is fail-closed, and it is a different question from convergence: it requires
//! positive evidence (a recorded converged transition for the target, or for its parent on the same
//! system) and a recorded observation of that system that is absent or unknown vetoes it either way.
//! An absence of observations is not an observation, so it is not a veto.
//!
//! # Seams, and what this crate will not do
//!
//! [`Provision`], [`Teardown`] and [`Observe`] are the only ways anything happens, they take a
//! system name and answer a value or a [`Fault`], and the crate holds no system list, no host, no
//! default manifest and no credentials. A caller that wants a manifest writes one; a caller that
//! wants a system observed supplies the observer.
//!
//! # Refusals and findings
//!
//! Every refusal carries a stable [`code`](Refusal::code): `empty_field`, `invalid_name`,
//! `unknown_operation`, `invalid_manifest`, `duplicate_record`. Every finding carries a stable
//! [`code`](Finding::code): `system_key_mismatch`, `undeclared_procedure`, `empty_field_name`,
//! `procedure_key_mismatch`, `undeclared_chain_target`, `empty_announcement`, `duplicate_system`,
//! `duplicate_procedure`. A new reason gets a
//! new code; none is renamed.
//!
//! # No ambient authority
//!
//! No environment, no filesystem, no socket, no clock, no process, no unsafe. A run is a function of
//! the declaration and of what the caller passed in, which is what lets the same tests run under
//! qemu on arm64 with no network.
//!
//! ```
//! # fn main() -> Result<(), converge_kernel::Refusal> {
//! use converge_kernel::{
//!     Announcement, DesiredState, Identifiers, Manifest, Observation, Observe, Procedure, Verdict,
//!     decide,
//! };
//!
//! let desired = DesiredState::new("cache")?
//!     .with_fields(["endpoint"])
//!     .with_procedure("cache.provision");
//! let procedure = Procedure::new("cache.provision", converge_kernel::Operation::Provision)?
//!     .with_announcements([Announcement::new("cache.provisioned")?]);
//! let manifest = Manifest::from_declarations([desired], [procedure]);
//! assert!(manifest.is_valid());
//!
//! /// An observer that answers with what the caller measured.
//! struct Measured(Observation);
//! impl Observe for Measured {
//!     fn observe(&self, _system: &str) -> Result<Observation, converge_kernel::Fault> {
//!         Ok(self.0.clone())
//!     }
//! }
//!
//! let mut ids = Identifiers::new();
//! ids.insert("endpoint".to_owned(), "cache.internal:6379".to_owned());
//! let decision = decide(&manifest, &Measured(Observation::present(ids)));
//! assert_eq!(decision.verdict(), Verdict::Converged);
//!
//! // The same system, unobserved, is not converged.
//! let unobserved = decide(&manifest, &Measured(Observation::Unknown));
//! assert_eq!(unobserved.verdict(), Verdict::Unknown);
//! assert!(!unobserved.converged());
//! # Ok(())
//! # }
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod chain;
pub mod decision;
pub mod manifest;
pub mod observation;
pub mod provision;

pub use chain::{
    ChainOutcome, ChainRefusal, Confirmation, Evidence, Records, confirm_chains, confirm_one,
};
pub use decision::{Decision, SystemOutcome, Verdict, decide};
pub use manifest::{
    Announcement, DeclaredAnnouncement, DesiredState, EndState, Finding, FindingCode, Identifiers,
    Manifest, Operation, Procedure,
};
pub use observation::{Fault, Observation, Observe};
pub use provision::{
    Provision, ProvisionReport, Teardown, Transition, run_provision, run_teardown,
};

/// Why an operation was refused.
///
/// Every variant carries a stable [`code`](Self::code) and a readable message. A refusal is never a
/// partial answer: an `Err` means no manifest, no value or no decision was produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// A required string was empty or whitespace only.
    EmptyField(String),
    /// A name was empty, or not a lowercase slug of printable ASCII.
    InvalidName {
        /// What kind of name it was, for the message.
        kind: String,
        /// The name itself.
        name: String,
    },
    /// A procedure operation was not one of the three this crate declares.
    UnknownOperation(String),
    /// A manifest was asked to be admitted and carries at least one finding.
    ///
    /// The whole list is carried, sorted by [`Finding`]'s order, and [`Self::selected`] names the
    /// first of it: the finding a caller reads is a property of the declaration, never of the order
    /// the declaration was built in.
    InvalidManifest {
        /// Every finding, in the crate's finding order.
        findings: Vec<Finding>,
    },
    /// A record or observation was offered twice for one key.
    ///
    /// A set of records says what happened once per step. Two records for one step is an ambiguity,
    /// and this crate will not resolve it by arrival order - not the last one, not the strongest
    /// one - so the second record is refused and the first stands.
    DuplicateRecord {
        /// `transition` or `observation`.
        kind: &'static str,
        /// The key that was already held.
        subject: String,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// A consumer routes on this string and a log line carries it. It does not change between
    /// releases of a minor version.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyField(_) => "empty_field",
            Self::InvalidName { .. } => "invalid_name",
            Self::UnknownOperation(_) => "unknown_operation",
            Self::InvalidManifest { .. } => "invalid_manifest",
            Self::DuplicateRecord { .. } => "duplicate_record",
        }
    }

    /// The findings of a refused manifest, or an empty slice for any other refusal.
    #[must_use]
    pub fn findings(&self) -> &[Finding] {
        match self {
            Self::InvalidManifest { findings } => findings,
            _ => &[],
        }
    }

    /// The finding a caller reads when a manifest was refused: the least one under the finding
    /// order, or `None` for any other refusal.
    #[must_use]
    pub fn selected(&self) -> Option<&Finding> {
        self.findings().first()
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyField(field) => {
                write!(
                    f,
                    "the required field {field:?} is empty or whitespace only"
                )
            }
            Self::InvalidName { kind, name } => {
                write!(f, "the {kind} {name:?} is not a lowercase slug")
            }
            Self::UnknownOperation(operation) => write!(
                f,
                "{operation:?} is not a declared operation; it is one of provision, teardown, \
                 observe"
            ),
            Self::InvalidManifest { findings } => match findings.first() {
                Some(first) => write!(
                    f,
                    "the manifest carries {} finding(s); the first is {}",
                    findings.len(),
                    first
                ),
                None => f.write_str("the manifest was refused with no finding"),
            },
            Self::DuplicateRecord { kind, subject } => write!(
                f,
                "a second {kind} was offered for {subject}; one step has one record"
            ),
        }
    }
}

impl std::error::Error for Refusal {}

/// Refuse an empty required string, naming the field.
pub(crate) fn require(field: &str, value: &str) -> Result<(), Refusal> {
    if value.trim().is_empty() {
        Err(Refusal::EmptyField(field.to_owned()))
    } else {
        Ok(())
    }
}

/// Refuse a name that is not a lowercase slug: `[a-z0-9][a-z0-9._-]*`.
///
/// The declarations this crate carries are compared and listed as text, so a code is spelled the
/// same way everywhere: lowercase, printable, no spaces. This is the one shape check the crate
/// applies, and it is applied to names the crate itself introduces (a fault code), not to the
/// system or procedure names a caller declares - a manifest may name its systems however the domain
/// it models names them, and the finding set is what reports a name that resolves to nothing.
pub(crate) fn check_name(kind: &str, name: &str) -> Result<(), Refusal> {
    require(kind, name)?;
    let mut bytes = name.bytes();
    let starts_well = bytes
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit());
    let rest_well = bytes.all(|byte| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
    });
    if starts_well && rest_well {
        Ok(())
    } else {
        Err(Refusal::InvalidName {
            kind: kind.to_owned(),
            name: name.to_owned(),
        })
    }
}
