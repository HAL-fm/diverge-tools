//! Every way a plan can be refused, and the code a consumer routes on.
//!
//! These are the port's deliberate divergences: each names something the reference completed with a
//! value of its own choosing, and asserts that this crate refuses instead. The reference's own side
//! of each divergence is pinned in `vectors.rs`, so the pair reads as a decision.

use fleet_mesh_plan::{DeprovisionPolicy, Host, Node, PlanConfig, Refusal, Snapshot, Subnet, plan};

fn subnet() -> Subnet {
    Subnet::new("10.200.0.0/20", 10).expect("a usable pool")
}

fn config() -> PlanConfig {
    PlanConfig::new(
        subnet(),
        "env-production",
        "managed",
        DeprovisionPolicy::LogOnly,
        "mesh-finance-prod",
    )
}

fn code_of(refusal: &Refusal) -> &'static str {
    refusal.code()
}

/// Assert that planning an empty observation with this declaration is refused with this code.
fn refuses(declared: &PlanConfig, code: &str) {
    match plan(declared, &Snapshot::empty()) {
        Err(refusal) => assert_eq!(
            code_of(&refusal),
            code,
            "refused with {refusal} instead of {code}"
        ),
        Ok(diff) => panic!("expected {code}, got a plan of {} changes", diff.summary()),
    }
}

#[test]
fn an_absent_policy_is_refused_rather_than_assumed() {
    match DeprovisionPolicy::from_name("") {
        Err(refusal) => {
            assert_eq!(code_of(&refusal), "missing_deprovision_policy");
            assert_eq!(refusal, Refusal::MissingDeprovisionPolicy);
            assert!(refusal.to_string().contains("no default policy"));
        }
        Ok(policy) => panic!("an empty policy name became {policy}"),
    }
    assert_eq!(
        DeprovisionPolicy::from_name("   ").map_err(|refusal| refusal.code()),
        Err("missing_deprovision_policy"),
        "whitespace is not a policy either"
    );
}

#[test]
fn an_unreadable_policy_is_refused_rather_than_downgraded() {
    for text in ["DESTROY", "LOGONLY", "QUARANTINED", "revoke"] {
        match DeprovisionPolicy::from_name(text) {
            Err(refusal) => {
                assert_eq!(code_of(&refusal), "unknown_deprovision_policy");
                assert_eq!(
                    refusal,
                    Refusal::UnknownDeprovisionPolicy {
                        value: text.to_owned()
                    }
                );
            }
            Ok(policy) => panic!("{text} became {policy}"),
        }
    }
}

#[test]
fn policy_names_are_read_without_case_and_without_padding() {
    assert_eq!(
        DeprovisionPolicy::from_name(" quarantine ").expect("a policy"),
        DeprovisionPolicy::Quarantine
    );
    assert_eq!(
        DeprovisionPolicy::from_name("log_only").expect("a policy"),
        DeprovisionPolicy::LogOnly
    );
    assert_eq!(
        DeprovisionPolicy::from_name("Revoke_And_Delete\n").expect("a policy"),
        DeprovisionPolicy::RevokeAndDelete
    );
    for policy in [
        DeprovisionPolicy::LogOnly,
        DeprovisionPolicy::Quarantine,
        DeprovisionPolicy::RevokeAndDelete,
    ] {
        assert_eq!(
            DeprovisionPolicy::from_name(policy.name()).expect("its own name"),
            policy
        );
        assert_eq!(policy.to_string(), policy.name());
    }
}

#[test]
fn an_absent_environment_label_is_refused() {
    refuses(
        &PlanConfig {
            environment_label: String::new(),
            ..config()
        },
        "missing_environment_label",
    );
    refuses(
        &PlanConfig {
            environment_label: "  ".to_owned(),
            ..config()
        },
        "missing_environment_label",
    );
}

#[test]
fn an_absent_managed_group_is_refused() {
    refuses(
        &PlanConfig {
            managed_group: String::new(),
            ..config()
        },
        "missing_managed_group",
    );
}

#[test]
fn an_absent_network_identity_is_refused() {
    refuses(
        &PlanConfig {
            network_id: String::new(),
            ..config()
        },
        "missing_network_id",
    );
}

#[test]
fn an_absent_or_unreadable_pool_is_refused() {
    for text in [
        "",
        "  ",
        "10.200.0.0",
        "10.200.0.0/33",
        "10.200.0/20",
        "010.200.0.0/20",
    ] {
        match Subnet::new(text, 10) {
            Err(refusal) => {
                assert_eq!(code_of(&refusal), "invalid_subnet", "{text:?}");
                assert!(matches!(refusal, Refusal::InvalidSubnet { .. }));
            }
            Ok(pool) => panic!("{text:?} became pool {pool}"),
        }
    }
}

#[test]
fn a_pool_with_no_assignable_address_is_refused() {
    for text in ["10.0.0.0/31", "10.0.0.7/32"] {
        match Subnet::new(text, 0) {
            Err(refusal) => {
                assert_eq!(code_of(&refusal), "invalid_subnet");
                assert_eq!(
                    refusal,
                    Refusal::InvalidSubnet {
                        cidr: text.to_owned(),
                        problem: "it has no assignable host address",
                    }
                );
            }
            Ok(pool) => panic!("{text} became pool {pool}"),
        }
    }
}

#[test]
fn a_peer_target_that_is_the_network_itself_is_refused() {
    refuses(
        &config().with_peer_routes(["mesh-finance-prod"], ["10.200.0.0/16"], true),
        "self_peering",
    );
}

#[test]
fn peer_targets_without_an_allow_list_are_refused() {
    refuses(
        &config().with_peer_routes(["mesh-shared-01"], Vec::<&str>::new(), true),
        "missing_peer_cidrs",
    );
    match plan(
        &config().with_peer_routes(
            ["mesh-shared-01", "mesh-shared-02"],
            Vec::<&str>::new(),
            true,
        ),
        &Snapshot::empty(),
    ) {
        Err(refusal) => {
            assert_eq!(refusal.code(), "missing_peer_cidrs");
            assert_eq!(refusal, Refusal::MissingPeerCidrs { declared_peers: 2 });
        }
        Ok(diff) => panic!("expected a refusal, got {} changes", diff.summary()),
    }
}

#[test]
fn declared_values_that_are_present_but_empty_are_refused() {
    refuses(
        &config().with_peer_routes(["  "], ["10.200.0.0/16"], true),
        "empty_declared_value",
    );
    refuses(
        &config().with_peer_routes(["mesh-b"], ["  "], true),
        "empty_declared_value",
    );
    refuses(&config().with_exempt_groups([""]), "empty_declared_value");
    refuses(&config().with_node_role("  "), "empty_declared_value");
}

#[test]
fn two_observations_claiming_one_serial_are_refused() {
    let observed = Snapshot::new(
        Vec::new(),
        vec![
            Node {
                serial: Some("SAME".to_owned()),
                ..Node::new("node-b", "b.internal")
            },
            Node {
                serial: Some("SAME".to_owned()),
                ..Node::new("node-a", "a.internal")
            },
        ],
        Vec::new(),
    );
    match plan(&config(), &observed) {
        Err(refusal) => {
            assert_eq!(refusal.code(), "ambiguous_observation");
            assert_eq!(
                refusal,
                Refusal::AmbiguousObservation {
                    key: "node.serial",
                    value: "SAME".to_owned(),
                    candidates: vec!["node-a".to_owned(), "node-b".to_owned()],
                },
                "the candidates are named in identity order, not observation order"
            );
        }
        Ok(diff) => panic!("expected a refusal, got {} changes", diff.summary()),
    }
}

#[test]
fn two_observations_claiming_one_identity_are_refused() {
    let observed = Snapshot::new(
        Vec::new(),
        vec![
            Node {
                fleet_host_id: Some(7),
                ..Node::new("node-b", "b.internal")
            },
            Node {
                fleet_host_id: Some(7),
                ..Node::new("node-a", "a.internal")
            },
        ],
        Vec::new(),
    );
    match plan(&config(), &observed) {
        Err(refusal) => {
            assert_eq!(refusal.code(), "ambiguous_observation");
            assert_eq!(
                refusal,
                Refusal::AmbiguousObservation {
                    key: "node.fleet_host_id",
                    value: "7".to_owned(),
                    candidates: vec!["node-a".to_owned(), "node-b".to_owned()],
                }
            );
        }
        Ok(diff) => panic!("expected a refusal, got {} changes", diff.summary()),
    }
}

#[test]
fn two_hosts_claiming_one_identity_are_refused() {
    let observed = Snapshot::new(
        vec![
            Host::new(5, "b.internal", "B1"),
            Host::new(5, "a.internal", "A1"),
        ],
        Vec::new(),
        Vec::new(),
    );
    match plan(&config(), &observed) {
        Err(refusal) => {
            assert_eq!(refusal.code(), "ambiguous_observation");
            assert_eq!(
                refusal,
                Refusal::AmbiguousObservation {
                    key: "host.id",
                    value: "5".to_owned(),
                    candidates: vec!["a.internal".to_owned(), "b.internal".to_owned()],
                }
            );
        }
        Ok(diff) => panic!("expected a refusal, got {} changes", diff.summary()),
    }
}

#[test]
fn a_configuration_built_without_the_constructor_is_still_checked() {
    let bypassed = PlanConfig {
        environment_label: String::new(),
        peer_targets: vec!["mesh-b".to_owned()],
        peer_cidrs: Vec::new(),
        ..config()
    };
    assert_eq!(
        bypassed.validate().map_err(|refusal| refusal.code()),
        Err("missing_environment_label"),
        "validation reads the declaration, not how it was built"
    );
    refuses(&bypassed, "missing_environment_label");
}

/// Two observed nodes sharing an identity are refused, because one of them would silently vanish.
///
/// The observed nodes are indexed by identity, so a second node with the same identity overwrote the
/// first in that index. The first node then matched no host, fell out as unmanaged, and an unmanaged
/// node is exactly what a deprovision policy acts on - so a duplicate identity could plan the removal
/// of a node that is still there.
#[test]
fn two_observations_sharing_a_node_identity_are_refused() {
    let observed = Snapshot::new(
        Vec::new(),
        vec![
            Node::new("node-a", "b.internal"),
            Node::new("node-a", "a.internal"),
        ],
        Vec::new(),
    );
    match plan(&config(), &observed) {
        Err(refusal) => {
            assert_eq!(refusal.code(), "ambiguous_observation");
            assert_eq!(
                refusal,
                Refusal::AmbiguousObservation {
                    key: "node.id",
                    value: "node-a".to_owned(),
                    candidates: vec!["a.internal".to_owned(), "b.internal".to_owned()],
                },
                "the candidates are named in name order, not observation order"
            );
        }
        Ok(diff) => panic!("expected a refusal, got {} changes", diff.summary()),
    }
}

#[test]
fn the_duplicate_node_identity_refusal_does_not_depend_on_observation_order() {
    let forward = Snapshot::new(
        Vec::new(),
        vec![
            Node::new("node-a", "b.internal"),
            Node::new("node-a", "a.internal"),
        ],
        Vec::new(),
    );
    let reversed = Snapshot::new(
        Vec::new(),
        vec![
            Node::new("node-a", "a.internal"),
            Node::new("node-a", "b.internal"),
        ],
        Vec::new(),
    );
    let first = plan(&config(), &forward).err();
    let second = plan(&config(), &reversed).err();
    assert!(
        first.is_some(),
        "a duplicate node identity is refused, not planned"
    );
    assert_eq!(
        first, second,
        "the same snapshot in the other order refuses identically"
    );
}
