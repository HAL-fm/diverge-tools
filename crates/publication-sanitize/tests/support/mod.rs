//! The inert fixture and the reference's recorded answers, for every test in this crate.
//!
//! `tests/vectors/reference.json` carries the fixture (tree, allow-list, rules) and, per case, what the
//! reference sanitizer did with it. The fixture is invented for this crate: no path, pattern, stand-in
//! or address in it came out of the rule set this crate exists to enforce. Each binary that includes
//! this module uses part of it, so the whole thing is allowed to be unused in any one of them.
#![allow(dead_code)]

use std::collections::BTreeMap;

use publication_sanitize::{AllowList, Forbidden, Publication, Rule, RuleSet, Tree, TreePath};

pub fn vectors() -> serde_json::Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/reference.json");
    let text = std::fs::read_to_string(path).expect("the reference vectors");
    serde_json::from_str(&text).expect("the vector file is json")
}

pub fn case<'a>(vectors: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    vectors["cases"]
        .as_array()
        .expect("a case list")
        .iter()
        .find(|entry| entry["case"].as_str() == Some(name))
        .unwrap_or_else(|| panic!("the vector file has no case {name:?}"))
}

pub fn number(value: &serde_json::Value) -> usize {
    usize::try_from(value.as_u64().expect("a count")).expect("a count that fits")
}

pub fn text(value: &serde_json::Value) -> String {
    value.as_str().expect("a string").to_owned()
}

pub fn strings(value: &serde_json::Value) -> Vec<String> {
    value.as_array().expect("a list").iter().map(text).collect()
}

pub fn tree_of(value: &serde_json::Value) -> Tree {
    let mut tree = Tree::new();
    for (path, body) in value.as_object().expect("a file map") {
        tree.insert_file(path, body.as_str().expect("a body"))
            .expect("a fixture path");
    }
    tree
}

pub fn rewrites_of(value: &serde_json::Value) -> Vec<Rule> {
    value["rewrites"]
        .as_array()
        .expect("a rewrite list")
        .iter()
        .map(|entry| {
            Rule::new(
                entry["kind"].as_str().expect("a kind"),
                entry["pattern"].as_str().expect("a pattern"),
                entry["stand_in"].as_str().expect("a stand-in"),
            )
            .expect("a fixture rule")
        })
        .collect()
}

pub fn forbidden_of(value: &serde_json::Value) -> Vec<Forbidden> {
    value["forbidden"]
        .as_array()
        .expect("a forbidden list")
        .iter()
        .map(|entry| {
            Forbidden::new(
                entry["kind"].as_str().expect("a kind"),
                entry["pattern"].as_str().expect("a pattern"),
                entry["why"].as_str().expect("a reason"),
            )
            .expect("a fixture forbidden pattern")
        })
        .collect()
}

pub fn rules_of(vectors: &serde_json::Value) -> RuleSet {
    let rules = &vectors["rules"];
    RuleSet::new(rewrites_of(rules), forbidden_of(rules)).expect("the fixture rule set is valid")
}

pub fn allow_of(vectors: &serde_json::Value) -> AllowList {
    let value = &vectors["allow_list"];
    let mut allow = AllowList::new();
    for entry in value["include"].as_array().expect("an include list") {
        allow = allow
            .include(entry.as_str().expect("a path"))
            .expect("a fixture path");
    }
    for entry in value["exclude"].as_array().expect("an exclude list") {
        allow = allow
            .exclude(entry.as_str().expect("a path"))
            .expect("a fixture path");
    }
    for (target, source) in value["replace"].as_object().expect("a replacement map") {
        allow = allow
            .replace(target, source.as_str().expect("a path"))
            .expect("a fixture path");
    }
    allow
}

pub fn publication_of(vectors: &serde_json::Value) -> Publication {
    Publication::new(allow_of(vectors), rules_of(vectors))
        .expect("the fixture publication is valid")
}

/// The reference reports a rule's substitution count under `kind:regex`; this crate reports it under
/// `kind:pattern`, where the pattern is the typed spec. The vector file carries both, so the counts can
/// be compared without either implementation being asked to speak the other's language.
pub fn expected_by_rule(
    vectors: &serde_json::Value,
    recorded: &serde_json::Value,
) -> BTreeMap<String, usize> {
    let counts = recorded.as_object().expect("a count map");
    let mut expected = BTreeMap::new();
    for entry in vectors["rules"]["rewrites"]
        .as_array()
        .expect("a rewrite list")
    {
        let kind = entry["kind"].as_str().expect("a kind");
        let regex = entry["regex"].as_str().expect("a regex");
        let spec = entry["pattern"].as_str().expect("a pattern");
        if let Some(count) = counts.get(&format!("{kind}:{regex}")) {
            expected.insert(format!("{kind}:{spec}"), number(count));
        }
    }
    expected
}

/// A path from the fixture, parsed.
pub fn path(text: &str) -> TreePath {
    TreePath::parse(text).expect("a fixture path")
}
