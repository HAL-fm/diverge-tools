//! The gate: one authority decision, composed from the pieces, with confirmation recorded beside it.
//!
//! [`Gate::check`] runs a fixed sequence and stops at the first thing that is not true:
//!
//! 1. the producer and the procedure are non-empty once trimmed,
//! 2. the registry holds a record for the producer,
//! 3. that record's status is the active one,
//! 4. the participant holds a grant covering the keyword the procedure requires,
//! 5. the attestation source can attest, and the attested signals resolve to exactly one actor,
//! 6. a commission or a judgement is recorded as confirmation, and changes nothing.
//!
//! Steps 1 to 5 are the deterministic rule. Step 6 is the confirmation, and its position in the sequence
//! is the property that makes it safe: it runs only after authority exists, so it cannot grant anything the
//! registry did not, and its result is written into the [`Verdict`] rather than consulted for the decision,
//! so it cannot block an authorised producer on low confidence.
//!
//! # Why the order is this order
//!
//! Identity questions fail before authority questions, because "who is asking" is a cheaper refusal than
//! "may they" and because an empty id is a caller bug rather than a policy outcome. Authority fails before
//! attestation, so an unauthorised producer is refused without the host being asked to attest at all --
//! which is also what keeps the gate from spending a hardware call on a request that was never going to
//! proceed. Everything fails before confirmation, for the reason above.
//!
//! # What the verdict carries
//!
//! The participant, the procedure, the keyword that was required, the grant that covered it, the actor
//! and the rule that resolved it, the capabilities the host attested, and the confirmation. That is the
//! set an auditor needs to re-derive the answer without re-running the deployment, and it is why the
//! verdict names the grant instead of saying "authorised".

use crate::commission::CommissionTable;
use crate::grants::{GrantRules, covering};
use crate::identity::{ActorResolution, AttestationSource, ResolutionRules};
use crate::participant::ParticipantRegistry;
use crate::time::Instant;
use crate::{Refusal, trimmed};

/// A request to run a procedure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The producer asking to run the procedure.
    pub producer: String,
    /// The procedure it wants to run.
    pub procedure: String,
    /// The instant the request is evaluated at.
    ///
    /// A parameter, never a clock read: a commission expiry has to be checkable after the fact, and a
    /// replay has to give the answer it gave the first time.
    pub now: Instant,
}

impl Request {
    /// A request at a known instant.
    #[must_use]
    pub fn new(producer: impl Into<String>, procedure: impl Into<String>, now: Instant) -> Self {
        Self {
            producer: producer.into(),
            procedure: procedure.into(),
            now,
        }
    }
}

/// What a confirmation step said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JudgementChoice {
    /// Let it proceed.
    Proceed,
    /// Halt and ask for a commission first.
    Halt,
}

impl JudgementChoice {
    /// The choice's wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Proceed => "proceed",
            Self::Halt => "halt_request_commission",
        }
    }
}

/// A model judgement about a request.
///
/// Held as data so it can be recorded verbatim. The gate never reads it to decide anything; it reads it to
/// write down what was said.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Judgement {
    /// What the model chose.
    pub choice: JudgementChoice,
    /// How sure it said it was, in `0.0..=1.0`.
    pub confidence: f32,
}

impl Judgement {
    /// A judgement.
    #[must_use]
    pub const fn new(choice: JudgementChoice, confidence: f32) -> Self {
        Self { choice, confidence }
    }

    /// Whether this judgement, at this floor, counts as a confirmation.
    ///
    /// The floor is the source's `confidence >= gate` test, kept: a confirmation is a choice to proceed at
    /// or above the floor. Failing it is recorded as an unconfirmed judgement and does not change the
    /// decision.
    #[must_use]
    pub fn confirms(self, floor: f32) -> bool {
        matches!(self.choice, JudgementChoice::Proceed) && self.confidence >= floor
    }
}

/// A source of model judgement, consulted only after authority exists.
///
/// The name says what it is for. An implementation talks to whatever model the deployment trusts; what it
/// cannot do is decide the outcome, because the gate calls it at one point in the sequence and only writes
/// its answer down.
pub trait Confirmer {
    /// The judgement for this request, or `None` when this confirmer has none.
    fn confirm(&self, procedure: &str, producer: &str) -> Option<Judgement>;
}

/// A confirmer that always answers the same thing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaticJudgement {
    judgement: Option<Judgement>,
}

impl StaticJudgement {
    /// A confirmer returning this judgement, once per call.
    #[must_use]
    pub const fn new(judgement: Judgement) -> Self {
        Self {
            judgement: Some(judgement),
        }
    }

    /// A confirmer with nothing to say.
    #[must_use]
    pub const fn silent() -> Self {
        Self { judgement: None }
    }
}

impl Confirmer for StaticJudgement {
    fn confirm(&self, _procedure: &str, _producer: &str) -> Option<Judgement> {
        self.judgement
    }
}

/// What was recorded beside the authority decision.
///
/// Never consulted for the decision. A commission is declared authority written before the work, so it is
/// recorded first when one matches; a judgement is an opinion recorded when no commission does; and a
/// request with neither still proceeds, because the registry is the authority and neither of these can add
/// to it or take from it.
#[derive(Debug, Clone, PartialEq)]
pub enum Confirmation {
    /// A matching, unexpired commission was found.
    Commission {
        /// The commission's id.
        id: String,
    },
    /// A judgement was given, and whether it counted at the confidence floor.
    Judged {
        /// What the model chose.
        choice: JudgementChoice,
        /// How sure it said it was.
        confidence: f32,
        /// Whether it was a proceed at or above the floor.
        confirmed: bool,
    },
    /// No commission matched and no confirmer was wired in, so nothing was consulted.
    Absent,
}

impl Confirmation {
    /// Whether the confirmation counts as a confirmation of the decision.
    #[must_use]
    pub const fn is_confirmed(&self) -> bool {
        match self {
            Self::Commission { .. } => true,
            Self::Judged { confirmed, .. } => *confirmed,
            Self::Absent => false,
        }
    }

    /// The commission's id, when a commission was what confirmed the request.
    #[must_use]
    pub fn commission(&self) -> Option<&str> {
        match self {
            Self::Commission { id } => Some(id),
            Self::Judged { .. } | Self::Absent => None,
        }
    }
}

/// An authorised request, with the evidence that authorised it.
///
/// There is no "denied" variant: a denial is a [`Refusal`], and a caller cannot accidentally ignore an
/// `Err` the way it can ignore a `false`.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// The participant id the registry filed the producer under.
    pub participant: String,
    /// The procedure, trimmed.
    pub procedure: String,
    /// The grant keyword the procedure required.
    pub required_grant: String,
    /// The grant the participant held that covered it.
    pub grant: String,
    /// The actor the attested signals resolved to, and the rule that resolved it.
    pub actor: ActorResolution,
    /// What was recorded beside the decision.
    pub confirmation: Confirmation,
}

impl Verdict {
    /// The actor this request was resolved to.
    #[must_use]
    pub fn actor_id(&self) -> &str {
        &self.actor.actor
    }

    /// Whether a rule confirmation, rather than only the registry, was recorded.
    ///
    /// Informational. A `false` here is not a weaker authority -- the registry is the authority -- it only
    /// says nothing was written down beside it.
    #[must_use]
    pub fn is_confirmed(&self) -> bool {
        self.confirmation.is_confirmed()
    }
}

/// The gate: the seams, the tables, and the one decision.
///
/// Holds shared references to the seams rather than owning them, so a deployment constructs them once and
/// evaluates as many requests as it likes; the grant table is owned and copied in because an empty table is
/// the common case and its default is meaningful.
pub struct Gate<'a> {
    registry: &'a dyn ParticipantRegistry,
    attestation: &'a dyn AttestationSource,
    rules: &'a ResolutionRules,
    commissions: Option<&'a dyn CommissionTable>,
    confirmer: Option<&'a dyn Confirmer>,
    confidence_floor: f32,
    grants: GrantRules,
}

impl<'a> Gate<'a> {
    /// A gate over a registry, an attestation source and an identity table, with no commissions, no
    /// confirmer, and a grant table that requires every procedure by its own name.
    #[must_use]
    pub fn new(
        registry: &'a dyn ParticipantRegistry,
        attestation: &'a dyn AttestationSource,
        rules: &'a ResolutionRules,
    ) -> Self {
        Self {
            registry,
            attestation,
            rules,
            commissions: None,
            confirmer: None,
            confidence_floor: 0.0,
            grants: GrantRules::default(),
        }
    }

    /// The same gate consulting this commission table.
    #[must_use]
    pub fn with_commissions(mut self, commissions: &'a dyn CommissionTable) -> Self {
        self.commissions = Some(commissions);
        self
    }

    /// The same gate consulting this confirmer.
    #[must_use]
    pub fn with_confirmer(mut self, confirmer: &'a dyn Confirmer) -> Self {
        self.confirmer = Some(confirmer);
        self
    }

    /// The same gate with this confidence floor.
    ///
    /// The floor qualifies a confirmation and nothing else. Setting it to `1.0` does not make the gate
    /// stricter about authority; it makes the gate as strict as the source about which judgements count as
    /// confirmations.
    #[must_use]
    pub fn with_confidence_floor(mut self, floor: f32) -> Self {
        self.confidence_floor = floor;
        self
    }

    /// The same gate with this grant table, replacing the default.
    #[must_use]
    pub fn with_grant_rules(mut self, grants: GrantRules) -> Self {
        self.grants = grants;
        self
    }

    /// The grant keyword this gate would require of `procedure`.
    ///
    /// Exposed because an operator debugging a refusal usually needs exactly this string and nothing else.
    #[must_use]
    pub fn required_grant<'s>(&'s self, procedure: &'s str) -> &'s str {
        self.grants.required(procedure)
    }

    /// Decide the request.
    ///
    /// Returns the [`Verdict`] only when the deterministic rule authorises, and a [`Refusal`] otherwise. See
    /// the module docs for the sequence and why it is that sequence.
    pub fn check(&self, request: &Request) -> Result<Verdict, Refusal> {
        // 1. The identifiers. A caller that sends nothing is a caller with a bug, and a lookup on the
        // empty string would otherwise be answered by whatever the registry happens to file there.
        let producer = trimmed(&request.producer);
        if producer.is_empty() {
            return Err(Refusal::EmptyParticipant);
        }
        let procedure = trimmed(&request.procedure);
        if procedure.is_empty() {
            return Err(Refusal::EmptyProcedure);
        }

        // 2. The record. Unknown is a refusal, not an empty record: an empty record would then fail the
        // grant check, and "never registered" would be reported as "registered without grants".
        let participant =
            self.registry
                .participant(producer)
                .ok_or_else(|| Refusal::UnknownParticipant {
                    participant: producer.to_owned(),
                })?;

        // 3. The status. Only the active one authorises; every other status, named or not, is inactive.
        if !participant.standing.is_active() {
            return Err(Refusal::InactiveParticipant {
                participant: participant.id.clone(),
                standing: participant.standing,
            });
        }

        // 4. The grant. Missing and insufficient are separate refusals so the operator knows whether to
        // write a grant or to widen one.
        let required = self.grants.required(procedure).to_owned();
        let grant = covering(&participant.grants, &required).ok_or_else(|| {
            if participant
                .grants
                .iter()
                .all(|held| trimmed(held).is_empty())
            {
                Refusal::MissingGrant {
                    participant: participant.id.clone(),
                    procedure: procedure.to_owned(),
                    required: required.clone(),
                }
            } else {
                Refusal::InsufficientGrant {
                    participant: participant.id.clone(),
                    required: required.clone(),
                    held: participant.grants.clone(),
                }
            }
        })?;

        // 5. The host, and the actor it resolves to. An outage here is a refusal to decide, and an actor
        // nobody can name is a request nobody can attribute.
        let signals = self.attestation.attest()?;
        let actor = self.rules.resolve(procedure, &signals)?;

        // 6. The confirmation, recorded and never consulted.
        let confirmation = match self
            .commissions
            .and_then(|commissions| commissions.commission_for(producer, procedure, request.now))
        {
            Some(commission) => Confirmation::Commission {
                id: commission.id.clone(),
            },
            None => match self
                .confirmer
                .and_then(|confirmer| confirmer.confirm(procedure, producer))
            {
                Some(judgement) => Confirmation::Judged {
                    choice: judgement.choice,
                    confidence: judgement.confidence,
                    confirmed: judgement.confirms(self.confidence_floor),
                },
                None => Confirmation::Absent,
            },
        };

        Ok(Verdict {
            participant: participant.id.clone(),
            procedure: procedure.to_owned(),
            required_grant: required,
            grant: grant.to_owned(),
            actor,
            confirmation,
        })
    }
}
