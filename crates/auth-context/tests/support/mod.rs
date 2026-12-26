//! Shared fixtures: a claims set, a policy, and the table the reference shipped.
//!
//! This module is compiled into each test binary, so an item used by only one of them looks dead to the
//! others; the whole module is test scaffolding and none of it ships.
#![allow(dead_code)]

use std::collections::BTreeSet;

use auth_context::{
    Algorithm, CapabilityTable, Claims, Grant, HmacSha256, IssuerRule, Policy, Signed,
};
use canonical_json::Value;

pub const ISSUER: &str = "@gateway:example.test";
pub const REALM: &str = ":example.test";
pub const AUDIENCE: &str = "!room:example.test";
pub const NOW: i64 = 1_763_500_000;
pub const CONTENT_KEY: &str = "demo.auth_context";

/// Zero entropy on purpose: the leak scan has nothing to find and the pattern still matches.
pub fn key() -> Vec<u8> {
    vec![b'k'; 32]
}

pub fn signer() -> HmacSha256 {
    HmacSha256::new(&key()).expect("a key with bytes in it")
}

/// The four roles the reference shipped, with the deployment's names neutralised.
pub fn table() -> CapabilityTable {
    CapabilityTable::new()
        .with_grant("lead", Grant::new(9, 26_000, vec!["*".to_owned()]))
        .with_grant("officers", Grant::new(6, 26_000, vec!["*".to_owned()]))
        .with_grant(
            "tester",
            Grant::new(
                2,
                12_000,
                vec!["/search find".to_owned(), "/story plan".to_owned()],
            ),
        )
        .with_grant(
            "public",
            Grant::new(1, 8_000, vec!["/search find".to_owned()]),
        )
        .with_default_role("public")
}

/// The claims the reference's tests built, in this crate's vocabulary.
pub fn claims() -> Claims {
    let mut claims = Claims::new(ISSUER, "agent-gateway", "user-1", AUDIENCE, "/search find")
        .with_display("tester")
        .with_roles(["tester"])
        .with_parameter("query", Value::Text("who is first".to_owned()))
        .with_ids("txn-0001", "nonce-0000000000000001")
        .with_validity(NOW, 120);
    claims.version = auth_context::CONTRACT_VERSION;
    claims
}

pub fn signed() -> Signed {
    claims().sign(&signer()).expect("a signed context")
}

pub fn policy<'a>(table: &'a CapabilityTable) -> Policy<'a> {
    Policy::new(
        auth_context::DEFAULT_SCOPE,
        AUDIENCE,
        NOW + 10,
        IssuerRule::new("@", REALM),
        table,
    )
}

pub fn empty_seen() -> BTreeSet<String> {
    BTreeSet::new()
}

/// The algorithm every test configures, spelled out so a change to the default is caught.
pub const ALGORITHM: Algorithm = Algorithm::HmacSha256;

/// Sign an arbitrary claims set with the shared signer.
pub fn sign(claims: &Claims) -> Signed {
    claims.sign(&signer()).expect("a signed context")
}
