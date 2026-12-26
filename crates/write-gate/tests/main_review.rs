//! Main-review protection: the branch a policy designates for review is permitted only with the
//! token it requires, and a token never stands in for anything else.

mod common;

use common::{TOKEN, policy, request, reviewer_request, subject_request};
use write_gate::{BranchRule, Family, Grant, Policy, PolicyData, Protection, Refusal, Verdict};

#[test]
fn a_protected_branch_without_a_token_is_refused() {
    let verdict = policy().evaluate(&reviewer_request("acme:record:r", "trunk"));
    assert_eq!(verdict.code(), Some("review_token_missing"));
    match verdict.refusal() {
        Some(Refusal::ReviewTokenMissing { rule }) => assert_eq!(rule, "landing"),
        other => panic!("expected a missing-token refusal, got {other:?}"),
    }
}

#[test]
fn a_protected_branch_with_a_different_token_is_refused() {
    let policy = policy();
    for token in ["", " ", "wrong", "review-token ", "Review-Token"] {
        assert_eq!(
            policy
                .evaluate(&reviewer_request("acme:record:r", "trunk").with_review_token(token))
                .code(),
            Some("review_token_invalid"),
            "{token:?} is not the policy's token"
        );
    }
}

#[test]
fn a_protected_branch_with_the_token_the_policy_requires_is_allowed() {
    let verdict =
        policy().evaluate(&reviewer_request("acme:record:r", "trunk").with_review_token(TOKEN));
    assert!(
        verdict.allowed(),
        "expected an allowed write, got {verdict:?}"
    );
    match verdict.route() {
        Some(route) => {
            assert!(
                route.protected,
                "the route must say the branch is protected"
            );
            assert_eq!(route.branch_rule, "landing");
            assert_eq!(route.branch, "trunk");
        }
        None => panic!("an allowed verdict must carry its route"),
    }
}

#[test]
fn an_open_branch_needs_no_token_and_is_unaffected_by_one() {
    let policy = policy();
    let without = policy.evaluate(&request("acme:record:r", "feature/x", "records/r"));
    let with = policy.evaluate(
        &request("acme:record:r", "feature/x", "records/r").with_review_token("anything"),
    );
    assert!(without.allowed());
    assert!(with.allowed());
    assert_eq!(without.route().map(|route| route.protected), Some(false));
    assert_eq!(with.route().map(|route| route.protected), Some(false));
}

#[test]
fn a_token_does_not_widen_a_grant() {
    // The reviewer holds the token and the branch rule. Neither reaches a family the grant does not
    // name, so a valid token buys nothing here.
    let verdict = policy()
        .evaluate(&reviewer_request("acme:participant:p-1", "trunk").with_review_token(TOKEN));
    assert_eq!(verdict.code(), Some("family_not_granted"));
    assert!(!verdict.allowed());
}

#[test]
fn a_token_does_not_widen_a_path() {
    let policy = policy();
    let inside =
        policy.evaluate(&reviewer_request("acme:record:r", "trunk").with_review_token(TOKEN));
    assert!(inside.allowed());

    let outside = write_gate::WriteRequest::new(
        "human-2",
        "reviewer",
        "acme:record:r",
        "trunk",
        "secrets/r.json",
    )
    .with_review_token(TOKEN);
    assert_eq!(policy.evaluate(&outside).code(), Some("path_out_of_scope"));
}

#[test]
fn the_token_is_checked_after_every_other_binding() {
    // A request that is wrong in two ways reports the earlier one, so the token is never the excuse
    // that hides a missing grant, a wrong family or a path outside the scope.
    let policy = policy();

    let wrong_family = policy
        .evaluate(&subject_request("urn:acme:person:p-1", "staging").with_review_token("wrong"));
    assert_eq!(wrong_family.code(), Some("family_not_writable"));

    let outside = write_gate::WriteRequest::new(
        "agent-7",
        "subject-writes",
        "urn:acme:person:p-1",
        "trunk",
        "secrets/p.json",
    );
    assert_eq!(policy.evaluate(&outside).code(), Some("path_out_of_scope"));

    let unknown_branch = write_gate::WriteRequest::new(
        "agent-7",
        "subject-writes",
        "urn:acme:person:p-1",
        "nowhere",
        "records/p.json",
    );
    assert_eq!(
        policy.evaluate(&unknown_branch).code(),
        Some("unknown_branch")
    );
}

#[test]
fn an_empty_presented_token_is_a_token_that_does_not_match() {
    // Absent and empty are different answers: a caller that sent a field and left it blank is told
    // the value is wrong, not that the field was missing.
    let policy = policy();
    assert_eq!(
        policy
            .evaluate(&reviewer_request("acme:record:r", "trunk").with_review_token(""))
            .code(),
        Some("review_token_invalid")
    );
    assert_eq!(
        policy
            .evaluate(&reviewer_request("acme:record:r", "trunk"))
            .code(),
        Some("review_token_missing")
    );
}

#[test]
fn which_branch_is_protected_is_the_operators_data() {
    // Two policies with the same shape and a different protected branch name behave identically, so
    // no branch name is privileged in this crate.
    fn protected_policy(branch: &str) -> Policy {
        Policy::new(PolicyData {
            families: vec![Family::new("record", "acme:record:").expect("a family")],
            branches: vec![
                BranchRule::new("work", &["feature/*"], &["record"], Protection::Open)
                    .expect("a branch rule"),
                BranchRule::new("landing", &[branch], &["record"], Protection::Protected)
                    .expect("a branch rule"),
            ],
            grants: vec![
                Grant::new("w", "a", &["record"], &["work", "landing"], &["records"])
                    .expect("a grant"),
            ],
            review_token: Some(TOKEN.to_owned()),
        })
        .expect("a valid policy")
    }

    for branch in ["trunk", "main", "release", "the-line"] {
        let policy = protected_policy(branch);
        let write = write_gate::WriteRequest::new("a", "w", "acme:record:r", branch, "records/r");
        assert_eq!(
            policy.evaluate(&write).code(),
            Some("review_token_missing"),
            "{branch:?} is protected because the policy says so"
        );
        assert!(
            policy
                .evaluate(&write.clone().with_review_token(TOKEN))
                .allowed(),
            "{branch:?} is permitted with the token"
        );
    }
}

#[test]
fn a_policy_never_prints_its_token() {
    let policy = policy();
    assert!(policy.requires_review_token());
    let rendered = format!("{policy:?}");
    assert!(
        !rendered.contains(TOKEN),
        "a debug rendering must not carry the token: {rendered}"
    );
    assert!(rendered.contains("redacted"));

    let open = Policy::new(PolicyData {
        families: vec![Family::new("record", "acme:record:").expect("a family")],
        branches: vec![
            BranchRule::new("work", &["*"], &["record"], Protection::Open).expect("a branch rule"),
        ],
        grants: Vec::new(),
        review_token: None,
    })
    .expect("a valid policy");
    assert!(!open.requires_review_token());
    assert!(format!("{open:?}").contains("None"));
}

#[test]
fn a_protected_verdict_distinguishes_allowed_from_refused_by_code_alone() {
    let policy = policy();
    let verdicts = [
        policy.evaluate(&reviewer_request("acme:record:r", "trunk").with_review_token(TOKEN)),
        policy.evaluate(&reviewer_request("acme:record:r", "trunk")),
    ];
    assert_eq!(verdicts[0].label(), "allowed");
    assert_eq!(verdicts[1].label(), "refused");
    assert_eq!(verdicts[0].code(), None);
    assert_eq!(verdicts[1].code(), Some("review_token_missing"));
    assert!(matches!(verdicts[0], Verdict::Allowed(_)));
}
