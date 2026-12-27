//! The projection: a profile, a deployment, and every record the crate shapes.
//!
//! [`Projector`] holds the two pieces of naming data a record needs and builds subjects, receipts
//! and activities from what the caller measured. It reads no clock, mints no identifier, loads no
//! schema and publishes nothing: the instant, the identifier and the token inside a generated
//! reference are all the caller's (see [Seams](crate#seams)).
//!
//! # Attaching a receipt is validate-then-append (gotcha 1)
//!
//! The reference appends the receipt to the subject's list and validates afterwards
//! (`receipts.py` lines 147-148). A receipt the contract refuses therefore stays in the list: the
//! subject is left invalid, and *every later attach* is refused too, because the invalid receipt is
//! still there. [`Projector::attach`] checks the receipt, then checks the subject with the receipt
//! as its last element, and only then builds the new subject -- and it borrows the caller's
//! subject, so there is nothing to roll back.

use crate::activity::{Activity, ActivityObject, ActivitySpec, ActivityType, Annotation, Context};
use crate::id;
use crate::profile::{Deployment, Profile};
use crate::receipt::{Outcome, Receipt};
use crate::refusal::{Code, Refusal};
use crate::subject::{Authority, DesiredState, ObservedState, Subject, SubjectSpec};
use crate::value::Value;

/// Shapes the records of a plan/apply cycle.
#[derive(Debug, Clone)]
pub struct Projector {
    profile: Profile,
    deployment: Deployment,
}

impl Projector {
    /// A projector over a naming profile and a deployment.
    ///
    /// # Errors
    ///
    /// [`Code::NamingIncomplete`] or [`Code::NamingNotShaped`] when a name the records are built
    /// from is missing or could not produce a valid record. The neutral profile and any deployment
    /// with three non-empty facts pass.
    pub fn new(profile: Profile, deployment: Deployment) -> Result<Self, Refusal> {
        profile.check()?;
        deployment.check()?;
        Ok(Self {
            profile,
            deployment,
        })
    }

    /// The naming profile in force.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// The deployment in force.
    #[must_use]
    pub fn deployment(&self) -> &Deployment {
        &self.deployment
    }

    /// The actor IRI the profile publishes under.
    #[must_use]
    pub fn actor(&self) -> String {
        self.profile.actor()
    }

    /// The source reference an observation cites.
    #[must_use]
    pub fn source_ref(&self) -> String {
        self.profile.source_ref(&self.deployment.source)
    }

    /// The identifier of a subject of `kind` named `name`.
    ///
    /// The name goes in verbatim: no escaping, because the contract's name class admits no `~` and
    /// every escape would be refused by the very pattern it is meant to satisfy (gotcha 2, see
    /// [`crate::id`]).
    ///
    /// # Errors
    ///
    /// [`Code::KindNotRepresentable`] when the kind is not a `[a-z0-9-]+` segment, and
    /// [`Code::NameNotRepresentable`] when the name holds a character the identifier's name class
    /// does not admit -- a space, a tilde, a colon, or anything outside ASCII.
    pub fn subject_id(&self, kind: &str, name: &str) -> Result<String, Refusal> {
        if !id::is_segment(kind) {
            return Err(Refusal::new(
                Code::KindNotRepresentable,
                format!("kind {kind:?} must match [a-z0-9-]+ to appear in an identifier"),
            ));
        }
        if !id::is_name(name) {
            return Err(Refusal::new(Code::NameNotRepresentable, name_detail(name)));
        }
        Ok(id::render(&self.profile, kind, name))
    }

    /// The authority block for a holder and a scope.
    ///
    /// An absent or empty holder defaults to the deployment's realm, and an absent scope to the
    /// profile's default scope. An **explicit empty scope stays empty**: it permits nothing, which
    /// is what an empty list says. The reference's `scope or [...]` widens it to all three
    /// operations (`receipts.py` line 82), so a caller that meant "nothing" gets "everything"
    /// (gotcha 5).
    #[must_use]
    pub fn authority(&self, holder: Option<&str>, scope: Option<Vec<String>>) -> Authority {
        let holder = match holder {
            Some(holder) if !holder.is_empty() => holder.to_owned(),
            _ => self.profile.holder_for(&self.deployment.realm),
        };
        Authority {
            holder,
            grant: self.profile.grant_for(&self.deployment.mount_point),
            scope: scope.unwrap_or_else(|| self.profile.default_scope.clone()),
            revocable: true,
        }
    }

    /// A config subject, checked against its contract.
    ///
    /// The payloads are copied into the subject, so a caller that keeps editing the object it
    /// supplied cannot change a record that has already been built (gotcha 6).
    ///
    /// # Errors
    ///
    /// Any refusal [`crate::Projector::subject_id`] makes, plus
    /// [`Code::ContractViolation`] naming the field when a payload is not an object or the
    /// observation's instant is not an RFC 3339 instant.
    pub fn config_subject(&self, spec: &SubjectSpec) -> Result<Subject, Refusal> {
        let id = self.subject_id(&spec.kind, &spec.name)?;
        let observed = spec.observed.as_ref().map(|observation| ObservedState {
            schema_ref: self.profile.dialect_ref.clone(),
            payload: observation.payload.clone(),
            observed_at: observation.observed_at.clone(),
            source_ref: self.source_ref(),
        });
        let subject = Subject {
            id,
            platform: self.profile.platform_for(&spec.kind).to_owned(),
            kind: spec.kind.clone(),
            desired: DesiredState {
                schema_ref: self.profile.dialect_ref.clone(),
                payload: spec.desired_payload.clone(),
            },
            observed,
            authority: self.authority(spec.holder.as_deref(), spec.scope.clone()),
            receipts: Vec::new(),
        };
        subject.check(&self.profile)?;
        Ok(subject)
    }

    /// The receipt for one outcome, checked against its contract.
    ///
    /// The instant, the actor and the reference are the caller's: the crate has no clock and mints
    /// no identifier (gotcha 4). A caller with no activity yet can mint a reference with
    /// [`Profile::receipt_ref`].
    ///
    /// # Errors
    ///
    /// [`Code::ContractViolation`] when the instant is not an RFC 3339 instant, the actor is empty,
    /// or the reference is not an absolute URI (gotcha 7).
    pub fn receipt(
        &self,
        outcome: &Outcome,
        at: &str,
        actor: &str,
        activity_ref: &str,
    ) -> Result<Receipt, Refusal> {
        let receipt = Receipt {
            at: at.to_owned(),
            actor: actor.to_owned(),
            action: outcome.action(),
            activity_ref: activity_ref.to_owned(),
            result: Some(outcome.summary()),
        };
        receipt.check()?;
        Ok(receipt)
    }

    /// The subject with a receipt attached, or the subject untouched.
    ///
    /// The earlier receipts are copied in order and the new one goes last; nothing is rewritten or
    /// dropped. A receipt the contract refuses, or that would make the subject invalid, leaves the
    /// caller's subject exactly as it was, and the returned subject is a new value.
    pub fn attach(&self, subject: &Subject, receipt: &Receipt) -> Result<Subject, Refusal> {
        receipt.check()?;
        subject.check_with(&self.profile, receipt)?;
        let mut receipts = subject.receipts.clone();
        receipts.push(receipt.clone());
        Ok(Subject {
            receipts,
            ..subject.clone()
        })
    }

    /// A dry-run plan as an `Offer`.
    ///
    /// # Errors
    ///
    /// [`Code::ContractViolation`] when the activity does not satisfy its contract: an identifier
    /// or an actor that is not an absolute URI, an instant that is not RFC 3339, a plan that is not
    /// an object.
    pub fn offer(&self, spec: &ActivitySpec, plan: Value) -> Result<Activity, Refusal> {
        let object = ActivityObject::Plan {
            subject: spec.subject_ref.clone(),
            plan,
        };
        let summary = format!("Offer plan for {}", spec.subject_ref);
        self.build(spec, ActivityType::Offer, object, summary)
    }

    /// An applied outcome as an `Accept`.
    ///
    /// # Errors
    ///
    /// As [`Projector::offer`], with a receipt that is not an object instead of a plan.
    pub fn accept(&self, spec: &ActivitySpec, receipt: Value) -> Result<Activity, Refusal> {
        let object = ActivityObject::Receipt {
            subject: spec.subject_ref.clone(),
            receipt,
        };
        let summary = format!("Apply receipt for {}", spec.subject_ref);
        self.build(spec, ActivityType::Accept, object, summary)
    }

    /// A failed apply as a `Reject`.
    ///
    /// A failure is never silence: the error travels with the rejection, and an empty error is
    /// refused rather than published as a rejection nobody can act on.
    ///
    /// # Errors
    ///
    /// As [`Projector::offer`], with an empty error instead of a plan.
    pub fn reject(&self, spec: &ActivitySpec, error: &str) -> Result<Activity, Refusal> {
        let object = ActivityObject::Failure {
            subject: spec.subject_ref.clone(),
            error: error.to_owned(),
        };
        let summary = format!("Apply failed for {}: {error}", spec.subject_ref);
        self.build(spec, ActivityType::Reject, object, summary)
    }

    /// The activity an apply outcome must produce: an `Accept` carrying the receipt for a success,
    /// a `Reject` carrying the error for a failure.
    ///
    /// # Errors
    ///
    /// [`Code::DryRunIsNotAnApply`] for a dry run, which the plan's `Offer` carries instead;
    /// [`Code::ReceiptMissing`] for a success with no receipt to carry;
    /// [`Code::FailureWithoutError`] for a failure with no error message. Each of the three is a
    /// way an apply could otherwise end in silence.
    pub fn apply_outcome(
        &self,
        outcome: &Outcome,
        spec: &ActivitySpec,
        receipt: Option<Value>,
    ) -> Result<Activity, Refusal> {
        if outcome.dry_run {
            return Err(Refusal::new(
                Code::DryRunIsNotAnApply,
                "a dry run is a plan, and a plan is carried by an offer; the apply pass is the only pass an apply activity reports",
            ));
        }
        if outcome.success {
            let Some(receipt) = receipt else {
                return Err(Refusal::new(
                    Code::ReceiptMissing,
                    "a successful apply is carried by the receipt it produced",
                ));
            };
            return self.accept(spec, receipt);
        }
        match &outcome.failure {
            Some(failure) if !failure.message.is_empty() => self.reject(spec, &failure.message),
            _ => Err(Refusal::new(
                Code::FailureWithoutError,
                "a failed apply is carried by a rejection, and a rejection needs the error that failed",
            )),
        }
    }

    /// The activity envelope common to all three shapes.
    fn build(
        &self,
        spec: &ActivitySpec,
        activity_type: ActivityType,
        object: ActivityObject,
        default_summary: String,
    ) -> Result<Activity, Refusal> {
        let object = match spec.object_ref.as_deref() {
            Some(reference) if !reference.is_empty() => {
                ActivityObject::Reference(reference.to_owned())
            }
            _ => object,
        };
        let actor = spec.actor.clone().unwrap_or_else(|| self.profile.actor());
        let to = spec
            .target
            .as_ref()
            .filter(|target| !target.is_empty())
            .map(|target| vec![target.clone()]);
        let summary = spec.summary.clone().unwrap_or(default_summary);
        let activity = Activity {
            id: spec.id.clone(),
            activity_type,
            actor,
            object,
            published: spec.published.clone(),
            to,
            context: Context::new(&self.profile.context_key, &self.profile.context_iri),
            annotation: Some(Annotation::new(
                &format!("{}:result", self.profile.context_key),
                &summary,
            )),
        };
        activity.check()?;
        Ok(activity)
    }
}

/// Why a name cannot appear in an identifier, in the words a caller needs to fix it.
fn name_detail(name: &str) -> String {
    match name.chars().find(|character| !id::name_allows(*character)) {
        Some('~') => format!(
            "name {name:?} contains '~': pointer escaping would write '~0', and the identifier's name class [A-Za-z0-9._/-] admits no '~', so the name is refused instead of being escaped into an identifier the contract rejects"
        ),
        Some(offending) => format!(
            "name {name:?} contains {offending:?}, which the identifier's name class [A-Za-z0-9._/-] does not admit"
        ),
        None => "a name may not be empty".to_owned(),
    }
}
