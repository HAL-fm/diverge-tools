//! The config subject: what is wanted, what was seen, who may act, and every receipt so far.
//!
//! The subject is the record a plan/apply cycle is about (`config-subject.schema.json` lines 7-30).
//! The reference builds it from a kind, a name, two payloads and a holder (`receipts.py` lines
//! 86-112) and then attaches receipts to the same dictionary object as they are produced (line 145).
//!
//! Here a subject is plain data that is checked before it is returned, and attaching a receipt
//! returns a new subject: the caller's value is never written to, so a refusal cannot leave a
//! receipt behind (gotcha 1). Receipt order is the order they were attached in, and it is kept --
//! the array is a sequence of events, not a set (see [`Subject::receipts`]).

use crate::id;
use crate::profile::Profile;
use crate::receipt::{Receipt, refuse_if};
use crate::refusal::{Path, Refusal, Violation};
use crate::time;
use crate::uri;
use crate::value::{Map, Value, map};

/// The accountability chain for acting on a subject (`config-subject.schema.json` lines 65-86).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Authority {
    /// Who is delegated to act.
    pub holder: String,
    /// The grant that scopes the delegation.
    pub grant: String,
    /// The operations permitted. An empty list permits nothing, and it stays empty.
    pub scope: Vec<String>,
    /// Whether the delegation can be withdrawn.
    pub revocable: bool,
}

impl Authority {
    /// The authority as a JSON object, keys in the contract's spelling.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::Object(map([
            ("holder", Value::from(self.holder.as_str())),
            ("grant", Value::from(self.grant.as_str())),
            (
                "scope",
                Value::Array(
                    self.scope
                        .iter()
                        .map(|operation| Value::from(operation.as_str()))
                        .collect(),
                ),
            ),
            ("revocable", Value::from(self.revocable)),
        ]))
    }
}

/// The wanted state, in the platform's dialect (`config-subject.schema.json` lines 22-30).
#[derive(Debug, Clone, PartialEq)]
pub struct DesiredState {
    /// The dialect reference the payload is written in.
    pub schema_ref: String,
    /// The payload: an object, carried through unchanged.
    pub payload: Value,
}

/// The last observed state, with its provenance (`config-subject.schema.json` lines 31-40).
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedState {
    /// The dialect reference the payload is written in.
    pub schema_ref: String,
    /// The payload: an object, carried through unchanged.
    pub payload: Value,
    /// When the observation was made: an RFC 3339 instant the caller supplies.
    pub observed_at: String,
    /// Which observation produced this.
    pub source_ref: String,
}

/// A config subject: one bounded participant, its desired and observed state, its authority, and
/// its receipts.
///
/// Plain data with public fields: a caller may hold one it read from storage, and
/// [`Subject::check`] says whether the contract admits it. A subject built by
/// [`crate::Projector::config_subject`] has already been checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Subject {
    /// The stable identifier across platforms.
    pub id: String,
    /// The dialect that owns observation and application for this subject.
    pub platform: String,
    /// The subject's type within that dialect.
    pub kind: String,
    /// The wanted state.
    pub desired: DesiredState,
    /// The last observed state, present only when an observation was supplied.
    pub observed: Option<ObservedState>,
    /// The accountability chain.
    pub authority: Authority,
    /// Every receipt attached so far, in the order they were attached. Append only: an attach adds
    /// at the end and never rewrites or removes one.
    pub receipts: Vec<Receipt>,
}

impl Subject {
    /// Whether this subject may be published: every required field present and shaped as the
    /// contract asks, and every receipt it carries checked the same way.
    pub fn check(&self, profile: &Profile) -> Result<(), Refusal> {
        let mut violations = Vec::new();
        self.collect(profile, None, &mut violations);
        refuse_if(violations)
    }

    /// Whether this subject would still be valid with `candidate` as its last receipt.
    ///
    /// This is the check [`crate::Projector::attach`] runs before it appends anything: the
    /// candidate is validated where it would sit, without being stored anywhere first (gotcha 1).
    pub fn check_with(&self, profile: &Profile, candidate: &Receipt) -> Result<(), Refusal> {
        let mut violations = Vec::new();
        self.collect(profile, Some(candidate), &mut violations);
        refuse_if(violations)
    }

    /// Every violation, with `candidate` checked as if it were the next receipt.
    fn collect(&self, profile: &Profile, candidate: Option<&Receipt>, out: &mut Vec<Violation>) {
        let at = |key: &str| Path::root().with_key(key);
        if !id::is_subject_id(profile, &self.id) {
            out.push(Violation::new(
                at("id"),
                format!(
                    "{:?} is not {:?}:<scope>:<kind>:<name>, two [a-z0-9-]+ segments and a [A-Za-z0-9._/-]+ name, or an absolute web IRI",
                    self.id, profile.id_root
                ),
            ));
        }
        if self.platform.is_empty() {
            out.push(Violation::new(
                at("platform"),
                "is required and may not be empty",
            ));
        }
        if self.kind.is_empty() {
            out.push(Violation::new(
                at("kind"),
                "is required and may not be empty",
            ));
        }
        if !uri::is_absolute(&self.desired.schema_ref) {
            out.push(Violation::new(
                at("desired").with_key("schemaRef"),
                format!("{:?} is not an absolute URI", self.desired.schema_ref),
            ));
        }
        if !self.desired.payload.is_object() {
            out.push(Violation::new(
                at("desired").with_key("payload"),
                format!("{} is not an object", self.desired.payload.type_name()),
            ));
        }
        if let Some(observed) = &self.observed {
            if !uri::is_absolute(&observed.schema_ref) {
                out.push(Violation::new(
                    at("observed").with_key("schemaRef"),
                    format!("{:?} is not an absolute URI", observed.schema_ref),
                ));
            }
            if !observed.payload.is_object() {
                out.push(Violation::new(
                    at("observed").with_key("payload"),
                    format!("{} is not an object", observed.payload.type_name()),
                ));
            }
            if !time::reads_as_instant(&observed.observed_at) {
                out.push(Violation::new(
                    at("observed").with_key("observedAt"),
                    format!(
                        "{:?} is not an RFC 3339 instant such as 2026-01-02T03:04:05.678Z",
                        observed.observed_at
                    ),
                ));
            }
            if observed.source_ref.is_empty() {
                out.push(Violation::new(
                    at("observed").with_key("sourceRef"),
                    "is required and may not be empty",
                ));
            }
        }
        if self.authority.holder.is_empty() {
            out.push(Violation::new(
                at("authority").with_key("holder"),
                "is required and may not be empty",
            ));
        }
        if self.authority.grant.is_empty() {
            out.push(Violation::new(
                at("authority").with_key("grant"),
                "is required and may not be empty",
            ));
        }
        for (index, operation) in self.authority.scope.iter().enumerate() {
            if operation.is_empty() {
                out.push(Violation::new(
                    at("authority").with_key("scope").with_index(index),
                    "a permitted operation may not be empty",
                ));
            }
        }
        for (index, receipt) in self.receipts.iter().enumerate() {
            receipt.collect_at(Path::root().with_key("receipts").with_index(index), out);
        }
        if let Some(candidate) = candidate {
            candidate.collect_at(
                Path::root()
                    .with_key("receipts")
                    .with_index(self.receipts.len()),
                out,
            );
        }
    }

    /// The subject as a JSON object, keys in the contract's spelling.
    ///
    /// `observed` is present only when an observation was supplied, and `receipts` only when at
    /// least one has been attached, which is what the reference does: a fresh subject carries
    /// neither key (`receipts.py` lines 94-110).
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut object: Map = map([
            ("id", Value::from(self.id.as_str())),
            ("platform", Value::from(self.platform.as_str())),
            ("kind", Value::from(self.kind.as_str())),
            (
                "desired",
                Value::Object(map([
                    ("schemaRef", Value::from(self.desired.schema_ref.as_str())),
                    ("payload", self.desired.payload.clone()),
                ])),
            ),
            ("authority", self.authority.to_value()),
        ]);
        if let Some(observed) = &self.observed {
            object.insert(
                "observed".to_owned(),
                Value::Object(map([
                    ("schemaRef", Value::from(observed.schema_ref.as_str())),
                    ("payload", observed.payload.clone()),
                    ("observedAt", Value::from(observed.observed_at.as_str())),
                    ("sourceRef", Value::from(observed.source_ref.as_str())),
                ])),
            );
        }
        if !self.receipts.is_empty() {
            object.insert(
                "receipts".to_owned(),
                Value::Array(
                    self.receipts
                        .iter()
                        .map(crate::receipt::Receipt::to_value)
                        .collect(),
                ),
            );
        }
        Value::Object(object)
    }

    /// The subject as compact JSON, keys sorted.
    #[must_use]
    pub fn to_json(&self) -> String {
        self.to_value().to_json()
    }
}

/// An observation supplied by the caller: a payload, and when it was seen.
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedSpec {
    /// The payload: an object.
    pub payload: Value,
    /// When the observation was made: an RFC 3339 instant.
    pub observed_at: String,
}

/// What the caller knows about a subject before anything is attached.
///
/// The reference's `config_subject` takes these as positional arguments and fills the rest from the
/// tenant's context and the machine's clock (`receipts.py` lines 86-93); here everything is named,
/// and nothing is defaulted except the two the reference defaults: the holder and the scope.
#[derive(Debug, Clone, PartialEq)]
pub struct SubjectSpec {
    /// The subject's type within the platform dialect.
    pub kind: String,
    /// The name the identifier ends with.
    pub name: String,
    /// The wanted payload: an object, carried through unchanged.
    pub desired_payload: Value,
    /// The observation, when there is one. An empty payload is still an observation.
    pub observed: Option<ObservedSpec>,
    /// Who is delegated to act. Absent or empty means the realm's default holder.
    pub holder: Option<String>,
    /// The operations permitted. Absent means the profile's default scope; an explicit empty list
    /// means no permitted operations and is kept empty (gotcha 5).
    pub scope: Option<Vec<String>>,
}

impl SubjectSpec {
    /// A subject of `kind` and `name` with a desired payload and no observation.
    #[must_use]
    pub fn new(kind: &str, name: &str, desired_payload: Value) -> Self {
        Self {
            kind: kind.to_owned(),
            name: name.to_owned(),
            desired_payload,
            observed: None,
            holder: None,
            scope: None,
        }
    }

    /// The same subject, with this observation.
    #[must_use]
    pub fn observed(self, payload: Value, observed_at: &str) -> Self {
        Self {
            observed: Some(ObservedSpec {
                payload,
                observed_at: observed_at.to_owned(),
            }),
            ..self
        }
    }

    /// The same subject, delegated to this holder.
    #[must_use]
    pub fn holder(self, holder: &str) -> Self {
        Self {
            holder: Some(holder.to_owned()),
            ..self
        }
    }

    /// The same subject, permitting exactly these operations.
    #[must_use]
    pub fn scope(self, scope: Vec<String>) -> Self {
        Self {
            scope: Some(scope),
            ..self
        }
    }
}
