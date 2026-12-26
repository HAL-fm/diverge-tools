//! The port against the reference's own answers.
//!
//! `tests/vectors/reference.json` is a case table driven through the reference context code by a
//! script kept outside this repository. Each row records what the reference did with one declared
//! value and what this crate is contracted to do with the same value.
//!
//! The test asserts both sides at once:
//!
//! - a row the reference accepted must be accepted here, and the stored value must be the value the
//!   reference stored - so normalisation cannot drift silently;
//! - a row the reference refused must be refused here with the recorded code;
//! - a row where this crate deliberately refuses something the reference accepted must carry its
//!   reason in `diverges`, so a divergence is declared rather than discovered;
//! - a row where the two orders differ must show that they differ, so re-introducing arrival order
//!   fails the row rather than passing quietly.
//!
//! Nothing here loosens: a row the reference refused may never be accepted by this crate.

use std::collections::BTreeSet;

use serde_json::{Value, json};
use tenant_boundary::{Declaration, Refusal, TenantContext};

fn vectors() -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/reference.json");
    let text = std::fs::read_to_string(path).expect("the reference vectors");
    serde_json::from_str(&text).expect("valid json")
}

/// The five values a row declares, owned so a [`Declaration`] can borrow them.
struct Declared {
    realm: String,
    scope: String,
    subdomain: String,
    network: String,
    peers: Vec<String>,
}

fn base_key(field: &str) -> &'static str {
    match field {
        "realm" => "realm",
        "scope" => "mount_point",
        "subdomain" => "fleet_subdomain",
        "network" => "network_id",
        "peers" => "peer_networks",
        other => panic!("unknown field in the vector table: {other}"),
    }
}

fn text(value: &Value) -> String {
    value.as_str().expect("a declared string").to_owned()
}

fn texts(value: &Value) -> Vec<String> {
    value
        .as_array()
        .expect("a declared list")
        .iter()
        .map(text)
        .collect()
}

impl Declared {
    fn from_object(object: &Value) -> Self {
        let read = |key: &str| object.get(key).cloned();
        Self {
            realm: read("realm").map_or_else(String::new, |value| text(&value)),
            scope: read("mount_point").map_or_else(String::new, |value| text(&value)),
            subdomain: read("fleet_subdomain").map_or_else(String::new, |value| text(&value)),
            network: read("network_id").map_or_else(String::new, |value| text(&value)),
            peers: read("peer_networks").map_or_else(Vec::new, |value| texts(&value)),
        }
    }

    fn with(mut self, field: &str, declared: &Value) -> Self {
        match field {
            "realm" => self.realm = text(declared),
            "scope" => self.scope = text(declared),
            "subdomain" => self.subdomain = text(declared),
            "network" => self.network = text(declared),
            "peers" => self.peers = texts(declared),
            other => panic!("unknown field in the vector table: {other}"),
        }
        self
    }

    fn declaration<'a>(&'a self, peers: &'a [&'a str]) -> Declaration<'a> {
        Declaration {
            realm: &self.realm,
            scope: &self.scope,
            subdomain: &self.subdomain,
            network: &self.network,
            peers,
        }
    }
}

fn stored(context: &TenantContext, field: &str) -> Value {
    match field {
        "realm" => json!(context.realm()),
        "scope" => json!(context.scope()),
        "subdomain" => json!(context.subdomain()),
        "network" => json!(context.network()),
        "peers" => Value::Array(
            context
                .peers()
                .names()
                .map(|name| json!(name))
                .collect::<Vec<_>>(),
        ),
        other => panic!("unknown field in the vector table: {other}"),
    }
}

#[test]
fn the_table_is_well_formed() {
    let table = vectors();
    let cases = table["cases"].as_array().expect("a case list");
    assert_eq!(
        cases.len(),
        table["case_count"].as_u64().expect("a count") as usize,
        "case_count disagrees with the table"
    );
    let assertions = table["assertion_cases"].as_array().expect("a case list");
    assert_eq!(
        assertions.len(),
        table["assertion_case_count"].as_u64().expect("a count") as usize,
        "assertion_case_count disagrees with the table"
    );

    let mut seen = BTreeSet::new();
    for case in cases.iter().chain(assertions.iter()) {
        let name = case["case"].as_str().expect("a case name");
        assert!(seen.insert(name.to_owned()), "duplicate case {name}");
    }
}

#[test]
fn every_declaration_case_matches_the_reference_and_the_contract() {
    let table = vectors();
    let base = &table["base"];

    for case in table["cases"].as_array().expect("a case list") {
        let name = case["case"].as_str().expect("a case name");
        let field = case["field"].as_str().expect("a field");
        let declared = Declared::from_object(base).with(field, &case["declared"]);
        let peers: Vec<&str> = declared.peers.iter().map(String::as_str).collect();
        let outcome = TenantContext::validate(&declared.declaration(&peers));

        let reference_accepted = case["reference"]["outcome"].as_str() == Some("accept");
        let diverges = case["diverges"].as_str();
        let order_differs = case["stored_order_differs"].as_bool().unwrap_or(false);

        match case["port"]["outcome"].as_str().expect("an outcome") {
            "accept" => {
                let context = outcome.unwrap_or_else(|refusal| {
                    panic!("{name}: the contract accepts this value, refused: {refusal}")
                });
                assert!(
                    reference_accepted,
                    "{name}: this crate accepts what the reference refused"
                );
                // The only divergence an accepted row can carry is one of order, and it must say so.
                assert_eq!(
                    diverges.is_some(),
                    order_differs,
                    "{name}: a divergence must be recorded exactly when the stored order differs"
                );
                let actual = stored(&context, field);
                let recorded = &case["reference"]["stored"];
                if field == "peers" {
                    let actual: Vec<&str> = context.peers().names().collect();
                    let mut sorted = actual.clone();
                    sorted.sort_unstable();
                    assert_eq!(actual, sorted, "{name}: the peer set is not ordered");

                    let recorded: Vec<&str> = recorded
                        .as_array()
                        .expect("a recorded list")
                        .iter()
                        .map(|value| value.as_str().expect("a recorded peer"))
                        .collect();
                    let mut multiset = recorded.clone();
                    multiset.sort_unstable();
                    assert_eq!(
                        actual, multiset,
                        "{name}: the peer set is not the reference's set"
                    );
                    if order_differs {
                        assert_ne!(
                            actual, recorded,
                            "{name}: this row records a divergence in order and shows none"
                        );
                    } else {
                        assert_eq!(
                            actual, recorded,
                            "{name}: the peer order drifted from the reference's"
                        );
                    }
                } else {
                    assert_eq!(&actual, recorded, "{name}: the stored value drifted");
                }
            }
            "refuse" => {
                let refusal = outcome
                    .err()
                    .unwrap_or_else(|| panic!("{name}: the contract refuses this value, accepted"));
                assert_eq!(
                    refusal.code(),
                    case["port"]["code"].as_str().expect("a code"),
                    "{name}: {refusal}"
                );
                let rendered = refusal.to_string();
                assert!(
                    !rendered.contains('\n') && !rendered.contains('\t'),
                    "{name}: a refusal rendered a control character: {rendered:?}"
                );
                if reference_accepted {
                    assert!(
                        diverges.is_some(),
                        "{name}: this crate refuses what the reference accepted, undeclared"
                    );
                }
                if let Some(reason) = diverges {
                    assert!(!reason.is_empty(), "{name}: an empty divergence reason");
                }
            }
            other => panic!("{name}: unknown expected outcome {other}"),
        }
    }
}

#[test]
fn every_assertion_case_matches_the_reference_and_the_contract() {
    let table = vectors();

    for case in table["assertion_cases"].as_array().expect("a case list") {
        let name = case["case"].as_str().expect("a case name");
        let this = Declared::from_object(&case["this"]);
        let other = Declared::from_object(&case["other"]);
        let this_peers: Vec<&str> = this.peers.iter().map(String::as_str).collect();
        let other_peers: Vec<&str> = other.peers.iter().map(String::as_str).collect();
        let this = TenantContext::validate(&this.declaration(&this_peers))
            .unwrap_or_else(|refusal| panic!("{name}: the receiver was refused: {refusal}"));
        let other = TenantContext::validate(&other.declaration(&other_peers))
            .unwrap_or_else(|refusal| panic!("{name}: the argument was refused: {refusal}"));

        let reference_accepted = case["reference"]["outcome"].as_str() == Some("accept");
        let outcome = this.assert_same_tenant(&other);

        match case["port"]["outcome"].as_str().expect("an outcome") {
            "accept" => {
                assert!(outcome.is_ok(), "{name}: the contract accepts this pair");
                assert!(
                    reference_accepted,
                    "{name}: this crate accepts what the reference refused"
                );
            }
            "refuse" => {
                let refusal = outcome.err().unwrap_or_else(|| {
                    panic!("{name}: the contract refuses this pair, it was accepted")
                });
                assert_eq!(refusal.code(), "cross_tenant", "{name}: {refusal}");
                assert!(
                    !reference_accepted,
                    "{name}: this crate refuses what the reference accepted"
                );
                let reported: Vec<&str> = match &refusal {
                    Refusal::CrossTenant { boundaries, .. } => boundaries
                        .iter()
                        .map(|boundary| boundary.as_str())
                        .collect(),
                    other => panic!("{name}: expected a cross-tenant refusal, got {other:?}"),
                };
                let expected: Vec<&str> = case["port"]["boundaries"]
                    .as_array()
                    .expect("a boundary list")
                    .iter()
                    .map(|value| value.as_str().expect("a boundary name"))
                    .collect();
                assert_eq!(reported, expected, "{name}: the reported boundaries differ");
            }
            other => panic!("{name}: unknown expected outcome {other}"),
        }
    }
}

// A note on the base declaration: the table holds the other four values while one is varied, so a
// refusal can be attributed to the field the row names. `base_key` is what maps the crate's generic
// field names onto the reference's names in that table.
#[test]
fn the_base_declaration_is_the_one_the_reference_was_driven_with() {
    let table = vectors();
    let base = Declared::from_object(&table["base"]);
    let peers: Vec<&str> = base.peers.iter().map(String::as_str).collect();
    let context = TenantContext::validate(&base.declaration(&peers)).expect("the base declaration");
    assert_eq!(context.realm(), base.realm);
    assert_eq!(context.scope(), base.scope);
    assert_eq!(context.subdomain(), base.subdomain);
    assert_eq!(context.network(), base.network);
    for field in ["realm", "scope", "subdomain", "network", "peers"] {
        assert!(!base_key(field).is_empty());
    }
}
