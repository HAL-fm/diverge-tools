//! `payload-boundary` — what a judgement gate is permitted to transmit.
//!
//! The gate decides on exactly what it is handed, so this crate is the single place that turns a raw
//! event envelope into gate state, and the single place that enforces the payload boundary. Nothing
//! here sends anything: it produces the state a caller *may* send, and refusing to produce it is how
//! this crate says no.
//!
//! Two rules are load-bearing, and both are structural rather than conventional:
//!
//! 1. **Sanitise before egress, always.** [`sanitize_message`] runs before any state is built, and the
//!    message text is only ever reachable through it. [`GateState::to_json`] emits an allow-list of
//!    fields, so a field added to the envelope later cannot leak by being copied along.
//! 2. **The mode is explicit.** [`Mode`] is an argument with no default and no `Default` impl, so a
//!    caller cannot accidentally select the wider one. A policy that carries no mode is a refusal
//!    ([`Mode::parse`] returns `None`), never a silent fallback.
//!
//! # Modes
//!
//! * [`Mode::StructuredOnly`] — no log text at all. The gate can judge severity and transience but
//!   cannot resolve a fine-grained fault class, because two different faults with identical structured
//!   fields produce identical state (and therefore identical fingerprints — see below).
//! * [`Mode::SanitizedContent`] — adds `sanitized_preview`: the log line with internal addresses,
//!   credentials and path prefixes removed, then passed through [`redact`]'s catalogue, then capped at
//!   [`MAX_PREVIEW_CHARS`].
//!
//! The second mode is the one that needs a policy decision, which is why it cannot be the default.
//!
//! # Fingerprints
//!
//! [`state_fingerprint`] is the SHA-256 of the state's canonical form, computed through
//! `canonical-json`, so two deployments agree on it. It is used to collapse identical events inside a
//! cache window, and that makes one property a safety requirement rather than a nicety: **the mode is
//! part of the fingerprint**. Two events that differ only by their message must *not* collapse in
//! [`Mode::StructuredOnly`] into one decision that was made about the other's text, and must separate in
//! [`Mode::SanitizedContent`]. Both are tested.
//!
//! # Deviations from the reference implementation
//!
//! * **The preview is passed through a redaction catalogue as well.** The reference's three rules
//!   (address, credential, path) are kept verbatim and still run first; the catalogue then catches what
//!   they do not name — addresses in IPv6, card numbers, private keys, JSON log lines carrying a secret
//!   under a key. This is stricter than the reference and it changes the token for an address from
//!   `[internal-ip]` only if the address is not already gone, which it is: the reference's rule runs
//!   first, so its token survives. If the catalogue cannot be built the preview is dropped entirely
//!   rather than falling back to the three rules: text the catalogue never saw is not a preview.
//! * **Three gaps in the reference's rules are closed here**, each with a regression test: the
//!   credential value class spans a base64 body (`/`, `+`, `=`) instead of stopping at the first slash;
//!   a private-key body is masked from its header to its footer, or to the end of a truncated line; and
//!   `key is <value>` masks the value rather than the word `is` that follows the key.
//! * **A malformed envelope is an error.** The reference reads missing fields as `None` and wrong types
//!   through Python's truthiness (`bool("false")` is `True`). Here a nested object of the wrong type, or
//!   a non-boolean error flag, refuses the whole state rather than producing a plausible one: a gate
//!   that decides on a guess is worse than one that declines.
//! * **The cap is applied after redaction, and never in the middle of a mask.** A truncated
//!   `[REDACTED:ph` would be a leak-shaped artefact in an audit record.
//!
//! # Example
//!
//! ```
//! use payload_boundary::{derive_state, field_names, state_fingerprint, Mode};
//! use serde_json::json;
//!
//! fn main() -> Result<(), payload_boundary::Error> {
//!     let envelope = json!({
//!         "tenant_id": "t-7",
//!         "event_meta": {
//!             "is_error": true,
//!             "status_code": 503,
//!             "raw_message": "upstream 192.0.2.7 refused token=abc123 for /srv/app/api"
//!         },
//!         "host_meta": { "container": "worker" }
//!     });
//!
//!     let state = derive_state(&envelope, Mode::StructuredOnly)?;
//!     assert!(state.is_error);
//!     assert_eq!(state.status_code, Some(503));
//!     assert!(state.sanitized_preview.is_none());
//!
//!     let wider = derive_state(&envelope, Mode::SanitizedContent)?;
//!     let preview = wider.sanitized_preview.clone().unwrap_or_default();
//!     assert!(!preview.contains("192.0.2.7"));
//!     assert!(!preview.contains("abc123"));
//!
//!     // The mode is part of the fingerprint, so the two states cannot collapse in a cache window.
//!     assert_ne!(state_fingerprint(&state)?, state_fingerprint(&wider)?);
//!     assert!(field_names(Mode::StructuredOnly).contains(&"tenant_id"));
//!     assert!(field_names(Mode::SanitizedContent).contains(&"sanitized_preview"));
//!     Ok(())
//! }
//! ```

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value as Json, json};

/// The longest preview this boundary will let out, in characters.
pub const MAX_PREVIEW_CHARS: usize = 250;

/// What the state is allowed to carry.
///
/// No `Default`: the mode is a decision, and a decision needs an author.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// Structured fields only. No log text leaves.
    StructuredOnly,
    /// Structured fields plus a capped, redacted preview of the log line.
    SanitizedContent,
}

impl Mode {
    /// Every mode.
    pub const ALL: [Self; 2] = [Self::StructuredOnly, Self::SanitizedContent];

    /// The wire form, which is also the value a policy declares.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StructuredOnly => "structured_only",
            Self::SanitizedContent => "sanitized_content",
        }
    }

    /// Parse the wire form. `None` means the caller wrote something this crate does not know, which is
    /// a refusal: an unrecognised mode name must never be read as the narrower one either, because the
    /// operator's intent is unknown and the wider one may be what their contract forbids.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.as_str() == text.trim())
    }
}

impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Why a state could not be produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The mode is not one this crate knows.
    UnknownMode {
        /// What was asked for.
        mode: String,
    },
    /// The envelope is not shaped like an envelope, or a field has the wrong type.
    Malformed {
        /// Where, and what was found there.
        detail: String,
    },
}

impl Error {
    /// The stable code for this refusal. Every other crate in this workspace returns one, so a
    /// caller can route a refusal without parsing prose; these two are the whole of what this crate
    /// can refuse.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownMode { .. } => "unknown_mode",
            Self::Malformed { .. } => "malformed",
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownMode { mode } => write!(
                f,
                "unknown state mode '{mode}'; expected one of structured_only, sanitized_content"
            ),
            Self::Malformed { detail } => write!(f, "malformed envelope: {detail}"),
        }
    }
}

impl std::error::Error for Error {}

/// The log-derived state a judgement gate may be given.
///
/// Every field is allow-listed by construction: there is no catch-all map, so a key added to the
/// envelope cannot ride along into the state by default.
#[derive(Debug, Clone, PartialEq)]
pub struct GateState {
    /// The tenant the event belongs to.
    pub tenant_id: Option<String>,
    /// The organisation, where the deployment has one.
    pub organization: Option<String>,
    /// The environment name (`production`, `staging`), not a hostname.
    pub environment: Option<String>,
    /// Whether the event describes an error.
    pub is_error: bool,
    /// The severity the detector reported, before any judgement.
    pub reported_severity: Option<String>,
    /// An HTTP or protocol status, when the event carries one.
    pub status_code: Option<i64>,
    /// The stream the line came from (`stderr`, `stdout`).
    pub stream: Option<String>,
    /// When the event happened, as the envelope spelled it.
    pub timestamp: Option<String>,
    /// The container or workload name.
    pub container: Option<String>,
    /// The host name.
    pub hostname: Option<String>,
    /// Which of these fields the caller was allowed to send.
    pub mode: Mode,
    /// The capped, sanitised preview: present only in [`Mode::SanitizedContent`].
    pub sanitized_preview: Option<String>,
}

impl GateState {
    /// The state as JSON, with every key present (absent values are `null`).
    ///
    /// Keys are always present rather than omitted so that the canonical form — and therefore the
    /// fingerprint — cannot differ between two deployments that disagree about whether to write a null.
    #[must_use]
    pub fn to_json(&self) -> Json {
        let mut map = Map::new();
        map.insert("tenant_id".to_owned(), opt(&self.tenant_id));
        map.insert("organization".to_owned(), opt(&self.organization));
        map.insert("environment".to_owned(), opt(&self.environment));
        map.insert("is_error".to_owned(), json!(self.is_error));
        map.insert("reported_severity".to_owned(), opt(&self.reported_severity));
        map.insert(
            "status_code".to_owned(),
            match self.status_code {
                Some(code) => json!(code),
                None => Json::Null,
            },
        );
        map.insert("stream".to_owned(), opt(&self.stream));
        map.insert("timestamp".to_owned(), opt(&self.timestamp));
        map.insert("container".to_owned(), opt(&self.container));
        map.insert("hostname".to_owned(), opt(&self.hostname));
        map.insert("state_mode".to_owned(), json!(self.mode.as_str()));
        if self.mode == Mode::SanitizedContent {
            map.insert("sanitized_preview".to_owned(), opt(&self.sanitized_preview));
        }
        Json::Object(map)
    }
}

fn opt(value: &Option<String>) -> Json {
    match value {
        Some(text) => json!(text),
        None => Json::Null,
    }
}

/// `[internal-ip]`, `[REDACTED]` and a bare basename: the reference's three rules, in its order.
///
/// These are not generic redaction rules and the port keeps them verbatim: an internal address is
/// replaced with a token that still says *what* was removed (`[internal-ip]`), and a path keeps its
/// final component, which is usually the only part that carries meaning.
///
/// The patterns are the reference's own, compiled once. Rust's `\b` is Unicode-aware where Python's is
/// ASCII by default, which can differ for a word ending in a non-ASCII letter — the port is stricter
/// there, and nothing in this crate depends on the difference.
#[must_use]
pub fn sanitize_message(raw: &str) -> String {
    if raw.is_empty() {
        return String::new();
    }
    let cleaned = PRIVATE_KEY.replace_all(raw, "[REDACTED:private-key]");
    let cleaned = IPV4.replace_all(&cleaned, "[internal-ip]");
    let cleaned = KEY_IS.replace_all(&cleaned, "${1}=[REDACTED]");
    let cleaned = CREDENTIAL.replace_all(&cleaned, "${1}=[REDACTED]");
    let cleaned = PATH.replace_all(&cleaned, "${2}");
    cleaned.trim().to_owned()
}

/// A private-key body, header to footer, or to the end of the text when the preview is truncated.
///
/// Before the other rules, because a key body is base64: the credential rule has no keyword to find in
/// it, and the path rule would happily cut it in half at a `/`.
static PRIVATE_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|\z)",
    )
    .expect("the private-key pattern compiles")
});

/// `key is <value>` as well as `key=<value>`: prose puts a word between the key and its value.
static KEY_IS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(Bearer|token|secret|password|key)\s+is\s+[a-zA-Z0-9_\-./+=]+")
        .expect("the key-is pattern compiles")
});

static IPV4: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}\b").expect("the address pattern compiles")
});

static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    // `/`, `+` and `=` are added to the reference's value class: a base64 secret is a secret, and the
    // reference's class stopped at the first `/`, leaving most of one in the clear.
    Regex::new(r"(?i)(Bearer|token|secret|password|key)[=:\s]+[a-zA-Z0-9_\-./+=]+")
        .expect("the credential pattern compiles")
});

static PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(/[a-zA-Z0-9_\-]+)+/([a-zA-Z0-9_\-\.]+)").expect("the path pattern compiles")
});

/// Build the state a gate is permitted to transmit.
///
/// The mode is a required argument and the only way to widen it is to name it.
///
/// # Errors
/// [`Error::Malformed`] when the envelope is not an object, a nested section is not an object, or a
/// field the state reads has the wrong type. The crate does not coerce: a string where a boolean
/// belongs is a malformed envelope, not a `false`.
pub fn derive_state(envelope: &Json, mode: Mode) -> Result<GateState, Error> {
    let object = envelope.as_object().ok_or_else(|| Error::Malformed {
        detail: "the envelope is not an object".to_owned(),
    })?;
    let event_meta = section(object, "event_meta")?;
    let host_meta = section(object, "host_meta")?;
    let tenant = section(object, "tenant")?;

    let is_error = match event_meta.get("is_error") {
        Some(Json::Bool(value)) => *value,
        Some(_) => {
            return Err(Error::Malformed {
                detail: "event_meta.is_error is not a boolean".to_owned(),
            });
        }
        None => match object.get("is_error") {
            Some(Json::Bool(value)) => *value,
            Some(Json::Null) | None => false,
            Some(_) => {
                return Err(Error::Malformed {
                    detail: "is_error is not a boolean".to_owned(),
                });
            }
        },
    };

    let status_code = match event_meta.get("status_code") {
        Some(Json::Number(number)) => number.as_i64(),
        Some(Json::Null) | None => None,
        Some(_) => {
            return Err(Error::Malformed {
                detail: "event_meta.status_code is not a number".to_owned(),
            });
        }
    };

    let mut state = GateState {
        tenant_id: text(object, "tenant_id")?,
        organization: text(object, "org_id")?,
        environment: text(&tenant, "environment")?,
        is_error,
        reported_severity: text(object, "severity")?,
        status_code,
        stream: text(&event_meta, "stream")?,
        timestamp: text(&event_meta, "timestamp")?,
        container: text(&host_meta, "container")?,
        hostname: text(&host_meta, "hostname")?,
        mode,
        sanitized_preview: None,
    };

    if mode == Mode::SanitizedContent {
        let raw = text(&event_meta, "raw_message")?.unwrap_or_default();
        state.sanitized_preview = preview(&raw);
    }
    Ok(state)
}

fn section(object: &Map<String, Json>, key: &str) -> Result<Map<String, Json>, Error> {
    match object.get(key) {
        Some(Json::Object(section)) => Ok(section.clone()),
        Some(Json::Null) | None => Ok(Map::new()),
        Some(_) => Err(Error::Malformed {
            detail: format!("{key} is not an object"),
        }),
    }
}

fn text(object: &Map<String, Json>, key: &str) -> Result<Option<String>, Error> {
    match object.get(key) {
        Some(Json::String(text)) => Ok(Some(text.clone())),
        Some(Json::Null) | None => Ok(None),
        Some(_) => Err(Error::Malformed {
            detail: format!("{key} is not a string"),
        }),
    }
}

/// The preview: the reference's rules, then the catalogue, then the cap.
///
/// `None` when the redaction catalogue cannot be built. The alternative — sending the text the
/// reference's three rules produced — is text the catalogue never saw, and a preview that is only
/// partly checked is worse than no preview: it looks sanitised.
#[must_use]
pub fn preview(raw: &str) -> Option<String> {
    let sanitized = sanitize_message(raw);
    let redactor = redact::Redactor::defaults().ok()?;
    let redaction = redactor.redact_text(&sanitized);
    let redacted = redaction.text().unwrap_or(&sanitized).to_owned();
    Some(cut(&redacted, MAX_PREVIEW_CHARS))
}

/// Truncate to `limit` characters without cutting a mask in half.
fn cut(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let truncated: String = text.chars().take(limit).collect();
    match (truncated.rfind('['), truncated.rfind(']')) {
        (Some(open), Some(close)) if open > close => truncated[..open].to_owned(),
        (Some(open), None) => truncated[..open].to_owned(),
        _ => truncated,
    }
}

/// The state's fingerprint: the SHA-256 of its canonical form.
///
/// # Errors
/// A state the canonicaliser refuses. It cannot happen for a [`GateState`] — every field is a string,
/// a boolean, an integer or null — and returning a `Result` keeps the crate from claiming otherwise.
pub fn state_fingerprint(state: &GateState) -> Result<String, Error> {
    let text = serde_json::to_string(&state.to_json()).map_err(|error| Error::Malformed {
        detail: error.to_string(),
    })?;
    let value = canonical_json::from_json(&text).map_err(|error| Error::Malformed {
        detail: error.to_string(),
    })?;
    canonical_json::canonical_sha256(&value).map_err(|error| Error::Malformed {
        detail: error.to_string(),
    })
}

/// The count of fields the state carries, for a caller that wants to assert the allow-list's size.
#[must_use]
pub fn field_names(mode: Mode) -> Vec<&'static str> {
    let mut fields = vec![
        "container",
        "environment",
        "hostname",
        "is_error",
        "organization",
        "reported_severity",
        "state_mode",
        "status_code",
        "stream",
        "tenant_id",
        "timestamp",
    ];
    if mode == Mode::SanitizedContent {
        fields.push("sanitized_preview");
    }
    fields.sort_unstable();
    fields
}

/// A state as an ordered map, for a caller that would rather match on keys than read fields.
#[must_use]
pub fn as_map(state: &GateState) -> BTreeMap<String, Json> {
    match state.to_json() {
        Json::Object(map) => map.into_iter().collect(),
        _ => BTreeMap::new(),
    }
}
