//! A plan-only reconcile diff between a managed host fleet and its mesh.
//!
//! Two pictures of the same estate are compared: what the fleet says it manages
//! ([`Snapshot::hosts`]) and what the mesh says exists ([`Snapshot::nodes`], [`Snapshot::peerings`]).
//! [`plan`] answers what would have to change for the second to agree with the first, and returns
//! the answer as five sorted lists:
//!
//! 1. [`SyncDiff::hosts_to_provision`] - managed hosts with no node, each with an address drawn from
//!    the pool the caller declared.
//! 2. [`SyncDiff::nodes_to_update`] - nodes whose name or groups disagree with their host.
//! 3. [`SyncDiff::unmanaged_nodes`] - nodes nothing managed accounts for.
//! 4. [`SyncDiff::nodes_to_deprovision`] - the same nodes, carrying the policy that governs them.
//! 5. [`SyncDiff::missing_peerings`] - peer routes that are declared and not observed.
//!
//! # Plan only
//!
//! This crate performs nothing. It opens no socket, reads no file, reads no environment variable,
//! spawns no process, holds no clock, and returns no handle with which any of those could be done.
//! There is no provisioner, no client and no trait to implement: the output *is* the deliverable,
//! and carrying it out belongs to whatever the caller trusts to make changes.
//!
//! That is also why the deprovision policy is carried rather than obeyed. A policy decides what the
//! caller does with an orphan, and this crate's only interest in it is that the plan cannot be read
//! without one.
//!
//! # No ambient configuration, and no default
//!
//! The reference implementation read five values out of an ambient execution context, each with a
//! fallback, and wrote three more into the actions it planned as constants. Every one of those is a
//! field of [`PlanConfig`] here, supplied by the caller, with no default of any kind:
//!
//! | value | reference when it was absent | here |
//! |---|---|---|
//! | address pool | a pool compiled into the tool | [`Subnet::new`](crate::Subnet::new) refuses empty text |
//! | reserved head | ten addresses | [`Subnet::new`](crate::Subnet::new) takes the count |
//! | environment | an assumed environment, composed into a label | [`PlanConfig::environment_label`] refuses empty |
//! | deprovision policy | `LOG_ONLY` | [`DeprovisionPolicy::from_name`] refuses empty and refuses unknown |
//! | mesh network identity | required by the ambient context | [`PlanConfig::network_id`] refuses empty |
//! | managed group | one constant name | [`PlanConfig::managed_group`] refuses empty |
//! | infrastructure group | one constant name | [`PlanConfig::exempt_groups`], declared |
//! | peer allow list | one constant CIDR | [`PlanConfig::peer_cidrs`], required when peers are declared |
//! | peer direction | always bidirectional | [`PlanConfig::peer_bidirectional`] |
//! | node role | one constant role string | [`PlanConfig::node_role`], or no role at all |
//!
//! The policy is the sharpest case. The reference turned an absent policy into the least destructive
//! one, so an operator who forgot to declare a policy got log-only behaviour by accident; and it
//! turned an *unreadable* policy into the same thing, so a typo in `REVOKE_AND_DELETE` silently
//! stopped revoking anything. Here a missing policy is [`Refusal::MissingDeprovisionPolicy`] and an
//! unreadable one is [`Refusal::UnknownDeprovisionPolicy`]: a plan that cannot say what it would do
//! to an orphan is not a plan.
//!
//! # Order
//!
//! Every list in the returned [`SyncDiff`] is sorted by a stated key, because a plan is evidence and
//! evidence that reorders itself is not evidence. The reference's lists followed the order of its
//! input slices, so the same observation handed over twice in different orders produced two
//! different documents, and its group lists followed set iteration order, which is not stable
//! between processes for text at all.
//!
//! | list | sorted by |
//! |---|---|
//! | [`SyncDiff::hosts_to_provision`] | host identity, then hostname |
//! | [`SyncDiff::nodes_to_update`] | node identity, then host identity, then target name |
//! | [`SyncDiff::unmanaged_nodes`] | node identity |
//! | [`SyncDiff::nodes_to_deprovision`] | node identity |
//! | [`SyncDiff::missing_peerings`] | peer network identity |
//!
//! Group lists and peer allow lists are deduplicated and sorted, because they are sets written as
//! lists. Identities are compared as bytes: `node-10` sorts before `node-2`, which is a rule, not an
//! accident. Address assignment follows the same rule - provisioning hosts are matched and allocated
//! in identity order - so the address a host is given is a property of the observation rather than
//! of the position its host happened to occupy in a list.
//!
//! An action names what it is about by identity - a host identity, a node identity and name, the
//! address a node reports, the serial a revocation names - rather than embedding the observed record.
//! An action that embedded an observation would carry that observation's lists, and their order,
//! straight back into a document that is meant to be order-free; it would also publish fields the
//! diff never read.
//!
//! [`SyncDiff::summary`] is counts alone, and its [`Display`](std::fmt::Display) renders those
//! counts, so it is order-independent by construction. [`tests/determinism.rs`] feeds one observation
//! over in reversed and rotated orders and asserts the plan, its summary, and its debug rendering are
//! identical.
//!
//! The one input whose order is meaning is [`Host::preferred_addresses`]: it is a precedence list,
//! and reversing it asks for a different address. It is documented as such rather than normalised
//! away.
//!
//! # Stricter than the reference
//!
//! Each of these is a deliberate divergence, and each has a test that names it:
//!
//! 1. **An ambiguous join key is refused, not resolved.** The reference indexed nodes by serial and
//!    by fleet identity with last-one-wins, so two nodes claiming one serial silently picked a
//!    winner - and the loser, being unmatched, became an orphan and could be planned for destructive
//!    deprovisioning. [`Refusal::AmbiguousObservation`] makes the ambiguity the caller's to fix.
//!    Two hosts claiming one identity are refused for the same reason.
//! 2. **Addresses are compared by value.** Both sides are parsed strictly, so a padded or otherwise
//!    differently written address that means the same host still holds its slot. The reference
//!    compared the text, and would hand the same address out twice.
//! 3. **Pools with no assignable address are refused.** The reference accepted `/31` and `/32`
//!    while its own capacity arithmetic and its own host list disagreed about whether those
//!    addresses existed.
//! 4. **A declared policy name is trimmed before it is read.** The reference upper-cased but did
//!    not trim, so a trailing newline from a configuration file downgraded a destructive policy to
//!    log-only.
//! 5. **A fleet identity of zero is an identity.** The reference's index skipped a falsy fleet
//!    identity, so a node registered under `0` was invisible to matching. [`Option`] is the only
//!    representation of absence here.
//! 6. **A peer target with no allow list is refused.** The reference always attached its constant
//!    CIDR, so a route to a peer that permitted nothing through it was impossible to declare and
//!    impossible to notice.
//!
//! # Behaviour kept, quirks included
//!
//! A port that quietly repairs its source is not a port, so these are kept and named:
//!
//! - **A provisioned node drifts immediately.** A new node is asked for the managed group, the
//!   environment label and the host's labels; the drift rule expects the managed group and the
//!   host's labels only. A node provisioned exactly as planned therefore needs an update on the next
//!   pass. This asymmetry is the reference's and is pinned by a ported test.
//! - **A serial match is tried before an identity match,** so one node can be the target of two
//!   hosts' updates in a single plan.
//! - **A route counts as existing by peer identity alone.** A route recorded under a peer is not
//!   replanned whatever its attachment state and whatever source network it records.
//! - **Exempt nodes are skipped before the unmanaged list,** so a lighthouse or an infrastructure
//!   node appears in neither list rather than being listed as unmanaged and merely not acted on.
//! - **`total_changes` does not count unmanaged nodes,** because an unmanaged node and its
//!   deprovision action are one change named twice.
//! - **Observed group duplicates are drift.** The expected set is deduplicated; the observed list is
//!   only sorted, so a node carrying a group twice differs from a node carrying it once.
//! - **The reason text is this crate's own wording.** The reference's sentences named the products
//!   it was written against; a public crate carries no vendor vocabulary, so the reasons here say
//!   what happened in generic terms. Nothing else about the action changes.
//!
//! # Refusals
//!
//! | code | when |
//! |---|---|
//! | [`invalid_subnet`](Refusal::code) | the declared pool is not a usable IPv4 CIDR |
//! | [`subnet_exhausted`](Refusal::code) | the declared pool has no address left |
//! | [`invalid_preferred_address`](Refusal::code) | a declared address is not dotted-decimal IPv4 |
//! | [`preferred_address_outside_pool`](Refusal::code) | a declared address is outside the pool |
//! | [`preferred_address_not_assignable`](Refusal::code) | a declared address is the network or broadcast address |
//! | [`preferred_address_reserved`](Refusal::code) | a declared address is in the reserved head |
//! | [`preferred_address_in_use`](Refusal::code) | a declared address is already held |
//! | [`missing_deprovision_policy`](Refusal::code) | no policy was declared |
//! | [`unknown_deprovision_policy`](Refusal::code) | the declared policy is not one of the three |
//! | [`missing_environment_label`](Refusal::code) | no environment label was declared |
//! | [`missing_managed_group`](Refusal::code) | no managed group was declared |
//! | [`missing_network_id`](Refusal::code) | no network identity was declared |
//! | [`empty_declared_value`](Refusal::code) | a declared value is present but empty |
//! | [`self_peering`](Refusal::code) | a peer target is the network's own identity |
//! | [`missing_peer_cidrs`](Refusal::code) | peers were declared with no allow list |
//! | [`ambiguous_observation`](Refusal::code) | two observations claim one join key |
//!
//! # Golden vectors
//!
//! [`tests/vectors/reference.json`] holds the answers the reference implementation gave for a fixed
//! table of observations, recorded by running it, not by reasoning about it. [`tests/vectors.rs`]
//! asserts both sides: the recorded reference answer and this crate's answer, so a deliberate
//! divergence shows as a `refusal:` outcome where the reference planned something, and every other
//! case has to agree field for field.
//!
//! # Purity
//!
//! The crate contains no unsafe code and no panicking assertions: a value that cannot be produced is
//! a [`Refusal`], never a default. Nothing under `src/` touches the environment, the filesystem, the
//! network, a process or a clock, which is what lets the same tests run under emulated `aarch64` with
//! no network and no fixtures on disk.
//!
//! # Example
//!
//! ```
//! use fleet_mesh_plan::{
//!     DeprovisionPolicy, Host, Node, PlanConfig, Snapshot, Subnet, plan,
//! };
//!
//! fn main() -> Result<(), fleet_mesh_plan::Refusal> {
//!     // Every value the plan consults is declared here; nothing is read from the environment.
//!     let config = PlanConfig::new(
//!         Subnet::new("10.200.0.0/24", 4)?,
//!         "env-staging",
//!         "managed",
//!         DeprovisionPolicy::Quarantine,
//!         "net-core",
//!     )
//!     .with_peer_routes(["net-edge"], ["10.201.0.0/24"], true);
//!
//!     let drifted = Node {
//!         id: "node-1".to_owned(),
//!         name: "alpha-old".to_owned(),
//!         serial: Some("SN-1".to_owned()),
//!         groups: vec!["stale".to_owned()],
//!         ..Node::new("node-1", "alpha-old")
//!     };
//!     let snapshot = Snapshot::new(
//!         vec![Host::new(1, "alpha", "SN-1"), Host::new(2, "beta", "SN-2")],
//!         vec![drifted, Node::new("node-9", "ghost")],
//!         Vec::new(),
//!     );
//!
//!     let diff = plan(&config, &snapshot)?;
//!
//!     // The unmatched host gets the first address above the declared reserved head.
//!     assert_eq!(diff.hosts_to_provision.len(), 1);
//!     assert_eq!(diff.hosts_to_provision[0].hostname, "beta");
//!     assert_eq!(diff.hosts_to_provision[0].assigned_address, "10.200.0.5");
//!
//!     // A node whose name disagrees with its host is an update, not a reprovision.
//!     assert_eq!(diff.nodes_to_update[0].node_id, "node-1");
//!     assert_eq!(diff.nodes_to_update[0].target_name, "alpha");
//!
//!     // Nothing managed accounts for the second node, and the declared policy travels with it.
//!     assert_eq!(diff.unmanaged_nodes[0].node_id, "node-9");
//!     assert_eq!(diff.nodes_to_deprovision[0].policy, DeprovisionPolicy::Quarantine);
//!
//!     // The declared peer has no observed route, so the plan asks for one.
//!     assert_eq!(diff.missing_peerings[0].peer_network_id, "net-edge");
//!     assert_eq!(diff.summary().total_changes(), 4);
//!     Ok(())
//! }
//! ```

#![deny(missing_docs)]

pub mod config;
pub mod diff;
pub mod model;
pub mod refusal;
pub mod subnet;

pub use config::{DeprovisionPolicy, PlanConfig};
pub use diff::{
    DeprovisionAction, PeeringAction, ProvisionAction, Summary, SyncDiff, UnmanagedNode,
    UpdateAction, plan,
};
pub use model::{Host, Node, PeerAttachment, Snapshot};
pub use refusal::Refusal;
pub use subnet::Subnet;
