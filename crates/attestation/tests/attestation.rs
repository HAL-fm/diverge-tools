//! The reference's tests, at the seam, plus the boundaries they did not reach.
//!
//! Each ported test names the reference test it came from.

mod support;

use attestation::sign::{sign, verify};
use attestation::{
    Activity, ActivityType, Algorithm, DEFAULT_SCOPE, Error, Policy, Signature, SignatureBlock,
};
use canonical_json::Value;

use support::{ACTIVITY_ID, ACTOR, ARTIFACT, PUBLISHED, TARGET, activity, signer, vocabulary};

fn code(result: Result<(), Error>) -> String {
    result.expect_err("a refusal").code().to_owned()
}

/// One field of a JSON object, which is all these tests need from a value.
fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(name),
        _ => None,
    }
}

// ported: tests/test_attestation.py::test_a_conforming_activity_is_built
#[test]
fn a_conforming_activity_is_built() {
    let record = activity();
    record.validate(&vocabulary()).expect("it conforms");
    assert_eq!(record.kind, ActivityType::Create);
    assert_eq!(record.object, ARTIFACT);
    assert_eq!(record.published, PUBLISHED);
    assert_eq!(record.actor, ACTOR);
}

// ported: tests/test_attestation.py::test_artifact_must_be_a_content_address
#[test]
fn the_object_must_be_a_content_address() {
    for bad in [
        "https://example.test/receipt.json",
        "urn:example:forge:repo:x",
        "artifact://sha256/notahash",
        "artifact://sha256/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    ] {
        let error = Activity::build(
            &vocabulary(),
            ACTOR,
            bad,
            ActivityType::Create,
            ACTIVITY_ID,
            PUBLISHED,
        )
        .expect_err("a refusal");
        assert_eq!(error.code(), "not_an_attestation", "{bad}");
    }
    // A digest of the wrong length is a different record, not a shorter one.
    let short = "artifact://sha256/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    assert_eq!(
        Activity::build(
            &vocabulary(),
            ACTOR,
            short,
            ActivityType::Create,
            ACTIVITY_ID,
            PUBLISHED
        )
        .expect_err("a refusal")
        .code(),
        "not_an_attestation"
    );
    // A content address under another scheme is not this deployment's evidence.
    let other = "urn:example:blob:sha256/";
    assert_eq!(
        Activity::build(
            &vocabulary(),
            ACTOR,
            &format!("{other}{}", "a".repeat(64)),
            ActivityType::Create,
            ACTIVITY_ID,
            PUBLISHED
        )
        .expect_err("a refusal")
        .code(),
        "not_an_attestation"
    );
}

// ported: tests/test_attestation.py::test_actor_must_be_a_participant_id
#[test]
fn the_actor_must_be_a_participant_id() {
    for bad in [
        "@tars:example.test",
        "https://example.test/tars",
        "tars",
        "",
        "example:agent:",
        "example:agent:-tars",
        "example:agent:Tars",
        "example:bot:tars",
    ] {
        let error = Activity::build(
            &vocabulary(),
            bad,
            ARTIFACT,
            ActivityType::Create,
            ACTIVITY_ID,
            PUBLISHED,
        )
        .expect_err("a refusal");
        assert_eq!(error.code(), "bad_actor", "{bad:?}");
    }
    for good in ["example:agent:a", "example:agent:tars.1_x-y"] {
        Activity::build(
            &vocabulary(),
            good,
            ARTIFACT,
            ActivityType::Create,
            ACTIVITY_ID,
            PUBLISHED,
        )
        .expect("a participant id");
    }
}

// ported: tests/test_attestation.py::test_unknown_type_is_refused
#[test]
fn an_unknown_type_is_refused() {
    assert_eq!(
        ActivityType::parse("Publish")
            .expect_err("a refusal")
            .code(),
        "unknown_type"
    );
    assert_eq!(
        ActivityType::parse("create").expect_err("a refusal").code(),
        "unknown_type",
        "the enum is case-sensitive"
    );
}

// ported: tests/test_attestation.py::test_every_contract_type_is_accepted
#[test]
fn every_contract_type_is_accepted() {
    for kind in ActivityType::ALL {
        let record = Activity::build(&vocabulary(), ACTOR, ARTIFACT, kind, ACTIVITY_ID, PUBLISHED)
            .expect("an attestation");
        record.validate(&vocabulary()).expect("it conforms");
        assert_eq!(
            ActivityType::parse(kind.as_str()).expect("round trip"),
            kind
        );
    }
    assert_eq!(ActivityType::ALL.len(), 9);
}

// ported: tests/test_attestation.py::test_flag_carries_a_target
#[test]
fn a_flag_carries_a_target() {
    let record = Activity::build(
        &vocabulary(),
        ACTOR,
        ARTIFACT,
        ActivityType::Flag,
        ACTIVITY_ID,
        PUBLISHED,
    )
    .expect("an attestation")
    .with_target(TARGET);
    record.validate(&vocabulary()).expect("it conforms");
    assert_eq!(record.target.as_deref(), Some(TARGET));
    let wire = record.to_value();
    assert_eq!(
        field(&wire, "target"),
        Some(&Value::Text(TARGET.to_owned()))
    );
}

// ported: tests/test_attestation.py::test_the_digest_is_extractable
#[test]
fn the_digest_is_extractable() {
    assert_eq!(
        activity().digest(&vocabulary()).expect("a digest"),
        "a".repeat(64)
    );
    let mut claim = activity();
    claim.object = "https://example.test/receipt.json".to_owned();
    assert_eq!(
        code(claim.digest(&vocabulary()).map(|_| ())),
        "not_an_attestation"
    );
}

// ported: tests/test_attestation.py::test_validate_activity_reports_missing_fields
#[test]
fn a_missing_field_is_named() {
    let empty: canonical_json::Value =
        canonical_json::from_json(r#"{"type":"Create"}"#).expect("json");
    let error = Activity::from_value(&empty).expect_err("a refusal");
    assert_eq!(error.code(), "missing_field");
    assert!(error.to_string().contains("@context"), "{error}");

    // And a record built then blanked reports the field by name.
    let mut blanked = activity();
    blanked.id = String::new();
    assert_eq!(code(blanked.validate(&vocabulary())), "missing_field");
    assert!(
        blanked
            .validate(&vocabulary())
            .expect_err("a refusal")
            .to_string()
            .contains("id")
    );
}

// ported: tests/test_attestation.py::test_a_schema_valid_activity_that_is_not_an_attestation
#[test]
fn a_schema_valid_activity_that_cites_a_claim_is_refused() {
    // The reference's fixture: every schema rule the validator *actually enforces* passes, and the record is
    // still not an attestation, because its object is a URL.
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
    let error = record.validate(&vocabulary()).expect_err("a refusal");
    assert_eq!(error.code(), "not_an_attestation");
    assert!(error.to_string().contains("hold the evidence"), "{error}");
}

// ported: tests/test_attestation.py::test_canonical_activity_is_key_order_independent
#[test]
fn the_canonical_form_ignores_key_order() {
    let record = activity();
    let canonical = record.canonical().expect("bytes");
    let reordered = canonical_json::from_json(r#"{
        "published": "2026-11-17T00:00:00Z",
        "object": "artifact://sha256/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "actor": "example:agent:tars",
        "type": "Create",
        "id": "urn:example:activity:00000000-0000-4000-8000-000000000000",
        "@context": ["https://www.w3.org/ns/activitystreams", {"ext": "urn:example:ext:"}]
    }"#)
    .expect("json");
    let reparsed = Activity::from_value(&reordered).expect("a record");
    assert_eq!(reparsed.canonical().expect("bytes"), canonical);
}

// ported: tests/test_attestation.py::test_a_signed_activity_verifies
#[test]
fn a_signed_activity_verifies() {
    let record = activity();
    let block = sign(&record, &signer(), "agent-gateway", DEFAULT_SCOPE).expect("a block");
    assert_eq!(block.signed_what, DEFAULT_SCOPE);
    assert_eq!(block.algorithm, Algorithm::HmacSha256);
    let policy = Policy::new(DEFAULT_SCOPE, Algorithm::HmacSha256);
    verify(&record, &block, &signer(), &policy, &vocabulary()).expect("it verifies");
}

// ported: tests/test_attestation.py::test_a_tampered_activity_does_not_verify
#[test]
fn a_tampered_activity_does_not_verify() {
    let record = activity();
    let block = sign(&record, &signer(), "agent-gateway", DEFAULT_SCOPE).expect("a block");
    let policy = Policy::new(DEFAULT_SCOPE, Algorithm::HmacSha256);

    let mut tampered = record.clone();
    tampered.kind = ActivityType::Delete;
    assert_eq!(
        code(verify(&tampered, &block, &signer(), &policy, &vocabulary())),
        "bad_signature"
    );

    let mut retargeted = record.clone();
    retargeted.target = Some(TARGET.to_owned());
    assert_eq!(
        code(verify(
            &retargeted,
            &block,
            &signer(),
            &policy,
            &vocabulary()
        )),
        "bad_signature",
        "a field added is a field the tag does not cover"
    );

    let mut forged = block.clone();
    forged.value = Signature::parse(&"0".repeat(64)).expect("hex");
    assert_eq!(
        code(verify(&record, &forged, &signer(), &policy, &vocabulary())),
        "bad_signature"
    );
}

// ported: tests/test_attestation.py::test_an_unknown_scope_is_refused
#[test]
fn an_unknown_scope_is_refused() {
    let record = activity();
    let block = sign(&record, &signer(), "agent-gateway", "another/v1").expect("a block");
    let policy = Policy::new(DEFAULT_SCOPE, Algorithm::HmacSha256);
    let error = verify(&record, &block, &signer(), &policy, &vocabulary()).expect_err("a refusal");
    assert_eq!(error.code(), "unknown_scope");
    assert!(error.to_string().contains("refusing to guess"), "{error}");
}

// --- boundaries -----------------------------------------------------------

#[test]
fn an_invalid_timestamp_is_refused_at_construction() {
    // The reference's schema says `format: date-time` and its validator enforces nothing, so this is the
    // gap this crate closes. Every one of these is refused here and accepted there.
    for bad in [
        "yesterday",
        "2026-11-17",
        "2026-11-17T00:00:00",
        "2026-13-01T00:00:00Z",
        "2026-11-31T00:00:00Z",
        "2026-02-30T00:00:00Z",
        "2026-11-17T24:00:00Z",
        "2026-11-17T00:60:00Z",
        "2026-11-17T00:00:00Z ",
        "2026-11-17T00:00:00+25:00",
        "2026-11-17T00:00:00.1234567890Z",
    ] {
        let error = Activity::build(
            &vocabulary(),
            ACTOR,
            ARTIFACT,
            ActivityType::Create,
            ACTIVITY_ID,
            bad,
        )
        .expect_err("a refusal");
        assert_eq!(error.code(), "invalid_timestamp", "{bad:?}");
    }
    for good in [
        "2026-11-17T00:00:00Z",
        "2026-11-17T00:00:00.5Z",
        "2026-02-28T12:34:56+09:30",
        "2024-02-29T00:00:00-05:00",
    ] {
        Activity::build(
            &vocabulary(),
            ACTOR,
            ARTIFACT,
            ActivityType::Create,
            ACTIVITY_ID,
            good,
        )
        .unwrap_or_else(|error| panic!("{good:?}: {error}"));
    }
}

#[test]
fn a_non_uri_field_is_refused() {
    let mut record = activity();
    record.id = "not a uri".to_owned();
    assert_eq!(code(record.validate(&vocabulary())), "schema_violation");

    let mut record = activity();
    record.target = Some("not a uri".to_owned());
    assert_eq!(code(record.validate(&vocabulary())), "schema_violation");

    let mut record = activity();
    record.to = vec!["not a uri".to_owned()];
    assert_eq!(code(record.validate(&vocabulary())), "schema_violation");

    let mut record = activity();
    record.cc = vec!["has space".to_owned()];
    assert_eq!(code(record.validate(&vocabulary())), "schema_violation");

    // A scheme-less string is not a URI even with no space in it.
    let mut record = activity();
    record.id = "activity-1".to_owned();
    assert_eq!(code(record.validate(&vocabulary())), "schema_violation");
}

#[test]
fn a_context_that_is_not_the_contract_is_refused() {
    for bad in [
        r#"{"@context": ["https://www.w3.org/ns/activitystreams"], "id": "urn:a:b", "type": "Create", "actor": "example:agent:t", "object": "artifact://sha256/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "published": "2026-11-17T00:00:00Z"}"#,
        r#"{"@context": "https://www.w3.org/ns/activitystreams", "id": "urn:a:b", "type": "Create", "actor": "example:agent:t", "object": "artifact://sha256/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "published": "2026-11-17T00:00:00Z"}"#,
        r#"{"@context": ["https://www.w3.org/ns/activitystreams", {"ext": "urn:example:ext:"}, "extra"], "id": "urn:a:b", "type": "Create", "actor": "example:agent:t", "object": "artifact://sha256/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "published": "2026-11-17T00:00:00Z"}"#,
        r#"{"@context": [1, {"ext": "urn:example:ext:"}], "id": "urn:a:b", "type": "Create", "actor": "example:agent:t", "object": "artifact://sha256/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "published": "2026-11-17T00:00:00Z"}"#,
    ] {
        let value = canonical_json::from_json(bad).expect("json");
        let error = Activity::from_value(&value).expect_err("a refusal");
        assert_eq!(error.code(), "schema_violation", "{bad}");
    }
}

#[test]
fn an_unrecognised_key_is_refused_rather_than_dropped() {
    // It would be inside the signed bytes: a record that loses a field cannot be verified against the tag over
    // the original.
    let value = canonical_json::from_json(
        r#"{"@context": ["https://www.w3.org/ns/activitystreams", {"ext": "urn:example:ext:"}], "id": "urn:a:b", "type": "Create", "actor": "example:agent:t", "object": "artifact://sha256/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "published": "2026-11-17T00:00:00Z", "summary": "trust me"}"#,
    )
    .expect("json");
    let error = Activity::from_value(&value).expect_err("a refusal");
    assert_eq!(error.code(), "schema_violation");
    assert!(error.to_string().contains("summary"), "{error}");
}

#[test]
fn an_unknown_algorithm_is_refused_where_it_enters() {
    assert_eq!(
        Algorithm::parse("sha1").expect_err("a refusal").code(),
        "unknown_algorithm"
    );
    assert_eq!(
        Algorithm::parse("").expect_err("a refusal").code(),
        "unknown_algorithm"
    );

    let value = canonical_json::from_json(
        r#"{"type": "sha1", "key_id": "k", "value": "0000000000000000000000000000000000000000000000000000000000000000", "signed_what": "activity.canonical/v1"}"#,
    )
    .expect("json");
    assert_eq!(
        SignatureBlock::from_value(&value)
            .expect_err("a refusal")
            .code(),
        "unknown_algorithm"
    );
}

#[test]
fn a_signature_block_round_trips() {
    let record = activity();
    let block = sign(&record, &signer(), "agent-gateway", DEFAULT_SCOPE)
        .expect("a block")
        .with_key_version(3);
    let wire = block.to_value();
    assert_eq!(SignatureBlock::from_value(&wire).expect("a block"), block);
    // The block's `type` names the algorithm, not a custody backend.
    assert_eq!(
        field(&wire, "type"),
        Some(&Value::Text("hmac-sha256".to_owned()))
    );

    // A malformed tag is refused at the block, before any comparison.
    let mut bad = block.clone();
    bad.value = Signature::parse(&"0".repeat(64)).expect("hex");
    assert_eq!(
        code(verify(
            &record,
            &bad,
            &signer(),
            &Policy::new(DEFAULT_SCOPE, Algorithm::HmacSha256),
            &vocabulary()
        )),
        "bad_signature"
    );
}

#[test]
fn a_record_is_validated_before_its_signature_is_checked() {
    // A malformed record is refused for what it is, rather than reported as a signature failure that sends a
    // reader looking at the key.
    let record = activity();
    let block = sign(&record, &signer(), "agent-gateway", DEFAULT_SCOPE).expect("a block");
    let mut broken = record.clone();
    broken.object = "https://example.test/receipt.json".to_owned();
    assert_eq!(
        code(verify(
            &broken,
            &block,
            &signer(),
            &Policy::new(DEFAULT_SCOPE, Algorithm::HmacSha256),
            &vocabulary()
        )),
        "not_an_attestation"
    );
}

#[test]
fn an_empty_key_is_refused() {
    assert_eq!(
        attestation::HmacSha256::new(&[])
            .expect_err("a refusal")
            .code(),
        "missing_key"
    );
    let record = activity();
    assert_eq!(
        code(sign(&record, &signer(), "  ", DEFAULT_SCOPE).map(|_| ())),
        "malformed_payload"
    );
}
