//! The vocabulary the integration tests share.
//!
//! Every name here is generic and this repository's own: four worker lanes, four more that only a
//! wildcard grant admits, one reviewer lane, one lane the store carries that no participant can be
//! entitled to, a role, a grant head and two runtime markers. The crate carries none of them, which
//! is the point - the reference's deployment vocabulary (eight lanes named after models, a reviewer
//! role named after an estate organ, a grant head named after a gateway, markers named after
//! products) reaches the tests as data and nowhere else.
#![allow(dead_code)]

use entitlement_derive::{
    GrantGrammar, Identity, LaneEntry, LaneVocabulary, Policy, Record, Registry,
};

/// The grant head: a namespace and a gateway, spelled by the caller.
pub const HEAD: &str = "inference:urn:example:gateway";

/// The reviewer role.
pub const ROLE: &str = "example:role:reviewer";

/// The four lanes a model scope admits.
pub const WORKER: [&str; 4] = ["lane-a", "lane-b", "lane-c", "lane-d"];

/// Every lane a wildcard grant admits: the worker lanes and four more.
pub const WILDCARD: [&str; 8] = [
    "lane-a", "lane-b", "lane-c", "lane-d", "lane-e", "lane-f", "lane-g", "lane-i",
];

/// The lane the reviewer role admits.
pub const REVIEWER_LANE: &str = "lane-r";

/// The lane a local-prefix alias admits.
pub const LOCAL_LANE: &str = "lane-c";

/// The lane the reviewer-pool alias admits.
pub const PRIMARY_LANE: &str = "lane-a";

/// A lane the registry carries that no participant can be entitled to.
pub const STORE_ONLY_LANE: &str = "lane-h";

/// The alias prefix that admits the local lane.
pub const LOCAL_PREFIX: &str = "local-";

/// The alias that admits the primary lane.
pub const REVIEWER_ALIAS: &str = "review-alias";

/// A list of lane names.
pub fn lanes(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

/// A grant text: the head and a scope, e.g. `/*` or `:model:alias-x`.
pub fn grant(scope: &str) -> String {
    format!("{HEAD}{scope}")
}

/// The policy the vectors were run against.
pub fn policy() -> Policy {
    Policy::new(
        LaneVocabulary::new(
            lanes(&WORKER),
            lanes(&WILDCARD),
            REVIEWER_LANE.to_owned(),
            LOCAL_LANE.to_owned(),
            PRIMARY_LANE.to_owned(),
        )
        .expect("the test vocabulary is valid"),
        ROLE,
        GrantGrammar::new(HEAD, "gateway").expect("the test grammar is valid"),
    )
    .expect("the test policy is valid")
    .with_identity(Identity::after_last(':'))
    .with_runtime_markers(["inference-gateway", "runtime-a"])
    .expect("the test markers are not empty")
    .with_local_alias_prefix(LOCAL_PREFIX)
    .expect("the test prefix is not empty")
    .with_reviewer_alias(REVIEWER_ALIAS)
    .expect("the test alias is not empty")
}

/// The registry the plan vectors were run against.
///
/// One lane holds two participants, one holds a participant no record entitles any more, three are
/// empty, and one - [`STORE_ONLY_LANE`] - holds a participant no rule can reach.
pub fn registry() -> Registry {
    Registry::new([
        LaneEntry::new("lane-a", ["alice", "bob"]).expect("a lane name"),
        LaneEntry::new("lane-b", ["bob"]).expect("a lane name"),
        LaneEntry::new("lane-c", Vec::<&str>::new()).expect("a lane name"),
        LaneEntry::new("lane-d", Vec::<&str>::new()).expect("a lane name"),
        LaneEntry::new("lane-r", Vec::<&str>::new()).expect("a lane name"),
        LaneEntry::new(STORE_ONLY_LANE, ["bob"]).expect("a lane name"),
    ])
    .expect("the test registry is valid")
}

/// The records the plan vectors were run against, in the order the reference reads them.
///
/// alice holds a model scope and then a wildcard grant, bob is retired and holds a wildcard grant,
/// carol consumes inference and holds nothing, dave holds the reviewer role, erin holds a
/// local-prefix alias, and the last record has no identifier at all.
pub fn records() -> Vec<Record> {
    vec![
        Record::new("p:alice").with_grants([grant(":model:alias-x")]),
        Record::new("p:bob")
            .with_status("Retired")
            .with_grants([grant("/*")]),
        Record::new("p:carol").with_runtime("runtime-a (v2)"),
        Record::new("p:dave").with_roles([ROLE]),
        Record::new("p:erin").with_grants([grant(":model:local-2")]),
        Record::new("p:alice").with_grants([grant("/*")]),
        Record::anonymous().with_runtime("inference-gateway"),
    ]
}

/// A plan's changes as (lane, before, after).
pub fn changes(plan: &entitlement_derive::Plan) -> Vec<(String, Vec<String>, Vec<String>)> {
    plan.changes()
        .map(|lane| {
            (
                lane.lane().to_owned(),
                lane.before().to_vec(),
                lane.after().to_vec(),
            )
        })
        .collect()
}

/// A plan's entitlements as (participant, lanes, basis, kind).
pub fn entitlements(plan: &entitlement_derive::Plan) -> Vec<(String, Vec<String>, String, String)> {
    plan.entitlements()
        .iter()
        .map(|held| {
            (
                held.participant().to_owned(),
                held.lanes().to_vec(),
                held.basis().to_string(),
                held.kind().to_owned(),
            )
        })
        .collect()
}

/// A plan's gaps as (participant, kind, basis).
pub fn gaps(plan: &entitlement_derive::Plan) -> Vec<(String, String, String)> {
    plan.gaps()
        .iter()
        .map(|gap| {
            (
                gap.participant().to_owned(),
                gap.kind().to_owned(),
                gap.basis().to_string(),
            )
        })
        .collect()
}
