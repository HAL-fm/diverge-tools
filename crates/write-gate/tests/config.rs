//! Construction refusals: a policy is whole or it does not exist.

use write_gate::{
    BranchPattern, BranchRule, ConfigError, Family, Grant, Policy, PolicyData, Protection, Scope,
};

fn family(name: &str, prefix: &str) -> Family {
    Family::new(name, prefix).expect("a valid family")
}

fn rule(name: &str, patterns: &[&str], writable: &[&str], protection: Protection) -> BranchRule {
    BranchRule::new(name, patterns, writable, protection).expect("a valid branch rule")
}

fn grant(id: &str, principal: &str) -> Grant {
    Grant::new(id, principal, &["record"], &["work"], &["records"]).expect("a valid grant")
}

fn minimal(families: Vec<Family>, branches: Vec<BranchRule>, grants: Vec<Grant>) -> PolicyData {
    PolicyData {
        families,
        branches,
        grants,
        review_token: None,
    }
}

#[test]
fn a_policy_with_no_family_or_no_branch_rule_is_refused() {
    let with_branches = minimal(
        Vec::new(),
        vec![rule("work", &["feature/*"], &["record"], Protection::Open)],
        Vec::new(),
    );
    assert_eq!(
        Policy::new(with_branches).err().map(|e| e.code()),
        Some("empty_policy")
    );

    let with_families = minimal(
        vec![family("record", "acme:record:")],
        Vec::new(),
        Vec::new(),
    );
    assert_eq!(
        Policy::new(with_families).err().map(|e| e.code()),
        Some("empty_policy")
    );
}

#[test]
fn a_duplicate_family_prefix_is_refused() {
    let data = minimal(
        vec![
            family("record", "acme:record:"),
            family("record-again", "acme:record:"),
        ],
        vec![rule("work", &["*"], &["record"], Protection::Open)],
        Vec::new(),
    );
    match Policy::new(data) {
        Err(ConfigError::DuplicateFamily { prefix }) => assert_eq!(prefix, "acme:record:"),
        other => panic!("expected a duplicate-family error, got {other:?}"),
    }
}

#[test]
fn a_duplicate_branch_rule_name_is_refused() {
    let data = minimal(
        vec![family("record", "acme:record:")],
        vec![
            rule("work", &["feature/*"], &["record"], Protection::Open),
            rule("work", &["fix/*"], &["record"], Protection::Open),
        ],
        Vec::new(),
    );
    match Policy::new(data) {
        Err(ConfigError::DuplicateBranchRule { name }) => assert_eq!(name, "work"),
        other => panic!("expected a duplicate-rule error, got {other:?}"),
    }
}

#[test]
fn a_duplicate_grant_id_is_refused() {
    let data = minimal(
        vec![family("record", "acme:record:")],
        vec![rule("work", &["*"], &["record"], Protection::Open)],
        vec![grant("w", "a"), grant("w", "b")],
    );
    match Policy::new(data) {
        Err(ConfigError::DuplicateGrant { id }) => assert_eq!(id, "w"),
        other => panic!("expected a duplicate-grant error, got {other:?}"),
    }
}

#[test]
fn a_rule_naming_an_undeclared_family_is_refused() {
    let data = minimal(
        vec![family("record", "acme:record:")],
        vec![rule("work", &["*"], &["invoice"], Protection::Open)],
        Vec::new(),
    );
    match Policy::new(data) {
        Err(ConfigError::UnknownFamilyReference { owner, family }) => {
            assert_eq!(owner, "work");
            assert_eq!(family, "invoice");
        }
        other => panic!("expected an unknown-family reference, got {other:?}"),
    }
}

#[test]
fn a_grant_naming_an_undeclared_family_is_refused() {
    let data = minimal(
        vec![family("record", "acme:record:")],
        vec![rule("work", &["*"], &["record"], Protection::Open)],
        vec![Grant::new("w", "a", &["invoice"], &["work"], &["records"]).expect("a valid grant")],
    );
    match Policy::new(data) {
        Err(ConfigError::UnknownFamilyReference { owner, family }) => {
            assert_eq!(owner, "w");
            assert_eq!(family, "invoice");
        }
        other => panic!("expected an unknown-family reference, got {other:?}"),
    }
}

#[test]
fn a_grant_naming_an_undeclared_branch_rule_is_refused() {
    let data = minimal(
        vec![family("record", "acme:record:")],
        vec![rule("work", &["*"], &["record"], Protection::Open)],
        vec![Grant::new("w", "a", &["record"], &["landing"], &["records"]).expect("a valid grant")],
    );
    match Policy::new(data) {
        Err(ConfigError::UnknownBranchReference { grant, rule }) => {
            assert_eq!(grant, "w");
            assert_eq!(rule, "landing");
        }
        other => panic!("expected an unknown-branch reference, got {other:?}"),
    }
}

#[test]
fn a_protected_rule_without_a_token_is_refused() {
    // A protection nobody could satisfy is a route that can never be taken, so the policy is not
    // the one its author meant and is refused rather than built.
    let data = minimal(
        vec![family("record", "acme:record:")],
        vec![rule(
            "landing",
            &["trunk"],
            &["record"],
            Protection::Protected,
        )],
        Vec::new(),
    );
    match Policy::new(data) {
        Err(ConfigError::ProtectedWithoutToken { rule }) => assert_eq!(rule, "landing"),
        other => panic!("expected a protected-without-token error, got {other:?}"),
    }
}

#[test]
fn an_empty_or_padded_review_token_is_refused() {
    for token in ["", " ", "\t", " token", "token ", "\ntoken"] {
        let data = PolicyData {
            families: vec![family("record", "acme:record:")],
            branches: vec![rule(
                "landing",
                &["trunk"],
                &["record"],
                Protection::Protected,
            )],
            grants: Vec::new(),
            review_token: Some(token.to_owned()),
        };
        let code = Policy::new(data).err().map(|error| error.code());
        assert!(
            matches!(code, Some("empty_field") | Some("padded_field")),
            "{token:?} must be refused, got {code:?}"
        );
    }
}

#[test]
fn two_rules_that_would_match_the_same_branch_are_refused() {
    // Routing takes the first match. A rule that would never be reached in silence is a rule a
    // reviewer would believe had been applied, so the overlap is a construction error.
    let data = minimal(
        vec![family("record", "acme:record:")],
        vec![
            rule("everything", &["*"], &["record"], Protection::Open),
            rule("landing", &["trunk"], &["record"], Protection::Protected),
        ],
        Vec::new(),
    );
    match Policy::new(data) {
        Err(ConfigError::OverlappingBranchRules {
            first,
            second,
            branch,
        }) => {
            assert_eq!(first, "everything");
            assert_eq!(second, "landing");
            assert_eq!(branch, "trunk");
        }
        other => panic!("expected an overlap error, got {other:?}"),
    }
}

#[test]
fn two_rules_sharing_a_pattern_are_refused() {
    let data = minimal(
        vec![family("record", "acme:record:")],
        vec![
            rule("work", &["feature/*"], &["record"], Protection::Open),
            rule("narrower", &["feature/*"], &["record"], Protection::Open),
        ],
        Vec::new(),
    );
    assert_eq!(
        Policy::new(data).err().map(|error| error.code()),
        Some("overlapping_branch_rules")
    );
}

/// A pattern pair that names a shared branch is refused whichever rule is declared first.
///
/// Routing takes the first match, so a shadowed rule is one a reviewer would believe was applied while
/// it can never be reached. The check compares rules as **sets of branches**, not as written strings:
/// identical patterns are only the easiest case, and `*/*` against `release/*` overlap without either
/// being a literal name of the other. Segment count is part of the comparison, so `*` (any single
/// segment) and `release/*` never name the same branch and are allowed to coexist.
#[test]
fn overlapping_pattern_pairs_are_refused_in_both_declaration_orders() {
    let cases = [
        (
            "trunk",
            Protection::Open,
            "*",
            Protection::Protected,
            "trunk",
        ),
        (
            "*/*",
            Protection::Open,
            "release/*",
            Protection::Protected,
            "release/x",
        ),
        (
            "release/*",
            Protection::Open,
            "*/*",
            Protection::Protected,
            "release/x",
        ),
        (
            "*/x",
            Protection::Open,
            "release/*",
            Protection::Protected,
            "release/x",
        ),
    ];
    for (left, left_protection, right, right_protection, witness) in cases {
        for (first, first_protection, second, second_protection) in [
            (left, left_protection, right, right_protection),
            (right, right_protection, left, left_protection),
        ] {
            let data = PolicyData {
                families: vec![family("record", "acme:record:")],
                branches: vec![
                    rule("first", &[first], &["record"], first_protection),
                    rule("second", &[second], &["record"], second_protection),
                ],
                grants: Vec::new(),
                // A token is supplied so the only thing wrong with this policy is the overlap: a
                // protected rule with no token would be refused for that instead, and the test would
                // pass for the wrong reason.
                review_token: Some("review-token".to_owned()),
            };
            match Policy::new(data) {
                Err(ConfigError::OverlappingBranchRules {
                    first: earlier,
                    second: later,
                    branch,
                }) => {
                    assert_eq!(
                        (earlier.as_str(), later.as_str()),
                        ("first", "second"),
                        "{first} declared before {second}"
                    );
                    assert_eq!(
                        branch, witness,
                        "{first} declared before {second}: the witness is a branch both match"
                    );
                }
                other => panic!(
                    "{first} declared before {second}: expected an overlap error, got {other:?}"
                ),
            }
        }
    }
}

#[test]
fn a_family_needs_a_name_and_a_prefix() {
    for (name, prefix) in [("", "acme:record:"), ("record", ""), (" ", "acme:record:")] {
        assert_eq!(
            Family::new(name, prefix).err().map(|error| error.code()),
            Some("empty_field"),
            "{name:?}/{prefix:?}"
        );
    }
    assert_eq!(
        Family::new(" record", "acme:record:")
            .err()
            .map(|e| e.code()),
        Some("padded_field")
    );
    assert_eq!(
        Family::new("record", "acme: record:")
            .err()
            .map(|e| e.code()),
        Some("invalid_prefix")
    );
}

#[test]
fn a_branch_pattern_outside_the_grammar_is_refused() {
    for pattern in [
        "",
        " ",
        "feature/",
        "/feature",
        "feature//x",
        "feature/../x",
        "feature/.",
        "feat*",
        "feature/*x",
        "feature/**",
        "-feature",
        "feature x",
    ] {
        assert_eq!(
            BranchPattern::parse("work", pattern)
                .err()
                .map(|e| e.code()),
            Some("invalid_pattern"),
            "{pattern:?}"
        );
    }
    assert!(BranchPattern::parse("work", "feature/*").is_ok());
    assert!(BranchPattern::parse("work", "trunk").is_ok());
}

#[test]
fn a_rule_needs_a_pattern_and_a_writable_family() {
    assert_eq!(
        BranchRule::new("work", &[], &["record"], Protection::Open)
            .err()
            .map(|error| error.code()),
        Some("empty_list")
    );
    assert_eq!(
        BranchRule::new("work", &["*"], &[], Protection::Open)
            .err()
            .map(|error| error.code()),
        Some("empty_list")
    );
    assert_eq!(
        BranchRule::new("", &["*"], &["record"], Protection::Open)
            .err()
            .map(|error| error.code()),
        Some("empty_field")
    );
}

#[test]
fn a_repeated_entry_in_one_list_is_refused() {
    assert_eq!(
        BranchRule::new("work", &["*", "*"], &["record"], Protection::Open)
            .err()
            .map(|error| error.code()),
        Some("duplicate_list_entry")
    );
    assert_eq!(
        BranchRule::new("work", &["*"], &["record", "record"], Protection::Open)
            .err()
            .map(|error| error.code()),
        Some("duplicate_list_entry")
    );
    assert_eq!(
        Grant::new("w", "a", &["record", "record"], &["work"], &["records"])
            .err()
            .map(|error| error.code()),
        Some("duplicate_list_entry")
    );
    assert_eq!(
        Grant::new("w", "a", &["record"], &["work", "work"], &["records"])
            .err()
            .map(|error| error.code()),
        Some("duplicate_list_entry")
    );
    assert_eq!(
        Grant::new("w", "a", &["record"], &["work"], &["records", "records/"])
            .err()
            .map(|error| error.code()),
        Some("duplicate_list_entry")
    );
}

#[test]
fn a_grant_needs_a_principal_a_family_a_branch_rule_and_a_scope() {
    assert_eq!(
        Grant::new("w", "", &["record"], &["work"], &["records"])
            .err()
            .map(|error| error.code()),
        Some("empty_field")
    );
    assert_eq!(
        Grant::new("w", "a", &[], &["work"], &["records"])
            .err()
            .map(|error| error.code()),
        Some("empty_list")
    );
    assert_eq!(
        Grant::new("w", "a", &["record"], &[], &["records"])
            .err()
            .map(|error| error.code()),
        Some("empty_list")
    );
    assert_eq!(
        Grant::new("w", "a", &["record"], &["work"], &[])
            .err()
            .map(|error| error.code()),
        Some("empty_list")
    );
}

#[test]
fn a_scope_is_a_subtree_and_not_a_traversing_path() {
    for scope in [
        "",
        " ",
        "..",
        "records/../secrets",
        "records//x",
        "./records",
    ] {
        assert_eq!(
            Scope::parse(scope).err().map(|error| error.code()),
            Some("invalid_name"),
            "{scope:?}"
        );
    }
    let scope = Scope::parse("/records/").expect("a valid scope");
    assert_eq!(scope.source(), "records");
    assert!(scope.covers("records/a/b"));
    assert!(!scope.covers("records2/a"));
}

#[test]
fn every_config_error_carries_a_stable_code_and_a_message() {
    let errors = [
        (ConfigError::EmptyField { what: "x" }, "empty_field"),
        (ConfigError::Padded { what: "x" }, "padded_field"),
        (
            ConfigError::InvalidPrefix {
                prefix: "a b".to_owned(),
            },
            "invalid_prefix",
        ),
        (
            ConfigError::InvalidName {
                what: "path scope",
                value: "..".to_owned(),
            },
            "invalid_name",
        ),
        (
            ConfigError::InvalidPattern {
                rule: "r".to_owned(),
                pattern: "a*b".to_owned(),
            },
            "invalid_pattern",
        ),
        (ConfigError::EmptyList { what: "x" }, "empty_list"),
        (
            ConfigError::DuplicateListEntry {
                what: "x",
                entry: "y".to_owned(),
            },
            "duplicate_list_entry",
        ),
        (
            ConfigError::DuplicateFamily {
                prefix: "p".to_owned(),
            },
            "duplicate_family",
        ),
        (
            ConfigError::DuplicateBranchRule {
                name: "n".to_owned(),
            },
            "duplicate_branch_rule",
        ),
        (
            ConfigError::DuplicateGrant { id: "g".to_owned() },
            "duplicate_grant",
        ),
        (
            ConfigError::OverlappingBranchRules {
                first: "a".to_owned(),
                second: "b".to_owned(),
                branch: "c".to_owned(),
            },
            "overlapping_branch_rules",
        ),
        (
            ConfigError::UnknownFamilyReference {
                owner: "o".to_owned(),
                family: "f".to_owned(),
            },
            "unknown_family_reference",
        ),
        (
            ConfigError::UnknownBranchReference {
                grant: "g".to_owned(),
                rule: "r".to_owned(),
            },
            "unknown_branch_reference",
        ),
        (
            ConfigError::ProtectedWithoutToken {
                rule: "r".to_owned(),
            },
            "protected_without_token",
        ),
        (ConfigError::EmptyPolicy, "empty_policy"),
    ];
    let mut codes = Vec::new();
    for (error, expected) in &errors {
        assert_eq!(error.code(), *expected);
        assert!(!error.to_string().is_empty(), "{expected} has no message");
        assert!(
            !codes.contains(&error.code()),
            "{expected} repeats another error's code"
        );
        codes.push(error.code());
    }
    assert_eq!(codes.len(), 15, "one code per construction error");
}
