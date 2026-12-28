//! Resolver configuration rendering: one view per scope, records built from host and alias intent.
//!
//! A host record says which addresses it has and in which views it publishes; an alias group says
//! which application names point at it. The renderer turns those into the text a resolver reads:
//! a `server:` block, then one view block per declared view, then a forward zone.
//!
//! # What the renderer decides
//!
//! - A view is emitted for every view the deployment declares, in declared order, whether or not it
//!   holds a record.
//! - Hosts in a view are ordered by numeric address and then by id, so the order the records arrive
//!   in never reaches the output.
//! - A host's canonical name comes first, then its aliases in the order the alias group declares.
//! - A LAN-style view serves the host's LAN name and skips a host that has none; every other view
//!   serves the host's own name. Which views are LAN-style is profile data ([`DnsProfile::lan_views`]).
//! - A `local-zone:` line is emitted only for a zone some emitted name actually sits under, compared
//!   on label boundaries.
//! - A reverse record is emitted for a host whose scope names one.
//!
//! # What the renderer refuses
//!
//! A field that could end the directive it is interpolated into ([`Error::UnsafeField`]); a host
//! that publishes in a view and has no address for it ([`Error::MissingAddress`]); one name that
//! would resolve to two addresses ([`Error::NameCollision`]); a LAN name with no zone to inherit
//! ([`Error::LanNameWithoutZone`]); a duplicate host id, or two alias groups for one host.
//!
//! # What the renderer reports without refusing
//!
//! An alias group naming a host no record declares ([`Finding`] `alias-unknown-host`), and a name
//! emitted twice for the same address (`duplicate-name`). Both were silent in the reference.

use std::collections::BTreeMap;
use std::net::IpAddr;

use crate::error::{Error, Finding};
use crate::profile::Profile;
use crate::text::{
    address_order, address_text, dns_name, parse_address, parse_network, record_type, safe_line,
    safe_quoted, safe_token, under_zone,
};
use crate::units::{Port, Ttl};

/// What a view scope says about one host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scope {
    /// Whether the host is published in this view.
    pub publish: bool,
    /// The reverse record's name, when the host has one in this view.
    pub ptr: Option<String>,
}

/// One host's name-to-address record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostRecord {
    /// The record identifier, used to join aliases and to break an address tie.
    pub id: String,
    /// The host's own name, served by every overlay view.
    pub fqdn: String,
    /// The host's name on the local network, served by a LAN-style view.
    pub lan_name: Option<String>,
    /// The zone an overlay alias inherits when it is not fully qualified.
    pub zone: String,
    /// The address the host has in each view, by view name.
    pub addresses: BTreeMap<String, String>,
    /// What each view says about the host, by view name.
    pub scopes: BTreeMap<String, Scope>,
}

/// One application name that points at a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alias {
    /// The name to publish.
    pub name: String,
    /// Whether `name` is fully qualified and needs no zone appended.
    pub fqdn: bool,
    /// The views the alias is published in; empty means every view the host publishes in.
    pub scopes: Vec<String>,
}

/// The aliases one host declares, as one record.
///
/// One group per host: two groups for one host would let the order the records arrived in decide
/// the order of the emitted aliases, so the second group is refused rather than merged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AliasGroup {
    /// The host id the aliases point at.
    pub host: String,
    /// The aliases, in the order they are published.
    pub aliases: Vec<Alias>,
}

/// Which action an access-control rule names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessAction {
    /// Allow the network.
    Allow,
    /// Refuse the network.
    Refuse,
    /// Deny the network, leaving the answer unreachable rather than refused.
    Deny,
}

impl AccessAction {
    /// The word the resolver configuration carries.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Refuse => "refuse",
            Self::Deny => "deny",
        }
    }
}

/// One access-control rule, optionally bound to a view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessRule {
    /// The network the rule applies to.
    pub network: String,
    /// What the rule does.
    pub action: AccessAction,
    /// The view the rule selects, when it selects one.
    pub view: Option<String>,
}

/// The `server:` block's wiring.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerWiring {
    /// The interfaces to listen on.
    pub interfaces: Vec<String>,
    /// The listening port, when the deployment names one.
    pub port: Option<Port>,
    /// The verbosity, when the deployment names one.
    pub verbosity: Option<u8>,
    /// The access-control rules, in declared order.
    pub access_control: Vec<AccessRule>,
}

/// A resolver deployment: the wiring, the views, the zones and the forwarders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DnsDeployment {
    /// The `server:` block.
    pub server: ServerWiring,
    /// The local zones the deployment may declare, in declared order.
    pub local_zones: Vec<String>,
    /// The views to emit, in declared order.
    pub views: Vec<String>,
    /// The TTL, when the deployment names one.
    pub default_ttl: Option<Ttl>,
    /// The forwarders, in declared order.
    pub forwarders: Vec<String>,
}

/// The rendered configuration and what the render observed on the way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DnsRender {
    /// The configuration text, ending with a line feed.
    pub text: String,
    /// Facts the render reported without refusing.
    pub findings: Vec<Finding>,
}

/// Render a resolver configuration.
///
/// # Errors
///
/// See the module documentation: every refusal is a coded [`Error`].
pub fn render(
    deployment: &DnsDeployment,
    profile: &Profile,
    hosts: &[HostRecord],
    aliases: &[AliasGroup],
) -> Result<DnsRender, Error> {
    let dns = &profile.dns;
    if deployment.server.interfaces.is_empty() {
        return Err(Error::MissingField {
            field: "server.interfaces",
        });
    }
    if deployment.views.is_empty() {
        return Err(Error::MissingField { field: "views" });
    }
    let port = deployment.server.port.unwrap_or(dns.default_port);
    let verbosity = deployment.server.verbosity.unwrap_or(dns.default_verbosity);
    let ttl = deployment.default_ttl.unwrap_or(dns.default_ttl);

    let mut findings = Vec::new();
    let by_id = index_hosts(hosts)?;
    let aliases_by_host = index_aliases(aliases, &by_id, &mut findings)?;

    let mut lines: Vec<String> = Vec::new();
    for header in &dns.headers {
        safe_line(header, "header")?;
        lines.push(header.clone());
    }
    lines.push(String::new());
    lines.push("server:".to_owned());
    lines.push(format!("  verbosity: {verbosity}"));
    for interface in &deployment.server.interfaces {
        let address = parse_address(interface, "server.interfaces")?;
        lines.push(format!("  interface: {}", address_text(address)));
    }
    lines.push(format!("  port: {port}"));
    for rule in &deployment.server.access_control {
        let network = parse_network(&rule.network, "access_control.network")?;
        lines.push(format!(
            "  access-control: {network} {}",
            rule.action.as_str()
        ));
    }
    for rule in &deployment.server.access_control {
        let Some(view) = rule.view.as_deref() else {
            continue;
        };
        safe_token(view, "access_control.view")?;
        let network = parse_network(&rule.network, "access_control.network")?;
        lines.push(format!("  access-control-view: {network} \"{view}\""));
    }
    safe_token(&dns.username, "username")?;
    safe_quoted(&dns.chroot, "chroot")?;
    safe_quoted(&dns.directory, "directory")?;
    lines.push(format!("  username: \"{}\"", dns.username));
    lines.push(format!("  chroot: \"{}\"", dns.chroot));
    lines.push(format!("  directory: \"{}\"", dns.directory));
    lines.push(format!(
        "  use-syslog: {}",
        if dns.use_syslog { "yes" } else { "no" }
    ));
    lines.push(String::new());

    for view in &deployment.views {
        safe_token(view, "views")?;
        let lan_style = dns.lan_views.iter().any(|name| name == view);
        let in_view = collect_view(hosts, view, lan_style)?;
        let (emitted, mut view_findings) =
            emit_names(&aliases_by_host, &in_view, view, lan_style, ttl)?;
        findings.append(&mut view_findings);

        lines.push("view:".to_owned());
        lines.push(format!("  name: \"{view}\""));
        lines.push("  view-first: yes".to_owned());
        for zone in &deployment.local_zones {
            dns_name(zone, "local_zones")?;
            if emitted.iter().any(|(name, _)| under_zone(name, zone)) {
                lines.push(format!("  local-zone: \"{zone}\" static"));
            }
        }
        for (_, line) in &emitted {
            lines.push(line.clone());
        }
        for (_, scope, address) in &in_view {
            let Some(ptr) = scope.ptr.as_deref() else {
                continue;
            };
            dns_name(ptr, "ptr")?;
            let name = ptr.strip_suffix('.').unwrap_or(ptr);
            lines.push(format!(
                "  local-data-ptr: \"{} {name}\"",
                address_text(*address)
            ));
        }
        lines.push(String::new());
    }

    lines.push("forward-zone:".to_owned());
    lines.push("  name: \".\"".to_owned());
    for forwarder in &deployment.forwarders {
        let address = parse_address(forwarder, "forwarders")?;
        lines.push(format!("  forward-addr: {}", address_text(address)));
    }
    lines.push(String::new());

    Ok(DnsRender {
        text: lines.join("\n"),
        findings,
    })
}

fn index_hosts(hosts: &[HostRecord]) -> Result<BTreeMap<&str, &HostRecord>, Error> {
    let mut by_id: BTreeMap<&str, &HostRecord> = BTreeMap::new();
    for host in hosts {
        if by_id.insert(host.id.as_str(), host).is_some() {
            return Err(Error::DuplicateHostId {
                id: host.id.clone(),
            });
        }
    }
    Ok(by_id)
}

fn index_aliases<'a>(
    aliases: &'a [AliasGroup],
    by_id: &BTreeMap<&str, &HostRecord>,
    findings: &mut Vec<Finding>,
) -> Result<BTreeMap<&'a str, &'a [Alias]>, Error> {
    let mut by_host: BTreeMap<&str, &[Alias]> = BTreeMap::new();
    for group in aliases {
        if !by_id.contains_key(group.host.as_str()) {
            findings.push(Finding::new(
                "alias-unknown-host",
                format!("{}: alias group names no host record", group.host),
            ));
            continue;
        }
        if by_host
            .insert(group.host.as_str(), group.aliases.as_slice())
            .is_some()
        {
            return Err(Error::DuplicateAliasGroup {
                host: group.host.clone(),
            });
        }
    }
    Ok(by_host)
}

type ViewEntry<'a> = (&'a HostRecord, &'a Scope, IpAddr);

/// The lines one view emits, and what the render observed while building them.
type ViewRecords = (Vec<(String, String)>, Vec<Finding>);

fn collect_view<'a>(
    hosts: &'a [HostRecord],
    view: &str,
    lan_style: bool,
) -> Result<Vec<ViewEntry<'a>>, Error> {
    let mut in_view: Vec<ViewEntry<'a>> = Vec::new();
    for host in hosts {
        let Some(scope) = host.scopes.get(view) else {
            continue;
        };
        if !scope.publish {
            continue;
        }
        if lan_style && host.lan_name.is_none() {
            continue;
        }
        let Some(address) = host.addresses.get(view) else {
            return Err(Error::MissingAddress {
                id: host.id.clone(),
                view: view.to_owned(),
            });
        };
        let address = parse_address(address, "addresses")?;
        in_view.push((host, scope, address));
    }
    in_view.sort_by(|left, right| {
        address_order(left.2, right.2).then_with(|| left.0.id.cmp(&right.0.id))
    });
    Ok(in_view)
}

fn emit_names(
    aliases_by_host: &BTreeMap<&str, &[Alias]>,
    in_view: &[ViewEntry<'_>],
    view: &str,
    lan_style: bool,
    ttl: Ttl,
) -> Result<ViewRecords, Error> {
    let mut findings = Vec::new();
    let mut seen: BTreeMap<String, IpAddr> = BTreeMap::new();
    let mut emitted: Vec<(String, String)> = Vec::new();

    for (host, _scope, address) in in_view {
        let (canonical, alias_zone) = if lan_style {
            let Some(lan_name) = host.lan_name.as_deref() else {
                continue;
            };
            dns_name(lan_name, "lan_name")?;
            let Some((_, zone)) = lan_name.split_once('.') else {
                return Err(Error::LanNameWithoutZone {
                    id: host.id.clone(),
                    name: lan_name.to_owned(),
                });
            };
            if zone.strip_suffix('.').unwrap_or(zone).is_empty() {
                return Err(Error::LanNameWithoutZone {
                    id: host.id.clone(),
                    name: lan_name.to_owned(),
                });
            }
            dns_name(zone, "lan_name")?;
            (lan_name.to_owned(), zone.to_owned())
        } else {
            dns_name(&host.fqdn, "fqdn")?;
            dns_name(&host.zone, "zone")?;
            (host.fqdn.clone(), host.zone.clone())
        };

        push_name(
            &mut seen,
            &mut emitted,
            &mut findings,
            canonical,
            *address,
            view,
            ttl,
        )?;

        for alias in aliases_by_host
            .get(host.id.as_str())
            .copied()
            .unwrap_or(&[])
        {
            if !alias.scopes.is_empty() && !alias.scopes.iter().any(|scope| scope == view) {
                continue;
            }
            let name = if alias.fqdn {
                alias.name.clone()
            } else {
                format!("{}.{}", alias.name, alias_zone)
            };
            dns_name(&name, "alias")?;
            push_name(
                &mut seen,
                &mut emitted,
                &mut findings,
                name,
                *address,
                view,
                ttl,
            )?;
        }
    }

    Ok((emitted, findings))
}

/// The name a collision is judged on.
///
/// A DNS name is case-insensitive and a trailing root dot is notation rather than part of the name,
/// so `Host.example`, `host.example` and `host.example.` all resolve to one name. Comparing the
/// emitted text as written would let two hosts publish two records for that one name, pointing at
/// different addresses, with neither a refusal nor a finding. The record keeps the spelling it was
/// declared with; only the comparison is normalised.
fn collision_key(name: &str) -> String {
    name.trim_end_matches('.').to_ascii_lowercase()
}

fn push_name(
    seen: &mut BTreeMap<String, IpAddr>,
    emitted: &mut Vec<(String, String)>,
    findings: &mut Vec<Finding>,
    name: String,
    address: IpAddr,
    view: &str,
    ttl: Ttl,
) -> Result<(), Error> {
    let key = collision_key(&name);
    match seen.get(&key) {
        None => {
            seen.insert(key, address);
            emitted.push((
                name.clone(),
                format!(
                    "  local-data: \"{name} {ttl} IN {} {}\"",
                    record_type(address),
                    address_text(address)
                ),
            ));
            Ok(())
        }
        Some(existing) if *existing == address => {
            findings.push(Finding::new(
                "duplicate-name",
                format!("view {view}: {name} is emitted twice for {address}"),
            ));
            Ok(())
        }
        Some(existing) => Err(Error::NameCollision {
            view: view.to_owned(),
            name,
            first: address_text(*existing),
            second: address_text(address),
        }),
    }
}
