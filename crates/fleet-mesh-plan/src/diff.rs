//! The diff itself: what would change, and nothing else.
//!
//! [`plan`] is the whole of the crate's behaviour. It reads a [`PlanConfig`] and a [`Snapshot`],
//! and returns a [`SyncDiff`] whose lists are sorted by stated keys. It opens nothing, calls
//! nothing, and returns no action it does not describe; carrying one out is the caller's work.
//!
//! The rules it applies, in order:
//!
//! 1. **Index.** Observed nodes are indexed by serial and by fleet identity. Two nodes claiming one
//!    key is refused rather than resolved to whichever the index happened to see last.
//! 2. **Match.** Each host is matched to a node by serial first, then by fleet identity. A host with
//!    no node needs provisioning; a host whose node carries different groups or a different name
//!    needs an update.
//! 3. **Address.** Provisioning hosts are taken in identity order and each is assigned the address it
//!    asks for, or the lowest free address above the reserved head of the pool.
//! 4. **Orphans.** Every observed node that is neither a lighthouse, nor exempt by group, nor matched
//!    by a host is unmanaged, and is deprovisioned under the declared policy.
//! 5. **Peers.** Every declared peer target with no observed route to it needs one.
//!
//! # The ordering rule
//!
//! Every list is sorted before it is returned, so the plan is a function of the two inputs and not
//! of the order either arrived in:
//!
//! | list | sorted by |
//! |---|---|
//! | [`SyncDiff::hosts_to_provision`] | host identity, then hostname |
//! | [`SyncDiff::nodes_to_update`] | node identity, then host identity, then target name |
//! | [`SyncDiff::unmanaged_nodes`] | node identity |
//! | [`SyncDiff::nodes_to_deprovision`] | node identity |
//! | [`SyncDiff::missing_peerings`] | peer network identity |
//!
//! Two further normalisations follow from the same rule: a group list on an action is deduplicated
//! and sorted, because it is a set of labels rather than a sequence, and a peer allow list is
//! deduplicated and sorted for the same reason. Identities are compared as bytes, so `node-10` sorts
//! before `node-2`; that is a stated rule, not an accident of the input.
//!
//! The one order that is *not* normalised away is [`Host::preferred_addresses`]: it is a precedence
//! list the caller wrote, and reversing it asks for a different address.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::config::{DeprovisionPolicy, PlanConfig};
use crate::model::{Host, Node, Snapshot};
use crate::refusal::Refusal;
use crate::subnet::{parse_ipv4, render};

/// Why a node is named unmanaged.
const UNMANAGED_REASON: &str = "no active managed host matches this node";

/// A host that needs provisioning into the mesh.
///
/// The action names the host by identity and name rather than embedding the observation: a plan is a
/// document about what would change, and embedding an observed list inside it would put that list's
/// order back into the document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisionAction {
    /// The host's identity in the fleet.
    pub host_id: u64,
    /// The host's name, which the new node would carry.
    pub hostname: String,
    /// The address it would be given, drawn from the declared pool.
    pub assigned_address: String,
    /// The groups it would carry: the managed group, the environment label, and its own labels.
    pub target_groups: Vec<String>,
    /// The role it would be asked for, when the caller declared one.
    pub role: Option<String>,
}

/// A node whose groups or name do not agree with its host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateAction {
    /// The node's identity in the mesh.
    pub node_id: String,
    /// The name the node carries now.
    pub node_name: String,
    /// The identity of the host it was matched to.
    pub host_id: u64,
    /// The name the node should carry.
    pub target_name: String,
    /// The groups the node should carry: the managed group and the host's labels.
    pub target_groups: Vec<String>,
}

/// A node nothing managed accounts for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnmanagedNode {
    /// The node's identity in the mesh.
    pub node_id: String,
    /// The name the node carries.
    pub node_name: String,
    /// The address the node reports, or empty when it reports none.
    pub node_address: String,
    /// Why it is unmanaged.
    pub reason: String,
}

/// A node the policy says to deprovision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeprovisionAction {
    /// The node's identity in the mesh.
    pub node_id: String,
    /// The name the node carries.
    pub node_name: String,
    /// The serial the node is registered under, which a revocation names.
    pub node_serial: Option<String>,
    /// The policy that governs it.
    pub policy: DeprovisionPolicy,
    /// Why it is being deprovisioned.
    pub reason: String,
}

/// A peer route that is declared and not observed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeeringAction {
    /// The network the route starts from.
    pub source_network_id: String,
    /// The peer the route reaches.
    pub peer_network_id: String,
    /// The allow list the route carries.
    pub allowed_cidrs: Vec<String>,
    /// Whether the route is asked for in both directions.
    pub bidirectional: bool,
}

/// What would change, in five sorted lists.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SyncDiff {
    /// Hosts that need provisioning.
    pub hosts_to_provision: Vec<ProvisionAction>,
    /// Nodes that need updating.
    pub nodes_to_update: Vec<UpdateAction>,
    /// Nodes nothing managed accounts for.
    pub unmanaged_nodes: Vec<UnmanagedNode>,
    /// Nodes the policy says to deprovision. The same nodes as
    /// [`SyncDiff::unmanaged_nodes`], carrying the policy.
    pub nodes_to_deprovision: Vec<DeprovisionAction>,
    /// Peer routes that are declared and not observed.
    pub missing_peerings: Vec<PeeringAction>,
}

impl SyncDiff {
    /// How many changes this plan would make.
    ///
    /// Unmanaged nodes are not counted separately: an unmanaged node and its deprovision action are
    /// one change, named twice, and counting both would report twice the work. This is the
    /// reference's arithmetic, kept because a consumer comparing totals across the two
    /// implementations is entitled to the same number.
    #[must_use]
    pub fn total_changes(&self) -> usize {
        self.hosts_to_provision.len()
            + self.nodes_to_update.len()
            + self.nodes_to_deprovision.len()
            + self.missing_peerings.len()
    }

    /// The counts, which are the same whichever order the inputs arrived in.
    #[must_use]
    pub fn summary(&self) -> Summary {
        Summary {
            hosts_to_provision: self.hosts_to_provision.len(),
            nodes_to_update: self.nodes_to_update.len(),
            unmanaged_nodes: self.unmanaged_nodes.len(),
            nodes_to_deprovision: self.nodes_to_deprovision.len(),
            missing_peerings: self.missing_peerings.len(),
        }
    }

    /// Whether the observed state already agrees with the declaration.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.hosts_to_provision.is_empty()
            && self.nodes_to_update.is_empty()
            && self.unmanaged_nodes.is_empty()
            && self.nodes_to_deprovision.is_empty()
            && self.missing_peerings.is_empty()
    }
}

/// One count per list, and the total.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Summary {
    /// Hosts that need provisioning.
    pub hosts_to_provision: usize,
    /// Nodes that need updating.
    pub nodes_to_update: usize,
    /// Nodes nothing managed accounts for.
    pub unmanaged_nodes: usize,
    /// Nodes the policy says to deprovision.
    pub nodes_to_deprovision: usize,
    /// Peer routes that are declared and not observed.
    pub missing_peerings: usize,
}

impl Summary {
    /// How many changes the plan would make, on the same arithmetic as [`SyncDiff::total_changes`].
    #[must_use]
    pub const fn total_changes(&self) -> usize {
        self.hosts_to_provision
            + self.nodes_to_update
            + self.nodes_to_deprovision
            + self.missing_peerings
    }
}

impl fmt::Display for Summary {
    /// A one-line rendering, from counts alone, so it cannot depend on input order.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "provision {}, update {}, unmanaged {}, deprovision {}, peers {}, total {}",
            self.hosts_to_provision,
            self.nodes_to_update,
            self.unmanaged_nodes,
            self.nodes_to_deprovision,
            self.missing_peerings,
            self.total_changes()
        )
    }
}

/// Compute what would change, without changing anything.
///
/// # Errors
///
/// Every refusal in [`Refusal`]: an incomplete or inconsistent declaration, a pool that cannot be
/// parsed or is exhausted, a declared address that cannot be honoured, or two observations claiming
/// one join key.
pub fn plan(config: &PlanConfig, snapshot: &Snapshot) -> Result<SyncDiff, Refusal> {
    config.validate()?;

    let managed_group = config.managed_group.trim();
    let environment_label = config.environment_label.trim();

    let hosts = hosts_in_identity_order(&snapshot.hosts)?;
    let index = index_nodes(&snapshot.nodes)?;

    let mut matched_nodes: BTreeSet<&str> = BTreeSet::new();
    let mut updates: Vec<UpdateAction> = Vec::new();
    let mut awaiting_address: Vec<&Host> = Vec::new();

    for host in hosts.iter().copied() {
        let by_serial = if host.serial.is_empty() {
            None
        } else {
            index.by_serial.get(host.serial.as_str()).copied()
        };
        let matched = by_serial.or_else(|| index.by_identity.get(&host.id).copied());
        match matched {
            None => awaiting_address.push(host),
            Some(node) => {
                matched_nodes.insert(node.id.as_str());
                let mut observed = node.groups.clone();
                observed.sort();
                let expected = expected_groups(managed_group, &host.labels);
                if observed != expected || node.name != host.hostname {
                    updates.push(UpdateAction {
                        node_id: node.id.clone(),
                        node_name: node.name.clone(),
                        host_id: host.id,
                        target_name: host.hostname.clone(),
                        target_groups: expected,
                    });
                }
            }
        }
    }

    let mut held: BTreeSet<u32> = snapshot
        .nodes
        .iter()
        .filter_map(|node| parse_ipv4(node.address.trim()))
        .collect();
    let mut provisions: Vec<ProvisionAction> = Vec::with_capacity(awaiting_address.len());
    for host in awaiting_address {
        let preferred = host
            .preferred_addresses
            .iter()
            .find(|candidate| !candidate.is_empty())
            .map(|candidate| candidate.trim());
        let assigned = config.subnet.allocate(&held, &host.hostname, preferred)?;
        held.insert(assigned);
        provisions.push(ProvisionAction {
            host_id: host.id,
            hostname: host.hostname.clone(),
            assigned_address: render(assigned),
            target_groups: provisioning_groups(managed_group, environment_label, &host.labels),
            role: config.node_role.as_ref().map(|role| role.trim().to_owned()),
        });
    }

    let exempt: BTreeSet<&str> = config
        .exempt_groups
        .iter()
        .map(|group| group.trim())
        .collect();
    let mut observed_nodes: Vec<&Node> = snapshot.nodes.iter().collect();
    observed_nodes.sort_by(|left, right| left.id.cmp(&right.id));
    let mut unmanaged: Vec<UnmanagedNode> = Vec::new();
    let mut deprovision: Vec<DeprovisionAction> = Vec::new();
    for node in observed_nodes {
        if node.is_lighthouse
            || node
                .groups
                .iter()
                .any(|group| exempt.contains(group.as_str()))
            || matched_nodes.contains(node.id.as_str())
        {
            continue;
        }
        unmanaged.push(UnmanagedNode {
            node_id: node.id.clone(),
            node_name: node.name.clone(),
            node_address: node.address.clone(),
            reason: UNMANAGED_REASON.to_owned(),
        });
        deprovision.push(DeprovisionAction {
            node_id: node.id.clone(),
            node_name: node.name.clone(),
            node_serial: node.serial.clone(),
            policy: config.policy,
            reason: format!(
                "orphan node '{}' is not matched to any active managed host",
                node.name
            ),
        });
    }

    let attached: BTreeSet<&str> = snapshot
        .peerings
        .iter()
        .map(|route| route.peer_network_id.trim())
        .filter(|peer| !peer.is_empty())
        .collect();
    let mut targets: Vec<&str> = config
        .peer_targets
        .iter()
        .map(|target| target.trim())
        .collect();
    targets.sort_unstable();
    targets.dedup();
    let allow_list = normalise(config.peer_cidrs.iter().map(|cidr| cidr.trim().to_owned()));
    let source_network_id = config.network_id.trim().to_owned();
    let mut peerings: Vec<PeeringAction> = Vec::new();
    for target in targets {
        if !attached.contains(target) {
            peerings.push(PeeringAction {
                source_network_id: source_network_id.clone(),
                peer_network_id: target.to_owned(),
                allowed_cidrs: allow_list.clone(),
                bidirectional: config.peer_bidirectional,
            });
        }
    }

    provisions.sort_by(|left, right| {
        left.host_id
            .cmp(&right.host_id)
            .then_with(|| left.hostname.cmp(&right.hostname))
    });
    updates.sort_by(|left, right| {
        left.node_id
            .cmp(&right.node_id)
            .then_with(|| left.host_id.cmp(&right.host_id))
            .then_with(|| left.target_name.cmp(&right.target_name))
    });
    unmanaged.sort_by(|left, right| left.node_id.cmp(&right.node_id));
    deprovision.sort_by(|left, right| left.node_id.cmp(&right.node_id));
    peerings.sort_by(|left, right| left.peer_network_id.cmp(&right.peer_network_id));

    Ok(SyncDiff {
        hosts_to_provision: provisions,
        nodes_to_update: updates,
        unmanaged_nodes: unmanaged,
        nodes_to_deprovision: deprovision,
        missing_peerings: peerings,
    })
}

/// The hosts in a total order, refusing two hosts that claim one identity.
fn hosts_in_identity_order(hosts: &[Host]) -> Result<Vec<&Host>, Refusal> {
    let mut ordered: Vec<&Host> = hosts.iter().collect();
    ordered.sort_by(|left, right| {
        left.id
            .cmp(&right.id)
            .then_with(|| left.hostname.cmp(&right.hostname))
            .then_with(|| left.serial.cmp(&right.serial))
    });
    let mut claims: BTreeMap<u64, Vec<&str>> = BTreeMap::new();
    for host in &ordered {
        claims
            .entry(host.id)
            .or_default()
            .push(host.hostname.as_str());
    }
    for (identity, hostnames) in &claims {
        if hostnames.len() > 1 {
            return Err(Refusal::AmbiguousObservation {
                key: "host.id",
                value: identity.to_string(),
                candidates: sorted_names(hostnames),
            });
        }
    }
    Ok(ordered)
}

/// The observed nodes, indexed by the two keys a host may be matched on.
struct NodeIndex<'nodes> {
    by_serial: BTreeMap<&'nodes str, &'nodes Node>,
    by_identity: BTreeMap<u64, &'nodes Node>,
}

/// Index the observed nodes by serial and by fleet identity, refusing an ambiguous key.
fn index_nodes(nodes: &[Node]) -> Result<NodeIndex<'_>, Refusal> {
    let mut id_claims: BTreeMap<&str, Vec<&Node>> = BTreeMap::new();
    let mut serial_claims: BTreeMap<&str, Vec<&Node>> = BTreeMap::new();
    let mut identity_claims: BTreeMap<u64, Vec<&Node>> = BTreeMap::new();
    for node in nodes {
        id_claims.entry(node.id.as_str()).or_default().push(node);
        if let Some(serial) = node.serial.as_deref()
            && !serial.is_empty()
        {
            serial_claims.entry(serial).or_default().push(node);
        }
        if let Some(identity) = node.fleet_host_id {
            identity_claims.entry(identity).or_default().push(node);
        }
    }
    // The node's own identity is the first key an index keeps it by, so two observed nodes sharing
    // one is refused before the serial and fleet-identity keys are considered. Whichever node an
    // identity-keyed index dropped would be left looking unmanaged, and an unmanaged node can be
    // planned for deprovision.
    for (identity, claimants) in &id_claims {
        if claimants.len() > 1 {
            let names: Vec<&str> = claimants.iter().map(|node| node.name.as_str()).collect();
            return Err(Refusal::AmbiguousObservation {
                key: "node.id",
                value: (*identity).to_owned(),
                candidates: sorted_names(&names),
            });
        }
    }
    for (serial, claimants) in &serial_claims {
        if claimants.len() > 1 {
            return Err(Refusal::AmbiguousObservation {
                key: "node.serial",
                value: (*serial).to_owned(),
                candidates: sorted_ids(claimants),
            });
        }
    }
    for (identity, claimants) in &identity_claims {
        if claimants.len() > 1 {
            return Err(Refusal::AmbiguousObservation {
                key: "node.fleet_host_id",
                value: identity.to_string(),
                candidates: sorted_ids(claimants),
            });
        }
    }
    let by_serial = serial_claims
        .iter()
        .filter_map(|(serial, claimants)| claimants.first().map(|node| (*serial, *node)))
        .collect();
    let by_identity = identity_claims
        .iter()
        .filter_map(|(identity, claimants)| claimants.first().map(|node| (*identity, *node)))
        .collect();
    Ok(NodeIndex {
        by_serial,
        by_identity,
    })
}

/// Node identities in a refusal, sorted.
fn sorted_ids(nodes: &[&Node]) -> Vec<String> {
    let mut ids: Vec<String> = nodes.iter().map(|node| node.id.clone()).collect();
    ids.sort();
    ids
}

/// Names in a refusal, sorted.
fn sorted_names(names: &[&str]) -> Vec<String> {
    let mut sorted: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
    sorted.sort();
    sorted
}

/// The groups an existing node is expected to carry: the managed group and the host's labels.
fn expected_groups(managed_group: &str, labels: &[String]) -> Vec<String> {
    let mut groups: Vec<String> = Vec::with_capacity(labels.len() + 1);
    groups.push(managed_group.to_owned());
    groups.extend(labels.iter().cloned());
    normalise(groups)
}

/// The groups a provisioned node is asked to carry: the managed group, the environment label and the
/// host's labels.
fn provisioning_groups(
    managed_group: &str,
    environment_label: &str,
    labels: &[String],
) -> Vec<String> {
    let mut groups: Vec<String> = Vec::with_capacity(labels.len() + 2);
    groups.push(managed_group.to_owned());
    groups.push(environment_label.to_owned());
    groups.extend(labels.iter().cloned());
    normalise(groups)
}

/// Deduplicate and sort a set written as a list.
fn normalise<I: IntoIterator<Item = String>>(values: I) -> Vec<String> {
    let mut sorted: Vec<String> = values.into_iter().collect();
    sorted.sort();
    sorted.dedup();
    sorted
}
