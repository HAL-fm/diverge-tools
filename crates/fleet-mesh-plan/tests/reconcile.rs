//! Behaviour kept from the reference, one test per behaviour.
//!
//! Every test that came from the reference's own suite cites it; the port's deliberate divergences
//! live in `refusals.rs` and `determinism.rs`, and the reference's own answers are pinned in
//! `vectors.rs`.

use std::collections::BTreeSet;

use fleet_mesh_plan::{
    DeprovisionPolicy, Host, Node, PeerAttachment, PlanConfig, Refusal, Snapshot, Subnet, plan,
};

fn policy(name: &str) -> DeprovisionPolicy {
    DeprovisionPolicy::from_name(name).expect("a policy this crate knows")
}

fn subnet(cidr: &str, reserved: u32) -> Subnet {
    Subnet::new(cidr, reserved).expect("a usable pool")
}

/// The configuration every test here shares unless it says otherwise: a /20 with a ten-address
/// reserved head, one managed group, one environment label and a log-only policy.
fn config() -> PlanConfig {
    PlanConfig::new(
        subnet("10.200.0.0/20", 10),
        "env-production",
        "managed",
        policy("LOG_ONLY"),
        "mesh-finance-prod",
    )
}

fn host(id: u64, hostname: &str, serial: &str, labels: &[&str]) -> Host {
    Host {
        labels: labels.iter().map(|label| (*label).to_owned()).collect(),
        ..Host::new(id, hostname, serial)
    }
}

fn node(id: &str, name: &str, address: &str, groups: &[&str]) -> Node {
    Node {
        address: address.to_owned(),
        groups: groups.iter().map(|group| (*group).to_owned()).collect(),
        ..Node::new(id, name)
    }
}

/// The three-host, two-node observation the reference's own suite used.
fn observed_fleet() -> Snapshot {
    Snapshot::new(
        vec![
            host(
                101,
                "finance-fleet-workstation-01.corp",
                "C02FINA001",
                &["workstation", "eng-fleet", "compliant"],
            ),
            host(
                102,
                "finance-fleet-srv-prod-01.internal",
                "SRVFINA002",
                &["server", "production", "mesh-enabled"],
            ),
            host(
                103,
                "finance-fleet-laptop-exec-01.corp",
                "LTFINA003",
                &["executive", "workstation"],
            ),
        ],
        vec![
            Node {
                groups: vec!["lighthouse".to_owned(), "infrastructure".to_owned()],
                is_lighthouse: true,
                ..node(
                    "node-mesh-finance-prod-lighthouse-01",
                    "finance-fleet-lighthouse",
                    "10.200.0.1",
                    &[],
                )
            },
            Node {
                fleet_host_id: Some(102),
                serial: Some("SRVFINA002".to_owned()),
                ..node(
                    "node-mesh-finance-prod-srv-01",
                    "finance-fleet-srv-prod-01.internal",
                    "10.200.0.2",
                    &["server", "production"],
                )
            },
        ],
        Vec::new(),
    )
}

// ported: tests/test_reconciler.py::test_reconciler_diff_computation
#[test]
fn two_hosts_provisioned_one_node_updated_one_route_missing() {
    let config = config().with_peer_routes(["mesh-shared-01"], ["10.200.0.0/16"], true);
    let diff = plan(&config, &observed_fleet()).expect("a plan");

    assert_eq!(
        diff.hosts_to_provision.len(),
        2,
        "hosts 101 and 103 have no node"
    );
    assert_eq!(
        diff.hosts_to_provision
            .iter()
            .map(|action| action.host_id)
            .collect::<Vec<_>>(),
        vec![101, 103],
        "in host identity order"
    );
    for action in &diff.hosts_to_provision {
        assert!(
            action.assigned_address.starts_with("10.200."),
            "{} was assigned {}",
            action.hostname,
            action.assigned_address
        );
    }
    assert_eq!(diff.hosts_to_provision[0].assigned_address, "10.200.0.11");
    assert_eq!(diff.hosts_to_provision[1].assigned_address, "10.200.0.12");
    assert_eq!(
        diff.hosts_to_provision[0].target_groups,
        vec![
            "compliant".to_owned(),
            "eng-fleet".to_owned(),
            "env-production".to_owned(),
            "managed".to_owned(),
            "workstation".to_owned(),
        ]
    );

    assert_eq!(
        diff.nodes_to_update.len(),
        1,
        "the srv node's groups are stale"
    );
    let update = &diff.nodes_to_update[0];
    assert_eq!(update.node_id, "node-mesh-finance-prod-srv-01");
    assert_eq!(update.host_id, 102);
    assert_eq!(
        update.target_groups,
        vec![
            "managed".to_owned(),
            "mesh-enabled".to_owned(),
            "production".to_owned(),
            "server".to_owned(),
        ]
    );

    assert!(
        diff.unmanaged_nodes.is_empty(),
        "the lighthouse is infrastructure, not an orphan"
    );
    assert_eq!(diff.missing_peerings.len(), 1);
    let route = &diff.missing_peerings[0];
    assert_eq!(route.source_network_id, "mesh-finance-prod");
    assert_eq!(route.peer_network_id, "mesh-shared-01");
    assert_eq!(route.allowed_cidrs, vec!["10.200.0.0/16".to_owned()]);
    assert!(route.bidirectional);

    let summary = diff.summary();
    assert_eq!(summary.hosts_to_provision, 2);
    assert_eq!(summary.nodes_to_update, 1);
    assert_eq!(summary.missing_peerings, 1);
    assert_eq!(summary.total_changes(), 4);
    assert_eq!(
        summary.to_string(),
        "provision 2, update 1, unmanaged 0, deprovision 0, peers 1, total 4"
    );
}

// ported: tests/test_reconciler.py::test_reconciler_with_custom_tenant_cidr
#[test]
fn the_declared_pool_supplies_the_addresses() {
    let config = PlanConfig::new(
        subnet("172.16.10.0/24", 10),
        "env-staging",
        "managed",
        policy("LOG_ONLY"),
        "mesh-custom-prod",
    );
    let observed = Snapshot::new(
        vec![
            host(1, "custom-a.internal", "AA1", &["server"]),
            host(2, "custom-b.internal", "AA2", &["server"]),
        ],
        Vec::new(),
        Vec::new(),
    );

    let diff = plan(&config, &observed).expect("a plan");
    assert_eq!(diff.hosts_to_provision.len(), 2);
    for action in &diff.hosts_to_provision {
        assert!(
            action.assigned_address.starts_with("172.16.10."),
            "{} was assigned {}",
            action.hostname,
            action.assigned_address
        );
    }
    assert_eq!(diff.hosts_to_provision[0].assigned_address, "172.16.10.11");
    assert_eq!(diff.hosts_to_provision[1].assigned_address, "172.16.10.12");
}

// ported: tests/test_reconciler.py::test_deprovision_quarantine_policy
#[test]
fn an_orphan_carries_the_quarantine_policy() {
    let observed = Snapshot::new(
        Vec::new(),
        vec![Node {
            fleet_host_id: Some(9999),
            serial: Some("OLD-DECOM-001".to_owned()),
            ..node(
                "node-orphan-001",
                "finance-old-decommissioned-laptop",
                "10.200.0.88",
                &["workstation", "managed"],
            )
        }],
        Vec::new(),
    );
    let config = PlanConfig {
        policy: policy("QUARANTINE"),
        ..config()
    };

    let diff = plan(&config, &observed).expect("a plan");
    assert_eq!(diff.unmanaged_nodes.len(), 1);
    assert_eq!(diff.unmanaged_nodes[0].node_id, "node-orphan-001");
    assert_eq!(diff.nodes_to_deprovision.len(), 1);
    let action = &diff.nodes_to_deprovision[0];
    assert_eq!(action.policy, DeprovisionPolicy::Quarantine);
    assert_eq!(action.policy.name(), "QUARANTINE");
    assert!(
        action.reason.contains("finance-old-decommissioned-laptop"),
        "the reason names the node: {}",
        action.reason
    );
    assert_eq!(diff.summary().unmanaged_nodes, 1);
    assert_eq!(diff.summary().total_changes(), 1, "one change named twice");
}

// ported: tests/test_reconciler.py::test_deprovision_revoke_and_delete_policy
#[test]
fn an_orphan_carries_the_revoke_and_delete_policy() {
    let config = PlanConfig {
        policy: policy("REVOKE_AND_DELETE"),
        ..config()
    };
    let observed = Snapshot::new(
        Vec::new(),
        vec![Node {
            fleet_host_id: Some(8888),
            serial: Some("STOLEN-SN-777".to_owned()),
            ..node(
                "node-stolen-001",
                "finance-stolen-device",
                "10.200.0.99",
                &["workstation"],
            )
        }],
        Vec::new(),
    );

    let diff = plan(&config, &observed).expect("a plan");
    assert_eq!(diff.nodes_to_deprovision.len(), 1);
    assert_eq!(
        diff.nodes_to_deprovision[0].policy,
        DeprovisionPolicy::RevokeAndDelete
    );
    assert_eq!(
        diff.nodes_to_deprovision[0].node_serial.as_deref(),
        Some("STOLEN-SN-777")
    );
}

// ported: tests/test_reconciler.py::test_deprovision_lighthouse_infrastructure_exemption
#[test]
fn lighthouses_and_exempt_groups_are_never_deprovisioned() {
    let config = config().with_exempt_groups(["infrastructure"]);
    let observed = Snapshot::new(
        Vec::new(),
        vec![
            Node {
                is_lighthouse: true,
                ..node(
                    "node-lighthouse-01",
                    "finance-fleet-lighthouse",
                    "10.200.0.1",
                    &["lighthouse", "infrastructure"],
                )
            },
            node(
                "node-gateway-01",
                "finance-mesh-gateway-01",
                "10.200.0.2",
                &["infrastructure", "gateway"],
            ),
            node(
                "node-plain-01",
                "plain.internal",
                "10.200.0.3",
                &["workstation"],
            ),
        ],
        Vec::new(),
    );

    let diff = plan(&config, &observed).expect("a plan");
    let unmanaged: Vec<&str> = diff
        .unmanaged_nodes
        .iter()
        .map(|entry| entry.node_id.as_str())
        .collect();
    assert_eq!(
        unmanaged,
        vec!["node-plain-01"],
        "the lighthouse and the gateway are exempt; the plain node is not"
    );
    assert_eq!(diff.nodes_to_deprovision.len(), 1);
    assert_eq!(diff.nodes_to_deprovision[0].node_id, "node-plain-01");
}

// ported: tests/test_reconciler.py::test_ipam_allocation_large_subnet_500_nodes
#[test]
fn five_hundred_allocations_in_a_slash_22_are_unique_and_above_the_head() {
    let config = PlanConfig::new(
        subnet("10.100.0.0/22", 10),
        "env-production",
        "managed",
        policy("LOG_ONLY"),
        "mesh-large",
    );
    let hosts = (1..=500u64)
        .map(|index| {
            host(
                index,
                &format!("h{index}.internal"),
                &format!("S{index}"),
                &[],
            )
        })
        .collect();

    let diff = plan(&config, &Snapshot::new(hosts, Vec::new(), Vec::new())).expect("a plan");
    assert_eq!(diff.hosts_to_provision.len(), 500);
    let addresses: BTreeSet<&str> = diff
        .hosts_to_provision
        .iter()
        .map(|action| action.assigned_address.as_str())
        .collect();
    assert_eq!(addresses.len(), 500, "every allocation is unique");
    for address in &addresses {
        assert!(address.starts_with("10.100."), "{address} is in the pool");
        assert!(
            !matches!(
                *address,
                "10.100.0.1"
                    | "10.100.0.2"
                    | "10.100.0.3"
                    | "10.100.0.4"
                    | "10.100.0.5"
                    | "10.100.0.6"
                    | "10.100.0.7"
                    | "10.100.0.8"
                    | "10.100.0.9"
                    | "10.100.0.10"
            ),
            "{address} is in the reserved head"
        );
    }
    assert!(
        addresses.contains("10.100.0.11"),
        "the head ends where assignment starts"
    );
}

// ported: tests/test_reconciler.py::test_ipam_reserved_infrastructure_protection
#[test]
fn the_reserved_head_is_never_allocated() {
    let config = PlanConfig::new(
        subnet("10.200.0.0/24", 10),
        "env-production",
        "managed",
        policy("LOG_ONLY"),
        "mesh-a",
    );
    let hosts = (1..=20u64)
        .map(|index| {
            host(
                index,
                &format!("h{index}.internal"),
                &format!("S{index}"),
                &[],
            )
        })
        .collect();

    let diff = plan(&config, &Snapshot::new(hosts, Vec::new(), Vec::new())).expect("a plan");
    let addresses: Vec<u32> = diff
        .hosts_to_provision
        .iter()
        .map(|action| {
            action
                .assigned_address
                .rsplit('.')
                .next()
                .and_then(|last| last.parse::<u32>().ok())
                .expect("a last octet")
        })
        .collect();
    assert_eq!(addresses.len(), 20);
    assert_eq!(addresses.first().copied(), Some(11));
    assert_eq!(addresses.last().copied(), Some(30));
    assert_eq!(
        addresses.iter().copied().collect::<BTreeSet<u32>>().len(),
        20,
        "each address is used once"
    );
}

// ported: tests/test_reconciler.py::test_ipam_subnet_exhaustion_error
#[test]
fn a_pool_of_two_usable_addresses_refuses_the_third() {
    let pool = subnet("192.168.1.0/29", 4);
    assert_eq!(
        pool.usable_hosts(),
        2,
        "six assignable addresses, four held back"
    );
    let config = PlanConfig::new(
        pool,
        "env-production",
        "managed",
        policy("LOG_ONLY"),
        "mesh-small",
    );
    let two = Snapshot::new(
        vec![
            host(1, "a.internal", "S1", &[]),
            host(2, "b.internal", "S2", &[]),
        ],
        Vec::new(),
        Vec::new(),
    );
    let diff = plan(&config, &two).expect("two hosts fit");
    assert_eq!(diff.hosts_to_provision.len(), 2);
    assert_eq!(diff.hosts_to_provision[0].assigned_address, "192.168.1.5");
    assert_eq!(diff.hosts_to_provision[1].assigned_address, "192.168.1.6");

    let three = Snapshot::new(
        vec![
            host(1, "a.internal", "S1", &[]),
            host(2, "b.internal", "S2", &[]),
            host(3, "c.internal", "S3", &[]),
        ],
        Vec::new(),
        Vec::new(),
    );
    match plan(&config, &three) {
        Err(refusal @ Refusal::SubnetExhausted { .. }) => {
            assert_eq!(refusal.code(), "subnet_exhausted");
            assert_eq!(
                refusal,
                Refusal::SubnetExhausted {
                    subnet: "192.168.1.0/29".to_owned(),
                    usable: 2,
                    allocated: 2,
                }
            );
            assert!(refusal.to_string().contains("2 of 2 assignable addresses"));
        }
        other => panic!("expected exhaustion, got {other:?}"),
    }
}

// ported: tests/test_reconciler.py::test_ipam_preferred_static_ip_allocation
#[test]
fn a_declared_address_is_honoured_and_every_conflict_is_refused() {
    let config = PlanConfig::new(
        subnet("10.200.0.0/24", 10),
        "env-production",
        "managed",
        policy("LOG_ONLY"),
        "mesh-a",
    );
    let observed = Snapshot::new(
        vec![Host {
            preferred_addresses: vec!["10.200.0.55".to_owned()],
            ..host(1, "static.internal", "P1", &[])
        }],
        Vec::new(),
        Vec::new(),
    );
    let diff = plan(&config, &observed).expect("a plan");
    assert_eq!(diff.hosts_to_provision[0].assigned_address, "10.200.0.55");

    let held_elsewhere = Snapshot::new(
        vec![
            Host {
                preferred_addresses: vec!["10.200.0.55".to_owned()],
                ..host(1, "static.internal", "P1", &[])
            },
            Host {
                preferred_addresses: vec!["10.200.0.55".to_owned()],
                ..host(2, "second.internal", "P2", &[])
            },
        ],
        Vec::new(),
        Vec::new(),
    );
    assert_refusal(
        plan(&config, &held_elsewhere),
        "preferred_address_in_use",
        Refusal::PreferredAddressInUse {
            host: "second.internal".to_owned(),
            address: "10.200.0.55".to_owned(),
        },
    );

    let outside = Snapshot::new(
        vec![Host {
            preferred_addresses: vec!["192.168.1.50".to_owned()],
            ..host(1, "static.internal", "P1", &[])
        }],
        Vec::new(),
        Vec::new(),
    );
    assert_refusal(
        plan(&config, &outside),
        "preferred_address_outside_pool",
        Refusal::PreferredAddressOutsidePool {
            host: "static.internal".to_owned(),
            address: "192.168.1.50".to_owned(),
            subnet: "10.200.0.0/24".to_owned(),
        },
    );

    let reserved = Snapshot::new(
        vec![Host {
            preferred_addresses: vec!["10.200.0.5".to_owned()],
            ..host(1, "static.internal", "P1", &[])
        }],
        Vec::new(),
        Vec::new(),
    );
    assert_refusal(
        plan(&config, &reserved),
        "preferred_address_reserved",
        Refusal::PreferredAddressReserved {
            host: "static.internal".to_owned(),
            address: "10.200.0.5".to_owned(),
            reserved: 10,
        },
    );
}

/// Assert a plan was refused, with this code and this exact refusal.
fn assert_refusal(
    result: Result<fleet_mesh_plan::SyncDiff, Refusal>,
    code: &str,
    expected: Refusal,
) {
    match result {
        Err(refusal) => {
            assert_eq!(refusal.code(), code);
            assert_eq!(refusal, expected);
        }
        Ok(diff) => panic!("expected {code}, got a plan of {} changes", diff.summary()),
    }
}

// kept: reconciler.compute_diff groups a new node by environment and expects no such group back
#[test]
fn a_node_provisioned_as_planned_drifts_on_the_next_pass() {
    let config = config();
    let first = Snapshot::new(
        vec![host(8, "agreed.internal", "D1", &["server"])],
        Vec::new(),
        Vec::new(),
    );
    let diff = plan(&config, &first).expect("a plan");
    assert_eq!(
        diff.hosts_to_provision[0].target_groups,
        vec![
            "env-production".to_owned(),
            "managed".to_owned(),
            "server".to_owned()
        ]
    );

    let observed = Snapshot::new(
        vec![host(8, "agreed.internal", "D1", &["server"])],
        vec![Node {
            fleet_host_id: Some(8),
            serial: Some("D1".to_owned()),
            groups: diff.hosts_to_provision[0].target_groups.clone(),
            ..node("node-8", "agreed.internal", "10.200.0.11", &[])
        }],
        Vec::new(),
    );
    let second = plan(&config, &observed).expect("a plan");
    assert_eq!(second.hosts_to_provision.len(), 0);
    assert_eq!(
        second.nodes_to_update.len(),
        1,
        "the environment label is unexpected"
    );
    assert_eq!(
        second.nodes_to_update[0].target_groups,
        vec!["managed".to_owned(), "server".to_owned()]
    );
}

// kept: reconciler.compute_diff matches on serial before identity
#[test]
fn a_serial_match_is_tried_before_an_identity_match() {
    let config = config();
    let observed = Snapshot::new(
        vec![
            host(200, "a-new.internal", "SN-A", &[]),
            host(500, "b-other.internal", "SN-B", &[]),
        ],
        vec![Node {
            fleet_host_id: Some(500),
            serial: Some("SN-A".to_owned()),
            ..node("node-shared", "a-old.internal", "10.200.0.5", &["managed"])
        }],
        Vec::new(),
    );

    let diff = plan(&config, &observed).expect("a plan");
    assert_eq!(
        diff.nodes_to_update.len(),
        2,
        "one node is the target of both hosts' updates"
    );
    assert_eq!(diff.nodes_to_update[0].target_name, "a-new.internal");
    assert_eq!(diff.nodes_to_update[1].target_name, "b-other.internal");
    assert!(
        diff.unmanaged_nodes.is_empty(),
        "the node is matched twice over"
    );
}

// kept: reconciler.compute_diff walks its address candidates in the caller's order
#[test]
fn an_empty_address_candidate_falls_through_to_the_next() {
    let config = config();
    let observed = Snapshot::new(
        vec![Host {
            preferred_addresses: vec![String::new(), "10.200.0.79".to_owned()],
            ..host(11, "b.internal", "P2", &[])
        }],
        Vec::new(),
        Vec::new(),
    );
    let diff = plan(&config, &observed).expect("a plan");
    assert_eq!(diff.hosts_to_provision[0].assigned_address, "10.200.0.79");
}

#[test]
fn an_empty_observation_plans_nothing() {
    let diff = plan(&config(), &Snapshot::empty()).expect("a plan");
    assert!(diff.is_empty());
    assert_eq!(diff.summary().total_changes(), 0);
    assert_eq!(diff, fleet_mesh_plan::SyncDiff::default());
}

#[test]
fn a_route_that_is_already_attached_is_not_replanned() {
    let config = config().with_peer_routes(["mesh-b", "mesh-c"], ["10.200.0.0/16"], true);
    let observed = Snapshot::new(Vec::new(), Vec::new(), vec![PeerAttachment::new("mesh-b")]);
    let diff = plan(&config, &observed).expect("a plan");
    assert_eq!(diff.missing_peerings.len(), 1);
    assert_eq!(diff.missing_peerings[0].peer_network_id, "mesh-c");
}

#[test]
fn a_node_that_reports_no_address_holds_no_address() {
    let config = config();
    let observed = Snapshot::new(
        vec![host(9, "new.internal", "NEW9", &[])],
        vec![Node {
            fleet_host_id: Some(7),
            ..node("node-7", "agreed.internal", "", &["managed"])
        }],
        Vec::new(),
    );
    let diff = plan(&config, &observed).expect("a plan");
    assert_eq!(diff.hosts_to_provision[0].assigned_address, "10.200.0.11");
}

#[test]
fn the_exemption_group_is_declared_rather_than_assumed() {
    let observed = Snapshot::new(
        Vec::new(),
        vec![node(
            "node-gateway-01",
            "finance-mesh-gateway-01",
            "10.200.0.2",
            &["infrastructure", "gateway"],
        )],
        Vec::new(),
    );

    let without = plan(&config(), &observed).expect("a plan");
    assert_eq!(
        without.nodes_to_deprovision.len(),
        1,
        "with no group declared exempt, an infrastructure node is an orphan like any other"
    );

    let with = plan(&config().with_exempt_groups(["infrastructure"]), &observed).expect("a plan");
    assert_eq!(with.nodes_to_deprovision.len(), 0);
}

#[test]
fn the_node_role_is_declared_rather_than_assumed() {
    let observed = Snapshot::new(
        vec![host(1, "a.internal", "R1", &[])],
        Vec::new(),
        Vec::new(),
    );
    let without = plan(&config(), &observed).expect("a plan");
    assert_eq!(without.hosts_to_provision[0].role, None);

    let with = plan(&config().with_node_role("mesh-node"), &observed).expect("a plan");
    assert_eq!(
        with.hosts_to_provision[0].role.as_deref(),
        Some("mesh-node")
    );
}

/// A `/0` pool spans the address space, and its mask must be built without shifting a u32 by 32.
///
/// `u32::MAX << 32` is an overflow: a debug build panics on it and a release build wraps the shift, so
/// the mask comes out as the exact opposite of a /0 - network and broadcast swap ends and the usable
/// count is nonsense. A /0 has assignable hosts, so the pool is computed rather than refused.
#[test]
fn a_zero_prefix_pool_is_computed_without_shifting_by_thirty_two() {
    let pool = Subnet::new("0.0.0.0/0", 2).expect("a /0 is a legal pool");
    assert_eq!(pool.cidr(), "0.0.0.0/0");
    assert_eq!(
        pool.usable_hosts(),
        4_294_967_292,
        "the whole address space less network, broadcast and the reserved head"
    );
    assert!(pool.contains(0), "the pool reaches the first address");
    assert!(pool.contains(u32::MAX), "the pool reaches the last address");
}
