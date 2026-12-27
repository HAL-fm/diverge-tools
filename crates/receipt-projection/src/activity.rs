//! The activity that carries one record to the bus: the only wrapper the contract permits across a
//! boundary.
//!
//! An activity is an ActivityStreams 2.0 envelope around a contract instance or a reference to one
//! (`activity.schema.json` lines 7-50): `@context` is the ActivityStreams IRI and then the
//! deployment's extension, `type` is one of nine values, `object` is the instance or its IRI, and
//! `published` is when the caller says it went out.
//!
//! The reference builds all three shapes the crate produces -- a plan as `Offer`, an applied
//! receipt as `Accept`, a failed apply as `Reject` (`activities.py` lines 116-169) -- and appends
//! each to its own `emitted` list. Here nothing is recorded: an activity is returned, and
//! publishing stays with the caller.
//!
//! # Every apply outcome is carried
//!
//! A successful apply is an `Accept`, a failed apply is a `Reject` that carries the error, and a
//! dry run is an `Offer` rather than an apply. [`crate::Projector::apply_outcome`] is that rule in
//! one place, so an apply cannot end in silence.

use std::fmt;

use crate::receipt::refuse_if;
use crate::refusal::{Path, Refusal, Violation};
use crate::time;
use crate::uri;
use crate::value::{Map, Value, map};

/// The ActivityStreams 2.0 context IRI, which the contract fixes as the first context entry
/// (`activity.schema.json` line 13).
pub const ACTIVITY_STREAMS: &str = "https://www.w3.org/ns/activitystreams";

/// The contract's `type` vocabulary.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ActivityType {
    /// Carries new state.
    Create,
    /// Carries changed state.
    Update,
    /// Carries removed state.
    Delete,
    /// Carries a revocation.
    Undo,
    /// Carries a plan: a proposal that changes nothing.
    Offer,
    /// Carries an accepted outcome.
    Accept,
    /// Carries a refused outcome.
    Reject,
    /// Carries a migration between platforms.
    Move,
    /// Surfaces drift or harm for attention.
    Flag,
    /// A value outside the contract's nine, carried so a record can be checked and refused rather
    /// than dropped.
    Other(String),
}

impl ActivityType {
    /// The contract's spelling.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            ActivityType::Create => "Create",
            ActivityType::Update => "Update",
            ActivityType::Delete => "Delete",
            ActivityType::Undo => "Undo",
            ActivityType::Offer => "Offer",
            ActivityType::Accept => "Accept",
            ActivityType::Reject => "Reject",
            ActivityType::Move => "Move",
            ActivityType::Flag => "Flag",
            ActivityType::Other(text) => text,
        }
    }

    /// Whether the contract lists this type.
    #[must_use]
    pub fn is_known(&self) -> bool {
        !matches!(self, ActivityType::Other(_))
    }
}

impl fmt::Display for ActivityType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// What an activity carries (`activity.schema.json` lines 29-41): an instance, or its IRI.
///
/// The instance's `type` follows from the variant, so an inline object can never travel without
/// one of the contract's three names: a plan is a `DriftReport`, an outcome is a
/// `ReconciliationReceipt`.
#[derive(Debug, Clone, PartialEq)]
pub enum ActivityObject {
    /// A dry-run plan: the subject, and what the plan would change.
    Plan {
        /// The subject the plan is for, as a reference.
        subject: String,
        /// The plan's payload.
        plan: Value,
    },
    /// An applied outcome: the subject, and the receipt that records it.
    Receipt {
        /// The subject the outcome is for, as a reference.
        subject: String,
        /// The receipt, inline.
        receipt: Value,
    },
    /// A failed apply: the subject, and what went wrong.
    Failure {
        /// The subject the failure is for, as a reference.
        subject: String,
        /// What went wrong.
        error: String,
    },
    /// A reference to an instance on the bus, which the contract prefers over travelling inline.
    Reference(String),
}

impl ActivityObject {
    /// The object as a JSON value.
    #[must_use]
    pub fn to_value(&self) -> Value {
        match self {
            ActivityObject::Plan { subject, plan } => Value::Object(map([
                ("type", Value::from("DriftReport")),
                ("subject", Value::from(subject.as_str())),
                ("plan", plan.clone()),
            ])),
            ActivityObject::Receipt { subject, receipt } => Value::Object(map([
                ("type", Value::from("ReconciliationReceipt")),
                ("subject", Value::from(subject.as_str())),
                ("receipt", receipt.clone()),
            ])),
            ActivityObject::Failure { subject, error } => Value::Object(map([
                ("type", Value::from("ReconciliationReceipt")),
                ("subject", Value::from(subject.as_str())),
                ("error", Value::from(error.as_str())),
            ])),
            ActivityObject::Reference(reference) => Value::from(reference.as_str()),
        }
    }

    /// Every violation in the object, with paths rooted at `base`.
    fn collect_at(&self, base: Path, out: &mut Vec<Violation>) {
        let at = |key: &str| base.clone().with_key(key);
        let (subject, name) = match self {
            ActivityObject::Plan { subject, .. } => (subject, "DriftReport"),
            ActivityObject::Receipt { subject, .. } => (subject, "ReconciliationReceipt"),
            ActivityObject::Failure { subject, .. } => (subject, "ReconciliationReceipt"),
            ActivityObject::Reference(reference) => {
                if !uri::is_absolute(reference) {
                    out.push(Violation::new(
                        base,
                        format!("{reference:?} is not an absolute URI"),
                    ));
                }
                return;
            }
        };
        if subject.is_empty() {
            out.push(Violation::new(
                at("subject"),
                "is required and may not be empty",
            ));
        } else if !uri::is_absolute(subject) {
            out.push(Violation::new(
                at("subject"),
                format!("{subject:?} is not an absolute URI"),
            ));
        }
        match self {
            ActivityObject::Plan { plan, .. } => {
                if !plan.is_object() {
                    out.push(Violation::new(
                        at("plan"),
                        format!(
                            "{} is not an object; a {name} carries a plan object",
                            plan.type_name()
                        ),
                    ));
                }
            }
            ActivityObject::Receipt { receipt, .. } => {
                if !receipt.is_object() {
                    out.push(Violation::new(
                        at("receipt"),
                        format!(
                            "{} is not an object; a {name} carries a receipt object",
                            receipt.type_name()
                        ),
                    ));
                }
            }
            ActivityObject::Failure { error, .. } => {
                if error.is_empty() {
                    out.push(Violation::new(
                        at("error"),
                        "a failed apply carries the error that failed, never an empty one",
                    ));
                }
            }
            ActivityObject::Reference(_) => {}
        }
    }

    /// Whether this object is a plan.
    #[must_use]
    pub fn is_plan(&self) -> bool {
        matches!(self, ActivityObject::Plan { .. })
    }

    /// Whether this object is an applied outcome.
    #[must_use]
    pub fn is_receipt(&self) -> bool {
        matches!(self, ActivityObject::Receipt { .. })
    }

    /// Whether this object is a failure.
    #[must_use]
    pub fn is_failure(&self) -> bool {
        matches!(self, ActivityObject::Failure { .. })
    }
}

/// The deployment's context extension: the second `@context` entry (`activity.schema.json` lines
/// 14-15), which is where a deployment names its own prefix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// The prefix the extension defines.
    pub key: String,
    /// The IRI it defines the prefix as.
    pub iri: String,
}

impl Context {
    /// A context extension naming one prefix.
    #[must_use]
    pub fn new(key: &str, iri: &str) -> Self {
        Self {
            key: key.to_owned(),
            iri: iri.to_owned(),
        }
    }

    /// The entry as a one-key JSON object.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::Object(map([(self.key.as_str(), Value::from(self.iri.as_str()))]))
    }
}

/// A human-readable note beside the activity, under the deployment's own prefix.
///
/// The reference writes the summary this way (`activities.py` line 109), as an annotation the
/// activity schema does not constrain: the contract validates it only as an extra property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotation {
    /// The prefixed key, `<context key>:result`.
    pub key: String,
    /// The summary.
    pub value: String,
}

impl Annotation {
    /// An annotation under `key`.
    #[must_use]
    pub fn new(key: &str, value: &str) -> Self {
        Self {
            key: key.to_owned(),
            value: value.to_owned(),
        }
    }
}

/// An activity: one record, wrapped for the bus.
///
/// Plain data with public fields; [`Activity::check`] says whether the contract admits it.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    /// The activity's own IRI.
    pub id: String,
    /// What kind of activity it is.
    pub activity_type: ActivityType,
    /// The accountable actor's IRI.
    pub actor: String,
    /// What it carries.
    pub object: ActivityObject,
    /// When it went out: an RFC 3339 instant.
    pub published: String,
    /// Who it is addressed to, present only when a target was supplied.
    pub to: Option<Vec<String>>,
    /// The deployment's context extension.
    pub context: Context,
    /// The summary, when the caller or the default supplied one.
    pub annotation: Option<Annotation>,
}

impl Activity {
    /// Whether this activity may be published: every required field present and shaped as the
    /// contract asks (`activity.schema.json` lines 7-49), and the object paired with the type.
    pub fn check(&self) -> Result<(), Refusal> {
        let mut violations = Vec::new();
        let at = |key: &str| Path::root().with_key(key);
        if !uri::is_absolute(&self.id) {
            violations.push(Violation::new(
                at("id"),
                format!("{:?} is not an absolute URI", self.id),
            ));
        }
        if !self.activity_type.is_known() {
            violations.push(Violation::new(
                at("type"),
                format!(
                    "{:?} is not one of the contract's activity types",
                    self.activity_type.as_str()
                ),
            ));
        }
        if !uri::is_absolute(&self.actor) {
            violations.push(Violation::new(
                at("actor"),
                format!("{:?} is not an absolute URI", self.actor),
            ));
        }
        if !time::reads_as_instant(&self.published) {
            violations.push(Violation::new(
                at("published"),
                format!(
                    "{:?} is not an RFC 3339 instant such as 2026-01-02T03:04:05.678Z",
                    self.published
                ),
            ));
        }
        self.object.collect_at(at("object"), &mut violations);
        if let Some(targets) = &self.to {
            for (index, target) in targets.iter().enumerate() {
                if !uri::is_absolute(target) {
                    violations.push(Violation::new(
                        at("to").with_index(index),
                        format!("{target:?} is not an absolute URI"),
                    ));
                }
            }
        }
        if self.context.key.is_empty() {
            violations.push(Violation::new(
                at("@context").with_index(1),
                "the context extension needs a prefix",
            ));
        }
        if !uri::is_absolute(&self.context.iri) {
            violations.push(Violation::new(
                at("@context").with_index(1),
                format!("{:?} is not an absolute URI", self.context.iri),
            ));
        }
        if let Some(annotation) = &self.annotation {
            let expected = format!("{}:result", self.context.key);
            if annotation.key != expected {
                violations.push(Violation::new(
                    Path::root().with_key(&annotation.key),
                    format!("an activity's summary is annotated as {expected:?}"),
                ));
            }
            if annotation.value.is_empty() {
                violations.push(Violation::new(
                    Path::root().with_key(&annotation.key),
                    "a summary may not be empty",
                ));
            }
        }
        self.check_pairing(&mut violations);
        refuse_if(violations)
    }

    /// Whether the type and the object agree: an `Offer` carries a plan, an `Accept` a receipt, a
    /// `Reject` a failure (`activities.py` lines 116-169).
    ///
    /// The activity schema requires only an object `type`, so this is the crate's own rule: a
    /// rejection that carried a plan would satisfy the schema and say nothing.
    fn check_pairing(&self, out: &mut Vec<Violation>) {
        let (wanted, holds) = match self.activity_type {
            ActivityType::Offer => ("a plan", self.object.is_plan()),
            ActivityType::Accept => ("a receipt", self.object.is_receipt()),
            ActivityType::Reject => ("a failure", self.object.is_failure()),
            _ => return,
        };
        let carried = match &self.object {
            ActivityObject::Reference(_) => return,
            ActivityObject::Plan { .. } => "a plan",
            ActivityObject::Receipt { .. } => "a receipt",
            ActivityObject::Failure { .. } => "a failure",
        };
        if !holds {
            out.push(Violation::new(
                Path::root().with_key("object"),
                format!("a {} carries {wanted}, not {carried}", self.activity_type),
            ));
        }
    }

    /// The activity as a JSON object, keys sorted, `@context` first.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut object: Map = map([
            (
                "@context",
                Value::Array(vec![Value::from(ACTIVITY_STREAMS), self.context.to_value()]),
            ),
            ("id", Value::from(self.id.as_str())),
            ("type", Value::from(self.activity_type.as_str())),
            ("actor", Value::from(self.actor.as_str())),
            ("object", self.object.to_value()),
            ("published", Value::from(self.published.as_str())),
        ]);
        if let Some(targets) = &self.to {
            object.insert(
                "to".to_owned(),
                Value::Array(
                    targets
                        .iter()
                        .map(|target| Value::from(target.as_str()))
                        .collect(),
                ),
            );
        }
        if let Some(annotation) = &self.annotation {
            object.insert(
                annotation.key.clone(),
                Value::from(annotation.value.as_str()),
            );
        }
        Value::Object(object)
    }

    /// The activity as compact JSON, keys sorted.
    #[must_use]
    pub fn to_json(&self) -> String {
        self.to_value().to_json()
    }
}

/// What a caller knows about an activity before it is built.
///
/// The identifier, the instant and the actor are the caller's, because the crate has no clock and
/// mints no identifier (gotcha 4). [`crate::Profile::activity_id`] renders the shape the reference
/// uses from a token the caller's own identifier source produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivitySpec {
    /// The activity's own IRI.
    pub id: String,
    /// When it goes out: an RFC 3339 instant.
    pub published: String,
    /// The subject it is about, as a reference.
    pub subject_ref: String,
    /// The accountable actor's IRI. Absent means the profile's actor.
    pub actor: Option<String>,
    /// Who it is addressed to. Absent or empty means the key is left out, as the reference does
    /// (`activities.py` lines 104-107).
    pub target: Option<String>,
    /// A reference to the object on the bus, which replaces the inline object entirely.
    pub object_ref: Option<String>,
    /// The summary. Absent means the default for the activity's shape.
    pub summary: Option<String>,
}

impl ActivitySpec {
    /// An activity with an identifier, an instant and a subject, and no target and no reference.
    #[must_use]
    pub fn new(id: &str, published: &str, subject_ref: &str) -> Self {
        Self {
            id: id.to_owned(),
            published: published.to_owned(),
            subject_ref: subject_ref.to_owned(),
            actor: None,
            target: None,
            object_ref: None,
            summary: None,
        }
    }

    /// The same activity, published under this actor.
    #[must_use]
    pub fn actor(self, actor: &str) -> Self {
        Self {
            actor: Some(actor.to_owned()),
            ..self
        }
    }

    /// The same activity, addressed to this target.
    #[must_use]
    pub fn target(self, target: &str) -> Self {
        Self {
            target: Some(target.to_owned()),
            ..self
        }
    }

    /// The same activity, carrying a reference instead of an inline object.
    #[must_use]
    pub fn object_ref(self, reference: &str) -> Self {
        Self {
            object_ref: Some(reference.to_owned()),
            ..self
        }
    }

    /// The same activity, with this summary.
    #[must_use]
    pub fn summary(self, summary: &str) -> Self {
        Self {
            summary: Some(summary.to_owned()),
            ..self
        }
    }
}
