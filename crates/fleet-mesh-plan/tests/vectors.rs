//! The port against the reference's own answers.
//!
//! `tests/vectors/reference.json` is a fixed table of observations run through the private
//! reference implementation at a pinned revision, by a fixture script that lives outside this
//! repository. For each case the file records the observation, the configuration the port is given
//! in place of that implementation's ambient context, the answer the **reference** gave, and the
//! answer the **port** must give: `same` where it has to reproduce the reference field for field,
//! `refusal:<code>` where it deliberately refuses something the reference let through.
//!
//! A divergence case also asserts the reference's side of it, so the divergence is on the record
//! rather than described in a comment: the port never "passes" by having quietly changed the
//! expectation. Action lists and group lists in the file are sorted, because the reference emitted
//! them in input order and in set-iteration order respectively - the determinism divergence this
//! crate exists to remove.
//!
//! Regenerate by running the fixture script against the reference and replacing this file. The
//! assertion below on `case_count` is deliberate: a regenerated table that loses a case is a test
//! failure rather than a smaller test.

use fleet_mesh_plan::{
    DeprovisionPolicy, Host, Node, PeerAttachment, PlanConfig, Snapshot, Subnet, plan,
};
use serde_json::{Value, json};

/// Cases the port must reproduce exactly.
const AGREEMENTS: usize = 13;
/// Cases the port must refuse where the reference planned or raised.
const DIVERGENCES: usize = 9;

fn document() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/reference.json");
    let text = std::fs::read_to_string(path).expect("the reference vectors to be readable");
    serde_json::from_str(&text).expect("the reference vectors to be valid json")
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn snapshot(input: &Value) -> Snapshot {
    let hosts = input["hosts"]
        .as_array()
        .map(|raw| {
            raw.iter()
                .map(|host| Host {
                    id: host["id"].as_u64().expect("a host identity"),
                    hostname: text(host, "hostname"),
                    serial: text(host, "serial"),
                    labels: strings(host, "labels"),
                    preferred_addresses: strings(host, "preferred"),
                })
                .collect()
        })
        .unwrap_or_default();
    let nodes = input["nodes"]
        .as_array()
        .map(|raw| {
            raw.iter()
                .map(|node| Node {
                    id: text(node, "id"),
                    name: text(node, "name"),
                    address: text(node, "ip"),
                    groups: strings(node, "groups"),
                    is_lighthouse: node["lighthouse"].as_bool().unwrap_or(false),
                    fleet_host_id: node["fleet_host_id"].as_u64(),
                    serial: node
                        .get("serial")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                })
                .collect()
        })
        .unwrap_or_default();
    let peerings = input["peerings"]
        .as_array()
        .map(|raw| {
            raw.iter()
                .filter_map(Value::as_str)
                .map(PeerAttachment::new)
                .collect()
        })
        .unwrap_or_default();
    Snapshot::new(hosts, nodes, peerings)
}

/// The configuration the port is given for a case, in place of ambient context.
fn configuration(declared: &Value) -> Result<PlanConfig, String> {
    let subnet = Subnet::new(
        &text(declared, "subnet_cidr"),
        declared["reserved_hosts"].as_u64().unwrap_or(0) as u32,
    )
    .map_err(|refusal| refusal.code().to_owned())?;
    let policy = DeprovisionPolicy::from_name(&text(declared, "policy"))
        .map_err(|refusal| refusal.code().to_owned())?;
    Ok(PlanConfig::new(
        subnet,
        text(declared, "environment_label"),
        text(declared, "managed_group"),
        policy,
        text(declared, "network_id"),
    )
    .with_exempt_groups(strings(declared, "exempt_groups"))
    .with_peer_routes(
        strings(declared, "peer_targets"),
        strings(declared, "peer_cidrs"),
        true,
    ))
}

/// The port's answer, in the shape the vectors record the reference's answer in.
fn outcome(input: &Value, declared: &Value) -> Result<Value, String> {
    let config = configuration(declared)?;
    let diff = plan(&config, &snapshot(input)).map_err(|refusal| refusal.code().to_owned())?;
    let summary = diff.summary();
    Ok(json!({
        "provision": diff
            .hosts_to_provision
            .iter()
            .map(|action| json!({
                "host_id": action.host_id,
                "hostname": action.hostname,
                "assigned_ip": action.assigned_address,
                "groups": action.target_groups,
            }))
            .collect::<Vec<_>>(),
        "update": diff
            .nodes_to_update
            .iter()
            .map(|action| json!({
                "node_id": action.node_id,
                "fleet_host_id": action.host_id,
                "target_name": action.target_name,
                "groups": action.target_groups,
            }))
            .collect::<Vec<_>>(),
        "unmanaged": diff
            .unmanaged_nodes
            .iter()
            .map(|node| node.node_id.clone())
            .collect::<Vec<_>>(),
        "deprovision": diff
            .nodes_to_deprovision
            .iter()
            .map(|action| json!({
                "node_id": action.node_id,
                "policy": action.policy.name(),
            }))
            .collect::<Vec<_>>(),
        "peerings": diff
            .missing_peerings
            .iter()
            .map(|action| json!({
                "source": action.source_network_id,
                "peer": action.peer_network_id,
                "cidrs": action.allowed_cidrs,
                "bidirectional": action.bidirectional,
            }))
            .collect::<Vec<_>>(),
        "counts": {
            "hosts_to_provision_count": summary.hosts_to_provision,
            "nodes_to_update_count": summary.nodes_to_update,
            "unmanaged_nodes_count": summary.unmanaged_nodes,
            "nodes_to_deprovision_count": summary.nodes_to_deprovision,
            "missing_peerings_count": summary.missing_peerings,
            "total_changes": summary.total_changes(),
        },
    }))
}

/// The reference's side of a divergence: what it did where the port refuses.
///
/// Asserting this is the point of the file. If a regenerated table records a different reference
/// answer, one of these fires instead of the port silently agreeing with a changed oracle.
fn assert_reference_divergence(case: &str, reference: &Value) {
    match case {
        "absent_deprovision_policy" | "unrecognised_deprovision_policy" => {
            assert_eq!(
                reference["deprovision"][0]["policy"],
                json!("LOG_ONLY"),
                "{case}: the reference downgraded the policy to log-only"
            );
        }
        "absent_environment" => {
            let groups = reference["provision"][0]["groups"]
                .as_array()
                .expect("the reference planned a provision");
            assert!(
                groups.iter().any(|group| group == "env-prod"),
                "{case}: the reference assumed an environment and labelled for it"
            );
        }
        "absent_subnet_pool" => assert_eq!(
            reference["provision"][0]["assigned_ip"],
            json!("10.200.0.11"),
            "{case}: the reference allocated from a pool built into the tool"
        ),
        "ambiguous_serial" => assert_eq!(
            reference["unmanaged"],
            json!(["node-first"]),
            "{case}: the reference kept the last claimant and orphaned the first"
        ),
        "declared_address_conflict"
        | "declared_address_outside_pool"
        | "declared_address_in_reserved_head"
        | "pool_exhausted" => assert!(
            reference.get("raised").is_some(),
            "{case}: the reference refused by raising"
        ),
        other => panic!("no reference divergence recorded for case {other:?}"),
    }
}

#[test]
fn every_recorded_case_agrees_or_refuses_as_recorded() {
    let document = document();
    let cases = document["cases"].as_array().expect("a case list");
    assert_eq!(
        document["case_count"].as_u64().expect("a case count"),
        cases.len() as u64,
        "the recorded case count is the table's own size"
    );

    let mut agreements = 0usize;
    let mut divergences = 0usize;
    for case in cases {
        let name = text(case, "case");
        let expectation = text(case, "port");
        let reference = &case["reference"];
        assert!(
            reference.is_object(),
            "{name}: the reference's answer is recorded"
        );
        let found = outcome(&case["input"], &case["port_config"]);

        if expectation == "same" {
            agreements += 1;
            assert!(
                reference.get("raised").is_none(),
                "{name}: the reference agrees, so it cannot have raised"
            );
            assert_eq!(
                &found.unwrap_or_else(|refusal| panic!("{name}: the port refused with {refusal}")),
                reference,
                "{name}: the port disagrees with the reference"
            );
        } else {
            divergences += 1;
            let code = expectation
                .strip_prefix("refusal:")
                .unwrap_or_else(|| panic!("{name}: unreadable expectation {expectation:?}"));
            assert_eq!(
                found,
                Err(code.to_owned()),
                "{name}: the port must refuse with {code}"
            );
            assert_reference_divergence(&name, reference);
        }
    }

    assert_eq!(agreements, AGREEMENTS, "agreement cases in the table");
    assert_eq!(divergences, DIVERGENCES, "divergence cases in the table");
}

#[test]
fn every_case_is_named_once() {
    let document = document();
    let cases = document["cases"].as_array().expect("a case list");
    let mut names = cases
        .iter()
        .map(|case| text(case, "case"))
        .collect::<Vec<_>>();
    let total = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), total, "case names are unique");
}
