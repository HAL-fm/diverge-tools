//! The three transforms, as values in and values out.
//!
//! Each one keeps its crate's refusal rather than flattening it: a document that is not JSON, a
//! registry that does not parse and a text the redactor cannot compile are three different answers,
//! and each carries the stable code its crate already defines, so a caller can key on it. Nothing
//! here invents a code of its own except where the failure is this image's (an argument that is not
//! the shape its schema declares).

use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

/// The canonical bytes of a JSON document, and the SHA-256 of those bytes.
pub const CANONICALIZE: &str = "canonicalize";
/// What `canonicalize` does.
pub const CANONICALIZE_DESCRIPTION: &str = "Canonicalise a JSON document into the bytes a signature covers: \
keys sorted, compact separators, UTF-8, signature fields stripped, timestamps normalised. Returns the \
canonical text and its lowercase hex SHA-256. A document that is not JSON, or that holds something the \
canonical form refuses (a float, a non-ASCII key), is refused with the crate's own code rather than \
approximated.";

/// The arguments of [`CANONICALIZE`].
#[derive(Debug, Deserialize, JsonSchema)]
pub struct Canonicalize {
    /// The document, as JSON text. A string, not an object: the point is to canonicalise the bytes
    /// the caller actually holds.
    pub document: String,
}

/// A text with its sensitive parts replaced, and the categories that were replaced.
pub const REDACT: &str = "redact_text";
/// What `redact_text` does.
pub const REDACT_DESCRIPTION: &str = "Redact one text with the crate's bundled catalog: value shapes \
(keys, tokens, addresses), sensitive key names and operator literals. Text in, text out, plus the \
categories redacted in order. The categories are reported and the values never are, so the answer is \
safe to log.";

/// The arguments of [`REDACT`].
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RedactText {
    /// The text to redact.
    pub text: String,
}

/// The classification of one identifier against a registry the caller supplies.
pub const CLASSIFY: &str = "classify_identifier";
/// What `classify_identifier` does.
pub const CLASSIFY_DESCRIPTION: &str = "Classify one identifier token against a registry supplied as \
data: which registered prefix it is an instance of and the role that prefix carries, a declaration \
rather than an instance, or a denial with the reference's code (I6/PATTERN, I6/UNREGISTERED, \
I6/UNREGISTERED-DIALECT, PROHIBITED). The registry is an argument because the crate holds no built-in \
vocabulary.";

/// The arguments of [`CLASSIFY`].
#[derive(Debug, Deserialize, JsonSchema)]
pub struct ClassifyIdentifier {
    /// The registry document, as JSON text: the prefixes the caller treats as identifiers, with the
    /// roles they carry.
    pub registry: String,
    /// The token to classify.
    pub token: String,
}

/// A refusal, in the same shape whichever crate produced it.
fn refused(code: &str, message: impl Into<String>) -> Value {
    json!({ "refused": true, "code": code, "message": message.into() })
}

/// [`CANONICALIZE`].
pub fn canonicalize(arguments: &Canonicalize) -> Value {
    let value = match canonical_json::from_json(&arguments.document) {
        Ok(value) => value,
        Err(error) => return refused("not-json", error.to_string()),
    };
    let canonical = match canonical_json::canonical_string(&value) {
        Ok(text) => text,
        Err(error) => return refused(error_code(&error), error.to_string()),
    };
    let digest = match canonical_json::canonical_sha256(&value) {
        Ok(digest) => digest,
        Err(error) => return refused(error_code(&error), error.to_string()),
    };
    json!({
        "refused": false,
        "canonical": canonical,
        "sha256": digest,
        "bytes": canonical.len(),
    })
}

/// The canonical form's own code, taken from the kind of refusal rather than from its prose, so a
/// caller can key on it.
fn error_code(error: &canonical_json::Error) -> &'static str {
    match error.kind() {
        canonical_json::Kind::FloatRefused(_) => "float-refused",
        canonical_json::Kind::NonAsciiKey(_) => "non-ascii-key",
        canonical_json::Kind::NotATimestamp(_) => "not-a-timestamp",
        canonical_json::Kind::NotADate(_) => "not-a-date",
        canonical_json::Kind::Unparseable(_) => "not-json",
    }
}

/// [`REDACT`].
pub fn redact_text(arguments: &RedactText) -> Value {
    let redactor = match redact::Redactor::defaults() {
        Ok(redactor) => redactor,
        Err(error) => return refused("catalog-unavailable", error.to_string()),
    };
    let redaction = redactor.redact_text(&arguments.text);
    let text = match &redaction.data {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    };
    json!({
        "refused": false,
        "text": text,
        "redacted": redaction.redacted,
    })
}

/// [`CLASSIFY`].
pub fn classify_identifier(arguments: &ClassifyIdentifier) -> Value {
    let registry = match naming_profile::Registry::from_json(&arguments.registry) {
        Ok(registry) => registry,
        Err(error) => return refused("registry-unreadable", error.to_string()),
    };
    match registry.classify(&arguments.token) {
        naming_profile::Verdict::Ok { prefix, role } => json!({
            "refused": false,
            "verdict": "instance",
            "prefix": prefix,
            "role": role,
        }),
        naming_profile::Verdict::Info { code, detail } => json!({
            "refused": false,
            "verdict": "declaration",
            "code": code,
            "detail": detail,
        }),
        naming_profile::Verdict::Denied { code, detail } => {
            json!({ "refused": true, "verdict": "denied", "code": code, "detail": detail })
        }
    }
}
