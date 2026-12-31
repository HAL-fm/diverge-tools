//! Who may run a procedure, decided from declared authority and nothing else.
//!
//! This crate answers one question: **may this producer run this procedure, right now?** The answer is
//! computed from three pieces of declared data, never from a model's opinion:
//!
//! - the [`Participant`] record a [`ParticipantRegistry`] holds for the producer,
//! - the grant rules a [`GrantRules`] table supplies, which say what keyword a procedure requires,
//! - the [`Signals`] an [`AttestationSource`] attests, which a [`ResolutionRules`] table maps to an actor
//!   by first-match.
//!
//! A [`Gate`] composes them. It returns a [`Verdict`] only when the deterministic rule authorises the
//! request; every other outcome is a [`Refusal`] with a stable [`code`](Refusal::code). There is no
//! decision value for "denied" because a denial is not a decision a caller may proceed on -- it is an
//! error, and errors do not get dropped on the floor the way a boolean does.
//!
//! # What fails closed
//!
//! An empty or whitespace-only producer or procedure, a producer the registry does not know, a
//! participant whose status is not the active one, a participant with no grants at all, a participant
//! whose grants do not cover the keyword the procedure requires, an attestation source that cannot
//! attest, signals no rule matches, signals more than one rule matches differently on, a rule with no
//! name or no actor, two rules with one name, a capability requirement that names no legs, a grant rule
//! with an empty keyword, and a commission with no id are each refused by name. None of them default to
//! permission, and none of them are read as the empty string.
//!
//! # The confirmation is not the authority
//!
//! The source composed a deterministic registry lookup with a model judgement, and the judgement was
//! recorded as confirmation only: it never granted what the registry did not, and it never blocked a
//! producer the registry had authorised. That asymmetry is kept, and it is a property of the call order
//! rather than a convention a caller has to remember: [`Gate::check`] consults a [`Confirmer`] only
//! after authority has been established, so a judgement cannot reach the decision when the
//! deterministic rule refuses, and a low-confidence judgement cannot undo an authorisation. A
//! confirmation appears in the [`Verdict`] as a [`Confirmation`] -- what was said, and whether the gate
//! counted it as confirmed -- and it is the only thing it can do.
//!
//! # Where this is stricter than the source
//!
//! Each of these is a decision on the record, and each has a test that pins both answers:
//!
//! 1. **A grant covers a requirement by segment, not by substring.** The source asked whether the
//!    required keyword appeared anywhere inside a grant string, so a grant for `repos:write` covered a
//!    requirement of `repos` in the middle of an unrelated name, and a grant for `reposx` covered
//!    `repos`. A grant here covers a requirement when it is the requirement, is the wildcard `*`, or is
//!    the requirement's scope written as `scope:*`.
//! 2. **Two matching rules that disagree are ambiguous.** The source returned the first matching rule
//!    and said nothing about the rest, so a table with overlapping rules silently resolved to whichever
//!    one was written first. [`MatchMode::Unique`] -- the default -- refuses when the matching rules name
//!    different actors; [`MatchMode::FirstMatchWins`] keeps the source's answer and is tested beside
//!    it, so a deployment that depended on rule order can still say so.
//! 3. **A commission's expiry is typed.** The source carried `expires` as text and skipped a commission
//!    whose timestamp it could not read, which silently widened a declared authority. Here the expiry is
//!    an [`Instant`], so the unreadable case cannot arise.
//! 4. **Producer ids are not normalised inside the gate.** The source stripped a `:`-delimited prefix
//!    from the producer before matching. That is a naming question, which the contract puts in a naming
//!    profile rather than in a decision, so the gate matches what it is given and
//!    [`InMemoryRegistry::declare_alias`] expresses the same behaviour as data a caller can read.
//!
//! # What it keeps, quirks included
//!
//! A commission with no producer matches every producer; a commission with no expiry never expires; a
//! commission expiring exactly at the request instant is still unexpired; commissions are consulted in
//! declaration order and the first match is the one recorded; a participant status is compared
//! case-sensitively, so `ACTIVE` is not active; a rule whose conditions are empty matches everything,
//! because that is what "no signals to check" means; the grant keyword falls back to the procedure
//! itself when no rule matches it; and a judgement below the confidence floor is recorded, not enforced.
//!
//! # No ambient authority
//!
//! Nothing here reads the environment, opens a socket, touches a file or asks a clock. The instant is a
//! parameter ([`Request::now`]), the registry, the attestation source, the commission table and the
//! confirmer are traits declared in this crate with in-memory implementations for tests, and the crate
//! depends on nothing outside the standard library.
//!
//! # Example
//!
//! ```
//! use authority_check::{
//!     AttributeMatch, Conditions, Gate, InMemoryAttestation, InMemoryRegistry, Instant, Participant,
//!     Refusal, Request, ResolutionRules, Rule, Signals,
//! };
//!
//! fn main() -> Result<(), Refusal> {
//!     // The instant is a parameter, so the same call replays to the same answer.
//!     let now = Instant::from_seconds(1_800_000_000);
//!
//!     // What the host attests, and the rule that reads it.
//!     let signals = Signals::new()
//!         .with_capability("host-root")
//!         .with_attribute("worker_group", "Builders");
//!     let conditions = Conditions::any()
//!         .with_signal(
//!             "worker_group",
//!             AttributeMatch::ExactIgnoreCase("builders".to_owned()),
//!         )
//!         .requiring(authority_check::CapabilityRequirement::One(
//!             "host-root".to_owned(),
//!         ));
//!     let rules =
//!         ResolutionRules::unique([Rule::new("builder-flow", "actor:builder").when(conditions)])?;
//!
//!     // Who may run it, and what the host says about itself.
//!     let registry = InMemoryRegistry::new([Participant::active("participant:builder")
//!         .with_grants(["repos:write"])]);
//!     let attestation = InMemoryAttestation::new(signals);
//!
//!     let gate = Gate::new(&registry, &attestation, &rules);
//!     let verdict = gate.check(&Request::new("participant:builder", "repos:write", now))?;
//!     assert_eq!(verdict.grant, "repos:write");
//!     assert_eq!(verdict.actor_id(), "actor:builder");
//!     assert_eq!(verdict.actor.rule, "builder-flow");
//!
//!     // A producer the registry does not know is refused by name, not by a false.
//!     let refusal = gate
//!         .check(&Request::new("participant:stranger", "repos:write", now))
//!         .expect_err("a producer with no record");
//!     assert_eq!(refusal.code(), "unknown_participant");
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

use std::fmt;

pub mod commission;
pub mod gate;
pub mod grants;
pub mod identity;
pub mod participant;
pub mod time;

pub use commission::{Commission, CommissionTable, InMemoryCommissions};
pub use gate::{
    Confirmation, Confirmer, Gate, Judgement, JudgementChoice, Request, StaticJudgement, Verdict,
};
pub use grants::{GrantRule, GrantRules, ProcedureMatch, covers};
pub use identity::{
    ActorResolution, AttestationSource, AttributeMatch, CapabilityRequirement, Conditions,
    InMemoryAttestation, MatchMode, ResolutionRules, Rule, Signal, Signals,
};
pub use participant::{InMemoryRegistry, Participant, ParticipantRegistry, Standing};
pub use time::Instant;

/// Why a request was refused.
///
/// Every variant carries a stable [`code`](Self::code): a refusal is consumed by a caller that has to
/// route it (an operator's alert, a retry that is or is not worth making, a log line a reviewer greps),
/// and a code that drifts between releases makes that routing a guess.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The producer is empty or whitespace-only.
    EmptyParticipant,
    /// The procedure is empty or whitespace-only.
    EmptyProcedure,
    /// The registry holds no record for the producer.
    UnknownParticipant {
        /// The producer that was asked about, trimmed.
        participant: String,
    },
    /// The registry holds a record, and its status is not the active one.
    InactiveParticipant {
        /// The participant id the record carries.
        participant: String,
        /// The status that was read.
        standing: Standing,
    },
    /// The participant carries no grants at all.
    MissingGrant {
        /// The participant id the record carries.
        participant: String,
        /// The procedure that was requested.
        procedure: String,
        /// The grant keyword the procedure requires.
        required: String,
    },
    /// The participant carries grants, and none of them covers the required keyword.
    InsufficientGrant {
        /// The participant id the record carries.
        participant: String,
        /// The grant keyword the procedure requires.
        required: String,
        /// The grants the participant does carry, so the refusal names what was short.
        held: Vec<String>,
    },
    /// The attestation source could not say what the host attests.
    AttestationUnavailable {
        /// What the source reported, as the source described it.
        problem: String,
    },
    /// No rule matched the attested signals, so no actor was resolved.
    ActorUnresolved {
        /// The procedure that was requested.
        procedure: String,
    },
    /// More than one rule matched and they name different actors.
    AmbiguousActor {
        /// The procedure that was requested.
        procedure: String,
        /// The names of the rules that matched, in the order they were declared.
        rules: Vec<String>,
    },
    /// A resolution rule is malformed, so the table was never built.
    InvalidRule {
        /// The rule's position in the table as it was supplied.
        index: usize,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A grant rule is malformed, so the table was never built.
    InvalidGrantRule {
        /// The rule's position in the table as it was supplied.
        index: usize,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// A commission is malformed, so the table was never built.
    InvalidCommission {
        /// The commission's position in the table as it was supplied.
        index: usize,
        /// What was wrong with it.
        problem: &'static str,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    ///
    /// These are the strings a consumer routes on and a log line carries. They do not change between
    /// versions of a minor release; a new refusal gets a new code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyParticipant => "empty_participant",
            Self::EmptyProcedure => "empty_procedure",
            Self::UnknownParticipant { .. } => "unknown_participant",
            Self::InactiveParticipant { .. } => "inactive_participant",
            Self::MissingGrant { .. } => "missing_grant",
            Self::InsufficientGrant { .. } => "insufficient_grant",
            Self::AttestationUnavailable { .. } => "attestation_unavailable",
            Self::ActorUnresolved { .. } => "actor_unresolved",
            Self::AmbiguousActor { .. } => "ambiguous_actor",
            Self::InvalidRule { .. } => "invalid_rule",
            Self::InvalidGrantRule { .. } => "invalid_grant_rule",
            Self::InvalidCommission { .. } => "invalid_commission",
        }
    }

    /// The participant this refusal is about, when it names one.
    #[must_use]
    pub fn participant(&self) -> Option<&str> {
        match self {
            Self::UnknownParticipant { participant }
            | Self::InactiveParticipant { participant, .. }
            | Self::MissingGrant { participant, .. }
            | Self::InsufficientGrant { participant, .. } => Some(participant),
            _ => None,
        }
    }

    /// The procedure this refusal is about, when it names one.
    #[must_use]
    pub fn procedure(&self) -> Option<&str> {
        match self {
            Self::MissingGrant { procedure, .. }
            | Self::ActorUnresolved { procedure }
            | Self::AmbiguousActor { procedure, .. } => Some(procedure),
            _ => None,
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyParticipant => {
                f.write_str("producer is required and cannot be empty or whitespace")
            }
            Self::EmptyProcedure => {
                f.write_str("procedure is required and cannot be empty or whitespace")
            }
            Self::UnknownParticipant { participant } => write!(
                f,
                "no participant record for producer {participant:?} (fail-closed)"
            ),
            Self::InactiveParticipant {
                participant,
                standing,
            } => write!(
                f,
                "participant {participant:?} has status {standing}, not active (fail-closed)"
            ),
            Self::MissingGrant {
                participant,
                procedure,
                required,
            } => write!(
                f,
                "participant {participant:?} carries no grants, and procedure {procedure:?} \
                 requires {required:?} (fail-closed)"
            ),
            Self::InsufficientGrant {
                participant,
                required,
                held,
            } => write!(
                f,
                "participant {participant:?} holds no grant covering {required:?}; held: {held:?} \
                 (fail-closed)"
            ),
            Self::AttestationUnavailable { problem } => write!(
                f,
                "attestation source cannot attest ({problem}), so no actor can be resolved \
                 (fail-closed)"
            ),
            Self::ActorUnresolved { procedure } => write!(
                f,
                "no identity rule matched the attested signals for procedure {procedure:?}; \
                 no actor (fail-closed)"
            ),
            Self::AmbiguousActor { procedure, rules } => write!(
                f,
                "identity rules {rules:?} all matched procedure {procedure:?} and name different \
                 actors, so the actor is ambiguous (fail-closed)"
            ),
            Self::InvalidRule { index, problem } => {
                write!(f, "identity rule {index} is malformed: {problem}")
            }
            Self::InvalidGrantRule { index, problem } => {
                write!(f, "grant rule {index} is malformed: {problem}")
            }
            Self::InvalidCommission { index, problem } => {
                write!(f, "commission {index} is malformed: {problem}")
            }
        }
    }
}

impl std::error::Error for Refusal {}

/// The text a producer or procedure is matched on: trimmed, and never empty.
///
/// Trimming is the only normalisation this crate performs on an identifier. Everything else -- a prefix,
/// an alias, a case fold -- is the registry's business, because those are naming decisions and a naming
/// decision belongs to the operator's profile rather than to the gate. See the crate docs.
pub(crate) fn trimmed(value: &str) -> &str {
    value.trim()
}
