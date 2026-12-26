//! What a conforming manifest is, and what its canonical bytes look like.
//!
//! ported: artifact-manifest.schema.json (the field set), artifact-lifecycle.md (order of operations: write
//! every field, declare the scope, canonicalise, then sign)

mod support;

use canonical_json::Value;
use evidence_manifest::sign::sign;
use evidence_manifest::{Manifest, Retention, Signer};

use support::{
    ARTIFACT_ID, CREATED_AT, LOCALE, NOTES, PARTICIPANT, PAYLOAD, REQUESTER, REVIEWER, SCHEMA,
    SCOPE, SOURCE_EVENT, VERIFIED_AT, contract, manifest, parts, table,
};

// ported: artifact-manifest.schema.json (a document with every required field is the conforming case)
#[test]
fn a_conforming_manifest_carries_every_required_part() {
    let record = manifest();
    assert_eq!(record.schema, SCHEMA);
    assert_eq!(record.artifact_id, ARTIFACT_ID);
    assert_eq!(record.media_type, "application/json");
    assert_eq!(
        record.size_bytes,
        u64::try_from(PAYLOAD.len()).expect("a small payload")
    );
    assert_eq!(record.producer.participant_id, PARTICIPANT);
    assert_eq!(record.producer.runtime_locale, LOCALE);
    assert_eq!(record.requester.as_deref(), Some(REQUESTER));
    assert_eq!(record.reviewers, vec![REVIEWER.to_owned()]);
    assert_eq!(record.source_event.as_deref(), Some(SOURCE_EVENT));
    assert_eq!(record.retention.name(), "for-checking");
    assert_eq!(record.retention.window(), Some("indefinite"));
    assert!(record.retention.is_classed());
    assert_eq!(record.storage.replicas.len(), 1);
    assert_eq!(record.storage.replicas[0].verified_at, VERIFIED_AT);
    assert_eq!(record.notes.as_deref(), Some(NOTES));
    record.validate(&contract()).expect("it conforms");
}

// ported: artifact-manifest.schema.json (artifact_id is the digest, unwrapped and self-verifying)
#[test]
fn the_digest_is_the_content_address_not_a_name() {
    let record = manifest();
    assert_eq!(
        record.digest(&contract().address).expect("a digest"),
        ARTIFACT_ID.trim_start_matches("artifact://sha256/")
    );
}

#[test]
fn the_canonical_form_is_sorted_and_compact() {
    let canonical = manifest().canonical().expect("bytes");
    let text = String::from_utf8(canonical).expect("utf-8");
    assert!(text.starts_with('{'), "{text}");
    assert!(
        !without_strings(&text).contains(char::is_whitespace),
        "no insignificant whitespace outside string values: {text}"
    );
    // `artifact_id` sorts before `created_at` in ASCII byte order, and the signature field is absent.
    let artifact = text.find("\"artifact_id\"").expect("a key");
    let created = text.find("\"created_at\"").expect("a key");
    assert!(artifact < created, "keys are sorted: {text}");
    assert!(!text.contains("signed_manifest"), "{text}");
}

/// Everything outside the string literals, so a colon inside a note is not mistaken for a separator.
fn without_strings(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut escaped = false;
    let mut in_string = false;
    for character in text.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }
        if character == '"' {
            in_string = true;
            continue;
        }
        out.push(character);
    }
    out
}

#[test]
fn a_manifest_round_trips_through_its_wire_shape() {
    let record = manifest();
    let wire = record.to_value();
    assert!(matches!(wire, Value::Object(_)));
    let read = Manifest::from_value(&wire).expect("a parseable manifest");
    assert_eq!(read, record);
    assert_eq!(
        read.canonical().expect("bytes"),
        record.canonical().expect("bytes")
    );
}

// ported: docs/canonicalization.md (a signature cannot be inside what it signs)
#[test]
fn publishing_the_signature_inside_the_document_does_not_move_the_bytes() {
    let record = manifest();

    // Declare the scope first: only `storage.signed_manifest` is excluded from the bytes, so the scope it
    // declares is inside them. That is the order the lifecycle names, and the reason it names it.
    let mut scoped = record.clone();
    scoped.storage.signed_what = Some(SCOPE.to_owned());
    let scoped_bytes = scoped.canonical().expect("bytes");
    assert_ne!(
        scoped_bytes,
        record.canonical().expect("bytes"),
        "the scope is inside the signed bytes"
    );

    let tag = support::signer()
        .sign(support::KEY_ID, &scoped_bytes)
        .expect("a tag");
    let mut published = scoped.clone();
    published.storage.signed_manifest = Some(tag.as_str().to_owned());
    assert_eq!(
        published.canonical().expect("bytes"),
        scoped_bytes,
        "the tag itself is excluded"
    );

    // A document that carries its own signature verifies through that field, which is the shape the reference
    // ships and the reason the exclusion exists.
    evidence_manifest::sign::verify_published(
        &published,
        &support::signer(),
        &support::policy(),
        &contract(),
    )
    .expect("the published signature covers the published document");
}

// ported: artifact-lifecycle.md ("No edits after signing")
#[test]
fn an_edit_after_signing_moves_the_bytes() {
    let record = manifest();
    let block = sign(&record, &support::signer(), support::KEY_ID, SCOPE).expect("a block");
    let mut edited = record.clone();
    edited.notes = Some(format!("{NOTES} (edited)"));
    assert_ne!(
        edited.canonical().expect("bytes"),
        record.canonical().expect("bytes")
    );
    assert_eq!(
        evidence_manifest::sign::verify(
            &edited,
            &block,
            &support::signer(),
            &support::policy(),
            &contract(),
        )
        .expect_err("a refusal")
        .code(),
        "bad_signature"
    );
}

// ported: artifact-manifest.schema.json (a document read from a producer is the same manifest)
#[test]
fn a_manifest_reads_from_the_reference_document() {
    let document = support::vector("manifest.json");
    let read = Manifest::from_value(&document).expect("a parseable manifest");
    assert_eq!(read, manifest());
    assert_eq!(read.created_at, CREATED_AT);
    read.validate(&contract()).expect("it conforms");
}

// ported: contracts/retention.registry.json ("review-required is not a class and is deliberately not one")
#[test]
fn the_marker_is_recorded_as_unclassed_with_no_window() {
    let contract = contract();
    let unclassed = Retention::assign(&contract.retention, "review-required").expect("the marker");
    assert!(!unclassed.is_classed());
    assert!(unclassed.window().is_none());

    let mut parts = parts(&contract);
    parts.retention = unclassed;
    let record =
        Manifest::new(&contract, parts).expect("an unclassified manifest is still a manifest");
    let wire = record.to_value();
    let Value::Object(map) = &wire else {
        panic!("an object");
    };
    assert!(map.contains_key("retention"));
    assert!(
        !map.contains_key("retention_window"),
        "the marker records no window: {wire:?}"
    );
}

// ported: contracts/retention.registry.json (R3: the instance carries the window, the class the default)
#[test]
fn a_window_that_departs_from_the_class_default_is_recorded() {
    let contract = contract();
    let deviation =
        Retention::assign_with_window(&contract.retention, "for-checking", "until-review-2031")
            .expect("a recorded deviation");
    assert!(deviation.is_classed());
    assert_eq!(deviation.window(), Some("until-review-2031"));

    let mut parts = parts(&contract);
    parts.retention = deviation;
    let record = Manifest::new(&contract, parts).expect("a manifest with a recorded window");
    let Value::Object(map) = record.to_value() else {
        panic!("an object");
    };
    assert_eq!(
        map.get("retention_window"),
        Some(&Value::Text("until-review-2031".to_owned()))
    );
}

#[test]
fn the_recorded_size_is_written_as_an_integer() {
    let Value::Object(map) = manifest().to_value() else {
        panic!("an object");
    };
    assert_eq!(
        map.get("size_bytes"),
        Some(&Value::Integer(52)),
        "a size is an integer, and 52 fits in one"
    );
}

#[test]
fn the_marker_and_a_class_both_survive_a_wire_round_trip() {
    let contract = contract();
    let mut parts = parts(&contract);
    parts.retention =
        Retention::assign(&contract.retention, "review-required").expect("the marker");
    let record = Manifest::new(&contract, parts).expect("a manifest");
    let read = Manifest::from_value(&record.to_value()).expect("a parseable manifest");
    assert_eq!(read, record);
    assert!(!read.retention.is_classed());
}

#[test]
fn the_table_the_contract_carries_is_the_one_the_vectors_ship() {
    // The contract's vocabulary is data, so the only way to know it is right is to compare it with the
    // document it was loaded from.
    let table = table();
    assert_eq!(table.registry(), "example.retention/v1");
    assert_eq!(table.version(), Some("1.0.0"));
    assert_eq!(table.classes().count(), 4);
}
