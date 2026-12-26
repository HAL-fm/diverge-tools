//! Every way evidence can fail to be evidence, one test each, each asserting the specific code.
//!
//! A refusal that cannot be named is a refusal a caller cannot act on: "it did not work" sends an operator to
//! read a log, and a code sends them to the right place. So each of these asserts the code and not merely that
//! something was refused.
//!
//! ported: artifact-manifest.schema.json (the contract's required fields and patterns),
//! contracts/retention.registry.json (the vocabulary's rules)

mod support;

use canonical_json::Value;
use evidence_manifest::sign::{sign, verify, verify_published};
use evidence_manifest::{
    Algorithm, HmacSha256, Manifest, Producer, Replica, Signature, SignatureBlock, Signer,
    verify_evidence, verify_payload,
};

use support::{KEY_ID, LOCALE, PARTICIPANT, PAYLOAD, REVIEWER, SCOPE, contract, manifest, parts};

/// Build a manifest from mutated parts and report the code.
fn build_code(edit: impl FnOnce(&mut evidence_manifest::Parts)) -> &'static str {
    let contract = contract();
    let mut parts = parts(&contract);
    edit(&mut parts);
    Manifest::new(&contract, parts)
        .expect_err("a refusal")
        .code()
}

/// Parse a mutated copy of the reference document and report the code.
fn parse_code(edit: impl FnOnce(&mut std::collections::BTreeMap<String, Value>)) -> &'static str {
    let document = support::vector("manifest.json");
    let Value::Object(mut map) = document else {
        panic!("an object");
    };
    edit(&mut map);
    Manifest::from_value(&Value::Object(map))
        .expect_err("a refusal")
        .code()
}

// --- a producer that cannot be named ---------------------------------------

// ported: artifact-manifest.schema.json ("a manifest whose producer cannot be named is not acceptable
// evidence")
#[test]
fn an_empty_participant_is_a_missing_producer() {
    assert_eq!(
        build_code(|parts| parts.producer = Producer::new("", LOCALE)),
        "missing_producer"
    );
}

#[test]
fn an_empty_runtime_locale_is_a_missing_producer() {
    assert_eq!(
        build_code(|parts| parts.producer = Producer::new(PARTICIPANT, "  ")),
        "missing_producer"
    );
}

#[test]
fn a_participant_in_another_namespace_is_refused() {
    assert_eq!(
        build_code(|parts| parts.producer = Producer::new("elsewhere:participant:gate", LOCALE)),
        "bad_participant"
    );
}

#[test]
fn a_participant_of_an_unregistered_kind_is_refused() {
    assert_eq!(
        build_code(|parts| parts.producer = Producer::new("diverge:widget:gate", LOCALE)),
        "bad_participant"
    );
}

#[test]
fn a_requester_that_is_not_a_participant_is_refused() {
    assert_eq!(
        build_code(|parts| parts.requester = Some("nobody in particular".to_owned())),
        "bad_participant"
    );
}

// --- a digest that is not a content address --------------------------------

#[test]
fn an_empty_artifact_id_is_a_missing_digest() {
    assert_eq!(
        build_code(|parts| parts.artifact_id = String::new()),
        "missing_digest"
    );
}

// ported: artifact-lifecycle.md ("the digest proves what the bytes are"; a name proves nothing)
#[test]
fn a_url_is_not_a_content_address() {
    assert_eq!(
        build_code(|parts| parts.artifact_id = "https://example.test/receipt.json".to_owned()),
        "not_content_addressed"
    );
}

#[test]
fn a_short_digest_is_not_a_content_address() {
    assert_eq!(
        build_code(|parts| parts.artifact_id = format!("artifact://sha256/{}", "a".repeat(63))),
        "not_content_addressed"
    );
}

#[test]
fn an_uppercase_digest_is_not_a_content_address() {
    assert_eq!(
        build_code(|parts| parts.artifact_id = format!("artifact://sha256/{}", "A".repeat(64))),
        "not_content_addressed",
        "hex is written lowercase so that one digest has one spelling"
    );
}

// --- a document that does not hold together -------------------------------

#[test]
fn an_empty_media_type_is_a_missing_field() {
    assert_eq!(
        build_code(|parts| parts.media_type = "  ".to_owned()),
        "missing_field"
    );
}

#[test]
fn an_empty_storage_kind_is_a_missing_field() {
    assert_eq!(
        build_code(|parts| parts.storage.kind = String::new()),
        "missing_field"
    );
}

#[test]
fn an_unrecognised_key_is_refused() {
    assert_eq!(
        parse_code(|map| {
            map.insert("signed_by".to_owned(), Value::Text("nobody".to_owned()));
        }),
        "schema_violation",
        "a field dropped on the way through cannot be verified against a tag over the original"
    );
}

#[test]
fn a_size_that_is_not_an_integer_is_refused() {
    assert_eq!(
        parse_code(|map| {
            map.insert("size_bytes".to_owned(), Value::Text("52".to_owned()));
        }),
        "schema_violation"
    );
}

#[test]
fn a_negative_size_is_refused() {
    assert_eq!(
        parse_code(|map| {
            map.insert("size_bytes".to_owned(), Value::Integer(-1));
        }),
        "schema_violation"
    );
}

#[test]
fn a_reviewer_listed_twice_is_refused() {
    assert_eq!(
        build_code(|parts| parts.reviewers = vec![REVIEWER.to_owned(), REVIEWER.to_owned()]),
        "schema_violation"
    );
}

#[test]
fn a_manifest_with_no_retention_is_refused() {
    assert_eq!(
        parse_code(|map| {
            map.remove("retention");
            map.remove("retention_window");
        }),
        "missing_field"
    );
}

#[test]
fn a_storage_signature_without_its_scope_is_refused() {
    assert_eq!(
        build_code(|parts| {
            parts.storage.signed_manifest = Some("a".repeat(64));
        }),
        "schema_violation",
        "a signature whose scope a reader must guess is decoration"
    );
}

#[test]
fn another_contracts_schema_is_refused() {
    let contract = contract();
    let mut record = manifest();
    record.schema = "example.other-manifest/v1".to_owned();
    assert_eq!(
        record.validate(&contract).expect_err("a refusal").code(),
        "unknown_schema",
        "this crate has no default schema id, so a document for another contract is not silently accepted"
    );
}

#[test]
fn a_contract_with_no_schema_id_cannot_build_a_manifest() {
    let mut contract = contract();
    contract.schema = String::new();
    let parts = parts(&contract);
    assert_eq!(
        Manifest::new(&contract, parts)
            .expect_err("a refusal")
            .code(),
        "unknown_schema"
    );
}

// --- timestamps -----------------------------------------------------------

// ported: artifact-manifest.schema.json (created_at declares format date-time, which the reference's validator
// does not enforce)
#[test]
fn a_timestamp_that_is_not_a_date_time_is_refused() {
    assert_eq!(
        build_code(|parts| parts.created_at = "yesterday".to_owned()),
        "invalid_timestamp"
    );
}

#[test]
fn a_date_that_does_not_exist_is_refused() {
    assert_eq!(
        build_code(|parts| parts.created_at = "2026-02-30T00:00:00Z".to_owned()),
        "invalid_timestamp"
    );
}

#[test]
fn a_time_that_does_not_exist_is_refused() {
    assert_eq!(
        build_code(|parts| parts.created_at = "2026-09-22T25:00:00Z".to_owned()),
        "invalid_timestamp"
    );
}

#[test]
fn a_replica_whose_verification_time_is_not_a_timestamp_is_refused() {
    assert_eq!(
        Replica::new("workstation-filesystem", "/srv/evidence/0002.json", "soon")
            .expect_err("a refusal")
            .code(),
        "invalid_timestamp",
        "an unverified copy is a hope, so its verified_at has to be a time"
    );
}

#[test]
fn a_replica_with_no_vessel_is_refused() {
    assert_eq!(
        Replica::new("", "/srv/evidence/0002.json", "2026-09-22T10:05:00Z")
            .expect_err("a refusal")
            .code(),
        "missing_field"
    );
}

// --- the signature check --------------------------------------------------

// ported: artifact-lifecycle.md ("No edits after signing")
#[test]
fn a_tampered_manifest_does_not_verify() {
    let record = manifest();
    let block = sign(&record, &support::signer(), KEY_ID, SCOPE).expect("a block");
    let mut tampered = record.clone();
    tampered.media_type = "application/octet-stream".to_owned();
    assert_eq!(
        verify(
            &tampered,
            &block,
            &support::signer(),
            &support::policy(),
            &contract()
        )
        .expect_err("a refusal")
        .code(),
        "bad_signature"
    );
}

#[test]
fn a_signature_from_another_key_does_not_verify() {
    let record = manifest();
    let other = HmacSha256::new(b"another key's material, the same length").expect("a key");
    let block = sign(&record, &other, KEY_ID, SCOPE).expect("a block");
    assert_eq!(
        verify(
            &record,
            &block,
            &support::signer(),
            &support::policy(),
            &contract()
        )
        .expect_err("a refusal")
        .code(),
        "bad_signature"
    );
}

#[test]
fn a_block_with_no_key_id_is_refused() {
    let record = manifest();
    let tag = support::signer()
        .sign(KEY_ID, &record.canonical().expect("bytes"))
        .expect("a tag");
    let block = SignatureBlock::new(String::new(), tag, SCOPE, Algorithm::HmacSha256);
    assert_eq!(
        verify(
            &record,
            &block,
            &support::signer(),
            &support::policy(),
            &contract()
        )
        .expect_err("a refusal")
        .code(),
        "bad_signature"
    );
}

#[test]
fn an_unknown_algorithm_text_is_refused() {
    assert_eq!(
        Algorithm::parse("sha1").expect_err("a refusal").code(),
        "unknown_algorithm"
    );
    assert_eq!(
        Algorithm::parse("hs256").expect_err("a refusal").code(),
        "unknown_algorithm",
        "an unknown algorithm must never fall back to the one that is implemented"
    );
}

#[test]
fn a_block_that_declares_another_algorithm_is_refused() {
    let block = SignatureBlock::from_value(
        &canonical_json::from_json(&format!(
            r#"{{"type": "sha1", "key_id": "{KEY_ID}", "value": "{}", "signed_what": "{SCOPE}"}}"#,
            "a".repeat(64)
        ))
        .expect("json"),
    )
    .expect_err("a refusal");
    assert_eq!(block.code(), "unknown_algorithm");
}

#[test]
fn another_scope_is_refused() {
    let record = manifest();
    let block = sign(&record, &support::signer(), KEY_ID, "another-rule/v1").expect("a block");
    assert_eq!(
        verify(
            &record,
            &block,
            &support::signer(),
            &support::policy(),
            &contract()
        )
        .expect_err("a refusal")
        .code(),
        "unknown_scope",
        "refusing to guess at the canonical form is the point"
    );
}

#[test]
fn a_manifest_with_no_published_signature_is_refused() {
    assert_eq!(
        verify_published(
            &manifest(),
            &support::signer(),
            &support::policy(),
            &contract()
        )
        .expect_err("a refusal")
        .code(),
        "missing_signature"
    );
}

#[test]
fn an_empty_published_signature_is_a_missing_signature() {
    let mut record = manifest();
    record.storage.signed_manifest = Some("   ".to_owned());
    record.storage.signed_what = Some(SCOPE.to_owned());
    assert_eq!(
        record.published_signature().expect_err("a refusal").code(),
        "missing_signature",
        "a manifest that looks signed and is not is worse than one that admits it is unsigned"
    );
}

#[test]
fn a_published_signature_that_is_not_hex_is_refused() {
    let mut record = manifest();
    record.storage.signed_manifest = Some("not-a-tag".to_owned());
    record.storage.signed_what = Some(SCOPE.to_owned());
    assert_eq!(
        verify_published(&record, &support::signer(), &support::policy(), &contract())
            .expect_err("a refusal")
            .code(),
        "bad_signature"
    );
}

#[test]
fn a_reduced_signature_is_refused() {
    assert_eq!(
        Signature::parse("1234").expect_err("a refusal").code(),
        "bad_signature"
    );
}

#[test]
fn an_empty_key_is_refused() {
    assert_eq!(
        HmacSha256::new(&[]).expect_err("a refusal").code(),
        "missing_key"
    );
}

#[test]
fn a_block_that_is_not_an_object_is_malformed() {
    let value = canonical_json::from_json(r#""a tag, honestly""#).expect("json");
    assert_eq!(
        SignatureBlock::from_value(&value)
            .expect_err("a refusal")
            .code(),
        "malformed_payload"
    );
}

#[test]
fn a_block_without_its_scope_is_malformed() {
    let value = canonical_json::from_json(&format!(
        r#"{{"type": "hmac-sha256", "key_id": "{KEY_ID}", "value": "{}"}}"#,
        "a".repeat(64)
    ))
    .expect("json");
    assert_eq!(
        SignatureBlock::from_value(&value)
            .expect_err("a refusal")
            .code(),
        "malformed_payload"
    );
}

// --- the payload check ----------------------------------------------------

// ported: artifact-lifecycle.md ("is the payload actually that payload? sha256sum <payload>")
#[test]
fn a_payload_that_does_not_hash_to_the_cited_digest_is_refused() {
    assert_eq!(
        verify_payload(&manifest(), &contract(), b"other bytes entirely")
            .expect_err("a refusal")
            .code(),
        "payload_digest_mismatch"
    );
}

#[test]
fn a_payload_of_the_wrong_length_is_refused() {
    let mut record = manifest();
    record.size_bytes += 1;
    let refusal = verify_payload(&record, &contract(), PAYLOAD).expect_err("a refusal");
    assert_eq!(refusal.code(), "payload_size_mismatch");
}

#[test]
fn a_manifest_with_no_digest_cannot_be_checked_for_its_payload() {
    let mut record = manifest();
    record.artifact_id = String::new();
    assert_eq!(
        verify_payload(&record, &contract(), PAYLOAD)
            .expect_err("a refusal")
            .code(),
        "missing_digest"
    );
}

// --- the two checks stay apart -------------------------------------------

// The separation runs both ways: the payload check reads no signature, so a manifest edited after signing
// still has its payload verified, and the fault is reported as a signature failure rather than as a payload
// problem.
#[test]
fn the_payload_check_does_not_read_the_signature() {
    let mut tampered = manifest();
    tampered.notes = Some("edited after signing".to_owned());
    verify_payload(&tampered, &contract(), PAYLOAD)
        .expect("the bytes are still the bytes the manifest cites");
}

// The fault decides the code: a rotted payload is not a bad signature, and a forged manifest is not a payload
// problem. One code for both would send a reader to the wrong system.
#[test]
fn the_two_checks_report_the_fault_that_actually_happened() {
    let record = manifest();
    let block = sign(&record, &support::signer(), KEY_ID, SCOPE).expect("a block");

    let mut tampered = record.clone();
    tampered.notes = Some("something else entirely".to_owned());
    assert_eq!(
        verify_evidence(
            &tampered,
            &block,
            &support::signer(),
            &support::policy(),
            &contract(),
            PAYLOAD
        )
        .expect_err("a refusal")
        .code(),
        "bad_signature"
    );

    assert_eq!(
        verify_evidence(
            &record,
            &block,
            &support::signer(),
            &support::policy(),
            &contract(),
            b"rotted"
        )
        .expect_err("a refusal")
        .code(),
        "payload_digest_mismatch"
    );

    verify_evidence(
        &record,
        &block,
        &support::signer(),
        &support::policy(),
        &contract(),
        PAYLOAD,
    )
    .expect("the fixture verifies");
}
