//! The routes a policy permits, and the resolution each one rests on.

mod common;

use common::{policy, request, subject_request};
use write_gate::{Protection, Refusal, Verdict};

#[test]
fn a_declared_route_is_allowed_with_its_bindings_recorded() {
    let verdict = policy().evaluate(&request(
        "acme:participant:px-1",
        "feature/px-1",
        "records/px-1.json",
    ));
    assert!(
        verdict.allowed(),
        "expected an allowed write, got {verdict:?}"
    );
    assert_eq!(verdict.label(), "allowed");
    assert_eq!(verdict.code(), None);
    assert_eq!(verdict.refusal(), None);
    match verdict.route() {
        Some(route) => {
            assert_eq!(route.family, "participant");
            assert_eq!(route.grant, "agent-writes");
            assert_eq!(route.branch_rule, "work");
            assert_eq!(route.branch, "feature/px-1");
            assert_eq!(route.path, "records/px-1.json");
            assert!(!route.protected);
        }
        None => panic!("an allowed verdict must carry its route"),
    }
}

#[test]
fn the_longest_declared_family_prefix_wins() {
    // `urn:acme:` and `urn:acme:person:` are both declared and both cover this identifier. The
    // longer one is the role the identifier carries, and the shorter one is the root above it.
    let policy = policy();
    let resolved = policy.family_for("urn:acme:person:p-1");
    assert_eq!(resolved.map(|family| family.name()), Some("person"));

    let root = policy.family_for("urn:acme:github:pr-1");
    assert_eq!(root.map(|family| family.name()), Some("subject"));

    match policy.evaluate(&subject_request("urn:acme:person:p-1", "feature/px-1")) {
        Verdict::Allowed(route) => assert_eq!(route.family, "person"),
        other => panic!("expected an allowed route, got {other:?}"),
    }
}

#[test]
fn a_bare_prefix_is_a_declaration_and_not_an_identifier() {
    // The prefix on its own is how a family is declared. It carries no instance, so it belongs to
    // no family and is refused rather than resolved to the family it spells.
    assert_eq!(policy().family_for("acme:participant:"), None);

    let verdict = policy().evaluate(&request("acme:participant:", "feature/px-1", "records/x"));
    assert_eq!(verdict.code(), Some("unknown_family"));
}

#[test]
fn a_wildcard_segment_matches_exactly_one_segment() {
    for branch in ["feature/px-1", "fix/typo", "feature/a-b_c.d"] {
        assert!(
            policy()
                .evaluate(&request("acme:record:r-1", branch, "records/r"))
                .allowed()
        );
    }
}

#[test]
fn a_wildcard_segment_does_not_match_deeper_or_shallower_names() {
    for branch in ["feature", "feature/px-1/deep", "feature/", "features/px-1"] {
        let verdict = policy().evaluate(&request("acme:record:r-1", branch, "records/r"));
        assert_eq!(verdict.code(), Some("unknown_branch"), "{branch:?}");
    }
}

#[test]
fn a_literal_pattern_matches_only_the_name_it_spells() {
    for branch in ["staging", "staging2", "Staging", "staging-1", "stage"] {
        let rule = policy()
            .branch_for(branch)
            .map(|rule| rule.name().to_owned());
        if branch == "staging" {
            assert_eq!(rule.as_deref(), Some("integration"));
        } else {
            assert_eq!(rule, None, "{branch:?} must not match a literal pattern");
        }
    }
}

#[test]
fn a_scope_covers_the_path_it_names_and_everything_under_it() {
    let policy = policy();
    for path in [
        "records",
        "records/",
        "records/px-1.json",
        "records/a/b/c.json",
    ] {
        assert!(
            policy
                .evaluate(&request("acme:record:r-1", "feature/x", path))
                .allowed(),
            "{path:?} must be inside the grant's scope"
        );
    }
}

#[test]
fn a_scope_does_not_cover_a_sibling_that_shares_its_prefix() {
    let policy = policy();
    for path in ["records2/x.json", "records-old/x.json", "notes2/x.json"] {
        assert_eq!(
            policy
                .evaluate(&request("acme:record:r-1", "feature/x", path))
                .code(),
            Some("path_out_of_scope"),
            "{path:?} is a sibling of a scope, not inside it"
        );
    }
}

#[test]
fn a_grant_with_several_scopes_covers_any_of_them() {
    let policy = policy();
    assert!(
        policy
            .evaluate(&request("acme:record:r-1", "feature/x", "notes/x.json"))
            .allowed()
    );
    assert!(
        policy
            .evaluate(&request("acme:record:r-1", "feature/x", "records/x.json"))
            .allowed()
    );
}

#[test]
fn a_path_with_an_empty_or_traversing_segment_is_covered_by_nothing() {
    let policy = policy();
    for path in [
        "records/../secrets/x",
        "records//x",
        "./records/x",
        "records/./x",
    ] {
        assert_eq!(
            policy
                .evaluate(&request("acme:record:r-1", "feature/x", path))
                .code(),
            Some("path_out_of_scope"),
            "{path:?} names something other than what it appears to"
        );
    }
}

#[test]
fn a_protection_is_reported_on_the_route_that_reached_it() {
    // The route says whether the branch rule it landed on is protected, so a decision record shows
    // that review was demanded and satisfied rather than leaving a reader to guess.
    let policy = policy();
    let open = policy.evaluate(&request("acme:record:r-1", "staging", "records/r"));
    assert_eq!(open.route().map(|route| route.protected), Some(false));

    let protected = policy.evaluate(
        &common::reviewer_request("acme:record:r-1", "trunk").with_review_token(common::TOKEN),
    );
    assert_eq!(protected.route().map(|route| route.protected), Some(true));
    assert_eq!(
        protected.route().map(|route| route.branch_rule.as_str()),
        Some("landing")
    );
}

#[test]
fn a_rule_reports_the_patterns_and_families_it_declares() {
    let policy = policy();
    let rule = policy.branch_for("fix/typo").expect("a declared branch");
    assert_eq!(rule.name(), "work");
    assert_eq!(rule.protection(), Protection::Open);
    assert_eq!(rule.patterns().collect::<Vec<_>>(), ["feature/*", "fix/*"]);
    assert_eq!(
        rule.writable().collect::<Vec<_>>(),
        ["participant", "record", "subject", "person"]
    );
    assert!(rule.permits_family("record"));
    assert!(!rule.permits_family("invoice"));
}

#[test]
fn allows_is_the_same_decision_as_evaluate() {
    let policy = policy();
    let allowed = request("acme:record:r-1", "feature/x", "records/r");
    assert!(policy.allows(&allowed));
    assert!(policy.evaluate(&allowed).allowed());

    let refused = request("acme:record:r-1", "nowhere", "records/r");
    assert!(!policy.allows(&refused));
    assert!(!policy.evaluate(&refused).allowed());
}

#[test]
fn a_refusal_is_an_error_and_a_route_is_not() {
    let policy = policy();
    let refusal = match policy.evaluate(&request("acme:record:r-1", "nowhere", "records/r")) {
        Verdict::Refused(refusal) => refusal,
        other => panic!("expected a refusal, got {other:?}"),
    };
    let as_error: &dyn std::error::Error = &refusal;
    assert!(!as_error.to_string().is_empty());
    assert_eq!(Refusal::code(&refusal), "unknown_branch");
}
