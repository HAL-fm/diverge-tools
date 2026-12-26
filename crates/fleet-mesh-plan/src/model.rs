//! What was observed: managed hosts, mesh nodes, and the peer routes already attached.
//!
//! These are input shapes, not a client. Nothing in this crate contacts a fleet server or a mesh
//! controller; the caller observes, and hands over the observation. Only the fields the diff reads
//! are modelled, and each one is named for what it means rather than for who produced it.
//!
//! Two absences are load-bearing and are represented as absence rather than as a sentinel:
//!
//! - a host with an empty [`Host::serial`] has no serial to match on, so it is matched by identity
//!   alone;
//! - a node with an empty [`Node::address`] holds no address in the pool.

/// A managed host the caller's fleet reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Host {
    /// The host's identity in the fleet.
    pub id: u64,
    /// The host's name, which a mesh node is expected to carry.
    pub hostname: String,
    /// The hardware serial, or empty when the fleet reports none.
    pub serial: String,
    /// The labels the fleet reports for the host.
    pub labels: Vec<String>,
    /// The addresses the host asks for, in the caller's own precedence order.
    ///
    /// The first non-empty candidate is the address requested; an empty candidate falls through to
    /// the next. This is the one input whose order carries meaning, and it is the caller's order to
    /// set: the crate has no built-in key names to look a preference up by.
    pub preferred_addresses: Vec<String>,
}

impl Host {
    /// A host with an identity, a name and a serial, and no labels or preferences.
    #[must_use]
    pub fn new(id: u64, hostname: impl Into<String>, serial: impl Into<String>) -> Self {
        Self {
            id,
            hostname: hostname.into(),
            serial: serial.into(),
            labels: Vec::new(),
            preferred_addresses: Vec::new(),
        }
    }
}

/// A node the caller's mesh reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// The node's identity in the mesh.
    pub id: String,
    /// The name the node carries, which is expected to equal its host's hostname.
    pub name: String,
    /// The address the node reports, or empty when it reports none.
    pub address: String,
    /// The groups the node carries.
    pub groups: Vec<String>,
    /// Whether the node is a routing lighthouse.
    ///
    /// A lighthouse is infrastructure: it is never unmanaged and never deprovisioned, whatever the
    /// policy says.
    pub is_lighthouse: bool,
    /// The fleet identity the node is registered under, when it is registered under one.
    pub fleet_host_id: Option<u64>,
    /// The hardware serial the node is registered under, when it is registered under one.
    pub serial: Option<String>,
}

impl Node {
    /// A node with an identity and a name, carrying no groups, no address and no fleet identity.
    #[must_use]
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            address: String::new(),
            groups: Vec::new(),
            is_lighthouse: false,
            fleet_host_id: None,
            serial: None,
        }
    }
}

/// A peer route the mesh already holds.
///
/// Only the peer's identity is modelled, because only the peer's identity is consulted: a route
/// recorded under a peer counts as present whatever its attachment state, which is the reference's
/// rule and is named in the crate docs rather than silently repaired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerAttachment {
    /// The peer network the route reaches.
    pub peer_network_id: String,
}

impl PeerAttachment {
    /// A route to a peer network.
    #[must_use]
    pub fn new(peer_network_id: impl Into<String>) -> Self {
        Self {
            peer_network_id: peer_network_id.into(),
        }
    }
}

/// Everything observed at one instant, as three unordered collections.
///
/// The order of the three slices carries no meaning: the diff sorts before it plans. A caller may
/// hand the same observation over in any order and get the same plan back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// The managed hosts the fleet reports.
    pub hosts: Vec<Host>,
    /// The nodes the mesh reports.
    pub nodes: Vec<Node>,
    /// The peer routes the mesh already holds.
    pub peerings: Vec<PeerAttachment>,
}

impl Snapshot {
    /// An observation of the three collections.
    #[must_use]
    pub fn new(hosts: Vec<Host>, nodes: Vec<Node>, peerings: Vec<PeerAttachment>) -> Self {
        Self {
            hosts,
            nodes,
            peerings,
        }
    }

    /// An observation in which nothing was reported.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            hosts: Vec::new(),
            nodes: Vec::new(),
            peerings: Vec::new(),
        }
    }
}
