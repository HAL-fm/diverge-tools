//! What a participant did: the event that attributes circumstance, evidence and criteria to it.
//!
//! Ported from `schemas/participation-event.schema.json`. The record holds the circumstance - the
//! event's type, the instant, the placement it happened in, the role it was performed in, the step it
//! answers, and how it ended - and it attributes that circumstance to a participant **by reference**.
//! Nothing here describes a participant's identity: that is the participant record's job, and an event
//! that started carrying identity fields would be a second, weaker copy of it.
//!
//! # What is enforced here, and what is left to the ledger
//!
//! Two layers, on purpose:
//!
//! * [`ParticipationEvent::validate`] checks the **shape**. Every required field is present and
//!   non-empty, every timestamp is RFC 3339, every reference is an identifier the naming profile
//!   classifies as the role it is used in, evidence is a content address, a criterion carries its
//!   version, and no list repeats a member. None of that needs a store.
//! * [`crate::Ledger::append_event`] checks **referential integrity**: the participant exists, the
//!   reviewers exist, the related events exist. That needs the store, and a `build`-then-`append`
//!   split is what lets a producer validate an event it has not been allowed to record yet.
//!
//! # The two vocabularies that are deliberately not enums
//!
//! `event_type` and `outcome` are free text with a minimum length, exactly as in the source. What
//! kinds of participation there are is observed rather than decreed, and freezing the list in this
//! crate would invent policy at the wrong level. What the crate insists on is that both are present:
//! an event whose outcome nobody wrote down is an event nobody can account for.
//!
//! # The identifier carries no date
//!
//! The event's identifier is opaque. `occurred_at` is a field, so an identifier that encoded the
//! instant would duplicate data that can disagree with the record, and reissuing an event would
//! change what its identifier means.

use std::collections::BTreeSet;

use crate::{
    EVENT_ROLE, Error, PARTICIPANT_ROLE, PLACEMENT_ROLE, ROLE_ROLE, Rules, STEP_ROLE, SUBJECT_ROLE,
    require, time, unique,
};

/// The credential handle a producing participant presented when it built the record.
///
/// A handle, never a secret value. The accessor is the identifier a secret manager answers to, and
/// the policy list is what that handle was allowed to do; both are opaque to this crate, which checks
/// only that they are ASCII tokens and that a timestamp is a timestamp. A secret in this field would
/// be a secret written into a record that other records cite, and this crate has no way to tell one
/// from the other, so the field is documented as a handle and named as one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Producer {
    /// Who constructed the record.
    pub participant: String,
    /// The accessor handle of the credential presented, never the credential.
    pub accessor: Option<String>,
    /// The policies the handle carried.
    pub policies: Vec<String>,
    /// How long the handle was issued for, in seconds. Negative is refused.
    pub creation_ttl: Option<i64>,
    /// When the handle was bound, as RFC 3339.
    pub bound_at: Option<String>,
    /// A note for whoever reads this next.
    pub note: Option<String>,
}

impl Producer {
    /// A producer bound to a participant.
    #[must_use]
    pub fn new(participant: impl Into<String>) -> Self {
        Self {
            participant: participant.into(),
            accessor: None,
            policies: Vec::new(),
            creation_ttl: None,
            bound_at: None,
            note: None,
        }
    }

    /// Record the accessor handle of the credential presented.
    #[must_use]
    pub fn with_accessor(mut self, accessor: impl Into<String>) -> Self {
        self.accessor = Some(accessor.into());
        self
    }

    /// Record a policy the handle carried.
    #[must_use]
    pub fn with_policy(mut self, policy: impl Into<String>) -> Self {
        self.policies.push(policy.into());
        self
    }

    /// Record the handle's issued lifetime.
    #[must_use]
    pub fn with_creation_ttl(mut self, seconds: i64) -> Self {
        self.creation_ttl = Some(seconds);
        self
    }

    /// Record when the handle was bound.
    #[must_use]
    pub fn bound_at(mut self, at: impl Into<String>) -> Self {
        self.bound_at = Some(at.into());
        self
    }

    /// Attach a note.
    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Check the binding.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`], [`Error::InvalidIdentifier`], [`Error::SchemaViolation`],
    /// [`Error::InvalidTimestamp`] or [`Error::UndeclaredRole`].
    pub fn validate(&self, rules: &Rules) -> Result<(), Error> {
        require("producer.participant", &self.participant)?;
        rules.check(PARTICIPANT_ROLE, &self.participant)?;
        if let Some(accessor) = &self.accessor {
            require("producer.accessor", accessor)?;
            if !is_handle(accessor) {
                return Err(Error::SchemaViolation(format!(
                    "producer.accessor {accessor:?} is not an ASCII handle; a credential handle is \
                     an identifier a secret manager mints, not a value"
                )));
            }
        }
        for policy in &self.policies {
            require("producer.policies", policy)?;
            if !is_handle(policy) {
                return Err(Error::SchemaViolation(format!(
                    "producer.policies holds {policy:?}, which is not an ASCII handle"
                )));
            }
        }
        unique("producer.policies", &self.policies)?;
        if let Some(ttl) = self.creation_ttl
            && ttl < 0
        {
            return Err(Error::SchemaViolation(format!(
                "producer.creation_ttl {ttl} is negative; a lifetime that has already expired is \
                 not a binding"
            )));
        }
        if let Some(at) = &self.bound_at {
            require("producer.bound_at", at)?;
            time::check("producer.bound_at", at)?;
        }
        Ok(())
    }
}

/// What was done, by whom and when, pointing at the evidence.
///
/// A receipt is the short form an auditor reads: the instant, the actor, the action and, when there is
/// one, the content address of the longer record. It is not a second attestation - the evidence is
/// still the artifact - and the actor is a participant identifier for the same reason every other
/// actor is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// When the action happened, as RFC 3339.
    pub at: String,
    /// Who acted, by canonical participant identifier.
    pub actor: String,
    /// What was done.
    pub action: String,
    /// The content address of the longer record, when there is one.
    pub activity_ref: Option<String>,
}

impl Receipt {
    /// A receipt.
    #[must_use]
    pub fn new(at: impl Into<String>, actor: impl Into<String>, action: impl Into<String>) -> Self {
        Self {
            at: at.into(),
            actor: actor.into(),
            action: action.into(),
            activity_ref: None,
        }
    }

    /// Point the receipt at the longer record.
    #[must_use]
    pub fn with_activity_ref(mut self, reference: impl Into<String>) -> Self {
        self.activity_ref = Some(reference.into());
        self
    }

    /// Check the receipt.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`], [`Error::InvalidTimestamp`] or [`Error::InvalidIdentifier`].
    pub fn validate(&self, rules: &Rules) -> Result<(), Error> {
        require("receipt.at", &self.at)?;
        time::check("receipt.at", &self.at)?;
        require("receipt.actor", &self.actor)?;
        rules.check(PARTICIPANT_ROLE, &self.actor)?;
        require("receipt.action", &self.action)?;
        if let Some(reference) = &self.activity_ref {
            require("receipt.activity_ref", reference)?;
            if !is_handle(reference) {
                return Err(Error::SchemaViolation(format!(
                    "receipt.activity_ref {reference:?} is not an ASCII token"
                )));
            }
        }
        Ok(())
    }
}

/// One participation event: what happened, in what circumstance, with what evidence.
///
/// # Building
///
/// [`ParticipationEvent::new`] mints the identifier from a slug through [`Rules::mint`];
/// [`ParticipationEvent::with_id`] adopts one minted elsewhere. Both validate what they built. The
/// `with_*` methods add fields without re-validating, and [`ParticipationEvent::validate`] is the gate
/// that [`crate::Ledger::append_event`] runs before the event is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParticipationEvent {
    /// The contract tag this record was written against.
    pub schema: String,
    /// The event's identifier. Opaque: it carries no date.
    pub id: String,
    /// The participant this event is attributed to, by canonical identifier.
    pub participant: String,
    /// What kind of participation this was.
    pub event_type: String,
    /// When it happened, as RFC 3339.
    pub occurred_at: String,
    /// Where it happened, as a placement.
    pub placement: String,
    /// How it ended.
    pub outcome: String,
    /// The role it was performed in, as a role record.
    pub role: Option<String>,
    /// The step this event answers.
    pub step: Option<String>,
    /// Who asked for it.
    pub requester: Option<String>,
    /// Who reviewed it.
    pub reviewers: Vec<String>,
    /// What happened, in prose.
    pub description: Option<String>,
    /// What is not known about this event. An empty list is a claim of completeness, which is why it
    /// is a field rather than an absence.
    pub uncertainty: Vec<String>,
    /// Evidence, by content address.
    pub evidence: Vec<String>,
    /// The standards this event was judged against, version-exact.
    pub criteria: Vec<String>,
    /// Other events this one relates to.
    pub related: Vec<String>,
    /// The subjects this event advances, as subject identifiers.
    pub aims: Vec<String>,
    /// The producer and the credential handle it presented.
    pub producer: Option<Producer>,
    /// The short form an auditor reads.
    pub receipt: Option<Receipt>,
}

impl ParticipationEvent {
    /// An event whose identifier is minted from a slug.
    ///
    /// # Errors
    ///
    /// Whatever [`Rules::mint`] refuses, or whatever [`ParticipationEvent::validate`] refuses about
    /// the rest of the record.
    pub fn new(
        rules: &Rules,
        slug: &str,
        participant: impl Into<String>,
        event_type: impl Into<String>,
        occurred_at: impl Into<String>,
        placement: impl Into<String>,
        outcome: impl Into<String>,
    ) -> Result<Self, Error> {
        let id = rules.mint(EVENT_ROLE, slug)?;
        Self::assemble(
            rules,
            id,
            participant,
            event_type,
            occurred_at,
            placement,
            outcome,
        )
    }

    /// An event whose identifier already exists.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidIdentifier`] when the identifier is not an event identifier under this
    /// deployment's profile, or whatever [`ParticipationEvent::validate`] refuses.
    pub fn with_id(
        rules: &Rules,
        id: impl Into<String>,
        participant: impl Into<String>,
        event_type: impl Into<String>,
        occurred_at: impl Into<String>,
        placement: impl Into<String>,
        outcome: impl Into<String>,
    ) -> Result<Self, Error> {
        let id = id.into();
        rules.check(EVENT_ROLE, &id)?;
        Self::assemble(
            rules,
            id,
            participant,
            event_type,
            occurred_at,
            placement,
            outcome,
        )
    }

    fn assemble(
        rules: &Rules,
        id: String,
        participant: impl Into<String>,
        event_type: impl Into<String>,
        occurred_at: impl Into<String>,
        placement: impl Into<String>,
        outcome: impl Into<String>,
    ) -> Result<Self, Error> {
        let event = Self {
            schema: rules.contract().event_schema.clone(),
            id,
            participant: participant.into(),
            event_type: event_type.into(),
            occurred_at: occurred_at.into(),
            placement: placement.into(),
            outcome: outcome.into(),
            role: None,
            step: None,
            requester: None,
            reviewers: Vec::new(),
            description: None,
            uncertainty: Vec::new(),
            evidence: Vec::new(),
            criteria: Vec::new(),
            related: Vec::new(),
            aims: Vec::new(),
            producer: None,
            receipt: None,
        };
        event.validate(rules)?;
        Ok(event)
    }

    /// The role the event was performed in.
    #[must_use]
    pub fn with_role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    /// The step the event answers.
    #[must_use]
    pub fn with_step(mut self, step: impl Into<String>) -> Self {
        self.step = Some(step.into());
        self
    }

    /// Who asked for it.
    #[must_use]
    pub fn with_requester(mut self, requester: impl Into<String>) -> Self {
        self.requester = Some(requester.into());
        self
    }

    /// Add a reviewer.
    #[must_use]
    pub fn with_reviewer(mut self, reviewer: impl Into<String>) -> Self {
        self.reviewers.push(reviewer.into());
        self
    }

    /// Record what happened, in prose.
    #[must_use]
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Add something that is not known about the event.
    #[must_use]
    pub fn with_uncertainty(mut self, uncertainty: impl Into<String>) -> Self {
        self.uncertainty.push(uncertainty.into());
        self
    }

    /// Add evidence, by content address.
    #[must_use]
    pub fn with_evidence(mut self, reference: impl Into<String>) -> Self {
        self.evidence.push(reference.into());
        self
    }

    /// Add a criterion the event was judged against.
    #[must_use]
    pub fn with_criterion(mut self, criterion: impl Into<String>) -> Self {
        self.criteria.push(criterion.into());
        self
    }

    /// Add a related event.
    #[must_use]
    pub fn with_related(mut self, event: impl Into<String>) -> Self {
        self.related.push(event.into());
        self
    }

    /// Add a subject the event advances.
    #[must_use]
    pub fn with_aim(mut self, subject: impl Into<String>) -> Self {
        self.aims.push(subject.into());
        self
    }

    /// Record the producer binding.
    #[must_use]
    pub fn with_producer(mut self, producer: Producer) -> Self {
        self.producer = Some(producer);
        self
    }

    /// Record the receipt.
    #[must_use]
    pub fn with_receipt(mut self, receipt: Receipt) -> Self {
        self.receipt = Some(receipt);
        self
    }

    /// Check the whole record.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`], [`Error::SchemaViolation`], [`Error::InvalidTimestamp`],
    /// [`Error::InvalidIdentifier`], [`Error::InvalidEvidence`], [`Error::InvalidCriterion`] or
    /// [`Error::UndeclaredRole`].
    pub fn validate(&self, rules: &Rules) -> Result<(), Error> {
        // ported: schemas/participation-event.schema.json
        // required: schema, id, participant, event_type, occurred_at, placement, outcome
        require("schema", &self.schema)?;
        if self.schema != rules.contract().event_schema {
            return Err(Error::SchemaViolation(format!(
                "the event was written against {:?}, and this deployment records {:?}",
                self.schema,
                rules.contract().event_schema
            )));
        }
        require("id", &self.id)?;
        rules.check(EVENT_ROLE, &self.id)?;
        require("participant", &self.participant)?;
        // gotcha: a bare slug here is the reference's own named defect. A participant is cited by
        // identifier or not at all.
        rules.check(PARTICIPANT_ROLE, &self.participant)?;
        require("event_type", &self.event_type)?;
        require("occurred_at", &self.occurred_at)?;
        time::check("occurred_at", &self.occurred_at)?;
        require("placement", &self.placement)?;
        rules.check(PLACEMENT_ROLE, &self.placement)?;
        require("outcome", &self.outcome)?;
        optional_role(rules, ROLE_ROLE, "role", &self.role)?;
        optional_role(rules, STEP_ROLE, "step", &self.step)?;
        optional_role(rules, PARTICIPANT_ROLE, "requester", &self.requester)?;
        for reviewer in &self.reviewers {
            require("reviewers", reviewer)?;
            rules.check(PARTICIPANT_ROLE, reviewer)?;
        }
        unique("reviewers", &self.reviewers)?;
        for reference in &self.evidence {
            require("evidence", reference)?;
            rules.evidence(reference)?;
        }
        unique("evidence", &self.evidence)?;
        for criterion in &self.criteria {
            require("criteria", criterion)?;
            rules.criterion(criterion)?;
        }
        unique("criteria", &self.criteria)?;
        let mut related: BTreeSet<&str> = BTreeSet::new();
        for event in &self.related {
            require("related", event)?;
            rules.check(EVENT_ROLE, event)?;
            if event == &self.id {
                return Err(Error::SchemaViolation(format!(
                    "related lists the event itself ({event}); an event cannot be its own context"
                )));
            }
            if !related.insert(event.as_str()) {
                return Err(Error::SchemaViolation(format!(
                    "related lists {event:?} more than once"
                )));
            }
        }
        for aim in &self.aims {
            require("aims", aim)?;
            rules.check(SUBJECT_ROLE, aim)?;
        }
        unique("aims", &self.aims)?;
        for statement in &self.uncertainty {
            require("uncertainty", statement)?;
        }
        if let Some(producer) = &self.producer {
            producer.validate(rules)?;
        }
        if let Some(receipt) = &self.receipt {
            receipt.validate(rules)?;
        }
        Ok(())
    }
}

/// Check an optional reference: absent is fine, present-and-empty is not.
fn optional_role(
    rules: &Rules,
    role: &'static str,
    field: &'static str,
    value: &Option<String>,
) -> Result<(), Error> {
    if let Some(token) = value {
        require(field, token)?;
        rules.check(role, token)?;
    }
    Ok(())
}

/// Whether a string is an ASCII token, for handles and references that are not identifiers.
fn is_handle(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) && text.len() <= 512
}
