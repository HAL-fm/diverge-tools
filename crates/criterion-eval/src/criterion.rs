//! The criterion: an identifier that carries its own version, the checks it declares, and the action a
//! failure takes.
//!
//! # The version lives in the identifier
//!
//! A criterion id is `<minted under the criterion role>@v<digits>` - by default
//! `diverge:criterion:<slug>@v<digits>`. The `criterion` role's own pattern covers the part before the
//! marker, so [`Reference::id`] is a plain criterion identifier and the marker is what makes it a
//! *reference to a revision* rather than to a name.
//!
//! The marker is in the identifier rather than only in a field because that is the form other records
//! in this workspace already cite criteria by, and a reference that resolves to a mutable "current
//! version" is a reference that means something different next month. A document **may** also declare
//! a `version` field; when it does, the two must agree. That redundancy is not decoration: a producer
//! that copies the number into a field is a producer that will eventually copy it wrong, and
//! [`Error::VersionConflict`] is the refusal that catches it before a judgement is attributed to the
//! wrong revision.
//!
//! # Why the marker has one spelling
//!
//! `@v2` is the version, and `@v02` is refused rather than read as `2`. Two spellings of one version
//! is how two documents that mean the same thing get two content addresses, and then a library has two
//! revisions under one number. [`Version::parse`] takes one to nine digits with no leading zero, which
//! is the same bound the marker grammar elsewhere in this workspace uses, so a reference this crate
//! mints is one this workspace can read.
//!
//! # The failure action is declared, never taken
//!
//! [`FailureAction`] is what a criterion says happens to a subject that does not satisfy it. This crate
//! records it and never performs it: stopping a subject, escalating to a human or flagging a record are
//! side effects, and this crate has none. A consumer with authority routes on the action; a consumer
//! without it can still read what the standard said should have happened.

use std::collections::BTreeMap;
use std::fmt;

use canonical_json::Value;

use crate::check::Check;
use crate::{Error, MAX_VERSION, Rules};

/// The schema keys a criterion document may carry.
const KNOWN_KEYS: [&str; 6] = ["schema", "id", "version", "title", "checks", "failure"];

/// A version, as an identifier's marker carries it.
///
/// Constructed through [`Version::of`], which refuses a number a marker cannot spell, so every
/// `Version` renders to a marker [`Version::parse`] reads back unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(u32);

impl Version {
    /// The version a number names.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidCriterion`] when the number is above [`MAX_VERSION`]: a marker is one to nine
    /// digits, so a larger number would render to a marker this crate could never read back.
    pub fn of(value: u32) -> Result<Self, Error> {
        if value > MAX_VERSION {
            return Err(Error::InvalidCriterion(format!(
                "version {value} is above {MAX_VERSION}, and a marker carries at most nine digits"
            )));
        }
        Ok(Self(value))
    }

    /// The number.
    #[must_use]
    pub const fn value(self) -> u32 {
        self.0
    }

    /// The marker, without the `@`: `v2`.
    #[must_use]
    pub fn marker(self) -> String {
        format!("v{}", self.0)
    }

    /// Read a marker, `@v<digits>`.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidCriterion`] when the text is not `@v` followed by one to nine digits, or when
    /// it carries a leading zero.
    pub fn parse(marker: &str) -> Result<Self, Error> {
        let Some(digits) = marker.strip_prefix("@v") else {
            return Err(Error::InvalidCriterion(format!(
                "{marker:?} is not a version marker; expected @v<digits>"
            )));
        };
        if digits.is_empty() {
            return Err(Error::InvalidCriterion(
                "@v carries no digits, so it names no version".to_owned(),
            ));
        }
        if digits.len() > 9 {
            return Err(Error::InvalidCriterion(format!(
                "@v{digits} carries more than nine digits"
            )));
        }
        if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Error::InvalidCriterion(format!(
                "@v{digits} is not a run of digits"
            )));
        }
        if digits.len() > 1 && digits.starts_with('0') {
            return Err(Error::InvalidCriterion(format!(
                "@v{digits} carries a leading zero; @v2 is the version, and two spellings of one \
                 version make one revision two addresses"
            )));
        }
        let value: u32 = digits
            .parse()
            .map_err(|_| Error::InvalidCriterion(format!("@v{digits} is not a version")))?;
        Self::of(value)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.marker())
    }
}

/// A criterion id together with the exact version its marker carries.
///
/// This is the type a receipt cites and a library resolves: not an id (which names a standard) and not
/// a version on its own (which names a revision of something unnamed), but the pair.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reference {
    /// The bare criterion identifier, without a version marker.
    pub id: String,
    /// The exact version the reference names.
    pub version: Version,
}

impl Reference {
    /// A reference for an identifier and a version.
    #[must_use]
    pub fn new(id: impl Into<String>, version: Version) -> Self {
        Self {
            id: id.into(),
            version,
        }
    }

    /// Read a reference token: `@v<digits>` is the marker, and everything before it is the identifier.
    ///
    /// The last `@` is the split, because a criterion identifier minted under the role's own pattern
    /// cannot contain one.
    ///
    /// # Errors
    ///
    /// [`Error::InvalidCriterion`] when there is no marker at all - citing an unversioned standard
    /// lets a revision change what a past judgement meant - or when the marker is malformed.
    pub fn parse(token: &str) -> Result<Self, Error> {
        let Some((id, marker)) = token.rsplit_once('@') else {
            return Err(Error::InvalidCriterion(format!(
                "{token:?} carries no @v<digits> version marker; a reference to an unversioned \
                 criterion lets a later revision change what a past judgement meant"
            )));
        };
        let version = Version::parse(&format!("@{marker}"))?;
        if id.trim().is_empty() {
            return Err(Error::InvalidCriterion(format!(
                "{token:?} names a version and no criterion"
            )));
        }
        Ok(Self {
            id: id.to_owned(),
            version,
        })
    }

    /// The reference as the token it was read from: `diverge:criterion:<slug>@v2`.
    #[must_use]
    pub fn token(&self) -> String {
        format!("{}@{}", self.id, self.version.marker())
    }

    /// Check that the identifier is a criterion identifier under these rules.
    ///
    /// # Errors
    ///
    /// [`Error::UndeclaredRole`] when the profile does not declare the role, or
    /// [`Error::InvalidCriterion`] when the naming layer refuses the identifier.
    pub fn check(&self, rules: &Rules) -> Result<(), Error> {
        rules.check(&self.id)
    }
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.token())
    }
}

/// What a criterion says happens to a subject that does not satisfy it.
///
/// Three actions, because a failure can do three different things and they are not a scale: deny stops
/// the subject, escalate hands the decision to a human, and flag records it for review while the
/// subject continues. The crate never performs any of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FailureAction {
    /// The subject does not proceed.
    Deny,
    /// A human decides; the crate records that the decision is owed.
    Escalate,
    /// The failure is recorded for review, and the subject may continue.
    Flag,
}

impl FailureAction {
    /// Every action, in the order the contract lists them.
    pub const ALL: [Self; 3] = [Self::Deny, Self::Escalate, Self::Flag];

    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deny => "deny",
            Self::Escalate => "escalate",
            Self::Flag => "flag",
        }
    }

    /// Read the wire spelling, refusing anything outside the vocabulary.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownFailureAction`].
    pub fn parse(text: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|action| action.as_str() == text)
            .ok_or_else(|| Error::UnknownFailureAction(text.to_owned()))
    }
}

impl fmt::Display for FailureAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One version-bearing evaluation standard.
///
/// # Building
///
/// [`Criterion::new`] takes the declared version as an argument and validates what it built, so a
/// criterion whose two versions disagree cannot exist. [`Criterion::from_value`] reads a document and
/// checks its shape; [`Criterion::validate`] is the gate that runs the check against a deployment's
/// rules, and it is what `new` and `Library::publish` call. The `with_*` methods add fields and do not
/// re-validate, because a builder that refuses in the middle of a chain is a builder nobody can read;
/// a caller who mutates a public field calls `validate` again.
#[derive(Debug, Clone, PartialEq)]
pub struct Criterion {
    /// The contract tag this criterion was written against.
    pub schema: String,
    /// The identifier and the exact version its marker carries.
    pub reference: Reference,
    /// The `version` field the document declared, when it declared one.
    ///
    /// Redundant on purpose: it must equal [`Reference::version`], and a document where the two
    /// disagree is refused rather than resolved.
    pub declared_version: Option<u32>,
    /// A human-readable title. Nothing cites it.
    pub title: Option<String>,
    /// The named checks, in the order the evaluation reports them.
    pub checks: Vec<Check>,
    /// What a failure does.
    pub failure: FailureAction,
}

impl Criterion {
    /// A criterion, validated against these rules.
    ///
    /// # Errors
    ///
    /// Every refusal [`Criterion::validate`] names.
    pub fn new(
        rules: &Rules,
        reference: Reference,
        declared_version: Option<u32>,
        checks: impl IntoIterator<Item = Check>,
        failure: FailureAction,
    ) -> Result<Self, Error> {
        let criterion = Self {
            schema: rules.schema().to_owned(),
            reference,
            declared_version,
            title: None,
            checks: checks.into_iter().collect(),
            failure,
        };
        criterion.validate(rules)?;
        Ok(criterion)
    }

    /// Attach a title.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// The version this criterion judges against: the one its identifier carries.
    #[must_use]
    pub fn version(&self) -> Version {
        self.reference.version
    }

    /// Check the criterion against a deployment's rules.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty schema, id or check name; [`Error::SchemaViolation`] for
    /// another deployment's schema tag; [`Error::InvalidCriterion`] when the identifier is not a
    /// criterion identifier under these rules; [`Error::VersionConflict`] when the declared `version`
    /// disagrees with the marker; [`Error::NoChecks`] when it declares none;
    /// [`Error::DuplicateCheck`] when two checks share a name; and [`Error::MalformedValue`] when the
    /// criterion cannot be canonicalised, which is how a float anywhere inside it is refused.
    pub fn validate(&self, rules: &Rules) -> Result<(), Error> {
        crate::require("schema", &self.schema)?;
        if self.schema != rules.schema() {
            return Err(Error::SchemaViolation(format!(
                "the criterion was written against {:?}, and this deployment records {:?}",
                self.schema,
                rules.schema()
            )));
        }
        crate::require("id", &self.reference.id)?;
        self.reference.check(rules)?;
        if let Some(declared) = self.declared_version
            && declared != self.reference.version.value()
        {
            return Err(Error::VersionConflict {
                id: self.reference.id.clone(),
                marker: self.reference.version,
                declared,
            });
        }
        if self.checks.is_empty() {
            return Err(Error::NoChecks(self.reference.token()));
        }
        let mut seen: Vec<&str> = Vec::with_capacity(self.checks.len());
        for check in &self.checks {
            check.validate()?;
            if seen.contains(&check.name.as_str()) {
                return Err(Error::DuplicateCheck {
                    criterion: self.reference.id.clone(),
                    check: check.name.clone(),
                });
            }
            seen.push(&check.name);
        }
        // A standard that cannot be cited by digest is not a standard. Canonicalising here is what
        // refuses a float in an expectation, at the moment the criterion is built rather than at the
        // moment somebody tries to publish a receipt that cannot cover it.
        self.digest()?;
        Ok(())
    }

    /// The criterion as a document.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        map.insert("schema".to_owned(), Value::Text(self.schema.clone()));
        map.insert("id".to_owned(), Value::Text(self.reference.token()));
        if let Some(declared) = self.declared_version {
            map.insert("version".to_owned(), Value::Integer(i64::from(declared)));
        }
        if let Some(title) = &self.title {
            map.insert("title".to_owned(), Value::Text(title.clone()));
        }
        map.insert(
            "failure".to_owned(),
            Value::Text(self.failure.as_str().to_owned()),
        );
        map.insert(
            "checks".to_owned(),
            Value::Array(self.checks.iter().map(Check::to_value).collect()),
        );
        Value::Object(map)
    }

    /// The bytes a signature over this criterion covers.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedValue`] when the criterion cannot be canonicalised.
    pub fn canonical_bytes(&self) -> Result<Vec<u8>, Error> {
        canonical_json::canonical_bytes(&self.to_value())
            .map_err(|error| Error::MalformedValue(error.to_string()))
    }

    /// `hex(sha256(canonical_bytes))`: the content address a receipt cites as the standard judged
    /// against.
    ///
    /// # Errors
    ///
    /// [`Error::MalformedValue`] when the criterion cannot be canonicalised.
    pub fn digest(&self) -> Result<String, Error> {
        canonical_json::canonical_sha256(&self.to_value())
            .map_err(|error| Error::MalformedValue(error.to_string()))
    }

    /// Read a criterion document and check its shape.
    ///
    /// Shape only: whether the identifier is a criterion identifier under a deployment's rules, and
    /// whether the declared version agrees, is [`Criterion::validate`]'s job, because it needs the
    /// rules. An unrecognised key is refused rather than dropped - it would be inside the bytes the
    /// digest covers, and a criterion that loses a field on the way through is a criterion whose
    /// digest nobody can reproduce.
    ///
    /// # Errors
    ///
    /// [`Error::SchemaViolation`] for a document that is not an object, an unrecognised key, or a
    /// field of the wrong type; [`Error::MissingField`] for an absent `schema`, `id`, `checks` or
    /// `failure`; and whatever [`Check::from_value`] refuses.
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::SchemaViolation(
                "the criterion is not an object".to_owned(),
            ));
        };
        for key in map.keys() {
            if !KNOWN_KEYS.contains(&key.as_str()) {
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
        let schema = text("schema")?;
        let reference = Reference::parse(&text("id")?)?;
        let declared_version = match map.get("version") {
            None => None,
            Some(Value::Integer(number)) => Some(u32::try_from(*number).map_err(|_| {
                Error::SchemaViolation(format!(
                    "version {number} is not a whole number a marker can carry"
                ))
            })?),
            Some(Value::UInteger(number)) => Some(u32::try_from(*number).map_err(|_| {
                Error::SchemaViolation(format!(
                    "version {number} is above the range a version can name"
                ))
            })?),
            Some(other) => {
                return Err(Error::SchemaViolation(format!(
                    "version is {other:?}, which is not a whole number"
                )));
            }
        };
        let title = match map.get("title") {
            None | Some(Value::Null) => None,
            Some(Value::Text(text)) => Some(text.clone()),
            Some(_) => return Err(Error::SchemaViolation("title is not a string".to_owned())),
        };
        let failure = FailureAction::parse(&text("failure")?)?;
        let checks = match map.get("checks") {
            Some(Value::Array(items)) => items
                .iter()
                .map(Check::from_value)
                .collect::<Result<Vec<_>, Error>>()?,
            Some(_) => return Err(Error::SchemaViolation("checks is not a list".to_owned())),
            None => return Err(Error::MissingField("checks")),
        };
        Ok(Self {
            schema,
            reference,
            declared_version,
            title,
            checks,
            failure,
        })
    }

    /// Read a criterion document from JSON text.
    ///
    /// # Errors
    ///
    /// [`Error::SchemaViolation`] when the text is not JSON, and everything [`Criterion::from_value`]
    /// refuses.
    pub fn parse(text: &str) -> Result<Self, Error> {
        let value = canonical_json::from_json(text).map_err(|error| {
            Error::SchemaViolation(format!("the criterion is not JSON: {error}"))
        })?;
        Self::from_value(&value)
    }
}
