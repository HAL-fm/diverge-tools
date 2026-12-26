//! The evaluation: one deterministic answer to one criterion over one set of readings.
//!
//! An evaluation is a **pure function** of two things: the criterion's bytes and the readings. Nothing
//! else enters - no clock, no ordering of a map, no environment - so the same criterion and the same
//! readings produce the same bytes and the same digest on any machine, which is what lets a receipt
//! cite an answer that can be reproduced instead of re-argued.
//!
//! # What the result carries, and why each field is there
//!
//! * the [`Reference`] - the identifier *and* the version, so a reader can tell which revision judged;
//! * the criterion's digest - the exact bytes judged against, so a revision edited after the fact no
//!   longer matches the receipt that cites it;
//! * one [`CheckOutcome`] per declared check, **in declaration order**, with the reading each one saw;
//! * the [`Verdict`];
//! * the [`FailureAction`] the criterion declared, present only when the verdict is `Violated`.
//!
//! The action is absent on a satisfied evaluation rather than defaulted to something, because "what
//! happens on failure" is not a question a satisfied subject has an answer to. A consumer that reads
//! `action` gets `None` for a pass and the declared action for a failure, and there is no third state
//! to guess at.
//!
//! # Fails closed
//!
//! Evaluation refuses rather than guesses in four places: a check that compares a value but reads an
//! attribute the readings do not carry ([`Error::MissingObservation`]); a criterion that does not
//! validate under the rules it is judged with, including one whose declared version disagrees with its
//! marker ([`Criterion::validate`]'s refusals); a float that has reached either the criterion or the
//! readings, because canonical bytes exclude the type rather than approximate it
//! ([`Error::MalformedValue`]); and a criterion declaring no checks ([`Error::NoChecks`]), which would
//! otherwise be satisfied by everything.

use std::collections::BTreeMap;
use std::fmt;

use canonical_json::Value;

use crate::check::{CheckOutcome, Observations};
use crate::criterion::{Criterion, FailureAction, Reference};
use crate::{Error, Rules};

/// Whether a criterion held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Verdict {
    /// Every declared check was satisfied.
    Satisfied,
    /// At least one declared check was not.
    Violated,
}

impl Verdict {
    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Satisfied => "satisfied",
            Self::Violated => "violated",
        }
    }

    /// Read the wire spelling, refusing anything outside the vocabulary.
    ///
    /// # Errors
    ///
    /// [`Error::SchemaViolation`] for a verdict this crate does not have: a document that says
    /// something else is not a verdict, and reading it as one would be inventing an outcome.
    pub fn parse(text: &str) -> Result<Self, Error> {
        match text {
            "satisfied" => Ok(Self::Satisfied),
            "violated" => Ok(Self::Violated),
            other => Err(Error::SchemaViolation(format!(
                "{other:?} is not a verdict; expected satisfied or violated"
            ))),
        }
    }
}

impl fmt::Display for Verdict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One criterion judged against one set of readings.
#[derive(Debug, Clone, PartialEq)]
pub struct Evaluation {
    /// The identifier and the exact version judged against.
    pub reference: Reference,
    /// `hex(sha256(canonical_bytes))` of the criterion that judged.
    pub criterion_digest: String,
    /// Whether the criterion held.
    pub verdict: Verdict,
    /// The action the criterion declared, present only when the verdict is `Violated`.
    pub action: Option<FailureAction>,
    /// One outcome per declared check, in declaration order.
    pub checks: Vec<CheckOutcome>,
}

impl Evaluation {
    /// Judge a criterion against readings.
    ///
    /// The criterion is validated first, so a hand-built one that never passed a gate cannot be judged:
    /// an evaluation is the record a receipt cites, and a record of judging something that is not a
    /// criterion is worse than no record.
    ///
    /// # Errors
    ///
    /// [`Error::MissingObservation`] when a check compares a value the readings do not carry;
    /// [`Error::MalformedValue`] when the criterion or a reading cannot be canonicalised; and every
    /// refusal [`Criterion::validate`] names.
    pub fn evaluate(
        rules: &Rules,
        criterion: &Criterion,
        observations: &dyn Observations,
    ) -> Result<Self, Error> {
        criterion.validate(rules)?;
        let criterion_digest = criterion.digest()?;
        let mut checks = Vec::with_capacity(criterion.checks.len());
        for check in &criterion.checks {
            let reading = observations.get(&check.name);
            let Some(satisfied) = check.expect.assess(reading) else {
                // A comparison the readings cannot answer is not a failed check: a failure is a
                // verdict with consequences, and an absent input is not evidence of anything.
                return Err(Error::MissingObservation {
                    check: check.name.clone(),
                });
            };
            checks.push(CheckOutcome {
                name: check.name.clone(),
                satisfied,
                observed: reading.cloned().unwrap_or(Value::Null),
            });
        }
        let verdict = if checks.iter().all(|outcome| outcome.satisfied) {
            Verdict::Satisfied
        } else {
            Verdict::Violated
        };
        let action = (verdict == Verdict::Violated).then_some(criterion.failure);
        let evaluation = Self {
            reference: criterion.reference.clone(),
            criterion_digest,
            verdict,
            action,
            checks,
        };
        // An evaluation nobody can cite is not a record. Canonicalise now, so a float that reached the
        // readings is refused here rather than surviving until somebody tries to hash the receipt.
        evaluation.sha256()?;
        Ok(evaluation)
    }

    /// Whether the criterion held.
    #[must_use]
    pub fn satisfied(&self) -> bool {
        self.verdict == Verdict::Satisfied
    }

    /// The checks that did not hold, in declaration order.
    #[must_use]
    pub fn violations(&self) -> Vec<&CheckOutcome> {
        self.checks
            .iter()
            .filter(|outcome| !outcome.satisfied)
            .collect()
    }

    /// The evaluation as a document.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        map.insert(
            "criterion".to_owned(),
            Value::Text(self.reference.id.clone()),
        );
        map.insert(
            "version".to_owned(),
            Value::Integer(i64::from(self.reference.version.value())),
        );
        map.insert(
            "criterion_digest".to_owned(),
            Value::Text(self.criterion_digest.clone()),
        );
        map.insert(
            "verdict".to_owned(),
            Value::Text(self.verdict.as_str().to_owned()),
        );
        if let Some(action) = self.action {
            map.insert("action".to_owned(), Value::Text(action.as_str().to_owned()));
        }
        map.insert(
            "checks".to_owned(),
            Value::Array(self.checks.iter().map(CheckOutcome::to_value).collect()),
        );
        Value::Object(map)
    }

    /// The bytes a signature over this evaluation covers.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedValue`] when the evaluation cannot be canonicalised.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, Error> {
        canonical_json::canonical_bytes(&self.to_value())
            .map_err(|error| Error::MalformedValue(error.to_string()))
    }

    /// `hex(sha256(canonical_bytes))`: the content address a receipt cites as the evaluation it
    /// records.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedValue`] when the evaluation cannot be canonicalised.
    pub fn sha256(&self) -> Result<String, Error> {
        canonical_json::canonical_sha256(&self.to_value())
            .map_err(|error| Error::MalformedValue(error.to_string()))
    }
}
