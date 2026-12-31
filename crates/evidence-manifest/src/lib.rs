//! Content-addressed evidence manifests, and the two checks -- kept apart -- that make one evidence.
//!
//! A manifest asserts what a payload **is**: its digest, media type, size, when it was created, who produced
//! it, how long it is kept, and where it lives. The payload itself lives somewhere else -- object storage, a
//! blob store, a cold vessel -- and only the manifest and its digest belong in version control. That split is
//! the design: anyone holding the repository can read the claim, and anyone holding the bytes can check it,
//! without asking the producer for either.
//!
//! # Two checks, deliberately not one
//!
//! - [`sign::verify`] checks the **manifest signature** over the document's canonical bytes, through the
//!   workspace's shared canonical form ([`canonical_json`]).
//! - [`payload::verify`] checks the **payload digest**: it hashes the bytes it is handed and compares the
//!   result with the address the manifest cites. It reads no signature, and the signature check reads no
//!   payload.
//!
//! A valid signature says a manifest is attributable. It says nothing about whether the bytes still hash to
//! the digest the manifest claims, because those bytes are not inside the signed document -- the signed
//! document is an assertion *about* bytes that live elsewhere. Folding the two into one answer is how a
//! system reports "signature invalid" for a rotted payload and sends a reader to look at a key when the
//! fault is in storage. So they are separate functions with separate codes, and [`verify_evidence`] exists
//! only to run both and say which one failed.
//!
//! # What arrives as data
//!
//! Nothing in this crate names a deployment. Four things a producer supplies:
//!
//! - the **schema id** the contract accepts ([`Contract::schema`]) -- this crate has no default schema id, so
//!   a document written for one contract is not silently accepted by another;
//! - the **content-address rule** ([`AddressRule`]): the scheme and digest algorithm an artifact id carries;
//! - the **participant rule** ([`ParticipantRule`]): the namespace and the kinds a producer id may use;
//! - the **retention table** ([`retention::RetentionTable`]), loaded from a registry document.
//!
//! # Fail closed
//!
//! Every refusal is a variant of [`Error`] with a stable [`Error::code`]:
//!
//! - a **tampered manifest** -- the tag does not cover the canonical bytes ([`Error::BadSignature`]);
//! - a **payload that does not match its digest**, and a payload whose length is not the recorded size
//!   ([`Error::PayloadDigestMismatch`], [`Error::PayloadSizeMismatch`]);
//! - an **unknown retention class** ([`Error::UnknownRetention`]), a classed manifest with no window
//!   ([`Error::MissingRetentionWindow`]), a marker that carries one ([`Error::UnexpectedRetentionWindow`]);
//! - a **missing or empty producer** or **digest** ([`Error::MissingProducer`], [`Error::MissingDigest`]);
//! - an **invalid algorithm**, an **unknown scope**, a **missing signature**, a **missing key**;
//! - a **malformed timestamp** ([`Error::InvalidTimestamp`]) and a **malformed or unrecognised schema**
//!   ([`Error::SchemaViolation`], [`Error::UnknownSchema`]).
//!
//! # The gap this closes
//!
//! The reference's verification is a *recipe a human follows*: `sha256sum <payload>`, compare it with the
//! artifact id by eye, then POST the canonical bytes and the signature to a transit endpoint and read
//! `{"valid": true}`. Nothing in the reference turns "is this evidence" into a function with an answer, so
//! nothing can be graded on it, and the payload half -- which the reference's own lifecycle document calls
//! "a separate check, and the more interesting one" -- is the half a reader is most likely to skip.
//!
//! The reference's contract also declares `"format": "date-time"` on `created_at` and on every replica's
//! `verified_at` while its validator does not enforce `format`, so a manifest that says `"created_at":
//! "yesterday"` conforms. This crate checks both the shape and the calendar.
//!
//! ported: artifact-manifest.schema.json (field set and required fields), artifact-lifecycle.md (order of
//! operations and the traps), docs/canonicalization.md (what a signature covers)
//!
//! # Example
//!
//! ```
//! use evidence_manifest::retention::{RetentionClass, RetentionTable};
//! use evidence_manifest::sign::{Algorithm, HmacSha256, Policy, sign, verify};
//! use evidence_manifest::{
//!     AddressRule, Contract, Manifest, Parts, ParticipantRule, Producer, Retention, Storage,
//!     payload,
//! };
//!
//! let contract = Contract::new(
//!     "example.artifact/v1",
//!     AddressRule::new("artifact", "sha256"),
//!     ParticipantRule::new("diverge", ["agent", "place"]),
//!     RetentionTable::new("example.retention/v1")
//!         .with_class(RetentionClass::new("standard", "P2Y")),
//! );
//!
//! let bytes = b"the payload the manifest is about";
//! let artifact_id = format!("{}{}", contract.address.prefix(), payload::digest_of(bytes));
//! let retention = Retention::assign(&contract.retention, "standard").expect("a class");
//! let manifest = Manifest::new(
//!     &contract,
//!     Parts::new(
//!         artifact_id,
//!         "text/plain",
//!         bytes.len() as u64,
//!         "2026-01-02T03:04:05Z",
//!         Producer::new("diverge:agent:writer", "diverge:place:site-a"),
//!         retention,
//!         Storage::new("object", "evidence/2026/01/receipt.txt"),
//!     ),
//! )
//! .expect("a manifest that is evidence");
//!
//! // The signature covers the manifest's canonical bytes, and is published beside it.
//! let signer = HmacSha256::new(b"a key the caller holds").expect("a non-empty key");
//! let block = sign(&manifest, &signer, "key-1", "manifest").expect("a signature block");
//! let policy = Policy::new("manifest", Algorithm::HmacSha256, "key-1");
//! verify(&manifest, &block, &signer, &policy, &contract).expect("the tag covers these bytes");
//!
//! // The payload digest is a separate check: a different payload is a different answer.
//! payload::verify(&manifest, &contract, bytes).expect("the bytes hash to the cited address");
//! let other = payload::verify(&manifest, &contract, b"other bytes").expect_err("a mismatch");
//! assert_eq!(other.code(), "payload_digest_mismatch");
//! ```

#![deny(missing_docs)]

use std::collections::BTreeMap;
use std::fmt;

use canonical_json::Value;

pub mod payload;
pub mod retention;
pub mod sign;
pub mod time;

pub use payload::{digest_of, verify as verify_payload};
pub use retention::{Assignment, Marker, Retention, RetentionClass, RetentionTable};
pub use sign::{Algorithm, HmacSha256, Policy, Signature, SignatureBlock, Signer, Verifier};

/// How an artifact id must be spelled: a scheme, a digest algorithm, and a lowercase hex digest.
///
/// The *grammar* is generic and kept; the scheme and algorithm are the deployment's data. The source contract
/// spells its own as one scheme and one algorithm, and nothing about the grammar needs to know which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressRule {
    /// The scheme, without the `://`.
    pub scheme: String,
    /// The digest algorithm, without the trailing `/`.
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

    /// The prefix an artifact id must carry.
    #[must_use]
    pub fn prefix(&self) -> String {
        format!("{}://{}/", self.scheme, self.algorithm)
    }

    /// Whether an artifact id is a content address under this rule.
    #[must_use]
    pub fn accepts(&self, artifact_id: &str) -> bool {
        artifact_id
            .strip_prefix(&self.prefix())
            .is_some_and(|digest| {
                digest.len() == 64
                    && digest
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            })
    }

    /// The digest an artifact id carries.
    ///
    /// # Errors
    ///
    /// [`Error::MissingDigest`] when the id is empty, [`Error::NotContentAddressed`] when it is not a content
    /// address under this rule.
    pub fn digest<'a>(&self, artifact_id: &'a str) -> Result<&'a str, Error> {
        if artifact_id.trim().is_empty() {
            return Err(Error::MissingDigest);
        }
        if !self.accepts(artifact_id) {
            return Err(Error::NotContentAddressed(artifact_id.to_owned()));
        }
        Ok(artifact_id.trim_start_matches(&self.prefix()))
    }
}

/// How a participant id must be spelled: a namespace, one of a registered set of kinds, and a slug.
///
/// The reference compiled one fleet's namespace and kind list in. Both are data here. The slug grammar is
/// generic and kept: a lowercase alphanumeric first character, then letters, digits, `.`, `_` and `-`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParticipantRule {
    /// The namespace segment, without a trailing colon.
    pub namespace: String,
    /// The kinds this deployment registers. An empty list accepts nothing.
    pub kinds: Vec<String>,
}

impl ParticipantRule {
    /// A rule for a namespace and a set of kinds.
    #[must_use]
    pub fn new<I, S>(namespace: impl Into<String>, kinds: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            namespace: namespace.into(),
            kinds: kinds.into_iter().map(Into::into).collect(),
        }
    }

    /// Whether a participant id satisfies the rule.
    #[must_use]
    pub fn accepts(&self, participant: &str) -> bool {
        if self.namespace.is_empty() {
            return false;
        }
        let Some(rest) = participant
            .strip_prefix(&self.namespace)
            .and_then(|rest| rest.strip_prefix(':'))
        else {
            return false;
        };
        let Some((kind, slug)) = rest.split_once(':') else {
            return false;
        };
        if !self.kinds.iter().any(|registered| registered == kind) {
            return false;
        }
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

/// The accountable participant that produced an artifact, and where it ran.
///
/// Both are required and both must name a participant. A producer that cannot be named is not evidence: a
/// manifest whose producer is missing asserts a digest and nobody to ask about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Producer {
    /// The participant that produced the artifact.
    pub participant_id: String,
    /// Where it ran.
    pub runtime_locale: String,
}

impl Producer {
    /// A producer and its runtime locale.
    #[must_use]
    pub fn new(participant_id: impl Into<String>, runtime_locale: impl Into<String>) -> Self {
        Self {
            participant_id: participant_id.into(),
            runtime_locale: runtime_locale.into(),
        }
    }

    /// Check both ids against the rule.
    ///
    /// # Errors
    ///
    /// [`Error::MissingProducer`] when either field is empty, [`Error::BadParticipant`] when either does not
    /// satisfy the rule.
    fn check(&self, rule: &ParticipantRule) -> Result<(), Error> {
        if self.participant_id.trim().is_empty() || self.runtime_locale.trim().is_empty() {
            return Err(Error::MissingProducer);
        }
        for field in [&self.participant_id, &self.runtime_locale] {
            if !rule.accepts(field) {
                return Err(Error::BadParticipant(field.clone()));
            }
        }
        Ok(())
    }

    fn to_value(&self) -> Value {
        Value::object([
            ("participant_id", Value::Text(self.participant_id.clone())),
            ("runtime_locale", Value::Text(self.runtime_locale.clone())),
        ])
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::SchemaViolation(
                "the producer is not an object".to_owned(),
            ));
        };
        for key in map.keys() {
            if !matches!(key.as_str(), "participant_id" | "runtime_locale") {
                return Err(Error::SchemaViolation(format!(
                    "the producer carries unrecognised key {key:?}"
                )));
            }
        }
        let text = |name: &str| -> Result<String, Error> {
            match map.get(name) {
                Some(Value::Text(text)) => Ok(text.clone()),
                Some(_) => Err(Error::SchemaViolation(format!(
                    "the producer's {name} is not a string"
                ))),
                None => Err(Error::MissingProducer),
            }
        };
        Ok(Self {
            participant_id: text("participant_id")?,
            runtime_locale: text("runtime_locale")?,
        })
    }
}

/// An additional verified copy on a distinct vessel.
///
/// Preservation *is* replication, and a copy is only a copy if it was checked: an unverified copy is a hope.
/// So `verified_at` is required, and it is a timestamp this crate actually checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replica {
    /// The class of vessel holding this copy.
    pub kind: String,
    /// Where the copy lives.
    pub locator: String,
    /// When the copy's bytes were checked against the manifest's artifact id.
    pub verified_at: String,
    /// A free-text note.
    pub note: Option<String>,
}

impl Replica {
    /// A verified copy.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`] for an empty kind or locator, [`Error::InvalidTimestamp`] for a
    /// `verified_at` that is not an RFC 3339 date-time.
    pub fn new(
        kind: impl Into<String>,
        locator: impl Into<String>,
        verified_at: impl Into<String>,
    ) -> Result<Self, Error> {
        let replica = Self {
            kind: kind.into(),
            locator: locator.into(),
            verified_at: verified_at.into(),
            note: None,
        };
        replica.check()?;
        Ok(replica)
    }

    /// Carry a note.
    #[must_use]
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    fn check(&self) -> Result<(), Error> {
        for (name, value) in [
            ("storage.replicas.kind", self.kind.as_str()),
            ("storage.replicas.locator", self.locator.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(Error::MissingField(name));
            }
        }
        time::check(&self.verified_at)
    }

    fn to_value(&self) -> Value {
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        map.insert("kind".to_owned(), Value::Text(self.kind.clone()));
        map.insert("locator".to_owned(), Value::Text(self.locator.clone()));
        map.insert(
            "verified_at".to_owned(),
            Value::Text(self.verified_at.clone()),
        );
        if let Some(note) = &self.note {
            map.insert("note".to_owned(), Value::Text(note.clone()));
        }
        Value::Object(map)
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::SchemaViolation(
                "a replica is not an object".to_owned(),
            ));
        };
        for key in map.keys() {
            if !matches!(key.as_str(), "kind" | "locator" | "verified_at" | "note") {
                return Err(Error::SchemaViolation(format!(
                    "a replica carries unrecognised key {key:?}"
                )));
            }
        }
        let text = |name: &'static str| -> Result<String, Error> {
            match map.get(name) {
                Some(Value::Text(text)) => Ok(text.clone()),
                Some(_) => Err(Error::SchemaViolation(format!(
                    "a replica's {name} is not a string"
                ))),
                None => Err(Error::MissingField(name)),
            }
        };
        Ok(Self {
            kind: text("kind")?,
            locator: text("locator")?,
            verified_at: text("verified_at")?,
            note: match map.get("note") {
                None | Some(Value::Null) => None,
                Some(Value::Text(text)) => Some(text.clone()),
                Some(_) => {
                    return Err(Error::SchemaViolation(
                        "a replica's note is not a string".to_owned(),
                    ));
                }
            },
        })
    }
}

/// Where the payload lives, and the signature published with the manifest.
///
/// The signature travels in `signed_manifest` and says what it covers in `signed_what`, because a signature
/// whose scope a reader must guess is decoration. Both are excluded from the canonical bytes the signature
/// covers -- a signature cannot be inside what it signs -- so a manifest is readable whether the signature was
/// embedded here or published beside it as a [`sign::SignatureBlock`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Storage {
    /// The primary location's kind.
    pub kind: String,
    /// The primary location's locator. A locator, not an identifier: it may change, and nothing cites it.
    pub locator: String,
    /// Additional verified copies.
    pub replicas: Vec<Replica>,
    /// The signature over this manifest's canonical bytes, as published in the document.
    pub signed_manifest: Option<String>,
    /// What `signed_manifest` covers.
    pub signed_what: Option<String>,
}

impl Storage {
    /// A primary location.
    #[must_use]
    pub fn new(kind: impl Into<String>, locator: impl Into<String>) -> Self {
        Self {
            kind: kind.into(),
            locator: locator.into(),
            replicas: Vec::new(),
            signed_manifest: None,
            signed_what: None,
        }
    }

    /// Add verified copies.
    #[must_use]
    pub fn with_replicas<I>(mut self, replicas: I) -> Self
    where
        I: IntoIterator<Item = Replica>,
    {
        self.replicas = replicas.into_iter().collect();
        self
    }

    /// Publish the signature in the document, with the scope it covers.
    #[must_use]
    pub fn with_published_signature(
        mut self,
        signature: impl Into<String>,
        signed_what: impl Into<String>,
    ) -> Self {
        self.signed_manifest = Some(signature.into());
        self.signed_what = Some(signed_what.into());
        self
    }

    fn check(&self) -> Result<(), Error> {
        for (name, value) in [
            ("storage.kind", self.kind.as_str()),
            ("storage.locator", self.locator.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(Error::MissingField(name));
            }
        }
        if self.signed_manifest.is_some() != self.signed_what.is_some() {
            return Err(Error::SchemaViolation(
                "storage carries a signature without its scope, or a scope without a signature"
                    .to_owned(),
            ));
        }
        for replica in &self.replicas {
            replica.check()?;
        }
        Ok(())
    }

    fn to_value(&self) -> Value {
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        map.insert("kind".to_owned(), Value::Text(self.kind.clone()));
        map.insert("locator".to_owned(), Value::Text(self.locator.clone()));
        if !self.replicas.is_empty() {
            map.insert(
                "replicas".to_owned(),
                Value::Array(self.replicas.iter().map(Replica::to_value).collect()),
            );
        }
        if let Some(signature) = &self.signed_manifest {
            map.insert("signed_manifest".to_owned(), Value::Text(signature.clone()));
        }
        if let Some(scope) = &self.signed_what {
            map.insert("signed_what".to_owned(), Value::Text(scope.clone()));
        }
        Value::Object(map)
    }

    fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::SchemaViolation(
                "storage is not an object".to_owned(),
            ));
        };
        for key in map.keys() {
            if !matches!(
                key.as_str(),
                "kind" | "locator" | "replicas" | "signed_manifest" | "signed_what"
            ) {
                return Err(Error::SchemaViolation(format!(
                    "storage carries unrecognised key {key:?}"
                )));
            }
        }
        let text = |name: &'static str| -> Result<String, Error> {
            match map.get(name) {
                Some(Value::Text(text)) => Ok(text.clone()),
                Some(_) => Err(Error::SchemaViolation(format!(
                    "storage's {name} is not a string"
                ))),
                None => Err(Error::MissingField(name)),
            }
        };
        let optional = |name: &'static str| -> Result<Option<String>, Error> {
            match map.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Text(text)) => Ok(Some(text.clone())),
                Some(_) => Err(Error::SchemaViolation(format!(
                    "storage's {name} is not a string"
                ))),
            }
        };
        let replicas = match map.get("replicas") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .map(Replica::from_value)
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => {
                return Err(Error::SchemaViolation(
                    "storage's replicas is not an array".to_owned(),
                ));
            }
        };
        Ok(Self {
            kind: text("kind")?,
            locator: text("locator")?,
            replicas,
            signed_manifest: optional("signed_manifest")?,
            signed_what: optional("signed_what")?,
        })
    }
}

/// What a deployment accepts: the schema id, the address rule, the participant rule, and the retention table.
///
/// This is the whole of the deployment's vocabulary. Change the contract and the same crate describes a
/// different estate, which is the point: no name here is compiled in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contract {
    /// The schema id a manifest must declare.
    pub schema: String,
    /// The content-address rule an artifact id must satisfy.
    pub address: AddressRule,
    /// The participant rule a producer must satisfy.
    pub participants: ParticipantRule,
    /// The retention vocabulary, loaded as a table.
    pub retention: RetentionTable,
}

impl Contract {
    /// A contract.
    #[must_use]
    pub fn new(
        schema: impl Into<String>,
        address: AddressRule,
        participants: ParticipantRule,
        retention: RetentionTable,
    ) -> Self {
        Self {
            schema: schema.into(),
            address,
            participants,
            retention,
        }
    }
}

/// Everything a manifest records except the schema id, which comes from the [`Contract`].
///
/// A struct rather than eight positional arguments: six of these are strings, and a caller that swaps two of
/// them would otherwise build a manifest that is internally consistent and about the wrong thing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parts {
    /// The content address of the payload.
    pub artifact_id: String,
    /// The payload's IANA media type.
    pub media_type: String,
    /// The payload's length in bytes.
    pub size_bytes: u64,
    /// When the artifact was created, as RFC 3339.
    pub created_at: String,
    /// Who produced it.
    pub producer: Producer,
    /// The retention assigned to it.
    pub retention: Retention,
    /// Where it lives.
    pub storage: Storage,
    /// Who asked for it, when that was someone other than the producer.
    pub requester: Option<String>,
    /// Who reviewed it.
    pub reviewers: Vec<String>,
    /// The activity this artifact answers.
    pub source_event: Option<String>,
    /// Free text. Part of the signed document, so it is written before the signature is taken.
    pub notes: Option<String>,
}

impl Parts {
    /// The required parts of a manifest.
    #[must_use]
    pub fn new(
        artifact_id: impl Into<String>,
        media_type: impl Into<String>,
        size_bytes: u64,
        created_at: impl Into<String>,
        producer: Producer,
        retention: Retention,
        storage: Storage,
    ) -> Self {
        Self {
            artifact_id: artifact_id.into(),
            media_type: media_type.into(),
            size_bytes,
            created_at: created_at.into(),
            producer,
            retention,
            storage,
            requester: None,
            reviewers: Vec::new(),
            source_event: None,
            notes: None,
        }
    }

    /// Name the requester.
    #[must_use]
    pub fn with_requester(mut self, requester: impl Into<String>) -> Self {
        self.requester = Some(requester.into());
        self
    }

    /// Name the reviewers.
    #[must_use]
    pub fn with_reviewers<I, S>(mut self, reviewers: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.reviewers = reviewers.into_iter().map(Into::into).collect();
        self
    }

    /// Name the activity this artifact answers.
    #[must_use]
    pub fn with_source_event(mut self, source_event: impl Into<String>) -> Self {
        self.source_event = Some(source_event.into());
        self
    }

    /// Add free text.
    #[must_use]
    pub fn with_notes(mut self, notes: impl Into<String>) -> Self {
        self.notes = Some(notes.into());
        self
    }
}

/// One retained artifact's manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The schema id this document declares.
    pub schema: String,
    /// The content address of the payload.
    pub artifact_id: String,
    /// The payload's IANA media type.
    pub media_type: String,
    /// The payload's length in bytes.
    pub size_bytes: u64,
    /// When the artifact was created, as RFC 3339, spelled as the producer spelled it.
    pub created_at: String,
    /// Who produced it.
    pub producer: Producer,
    /// Who asked for it.
    pub requester: Option<String>,
    /// Who reviewed it.
    pub reviewers: Vec<String>,
    /// The activity this artifact answers.
    pub source_event: Option<String>,
    /// The retention assigned to it, with the concrete window the instance records.
    pub retention: Retention,
    /// Where it lives.
    pub storage: Storage,
    /// Free text.
    pub notes: Option<String>,
}

impl Manifest {
    /// Build a manifest, refusing anything that would not be evidence.
    ///
    /// The schema id is taken from the contract; everything else is checked here rather than at signing time,
    /// so a producer learns what is wrong with its document before anything is signed over it.
    ///
    /// The timestamp and the size are arguments: this crate owns no clock and reads no files, so a producer
    /// supplies both and a test can name them.
    ///
    /// # Errors
    ///
    /// [`Error::MissingProducer`], [`Error::BadParticipant`], [`Error::MissingDigest`],
    /// [`Error::NotContentAddressed`], [`Error::MissingField`], [`Error::InvalidTimestamp`],
    /// [`Error::UnknownRetention`], [`Error::MissingRetentionWindow`],
    /// [`Error::UnexpectedRetentionWindow`], [`Error::SchemaViolation`].
    pub fn new(contract: &Contract, parts: Parts) -> Result<Self, Error> {
        if contract.schema.trim().is_empty() {
            return Err(Error::UnknownSchema(contract.schema.clone()));
        }
        let manifest = Self {
            schema: contract.schema.clone(),
            artifact_id: parts.artifact_id,
            media_type: parts.media_type,
            size_bytes: parts.size_bytes,
            created_at: parts.created_at,
            producer: parts.producer,
            requester: parts.requester,
            reviewers: parts.reviewers,
            source_event: parts.source_event,
            retention: parts.retention,
            storage: parts.storage,
            notes: parts.notes,
        };
        manifest.validate(contract)?;
        Ok(manifest)
    }

    /// Check the manifest against the contract, and against itself.
    ///
    /// The order of the checks is the order a reader would ask the questions: is there a producer, is there a
    /// digest, does the rest of the document hold together, and is the retention still registered. A
    /// signature is *not* checked here -- that is [`sign::verify`]'s job, and the two are separate on purpose.
    ///
    /// # Errors
    ///
    /// [`Error::UnknownSchema`] when the document declares another contract's schema,
    /// [`Error::MissingProducer`], [`Error::BadParticipant`], [`Error::MissingDigest`],
    /// [`Error::NotContentAddressed`], [`Error::MissingField`], [`Error::InvalidTimestamp`],
    /// [`Error::UnknownRetention`], [`Error::MissingRetentionWindow`],
    /// [`Error::UnexpectedRetentionWindow`], [`Error::SchemaViolation`].
    pub fn validate(&self, contract: &Contract) -> Result<(), Error> {
        if self.schema != contract.schema {
            return Err(Error::UnknownSchema(self.schema.clone()));
        }
        self.producer.check(&contract.participants)?;
        contract.address.digest(&self.artifact_id)?;
        for (name, value) in [
            ("media_type", self.media_type.as_str()),
            ("created_at", self.created_at.as_str()),
        ] {
            if value.trim().is_empty() {
                return Err(Error::MissingField(name));
            }
        }
        time::check(&self.created_at)?;
        self.retention.check(&contract.retention)?;
        for field in self.requester.iter().chain(self.reviewers.iter()) {
            if field.trim().is_empty() {
                return Err(Error::SchemaViolation(
                    "a requester or reviewer reference is empty".to_owned(),
                ));
            }
            if !contract.participants.accepts(field) {
                return Err(Error::BadParticipant(field.clone()));
            }
        }
        if let Some(event) = &self.source_event {
            if event.trim().is_empty() {
                return Err(Error::SchemaViolation(
                    "the source event reference is empty".to_owned(),
                ));
            }
            if !contract.participants.accepts(event) {
                return Err(Error::BadParticipant(event.clone()));
            }
        }
        for (index, reviewer) in self.reviewers.iter().enumerate() {
            if self
                .reviewers
                .iter()
                .skip(index + 1)
                .any(|other| other == reviewer)
            {
                return Err(Error::SchemaViolation(format!(
                    "reviewer {reviewer:?} is listed twice"
                )));
            }
        }
        self.storage.check()
    }

    /// The digest the manifest cites.
    ///
    /// # Errors
    ///
    /// [`Error::MissingDigest`] when the id is empty, [`Error::NotContentAddressed`] when it is not a content
    /// address under the contract's rule.
    pub fn digest<'a>(&'a self, address: &AddressRule) -> Result<&'a str, Error> {
        address.digest(&self.artifact_id)
    }

    /// The signature the document itself publishes, if it publishes one.
    ///
    /// An absent or empty `storage.signed_manifest` is a refusal rather than `None`, because the source
    /// contract's own note calls an empty signature field "a finding": a manifest that looks signed and is
    /// not is worse than one that admits it is unsigned.
    ///
    /// # Errors
    ///
    /// [`Error::MissingSignature`].
    pub fn published_signature(&self) -> Result<&str, Error> {
        match self.storage.signed_manifest.as_deref() {
            Some(value) if !value.trim().is_empty() => Ok(value),
            _ => Err(Error::MissingSignature),
        }
    }

    /// The manifest as a JSON value, in the contract's shape.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        map.insert("schema".to_owned(), Value::Text(self.schema.clone()));
        map.insert(
            "artifact_id".to_owned(),
            Value::Text(self.artifact_id.clone()),
        );
        map.insert(
            "media_type".to_owned(),
            Value::Text(self.media_type.clone()),
        );
        map.insert("size_bytes".to_owned(), size_value(self.size_bytes));
        map.insert(
            "created_at".to_owned(),
            Value::Text(self.created_at.clone()),
        );
        map.insert("producer".to_owned(), self.producer.to_value());
        if let Some(requester) = &self.requester {
            map.insert("requester".to_owned(), Value::Text(requester.clone()));
        }
        if !self.reviewers.is_empty() {
            map.insert(
                "reviewers".to_owned(),
                Value::Array(self.reviewers.iter().cloned().map(Value::Text).collect()),
            );
        }
        if let Some(event) = &self.source_event {
            map.insert("source_event".to_owned(), Value::Text(event.clone()));
        }
        map.insert(
            "retention".to_owned(),
            Value::Text(self.retention.name().to_owned()),
        );
        if let Some(window) = self.retention.window() {
            map.insert(
                "retention_window".to_owned(),
                Value::Text(window.to_owned()),
            );
        }
        map.insert("storage".to_owned(), self.storage.to_value());
        if let Some(notes) = &self.notes {
            map.insert("notes".to_owned(), Value::Text(notes.clone()));
        }
        Value::Object(map)
    }

    /// Read a manifest.
    ///
    /// Structural only: this decides whether the document is shaped like a manifest. Whether it *is* one --
    /// the schema id, the producer's shape, the retention class still being registered -- is
    /// [`Manifest::validate`]'s question, and needs a [`Contract`].
    ///
    /// An unrecognised key is refused rather than dropped. It would sit inside the signed bytes, and a
    /// document that loses a field on the way through cannot be verified against a tag over the original.
    ///
    /// # Errors
    ///
    /// [`Error::MissingField`], [`Error::MissingProducer`], [`Error::MissingDigest`],
    /// [`Error::SchemaViolation`].
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::SchemaViolation(
                "the manifest is not an object".to_owned(),
            ));
        };
        for key in map.keys() {
            if !matches!(
                key.as_str(),
                "schema"
                    | "artifact_id"
                    | "media_type"
                    | "size_bytes"
                    | "created_at"
                    | "producer"
                    | "requester"
                    | "reviewers"
                    | "source_event"
                    | "retention"
                    | "retention_window"
                    | "storage"
                    | "notes"
            ) {
                return Err(Error::SchemaViolation(format!(
                    "the manifest carries unrecognised key {key:?}"
                )));
            }
        }
        let text = |name: &'static str| -> Result<String, Error> {
            match map.get(name) {
                Some(Value::Text(text)) => Ok(text.clone()),
                Some(_) => Err(Error::SchemaViolation(format!(
                    "the manifest's {name} is not a string"
                ))),
                None => Err(Error::MissingField(name)),
            }
        };
        let optional = |name: &'static str| -> Result<Option<String>, Error> {
            match map.get(name) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Text(text)) => Ok(Some(text.clone())),
                // A loader that typed an unquoted scalar as a timestamp: normalised the way the canonical
                // rule normalises it, which is the only form a verifier can reproduce.
                Some(Value::Timestamp(text)) => Ok(Some(time::normalise(text)?)),
                Some(_) => Err(Error::SchemaViolation(format!(
                    "the manifest's {name} is not a string"
                ))),
            }
        };
        let plain = |name: &'static str| -> Result<String, Error> {
            match map.get(name) {
                // A string is never touched: whatever the producer wrote is what the canonical bytes carry.
                Some(Value::Text(text)) => Ok(text.clone()),
                Some(Value::Timestamp(text)) => time::normalise(text),
                Some(_) => Err(Error::SchemaViolation(format!(
                    "the manifest's {name} is not a string"
                ))),
                None => Err(Error::MissingField(name)),
            }
        };
        let size_bytes = match map.get("size_bytes") {
            Some(Value::Integer(value)) => u64::try_from(*value)
                .map_err(|_| Error::SchemaViolation(format!("size_bytes {value} is negative")))?,
            Some(Value::UInteger(value)) => *value,
            Some(_) => {
                return Err(Error::SchemaViolation(
                    "size_bytes is not an integer".to_owned(),
                ));
            }
            None => return Err(Error::MissingField("size_bytes")),
        };
        let reviewers = match map.get("reviewers") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| match item {
                    Value::Text(text) => Ok(text.clone()),
                    _ => Err(Error::SchemaViolation(
                        "reviewers holds a non-string".to_owned(),
                    )),
                })
                .collect::<Result<Vec<_>, _>>()?,
            Some(_) => {
                return Err(Error::SchemaViolation(
                    "reviewers is not an array".to_owned(),
                ));
            }
        };
        let producer = match map.get("producer") {
            Some(value) => Producer::from_value(value)?,
            None => return Err(Error::MissingProducer),
        };
        let retention_name = match map.get("retention") {
            Some(Value::Text(text)) => text.clone(),
            Some(_) => {
                return Err(Error::SchemaViolation(
                    "retention is not a string".to_owned(),
                ));
            }
            None => return Err(Error::MissingField("retention")),
        };
        let window = optional("retention_window")?;
        let storage = match map.get("storage") {
            Some(value) => Storage::from_value(value)?,
            None => return Err(Error::MissingField("storage")),
        };
        Ok(Self {
            schema: text("schema")?,
            artifact_id: match map.get("artifact_id") {
                Some(Value::Text(text)) if text.trim().is_empty() => {
                    return Err(Error::MissingDigest);
                }
                _ => text("artifact_id")?,
            },
            media_type: text("media_type")?,
            size_bytes,
            created_at: plain("created_at")?,
            producer,
            requester: optional("requester")?,
            reviewers,
            source_event: optional("source_event")?,
            retention: Retention::from_parts(&retention_name, window),
            storage,
            notes: optional("notes")?,
        })
    }

    /// The bytes a signature covers: the manifest as canonical JSON.
    ///
    /// The signature field is stripped by the canonical form, not here, so the bytes are identical whether
    /// the signature was published beside the manifest or embedded in `storage.signed_manifest`.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] when the document cannot be canonicalised.
    pub fn canonical(&self) -> Result<Vec<u8>, Error> {
        canonical_json::canonical_bytes(&self.to_value())
            .map_err(|error| Error::Malformed(error.to_string()))
    }
}

/// A size as the JSON value the canonical form writes.
fn size_value(size_bytes: u64) -> Value {
    i64::try_from(size_bytes).map_or(Value::UInteger(size_bytes), Value::Integer)
}

/// The payload check, the signature check, and the one helper that runs both in order.
///
/// [`verify_evidence`] does not merge the two answers: it runs [`sign::verify`] first and [`payload::verify`]
/// second, and whichever refuses names itself. A caller that needs to act on the difference -- retry the
/// fetch, or escalate to the signer -- calls them separately.
///
/// # Errors
///
/// Anything either check refuses.
pub fn verify_evidence(
    manifest: &Manifest,
    block: &SignatureBlock,
    verifier: &dyn Verifier,
    policy: &Policy<'_>,
    contract: &Contract,
    payload: &[u8],
) -> Result<(), Error> {
    sign::verify(manifest, block, verifier, policy, contract)?;
    payload::verify(manifest, contract, payload)
}

/// Why a manifest was refused, or why it did not verify.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// A required field was absent or empty.
    MissingField(&'static str),
    /// The producer was absent, or one of its two references was empty.
    MissingProducer,
    /// The artifact id was absent or empty, so there is no digest to check anything against.
    MissingDigest,
    /// The document publishes no signature, so there is nothing to verify against it.
    MissingSignature,
    /// The signing key was missing or empty.
    MissingKey,
    /// A classed retention carries no window, so nothing says how long the artifact is kept.
    MissingRetentionWindow(String),
    /// The marker carries a window, so something says how long an unclassified artifact is kept.
    UnexpectedRetentionWindow(String),
    /// The artifact id is not a content address, so this is a claim about bytes rather than a citation of
    /// them.
    NotContentAddressed(String),
    /// A participant reference is not spelled the way the deployment spells one.
    BadParticipant(String),
    /// The retention name is not registered in the table.
    UnknownRetention(String),
    /// The document declares a schema id the contract does not accept.
    UnknownSchema(String),
    /// The signature declares a scope the policy does not accept.
    UnknownScope(String),
    /// The algorithm is not one this crate implements, or not the one the policy configured.
    Algorithm(String),
    /// A timestamp is not an RFC 3339 date-time.
    InvalidTimestamp(String),
    /// The document does not conform to the contract's shape.
    SchemaViolation(String),
    /// The tag does not cover these bytes.
    BadSignature(String),
    /// The payload does not hash to the digest the manifest cites.
    PayloadDigestMismatch {
        /// The digest the manifest claims.
        claimed: String,
        /// The digest the bytes actually have.
        observed: String,
    },
    /// The payload's length is not the length the manifest records.
    PayloadSizeMismatch {
        /// The size the manifest records.
        claimed: u64,
        /// The size the bytes actually have.
        observed: u64,
    },
    /// A field was of the wrong type, or a document cannot be canonicalised.
    Malformed(String),
}

impl Error {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingField(_) => "missing_field",
            Self::MissingProducer => "missing_producer",
            Self::MissingDigest => "missing_digest",
            Self::MissingSignature => "missing_signature",
            Self::MissingKey => "missing_key",
            Self::MissingRetentionWindow(_) => "missing_retention_window",
            Self::UnexpectedRetentionWindow(_) => "unexpected_retention_window",
            Self::NotContentAddressed(_) => "not_content_addressed",
            Self::BadParticipant(_) => "bad_participant",
            Self::UnknownRetention(_) => "unknown_retention",
            Self::UnknownSchema(_) => "unknown_schema",
            Self::UnknownScope(_) => "unknown_scope",
            Self::Algorithm(_) => "unknown_algorithm",
            Self::InvalidTimestamp(_) => "invalid_timestamp",
            Self::SchemaViolation(_) => "schema_violation",
            Self::BadSignature(_) => "bad_signature",
            Self::PayloadDigestMismatch { .. } => "payload_digest_mismatch",
            Self::PayloadSizeMismatch { .. } => "payload_size_mismatch",
            Self::Malformed(_) => "malformed_payload",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingField(name) => write!(f, "required field {name} is missing or empty"),
            Self::MissingProducer => f.write_str(
                "the producer is missing or empty; a manifest whose producer cannot be named is not \
                 evidence",
            ),
            Self::MissingDigest => {
                f.write_str("the artifact id is missing or empty, so there is no digest to verify")
            }
            Self::MissingSignature => f.write_str(
                "the manifest publishes no signature; an empty signature field is a finding, not a pass",
            ),
            Self::MissingKey => f.write_str("the signing key is missing or empty"),
            Self::MissingRetentionWindow(name) => write!(
                f,
                "retention class {name:?} is recorded with no window; a classed artifact records the \
                 concrete window even when it equals the class default"
            ),
            Self::UnexpectedRetentionWindow(name) => write!(
                f,
                "{name:?} is the marker for an unassigned class and cannot carry a window; assign a class \
                 instead"
            ),
            Self::NotContentAddressed(artifact_id) => write!(
                f,
                "artifact id {artifact_id:?} is not a content address; hold the bytes and cite their digest \
                 rather than citing a name"
            ),
            Self::BadParticipant(participant) => write!(
                f,
                "{participant:?} is not a participant reference this deployment recognises"
            ),
            Self::UnknownRetention(name) => write!(
                f,
                "retention {name:?} is not registered in the retention table; an unregistered class is \
                 invalid even when it is well formed"
            ),
            Self::UnknownSchema(schema) => write!(
                f,
                "schema {schema:?} is not the one this contract accepts"
            ),
            Self::UnknownScope(scope) => write!(
                f,
                "the signature covers {scope:?}, not the scope this deployment accepts; refusing to guess \
                 at the canonical form"
            ),
            Self::Algorithm(name) => write!(
                f,
                "algorithm {name:?} is not one this crate implements, or not the one the policy configured"
            ),
            Self::InvalidTimestamp(text) => write!(
                f,
                "{text:?} is not an RFC 3339 date-time with a real date and time of day"
            ),
            Self::SchemaViolation(detail) => {
                write!(f, "the manifest violates the contract: {detail}")
            }
            Self::BadSignature(detail) => write!(f, "the signature is not valid: {detail}"),
            Self::PayloadDigestMismatch { claimed, observed } => write!(
                f,
                "the payload hashes to {observed}, not to the {claimed} the manifest cites; the manifest is \
                 a valid claim about different bytes"
            ),
            Self::PayloadSizeMismatch { claimed, observed } => write!(
                f,
                "the payload is {observed} bytes, not the {claimed} the manifest records"
            ),
            Self::Malformed(detail) => write!(f, "the document is malformed: {detail}"),
        }
    }
}

impl std::error::Error for Error {}
