//! Shared fixtures: one deployment's contract, one manifest, and the pieces it is built from.
//!
//! Everything here is synthetic. The participant namespace, the schema id, the registry id and the scope are
//! placeholders, because the point of the crate is that none of them is compiled in: if a test needed the
//! crate's own idea of a namespace, the crate would have one, and it must not.
//!
//! Compiled into each test binary, so an item used by only one of them looks dead to the others; the whole
//! module is test scaffolding and none of it ships.
#![allow(dead_code)]

use canonical_json::Value;
use evidence_manifest::{
    AddressRule, Algorithm, Contract, HmacSha256, Manifest, ParticipantRule, Parts, Policy,
    Producer, Replica, Retention, RetentionTable, Storage, verify_payload,
};

pub const SCHEMA: &str = "example.evidence-manifest/v1";
pub const SCOPE: &str = "canonical/v1";
pub const KEY_ID: &str = "evidence-gateway";
pub const PAYLOAD: &[u8] = b"{\"case\":\"0001\",\"note\":\"one decision, one artifact\"}\n";
pub const ARTIFACT_ID: &str =
    "artifact://sha256/85bde8e7031a7f7db1af5cf1e1936f0ea6484a215cc5abcaacd323fc5ac04c4a";
pub const CREATED_AT: &str = "2026-09-22T12:00:00+02:00";
pub const VERIFIED_AT: &str = "2026-09-22T10:05:00Z";
pub const PARTICIPANT: &str = "diverge:participant:evidence-gate-03";
pub const LOCALE: &str = "diverge:locale:box-07";
pub const REQUESTER: &str = "diverge:participant:operator-01";
pub const REVIEWER: &str = "diverge:review:reviewer-01";
pub const SOURCE_EVENT: &str = "diverge:event:decision-0001";
pub const NOTES: &str = "One record of one decision: the payload is the evidence, this document is the citation of it. Written as a producer would write it, before any signature was taken.";

/// Zero entropy on purpose: the leak scan has nothing to find and the HMAC still computes over real bytes.
pub fn key() -> Vec<u8> {
    vec![b'k'; 32]
}

pub fn signer() -> HmacSha256 {
    HmacSha256::new(&key()).expect("a key with bytes in it")
}

pub fn policy() -> Policy<'static> {
    Policy::new(SCOPE, Algorithm::HmacSha256, KEY_ID)
}

fn read(name: &str) -> String {
    let path = format!("{}/tests/vectors/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(path).expect("a fixture")
}

pub fn vector(name: &str) -> Value {
    canonical_json::from_json(&read(name)).expect("valid json")
}

/// The retention table, loaded from the registry document the vectors ship.
pub fn table() -> RetentionTable {
    RetentionTable::from_value(&vector("retention-table.json")).expect("a loadable table")
}

pub fn contract() -> Contract {
    Contract::new(
        SCHEMA,
        AddressRule::new("artifact", "sha256"),
        ParticipantRule::new("diverge", ["participant", "locale", "event", "review"]),
        table(),
    )
}

pub fn parts(contract: &Contract) -> Parts {
    Parts::new(
        ARTIFACT_ID,
        "application/json",
        u64::try_from(PAYLOAD.len()).expect("a small payload"),
        CREATED_AT,
        Producer::new(PARTICIPANT, LOCALE),
        Retention::assign(&contract.retention, "for-checking").expect("a registered class"),
        Storage::new(
            "controlled-object-store",
            "s3://evidence/decisions/0001.json",
        )
        .with_replicas([Replica::new(
            "workstation-filesystem",
            "/srv/evidence/decisions/0001.json",
            VERIFIED_AT,
        )
        .expect("a replica")
        .with_note("checked with the payload digest, not with its name")]),
    )
    .with_requester(REQUESTER)
    .with_reviewers([REVIEWER])
    .with_source_event(SOURCE_EVENT)
    .with_notes(NOTES)
}

pub fn manifest() -> Manifest {
    let contract = contract();
    Manifest::new(&contract, parts(&contract)).expect("a conforming manifest")
}

/// The payload check, for the tests that need the happy path before they break it.
pub fn payload_verifies(manifest: &Manifest) {
    verify_payload(manifest, &contract(), PAYLOAD)
        .expect("the fixture payload matches the fixture digest");
}
