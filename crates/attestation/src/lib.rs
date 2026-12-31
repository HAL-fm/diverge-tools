//! An activity record that cites evidence, and the rules that make it an attestation rather than a claim.
//!
//! An attestation is a **citation**, not a second record of the act. The evidence is the artifact — signed,
//! content-addressed, held somewhere that keeps it — and the activity is the record that makes it visible
//! and addressable. That division is the whole point, so [`Activity::build`] refuses an object that is not a
//! content address: if the evidence is not held, it cannot be cited, and inventing a second unsignable record
//! of the same act is the parallel ledger this design exists to avoid.
//!
//! # The vocabulary is data
//!
//! Everything the reference compiled in — the activity id prefix, the `@context` extension, the actor id
//! prefix, the content-address scheme and algorithm, and the signature scope — arrives in a [`Vocabulary`].
//! The crate ships no namespace, no realm and no prefix, so a deployment that is not the one this was ported
//! from can use it.
//!
//! # Fail closed
//!
//! - **Missing required fields** — `@context`, `id`, `type`, `actor`, `object`, `published` — each named.
//! - **A schema violation** — the context array is not the contract's, a field is the wrong type, an
//!   unrecognised key is present, a `to`/`cc` entry is not a URI.
//! - **A record that is not an attestation** — an object that is not a content address, an actor that is not
//!   a participant id, a type outside the contract's enum.
//! - **An invalid timestamp** — see below.
//! - **A tampered payload or a bad tag**, an unknown algorithm, an unknown scope.
//!
//! # The gap this crate closes
//!
//! The reference validates against a JSON Schema that declares `"format": "uri"` on `id`, `actor`, `target`
//! and every recipient, and `"format": "date-time"` on `published`. The validator it uses **does not enforce
//! `format`** — the schema says those things and nothing checks them — so a record with `"published":
//! "yesterday"` and an `id` of `"not a uri"` passes conformance. This crate checks both, and the vectors
//! record the reference's answer beside the port's, so the divergence is on the record rather than a
//! surprise. What "a URI" means here is stated rather than implied: a scheme, a colon, and no whitespace or
//! control characters.
//!
//! # Example
//!
//! ```
//! use attestation::{
//! Activity, ActivityType, ActorRule, AddressRule, Context, HmacSha256, Signer, Verifier,
//! Vocabulary, DEFAULT_SCOPE,
//! };
//!
//! fn main() -> Result<(), attestation::Error> {
//!     let vocabulary = Vocabulary::new(
//!     Context::new(
//!     "https://www.w3.org/ns/activitystreams",
//!     "diverge",
//!     "https://example.com/ns#",
//!     ),
//!     "diverge:activity:",
//!     ActorRule::new("diverge", "participant"),
//!     AddressRule::new("sha256", "sha256"),
//!     );
//!
//!     let activity = Activity::build(
//!     &vocabulary,
//!     "diverge:participant:ana",
//!     "sha256://sha256/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
//!     ActivityType::Create,
//!     "diverge:activity:a-1",
//!     "2026-12-26T10:00:00Z",
//!     )?
//!     .with_to(["https://example.com/audience"]);
//!
//!     activity.validate(&vocabulary)?;
//!     assert_eq!(
//!     activity.digest(&vocabulary)?,
//!     "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
//!     );
//!
//!     // The signature covers the canonical bytes; the block is published beside the record.
//!     let key = HmacSha256::new(b"a-key-the-caller-holds")?;
//!     let bytes = activity.canonical()?;
//!     let signature = key.sign("diverge:key:1", &bytes)?;
//!     key.verify("diverge:key:1", &bytes, &signature)?;
//!     assert_eq!(DEFAULT_SCOPE, "activity.canonical/v1");
//!
//!     // An object that is not a content address is a claim, and is refused.
//!     let claim = Activity::build(
//!     &vocabulary,
//!     "diverge:participant:ana",
//!     "https://example.com/evidence",
//!     ActivityType::Create,
//!     "diverge:activity:a-2",
//!     "2026-12-26T10:00:00Z",
//!     );
//!     assert_eq!(claim.unwrap_err().code(), "not_an_attestation");
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

use std::collections::BTreeMap;
use std::fmt;

use canonical_json::Value;

pub mod sign;

pub use sign::{Algorithm, HmacSha256, Policy, Signature, SignatureBlock, Signer, Verifier};

/// The scope identifier this crate writes when a caller does not name one.
pub const DEFAULT_SCOPE: &str = "activity.canonical/v1";

/// The activity types the contract defines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ActivityType {
    /// Something came into being.
    Create,
    /// Something changed.
    Update,
    /// Something was removed.
    Delete,
    /// A previous act was revoked.
    Undo,
    /// A proposal.
    Offer,
    /// A proposal accepted.
    Accept,
    /// A proposal refused.
    Reject,
    /// Something moved between platforms.
    Move,
    /// Drift or harm, surfaced for attention.
    Flag,
}

impl ActivityType {
    /// Every type, in the order the contract lists them.
    pub const ALL: [Self; 9] = [
        Self::Create,
        Self::Update,
        Self::Delete,
        Self::Undo,
        Self::Offer,
        Self::Accept,
        Self::Reject,
        Self::Move,
        Self::Flag,
    ];

    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Create => "Create",
            Self::Update => "Update",
            Self::Delete => "Delete",
            Self::Undo => "Undo",
            Self::Offer => "Offer",
            Self::Accept => "Accept",
            Self::Reject => "Reject",
            Self::Move => "Move",
            Self::Flag => "Flag",
        }
    }

    /// Read the wire spelling, refusing anything outside the contract's enum.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownType`].
    pub fn parse(text: &str) -> Result<Self, Error> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .ok_or_else(|| Error::UnknownType(text.to_owned()))
    }
}

impl fmt::Display for ActivityType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How an actor id must be spelled: a namespace, a kind, and a slug.
///
/// The reference compiled one fleet's prefix in. The *grammar* is generic and kept — a lowercase alphanumeric
/// first character, then letters, digits, `.`, `_` and `-` — and the prefix is data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActorRule {
    /// The namespace segment, without a trailing colon.
    pub namespace: String,
    /// The kind segment, without a trailing colon.
    pub kind: String,
}

impl ActorRule {
    /// A rule for a namespace and a kind.
    #[must_use]
    pub fn new(namespace: impl Into<String>, kind: impl Into<String>) -> Self {
        Self {
            namespace: namespace.into(),
            kind: kind.into(),
        }
    }

    /// The prefix an actor id must carry.
    #[must_use]
    pub fn prefix(&self) -> String {
        format!("{}:{}:", self.namespace, self.kind)
    }

    /// Whether an actor id satisfies the rule.
    #[must_use]
    pub fn accepts(&self, actor: &str) -> bool {
        let Some(slug) = actor.strip_prefix(&self.prefix()) else {
            return false;
        };
        let mut bytes = slug.bytes();
        match bytes.next() {
            Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
            _ => return false,
        }
        bytes.all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-')
        })
    }
}

/// How an object must be spelled: a content address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressRule {
    /// The scheme, without the `://`.
    pub scheme: String,
    /// The digest algorithm.
    pub algorithm: String,
}

impl AddressRule {
    /// A rule for a scheme and a digest algorithm.
    #[must_use]
    pub fn new(scheme: impl Into<String>, algorithm: impl Into<String>) -> Self {
        Self {
            scheme: scheme.into(),
            algorithm: algorithm.into(),
        }
    }

    /// The prefix a reference must carry.
    #[must_use]
    pub fn prefix(&self) -> String {
        format!("{}://{}/", self.scheme, self.algorithm)
    }

    /// Whether a reference is a content address under this rule.
    #[must_use]
    pub fn accepts(&self, reference: &str) -> bool {
        reference
            .strip_prefix(&self.prefix())
            .is_some_and(|digest| {
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            })
    }

    /// The digest a reference carries.
    ///
    /// # Errors
    ///
    /// [`Error::NotAnAttestation`] when the reference is not a content address.
    pub fn digest<'a>(&self, reference: &'a str) -> Result<&'a str, Error> {
        if !self.accepts(reference) {
            return Err(Error::NotAnAttestation(reference.to_owned()));
        }
        Ok(reference.trim_start_matches(&self.prefix()))
    }
}

/// The `@context` array the contract requires: the ActivityStreams IRI, then one extension object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Context {
    /// The ActivityStreams IRI.
    pub activitystreams: String,
    /// The extension's prefix name.
    pub extension_name: String,
    /// The extension's IRI.
    pub extension_iri: String,
}

impl Context {
    /// A context for one extension.
    #[must_use]
    pub fn new(
        activitystreams: impl Into<String>,
        extension_name: impl Into<String>,
        extension_iri: impl Into<String>,
    ) -> Self {
        Self {
            activitystreams: activitystreams.into(),
            extension_name: extension_name.into(),
            extension_iri: extension_iri.into(),
        }
    }
}

/// A deployment's vocabulary: every name the reference compiled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vocabulary {
    /// The `@context` array.
    pub context: Context,
    /// The prefix an activity id carries.
    pub id_prefix: String,
    /// The actor rule.
    pub actor: ActorRule,
    /// The object rule.
    pub address: AddressRule,
}

impl Vocabulary {
    /// A vocabulary.
    #[must_use]
    pub fn new(
        context: Context,
        id_prefix: impl Into<String>,
        actor: ActorRule,
        address: AddressRule,
    ) -> Self {
        Self {
            context,
            id_prefix: id_prefix.into(),
            actor,
            address,
        }
    }
}

/// One activity record.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    /// The `@context` array.
    pub context: Context,
    /// The activity's IRI.
    pub id: String,
    /// What kind of act it records.
    pub kind: ActivityType,
    /// Who acted.
    pub actor: String,
    /// The content address of the evidence.
    pub object: String,
    /// When it was published, as RFC 3339.
    pub published: String,
    /// What it is addressed to.
    pub target: Option<String>,
    /// Direct recipients.
    pub to: Vec<String>,
    /// Carbon-copy recipients.
    pub cc: Vec<String>,
}

impl Activity {
    /// Build a record, refusing anything that would not be an attestation.
    ///
    /// The id and the timestamp are arguments: this crate owns no clock and no random source, so a producer
    /// supplies both and a test can name them.
    ///
    /// # Errors
    ///
    /// [`Error::BadActor`], [`Error::NotAnAttestation`], [`Error::UnknownType`], [`Error::Malformed`] for an
    /// empty id, or [`Error::InvalidTimestamp`].
    pub fn build(
        vocabulary: &Vocabulary,
        actor: &str,
        object: &str,
        kind: ActivityType,
        id: &str,
        published: &str,
    ) -> Result<Self, Error> {
        if !vocabulary.actor.accepts(actor) {
            return Err(Error::BadActor(actor.to_owned()));
        }
        if !vocabulary.address.accepts(object) {
            return Err(Error::NotAnAttestation(object.to_owned()));
        }
        if id.trim().is_empty() {
            return Err(Error::Malformed("the activity id is empty".to_owned()));
        }
        check_timestamp(published)?;
        Ok(Self {
            context: vocabulary.context.clone(),
            id: id.to_owned(),
            kind,
            actor: actor.to_owned(),
            object: object.to_owned(),
            published: published.to_owned(),
            target: None,
            to: Vec::new(),
            cc: Vec::new(),
        })
    }

    /// Address the record to a collection.
    #[must_use]
    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    /// Direct recipients.
    #[must_use]
    pub fn with_to<I, S>(mut self, recipients: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.to = recipients.into_iter().map(Into::into).collect();
        self
    }

    /// Carbon-copy recipients.
    #[must_use]
    pub fn with_cc<I, S>(mut self, recipients: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.cc = recipients.into_iter().map(Into::into).collect();
        self
    }

    /// The evidence's digest.
    ///
    /// # Errors
    ///
    /// [`Error::NotAnAttestation`] when the object is not a content address.
    pub fn digest<'a>(&'a self, vocabulary: &Vocabulary) -> Result<&'a str, Error> {
        vocabulary.address.digest(&self.object)
    }

    /// Validate the record against the contract and the attestation rule.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`], [`Error::SchemaViolation`], [`Error::NotAnAttestation`],
    /// [`Error::BadActor`], [`Error::UnknownType`], or [`Error::InvalidTimestamp`].
    pub fn validate(&self, vocabulary: &Vocabulary) -> Result<(), Error> {
        for (name, value) in [
            (
                "@context.activitystreams",
                self.context.activitystreams.as_str(),
            ),
            (
                "@context.extension_name",
                self.context.extension_name.as_str(),
            ),
            (
                "@context.extension_iri",
                self.context.extension_iri.as_str(),
            ),
            ("id", self.id.as_str()),
            ("actor", self.actor.as_str()),
            ("object", self.object.as_str()),
            ("published", self.published.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(Error::MissingField(name));
            }
        }
        if !is_uri(&self.context.activitystreams) || !is_uri(&self.context.extension_iri) {
            return Err(Error::SchemaViolation(
                "@context holds something that is not an IRI".to_owned(),
            ));
        }
        if !is_uri(&self.id) {
            return Err(Error::SchemaViolation(format!(
                "id {:?} is not a URI",
                self.id
            )));
        }
        if let Some(target) = self.target.as_ref().filter(|target| !is_uri(target)) {
            return Err(Error::SchemaViolation(format!(
                "target {target:?} is not a URI"
            )));
        }
        for (field, list) in [("to", &self.to), ("cc", &self.cc)] {
            for recipient in list {
                if !is_uri(recipient) {
                    return Err(Error::SchemaViolation(format!(
                        "{field} holds {recipient:?}, which is not a URI"
                    )));
                }
            }
        }
        check_timestamp(&self.published)?;
        if !vocabulary.actor.accepts(&self.actor) {
            return Err(Error::BadActor(self.actor.clone()));
        }
        if !vocabulary.address.accepts(&self.object) {
            return Err(Error::NotAnAttestation(self.object.clone()));
        }
        Ok(())
    }

    /// The record as a JSON value, in the contract's shape.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        map.insert(
            "@context".to_owned(),
            Value::Array(vec![
                Value::Text(self.context.activitystreams.clone()),
                Value::object([(
                    self.context.extension_name.clone(),
                    Value::Text(self.context.extension_iri.clone()),
                )]),
            ]),
        );
        map.insert("id".to_owned(), Value::Text(self.id.clone()));
        map.insert(
            "type".to_owned(),
            Value::Text(self.kind.as_str().to_owned()),
        );
        map.insert("actor".to_owned(), Value::Text(self.actor.clone()));
        map.insert("object".to_owned(), Value::Text(self.object.clone()));
        map.insert("published".to_owned(), Value::Text(self.published.clone()));
        if let Some(target) = &self.target {
            map.insert("target".to_owned(), Value::Text(target.clone()));
        }
        if !self.to.is_empty() {
            map.insert(
                "to".to_owned(),
                Value::Array(self.to.iter().cloned().map(Value::Text).collect()),
            );
        }
        if !self.cc.is_empty() {
            map.insert(
                "cc".to_owned(),
                Value::Array(self.cc.iter().cloned().map(Value::Text).collect()),
            );
        }
        Value::Object(map)
    }

    /// Read a record, refusing anything the crate does not model.
    ///
    /// An unrecognised key is refused rather than dropped: it would be inside the signed bytes, and a record
    /// that loses a field on the way through cannot be verified against the tag over the original.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`], [`Error::SchemaViolation`], or [`Error::UnknownType`].
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::SchemaViolation(
                "the activity is not an object".to_owned(),
            ));
        };
        let known: &[&str] = &[
            "@context",
            "id",
            "type",
            "actor",
            "object",
            "published",
            "target",
            "to",
            "cc",
        ];
        for key in map.keys() {
            if !known.contains(&key.as_str()) {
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
        let recipients = |name: &str| -> Result<Vec<String>, Error> {
            match map.get(name) {
                None => Ok(Vec::new()),
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|item| match item {
                        Value::Text(text) => Ok(text.clone()),
                        _ => Err(Error::SchemaViolation(format!("{name} holds a non-string"))),
                    })
                    .collect(),
                Some(_) => Err(Error::SchemaViolation(format!("{name} is not an array"))),
            }
        };

        let context = match map.get("@context") {
            Some(Value::Array(items)) => {
                if items.len() != 2 {
                    return Err(Error::SchemaViolation(
                        "@context must hold exactly the ActivityStreams IRI and one extension"
                            .to_owned(),
                    ));
                }
                let activitystreams = match &items[0] {
                    Value::Text(text) => text.clone(),
                    _ => {
                        return Err(Error::SchemaViolation(
                            "@context's first item is not a string".to_owned(),
                        ));
                    }
                };
                let (extension_name, extension_iri) = match &items[1] {
                    Value::Object(extension) => {
                        let pair = extension.iter().next().ok_or_else(|| {
                            Error::SchemaViolation("@context's extension is empty".to_owned())
                        })?;
                        match pair.1 {
                            Value::Text(iri) => (pair.0.clone(), iri.clone()),
                            _ => {
                                return Err(Error::SchemaViolation(
                                    "@context's extension value is not a string".to_owned(),
                                ));
                            }
                        }
                    }
                    _ => {
                        return Err(Error::SchemaViolation(
                            "@context's second item is not an object".to_owned(),
                        ));
                    }
                };
                Context {
                    activitystreams,
                    extension_name,
                    extension_iri,
                }
            }
            Some(_) => {
                return Err(Error::SchemaViolation(
                    "@context is not an array".to_owned(),
                ));
            }
            None => return Err(Error::MissingField("@context")),
        };

        let kind = ActivityType::parse(&text("type")?)?;

        Ok(Self {
            context,
            id: text("id")?,
            kind,
            actor: text("actor")?,
            object: text("object")?,
            published: text("published")?,
            target: match map.get("target") {
                None | Some(Value::Null) => None,
                Some(Value::Text(text)) => Some(text.clone()),
                Some(_) => return Err(Error::SchemaViolation("target is not a string".to_owned())),
            },
            to: recipients("to")?,
            cc: recipients("cc")?,
        })
    }

    /// The bytes a signature covers: the record as canonical JSON.
    ///
    /// No domain prefix here — the scope travels in the signature block, which is what a verifier reads to
    /// know what it is checking.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] when the record cannot be canonicalised.
    pub fn canonical(&self) -> Result<Vec<u8>, Error> {
        canonical_json::canonical_bytes(&self.to_value())
            .map_err(|error| Error::Malformed(error.to_string()))
    }
}

/// Whether a string is a URI as this crate defines one: a scheme, a colon, and no whitespace.
fn is_uri(text: &str) -> bool {
    if text.is_empty()
        || text
            .bytes()
            .any(|byte| byte.is_ascii_whitespace() || byte < 0x20)
    {
        return false;
    }
    match text.find(':') {
        Some(index) if index > 0 => {
            let scheme = &text[..index];
            scheme
                .bytes()
                .next()
                .is_some_and(|byte| byte.is_ascii_alphabetic())
                && scheme
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
        }
        _ => false,
    }
}

/// Check that a timestamp is RFC 3339, with a real date and a real time of day.
fn check_timestamp(text: &str) -> Result<(), Error> {
    let bad = || Error::InvalidTimestamp(text.to_owned());
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return Err(bad());
    }
    for (index, expected) in [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')] {
        if bytes.get(index) != Some(&expected) {
            return Err(bad());
        }
    }
    let digits = |from: usize, to: usize| -> Result<i64, Error> {
        let mut value = 0_i64;
        for byte in bytes.get(from..to).ok_or_else(bad)? {
            if !byte.is_ascii_digit() {
                return Err(bad());
            }
            value = value * 10 + i64::from(byte - b'0');
        }
        Ok(value)
    };
    let (year, month, day) = (digits(0, 4)?, digits(5, 7)?, digits(8, 10)?);
    let (hour, minute, second) = (digits(11, 13)?, digits(14, 16)?, digits(17, 19)?);
    if !(1..=12).contains(&month) || day < 1 || day > i64::from(days_in_month(year, month as u32)) {
        return Err(bad());
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(bad());
    }
    // An optional fraction, then an offset.
    let mut index = 19;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        if index == start || index - start > 9 {
            return Err(bad());
        }
    }
    match bytes.get(index) {
        Some(b'Z') if index + 1 == bytes.len() => Ok(()),
        Some(b'+' | b'-') => {
            if index + 6 != bytes.len() || bytes.get(index + 3) != Some(&b':') {
                return Err(bad());
            }
            let hours = digits(index + 1, index + 3)?;
            let minutes = digits(index + 4, index + 6)?;
            if hours > 23 || minutes > 59 {
                return Err(bad());
            }
            Ok(())
        }
        _ => Err(bad()),
    }
}

fn days_in_month(year: i64, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        _ => 0,
    }
}

/// Why a record was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A required field was absent or empty.
    MissingField(&'static str),
    /// The record does not conform to the contract's shape.
    SchemaViolation(String),
    /// The type is not in the contract's enum.
    UnknownType(String),
    /// The actor is not a participant id.
    BadActor(String),
    /// The object is not a content address, so this is a claim rather than an attestation.
    NotAnAttestation(String),
    /// The published timestamp is not RFC 3339.
    InvalidTimestamp(String),
    /// The tag does not cover these bytes.
    BadSignature(String),
    /// The algorithm is not one this crate implements, or not the configured one.
    Algorithm(String),
    /// The signature block declares another scope.
    UnknownScope(String),
    /// A field was of the wrong type, or the record cannot be canonicalised.
    Malformed(String),
    /// The signing key was missing or empty.
    MissingKey,
    /// The signature block was absent.
    MissingSignature,
}

impl Error {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingField(_) => "missing_field",
            Self::SchemaViolation(_) => "schema_violation",
            Self::UnknownType(_) => "unknown_type",
            Self::BadActor(_) => "bad_actor",
            Self::NotAnAttestation(_) => "not_an_attestation",
            Self::InvalidTimestamp(_) => "invalid_timestamp",
            Self::BadSignature(_) => "bad_signature",
            Self::Algorithm(_) => "unknown_algorithm",
            Self::UnknownScope(_) => "unknown_scope",
            Self::Malformed(_) => "malformed_payload",
            Self::MissingKey => "missing_key",
            Self::MissingSignature => "missing_signature",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingField(name) => write!(f, "required field {name} is missing or empty"),
            Self::SchemaViolation(detail) => {
                write!(f, "the activity violates the contract: {detail}")
            }
            Self::UnknownType(text) => write!(
                f,
                "unknown activity type {text:?}; expected one of the contract's nine"
            ),
            Self::BadActor(actor) => {
                write!(f, "actor {actor:?} is not a participant id")
            }
            Self::NotAnAttestation(object) => write!(
                f,
                "object {object:?} is not a content address; hold the evidence and cite it rather than \
                 citing a claim"
            ),
            Self::InvalidTimestamp(text) => {
                write!(f, "published {text:?} is not an RFC 3339 timestamp")
            }
            Self::BadSignature(detail) => write!(f, "the signature is not valid: {detail}"),
            Self::Algorithm(name) => {
                write!(f, "algorithm {name:?} is not one this crate implements")
            }
            Self::UnknownScope(scope) => write!(
                f,
                "the signature covers {scope:?}, not the scope this deployment accepts; refusing to guess \
                 at the canonical form"
            ),
            Self::Malformed(detail) => write!(f, "the record is malformed: {detail}"),
            Self::MissingKey => f.write_str("the signing key is missing or empty"),
            Self::MissingSignature => f.write_str("the record carries no signature block"),
        }
    }
}

impl std::error::Error for Error {}
