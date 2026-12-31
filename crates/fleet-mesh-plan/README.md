# fleet-mesh-plan

A plan-only reconcile diff between a managed host fleet and its mesh. Two pictures of the same estate
are compared - what the fleet says it manages, and what the mesh says exists - and what comes back is
what would have to change for the second to agree with the first, as five sorted lists. The crate
performs nothing: carrying the plan out belongs to whatever the caller trusts to make changes.

## Inputs and outputs

The caller declares a configuration and an observation:

- `Subnet::new("10.200.0.0/24", 4)?` declares the address pool and the number of addresses at its head
  that belong to infrastructure. `PlanConfig::new(subnet, environment_label, managed_group, policy,
  network_id)` declares the rest; `with_exempt_groups`, `with_peer_routes(targets, cidrs,
  bidirectional)` and `with_node_role` declare what a plan may consult but cannot do without.
  `DeprovisionPolicy::from_name` reads a policy name and refuses one it does not know rather than
  downgrading it.
- `Snapshot::new(hosts, nodes, peerings)` is what was observed: `Host` (identity, hostname, serial,
  labels, preferred addresses in the caller's precedence order), `Node` (identity, name, address,
  groups, lighthouse flag, fleet identity, serial) and `PeerAttachment`. The order of the three slices
  carries no meaning.
- `plan(&PlanConfig, &Snapshot) -> Result<SyncDiff, Refusal>`. The diff holds
  `hosts_to_provision` (`ProvisionAction` with an `assigned_address`, `target_groups` and optional
  `role`), `nodes_to_update`, `unmanaged_nodes`, `nodes_to_deprovision` (`DeprovisionAction` carrying
  the `policy`), and `missing_peerings`. `summary()` is counts alone, `total_changes()` sums them, and
  `is_empty()` means observed already agrees with declared.

Every list is sorted by a stated key, so an address a host is given is a property of the observation
rather than of the position its host occupied in a list.

## Refusal codes

| code | what it means |
|---|---|
| `invalid_subnet` | the declared pool is not a usable IPv4 CIDR, or has no assignable address |
| `subnet_exhausted` | the declared pool has no address left |
| `invalid_preferred_address` | a declared address is not dotted-decimal IPv4 |
| `preferred_address_outside_pool` | a declared address is outside the pool |
| `preferred_address_not_assignable` | a declared address is the network or broadcast address |
| `preferred_address_reserved` | a declared address is in the reserved head |
| `preferred_address_in_use` | a declared address is already held |
| `missing_deprovision_policy` | no policy was declared |
| `unknown_deprovision_policy` | the declared policy is not one of the three |
| `missing_environment_label` | no environment label was declared |
| `missing_managed_group` | no managed group was declared |
| `missing_network_id` | no network identity was declared |
| `empty_declared_value` | a declared value is present but empty |
| `self_peering` | a peer target is the network's own identity |
| `missing_peer_cidrs` | peers were declared with no allow list |
| `ambiguous_observation` | two observations claim one join key |

An ambiguous join key is refused rather than resolved to whichever observation was seen last, because
the loser of that choice becomes an orphan and an orphan can be planned for destructive
deprovisioning.

## Seams the caller supplies

There is no trait to implement and no injected client, because this crate plans and does not act. The
values the reference read from an ambient execution context are fields of `PlanConfig` here: the pool
and its reserved head, the environment label, the managed group, the exempt groups, the network
identity, the peer allow list, the direction a route is asked for, the node role and the deprovision
policy. The observation arrives as `Snapshot` data.

That is safe because the crate owns nothing to leak: it opens no socket, reads no file, no environment
variable and no clock, and spawns no process. The policy is carried into every deprovision action
rather than obeyed, so a caller always reads the policy that was actually declared.

## Example

This is the crate's own doctest, verbatim.

```rust
use fleet_mesh_plan::{
    DeprovisionPolicy, Host, Node, PlanConfig, Snapshot, Subnet, plan,
};

fn main() -> Result<(), fleet_mesh_plan::Refusal> {
    // Every value the plan consults is declared here; nothing is read from the environment.
    let config = PlanConfig::new(
        Subnet::new("10.200.0.0/24", 4)?,
        "env-staging",
        "managed",
        DeprovisionPolicy::Quarantine,
        "net-core",
    )
    .with_peer_routes(["net-edge"], ["10.201.0.0/24"], true);

    let drifted = Node {
        id: "node-1".to_owned(),
        name: "alpha-old".to_owned(),
        serial: Some("SN-1".to_owned()),
        groups: vec!["stale".to_owned()],
        ..Node::new("node-1", "alpha-old")
    };
    let snapshot = Snapshot::new(
        vec![Host::new(1, "alpha", "SN-1"), Host::new(2, "beta", "SN-2")],
        vec![drifted, Node::new("node-9", "ghost")],
        Vec::new(),
    );

    let diff = plan(&config, &snapshot)?;

    // The unmatched host gets the first address above the declared reserved head.
    assert_eq!(diff.hosts_to_provision.len(), 1);
    assert_eq!(diff.hosts_to_provision[0].hostname, "beta");
    assert_eq!(diff.hosts_to_provision[0].assigned_address, "10.200.0.5");

    // A node whose name disagrees with its host is an update, not a reprovision.
    assert_eq!(diff.nodes_to_update[0].node_id, "node-1");
    assert_eq!(diff.nodes_to_update[0].target_name, "alpha");

    // Nothing managed accounts for the second node, and the declared policy travels with it.
    assert_eq!(diff.unmanaged_nodes[0].node_id, "node-9");
    assert_eq!(diff.nodes_to_deprovision[0].policy, DeprovisionPolicy::Quarantine);

    // The declared peer has no observed route, so the plan asks for one.
    assert_eq!(diff.missing_peerings[0].peer_network_id, "net-edge");
    assert_eq!(diff.summary().total_changes(), 4);
    Ok(())
}
```
