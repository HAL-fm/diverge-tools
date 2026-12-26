//! Fixtures shared by the crate's tests.
//!
//! Every name here is invented. The crate carries no family, branch, organ or platform name of its
//! own, so a fixture that borrowed a real deployment's words would be teaching the wrong lesson:
//! what the tests prove is that the policy is read, not that the crate knows it.

#![allow(dead_code)]

use write_gate::{BranchRule, Family, Grant, Policy, PolicyData, Protection, WriteRequest};

/// The review token the fixture policy requires.
pub const TOKEN: &str = "review-token";

/// The policy the tests decide against: four families, three branch rules, three grants.
pub fn policy() -> Policy {
    Policy::new(PolicyData {
        families: vec![
            Family::new("participant", "acme:participant:").expect("a family"),
            Family::new("record", "acme:record:").expect("a family"),
            Family::new("subject", "urn:acme:").expect("a namespace root"),
            Family::new("person", "urn:acme:person:").expect("a role under that root"),
        ],
        branches: vec![
            BranchRule::new(
                "work",
                &["feature/*", "fix/*"],
                &["participant", "record", "subject", "person"],
                Protection::Open,
            )
            .expect("a branch rule"),
            BranchRule::new(
                "integration",
                &["staging"],
                &["participant", "record"],
                Protection::Open,
            )
            .expect("a branch rule"),
            BranchRule::new(
                "landing",
                &["trunk"],
                &["participant", "record", "subject", "person"],
                Protection::Protected,
            )
            .expect("a branch rule"),
        ],
        grants: vec![
            Grant::new(
                "agent-writes",
                "agent-7",
                &["participant", "record"],
                &["work", "integration"],
                &["records", "notes"],
            )
            .expect("a grant"),
            Grant::new(
                "subject-writes",
                "agent-7",
                &["subject", "person"],
                &["work", "integration", "landing"],
                &["records"],
            )
            .expect("a grant"),
            Grant::new(
                "reviewer",
                "human-2",
                &["record"],
                &["landing"],
                &["records"],
            )
            .expect("a grant"),
        ],
        review_token: Some(TOKEN.to_owned()),
    })
    .expect("the fixture policy is valid")
}

/// A record write by the agent, claiming its record grant.
pub fn request<'a>(identifier: &'a str, branch: &'a str, path: &'a str) -> WriteRequest<'a> {
    WriteRequest::new("agent-7", "agent-writes", identifier, branch, path)
}

/// A subject write by the agent, claiming its subject grant, under `records/`.
pub fn subject_request<'a>(identifier: &'a str, branch: &'a str) -> WriteRequest<'a> {
    WriteRequest::new(
        "agent-7",
        "subject-writes",
        identifier,
        branch,
        "records/p.json",
    )
}

/// A record write by the reviewer, who may land on the protected branch and nothing else.
pub fn reviewer_request<'a>(identifier: &'a str, branch: &'a str) -> WriteRequest<'a> {
    WriteRequest::new("human-2", "reviewer", identifier, branch, "records/r.json")
}
