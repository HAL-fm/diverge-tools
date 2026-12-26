//! The determinism guarantee: the same observation plans the same way whatever order it arrives in.
//!
//! This is a divergence from the reference, which emitted its lists in input order and its group
//! lists in set-iteration order. The rule this crate chose is stated in the crate docs: every list is
//! sorted by a named key, and two sets written as lists (groups, peer allow lists) are deduplicated
//! and sorted. The tests below feed one observation over in reversed and rotated orders and assert
//! the plan, its debug rendering, its summary and its address assignments are identical.

use fleet_mesh_plan::{
    DeprovisionPolicy, Host, Node, PeerAttachment, PlanConfig, Snapshot, Subnet, SyncDiff, plan,
};

fn config(targets: &[&str], cidrs: &[&str]) -> PlanConfig {
    PlanConfig::new(
        Subnet::new("10.200.0.0/20", 10).expect("a usable pool"),
        "env-production",
        "managed",
        DeprovisionPolicy::from_name("QUARANTINE").expect("a policy"),
        "mesh-home",
    )
    .with_peer_routes(targets.iter().copied(), cidrs.iter().copied(), true)
}

fn host(id: u64, hostname: &str, serial: &str, labels: &[&str]) -> Host {
    Host {
        labels: labels.iter().map(|label| (*label).to_owned()).collect(),
        ..Host::new(id, hostname, serial)
    }
}

/// One observation in which every list of the diff is populated: two nodes to update, two hosts to
/// provision, two orphans, and two missing routes.
fn hosts() -> Vec<Host> {
    vec![
        host(305, "e-five.internal", "S5", &[]),
        host(301, "c-three.internal", "S3", &["server", "beta"]),
        host(303, "g-seven.internal", "S2", &["alpha", "alpha"]),
        host(302, "b-two.internal", "S1", &["workstation", "alpha"]),
    ]
}

fn nodes() -> Vec<Node> {
    vec![
        Node {
            groups: vec![
                "beta".to_owned(),
                "server".to_owned(),
                "managed".to_owned(),
                "env-production".to_owned(),
            ],
            serial: Some("S3".to_owned()),
            fleet_host_id: Some(301),
            ..Node::new("node-c", "c-three.internal")
        },
        Node {
            address: "10.200.0.1".to_owned(),
            groups: vec!["lighthouse".to_owned(), "infrastructure".to_owned()],
            is_lighthouse: true,
            ..Node::new("node-lighthouse", "home-lighthouse")
        },
        Node {
            address: "10.200.0.2".to_owned(),
            groups: vec!["managed".to_owned()],
            serial: Some("S1".to_owned()),
            fleet_host_id: Some(302),
            ..Node::new("node-a", "drifted.internal")
        },
        Node {
            address: "10.200.0.3".to_owned(),
            groups: vec!["workstation".to_owned()],
            ..Node::new("node-orphan-two", "orphan-two.internal")
        },
        Node {
            address: "10.200.0.4".to_owned(),
            groups: vec!["beta".to_owned()],
            fleet_host_id: Some(999),
            ..Node::new("node-orphan-one", "orphan-one.internal")
        },
    ]
}

fn peerings() -> Vec<PeerAttachment> {
    vec![PeerAttachment::new("mesh-b")]
}

/// Every list of `items`, rotated left by `by`.
fn rotated<T: Clone>(items: &[T], by: usize) -> Vec<T> {
    items
        .iter()
        .cycle()
        .skip(by)
        .take(items.len())
        .cloned()
        .collect()
}

fn forward() -> SyncDiff {
    plan(
        &config(&["mesh-a", "mesh-b", "mesh-c"], &["10.200.0.0/16"]),
        &Snapshot::new(hosts(), nodes(), peerings()),
    )
    .expect("a plan")
}

fn assert_all_lists_populated(diff: &SyncDiff) {
    assert_eq!(
        diff.hosts_to_provision.len(),
        2,
        "hosts 303 and 305 need nodes"
    );
    assert_eq!(
        diff.nodes_to_update.len(),
        2,
        "node-a and node-c have drifted"
    );
    assert_eq!(diff.unmanaged_nodes.len(), 2);
    assert_eq!(diff.nodes_to_deprovision.len(), 2);
    assert_eq!(diff.missing_peerings.len(), 2, "mesh-a and mesh-c");
}

#[test]
fn reversed_input_slices_plan_identically() {
    let forward = forward();
    assert_all_lists_populated(&forward);

    let mut reversed_hosts = hosts();
    reversed_hosts.reverse();
    for host in &mut reversed_hosts {
        host.labels.reverse();
    }
    let mut reversed_nodes = nodes();
    reversed_nodes.reverse();
    let mut reversed_peerings = peerings();
    reversed_peerings.reverse();
    let reversed = plan(
        &config(&["mesh-c", "mesh-b", "mesh-a"], &["10.200.0.0/16"]),
        &Snapshot::new(reversed_hosts, reversed_nodes, reversed_peerings),
    )
    .expect("a plan");

    assert_eq!(
        forward, reversed,
        "the plan is a function of the observation"
    );
    assert_eq!(
        format!("{forward:?}"),
        format!("{reversed:?}"),
        "the debug rendering does not depend on input order"
    );
    assert_eq!(
        forward.summary().to_string(),
        reversed.summary().to_string()
    );
}

#[test]
fn each_slice_rotated_on_its_own_plans_identically() {
    let forward = forward();
    for shift in 1..4 {
        let observed = plan(
            &config(&["mesh-a", "mesh-b", "mesh-c"], &["10.200.0.0/16"]),
            &Snapshot::new(
                rotated(&hosts(), shift),
                rotated(&nodes(), shift),
                rotated(&peerings(), shift),
            ),
        )
        .expect("a plan");
        assert_eq!(forward, observed, "rotation by {shift}");
    }

    // One slice at a time, so a dependence on any single slice's order shows on its own.
    for shift in 1..4 {
        let observed = plan(
            &config(&["mesh-a", "mesh-b", "mesh-c"], &["10.200.0.0/16"]),
            &Snapshot::new(rotated(&hosts(), shift), nodes(), peerings()),
        )
        .expect("a plan");
        assert_eq!(forward, observed, "hosts rotated by {shift}");

        let observed = plan(
            &config(&["mesh-a", "mesh-b", "mesh-c"], &["10.200.0.0/16"]),
            &Snapshot::new(hosts(), rotated(&nodes(), shift), peerings()),
        )
        .expect("a plan");
        assert_eq!(forward, observed, "nodes rotated by {shift}");

        let observed = plan(
            &config(&["mesh-a", "mesh-b", "mesh-c"], &["10.200.0.0/16"]),
            &Snapshot::new(hosts(), nodes(), rotated(&peerings(), shift)),
        )
        .expect("a plan");
        assert_eq!(forward, observed, "peerings rotated by {shift}");
    }
}

#[test]
fn an_address_follows_the_identity_order_not_the_input_order() {
    let forward = forward();
    let addresses: Vec<(u64, String)> = forward
        .hosts_to_provision
        .iter()
        .map(|action| (action.host_id, action.assigned_address.clone()))
        .collect();
    assert_eq!(
        addresses,
        vec![
            (303, "10.200.0.11".to_owned()),
            (305, "10.200.0.12".to_owned()),
        ],
        "allocation walks the provisioning hosts in identity order"
    );

    for shift in 1..4 {
        let observed = plan(
            &config(&["mesh-a", "mesh-b", "mesh-c"], &["10.200.0.0/16"]),
            &Snapshot::new(rotated(&hosts(), shift), nodes(), peerings()),
        )
        .expect("a plan");
        let permuted: Vec<(u64, String)> = observed
            .hosts_to_provision
            .iter()
            .map(|action| (action.host_id, action.assigned_address.clone()))
            .collect();
        assert_eq!(addresses, permuted, "rotation by {shift}");
    }
}

#[test]
fn every_list_is_in_its_stated_order() {
    let diff = forward();

    let provision_keys: Vec<(u64, &str)> = diff
        .hosts_to_provision
        .iter()
        .map(|action| (action.host_id, action.hostname.as_str()))
        .collect();
    assert!(
        provision_keys.windows(2).all(|pair| pair[0] <= pair[1]),
        "provision actions are sorted by host identity, then hostname"
    );

    let update_keys: Vec<(&str, u64, &str)> = diff
        .nodes_to_update
        .iter()
        .map(|action| {
            (
                action.node_id.as_str(),
                action.host_id,
                action.target_name.as_str(),
            )
        })
        .collect();
    assert!(update_keys.windows(2).all(|pair| pair[0] <= pair[1]));

    let unmanaged: Vec<&str> = diff
        .unmanaged_nodes
        .iter()
        .map(|entry| entry.node_id.as_str())
        .collect();
    assert!(unmanaged.windows(2).all(|pair| pair[0] <= pair[1]));

    let deprovision: Vec<&str> = diff
        .nodes_to_deprovision
        .iter()
        .map(|action| action.node_id.as_str())
        .collect();
    assert_eq!(unmanaged, deprovision, "the same nodes, in the same order");

    let peers: Vec<&str> = diff
        .missing_peerings
        .iter()
        .map(|action| action.peer_network_id.as_str())
        .collect();
    assert!(peers.windows(2).all(|pair| pair[0] <= pair[1]));
    assert_eq!(peers, vec!["mesh-a", "mesh-c"]);

    for action in &diff.hosts_to_provision {
        let mut sorted = action.target_groups.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(
            action.target_groups, sorted,
            "groups are sorted and deduplicated"
        );
    }
    for action in &diff.nodes_to_update {
        let mut sorted = action.target_groups.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(action.target_groups, sorted);
    }

    // The duplicate label on host 303 collapses; the duplicate allow list entry collapses too.
    let provision_303 = &diff.hosts_to_provision[0];
    assert_eq!(provision_303.host_id, 303);
    assert_eq!(
        provision_303.target_groups,
        vec![
            "alpha".to_owned(),
            "env-production".to_owned(),
            "managed".to_owned()
        ]
    );
    assert_eq!(diff.missing_peerings[0].allowed_cidrs.len(), 1);
}

#[test]
fn the_declared_address_precedence_is_the_one_order_that_matters() {
    let declared = |first: &str, second: &str| {
        Snapshot::new(
            vec![Host {
                preferred_addresses: vec![first.to_owned(), second.to_owned()],
                ..host(1, "a.internal", "P1", &[])
            }],
            Vec::new(),
            Vec::new(),
        )
    };
    let declared_config = config(&[], &[]);
    let first = plan(&declared_config, &declared("10.200.0.50", "10.200.0.60")).expect("a plan");
    let second = plan(&declared_config, &declared("10.200.0.60", "10.200.0.50")).expect("a plan");
    assert_eq!(first.hosts_to_provision[0].assigned_address, "10.200.0.50");
    assert_eq!(second.hosts_to_provision[0].assigned_address, "10.200.0.60");
    assert_ne!(
        first, second,
        "the precedence list is the caller's order and is not normalised away"
    );
}
