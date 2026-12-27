//! Every refusal, its code, and what produces it.
//!
//! A refusal is a value a caller routes on, so the code is part of the contract: it is asserted here
//! literally, one test per variant, and the table at the end fails if two variants ever share a code or
//! a variant is added without a code.

use std::collections::BTreeSet;

use publication_sanitize::{
    AllowList, Forbidden, Pattern, Refusal, Rule, RuleSet, StandIn, Tree, TreePath, stage, verify,
};

fn tree(files: [(&str, &str); 1]) -> Tree {
    Tree::from_files(files).expect("a fixture tree")
}

fn one_rule() -> Vec<Rule> {
    vec![Rule::new("hostname", "word:secret-alpha", "text:primary-node").expect("a rule")]
}

fn one_forbidden() -> Vec<Forbidden> {
    vec![Forbidden::new("hostname", "word:secret-alpha", "survived").expect("a pattern")]
}

fn code<T>(result: Result<T, Refusal>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(refusal) => refusal.code(),
    }
}

#[test]
fn a_path_that_is_not_a_path_is_refused() {
    for text in [
        "",
        "/etc/passwd",
        "../escape",
        "docs/../../escape",
        "docs//double",
        "docs/",
        "docs\\win",
        "docs/./here",
        "caf\u{e9}",
    ] {
        let refused = TreePath::parse(text).expect_err("this is not a tree path");
        assert_eq!(refused.code(), "bad_path", "{text:?}");
        assert!(matches!(refused, Refusal::BadPath { .. }));
    }
    // The shapes that are paths.
    for text in ["README.md", "docs/adr/001.md", "a", "docs/file..name"] {
        assert!(TreePath::parse(text).is_ok(), "{text:?} is a path");
    }
}

#[test]
fn an_unknown_pattern_kind_is_refused() {
    for spec in ["regex:\\bfoo\\b", "nokind", "", "Token:abc", "address"] {
        let refused = Pattern::parse(spec).expect_err("this is not a pattern kind");
        assert_eq!(refused.code(), "unknown_pattern", "{spec:?}");
    }
}

#[test]
fn a_pattern_of_a_known_kind_that_does_not_parse_is_refused() {
    for spec in [
        "word:",
        "word:a b",
        "prefixed:",
        "prefixed:abc",
        "address:",
        "address:1.2.3.4",
        "address:999",
        "address:010",
        "subdomain:localhost",
        "subdomain:-a.example",
        "subdomain:a..example",
    ] {
        assert_eq!(code(Pattern::parse(spec)), "bad_pattern", "{spec:?}");
    }
}

#[test]
fn a_stand_in_that_cannot_be_read_is_refused() {
    for spec in [
        "",
        "text:",
        "text:a\\1",
        "template:",
        "template:a\\0",
        "template:a\\",
        "bogus:x",
    ] {
        assert_eq!(code(StandIn::parse(spec)), "bad_stand_in", "{spec:?}");
    }
}

#[test]
fn a_stand_in_that_names_a_group_the_pattern_does_not_capture_is_refused() {
    let refused =
        Rule::new("hostname", "word:abc", "template:\\1").expect_err("a word captures none");
    assert_eq!(refused.code(), "unbound_group");
    assert!(matches!(
        refused,
        Refusal::UnboundGroup {
            group: 1,
            captures: 0
        }
    ));

    let wide =
        Rule::new("address", "address:1.2", "template:\\3").expect_err("two octets, two groups");
    assert!(matches!(
        wide,
        Refusal::UnboundGroup {
            group: 3,
            captures: 2
        }
    ));
    // Two groups is what `address:1.2` captures, so a template that stops at two is fine.
    assert!(Rule::new("address", "address:1.2", "template:\\1.\\2").is_ok());
}

#[test]
fn a_kind_that_is_not_a_label_is_refused() {
    for kind in ["", "Host Name", "hostname:x", "HOSTNAME"] {
        let refused = Rule::new(kind, "word:abc", "text:x").expect_err("this is not a kind");
        assert_eq!(refused.code(), "bad_kind", "{kind:?}");
    }
}

#[test]
fn a_forbidden_pattern_with_no_stand_in_is_refused() {
    let rules = vec![Rule::new("address", "address:10.30.40", "text:192.0.2.1").expect("a rule")];
    let forbidden = vec![Forbidden::new("address", "address:10", "too wide").expect("a pattern")];
    let refused = RuleSet::new(rules, forbidden).expect_err("nothing covers address:10");
    assert_eq!(refused.code(), "forbidden_without_stand_in");

    // A rewrite rule that covers it is a stand-in, and the set is accepted.
    let rules = vec![Rule::new("address", "address:10", "template:192.0.2.\\3").expect("a rule")];
    let forbidden = vec![Forbidden::new("address", "address:10.30", "narrow").expect("a pattern")];
    assert!(RuleSet::new(rules, forbidden).is_ok());
}

#[test]
fn a_rule_set_with_nothing_to_look_for_is_refused() {
    let refused = RuleSet::new(one_rule(), Vec::new()).expect_err("nothing to verify against");
    assert_eq!(refused.code(), "no_forbidden_patterns");
}

#[test]
fn an_empty_allow_list_is_refused() {
    let refused = stage(&tree([("a.md", "a\n")]), &AllowList::new()).expect_err("nothing is named");
    assert_eq!(refused.code(), "empty_allow_list");
}

#[test]
fn an_allow_list_that_produces_nothing_is_refused() {
    let allow = AllowList::new()
        .include("a.md")
        .expect("a path")
        .exclude("a.md")
        .expect("a path");
    let refused = stage(&tree([("a.md", "a\n")]), &allow).expect_err("the exclusion won");
    assert_eq!(refused.code(), "empty_publication");
}

#[test]
fn an_entry_that_names_nothing_is_refused() {
    let allow = AllowList::new()
        .include("a.md")
        .expect("a path")
        .include("absent.md")
        .expect("a path");
    let refused = stage(&tree([("a.md", "a\n")]), &allow).expect_err("absent.md is not there");
    assert_eq!(refused.code(), "missing_input");

    // A replacement whose source is not there is the same refusal, and it is reported in path order.
    let allow = AllowList::new()
        .include("a.md")
        .expect("a path")
        .replace("a.md", "ghost.md")
        .expect("a path");
    assert_eq!(
        code(stage(&tree([("a.md", "a\n")]), &allow)),
        "missing_input"
    );
}

#[test]
fn two_producers_on_one_path_are_refused() {
    let allow = AllowList::new()
        .include("a.md")
        .expect("a path")
        .replace("a.md", "a.md")
        .expect("a path");
    let refused = stage(&tree([("a.md", "a\n")]), &allow).expect_err("listed and replaced");
    assert_eq!(refused.code(), "duplicate_target");

    let allow = AllowList::new()
        .include("a.md")
        .expect("a path")
        .replace("b.md", "a.md")
        .expect("a path")
        .replace("b.md", "a.md")
        .expect("a path");
    assert_eq!(
        code(stage(&tree([("a.md", "a\n")]), &allow)),
        "duplicate_target"
    );
}

#[test]
fn a_replacement_writing_to_an_excluded_path_is_refused() {
    let allow = AllowList::new()
        .include("a.md")
        .expect("a path")
        .exclude("a.md")
        .expect("a path")
        .replace("a.md", "a.md")
        .expect("a path");
    let refused = stage(&tree([("a.md", "a\n")]), &allow).expect_err("excluded and replaced");
    assert_eq!(refused.code(), "excluded_target");
}

#[test]
fn there_being_nothing_to_stage_or_verify_is_refused() {
    let allow = AllowList::new().include("a.md").expect("a path");
    assert_eq!(code(stage(&Tree::new(), &allow)), "empty_tree");

    let rules = RuleSet::new(one_rule(), one_forbidden()).expect("a valid rule set");
    assert_eq!(code(verify(&Tree::new(), &rules)), "empty_tree");
}

#[test]
fn a_version_this_crate_does_not_implement_is_refused() {
    assert_eq!(
        code(RuleSet::versioned(2, one_rule(), one_forbidden())),
        "unsupported_version"
    );
    assert_eq!(
        code(AllowList::new().with_version(2)),
        "unsupported_version"
    );
}

#[test]
fn every_refusal_blocks_the_run_and_carries_its_own_code() {
    let refusals = [
        Refusal::BadPath {
            path: String::new(),
            problem: "a path cannot be empty",
        },
        Refusal::UnsupportedVersion {
            document: "rule set",
            version: 2,
        },
        Refusal::UnknownPattern {
            spec: "regex:a".to_owned(),
        },
        Refusal::BadPattern {
            spec: "word:".to_owned(),
            problem: "a word pattern needs a token",
        },
        Refusal::BadStandIn {
            spec: "text:".to_owned(),
            problem: "empty",
        },
        Refusal::UnboundGroup {
            group: 1,
            captures: 0,
        },
        Refusal::BadKind {
            kind: String::new(),
            problem: "empty",
        },
        Refusal::ForbiddenWithoutStandIn {
            kind: "address".to_owned(),
            pattern: "address:10".to_owned(),
        },
        Refusal::NoForbiddenPatterns,
        Refusal::EmptyAllowList,
        Refusal::EmptyPublication,
        Refusal::MissingInput {
            path: "a.md".to_owned(),
        },
        Refusal::DuplicateTarget {
            path: "a.md".to_owned(),
        },
        Refusal::ExcludedTarget {
            path: "a.md".to_owned(),
        },
        Refusal::EmptyTree { purpose: "stage" },
    ];
    let codes: BTreeSet<&str> = refusals.iter().map(Refusal::code).collect();
    assert_eq!(
        codes.len(),
        15,
        "a variant was added without a code of its own"
    );
    assert_eq!(codes.len(), refusals.len());
    for refusal in &refusals {
        assert!(refusal.is_blocking());
        assert!(!refusal.to_string().is_empty());
        assert!(refusal.to_string().is_ascii(), "{}", refusal);
    }
}
