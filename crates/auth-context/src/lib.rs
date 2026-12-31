//! A signed context a command carries: who is acting, what they may run, and the bytes a key covered.
//!
//! A command is not trusted because of who claims to have sent it, or because of the channel it arrived on.
//! It is trusted only if it carries a signature over a canonical payload, made by a key this deployment
//! recognises, for this audience, inside a short window, and not seen before.
//!
//! # The shape
//!
//! [`Claims`] is the payload: version, issuer, key id, subject, roles, command, parameters, audience,
//! transaction id, nonce, an issue and expiry instant, and a scope identifier that says what the signature
//! means. [`Claims::canonical`] renders the bytes a signature covers — a scope line, then the claims as
//! canonical JSON — and [`Signed`] carries the claims with their tag.
//!
//! # What the signature covers, and why each field is inside it
//!
//! - the **scope**, so a payload signed for one purpose cannot be presented for another;
//! - the **audience**, so a command valid in one place is invalid in another;
//! - the **roles**, because a role list is a claim made by the issuer and is only as good as the signature
//!   over it — authority comes from the key, never from the chat platform's own idea of who you are;
//! - the **nonce and expiry**, so a replay is detectable: a consumer must remember nonces for at least the
//!   validity window, which is why [`verify`] takes the set to remember them in.
//!
//! # Fail closed
//!
//! Every refusal is a [`Error`] with a stable [`code`](Error::code), and [`verify`] never returns a partial
//! pass: a tampered claim, a wrong audience, an expired or not-yet-valid context, an unknown scope, an
//! unknown algorithm, an empty subject or issuer, a missing nonce, a replayed nonce, or a command the
//! caller's roles do not allow.
//!
//! The clock is a field on [`Policy`], not a call: there is no wall-clock read in this crate, so a boundary
//! test is a test of the rule and not of the machine.
//!
//! # Where this differs from the reference
//!
//! Five refusals the reference did not have, each of which turns a silent acceptance into a named one:
//!
//! 1. **`empty_subject`** — the reference never looked at the subject, so a context naming nobody verified.
//! 2. **`unknown_algorithm`** — the reference had no algorithm field at all; a deployment configures one here,
//!    and a verifier that does not match it is refused before any comparison.
//! 3. **`missing_nonce`** — the reference reported a missing nonce as `unsupported_version`, which is the
//!    wrong reason and sends a reader looking in the wrong place.
//! 4. **`malformed_payload`** — a wrongly typed claim (roles that are not a list, a timestamp that is a
//!    string) is refused with its own code instead of a `TypeError` or a mislabelled version error.
//! 5. **`wrong_audience`** — the reference's `wrong_room`; the name is the deployment's vocabulary, and this
//!    crate's is the audience.
//!
//! Kept, because it is a decision and not an accident: an **expired** context is refused *before* its
//! signature is checked, so a context that is both stale and forged reports `expired`. A consumer learns the
//! cheapest true thing first, and the reference made the same choice.
//!
//! # Example
//!
//! ```rust
//! use std::collections::BTreeSet;
//!
//! use auth_context::{
//!     CapabilityTable, Claims, Grant, HmacSha256, IssuerRule, Policy, Signer, verify,
//! };
//!
//! let table = CapabilityTable::new()
//!     .with_grant("operator", Grant::new(2, 4_096, vec!["deploy".to_owned()]));
//! let signer = HmacSha256::new(b"a key this example holds").expect("a non-empty key");
//! assert_eq!(signer.algorithm(), auth_context::Algorithm::HmacSha256);
//!
//! let claims = Claims::new(
//!     "@operator:example.com",
//!     "key-1",
//!     "@operator:example.com",
//!     "room-a",
//!     "deploy",
//! )
//! .with_roles(["operator"])
//! .with_ids("txn-1", "nonce-1")
//! .with_validity(1_000_000, 120);
//! let signed = claims.sign(&signer).expect("a context that can verify as signed");
//!
//! // The clock is a field on the policy, not a call.
//! let policy = Policy::new(
//!     auth_context::DEFAULT_SCOPE,
//!     "room-a",
//!     1_000_010,
//!     IssuerRule::new("@", "example.com"),
//!     &table,
//! );
//!
//! let mut seen = BTreeSet::new();
//! let verified = verify(&signed, &signer, &policy, Some(&mut seen)).expect("a first use verifies");
//! assert_eq!(verified.command(), "deploy");
//! assert_eq!(verified.subject(), "@operator:example.com");
//! assert!(verified.capabilities.allows("deploy"));
//!
//! // The same context again is a replay, and a replay carries its own code.
//! let replay = verify(&signed, &signer, &policy, Some(&mut seen))
//!     .expect_err("the nonce is now remembered");
//! assert_eq!(replay.code(), "replayed");
//! ```

#![deny(missing_docs)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use canonical_json::Value;

pub mod capability;
pub mod sign;

pub use capability::{Capabilities, CapabilityTable, Grant, capabilities_for, command_allowed};
pub use sign::{Algorithm, HmacSha256, Signature, Signer, Verifier};

/// The contract version this crate writes and accepts.
pub const CONTRACT_VERSION: u32 = 1;

/// The scope identifier this crate writes when a caller does not name one.
pub const DEFAULT_SCOPE: &str = "auth-context.canonical/v1";

/// A suggested validity window, in seconds. Nothing applies it: [`Claims::new`] starts at `0`/`0`
/// and a caller that wants a window passes this to [`Claims::with_validity`], or a number of its own.
pub const DEFAULT_TTL_S: i64 = 120;

/// The default clock skew allowance, in seconds.
pub const DEFAULT_CLOCK_SKEW_S: i64 = 30;

/// Why a context was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The content carried no context under the expected key.
    MissingContext(String),
    /// The version is not [`CONTRACT_VERSION`].
    UnsupportedVersion(u32),
    /// The issuer is empty or does not match the deployment's rule.
    BadIssuer(String),
    /// The subject is empty: a context that names nobody.
    EmptySubject,
    /// The audience the context was signed for is not the one it arrived on.
    WrongAudience(String),
    /// The scope inside the signed bytes is not the one this deployment accepts.
    UnknownScope(String),
    /// The context's expiry, plus skew, is in the past.
    Expired {
        /// When it expired, in epoch seconds.
        expires_at: i64,
        /// The caller's clock.
        now: i64,
    },
    /// The context is not valid yet, less skew.
    NotYetValid {
        /// When it becomes valid, in epoch seconds.
        issued_at: i64,
        /// The caller's clock.
        now: i64,
    },
    /// The tag does not cover these bytes, or the key id is missing or empty.
    BadSignature(String),
    /// The verifier's algorithm is not the one this deployment configured.
    Algorithm(String),
    /// A claim was absent or of the wrong type.
    Malformed(String),
    /// The nonce is empty.
    MissingNonce,
    /// The nonce has been seen inside the validity window.
    Replayed(String),
    /// The caller's roles do not allow the command.
    CommandNotAllowed {
        /// The command.
        command: String,
        /// Which roles granted something.
        granted_by: Vec<String>,
    },
    /// The signing key was missing or empty.
    MissingKey,
}

impl Error {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MissingContext(_) => "missing_context",
            Self::UnsupportedVersion(_) => "unsupported_version",
            Self::BadIssuer(_) => "bad_issuer",
            Self::EmptySubject => "empty_subject",
            Self::WrongAudience(_) => "wrong_audience",
            Self::UnknownScope(_) => "unknown_scope",
            Self::Expired { .. } => "expired",
            Self::NotYetValid { .. } => "not_yet_valid",
            Self::BadSignature(_) => "bad_signature",
            Self::Algorithm(_) => "unknown_algorithm",
            Self::Malformed(_) => "malformed_payload",
            Self::MissingNonce => "missing_nonce",
            Self::Replayed(_) => "replayed",
            Self::CommandNotAllowed { .. } => "command_not_allowed",
            Self::MissingKey => "missing_key",
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingContext(key) => {
                write!(f, "the content carries no auth context under {key:?}")
            }
            Self::UnsupportedVersion(version) => {
                write!(f, "context version {version} is not {CONTRACT_VERSION}")
            }
            Self::BadIssuer(issuer) => write!(
                f,
                "issuer {issuer:?} is empty or outside the realm this deployment accepts"
            ),
            Self::EmptySubject => f.write_str("the context names no subject"),
            Self::WrongAudience(audience) => {
                write!(f, "the context was signed for audience {audience:?}")
            }
            Self::UnknownScope(scope) => write!(f, "scope {scope:?} is not the accepted one"),
            Self::Expired { expires_at, now } => {
                write!(
                    f,
                    "the context expired at {expires_at}, and the clock reads {now}"
                )
            }
            Self::NotYetValid { issued_at, now } => {
                write!(
                    f,
                    "the context is valid from {issued_at}, and the clock reads {now}"
                )
            }
            Self::BadSignature(detail) => write!(f, "the signature is not valid: {detail}"),
            Self::Algorithm(name) => write!(
                f,
                "algorithm {name:?} is not one this crate implements, or not the configured one"
            ),
            Self::Malformed(detail) => write!(f, "the context is malformed: {detail}"),
            Self::MissingNonce => f.write_str("the context carries no nonce"),
            Self::Replayed(nonce) => write!(f, "nonce {nonce:?} has already been used"),
            Self::CommandNotAllowed {
                command,
                granted_by,
            } => write!(
                f,
                "command {command:?} is not allowed by roles [{}]",
                granted_by.join(", ")
            ),
            Self::MissingKey => f.write_str("the signing key is missing or empty"),
        }
    }
}

impl std::error::Error for Error {}

/// How an issuer must be spelled.
///
/// The reference compared against one homeserver's suffix, compiled in. That is a deployment's fact, so it is
/// supplied here: a crate for one realm is a crate nobody else can use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssuerRule {
    /// What the issuer must start with — `@` for a federated identifier.
    pub must_start_with: String,
    /// What it must end with — the realm.
    pub must_end_with: String,
}

impl IssuerRule {
    /// A rule: a prefix and a realm suffix.
    #[must_use]
    pub fn new(prefix: impl Into<String>, realm: impl Into<String>) -> Self {
        Self {
            must_start_with: prefix.into(),
            must_end_with: realm.into(),
        }
    }

    /// Whether an issuer satisfies the rule.
    #[must_use]
    pub fn accepts(&self, issuer: &str) -> bool {
        issuer.starts_with(&self.must_start_with) && issuer.ends_with(&self.must_end_with)
    }
}

/// The claims a context carries.
#[derive(Debug, Clone, PartialEq)]
pub struct Claims {
    /// The contract version.
    pub version: u32,
    /// Which identity issued it.
    pub issuer: String,
    /// Which key signed it.
    pub key_id: String,
    /// Who is acting.
    pub subject: String,
    /// How the subject is displayed, when the issuer knows.
    pub subject_display: Option<String>,
    /// The roles the issuer claims the subject holds.
    pub roles: BTreeSet<String>,
    /// What to run.
    pub command: String,
    /// The command's arguments.
    pub parameters: BTreeMap<String, Value>,
    /// What the command was issued for.
    pub audience: String,
    /// A transaction identifier, so a retry is idempotent upstream.
    pub txn_id: String,
    /// A nonce, so a replay is detectable.
    pub nonce: String,
    /// When it was issued, in epoch seconds.
    pub issued_at: i64,
    /// When it expires, in epoch seconds.
    pub expires_at: i64,
    /// What the signature means.
    pub scope: String,
    /// A provisioned principal, when the subject is linked to one.
    pub principal_urn: Option<String>,
    /// The tenant the command acts for, when it names one.
    pub tenant: Option<String>,
}

impl Claims {
    /// A context with the contract version and the default scope, and nothing that needs a clock or a
    /// generator filled in.
    #[must_use]
    pub fn new(
        issuer: impl Into<String>,
        key_id: impl Into<String>,
        subject: impl Into<String>,
        audience: impl Into<String>,
        command: impl Into<String>,
    ) -> Self {
        Self {
            version: CONTRACT_VERSION,
            issuer: issuer.into(),
            key_id: key_id.into(),
            subject: subject.into(),
            subject_display: None,
            roles: BTreeSet::new(),
            command: command.into(),
            parameters: BTreeMap::new(),
            audience: audience.into(),
            txn_id: String::new(),
            nonce: String::new(),
            issued_at: 0,
            expires_at: 0,
            scope: DEFAULT_SCOPE.to_owned(),
            principal_urn: None,
            tenant: None,
        }
    }

    /// Set the display name.
    #[must_use]
    pub fn with_display(mut self, display: impl Into<String>) -> Self {
        self.subject_display = Some(display.into());
        self
    }

    /// Set the roles.
    #[must_use]
    pub fn with_roles<I, S>(mut self, roles: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.roles = roles.into_iter().map(Into::into).collect();
        self
    }

    /// Set one parameter.
    #[must_use]
    pub fn with_parameter(mut self, key: impl Into<String>, value: Value) -> Self {
        self.parameters.insert(key.into(), value);
        self
    }

    /// Set the identifiers the deployment mints.
    #[must_use]
    pub fn with_ids(mut self, txn_id: impl Into<String>, nonce: impl Into<String>) -> Self {
        self.txn_id = txn_id.into();
        self.nonce = nonce.into();
        self
    }

    /// Set the validity window, from a caller-supplied instant.
    #[must_use]
    pub fn with_validity(mut self, issued_at: i64, ttl_s: i64) -> Self {
        self.issued_at = issued_at;
        self.expires_at = issued_at.saturating_add(ttl_s);
        self
    }

    /// Set the scope.
    #[must_use]
    pub fn with_scope(mut self, scope: impl Into<String>) -> Self {
        self.scope = scope.into();
        self
    }

    /// Name the provisioned principal.
    #[must_use]
    pub fn with_principal(mut self, urn: impl Into<String>) -> Self {
        self.principal_urn = Some(urn.into());
        self
    }

    /// Name the tenant.
    #[must_use]
    pub fn with_tenant(mut self, tenant: impl Into<String>) -> Self {
        self.tenant = Some(tenant.into());
        self
    }

    /// The claims as a JSON value: the wire shape, without a signature.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut map: BTreeMap<String, Value> = BTreeMap::new();
        map.insert("v".to_owned(), Value::Integer(i64::from(self.version)));
        map.insert("issuer".to_owned(), Value::Text(self.issuer.clone()));
        map.insert("key_id".to_owned(), Value::Text(self.key_id.clone()));
        map.insert("subject".to_owned(), Value::Text(self.subject.clone()));
        if let Some(display) = &self.subject_display {
            map.insert("subject_display".to_owned(), Value::Text(display.clone()));
        }
        map.insert(
            "roles".to_owned(),
            Value::Array(self.roles.iter().cloned().map(Value::Text).collect()),
        );
        map.insert("command".to_owned(), Value::Text(self.command.clone()));
        map.insert(
            "parameters".to_owned(),
            Value::Object(self.parameters.clone()),
        );
        map.insert("audience".to_owned(), Value::Text(self.audience.clone()));
        map.insert("txn_id".to_owned(), Value::Text(self.txn_id.clone()));
        map.insert("nonce".to_owned(), Value::Text(self.nonce.clone()));
        map.insert("issued_at".to_owned(), Value::Integer(self.issued_at));
        map.insert("expires_at".to_owned(), Value::Integer(self.expires_at));
        map.insert("signed_what".to_owned(), Value::Text(self.scope.clone()));
        if let Some(urn) = &self.principal_urn {
            map.insert("principal_urn".to_owned(), Value::Text(urn.clone()));
        }
        if let Some(tenant) = &self.tenant {
            map.insert("tenant".to_owned(), Value::Text(tenant.clone()));
        }
        Value::Object(map)
    }

    /// Read claims from a JSON value, refusing anything wrongly typed or unrecognised.
    ///
    /// An unknown claim is refused rather than ignored: it is inside the signed bytes, so a verifier that
    /// skipped it would be verifying a payload while having checked only part of it.
    ///
    /// # Errors
    ///
    /// [`Error::UnsupportedVersion`] for a version this crate does not implement, [`Error::Malformed`] for a
    /// missing, wrongly typed or unknown claim.
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::Malformed("the context is not an object".to_owned()));
        };
        let known: &[&str] = &[
            "v",
            "issuer",
            "key_id",
            "subject",
            "subject_display",
            "roles",
            "command",
            "parameters",
            "audience",
            "txn_id",
            "nonce",
            "issued_at",
            "expires_at",
            "signed_what",
            "principal_urn",
            "tenant",
        ];
        for key in map.keys() {
            if !known.contains(&key.as_str()) {
                return Err(Error::Malformed(format!("unknown claim {key:?}")));
            }
        }

        let text = |name: &str| -> Result<String, Error> {
            match map.get(name) {
                Some(Value::Text(text)) => Ok(text.clone()),
                Some(_) => Err(Error::Malformed(format!("{name} is not a string"))),
                None => Err(Error::Malformed(format!("{name} is missing"))),
            }
        };
        let optional_text = |name: &str| -> Result<Option<String>, Error> {
            match map.get(name) {
                None => Ok(None),
                Some(Value::Text(text)) => Ok(Some(text.clone())),
                Some(_) => Err(Error::Malformed(format!("{name} is not a string"))),
            }
        };
        let integer = |name: &str| -> Result<i64, Error> {
            match map.get(name) {
                Some(Value::Integer(value)) => Ok(*value),
                Some(Value::UInteger(value)) => i64::try_from(*value)
                    .map_err(|_| Error::Malformed(format!("{name} does not fit in i64"))),
                Some(_) => Err(Error::Malformed(format!("{name} is not an integer"))),
                None => Err(Error::Malformed(format!("{name} is missing"))),
            }
        };

        let version = match map.get("v") {
            Some(Value::Integer(version)) if *version >= 0 => {
                u32::try_from(*version).map_err(|_| Error::UnsupportedVersion(u32::MAX))?
            }
            Some(Value::Integer(version)) => {
                return Err(Error::UnsupportedVersion(
                    u32::try_from(*version).unwrap_or(u32::MAX),
                ));
            }
            Some(Value::UInteger(version)) => {
                return Err(Error::UnsupportedVersion(
                    u32::try_from(*version).unwrap_or(u32::MAX),
                ));
            }
            Some(_) => return Err(Error::Malformed("v is not an integer".to_owned())),
            None => return Err(Error::Malformed("v is missing".to_owned())),
        };
        if version != CONTRACT_VERSION {
            return Err(Error::UnsupportedVersion(version));
        }

        let roles = match map.get("roles") {
            None => BTreeSet::new(),
            Some(Value::Array(items)) => {
                let mut roles = BTreeSet::new();
                for item in items {
                    match item {
                        Value::Text(role) => {
                            roles.insert(role.clone());
                        }
                        _ => return Err(Error::Malformed("roles holds a non-string".to_owned())),
                    }
                }
                roles
            }
            Some(_) => return Err(Error::Malformed("roles is not a list".to_owned())),
        };

        let parameters = match map.get("parameters") {
            None => BTreeMap::new(),
            Some(Value::Object(map)) => map.clone(),
            Some(_) => return Err(Error::Malformed("parameters is not an object".to_owned())),
        };

        Ok(Self {
            version,
            issuer: text("issuer")?,
            key_id: text("key_id")?,
            subject: text("subject")?,
            subject_display: optional_text("subject_display")?,
            roles,
            command: text("command")?,
            parameters,
            audience: text("audience")?,
            txn_id: text("txn_id")?,
            nonce: text("nonce")?,
            issued_at: integer("issued_at")?,
            expires_at: integer("expires_at")?,
            scope: text("signed_what")?,
            principal_urn: optional_text("principal_urn")?,
            tenant: optional_text("tenant")?,
        })
    }

    /// The bytes a signature covers: the scope, a newline, then the claims as canonical JSON.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] when a claim cannot be canonicalised — a float or a non-ASCII key in the
    /// parameters, both of which the canonical rule refuses rather than approximating.
    pub fn canonical(&self) -> Result<Vec<u8>, Error> {
        let body = canonical_json::canonical_bytes(&self.to_value())
            .map_err(|error| Error::Malformed(error.to_string()))?;
        let mut bytes = Vec::with_capacity(self.scope.len() + 1 + body.len());
        bytes.extend_from_slice(self.scope.as_bytes());
        bytes.push(b'\n');
        bytes.extend_from_slice(&body);
        Ok(bytes)
    }

    /// Sign these claims.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] when a claim that verification will require is empty — a subject, an issuer, a
    /// nonce, a key id — or when the validity window is not a window. Signing what cannot verify makes a
    /// producer that is broken look like a consumer that is.
    pub fn sign(&self, signer: &dyn Signer) -> Result<Signed, Error> {
        if self.issuer.trim().is_empty() {
            return Err(Error::BadIssuer(self.issuer.clone()));
        }
        if self.subject.trim().is_empty() {
            return Err(Error::EmptySubject);
        }
        if self.key_id.trim().is_empty() {
            return Err(Error::Malformed("key_id is empty".to_owned()));
        }
        if self.nonce.is_empty() {
            return Err(Error::MissingNonce);
        }
        if self.expires_at <= self.issued_at {
            return Err(Error::Malformed(
                "expires_at is not after issued_at".to_owned(),
            ));
        }
        let signature = signer.sign(&self.key_id, &self.canonical()?)?;
        Ok(Signed {
            claims: self.clone(),
            signature,
        })
    }
}

/// Claims and the tag over them.
#[derive(Debug, Clone, PartialEq)]
pub struct Signed {
    /// The claims.
    pub claims: Claims,
    /// The tag over [`Claims::canonical`].
    pub signature: Signature,
}

impl Signed {
    /// The wire shape: the claims with the signature added.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let Value::Object(mut map) = self.claims.to_value() else {
            unreachable!("`Claims::to_value` always returns an object");
        };
        map.insert(
            "signature".to_owned(),
            Value::Text(self.signature.as_str().to_owned()),
        );
        Value::Object(map)
    }

    /// Read a signed context from the object a transport delivered.
    ///
    /// # Errors
    ///
    /// [`Error::BadSignature`] when the signature is absent, not a string or not hexadecimal;
    /// [`Error::Malformed`] and [`Error::UnsupportedVersion`] from the claims.
    pub fn from_value(value: &Value) -> Result<Self, Error> {
        let Value::Object(map) = value else {
            return Err(Error::Malformed("the context is not an object".to_owned()));
        };
        let signature = match map.get("signature") {
            Some(Value::Text(text)) => Signature::parse(text)?,
            Some(_) => {
                return Err(Error::BadSignature(
                    "the signature is not a string".to_owned(),
                ));
            }
            None => return Err(Error::BadSignature("the context is unsigned".to_owned())),
        };
        let Value::Object(claims) = value else {
            unreachable!("checked above");
        };
        let mut without_signature = claims.clone();
        without_signature.remove("signature");
        let claims = Claims::from_value(&Value::Object(without_signature))?;
        Ok(Self { claims, signature })
    }

    /// Read the context out of a content object under a key.
    ///
    /// The key is the deployment's — the reference compiled one in, which is a name this crate does not own.
    ///
    /// # Errors
    ///
    /// [`Error::MissingContext`] when the content has nothing under the key; otherwise as
    /// [`Signed::from_value`].
    pub fn from_content(content: &Value, key: &str) -> Result<Self, Error> {
        let Value::Object(map) = content else {
            return Err(Error::MissingContext(key.to_owned()));
        };
        match map.get(key) {
            Some(value) => Self::from_value(value),
            None => Err(Error::MissingContext(key.to_owned())),
        }
    }

    /// The bytes the tag covers.
    ///
    /// # Errors
    ///
    /// As [`Claims::canonical`].
    pub fn canonical(&self) -> Result<Vec<u8>, Error> {
        self.claims.canonical()
    }
}

/// What a deployment expects of a context.
#[derive(Debug, Clone)]
pub struct Policy<'a> {
    /// The scope this deployment accepts.
    pub scope: &'a str,
    /// The audience the command must have arrived on.
    pub audience: &'a str,
    /// The caller's clock, in epoch seconds.
    pub now: i64,
    /// How far the clocks may disagree, in seconds.
    pub clock_skew_s: i64,
    /// How an issuer must be spelled.
    pub issuer: IssuerRule,
    /// The roles and what they are worth.
    pub table: &'a CapabilityTable,
}

impl<'a> Policy<'a> {
    /// A policy with the default skew.
    #[must_use]
    pub fn new(
        scope: &'a str,
        audience: &'a str,
        now: i64,
        issuer: IssuerRule,
        table: &'a CapabilityTable,
    ) -> Self {
        Self {
            scope,
            audience,
            now,
            clock_skew_s: DEFAULT_CLOCK_SKEW_S,
            issuer,
            table,
        }
    }

    /// Change the skew allowance.
    #[must_use]
    pub fn with_skew(mut self, clock_skew_s: i64) -> Self {
        self.clock_skew_s = clock_skew_s;
        self
    }

    /// The context version this deployment accepts.
    pub const VERSION: u32 = CONTRACT_VERSION;
}

/// A context that verified, with what its roles are worth.
#[derive(Debug, Clone, PartialEq)]
pub struct Verified {
    /// The claims that were verified.
    pub claims: Claims,
    /// The capabilities the roles add up to.
    pub capabilities: Capabilities,
}

impl Verified {
    /// The command to run.
    #[must_use]
    pub fn command(&self) -> &str {
        &self.claims.command
    }

    /// The command's arguments.
    #[must_use]
    pub fn parameters(&self) -> &BTreeMap<String, Value> {
        &self.claims.parameters
    }

    /// Who is acting.
    #[must_use]
    pub fn subject(&self) -> &str {
        &self.claims.subject
    }

    /// Who is acting, in a scheme the deployment names — the actor, never the issuer.
    #[must_use]
    pub fn principal(&self, scheme: &str) -> String {
        format!("{scheme}:{}", self.claims.subject)
    }
}

/// Verify a signed context against a policy.
///
/// The order of the checks is the reference's, and it matters: the cheap structural facts are settled before
/// the signature is computed, so a context that is both expired and forged reports `expired`, and one issued
/// for another audience reports that rather than a signature failure.
///
/// `seen` is the set of nonces the consumer remembers. Passing `None` skips replay detection — which is a
/// decision a caller should make deliberately, so it is an argument rather than a default.
///
/// # Errors
///
/// Any [`Error`]; see the crate docs for the list and its order.
pub fn verify(
    signed: &Signed,
    verifier: &dyn Verifier,
    policy: &Policy<'_>,
    seen: Option<&mut BTreeSet<String>>,
) -> Result<Verified, Error> {
    let claims = &signed.claims;

    if claims.version != CONTRACT_VERSION {
        return Err(Error::UnsupportedVersion(claims.version));
    }
    if claims.issuer.trim().is_empty() || !policy.issuer.accepts(&claims.issuer) {
        return Err(Error::BadIssuer(claims.issuer.clone()));
    }
    if claims.subject.trim().is_empty() {
        return Err(Error::EmptySubject);
    }
    if claims.audience != policy.audience {
        return Err(Error::WrongAudience(claims.audience.clone()));
    }
    if claims.scope != policy.scope {
        return Err(Error::UnknownScope(claims.scope.clone()));
    }

    if policy.now > claims.expires_at.saturating_add(policy.clock_skew_s) {
        return Err(Error::Expired {
            expires_at: claims.expires_at,
            now: policy.now,
        });
    }
    if claims.issued_at.saturating_sub(policy.clock_skew_s) > policy.now {
        return Err(Error::NotYetValid {
            issued_at: claims.issued_at,
            now: policy.now,
        });
    }

    // `Algorithm` has one variant, so a verifier that disagrees with the deployment's configuration cannot
    // be constructed — the refusal is at configuration time (`Algorithm::parse`) instead. When a second
    // algorithm exists, the comparison belongs here, beside the signature check it gates.
    if claims.key_id.trim().is_empty() {
        return Err(Error::BadSignature("the key id is empty".to_owned()));
    }
    verifier.verify(&claims.key_id, &signed.canonical()?, &signed.signature)?;

    if claims.nonce.is_empty() {
        return Err(Error::MissingNonce);
    }
    if let Some(seen) = seen {
        if seen.contains(&claims.nonce) {
            return Err(Error::Replayed(claims.nonce.clone()));
        }
        seen.insert(claims.nonce.clone());
    }

    let capabilities = capabilities_for(claims.roles.iter().map(String::as_str), policy.table);
    if !command_allowed(&claims.command, &capabilities) {
        return Err(Error::CommandNotAllowed {
            command: claims.command.clone(),
            granted_by: capabilities.granted_by.clone(),
        });
    }

    Ok(Verified {
        claims: claims.clone(),
        capabilities,
    })
}
