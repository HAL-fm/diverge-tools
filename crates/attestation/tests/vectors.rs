//! The port against the reference's own answers.
//!
//! `scripts/ref-attestation/main.py` runs 29 cases through the reference module (copied with its vocabulary
//! neutralised, named in that file's header) plus the contract schema and the ten-line loader it validates
//! with. `tests/vectors/reference.json` is that run.
//!
//! Regenerate with:
//!     python3 scripts/ref-attestation/main.py > crates/attestation/tests/vectors/reference.json

mod support;

use attestation::sign::{sign, verify};
use attestation::{
    Activity, ActivityType, Algorithm, DEFAULT_SCOPE, Error, Policy, SignatureBlock,
};
use canonical_json::Value;
use serde_json::json;

use support::{ACTIVITY_ID, ACTOR, ARTIFACT, PUBLISHED, TARGET, activity, signer, vocabulary};

fn vectors() -> serde_json::Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/reference.json");
    let text = std::fs::read_to_string(path).expect("the reference vectors");
    serde_json::from_str(&text).expect("valid json")
}

fn case<'a>(vectors: &'a serde_json::Value, name: &str) -> &'a serde_json::Value {
    vectors["cases"]
        .as_array()
        .expect("a case list")
        .iter()
        .find(|case| case["case"] == json!(name))
        .unwrap_or_else(|| panic!("the reference has no case {name:?}"))
}

/// The reference refused this input; the port must refuse it too.
fn refused_build(vectors: &serde_json::Value, name: &str, result: Result<Activity, Error>) {
    let entry = case(vectors, name);
    assert_eq!(
        entry["outcome"].as_str(),
        Some("refused"),
        "{name}: the reference accepted it"
    );
    assert!(
        result.is_err(),
        "{name}: the port accepted what the reference refused"
    );
}

#[test]
fn the_port_accepts_what_the_reference_accepts() {
    let vectors = vectors();
    let entry = case(&vectors, "a_conforming_activity_is_built");
    assert_eq!(
        entry["conforms"].as_bool(),
        Some(true),
        "the reference's build did not conform"
    );
    assert_eq!(entry["type"].as_str(), Some("Create"));
    assert_eq!(entry["object"].as_str(), Some(ARTIFACT));

    // The record this crate builds validates, and reports the same type and object the reference reported.
    let record = activity();
    record.validate(&vocabulary()).expect("it conforms");
    assert_eq!(
        record.kind.as_str(),
        entry["type"].as_str().expect("a type")
    );
    assert_eq!(record.object, entry["object"].as_str().expect("an object"));

    // Every type the reference found conformant is accepted here.
    let types = case(&vectors, "every_contract_type_is_accepted");
    let reference_types: Vec<&str> = types["types"]
        .as_array()
        .expect("a type list")
        .iter()
        .map(|kind| kind.as_str().expect("a string"))
        .collect();
    assert_eq!(
        reference_types.len(),
        9,
        "the reference accepted {} types",
        reference_types.len()
    );
    for kind in &reference_types {
        assert_eq!(ActivityType::parse(kind).expect("a type").as_str(), *kind);
    }

    let flag = case(&vectors, "a_flag_carries_a_target");
    assert_eq!(flag["target"].as_str(), Some(TARGET));
    let digest = case(&vectors, "the_digest_is_extractable");
    assert_eq!(
        records_digest(),
        digest["digest"].as_str().expect("a digest"),
        "the digest the reference extracted"
    );
    assert_eq!(digest["refuses_a_non_artifact"].as_str(), Some("refused"));
}

fn records_digest() -> String {
    activity()
        .digest(&vocabulary())
        .expect("a digest")
        .to_owned()
}

#[test]
fn the_port_refuses_every_object_the_reference_refused() {
    let vectors = vectors();
    let cases = vectors["cases"].as_array().expect("a case list");
    let mut checked = 0;
    for entry in cases {
        let name = entry["case"].as_str().expect("a name");
        if let Some(bad) = name.strip_prefix("object_refused:") {
            let object = match bad {
                "https://example.test/receipt" => "https://example.test/receipt.json",
                "urn:example:forge:repo:x" => "urn:example:forge:repo:x",
                "artifact://sha256/notahash" => "artifact://sha256/notahash",
                "artifact://sha256/aaaaaaaaaa" => &format!("artifact://sha256/{}", "a".repeat(63)),
                "" => "",
                other => panic!("unhandled object case {other:?}"),
            };
            refused_build(
                &vectors,
                name,
                Activity::build(
                    &vocabulary(),
                    ACTOR,
                    object,
                    ActivityType::Create,
                    ACTIVITY_ID,
                    PUBLISHED,
                ),
            );
            checked += 1;
        }
        if let Some(bad) = name.strip_prefix("actor_refused:") {
            let actor = match bad {
                "@tars:example.test" => "@tars:example.test",
                "https://example.test/tars" => "https://example.test/tars",
                "tars" => "tars",
                "" => "",
                other => panic!("unhandled actor case {other:?}"),
            };
            refused_build(
                &vectors,
                name,
                Activity::build(
                    &vocabulary(),
                    actor,
                    ARTIFACT,
                    ActivityType::Create,
                    ACTIVITY_ID,
                    PUBLISHED,
                ),
            );
            checked += 1;
        }
    }
    assert_eq!(
        checked,
        9,
        "the reference recorded {} refusals, the port checked {checked}",
        cases.len()
    );
}

#[test]
fn the_port_reproduces_the_reference_serialisation() {
    let vectors = vectors();

    let mut record = activity();
    record.kind = ActivityType::Flag;
    record.target = Some(TARGET.to_owned());

    let entry = case(&vectors, "the_canonical_bytes");
    let canonical = String::from_utf8(record.canonical().expect("bytes")).expect("utf-8");
    assert_eq!(
        canonical,
        entry["canonical"].as_str().expect("a canonical string")
    );

    let order = case(&vectors, "the_canonical_bytes_ignore_key_order");
    assert_eq!(order["equal"].as_bool(), Some(true));

    // The block the port writes says what the reference's block said.
    let block = sign(&record, &signer(), "agent-gateway", DEFAULT_SCOPE).expect("a block");
    let block_entry = case(&vectors, "the_signature_block_declares_its_scope");
    assert_eq!(
        block_entry["signed_what"].as_str(),
        Some(block.signed_what.as_str())
    );
    assert_eq!(block_entry["key_version"].as_u64(), Some(1));
    // ...except the custody kind, which is the algorithm here.
    assert_eq!(block_entry["keys"].as_array().map(Vec::len), Some(5));
    let with_version = block.clone().with_key_version(1);
    let wire = with_version.to_value();
    assert_eq!(
        wire,
        canonical_json::from_json(
            &serde_json::to_string(&json!({
                "type": "hmac-sha256",
                "key_id": "agent-gateway",
                "value": with_version.value.as_str(),
                "signed_what": DEFAULT_SCOPE,
                "key_version": 1,
            }))
            .expect("json")
        )
        .expect("json")
    );
}

#[test]
fn the_port_reproduces_the_reference_verification() {
    let vectors = vectors();
    let policy = Policy::new(DEFAULT_SCOPE, Algorithm::HmacSha256);

    let mut record = activity();
    record.kind = ActivityType::Flag;
    record.target = Some(TARGET.to_owned());
    let block = sign(&record, &signer(), "agent-gateway", DEFAULT_SCOPE).expect("a block");

    let good = case(&vectors, "a_signed_activity_verifies");
    assert_eq!(good["verified"].as_bool(), Some(true));
    verify(&record, &block, &signer(), &policy, &vocabulary()).expect("it verifies");

    let tampered_entry = case(&vectors, "a_tampered_activity_does_not_verify");
    assert_eq!(tampered_entry["verified"].as_bool(), Some(false));
    let mut tampered = record.clone();
    tampered.kind = ActivityType::Delete;
    assert_eq!(
        verify(&tampered, &block, &signer(), &policy, &vocabulary())
            .expect_err("a refusal")
            .code(),
        "bad_signature"
    );

    let scope = case(&vectors, "an_unknown_scope_is_refused");
    assert_eq!(scope["outcome"].as_str(), Some("refused"));
    let elsewhere = sign(&record, &signer(), "agent-gateway", "other/v1").expect("a block");
    assert_eq!(
        verify(&record, &elsewhere, &signer(), &policy, &vocabulary())
            .expect_err("a refusal")
            .code(),
        "unknown_scope"
    );

    let other_key = case(&vectors, "a_signature_from_another_key_does_not_verify");
    assert_eq!(other_key["verified"].as_bool(), Some(false));
    let mut forged = block.clone();
    forged.value = attestation::Signature::parse(&"0".repeat(64)).expect("hex");
    assert_eq!(
        verify(&record, &forged, &signer(), &policy, &vocabulary())
            .expect_err("a refusal")
            .code(),
        "bad_signature"
    );
}

#[test]
fn the_port_closes_the_gap_the_reference_left_open() {
    // Three vectors record the reference's schema accepting things its own `format` assertions forbid. The
    // port refuses all four, and the vectors are the record of why.
    let vectors = vectors();

    for name in [
        "a_published_that_is_not_a_date_time_is_a_contract_error",
        "a_non_uri_id_is_not_a_contract_error",
        "a_non_uri_target_is_not_a_contract_error",
        "a_non_uri_recipient_is_not_a_contract_error",
    ] {
        let entry = case(&vectors, name);
        assert_eq!(
            entry["errors"].as_array().map(Vec::len),
            Some(0),
            "{name}: the reference now enforces formats; the divergence note is stale"
        );
    }

    let record = activity();
    let mut bad_time = record.clone();
    bad_time.published = "yesterday".to_owned();
    assert_eq!(
        bad_time
            .validate(&vocabulary())
            .expect_err("a refusal")
            .code(),
        "invalid_timestamp"
    );

    let mut bad_id = record.clone();
    bad_id.id = "not a uri".to_owned();
    assert_eq!(
        bad_id
            .validate(&vocabulary())
            .expect_err("a refusal")
            .code(),
        "schema_violation"
    );

    let mut bad_target = record.clone();
    bad_target.target = Some("not a uri".to_owned());
    assert_eq!(
        bad_target
            .validate(&vocabulary())
            .expect_err("a refusal")
            .code(),
        "schema_violation"
    );

    let mut bad_to = record;
    bad_to.to = vec!["not a uri".to_owned()];
    assert_eq!(
        bad_to
            .validate(&vocabulary())
            .expect_err("a refusal")
            .code(),
        "schema_violation"
    );
}

#[test]
fn the_vector_file_covers_every_case_the_oracle_runs() {
    let vectors = vectors();
    let cases = vectors["cases"].as_array().expect("a case list");
    assert_eq!(cases.len(), 29, "the oracle's case count moved");
    assert_eq!(vectors["case_count"].as_u64(), Some(29));
    for required in [
        "a_conforming_activity_is_built",
        "the_canonical_bytes",
        "a_schema_valid_activity_that_is_not_an_attestation",
        "the_signature_block_declares_its_scope",
    ] {
        assert!(
            cases.iter().any(|case| case["case"] == json!(required)),
            "{required} is missing"
        );
    }
}

#[test]
fn a_schema_valid_citation_of_a_claim_is_refused_by_the_attestation_rule() {
    // The reference's own fixture: conformance passes, the attestation rule does not.
    let vectors = vectors();
    let entry = case(
        &vectors,
        "a_schema_valid_activity_that_is_not_an_attestation",
    );
    assert_eq!(entry["conforms"].as_bool(), Some(true));
    assert_eq!(entry["outcome"].as_str(), Some("refused"));

    let value = canonical_json::from_json(
        r#"{
            "@context": ["https://www.w3.org/ns/activitystreams", {"ext": "urn:example:ext:"}],
            "id": "urn:example:activity:00000000-0000-4000-8000-000000000000",
            "type": "Create",
            "actor": "example:agent:tars",
            "object": "https://example.test/receipt.json",
            "published": "2026-11-17T00:00:00Z"
        }"#,
    )
    .expect("json");
    let record = Activity::from_value(&value).expect("a parseable record");
    assert_eq!(
        record
            .validate(&vocabulary())
            .expect_err("a refusal")
            .code(),
        "not_an_attestation"
    );
}

#[test]
fn the_signature_block_round_trips_through_its_wire_shape() {
    let block = sign(&activity(), &signer(), "agent-gateway", DEFAULT_SCOPE)
        .expect("a block")
        .with_key_version(2);
    let wire = block.to_value();
    assert_eq!(SignatureBlock::from_value(&wire).expect("a block"), block);
    assert!(matches!(wire, Value::Object(_)));
}
