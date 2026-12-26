//! Every refusal, its code, and the rule ordering that decides which one a caller sees.

use std::collections::BTreeSet;

use peering_policy::{AllowMatrix, Guard, Network, Refusal, Request, Tier};

const SOURCE: &str = "net-alpha-prod";
const SHARED: &str = "net-shared-01";
const DEV: &str = "net-dev-sandbox";
const REALM: &str = "realm-alpha";

fn guard(pairs: &[(&str, &[&str])]) -> Guard {
    Guard::from_pairs(
        pairs
            .iter()
            .map(|(key, targets)| (*key, targets.iter().copied())),
    )
    .expect("a valid allow matrix")
}

fn production<'a>(source: &'a str, target: &'a str) -> Request<'a> {
    Request::new(source, target)
        .for_realm(REALM)
        .in_environment("production")
}

// ported: tests/test_hooks.py::test_peering_guard_allowed_matrix_violation
#[test]
fn a_listed_target_is_admitted_and_an_unlisted_one_is_refused() {
    let guard = guard(&[(REALM, &[SHARED])]);

    let admitted = guard.check(&production(SOURCE, SHARED));
    assert!(admitted.is_allowed(), "{admitted}");

    let refused = guard.check(&production(SOURCE, "net-unauthorized-target"));
    assert_eq!(refused.code(), "target_not_allowed");
    assert!(!refused.is_allowed());
}

// ported: tests/test_hooks.py::test_peering_guard_cross_tier_blocking
#[test]
fn a_production_network_cannot_reach_a_development_target() {
    let guard = guard(&[(REALM, &[DEV])]);
    let verdict = guard.check(&production(SOURCE, DEV));
    assert!(
        verdict.to_string().contains("Cross-tier peering blocked"),
        "{verdict}"
    );
    assert_eq!(verdict.code(), "cross_tier_blocked");
}

#[test]
fn every_refusal_has_a_distinct_stable_code() {
    let cases = [
        (
            Refusal::InvalidNetwork {
                role: Network::Source,
                name: String::new(),
            },
            "invalid_network",
        ),
        (
            Refusal::SelfPeering {
                network: "net-a".to_owned(),
            },
            "self_peering",
        ),
        (Refusal::EmptyAllowMatrix, "empty_allow_matrix"),
        (
            Refusal::InvalidAllowMatrix {
                key: "net-a".to_owned(),
                problem: "a target is blank",
            },
            "invalid_allow_matrix",
        ),
        (
            Refusal::TargetNotAllowed {
                source: "net-a".to_owned(),
                realm: "realm-a".to_owned(),
                target: "net-b".to_owned(),
                authorized: Vec::new(),
            },
            "target_not_allowed",
        ),
        (
            Refusal::UnknownSourceTier { environment: None },
            "unknown_source_tier",
        ),
        (
            Refusal::UnknownTargetTier {
                target: "net-b".to_owned(),
            },
            "unknown_target_tier",
        ),
        (
            Refusal::CrossTierBlocked {
                source: "net-a-prod".to_owned(),
                target: "net-b-dev".to_owned(),
                source_tier: Tier::Production,
                target_tier: Tier::NonProduction,
            },
            "cross_tier_blocked",
        ),
    ];

    let mut codes = BTreeSet::new();
    for (refusal, code) in cases {
        assert_eq!(refusal.code(), code);
        assert!(codes.insert(code), "{code} is not distinct");
        let message = refusal.to_string();
        assert!(!message.is_empty(), "{code} has no message");
        assert!(message.is_ascii(), "{code} is not ASCII: {message}");
    }
    assert_eq!(codes.len(), 8);
}

#[test]
fn blank_names_are_refused_before_anything_else() {
    let guard = guard(&[(REALM, &["*"])]);

    assert_eq!(guard.check(&production("", "")).code(), "invalid_network");
    assert_eq!(
        guard.check(&production("", SHARED)).code(),
        "invalid_network"
    );
    assert_eq!(
        guard.check(&production(SOURCE, "  ")).code(),
        "invalid_network"
    );

    // A blank pair is reported as a blank name, not as self-peering: the name check runs first.
    let refusal = guard
        .check(&production("", ""))
        .refusal()
        .cloned()
        .expect("a refusal");
    assert!(matches!(
        refusal,
        Refusal::InvalidNetwork {
            role: Network::Source,
            ..
        }
    ));
}

#[test]
fn self_peering_is_exact_string_identity() {
    let guard = guard(&[(REALM, &["*"])]);
    assert_eq!(
        guard.check(&production(SOURCE, SOURCE)).code(),
        "self_peering"
    );

    // Two spellings are two networks here, as they are to every other lookup in this crate.
    let other = "NET-ALPHA-PROD";
    assert!(guard.check(&production(SOURCE, other)).is_allowed());
}

#[test]
fn a_guard_cannot_be_built_without_a_matrix() {
    assert_eq!(
        Guard::new(AllowMatrix::new())
            .expect_err("an empty matrix")
            .code(),
        "empty_allow_matrix"
    );
    assert_eq!(
        Guard::from_pairs(std::iter::empty::<(&str, [&str; 0])>())
            .expect_err("no entries")
            .code(),
        "empty_allow_matrix"
    );
    // An entry that authorizes nothing is legal config and still authorizes nothing.
    let empty_entry = guard(&[(REALM, &[])]);
    assert_eq!(
        empty_entry.check(&production(SOURCE, SHARED)).code(),
        "target_not_allowed"
    );
}

#[test]
fn tier_isolation_is_independent_of_the_matrix() {
    // The matrix names the development target; the tier rule refuses it anyway.
    let guard = guard(&[(REALM, &[DEV])]);
    assert_eq!(
        guard.check(&production(SOURCE, DEV)).code(),
        "cross_tier_blocked"
    );
    assert!(
        guard
            .check(&production(SOURCE, DEV).allowing_cross_tier())
            .is_allowed()
    );
}

#[test]
fn the_override_does_not_bypass_the_matrix() {
    let guard = guard(&[(REALM, &[SHARED])]);
    let verdict = guard.check(&production(SOURCE, DEV).allowing_cross_tier());
    assert_eq!(verdict.code(), "target_not_allowed");
}

#[test]
fn an_unknown_tier_is_refused_in_either_direction() {
    for environment in [None, Some(""), Some("   "), Some("staging"), Some("beta")] {
        assert_eq!(
            Tier::from_environment(environment).map_err(|refusal| refusal.code()),
            Err("unknown_source_tier"),
            "{environment:?} must not parse"
        );
    }
    assert_eq!(
        Tier::from_environment(Some("production")),
        Ok(Tier::Production)
    );
    assert_eq!(
        Tier::from_environment(Some("preproduction")),
        Ok(Tier::Production)
    );
    for environment in ["dev", "test", "sandbox", "qa", "QA"] {
        assert_eq!(
            Tier::from_environment(Some(environment)),
            Ok(Tier::NonProduction),
            "{environment}"
        );
    }
}

#[test]
fn an_unknown_target_tier_is_refused_only_when_a_production_source_asks() {
    let partner = "net-partner-01";
    let guard = guard(&[(REALM, &[partner])]);

    assert_eq!(
        guard.check(&production(SOURCE, partner)).code(),
        "unknown_target_tier"
    );

    // A non-production source makes no tier claim, so its target's tier is not a decision input.
    let from_dev = guard.check(
        &Request::new("net-alpha-dev", partner)
            .for_realm(REALM)
            .in_environment("development"),
    );
    assert!(from_dev.is_allowed(), "{from_dev}");
}

#[test]
fn a_shared_target_is_a_tier_of_its_own() {
    let guard = guard(&[(REALM, &[SHARED])]);
    assert!(guard.check(&production(SOURCE, SHARED)).is_allowed());
    assert_eq!(
        Tier::from_network_name(SHARED),
        Some(Tier::Shared),
        "a shared peer is not read as non-production"
    );
}

#[test]
fn a_refusal_names_the_target_it_is_about() {
    let guard = guard(&[(REALM, &[SHARED])]);
    let refusal = guard
        .check(&production(SOURCE, DEV))
        .refusal()
        .cloned()
        .expect("a refusal");
    assert_eq!(refusal.target(), Some(DEV));

    let blank = guard
        .check(&production(SOURCE, ""))
        .refusal()
        .cloned()
        .expect("a refusal");
    assert_eq!(blank.target(), Some(""));
}
