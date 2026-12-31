//! A CloudEvents envelope a signature can cover, and the HMAC that covers it.
//!
//! Two halves of one thing: an envelope is built, canonicalised, signed once, and then delivered to as
//! many sinks as an operator registers — where a sink that fails is reported and never blocks the
//! others. Verify is in this crate, not beside it, because a signer and a verifier that do not share
//! the exact canonicalisation are two functions that agree only on the fixtures someone tried.
//!
//! # The shape
//!
//! [`Event`] is a lifecycle emission — what happened, to which system, for whom, with what outcome.
//! [`envelope::envelope`] wraps it in the CloudEvents 1.0 attribute set, and [`sign::Record`] carries
//! the envelope with its signature. The bytes a signature covers are
//! [`canonical_json::canonical_bytes`] of the envelope, so the same envelope signs to the same digest
//! whatever order its keys arrive in, and a verifier recomputes it from the parsed envelope rather
//! than from the text it was handed.
//!
//! # What is not here
//!
//! No clock, no randomness, no socket, no filesystem, no secret store. The wall clock arrives as a
//! [`envelope::Clock`], the event id as an [`envelope::IdSource`], the key as bytes the caller already
//! holds, and delivery as a [`fanout::Sink`] the caller implements. That is what lets the ported
//! assertions run on both gate targets with nothing installed.
//!
//! A signer that keeps its key in a secret store, or asks a service to sign on its behalf, implements
//! [`sign::Signer`] and is not this crate's business. One rule for those implementors, taken from the
//! reference why it exists: **never mint a key you cannot persist.** A key resolved on one call and
//! lost on the next produces signatures no verifier can recompute, and the failure looks exactly like
//! a tampered event.
//!
//! # Fail-closed defaults
//!
//! An empty key, an unknown algorithm, a signature of the wrong length or alphabet, a missing or
//! empty required attribute, a `specversion` other than `1.0`, a `time` this crate would not have
//! written, a payload that cannot be canonicalised (a float, a non-ASCII key) — each is a refusal with
//! a reason. None of them produces a signature, and none produces a `Record` a caller could deliver.
//!
//! # Example
//!
//! ```
//! use cloudevent_sign::envelope::{Counter, FixedClock, Spec};
//! use cloudevent_sign::sign::HmacSha256;
//! use cloudevent_sign::{Event, Outcome, Record};
//!
//! let spec = Spec::new("/events/").expect("an absolute prefix");
//! let event = Event::new(
//!     "procedure.finished",
//!     Outcome::Ok,
//!     "tenant-a",
//!     "system-a",
//!     "diverge:procedure:deploy",
//! );
//! let clock = FixedClock(1_767_225_600);
//! let ids = Counter::new("evt");
//! let signer = HmacSha256::new(b"a key the caller already holds").expect("a non-empty key");
//!
//! let record = Record::sign(&event, &spec, &clock, &ids, &signer).expect("a signed record");
//! assert_eq!(record.envelope.source, "/events/tenant-a/system-a");
//! record.verify(&signer).expect("the tag covers these bytes");
//!
//! // The line is canonical, so the same record renders the same bytes.
//! let line = record.to_json().expect("canonical bytes");
//! let parsed = Record::from_json(&line).expect("a feed line");
//! parsed.verify(&signer).expect("recomputed from the envelope, not the text");
//! ```

#![deny(missing_docs)]

use std::collections::BTreeMap;
use std::fmt;

pub mod envelope;
pub mod fanout;
pub mod sign;

pub use envelope::{Clock, Counter, Envelope, FixedClock, IdSource, SPEC_VERSION, Spec, envelope};
pub use fanout::{Failure, Fanout, Sink, SinkError};
pub use sign::{Algorithm, HmacSha256, Record, Signature, Signer, Verifier};

/// The terminal outcome a lifecycle event reports.
///
/// The reference carried this as free text. A typed value is a deliberate tightening: an unknown word
/// in an outcome field is a producer bug, and a signed event whose outcome nobody can interpret is
/// worse than a refused one. The two accepted spellings are the reference's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// The procedure reached its success state.
    Ok,
    /// The procedure reached its failure state.
    Failed,
}

impl Outcome {
    /// The wire spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Failed => "failed",
        }
    }

    /// Read the wire spelling, refusing anything else.
    ///
    /// # Errors
    ///
    /// [`Error::Outcome`] when the text is neither `ok` nor `failed`.
    pub fn parse(text: &str) -> Result<Self, Error> {
        match text {
            "ok" => Ok(Self::Ok),
            "failed" => Ok(Self::Failed),
            other => Err(Error::Outcome(other.to_owned())),
        }
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One lifecycle emission: what happened, to which system, for whom.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// Machine-readable event name; becomes the envelope's `type`.
    pub name: String,
    /// The terminal outcome.
    pub outcome: Outcome,
    /// Whose event it is.
    pub tenant: String,
    /// Which system it happened to.
    pub system: String,
    /// The declared procedure that produced it; becomes the envelope's `subject`.
    pub procedure: String,
    /// A human-facing reason, usually only present on failure.
    pub detail: Option<String>,
    /// Structured payload for consumers that act on the event.
    pub data: BTreeMap<String, canonical_json::Value>,
}

impl Event {
    /// Build an event with no detail and no structured payload.
    #[must_use]
    pub fn new(
        name: impl Into<String>,
        outcome: Outcome,
        tenant: impl Into<String>,
        system: impl Into<String>,
        procedure: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            outcome,
            tenant: tenant.into(),
            system: system.into(),
            procedure: procedure.into(),
            detail: None,
            data: BTreeMap::new(),
        }
    }

    /// One append-only feed record, tab-separated.
    ///
    /// `detail` is flattened to one line — tabs and newlines become spaces — because the feed's whole
    /// contract is one record per line, and a reason with a newline in it would silently become two.
    #[must_use]
    pub fn line(&self) -> String {
        let mut parts = vec![
            self.tenant.clone(),
            self.system.clone(),
            self.procedure.clone(),
            self.outcome.as_str().to_owned(),
            self.name.clone(),
        ];
        if let Some(detail) = self.detail.as_deref().filter(|text| !text.is_empty()) {
            parts.push(detail.replace(['\t', '\n'], " "));
        }
        parts.join("\t")
    }

    /// Read a [`Event::line`] record back.
    ///
    /// # Errors
    ///
    /// [`Error::Line`] when the record has fewer than five fields, or when one of the required ones is
    /// empty, or when the outcome is not a known spelling.
    pub fn parse_line(text: &str) -> Result<Self, Error> {
        let fields: Vec<&str> = text.split('\t').collect();
        if fields.len() < 5 {
            return Err(Error::Line(format!(
                "expected at least five tab-separated fields, found {}",
                fields.len()
            )));
        }
        let required = |value: &str, name: &str| {
            if value.is_empty() {
                Err(Error::Line(format!("field {name} is empty")))
            } else {
                Ok(value.to_owned())
            }
        };
        Ok(Self {
            tenant: required(fields[0], "tenant")?,
            system: required(fields[1], "system")?,
            procedure: required(fields[2], "procedure")?,
            outcome: Outcome::parse(fields[3])?,
            name: required(fields[4], "name")?,
            detail: fields.get(5).map(|detail| (*detail).to_owned()),
            data: BTreeMap::new(),
        })
    }
}

/// Why an envelope, a signature or a delivery was refused.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// A required field was empty.
    Empty(&'static str),
    /// A CloudEvents attribute was missing, of the wrong type, or unusable.
    Attribute {
        /// Which attribute.
        name: &'static str,
        /// What was wrong with it.
        problem: &'static str,
    },
    /// The `specversion` was not `1.0`.
    SpecVersion(String),
    /// A `time` this crate would not have written.
    Time(String),
    /// The outcome was neither `ok` nor `failed`.
    Outcome(String),
    /// The algorithm name is not one this crate implements.
    Algorithm(String),
    /// A signature was not 64 hexadecimal characters.
    Signature(String),
    /// The signing key was missing or empty.
    Key,
    /// A record did not have the shape a record has.
    Shape(&'static str),
    /// A feed line was not a feed line.
    Line(String),
    /// The payload could not be canonicalised.
    Canonical(canonical_json::Error),
    /// The signature did not match the bytes.
    Mismatch,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty(name) => write!(f, "{name} is empty"),
            Self::Attribute { name, problem } => write!(f, "attribute {name}: {problem}"),
            Self::SpecVersion(value) => {
                write!(f, "specversion {value:?} is not \"{SPEC_VERSION}\"")
            }
            Self::Time(value) => write!(
                f,
                "time {value:?} is not a timestamp this crate writes \
                 (YYYY-MM-DDTHH:MM:SSZ, a real civil date, no fraction and no offset)"
            ),
            Self::Outcome(value) => write!(f, "outcome {value:?} is neither \"ok\" nor \"failed\""),
            Self::Algorithm(value) => write!(
                f,
                "algorithm {value:?} is not implemented here; this crate signs hmac-sha256 only"
            ),
            Self::Signature(value) => {
                write!(f, "signature {value:?} is not 64 hexadecimal characters")
            }
            Self::Key => f.write_str("the signing key is missing or empty"),
            Self::Shape(problem) => f.write_str(problem),
            Self::Line(problem) => write!(f, "not a feed record: {problem}"),
            Self::Canonical(error) => write!(f, "{error}"),
            Self::Mismatch => f.write_str("the signature does not match the canonical bytes"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Canonical(error) => Some(error),
            _ => None,
        }
    }
}

impl From<canonical_json::Error> for Error {
    fn from(error: canonical_json::Error) -> Self {
        Self::Canonical(error)
    }
}
