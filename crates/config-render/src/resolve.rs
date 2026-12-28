//! The fallback resolver: an identity name answered from DNS, then the document, then the cache.
//!
//! Three sources, tried in that order, and every answer names the one that produced it:
//!
//! 1. the TXT record at `<name>.<suffix>.<zone>`, which carries the relay, the community and the
//!    key, and nothing about purpose;
//! 2. the well-known document, read by exact name, which carries purpose and subject as well;
//! 3. the last-known-good cache entry, returned with `stale: true` and its age.
//!
//! # The cache is a plan, not a write
//!
//! A successful DNS or document answer returns a [`CacheEntry`] beside the answer, and writing it is
//! the caller's to do or not do. In the reference the cache write happened inside the DNS attempt and
//! its `OSError` was caught as a DNS failure, so a read-only cache directory threw away a perfectly
//! good answer and fell through to the next source. Here a store that refuses is a fact the caller
//! reports; the answer is already returned.
//!
//! # A DNS answer does not lose what the document knew
//!
//! A DNS answer carries no purpose and no subject. The reference overwrote a richer cached entry
//! with the thinner DNS one, so the next offline answer lost the purpose it had. The cache entry
//! this crate returns keeps the cached purpose and subject when the new answer does not carry them;
//! the answer itself stays faithful to its source and reports them as absent.
//!
//! # What stays with the caller
//!
//! The query, the fetch, the store, the clock and the key comparison. The crate takes the DNS text,
//! the document text, a cache snapshot and the current instant, and returns an answer plus an
//! optional cache update.

use std::collections::BTreeMap;

use crate::base64;
use crate::error::Error;
use crate::identity::{IdentityDeployment, identity_owner};
use crate::identity_drift::Attempt;
use crate::json;
use crate::profile::Profile;
use crate::value::Value;

/// Where an answer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// The TXT record.
    Dns,
    /// The well-known document.
    WellKnown,
    /// The last-known-good cache.
    Cache,
}

impl Source {
    /// The word an answer carries.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dns => "dns",
            Self::WellKnown => "well-known",
            Self::Cache => "cache",
        }
    }
}

/// How an answer was produced and what was tried first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provenance {
    /// The source that answered.
    pub source: Source,
    /// Whether the answer is older than the moment it was asked for.
    pub stale: bool,
    /// Every source tried before the one that answered, in order.
    pub checked: Vec<String>,
    /// A human-readable note: the owner name, the URL, or the cache entry's age.
    pub detail: String,
}

/// A resolved identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The name that was asked for.
    pub name: String,
    /// The relay the identity is registered on, with a scheme.
    pub relay: String,
    /// The community, when the source carries one.
    pub community_id: Option<String>,
    /// The public key as 64 lowercase hexadecimal characters.
    pub key: String,
    /// The purpose, when the source carries one.
    pub purpose: Option<String>,
    /// The agent record identifier, when the source carries one.
    pub subject: Option<String>,
    /// How the answer was produced.
    pub provenance: Provenance,
}

/// One cache entry: the last-known-good answer for one name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntry {
    /// The relay.
    pub relay: String,
    /// The community.
    pub community_id: Option<String>,
    /// The key as lowercase hexadecimal.
    pub key: String,
    /// The purpose.
    pub purpose: Option<String>,
    /// The agent record identifier.
    pub subject: Option<String>,
    /// When the entry was recorded, in seconds since the Unix epoch as the caller counts them.
    pub fetched_at: i64,
    /// The source the entry was recorded from.
    pub source: Source,
}

/// A cache snapshot, as the caller read it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cache {
    /// The entries, by name.
    pub identities: BTreeMap<String, CacheEntry>,
}

impl Cache {
    /// An empty cache.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The entry for a name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&CacheEntry> {
        self.identities.get(name)
    }

    /// Record an entry under the name it answers for.
    pub fn insert(&mut self, name: impl Into<String>, entry: CacheEntry) {
        self.identities.insert(name.into(), entry);
    }
}

/// A resolved answer and the cache entry a caller may write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resolution {
    /// The answer.
    pub answer: Answer,
    /// The entry to store, when the answer came from a source that should be remembered.
    pub cache_update: Option<CacheEntry>,
}

/// What the caller read before asking for a decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveRequest<'a> {
    /// The identity name.
    pub name: &'a str,
    /// The TXT text at the identity's owner name.
    pub dns: Attempt<&'a str>,
    /// The well-known document, as served.
    pub well_known: Attempt<&'a str>,
    /// The cache snapshot.
    pub cache: &'a Cache,
    /// The current instant, in the caller's seconds.
    pub now: i64,
}

/// Every source failed and there is no last-known-good entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolveError {
    name: String,
    attempts: Vec<(Source, String)>,
}

impl ResolveError {
    /// The name that could not be resolved.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Every source tried and why it did not answer, in order.
    #[must_use]
    pub fn attempts(&self) -> &[(Source, String)] {
        &self.attempts
    }

    /// The stable reason code.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        "unresolved"
    }
}

impl std::fmt::Display for ResolveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "cannot resolve {:?}: ", self.name)?;
        let mut first = true;
        for (source, detail) in &self.attempts {
            if !first {
                f.write_str("; ")?;
            }
            first = false;
            write!(f, "{}: {detail}", source.as_str())?;
        }
        Ok(())
    }
}

impl std::error::Error for ResolveError {}

/// The fields a TXT record carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxtFields {
    fields: BTreeMap<String, String>,
}

impl TxtFields {
    /// The value of a field.
    #[must_use]
    pub fn get(&self, field: &str) -> Option<&str> {
        self.fields.get(field).map(String::as_str)
    }

    /// Every field, sorted by name.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.fields
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
    }
}

/// Parse a TXT value into its `k=v` fields.
///
/// Fields are separated by `;` and each is trimmed. A part with no `=` is ignored, as the reference
/// ignored it: a trailing separator is not a field. A field that appears twice is refused, because
/// the second value would silently win and two readers could disagree about which one the record
/// means.
///
/// # Errors
///
/// [`Error::RepeatedTxtField`], [`Error::TxtNotVersioned`] when `v` is not the profile's tag, or
/// [`Error::MissingTxtField`] for `relay` and `key`.
pub fn parse_txt(value: &str, version_tag: &str) -> Result<TxtFields, Error> {
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    for part in value.split(';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if key.is_empty() {
            continue;
        }
        if fields.insert(key.to_owned(), value.to_owned()).is_some() {
            return Err(Error::RepeatedTxtField {
                field: key.to_owned(),
            });
        }
    }
    let declared = fields.get("v").cloned().unwrap_or_default();
    if declared != version_tag {
        return Err(Error::TxtNotVersioned {
            got: declared,
            expected: version_tag.to_owned(),
        });
    }
    for required in ["relay", "key"] {
        if fields.get(required).is_none_or(|value| value.is_empty()) {
            return Err(Error::MissingTxtField { field: required });
        }
    }
    Ok(TxtFields { fields })
}

/// A key as 64 lowercase hexadecimal characters: hex as written, or strict base64 of 32 bytes.
///
/// # Errors
///
/// [`Error::InvalidKey`] when the value is neither.
pub fn key_to_hex(value: &str) -> Result<String, Error> {
    let trimmed = value.trim();
    if trimmed.len() == 64 && trimmed.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Ok(trimmed.to_ascii_lowercase());
    }
    let raw = base64::decode(trimmed)?;
    if raw.len() != 32 {
        return Err(Error::InvalidKey {
            detail: format!("decodes to {} bytes, expected 32", raw.len()),
        });
    }
    Ok(bytes_to_hex(&raw))
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        out.push(char::from_digit(u32::from(byte >> 4), 16).unwrap_or('0'));
        out.push(char::from_digit(u32::from(byte & 0x0f), 16).unwrap_or('0'));
    }
    out
}

/// A relay with a scheme: `wss://` is prepended when the value carries none.
#[must_use]
pub fn normalise_relay(value: &str) -> String {
    let value = value.trim();
    if value.contains("://") {
        value.to_owned()
    } else {
        format!("wss://{value}")
    }
}

/// The owner name a DNS answer is read from.
///
/// # Errors
///
/// The name and deployment errors of [`identity_owner`].
pub fn query_name(
    name: &str,
    deployment: &IdentityDeployment,
    profile: &Profile,
) -> Result<String, Error> {
    identity_owner(name, deployment, profile)
}

/// Resolve an identity name.
///
/// # Errors
///
/// [`ResolveError`] when no source answered and the cache holds no entry for the name; it carries
/// every attempt and why each one failed.
pub fn resolve(
    request: &ResolveRequest<'_>,
    deployment: &IdentityDeployment,
    profile: &Profile,
) -> Result<Resolution, ResolveError> {
    let name = request.name;
    let owner = identity_owner(name, deployment, profile).map_err(|error| ResolveError {
        name: name.to_owned(),
        attempts: vec![(Source::Dns, error.to_string())],
    })?;
    let mut checked: Vec<String> = Vec::new();
    let mut attempts: Vec<(Source, String)> = Vec::new();

    if let Some(outcome) = try_dns(request, &owner, &mut checked, profile) {
        match outcome {
            Ok(answer) => return Ok(resolved(answer, request)),
            Err(error) => attempts.push((Source::Dns, error.to_string())),
        }
    }
    if let Some(outcome) = try_well_known(request, deployment, &mut checked) {
        match outcome {
            Ok(answer) => return Ok(resolved(answer, request)),
            Err(error) => attempts.push((Source::WellKnown, error.to_string())),
        }
    }

    let Some(cached) = request.cache.get(name) else {
        return Err(ResolveError {
            name: name.to_owned(),
            attempts,
        });
    };
    let age = checked_age(request.now, cached.fetched_at);
    Ok(Resolution {
        cache_update: None,
        answer: Answer {
            name: name.to_owned(),
            relay: cached.relay.clone(),
            community_id: cached.community_id.clone(),
            key: cached.key.clone(),
            purpose: cached.purpose.clone(),
            subject: cached.subject.clone(),
            provenance: Provenance {
                source: Source::Cache,
                stale: true,
                checked,
                detail: format!("last-known-good from {} ({age}s old)", cached.fetched_at),
            },
        },
    })
}

fn resolved(answer: Answer, request: &ResolveRequest<'_>) -> Resolution {
    let update = cache_update(&answer, request.cache.get(request.name), request.now);
    Resolution {
        answer,
        cache_update: Some(update),
    }
}

/// The DNS attempt: `None` when the caller did not make one.
fn try_dns(
    request: &ResolveRequest<'_>,
    owner: &str,
    checked: &mut Vec<String>,
    profile: &Profile,
) -> Option<Result<Answer, Error>> {
    match &request.dns {
        Attempt::Skipped => None,
        Attempt::Unreadable(detail) => {
            checked.push(format!("dns:{owner}"));
            Some(Err(Error::Unreadable {
                detail: detail.clone(),
            }))
        }
        Attempt::Read(text) => {
            checked.push(format!("dns:{owner}"));
            Some(dns_answer(request.name, text, owner, checked, profile))
        }
    }
}

/// The well-known attempt: `None` when the caller did not make one.
fn try_well_known(
    request: &ResolveRequest<'_>,
    deployment: &IdentityDeployment,
    checked: &mut Vec<String>,
) -> Option<Result<Answer, Error>> {
    match &request.well_known {
        Attempt::Skipped => None,
        Attempt::Unreadable(detail) => {
            if let Some(url) = deployment.well_known_url.as_deref() {
                checked.push(format!("well-known:{url}"));
            }
            Some(Err(Error::Unreadable {
                detail: detail.clone(),
            }))
        }
        Attempt::Read(text) => {
            let Some(url) = deployment.well_known_url.clone() else {
                return Some(Err(Error::MissingField {
                    field: "well_known_url",
                }));
            };
            checked.push(format!("well-known:{url}"));
            Some(well_known_answer(request.name, text, &url, checked))
        }
    }
}

/// How old a cache entry is, never negative.
///
/// The subtraction is checked: a clock that has gone backwards - a caller that restored a snapshot,
/// or two hosts with drifting clocks - reports an age of zero rather than wrapping to a number near
/// the end of time.
#[must_use]
pub fn checked_age(now: i64, fetched_at: i64) -> i64 {
    now.checked_sub(fetched_at)
        .filter(|age| *age >= 0)
        .unwrap_or(0)
}

fn dns_answer(
    name: &str,
    text: &str,
    owner: &str,
    checked: &[String],
    profile: &Profile,
) -> Result<Answer, Error> {
    let fields = parse_txt(text, &profile.identity.version_tag)?;
    let relay = fields.get("relay").unwrap_or_default();
    let key = fields.get("key").unwrap_or_default();
    Ok(Answer {
        name: name.to_owned(),
        relay: normalise_relay(relay),
        community_id: fields.get("community").map(str::to_owned),
        key: key_to_hex(key)?,
        purpose: None,
        subject: None,
        provenance: Provenance {
            source: Source::Dns,
            stale: false,
            checked: checked.to_vec(),
            detail: format!("TXT {owner}"),
        },
    })
}

fn well_known_answer(
    name: &str,
    text: &str,
    url: &str,
    checked: &[String],
) -> Result<Answer, Error> {
    let document = json::parse(text)?;
    let Some(map) = document.as_map() else {
        return Err(Error::Json {
            detail: "document is not a mapping".to_owned(),
        });
    };
    let relay = map
        .get("relay")
        .and_then(Value::as_str)
        .ok_or(Error::MissingDocumentField { field: "relay" })?;
    let identities =
        map.get("identities")
            .and_then(Value::as_map)
            .ok_or(Error::MissingDocumentField {
                field: "identities",
            })?;
    let Some(identity) = identities.get(name).and_then(Value::as_map) else {
        return Err(Error::IdentityNotPublished {
            name: name.to_owned(),
        });
    };
    let key = identity
        .get("key")
        .and_then(Value::as_str)
        .ok_or(Error::MissingDocumentField { field: "key" })?;
    Ok(Answer {
        name: name.to_owned(),
        relay: normalise_relay(relay),
        community_id: map
            .get("community_id")
            .and_then(Value::as_str)
            .map(str::to_owned),
        key: key_to_hex(key)?,
        purpose: identity
            .get("purpose")
            .and_then(Value::as_str)
            .map(str::to_owned),
        subject: identity
            .get("subject")
            .and_then(Value::as_str)
            .map(str::to_owned),
        provenance: Provenance {
            source: Source::WellKnown,
            stale: false,
            checked: checked.to_vec(),
            detail: url.to_owned(),
        },
    })
}

fn cache_update(answer: &Answer, cached: Option<&CacheEntry>, now: i64) -> CacheEntry {
    CacheEntry {
        relay: answer.relay.clone(),
        community_id: answer.community_id.clone(),
        key: answer.key.clone(),
        purpose: answer
            .purpose
            .clone()
            .or_else(|| cached.and_then(|entry| entry.purpose.clone())),
        subject: answer
            .subject
            .clone()
            .or_else(|| cached.and_then(|entry| entry.subject.clone())),
        fetched_at: now,
        source: answer.provenance.source,
    }
}

#[cfg(test)]
mod tests {
    use super::{checked_age, key_to_hex, normalise_relay, parse_txt};

    #[test]
    fn a_key_is_accepted_as_hex_or_base64_and_answered_in_lowercase() {
        let hex = "9e6a0087d01a9e17a7b8b7ef98428d13d437517d4a1127b990fba9b85707efa2";
        let base = "nmoAh9AanhenuLfvmEKNE9Q3UX1KESe5kPupuFcH76I=";
        assert_eq!(key_to_hex(hex).expect("hex"), hex);
        assert_eq!(key_to_hex(base).expect("base64"), hex);
        assert_eq!(key_to_hex(&hex.to_uppercase()).expect("uppercase hex"), hex);
        assert_eq!(
            key_to_hex("not-a-key").expect_err("not a key").code(),
            "invalid-base64"
        );
    }

    #[test]
    fn a_relay_without_a_scheme_gets_one() {
        assert_eq!(
            normalise_relay("relay.example.test"),
            "wss://relay.example.test"
        );
        assert_eq!(
            normalise_relay("https://relay.example.test"),
            "https://relay.example.test"
        );
    }

    #[test]
    fn a_repeated_field_is_refused_rather_than_last_wins() {
        let refused = parse_txt("v=v1; relay=a; key=b; key=c", "v1").expect_err("a repeat");
        assert_eq!(refused.code(), "repeated-txt-field");
    }

    #[test]
    fn an_age_never_goes_negative() {
        assert_eq!(checked_age(100, 40), 60);
        assert_eq!(checked_age(40, 100), 0);
        assert_eq!(checked_age(i64::MIN, i64::MAX), 0);
    }
}
