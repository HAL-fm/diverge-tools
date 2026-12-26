//! The checks a criterion declares, and the readings they are judged against.
//!
//! A check is a **name and an expectation**, and nothing else: no closure, no expression language, no
//! way to compute. That is deliberate. An evaluation has to be reproducible from the criterion's bytes
//! and the readings alone, so a check that could run code is a check whose answer depends on something
//! a reader of the criterion cannot see. Everything a check can say is data, and the vocabulary of
//! expectations is closed: a document that names an expectation this crate does not implement is
//! refused ([`Error::UnknownExpectation`]) rather than skipped, because a skipped check leaves the
//! criterion reporting `Satisfied` while checking less than it says.
//!
//! # A check's name is the reading it reads
//!
//! The name is both the label the outcome carries and the key looked up in the readings. One field
//! rather than two, so an outcome cannot be filed under a name that names a reading somebody else
//! judged.
//!
//! # Missing readings
//!
//! `Expectation::assess` answers `None` when a check cannot be answered, and evaluation turns that
//! into [`Error::MissingObservation`]. Two expectations are exempt because absence is an answer to
//! them: [`Expectation::Present`] is false for an attribute that is not there, and
//! [`Expectation::Absent`] is true for one. Everything else compares a value, and a comparison against
//! silence would be a verdict with nothing behind it.

use std::collections::BTreeMap;

use canonical_json::Value;

use crate::Error;

/// Where the readings a criterion checks come from.
///
/// The seam exists so evaluation reads nothing on its own: no file, no socket, no environment, no
/// ledger. A deployment passes its own source - a participation record, an evidence manifest, a
/// document it parsed - and the evaluation is the same evaluation it would have been anywhere else.
///
/// `get` answers `None` for an attribute the source does not carry, which is not the same answer as a
/// present null: a check that asks whether an attribute is present can be answered by its absence, and
/// a check that compares a value cannot be answered at all.
pub trait Observations {
    /// The reading under a name, or `None` when the source does not carry one.
    fn get(&self, name: &str) -> Option<&Value>;
}

/// An in-memory source: the readings one evaluation was handed.
///
/// A `BTreeMap`, so the readings a document carries have one order and a test can compare two of these
/// directly. Nothing about the evaluation depends on that order - the outcomes follow the criterion's
/// check order - but a map that iterated arbitrarily would make a debugging session a coin toss.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Observed {
    values: BTreeMap<String, Value>,
}

impl Observed {
    /// An empty set of readings.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a reading.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: Value) -> Self {
        self.values.insert(name.into(), value);
        self
    }

    /// The names the source carries, in order.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.values.keys().map(String::as_str).collect()
    }

    /// Whether the source carries no readings at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Read a JSON object as readings.
    ///
    /// # Errors
    ///
    /// [`Error::SchemaViolation`] when the document is not an object: a list or a scalar is not a set
    /// of named readings, and reading one as if it were would evaluate checks against nothing.
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::SchemaViolation(
                "the readings are not an object; a set of readings is named, not positional"
                    .to_owned(),
            ));
        };
        Ok(Self {
            values: map.clone(),
        })
    }

    /// The readings as a JSON object.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::Object(self.values.clone())
    }
}

impl Observations for Observed {
    fn get(&self, name: &str) -> Option<&Value> {
        self.values.get(name)
    }
}

/// What a reading must be.
///
/// The vocabulary is closed and every variant is decidable from one reading, so an evaluation needs
/// nothing but the criterion and the readings to reach an answer a second party can reproduce.
#[derive(Debug, Clone, PartialEq)]
pub enum Expectation {
    /// The attribute is present and not null.
    ///
    /// An absence is an answer: the check is not satisfied, and the evaluation is not refused.
    Present,
    /// The attribute is absent, or present as null.
    ///
    /// The one expectation that a source without the attribute can satisfy, which is what makes
    /// "this must not be set" expressible at all.
    Absent,
    /// The reading equals a declared value.
    Equals(Value),
    /// The reading is one of a declared set.
    OneOf(Vec<Value>),
    /// The reading is a whole number no smaller than a declared bound.
    ///
    /// A reading that is not a whole number does not satisfy a bound: `"250"` is not evidence that a
    /// latency ceiling held, and the outcome records what was actually read so a reader can see why.
    AtLeast(i64),
    /// The reading is a whole number no larger than a declared bound.
    ///
    /// As [`Expectation::AtLeast`]: a bound is satisfied by a reading, never by an approximation of
    /// one.
    AtMost(i64),
}

impl Expectation {
    /// Read an expectation from its document form.
    ///
    /// A bare string is `"present"` or `"absent"`; an object names exactly one operator - `equals`,
    /// `oneOf`, `atLeast` or `atMost` - and carries its argument.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownExpectation`] for a form this crate does not implement, [`Error::SchemaViolation`]
    /// for a declared operator whose argument is the wrong type, and
    /// [`Error::UnknownExpectation`] for a `oneOf` with no members: a set with nothing in it can never
    /// be satisfied, so a check written that way is a criterion that fails every subject silently.
    pub fn parse(value: &Value) -> Result<Self, Error> {
        match value {
            Value::Text(text) => match text.as_str() {
                "present" => Ok(Self::Present),
                "absent" => Ok(Self::Absent),
                other => Err(Error::UnknownExpectation(format!(
                    "{other:?} is not an expectation; a bare text expectation is \"present\" or \
                     \"absent\""
                ))),
            },
            Value::Object(map) => Self::from_operator(map),
            other => Err(Error::UnknownExpectation(format!(
                "{other:?} is not an expectation; expected \"present\", \"absent\", or an object \
                 naming equals, oneOf, atLeast or atMost"
            ))),
        }
    }

    fn from_operator(map: &BTreeMap<String, Value>) -> Result<Self, Error> {
        let mut entries = map.iter();
        let Some((operator, argument)) = entries.next() else {
            return Err(Error::UnknownExpectation(
                "an expectation is an empty object; it names no operator".to_owned(),
            ));
        };
        if entries.next().is_some() {
            return Err(Error::UnknownExpectation(format!(
                "an expectation names one operator; {operator:?} is not alone"
            )));
        }
        match operator.as_str() {
            "equals" => Ok(Self::Equals(argument.clone())),
            "oneOf" => match argument {
                Value::Array(items) if items.is_empty() => Err(Error::UnknownExpectation(
                    "oneOf names no member; a set with nothing in it can never be satisfied"
                        .to_owned(),
                )),
                Value::Array(items) => Ok(Self::OneOf(items.clone())),
                other => Err(Error::SchemaViolation(format!(
                    "oneOf holds {other:?}, which is not a list"
                ))),
            },
            "atLeast" => Ok(Self::AtLeast(whole("atLeast", argument)?)),
            "atMost" => Ok(Self::AtMost(whole("atMost", argument)?)),
            other => Err(Error::UnknownExpectation(format!(
                "{other:?} is not an operator this crate implements; expected equals, oneOf, \
                 atLeast or atMost"
            ))),
        }
    }

    /// The expectation in its document form.
    #[must_use]
    pub fn to_value(&self) -> Value {
        match self {
            Self::Present => Value::Text("present".to_owned()),
            Self::Absent => Value::Text("absent".to_owned()),
            Self::Equals(value) => Value::object([("equals", value.clone())]),
            Self::OneOf(items) => Value::object([("oneOf", Value::Array(items.clone()))]),
            Self::AtLeast(bound) => Value::object([("atLeast", Value::Integer(*bound))]),
            Self::AtMost(bound) => Value::object([("atMost", Value::Integer(*bound))]),
        }
    }

    /// Whether the reading satisfies the expectation, or `None` when the reading cannot answer it.
    pub(crate) fn assess(&self, observed: Option<&Value>) -> Option<bool> {
        match self {
            Self::Present => Some(observed.is_some_and(|value| !matches!(value, Value::Null))),
            Self::Absent => Some(observed.is_none_or(|value| matches!(value, Value::Null))),
            Self::Equals(expected) => observed.map(|value| value == expected),
            Self::OneOf(members) => observed.map(|value| members.contains(value)),
            Self::AtLeast(bound) => {
                observed.map(|value| whole_reading(value).is_some_and(|reading| reading >= *bound))
            }
            Self::AtMost(bound) => {
                observed.map(|value| whole_reading(value).is_some_and(|reading| reading <= *bound))
            }
        }
    }
}

/// One named check.
#[derive(Debug, Clone, PartialEq)]
pub struct Check {
    /// The attribute the check reads, and the label its outcome carries.
    pub name: String,
    /// What the reading must be.
    pub expect: Expectation,
}

impl Check {
    /// A check on one attribute.
    ///
    /// Not validated: [`Check::validate`] is the gate, and `Criterion::validate` runs it for every
    /// check before a criterion is judged.
    #[must_use]
    pub fn new(name: impl Into<String>, expect: Expectation) -> Self {
        Self {
            name: name.into(),
            expect,
        }
    }

    /// Check the check on its own.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] when the name is empty: a check with no name reads nothing and its
    /// outcome has no label.
    pub fn validate(&self) -> Result<(), Error> {
        crate::require("checks.name", &self.name)
    }

    /// The check in its document form.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::object([
            ("name", Value::Text(self.name.clone())),
            ("expect", self.expect.to_value()),
        ])
    }

    /// Read a check from its document form.
    ///
    /// # Errors
    ///
    /// [`Error::SchemaViolation`] for a document that is not an object, holds an unrecognised key, or
    /// does not carry `name` and `expect` as the right types; and whatever [`Expectation::parse`]
    /// refuses.
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::SchemaViolation(
                "a check is not an object".to_owned(),
            ));
        };
        for key in map.keys() {
            if !matches!(key.as_str(), "name" | "expect") {
                return Err(Error::SchemaViolation(format!(
                    "a check carries name and expect; it does not carry {key:?}"
                )));
            }
        }
        let name = match map.get("name") {
            Some(Value::Text(text)) => text.clone(),
            Some(_) => {
                return Err(Error::SchemaViolation(
                    "checks.name is not a string".to_owned(),
                ));
            }
            None => return Err(Error::MissingField("checks.name")),
        };
        let expect = match map.get("expect") {
            Some(value) => Expectation::parse(value)?,
            None => return Err(Error::MissingField("checks.expect")),
        };
        Ok(Self { name, expect })
    }
}

/// What one check made of one reading.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckOutcome {
    /// The attribute the check read.
    pub name: String,
    /// Whether the expectation held.
    ///
    /// A reading that was not there and could not answer the check never reaches here: evaluation
    /// refuses it as [`Error::MissingObservation`] rather than recording a satisfaction or a
    /// violation that nothing supports.
    pub satisfied: bool,
    /// The reading, or null when the source carried none.
    ///
    /// Kept so a reader of the evaluation can see *what* was read rather than only what was decided.
    pub observed: Value,
}

impl CheckOutcome {
    /// The outcome in its document form.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::object([
            ("name", Value::Text(self.name.clone())),
            ("satisfied", Value::Bool(self.satisfied)),
            ("observed", self.observed.clone()),
        ])
    }
}

/// A whole number the expectation declared, refused when it is not one.
fn whole(operator: &str, value: &Value) -> Result<i64, Error> {
    match value {
        Value::Integer(number) => Ok(*number),
        Value::UInteger(number) => i64::try_from(*number).map_err(|_| {
            Error::SchemaViolation(format!(
                "{operator} bound {number} does not fit in a whole number"
            ))
        }),
        other => Err(Error::SchemaViolation(format!(
            "{operator} bound {other:?} is not a whole number"
        ))),
    }
}

/// The whole number a reading is, or `None` when it is not one.
fn whole_reading(value: &Value) -> Option<i64> {
    match value {
        Value::Integer(number) => Some(*number),
        Value::UInteger(number) => i64::try_from(*number).ok(),
        _ => None,
    }
}
