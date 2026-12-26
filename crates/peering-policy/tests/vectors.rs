//! The port against the reference's own answers.
//!
//! `tests/vectors/reference.json` is a case table driven through the reference decision code by a
//! script kept outside this repository. Each test below rebuilds one row's input, and the helpers
//! assert the reference's recorded answer **and** the port's answer together: a case that moves on
//! either side fails. `diverges_to_refusal` marks the inherited defaults this port converted into
//! refusals, so every deliberate divergence is on the record with its reason.

use std::collections::BTreeMap;

use peering_policy::{Guard, Match, Refusal, Request, Verdict};

const SOURCE: &str = "net-alpha-prod";
const SHARED: &str = "net-shared-01";
const REALM: &str = "realm-alpha";
const DEV: &str = "net-dev-sandbox";

fn vectors() -> BTreeMap<String, String> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/reference.json");
    let text = std::fs::read_to_string(path).expect("the reference vectors");
    let value: serde_json::Value = serde_json::from_str(&text).expect("valid json");
    let cases = value["cases"].as_array().expect("a case list");
    cases
        .iter()
        .map(|case| {
            (
                case["case"].as_str().expect("a name").to_owned(),
                case["outcome"].as_str().expect("an outcome").to_owned(),
            )
        })
        .collect()
}

fn guard(pairs: &[(&str, &[&str])]) -> Guard {
    Guard::from_pairs(
        pairs
            .iter()
            .map(|(key, targets)| (*key, targets.iter().copied())),
    )
    .expect("a valid allow matrix")
}

fn request<'a>(source: &'a str, target: &'a str) -> Request<'a> {
    Request::new(source, target)
        .for_realm(REALM)
        .in_environment("production")
}

fn recorded<'a>(reference: &'a BTreeMap<String, String>, case: &str) -> &'a str {
    reference
        .get(case)
        .map(String::as_str)
        .unwrap_or_else(|| panic!("the reference has no case {case:?}"))
}

/// The reference allowed it, and so does the port.
fn allowed(reference: &BTreeMap<String, String>, case: &str, verdict: &Verdict) {
    assert_eq!(
        recorded(reference, case),
        "allow",
        "the reference's answer for {case} moved"
    );
    assert!(verdict.is_allowed(), "the port refuses {case}: {verdict}");
}

/// The reference refused it, and the port refuses it with this code.
fn denied(reference: &BTreeMap<String, String>, case: &str, code: &str, verdict: &Verdict) {
    assert_eq!(
        recorded(reference, case),
        "deny",
        "the reference's answer for {case} moved"
    );
    match verdict.refusal() {
        Some(refusal) => assert_eq!(refusal.code(), code, "the port's code for {case}"),
        None => panic!("the port allows {case}, which the reference refuses"),
    }
}

/// The reference allowed it; the port refuses it. `why` records the default that was converted.
fn diverges_to_refusal(
    reference: &BTreeMap<String, String>,
    case: &str,
    code: &str,
    verdict: &Verdict,
    why: &str,
) {
    assert_eq!(
        recorded(reference, case),
        "allow",
        "the reference's answer for {case} moved"
    );
    match verdict.refusal() {
        Some(refusal) => assert_eq!(refusal.code(), code, "{case} no longer diverges: {why}"),
        None => panic!("{case} no longer diverges: {why}"),
    }
}

#[test]
fn the_port_reproduces_the_reference_case_for_case() {
    let reference = vectors();

    // --- a network may not peer with itself ---------------------------------
    // ported: tests/test_hooks.py::test_peering_guard_allowed_matrix_violation
    let self_pair = guard(&[(REALM, &[SOURCE])]);
    denied(
        &reference,
        "self_peering",
        "self_peering",
        &self_pair.check(&request(SOURCE, SOURCE)),
    );
    let wildcard = guard(&[(REALM, &["*"])]);
    denied(
        &reference,
        "self_peering_despite_wildcard",
        "self_peering",
        &wildcard.check(&request(SOURCE, SOURCE)),
    );
    // The reference refused the blank pair as self-peering; the port names the blank name instead.
    denied(
        &reference,
        "self_peering_empty_names",
        "invalid_network",
        &wildcard.check(&request("", "")),
    );

    // --- the allow matrix ---------------------------------------------------
    // ported: tests/test_hooks.py::test_peering_guard_allowed_matrix_violation
    let by_network = guard(&[(SOURCE, &[SHARED])]);
    allowed(
        &reference,
        "matrix_allows_by_network_key",
        &by_network.check(
            &Request::new(SOURCE, SHARED)
                .for_realm("realm-other")
                .in_environment("production"),
        ),
    );
    let by_realm = guard(&[(REALM, &[SHARED])]);
    let realm_verdict = by_realm.check(&request(SOURCE, SHARED));
    allowed(&reference, "matrix_allows_by_realm_key", &realm_verdict);
    assert_eq!(
        realm_verdict
            .allowance()
            .map(|allowance| allowance.matched()),
        Some(Match::Realm)
    );

    let union = guard(&[(SOURCE, &["net-other-prod"]), (REALM, &[SHARED])]);
    let union_verdict = union.check(&request(SOURCE, "net-other-prod"));
    allowed(&reference, "matrix_allows_by_union", &union_verdict);
    assert_eq!(
        union_verdict
            .allowance()
            .map(|allowance| allowance.matched()),
        Some(Match::Network)
    );

    let unlisted = by_realm.check(&request(SOURCE, "net-unlisted-target"));
    denied(
        &reference,
        "matrix_miss_unlisted_target",
        "target_not_allowed",
        &unlisted,
    );
    match unlisted.refusal() {
        Some(Refusal::TargetNotAllowed { authorized, .. }) => {
            assert_eq!(authorized.len(), 1, "the union the refusal reports");
            assert_eq!(authorized.first().map(String::as_str), Some(SHARED));
        }
        other => panic!("expected the matrix refusal, found {other:?}"),
    }

    denied(
        &reference,
        "matrix_miss_source_key_absent",
        "target_not_allowed",
        &guard(&[("realm-other", &[SHARED])]).check(&request(SOURCE, SHARED)),
    );
    denied(
        &reference,
        "matrix_entry_with_empty_target_list",
        "target_not_allowed",
        &guard(&[(REALM, &[])]).check(&request(SOURCE, SHARED)),
    );

    let wildcard_verdict = wildcard.check(&request(SOURCE, SHARED));
    allowed(&reference, "matrix_wildcard_value", &wildcard_verdict);
    assert_eq!(
        wildcard_verdict
            .allowance()
            .map(|allowance| allowance.matched()),
        Some(Match::Wildcard)
    );
    allowed(
        &reference,
        "matrix_wildcard_on_the_network_key",
        &guard(&[(SOURCE, &["*"])]).check(&request(SOURCE, SHARED)),
    );
    // A wildcard key is a literal key, not a wildcard: it matches no real source.
    denied(
        &reference,
        "matrix_wildcard_key_is_not_a_source_wildcard",
        "target_not_allowed",
        &guard(&[("*", &[SHARED])]).check(&request(SOURCE, SHARED)),
    );

    // The reference checked the matrix only when it was truthy, so an empty one allowed every pair.
    // This guard has no permissive configuration at all.
    let empty = Guard::from_pairs(std::iter::empty::<(&str, [&str; 0])>())
        .expect_err("an empty matrix cannot become a guard");
    assert_eq!(
        recorded(&reference, "matrix_empty_allows_any_target"),
        "allow"
    );
    assert_eq!(
        empty.code(),
        "empty_allow_matrix",
        "an empty matrix used to allow every pair"
    );

    // --- tier isolation -----------------------------------------------------
    // ported: tests/test_hooks.py::test_peering_guard_cross_tier_blocking
    // The matrix is consulted first: an unauthorized development target is refused for the matrix.
    denied(
        &reference,
        "cross_tier_unlisted_first",
        "target_not_allowed",
        &by_realm.check(&request(SOURCE, DEV)),
    );
    let dev_named = guard(&[(REALM, &[DEV])]);
    let blocked = dev_named.check(&request(SOURCE, DEV));
    denied(
        &reference,
        "cross_tier_blocked",
        "cross_tier_blocked",
        &blocked,
    );
    assert!(
        blocked.to_string().contains("Cross-tier peering blocked"),
        "the pinned phrase moved: {blocked}"
    );

    allowed(
        &reference,
        "cross_tier_override_true",
        &dev_named.check(&request(SOURCE, DEV).allowing_cross_tier()),
    );
    // The reference read the override for truthiness, so the string "false" granted it. A string
    // cannot reach this port's override, which is a bool.
    diverges_to_refusal(
        &reference,
        "cross_tier_override_string_false",
        "cross_tier_blocked",
        &dev_named.check(&request(SOURCE, DEV)),
        "a string 'false' was truthy in the reference",
    );
    denied(
        &reference,
        "cross_tier_override_zero",
        "cross_tier_blocked",
        &dev_named.check(&request(SOURCE, DEV)),
    );
    denied(
        &reference,
        "cross_tier_override_empty_string",
        "cross_tier_blocked",
        &dev_named.check(&request(SOURCE, DEV)),
    );

    denied(
        &reference,
        "cross_tier_qa_token_uppercase",
        "cross_tier_blocked",
        &guard(&[(REALM, &["NET-QA-01"])]).check(&request(SOURCE, "NET-QA-01")),
    );
    denied(
        &reference,
        "cross_tier_test_token",
        "cross_tier_blocked",
        &guard(&[(REALM, &["net-test-01"])]).check(&request(SOURCE, "net-test-01")),
    );
    // "prod" as a substring: preproduction is production, and a name carrying both words is
    // non-production because the non-production words are checked first.
    allowed(
        &reference,
        "target_named_preprod",
        &guard(&[(REALM, &["net-preprod-01"])]).check(&request(SOURCE, "net-preprod-01")),
    );
    denied(
        &reference,
        "target_named_prod_and_dev",
        "cross_tier_blocked",
        &guard(&[(REALM, &["net-prod-dev"])]).check(&request(SOURCE, "net-prod-dev")),
    );

    allowed(
        &reference,
        "source_non_prod_to_dev_target",
        &dev_named.check(
            &Request::new("net-alpha-dev", DEV)
                .for_realm(REALM)
                .in_environment("development"),
        ),
    );
    allowed(
        &reference,
        "source_non_prod_to_prod_target",
        &guard(&[(REALM, &[SOURCE])]).check(
            &Request::new("net-alpha-dev", SOURCE)
                .for_realm(REALM)
                .in_environment("development"),
        ),
    );

    // --- the source tier ----------------------------------------------------
    // A missing environment defaulted to production in the reference. Neither missing nor
    // unreadable is a tier this port invents.
    denied(
        &reference,
        "environment_absent_cross_tier",
        "unknown_source_tier",
        &dev_named.check(&Request::new(SOURCE, DEV).for_realm(REALM)),
    );
    diverges_to_refusal(
        &reference,
        "environment_absent_same_tier",
        "unknown_source_tier",
        &by_realm.check(&Request::new(SOURCE, SHARED).for_realm(REALM)),
        "a missing environment was defaulted to production",
    );
    for (case, environment) in [
        ("environment_empty", Some("")),
        ("environment_null", None),
        ("environment_unrecognised", Some("staging")),
    ] {
        let mut question = Request::new(SOURCE, DEV).for_realm(REALM);
        if let Some(environment) = environment {
            question = question.in_environment(environment);
        }
        diverges_to_refusal(
            &reference,
            case,
            "unknown_source_tier",
            &dev_named.check(&question),
            "an unrecognised environment fell through as non-production",
        );
    }
    // A non-text environment cannot reach this API at all: the reference coerced the number 42 to
    // "42", which read as non-production and allowed the pair. There is no call to make here, which
    // is the fix.
    assert_eq!(recorded(&reference, "environment_number"), "allow");
    denied(
        &reference,
        "environment_uppercase",
        "cross_tier_blocked",
        &dev_named.check(&request(SOURCE, DEV).in_environment("PRODUCTION")),
    );
    denied(
        &reference,
        "environment_preproduction",
        "cross_tier_blocked",
        &dev_named.check(&request(SOURCE, DEV).in_environment("preproduction")),
    );

    // --- the target tier ----------------------------------------------------
    let partner = guard(&[(REALM, &["net-partner-01"])]);
    diverges_to_refusal(
        &reference,
        "target_without_tier_token_from_prod",
        "unknown_target_tier",
        &partner.check(&request(SOURCE, "net-partner-01")),
        "an unclassifiable target was treated as the same tier",
    );
    allowed(
        &reference,
        "target_without_tier_token_from_dev",
        &partner.check(
            &Request::new("net-alpha-dev", "net-partner-01")
                .for_realm(REALM)
                .in_environment("development"),
        ),
    );
    allowed(
        &reference,
        "target_shared_token",
        &by_realm.check(&request(SOURCE, SHARED)),
    );

    // --- blank names --------------------------------------------------------
    diverges_to_refusal(
        &reference,
        "blank_source_network",
        "invalid_network",
        &by_realm.check(&request("", SHARED)),
        "a blank name was matched literally",
    );
    diverges_to_refusal(
        &reference,
        "blank_target_network",
        "invalid_network",
        &wildcard.check(&request(SOURCE, "")),
        "a wildcard authorized the blank target",
    );
}

#[test]
fn the_vector_file_covers_every_case_the_harness_runs() {
    // A case added to the harness without a line above would be a vector nobody graded.
    let reference = vectors();
    assert_eq!(
        reference.len(),
        38,
        "the harness's case count moved: {reference:?}"
    );
    for required in [
        "self_peering",
        "matrix_allows_by_realm_key",
        "matrix_miss_unlisted_target",
        "matrix_wildcard_value",
        "matrix_empty_allows_any_target",
        "cross_tier_blocked",
        "environment_absent_same_tier",
        "environment_unrecognised",
        "target_without_tier_token_from_prod",
        "blank_source_network",
    ] {
        assert!(reference.contains_key(required), "{required} is missing");
    }
}
