//! One test per refusal code, and the evidence that an unknown name is a refusal rather than a
//! default.
//!
//! A refusal here is not an error the caller recovers from by trying again: it is a decision. Every
//! test asserts the exact code, because the code is what a ledger keys on and a message is what a
//! reviewer reads.

mod common;

use common::{policy, request, reviewer_request, subject_request};
use write_gate::{Family, Policy, PolicyData, Refusal, Verdict};

#[test]
fn every_field_the_request_names_must_be_filled_in() {
    let policy = policy();
    let cases: [(&'static str, &str, &str, &str, &str, &str); 10] = [
        (
            "principal",
            "",
            "agent-writes",
            "acme:record:r",
            "feature/x",
            "records/r",
        ),
        (
            "principal",
            "  ",
            "agent-writes",
            "acme:record:r",
            "feature/x",
            "records/r",
        ),
        (
            "grant",
            "agent-7",
            "",
            "acme:record:r",
            "feature/x",
            "records/r",
        ),
        (
            "grant",
            "agent-7",
            "\t",
            "acme:record:r",
            "feature/x",
            "records/r",
        ),
        (
            "identifier",
            "agent-7",
            "agent-writes",
            "",
            "feature/x",
            "records/r",
        ),
        (
            "identifier",
            "agent-7",
            "agent-writes",
            " ",
            "feature/x",
            "records/r",
        ),
        (
            "branch",
            "agent-7",
            "agent-writes",
            "acme:record:r",
            "",
            "records/r",
        ),
        (
            "branch",
            "agent-7",
            "agent-writes",
            "acme:record:r",
            " ",
            "records/r",
        ),
        (
            "path",
            "agent-7",
            "agent-writes",
            "acme:record:r",
            "feature/x",
            "",
        ),
        (
            "path",
            "agent-7",
            "agent-writes",
            "acme:record:r",
            "feature/x",
            "\n",
        ),
    ];
    for (field, principal, grant, identifier, branch, path) in cases {
        let verdict = policy.evaluate(&write_gate::WriteRequest::new(
            principal, grant, identifier, branch, path,
        ));
        assert_eq!(
            verdict.code(),
            Some("empty_field"),
            "{field:?} must be refused when empty"
        );
        match verdict.refusal() {
            Some(Refusal::EmptyField { field: named }) => assert_eq!(*named, field),
            other => panic!("expected an empty-field refusal, got {other:?}"),
        }
    }
}

#[test]
fn an_unknown_branch_is_refused() {
    let verdict = policy().evaluate(&request("acme:record:r", "release/1.0", "records/r"));
    assert_eq!(verdict.code(), Some("unknown_branch"));
    match verdict.refusal() {
        Some(Refusal::UnknownBranch { branch }) => assert_eq!(branch, "release/1.0"),
        other => panic!("expected an unknown-branch refusal, got {other:?}"),
    }
}

#[test]
fn an_unknown_family_is_refused() {
    let policy = policy();
    for identifier in [
        "other:record:r",
        "acme:records:r",
        "acme:record",
        "nothing",
        "urn:other:person:p-1",
    ] {
        assert_eq!(
            policy
                .evaluate(&request(identifier, "feature/x", "records/r"))
                .code(),
            Some("unknown_family"),
            "{identifier:?} is not an instance of any declared family"
        );
    }
}

#[test]
fn an_unknown_grant_is_refused() {
    let verdict = policy().evaluate(&write_gate::WriteRequest::new(
        "agent-7",
        "no-such-grant",
        "acme:record:r",
        "feature/x",
        "records/r",
    ));
    assert_eq!(verdict.code(), Some("unknown_grant"));
    match verdict.refusal() {
        Some(Refusal::UnknownGrant { grant }) => assert_eq!(grant, "no-such-grant"),
        other => panic!("expected an unknown-grant refusal, got {other:?}"),
    }
}

#[test]
fn a_grant_claimed_by_another_principal_is_refused() {
    // The reviewer's grant exists and covers the family, the branch and the path. It was not issued
    // to the agent, so the agent cannot use it.
    let verdict = policy().evaluate(&write_gate::WriteRequest::new(
        "agent-7",
        "reviewer",
        "acme:record:r",
        "trunk",
        "records/r",
    ));
    assert_eq!(verdict.code(), Some("principal_not_grantee"));
    match verdict.refusal() {
        Some(Refusal::PrincipalNotGrantee { principal, grantee }) => {
            assert_eq!(principal, "agent-7");
            assert_eq!(grantee, "human-2");
        }
        other => panic!("expected a principal refusal, got {other:?}"),
    }
}

#[test]
fn a_family_the_grant_does_not_name_is_refused() {
    // The agent holds a subject grant as well, and this request claims the record one.
    let verdict = policy().evaluate(&request("urn:acme:person:p-1", "feature/x", "records/r"));
    assert_eq!(verdict.code(), Some("family_not_granted"));
    match verdict.refusal() {
        Some(Refusal::FamilyNotGranted { family, grant }) => {
            assert_eq!(family, "person");
            assert_eq!(grant, "agent-writes");
        }
        other => panic!("expected a family refusal, got {other:?}"),
    }
}

#[test]
fn a_branch_rule_the_grant_does_not_name_is_refused() {
    // The agent's record grant names the work and integration rules only. `trunk` routes through
    // the landing rule, which the grant does not name, so the refusal is about the grant and not
    // about the token the landing rule also wants.
    let verdict = policy().evaluate(&request("acme:record:r", "trunk", "records/r"));
    assert_eq!(verdict.code(), Some("branch_not_granted"));
    match verdict.refusal() {
        Some(Refusal::BranchNotGranted { rule, grant }) => {
            assert_eq!(rule, "landing");
            assert_eq!(grant, "agent-writes");
        }
        other => panic!("expected a branch refusal, got {other:?}"),
    }
}

#[test]
fn a_rule_that_does_not_declare_the_family_writable_is_refused() {
    // The subject grant names the integration rule, and that rule declares only participant and
    // record writes. A rule narrows a grant and never widens it.
    let verdict = policy().evaluate(&subject_request("urn:acme:github:pr-1", "staging"));
    assert_eq!(verdict.code(), Some("family_not_writable"));
    match verdict.refusal() {
        Some(Refusal::FamilyNotWritable { family, rule }) => {
            assert_eq!(family, "subject");
            assert_eq!(rule, "integration");
        }
        other => panic!("expected a writability refusal, got {other:?}"),
    }
}

#[test]
fn a_path_outside_every_scope_of_the_grant_is_refused() {
    let verdict = policy().evaluate(&request("acme:record:r", "feature/x", "secrets/r.json"));
    assert_eq!(verdict.code(), Some("path_out_of_scope"));
    match verdict.refusal() {
        Some(Refusal::PathOutOfScope { path, grant }) => {
            assert_eq!(path, "secrets/r.json");
            assert_eq!(grant, "agent-writes");
        }
        other => panic!("expected a scope refusal, got {other:?}"),
    }
}

#[test]
fn a_policy_with_no_grants_refuses_every_write() {
    // An empty grant list is a coherent deny-all declaration, so the policy builds and every
    // request is refused for want of a grant.
    let deny_all = Policy::new(PolicyData {
        families: vec![Family::new("record", "acme:record:").expect("a family")],
        branches: vec![
            write_gate::BranchRule::new("work", &["*"], &["record"], write_gate::Protection::Open)
                .expect("a branch rule"),
        ],
        grants: Vec::new(),
        review_token: None,
    })
    .expect("a deny-all policy is a valid policy");
    assert_eq!(deny_all.grants().count(), 0);
    assert_eq!(
        deny_all
            .evaluate(&request("acme:record:r", "anything", "records/r"))
            .code(),
        Some("unknown_grant")
    );
}

#[test]
fn a_reviewer_grant_does_not_reach_a_family_it_does_not_name() {
    // The reviewer may land on the protected branch, and only for records.
    let policy = policy();
    let allowed = policy
        .evaluate(&reviewer_request("acme:record:r", "trunk").with_review_token(common::TOKEN));
    assert!(allowed.allowed());

    let refused = policy.evaluate(
        &reviewer_request("acme:participant:p-1", "trunk").with_review_token(common::TOKEN),
    );
    assert_eq!(refused.code(), Some("family_not_granted"));
}

#[test]
fn every_refusal_carries_a_stable_code_and_a_message() {
    let refusals = [
        (Refusal::EmptyField { field: "path" }, "empty_field"),
        (
            Refusal::UnknownBranch {
                branch: "b".to_owned(),
            },
            "unknown_branch",
        ),
        (
            Refusal::UnknownFamily {
                identifier: "i".to_owned(),
            },
            "unknown_family",
        ),
        (
            Refusal::UnknownGrant {
                grant: "g".to_owned(),
            },
            "unknown_grant",
        ),
        (
            Refusal::PrincipalNotGrantee {
                principal: "a".to_owned(),
                grantee: "b".to_owned(),
            },
            "principal_not_grantee",
        ),
        (
            Refusal::FamilyNotGranted {
                family: "f".to_owned(),
                grant: "g".to_owned(),
            },
            "family_not_granted",
        ),
        (
            Refusal::BranchNotGranted {
                rule: "r".to_owned(),
                grant: "g".to_owned(),
            },
            "branch_not_granted",
        ),
        (
            Refusal::FamilyNotWritable {
                family: "f".to_owned(),
                rule: "r".to_owned(),
            },
            "family_not_writable",
        ),
        (
            Refusal::PathOutOfScope {
                path: "p".to_owned(),
                grant: "g".to_owned(),
            },
            "path_out_of_scope",
        ),
        (
            Refusal::ReviewTokenMissing {
                rule: "r".to_owned(),
            },
            "review_token_missing",
        ),
        (
            Refusal::ReviewTokenInvalid {
                rule: "r".to_owned(),
            },
            "review_token_invalid",
        ),
    ];
    let mut codes = Vec::new();
    for (refusal, expected) in &refusals {
        assert_eq!(refusal.code(), *expected);
        assert!(!refusal.to_string().is_empty(), "{expected} has no message");
        assert!(
            !codes.contains(&refusal.code()),
            "{expected} repeats another refusal's code"
        );
        codes.push(refusal.code());
    }
    assert_eq!(codes.len(), 11, "one code per refusal");
}

#[test]
fn a_refused_verdict_never_carries_a_route() {
    let verdict = policy().evaluate(&request("acme:record:r", "nowhere", "records/r"));
    assert!(!verdict.allowed());
    assert_eq!(verdict.label(), "refused");
    assert_eq!(verdict.route(), None);
    assert!(matches!(verdict, Verdict::Refused(_)));
}
