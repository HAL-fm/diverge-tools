//! The identity plane: a well-known document and a zone fragment, both projections of the records.
//!
//! An agent record says who an agent is and which transport keys it holds; a purpose record says why
//! it exists and which planes it speaks on. An identity is published only when the two agree: the
//! agent holds exactly one key for the plane, that key names the deployment's relay and community,
//! and the purpose record gives the plane the speaking role. Everything the renderer cannot confirm
//! is a coded refusal, because a published identity is a claim a client will act on.
//!
//! The reference's record shape is kept: the key is hex in the well-known document and base64 in the
//! TXT record, so a client that reads either arrives at the same 32 bytes.
//!
//! # Determinism
//!
//! Entries are ordered by case-folded name, and the JSON writer sorts its keys, so two renders of
//! one record set are byte-identical whatever order the records arrived in. No timestamp is emitted.
//!
//! # Lowercase keys
//!
//! A key is normalised to lowercase hex at render. The reference rendered the record's spelling, so
//! an uppercase key reached the published document in uppercase while the resolver answered in
//! lowercase; two spellings of one key then compared unequal. This crate normalises at render and
//! the resolver normalises again on the way back, so one key has one text everywhere.

use std::collections::BTreeMap;

use crate::base64;
use crate::error::{Error, Finding};
use crate::json;
use crate::profile::Profile;
use crate::text::{dns_name, identity_label, safe_line, safe_token, safe_txt_field};
use crate::units::{Port, Ttl};
use crate::value::{Map, Value};

/// One transport key an agent holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransportKey {
    /// The transport the key is for.
    pub transport: String,
    /// The relay the key is registered on.
    pub relay: String,
    /// The community the key belongs to, when the record names one.
    pub community: Option<String>,
    /// The public key, as 64 hexadecimal characters.
    pub public_key: String,
}

/// One agent record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRecord {
    /// The record identifier.
    pub id: String,
    /// The name the identity is published under: one DNS label.
    pub name: String,
    /// The transport keys the agent holds, in declared order.
    pub transport_keys: Vec<TransportKey>,
}

/// One plane a purpose record declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaneEntry {
    /// The plane's name.
    pub plane: String,
    /// The role the agent has on it.
    pub role: String,
}

/// One agent purpose record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurposeRecord {
    /// The record identifier, used in a refusal message.
    pub id: String,
    /// The agent the purpose belongs to.
    pub subject: Option<String>,
    /// Why the agent exists, in prose.
    pub purpose: Option<String>,
    /// The planes the agent speaks on, in declared order.
    pub planes: Vec<PlaneEntry>,
}

/// One published identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityEntry {
    /// The published name.
    pub name: String,
    /// The agent record identifier.
    pub subject: String,
    /// The public key as 64 lowercase hexadecimal characters.
    pub key_hex: String,
    /// The purpose text, whitespace collapsed, empty when the deployment does not require one.
    pub purpose: String,
}

/// A plane deployment: where the relay is, what it is called, and where the projections are served.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IdentityDeployment {
    /// The relay's URL, which every transport key must name.
    pub relay_url: String,
    /// The community every key must belong to, when the deployment declares one.
    pub community_id: Option<String>,
    /// Where the well-known document is served, used by the resolver's `checked` list.
    pub well_known_url: Option<String>,
    /// The zone the projections are published in.
    pub dns_zone: String,
    /// The TTL, when the deployment names one.
    pub dns_ttl: Option<Ttl>,
    /// The service label, when the deployment names one.
    pub service: Option<String>,
    /// The identity suffix, when the deployment names one.
    pub identity_suffix: Option<String>,
    /// The port the SRV record names, when the deployment names one.
    pub port: Option<Port>,
    /// Whether a published identity must have a purpose record.
    pub require_purpose: Option<bool>,
}

/// The rendered projections and what the render observed on the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentityRender {
    /// The well-known document, as JSON.
    pub well_known: String,
    /// The zone fragment: two comment lines, one SRV record and one TXT record per identity.
    pub zone: String,
    /// The published identities, in published order.
    pub entries: Vec<IdentityEntry>,
    /// Facts the render reported without refusing.
    pub findings: Vec<Finding>,
}

/// Render the two plane projections.
///
/// # Errors
///
/// Every refusal in the module documentation is a coded [`Error`].
pub fn render(
    deployment: &IdentityDeployment,
    profile: &Profile,
    agents: &[AgentRecord],
    purposes: &[PurposeRecord],
) -> Result<IdentityRender, Error> {
    let identity = &profile.identity;
    if deployment.relay_url.is_empty() {
        return Err(Error::MissingField { field: "relay_url" });
    }
    if deployment.dns_zone.is_empty() {
        return Err(Error::MissingField { field: "dns.zone" });
    }
    let relay_host = relay_host(&deployment.relay_url)?;
    let zone = deployment
        .dns_zone
        .strip_suffix('.')
        .unwrap_or(&deployment.dns_zone);
    dns_name(zone, "dns.zone")?;
    let service = deployment
        .service
        .clone()
        .unwrap_or_else(|| identity.service.clone());
    dns_name(&service, "dns.service")?;
    let suffix = deployment
        .identity_suffix
        .clone()
        .unwrap_or_else(|| identity.identity_suffix.clone());
    dns_name(&suffix, "dns.identity_suffix")?;
    let ttl = deployment.dns_ttl.unwrap_or(identity.default_ttl);
    let port = deployment.port.unwrap_or(identity.default_port);
    let require_purpose = deployment.require_purpose.unwrap_or(true);
    safe_token(&identity.version_tag, "version_tag")?;

    let purposes_by_subject = index_purposes(purposes)?;
    index_agents(agents, profile)?;

    let mut entries: Vec<IdentityEntry> = Vec::new();
    for agent in agents {
        let keys: Vec<&TransportKey> = agent
            .transport_keys
            .iter()
            .filter(|key| key.transport == identity.plane)
            .collect();
        let Some(key) = single_key(&keys, agent)? else {
            continue;
        };
        identity_label(&agent.name, "agent.name")?;
        let key_hex = check_key(agent, key)?;
        if key.relay != deployment.relay_url {
            return Err(Error::RelayMismatch {
                id: agent.id.clone(),
                relay: key.relay.clone(),
                expected: deployment.relay_url.clone(),
            });
        }
        if let (Some(declared), Some(recorded)) =
            (deployment.community_id.as_deref(), key.community.as_deref())
            && recorded != declared
        {
            return Err(Error::CommunityMismatch {
                id: agent.id.clone(),
                community: recorded.to_owned(),
                expected: declared.to_owned(),
            });
        }
        let purpose = match purposes_by_subject.get(agent.id.as_str()) {
            None => {
                if require_purpose {
                    return Err(Error::MissingPurpose {
                        id: agent.id.clone(),
                    });
                }
                String::new()
            }
            Some(record) => purpose_text(record, agent, profile)?,
        };
        entries.push(IdentityEntry {
            name: agent.name.clone(),
            subject: agent.id.clone(),
            key_hex,
            purpose,
        });
    }
    entries.sort_by_key(|entry| folded(&entry.name));

    let well_known = well_known_document(deployment, &entries)?;
    let mut lines: Vec<String> = Vec::new();
    for header in &identity.headers {
        safe_line(header, "header")?;
        lines.push(header.clone());
    }
    lines.push(format!(
        "{service}.{zone}. {ttl} IN SRV 0 5 {port} {relay_host}."
    ));
    for entry in &entries {
        let value = txt_value(deployment, profile, entry, relay_host)?;
        lines.push(format!(
            "{}.{suffix}.{zone}. {ttl} IN TXT \"{value}\"",
            entry.name
        ));
    }
    let mut zone_text = lines.join("\n");
    zone_text.push('\n');

    Ok(IdentityRender {
        well_known,
        zone: zone_text,
        entries,
        findings: Vec::new(),
    })
}

/// The host a relay URL points at: the text after the scheme, without a trailing slash.
///
/// # Errors
///
/// [`Error::InvalidName`] when what remains is not a DNS name, which also refuses a URL that carries
/// a port or a path: neither can be published in a TXT record or an SRV target.
pub fn relay_host(relay_url: &str) -> Result<&str, Error> {
    let rest = relay_url
        .split_once("://")
        .map(|(_, tail)| tail)
        .unwrap_or(relay_url);
    let host = rest.strip_suffix('/').unwrap_or(rest);
    dns_name(host, "relay_url")?;
    Ok(host)
}

/// The DNS owner name an identity answer is published at.
///
/// # Errors
///
/// [`Error::InvalidIdentityName`] when the name is not a single label, or a name error for the zone.
pub fn identity_owner(
    name: &str,
    deployment: &IdentityDeployment,
    profile: &Profile,
) -> Result<String, Error> {
    identity_label(name, "name")?;
    let zone = deployment
        .dns_zone
        .strip_suffix('.')
        .unwrap_or(&deployment.dns_zone);
    dns_name(zone, "dns.zone")?;
    let suffix = deployment
        .identity_suffix
        .clone()
        .unwrap_or_else(|| profile.identity.identity_suffix.clone());
    dns_name(&suffix, "dns.identity_suffix")?;
    Ok(format!("{name}.{suffix}.{zone}"))
}

/// The 32 bytes a 64-character hexadecimal key denotes.
#[must_use]
pub fn hex_to_bytes(value: &str) -> Option<[u8; 32]> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut out = [0_u8; 32];
    for (index, slot) in out.iter_mut().enumerate() {
        let start = index.saturating_mul(2);
        let pair = value.get(start..start.saturating_add(2))?;
        *slot = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(out)
}

fn folded(name: &str) -> String {
    // An identity name is a DNS label, so ASCII lowercase is a case fold here: the alphabet the
    // label check allows has no character whose fold differs from its lowercase form.
    name.to_ascii_lowercase()
}

fn index_purposes(purposes: &[PurposeRecord]) -> Result<BTreeMap<&str, &PurposeRecord>, Error> {
    let mut by_subject: BTreeMap<&str, &PurposeRecord> = BTreeMap::new();
    for record in purposes {
        let Some(subject) = record.subject.as_deref() else {
            return Err(Error::PurposeWithoutSubject {
                record: record.id.clone(),
            });
        };
        if by_subject.insert(subject, record).is_some() {
            return Err(Error::DuplicatePurpose {
                subject: subject.to_owned(),
            });
        }
    }
    Ok(by_subject)
}

fn index_agents(agents: &[AgentRecord], profile: &Profile) -> Result<(), Error> {
    let mut ids: BTreeMap<&str, ()> = BTreeMap::new();
    let mut names: BTreeMap<String, ()> = BTreeMap::new();
    for agent in agents {
        if let Some(prefix) = profile.identity.subject_prefix.as_deref()
            && !agent.id.starts_with(prefix)
        {
            return Err(Error::AgentOutsidePrefix {
                id: agent.id.clone(),
                prefix: prefix.to_owned(),
            });
        }
        if ids.insert(agent.id.as_str(), ()).is_some() {
            return Err(Error::DuplicateAgentId {
                id: agent.id.clone(),
            });
        }
        if names.insert(folded(&agent.name), ()).is_some() {
            return Err(Error::DuplicateAgentName {
                name: agent.name.clone(),
            });
        }
    }
    Ok(())
}

fn single_key<'a>(
    keys: &[&'a TransportKey],
    agent: &AgentRecord,
) -> Result<Option<&'a TransportKey>, Error> {
    match keys {
        [] => Ok(None),
        [only] => Ok(Some(*only)),
        _ => Err(Error::MultipleTransportKeys {
            id: agent.id.clone(),
        }),
    }
}

fn check_key(agent: &AgentRecord, key: &TransportKey) -> Result<String, Error> {
    let lowered = key.public_key.to_ascii_lowercase();
    if hex_to_bytes(&lowered).is_none() {
        return Err(Error::InvalidPublicKey {
            id: agent.id.clone(),
            detail: format!("{} is not 64 hexadecimal characters", key.public_key),
        });
    }
    Ok(lowered)
}

fn purpose_text(
    record: &PurposeRecord,
    agent: &AgentRecord,
    profile: &Profile,
) -> Result<String, Error> {
    let plane = record
        .planes
        .iter()
        .find(|entry| entry.plane == profile.identity.plane);
    let Some(plane) = plane else {
        return Err(Error::NoPlaneEntry {
            id: agent.id.clone(),
            plane: profile.identity.plane.clone(),
        });
    };
    if plane.role != profile.identity.speaking_role {
        return Err(Error::WrongRole {
            id: agent.id.clone(),
            role: plane.role.clone(),
        });
    }
    let Some(text) = record.purpose.as_deref() else {
        return Err(Error::BlankPurpose {
            id: agent.id.clone(),
        });
    };
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return Err(Error::BlankPurpose {
            id: agent.id.clone(),
        });
    }
    Ok(collapsed)
}

fn well_known_document(
    deployment: &IdentityDeployment,
    entries: &[IdentityEntry],
) -> Result<String, Error> {
    let mut identities = Map::new();
    for entry in entries {
        let mut body = Map::new();
        body.set("key", entry.key_hex.as_str());
        body.set("purpose", entry.purpose.as_str());
        body.set("subject", entry.subject.as_str());
        identities.insert("identity", entry.name.as_str(), Value::Map(body))?;
    }
    let mut document = Map::new();
    document.set("relay", deployment.relay_url.as_str());
    document.set(
        "community_id",
        deployment
            .community_id
            .as_deref()
            .map_or(Value::Null, Value::str),
    );
    document.set("identities", Value::Map(identities));
    Ok(json::write(&Value::Map(document)))
}

fn txt_value(
    deployment: &IdentityDeployment,
    profile: &Profile,
    entry: &IdentityEntry,
    relay_host: &str,
) -> Result<String, Error> {
    let mut parts = vec![
        format!("v={}", profile.identity.version_tag),
        format!("relay={relay_host}"),
    ];
    if let Some(community) = deployment.community_id.as_deref() {
        safe_txt_field(community, "community_id")?;
        parts.push(format!("community={community}"));
    }
    let Some(raw) = hex_to_bytes(&entry.key_hex) else {
        return Err(Error::InvalidPublicKey {
            id: entry.subject.clone(),
            detail: format!("{} is not 64 hexadecimal characters", entry.key_hex),
        });
    };
    parts.push(format!("key={}", base64::encode(&raw)));
    Ok(parts.join("; "))
}

/// The zone fragment's records parsed back into the shape a live read produces.
///
/// This is the round trip the gate relies on: the rendered fragment, read with the rules a live
/// read follows, must describe exactly what the renderer published.
#[must_use]
pub fn zone_lines(zone: &str) -> Vec<String> {
    zone.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with(';'))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{hex_to_bytes, identity_owner, relay_host};
    use crate::profile::Profile;

    #[test]
    fn a_relay_url_yields_its_host() {
        assert_eq!(
            relay_host("wss://relay.example.test").expect("a host"),
            "relay.example.test"
        );
        assert!(relay_host("wss://relay.example.test:443").is_err());
        assert!(relay_host("wss://relay.example.test/path").is_err());
    }

    #[test]
    fn a_hex_key_decodes_to_thirty_two_bytes() {
        assert!(
            hex_to_bytes("9e6a0087d01a9e17a7b8b7ef98428d13d437517d4a1127b990fba9b85707efa2")
                .is_some()
        );
        assert!(hex_to_bytes("9e6a").is_none());
        assert!(
            hex_to_bytes("zz6a0087d01a9e17a7b8b7ef98428d13d437517d4a1127b990fba9b85707efa2")
                .is_none()
        );
    }

    #[test]
    fn an_owner_name_is_the_name_the_suffix_and_the_zone() {
        let deployment = super::IdentityDeployment {
            dns_zone: "example.test.".to_owned(),
            ..super::IdentityDeployment::default()
        };
        assert_eq!(
            identity_owner("alpha", &deployment, &Profile::default()).expect("an owner"),
            "alpha._identity.example.test"
        );
    }
}
