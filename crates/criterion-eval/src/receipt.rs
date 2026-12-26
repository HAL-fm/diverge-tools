//! The receipt: the small record that says which revision of the standard judged you.
//!
//! An evaluation is the evidence - per-check outcomes, the readings each check saw, the criterion's
//! digest. A receipt is the **citation**: short enough to sit on a record, complete enough that a
//! reader who finds it six months later can tell exactly what was applied. It carries the criterion
//! id, the exact version, the digest of the standard, the digest of the evaluation, the verdict, the
//! declared action, the instant and the evaluator.
//!
//! # Why both the version and the digest
//!
//! The version is the name a human reads; the digest is the bytes that were actually in hand. A
//! version alone is a promise that `@v2` means one thing, and the digest is how that promise is
//! checked: a criterion edited after the fact no longer hashes to the digest the receipt cites, so the
//! edit is visible rather than silent. Neither is redundant, and the receipt refuses to be issued
//! without both.
//!
//! # Instants arrive as parameters
//!
//! This crate owns no clock. The instant is an argument, checked for the shape of an RFC 3339
//! timestamp - a real date, a real time of day, a real offset - and nothing more. It is not compared
//! with anything, because comparing two instants needs a civil-calendar conversion and a trust
//! decision this crate does not own; a consumer with a clock does that.
//!
//! # Fails closed
//!
//! [`Receipt::issue`] refuses an empty evaluator ([`Error::MissingField`]), an instant that is not
//! RFC 3339 ([`Error::InvalidTimestamp`]), and an evaluation that cannot be canonicalised
//! ([`Error::MalformedValue`]) - because a receipt whose digest cannot be recomputed is a receipt
//! nobody can check.

use std::collections::BTreeMap;
use std::fmt;

use canonical_json::Value;

use crate::criterion::{Criterion, FailureAction, Reference, Version};
use crate::evaluate::{Evaluation, Verdict};
use crate::{Error, time};

/// One judgement, cited by the standard it applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// The criterion id, without its version marker.
    pub criterion: String,
    /// The exact version judged against.
    pub version: Version,
    /// `hex(sha256(canonical_bytes))` of the criterion that judged.
    pub criterion_digest: String,
    /// `hex(sha256(canonical_bytes))` of the evaluation.
    pub evaluation_digest: String,
    /// Whether the criterion held.
    pub verdict: Verdict,
    /// The action the criterion declared, present only when the verdict is `Violated`.
    pub action: Option<FailureAction>,
    /// When the judgement was made, as RFC 3339.
    pub evaluated_at: String,
    /// Who ran it. Opaque to this crate: a deployment that has participants passes that identifier.
    pub evaluator: String,
}

impl Receipt {
    /// Issue a receipt for an evaluation.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] when the evaluator is empty, [`Error::InvalidTimestamp`] when the
    /// instant is not RFC 3339, or [`Error::MalformedValue`] when the evaluation cannot be
    /// canonicalised.
    pub fn issue(
        evaluation: &Evaluation,
        evaluated_at: impl Into<String>,
        evaluator: impl Into<String>,
    ) -> Result<Self, Error> {
        let evaluated_at = evaluated_at.into();
        let evaluator = evaluator.into();
        crate::require("evaluator", &evaluator)?;
        time::check_instant("evaluated_at", &evaluated_at)?;
        Ok(Self {
            criterion: evaluation.reference.id.clone(),
            version: evaluation.reference.version,
            criterion_digest: evaluation.criterion_digest.clone(),
            evaluation_digest: evaluation.sha256()?,
            verdict: evaluation.verdict,
            action: evaluation.action,
            evaluated_at,
            evaluator,
        })
    }

    /// The versioned reference this receipt cites: `diverge:criterion:<slug>@v2`.
    ///
    /// This is the whole point of the type: a reader of the receipt reads the version out of the
    /// citation rather than out of a field somebody might have left off.
    #[must_use]
    pub fn cites(&self) -> String {
        Reference::new(self.criterion.clone(), self.version).token()
    }

    /// Whether this receipt is for exactly this revision of exactly this criterion.
    #[must_use]
    pub fn judged_against(&self, criterion: &Criterion) -> bool {
        self.criterion == criterion.reference.id && self.version == criterion.reference.version
    }

    /// The receipt as a document.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        map.insert("criterion".to_owned(), Value::Text(self.criterion.clone()));
        map.insert(
            "version".to_owned(),
            Value::Integer(i64::from(self.version.value())),
        );
        map.insert(
            "criterion_digest".to_owned(),
            Value::Text(self.criterion_digest.clone()),
        );
        map.insert(
            "evaluation_digest".to_owned(),
            Value::Text(self.evaluation_digest.clone()),
        );
        map.insert(
            "verdict".to_owned(),
            Value::Text(self.verdict.as_str().to_owned()),
        );
        if let Some(action) = self.action {
            map.insert("action".to_owned(), Value::Text(action.as_str().to_owned()));
        }
        map.insert(
            "evaluated_at".to_owned(),
            Value::Text(self.evaluated_at.clone()),
        );
        map.insert("evaluator".to_owned(), Value::Text(self.evaluator.clone()));
        Value::Object(map)
    }

    /// Read a receipt back, so a stored receipt can be re-checked rather than trusted.
    ///
    /// # Errors
    ///
    /// [`Error::SchemaViolation`] for a document that is not an object, an unrecognised key, a field
    /// of the wrong type, or a verdict outside the vocabulary; [`Error::MissingField`] for an absent
    /// required field; [`Error::InvalidCriterion`] for a malformed version.
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::SchemaViolation(
                "the receipt is not an object".to_owned(),
            ));
        };
        for key in map.keys() {
            if !matches!(
                key.as_str(),
                "criterion"
                    | "version"
                    | "criterion_digest"
                    | "evaluation_digest"
                    | "verdict"
                    | "action"
                    | "evaluated_at"
                    | "evaluator"
            ) {
                return Err(Error::SchemaViolation(format!("unrecognised key {key:?}")));
            }
        }
        let text = |name: &'static str| -> Result<String, Error> {
            match map.get(name) {
                Some(Value::Text(text)) => Ok(text.clone()),
                Some(_) => Err(Error::SchemaViolation(format!("{name} is not a string"))),
                None => Err(Error::MissingField(name)),
            }
        };
        let version = match map.get("version") {
            Some(Value::Integer(number)) => {
                let value = u32::try_from(*number).map_err(|_| {
                    Error::SchemaViolation(format!("version {number} is not a version"))
                })?;
                Version::of(value)?
            }
            Some(Value::UInteger(number)) => {
                let value = u32::try_from(*number).map_err(|_| {
                    Error::SchemaViolation(format!("version {number} is above the version range"))
                })?;
                Version::of(value)?
            }
            Some(other) => {
                return Err(Error::SchemaViolation(format!(
                    "version is {other:?}, which is not a whole number"
                )));
            }
            None => return Err(Error::MissingField("version")),
        };
        let action = match map.get("action") {
            None | Some(Value::Null) => None,
            Some(Value::Text(text)) => Some(FailureAction::parse(text)?),
            Some(_) => return Err(Error::SchemaViolation("action is not a string".to_owned())),
        };
        Ok(Self {
            criterion: text("criterion")?,
            version,
            criterion_digest: text("criterion_digest")?,
            evaluation_digest: text("evaluation_digest")?,
            verdict: Verdict::parse(&text("verdict")?)?,
            action,
            evaluated_at: text("evaluated_at")?,
            evaluator: text("evaluator")?,
        })
    }

    /// The bytes a signature over this receipt covers.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedValue`] when the receipt cannot be canonicalised.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, Error> {
        canonical_json::canonical_bytes(&self.to_value())
            .map_err(|error| Error::MalformedValue(error.to_string()))
    }

    /// `hex(sha256(canonical_bytes))` of the receipt itself.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedValue`] when the receipt cannot be canonicalised.
    pub fn sha256(&self) -> Result<String, Error> {
        canonical_json::canonical_sha256(&self.to_value())
            .map_err(|error| Error::MalformedValue(error.to_string()))
    }
}

impl fmt::Display for Receipt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {} at {} by {}",
            self.cites(),
            self.verdict,
            self.evaluated_at,
            self.evaluator
        )
    }
}
