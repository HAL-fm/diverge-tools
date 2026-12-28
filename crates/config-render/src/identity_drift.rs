//! The identity-plane gate: the published document and the published records, compared as values.
//!
//! Two surfaces, compared differently:
//!
//! - the well-known document is parsed on both sides and compared as a document, so formatting is
//!   not drift and an added, removed or changed identity is named;
//! - the DNS projection is compared as a map from owner name to logical TXT value, so a record that
//!   carries the same fields in the same order is in sync whatever TTL the zone serves, and a
//!   changed value is printed as a pair.
//!
//! # Reading live TXT values
//!
//! A resolver prints a long TXT value as several quoted chunks. The reference joined them by
//! stripping only the outer quotes of each chunk, which keeps the separating space *inside* the
//! value and turns one value into a different string from the one that was published. Here the live
//! side arrives already joined as one logical value per owner, and [`join_chunks`] does that
//! joining: each chunk must be quoted, its outer quotes are removed, and the results are
//! concatenated with nothing between them.
//!
//! # Reading an identity out of an owner name
//!
//! The name is recovered by removing the known suffix and zone, not by taking the text before the
//! first dot. A dotted identity name would be refused at render (`invalid-identity-name`), and the
//! parse here agrees with the render rather than silently reading `a` out of `a.b`.

use std::collections::BTreeMap;

use crate::error::{DriftReport, Error};
use crate::identity::IdentityRender;
use crate::profile::Profile;

/// A live surface, as the caller read it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Attempt<T> {
    /// The caller did not read this surface, or was told not to.
    #[default]
    Skipped,
    /// The caller read it.
    Read(T),
    /// The caller tried and could not read it: the message says why.
    Unreadable(String),
}

impl<T> Attempt<T> {
    /// Whether the surface was read.
    #[must_use]
    pub const fn was_read(&self) -> bool {
        matches!(self, Self::Read(_))
    }
}

/// The two live surfaces the identity gate compares.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdentityLive {
    /// The published well-known document, as served.
    pub well_known: Attempt<String>,
    /// The published DNS projection, one logical TXT value per owner plus `__srv__`.
    pub dns: Attempt<BTreeMap<String, String>>,
}

/// The difference between two well-known documents, `""` when there is none.
///
/// The shape of the message is the reference's: one line per added identity, one per removed, one
/// per changed top-level field, one per changed identity, and `documents differ` for a difference
/// none of those names (an extra top-level field, for instance).
#[must_use]
pub fn diff_well_known(live: &str, rendered: &str) -> String {
    let live = match crate::json::parse(live) {
        Ok(value) => value,
        Err(error) => return format!("published document is not JSON: {error}"),
    };
    let Ok(rendered) = crate::json::parse(rendered) else {
        return "published document is not JSON: the rendered document is not JSON".to_owned();
    };
    if live == rendered {
        return String::new();
    }
    let live_identities = identities(&live);
    let rendered_identities = identities(&rendered);
    let mut lines: Vec<String> = Vec::new();
    for name in rendered_identities
        .keys()
        .filter(|name| !live_identities.contains_key(*name))
    {
        lines.push(format!("+ identity {name}"));
    }
    for name in live_identities
        .keys()
        .filter(|name| !rendered_identities.contains_key(*name))
    {
        lines.push(format!("- identity {name} (published, not in the records)"));
    }
    for field in ["relay", "community_id"] {
        let left = live.as_map().and_then(|map| map.get(field));
        let right = rendered.as_map().and_then(|map| map.get(field));
        if left != right {
            lines.push(format!(
                "~ {field}: {} -> {}",
                json_text(left),
                json_text(right)
            ));
        }
    }
    for (name, identity) in &live_identities {
        if rendered_identities
            .get(name)
            .is_some_and(|theirs| theirs != identity)
        {
            lines.push(format!("~ identity {name} changed"));
        }
    }
    if lines.is_empty() {
        return "documents differ".to_owned();
    }
    lines.join("\n")
}

fn identities(document: &crate::value::Value) -> BTreeMap<String, crate::value::Value> {
    let mut out = BTreeMap::new();
    if let Some(map) = document
        .as_map()
        .and_then(|map| map.get("identities"))
        .and_then(|value| value.as_map())
    {
        for (name, value) in map.iter() {
            out.insert(name.to_owned(), value.clone());
        }
    }
    out
}

fn json_text(value: Option<&crate::value::Value>) -> String {
    match value {
        None => "absent".to_owned(),
        Some(value) => crate::json::write_body(value),
    }
}

/// The difference between two DNS projections, `""` when there is none.
///
/// One line per owner, sorted by owner, with the published value and the rendered one.
#[must_use]
pub fn diff_dns(live: &BTreeMap<String, String>, rendered: &BTreeMap<String, String>) -> String {
    let mut names: Vec<&String> = live.keys().chain(rendered.keys()).collect();
    names.sort_unstable();
    names.dedup();
    let mut lines: Vec<String> = Vec::new();
    for name in names {
        let left = live.get(name);
        let right = rendered.get(name);
        if left != right {
            lines.push(format!(
                "~ {name}: {} -> {}",
                optional_text(left),
                optional_text(right)
            ));
        }
    }
    lines.join("\n")
}

fn optional_text(value: Option<&String>) -> String {
    match value {
        None => "absent".to_owned(),
        Some(value) => format!("{value:?}"),
    }
}

/// Join the quoted chunks a resolver printed for one TXT value into the value itself.
///
/// # Errors
///
/// [`Error::Json`] with the detail `chunk is not quoted` when a chunk does not begin and end with a
/// quote: a caller that hands over text it did not read as chunks would otherwise get a value with
/// quotes in it, and the gate would report drift nobody can fix.
pub fn join_chunks(chunks: &[String]) -> Result<String, Error> {
    let mut out = String::new();
    for chunk in chunks {
        let trimmed = chunk.trim();
        let inner = trimmed
            .strip_prefix('"')
            .and_then(|rest| rest.strip_suffix('"'));
        let Some(inner) = inner else {
            return Err(Error::Json {
                detail: format!("chunk is not quoted: {chunk:?}"),
            });
        };
        out.push_str(inner);
    }
    Ok(out)
}

/// The rendered zone fragment read back into the shape a live read produces.
///
/// # Errors
///
/// [`Error::MissingField`] when the deployment declares no zone, or a name error for the service
/// label.
pub fn rendered_dns_snapshot(
    zone_text: &str,
    profile: &Profile,
    deployment: &crate::identity::IdentityDeployment,
) -> Result<BTreeMap<String, String>, Error> {
    if deployment.dns_zone.is_empty() {
        return Err(Error::MissingField { field: "dns.zone" });
    }
    let zone = deployment
        .dns_zone
        .strip_suffix('.')
        .unwrap_or(&deployment.dns_zone);
    let service = deployment
        .service
        .clone()
        .unwrap_or_else(|| profile.identity.service.clone());
    let suffix = deployment
        .identity_suffix
        .clone()
        .unwrap_or_else(|| profile.identity.identity_suffix.clone());
    let mut out = BTreeMap::new();
    for line in crate::identity::zone_lines(zone_text) {
        let Some((owner, rest)) = line.split_once(' ') else {
            continue;
        };
        let owner = owner.strip_suffix('.').unwrap_or(owner);
        let tokens: Vec<&str> = rest.split_whitespace().collect();
        let tokens = if tokens.len() >= 4
            && tokens
                .get(1)
                .is_some_and(|token| token.eq_ignore_ascii_case("IN"))
        {
            tokens.get(3..).unwrap_or_default()
        } else {
            tokens.as_slice()
        };
        if owner == format!("{service}.{zone}") {
            out.insert("__srv__".to_owned(), tokens.join(" "));
        } else if let Some(name) = identity_of(owner, &suffix, zone) {
            let value = rest
                .split_once("TXT")
                .map(|(_, value)| value.trim())
                .unwrap_or(rest.trim());
            let value = value.strip_prefix('"').unwrap_or(value);
            let value = value.strip_suffix('"').unwrap_or(value);
            out.insert(name, value.to_owned());
        }
    }
    Ok(out)
}

/// The identity a rendered owner name carries: the part before the known suffix and zone.
fn identity_of(owner: &str, suffix: &str, zone: &str) -> Option<String> {
    let tail = format!(".{suffix}.{zone}");
    owner
        .strip_suffix(tail.as_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
}

/// The gate: the report a caller renders into a verdict.
#[must_use]
pub fn identity_drift(
    render: &IdentityRender,
    profile: &Profile,
    deployment: &crate::identity::IdentityDeployment,
    live: &IdentityLive,
) -> DriftReport {
    let mut report = DriftReport::in_sync();
    match &live.well_known {
        Attempt::Skipped => {}
        Attempt::Unreadable(detail) => report.push("well-known", format!("unreadable: {detail}")),
        Attempt::Read(text) => {
            let difference = diff_well_known(text, &render.well_known);
            if !difference.is_empty() {
                report.push("well-known", difference);
            }
        }
    }
    match &live.dns {
        Attempt::Skipped => {}
        Attempt::Unreadable(detail) => report.push("dns", format!("unreadable: {detail}")),
        Attempt::Read(published) => {
            match rendered_dns_snapshot(&render.zone, profile, deployment) {
                Err(error) => report.push("dns", format!("unreadable: {error}")),
                Ok(rendered) => {
                    let difference = diff_dns(published, &rendered);
                    if !difference.is_empty() {
                        report.push("dns", difference);
                    }
                }
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::{diff_dns, diff_well_known, join_chunks};
    use std::collections::BTreeMap;

    #[test]
    fn an_added_and_a_removed_identity_are_named() {
        let live =
            r#"{"relay": "wss://x", "identities": {"old": {"key": "a"}, "same": {"key": "b"}}}"#;
        let rendered =
            r#"{"relay": "wss://x", "identities": {"new": {"key": "c"}, "same": {"key": "b"}}}"#;
        let difference = diff_well_known(live, rendered);
        assert!(difference.contains("+ identity new"));
        assert!(difference.contains("- identity old (published, not in the records)"));
    }

    #[test]
    fn identical_documents_are_in_sync() {
        let document =
            r#"{"relay": "wss://x", "community_id": "c", "identities": {"a": {"key": "k"}}}"#;
        assert_eq!(diff_well_known(document, document), "");
    }

    #[test]
    fn a_dns_value_change_is_a_pair_sorted_by_owner() {
        let mut live = BTreeMap::new();
        live.insert("beta".to_owned(), "a".to_owned());
        live.insert("alpha".to_owned(), "a".to_owned());
        let mut rendered = BTreeMap::new();
        rendered.insert("beta".to_owned(), "b".to_owned());
        rendered.insert("alpha".to_owned(), "a".to_owned());
        let difference = diff_dns(&live, &rendered);
        assert!(difference.starts_with("~ beta:"));
    }

    #[test]
    fn chunks_are_unquoted_individually_and_joined_without_a_separator() {
        let chunks = vec!["\"v=v1; rel\"".to_owned(), "\"ay=host\"".to_owned()];
        assert_eq!(
            join_chunks(&chunks).expect("joined"),
            "v=v1; relay=host".to_owned()
        );
        assert!(join_chunks(&["v=v1".to_owned()]).is_err());
    }
}
