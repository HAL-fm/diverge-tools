//! A whole policy, exercised the way a caller would: several writes, one after another, against one
//! policy value.

mod common;

use common::{TOKEN, policy, request, reviewer_request, subject_request};
use write_gate::{Protection, Refusal, Verdict, WriteRequest};

#[test]
fn one_policy_answers_a_sequence_of_writes() {
    let policy = policy();

    // The agent works on a feature branch: permitted, and the route says which grant let it through.
    let feature = policy.evaluate(&request(
        "acme:record:r-9",
        "feature/px-9",
        "records/px-9.json",
    ));
    assert!(feature.allowed(), "feature write: {feature:?}");

    // The same identifier from the same agent, aimed at the protected branch, is refused: the
    // agent's grant does not name that rule.
    let landing = policy.evaluate(&request("acme:record:r-9", "trunk", "records/px-9.json"));
    assert_eq!(landing.code(), Some("branch_not_granted"));

    // The reviewer's grant names the rule and it is protected, so the token decides.
    let without_token = policy.evaluate(&reviewer_request("acme:record:r-9", "trunk"));
    assert_eq!(without_token.code(), Some("review_token_missing"));
    let with_token =
        policy.evaluate(&reviewer_request("acme:record:r-9", "trunk").with_review_token(TOKEN));
    assert!(with_token.allowed(), "reviewed write: {with_token:?}");
    assert_eq!(with_token.route().map(|route| route.protected), Some(true));

    // A subject identifier resolves under the nested role, not the root above it.
    let subject = policy.evaluate(&subject_request("urn:acme:person:p-9", "feature/px-9"));
    assert_eq!(
        subject.route().map(|route| route.family.as_str()),
        Some("person")
    );

    // An identifier from outside the declared vocabulary is refused, whatever else is true.
    let foreign = policy.evaluate(&request("other:record:r-9", "feature/px-9", "records/x"));
    assert_eq!(foreign.code(), Some("unknown_family"));
    assert_eq!(foreign.label(), "refused");
}

#[test]
fn the_same_identifier_needs_a_grant_for_each_principal() {
    // One identifier, two principals, two grants. Nothing is inherited by sharing a policy: each
    // grant is issued to one principal and cannot be claimed by another.
    let policy = policy();
    let staging = |principal: &'static str, grant: &'static str| {
        WriteRequest::new(
            principal,
            grant,
            "acme:record:r-9",
            "staging",
            "records/r.json",
        )
    };
    assert!(
        policy
            .evaluate(&staging("agent-7", "agent-writes"))
            .allowed()
    );
    assert!(
        policy
            .evaluate(&reviewer_request("acme:record:r-9", "trunk").with_review_token(TOKEN))
            .allowed()
    );
    assert_eq!(
        policy.evaluate(&staging("agent-7", "reviewer")).code(),
        Some("principal_not_grantee")
    );
    assert_eq!(
        policy.evaluate(&staging("human-2", "agent-writes")).code(),
        Some("principal_not_grantee")
    );
}

#[test]
fn every_branch_rule_is_reachable_only_through_the_grants_that_name_it() {
    let policy = policy();
    for rule in policy.branches() {
        let name = rule.name().to_owned();
        let named_by = policy
            .grants()
            .filter(|grant| grant.covers_branch(&name))
            .count();
        assert!(
            named_by > 0,
            "rule {name:?} is declared and no grant names it, so no write could route through it"
        );
    }

    // The `landing` rule is the protected one, and the pattern it declares is the only route to it.
    let protected: Vec<&str> = policy
        .branches()
        .iter()
        .filter(|rule| rule.is_protected())
        .flat_map(|rule| rule.patterns())
        .collect();
    assert_eq!(protected, ["trunk"]);
    assert_eq!(
        policy.branch_for("trunk").map(|rule| rule.protection()),
        Some(Protection::Protected)
    );
}

#[test]
fn a_refusal_names_the_binding_that_failed_and_not_the_last_check() {
    // Each refusal below fails exactly one binding, so the code identifies it without a reader
    // having to reconstruct the order of checks.
    let policy = policy();
    let cases = [
        (
            "unknown branch",
            (
                "agent-7",
                "agent-writes",
                "acme:record:r",
                "release/1",
                "records/r",
            ),
            "unknown_branch",
        ),
        (
            "unknown family",
            (
                "agent-7",
                "agent-writes",
                "other:record:r",
                "staging",
                "records/r",
            ),
            "unknown_family",
        ),
        (
            "unknown grant",
            ("agent-7", "nobody", "acme:record:r", "staging", "records/r"),
            "unknown_grant",
        ),
        (
            "wrong principal",
            (
                "agent-9",
                "agent-writes",
                "acme:record:r",
                "staging",
                "records/r",
            ),
            "principal_not_grantee",
        ),
        (
            "family not granted",
            (
                "agent-7",
                "agent-writes",
                "urn:acme:person:p",
                "staging",
                "records/r",
            ),
            "family_not_granted",
        ),
        (
            "path out of scope",
            (
                "agent-7",
                "agent-writes",
                "acme:record:r",
                "staging",
                "elsewhere/r",
            ),
            "path_out_of_scope",
        ),
    ];
    for (label, (principal, grant, identifier, branch, path), expected) in cases {
        let verdict = policy.evaluate(&WriteRequest::new(
            principal, grant, identifier, branch, path,
        ));
        assert_eq!(verdict.code(), Some(expected), "{label}");
        assert!(matches!(verdict, Verdict::Refused(_)), "{label}");
        let refusal: &Refusal = verdict.refusal().expect("a refusal carries its reason");
        assert!(!refusal.to_string().is_empty());
    }
}
