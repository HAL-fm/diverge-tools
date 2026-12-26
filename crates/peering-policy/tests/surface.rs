//! The shapes a caller composes: the matrix as data, the request builder, and the verdict.

use peering_policy::{AllowMatrix, Guard, Match, Request, Tier, Verdict, WILDCARD};

#[test]
fn the_matrix_is_data_and_reports_its_own_shape() {
    let mut matrix = AllowMatrix::new();
    assert!(matrix.is_empty());
    matrix
        .insert("realm-alpha", ["net-shared-01", WILDCARD])
        .expect("a valid entry");
    matrix
        .insert("net-alpha-prod", ["net-other-prod", "net-shared-01"])
        .expect("a valid entry");

    assert_eq!(matrix.len(), 2);
    assert!(!matrix.is_empty());
    let keys: Vec<&str> = matrix.entries().map(|(key, _)| key).collect();
    assert_eq!(keys, ["net-alpha-prod", "realm-alpha"]);

    // The union of both keys, sorted and deduplicated, is what a refusal reports.
    assert_eq!(
        matrix.authorized_targets("net-alpha-prod", "realm-alpha"),
        [WILDCARD, "net-other-prod", "net-shared-01"]
    );

    assert_eq!(
        matrix.permits("net-alpha-prod", "realm-other", "net-other-prod"),
        Some(Match::Network)
    );
    assert_eq!(
        matrix.permits("net-elsewhere", "realm-alpha", "net-other-prod"),
        Some(Match::Wildcard)
    );
    assert_eq!(
        matrix.permits("net-alpha-prod", "realm-alpha", "net-shared-01"),
        Some(Match::Both)
    );
    assert_eq!(
        matrix.permits("net-elsewhere", "realm-other", "net-other-prod"),
        None
    );
}

#[test]
fn a_later_entry_for_the_same_key_replaces_the_earlier_one() {
    let mut matrix = AllowMatrix::new();
    matrix.insert("realm-alpha", ["net-shared-01"]).expect("a");
    matrix.insert("realm-alpha", ["net-other-prod"]).expect("b");

    assert_eq!(matrix.len(), 1);
    assert_eq!(
        matrix.permits("net-elsewhere", "realm-alpha", "net-shared-01"),
        None
    );
    assert_eq!(
        matrix.permits("net-elsewhere", "realm-alpha", "net-other-prod"),
        Some(Match::Realm)
    );
}

#[test]
fn a_blank_key_or_target_is_refused_at_insertion() {
    let mut matrix = AllowMatrix::new();
    assert_eq!(
        matrix
            .insert("", ["net-shared-01"])
            .expect_err("blank key")
            .code(),
        "invalid_allow_matrix"
    );
    assert_eq!(
        matrix
            .insert("  ", ["net-shared-01"])
            .expect_err("blank key")
            .code(),
        "invalid_allow_matrix"
    );
    assert_eq!(
        matrix
            .insert("realm-alpha", [""])
            .expect_err("blank target")
            .code(),
        "invalid_allow_matrix"
    );
    // The wildcard is a target, not a refusal.
    matrix
        .insert("realm-alpha", [WILDCARD])
        .expect("a wildcard");
    assert_eq!(matrix.len(), 1);
}

#[test]
fn the_request_builder_carries_the_whole_question() {
    let request = Request::new("net-alpha-prod", "net-shared-01")
        .for_realm("realm-alpha")
        .in_environment("production");
    assert_eq!(request.source(), "net-alpha-prod");
    assert_eq!(request.target(), "net-shared-01");
    assert_eq!(request.realm(), "realm-alpha");
    assert_eq!(request.environment(), Some("production"));
    assert!(!request.cross_tier_allowed());

    let overridden = request.allowing_cross_tier();
    assert!(overridden.cross_tier_allowed());
    assert_eq!(overridden.environment(), Some("production"));

    let bare = Request::new("net-a", "net-b");
    assert_eq!(bare.realm(), "");
    assert_eq!(bare.environment(), None);
}

#[test]
fn an_allowed_verdict_names_the_key_that_admitted_it() {
    let guard = Guard::from_pairs([("realm-alpha", ["net-shared-01"])]).expect("a guard");
    let verdict = guard.check(
        &Request::new("net-alpha-prod", "net-shared-01")
            .for_realm("realm-alpha")
            .in_environment("production"),
    );

    assert_eq!(verdict.code(), "allow");
    assert_eq!(
        verdict.allowance().map(|allowance| allowance.matched()),
        Some(Match::Realm)
    );
    assert!(verdict.refusal().is_none());
    assert_eq!(verdict.to_string(), "allowed, matched by realm key");
    assert_eq!(guard.matrix().len(), 1);
}

#[test]
fn match_and_tier_have_stable_names() {
    assert_eq!(Match::Network.to_string(), "network key");
    assert_eq!(Match::Realm.to_string(), "realm key");
    assert_eq!(Match::Both.to_string(), "both keys");
    assert_eq!(Match::Wildcard.to_string(), "wildcard");

    assert_eq!(Tier::Production.to_string(), "production");
    assert_eq!(Tier::NonProduction.to_string(), "non-production");
    assert_eq!(Tier::Shared.to_string(), "shared");
    assert_eq!(
        Tier::from_network_name("net-dev-sandbox"),
        Some(Tier::NonProduction)
    );
    assert_eq!(
        Tier::from_network_name("net-qa-01"),
        Some(Tier::NonProduction)
    );
    assert_eq!(
        Tier::from_network_name("net-test-01"),
        Some(Tier::NonProduction)
    );
    assert_eq!(
        Tier::from_network_name("net-alpha-prod"),
        Some(Tier::Production)
    );
    assert_eq!(
        Tier::from_network_name("net-prod-dev"),
        Some(Tier::NonProduction)
    );
    assert_eq!(Tier::from_network_name("net-shared-01"), Some(Tier::Shared));
    assert_eq!(Tier::from_network_name("net-partner-01"), None);
}

#[test]
fn a_denied_verdict_prints_the_refusal() {
    let guard = Guard::from_pairs([("realm-alpha", ["net-shared-01"])]).expect("a guard");
    let verdict = guard.check(
        &Request::new("net-alpha-prod", "net-unlisted-target")
            .for_realm("realm-alpha")
            .in_environment("production"),
    );
    assert_eq!(verdict.code(), "target_not_allowed");
    assert!(verdict.allowance().is_none());
    let text = verdict.to_string();
    assert!(text.contains("net-unlisted-target"), "{text}");
    assert!(matches!(verdict, Verdict::Deny(_)));
}
