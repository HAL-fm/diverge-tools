//! The port against the reference implementation's own answers.
//!
//! `scripts/ref-evidence-manifest.py` computes the canonical bytes with `scripts/ref-canonical.py` -- which is
//! the reference validator's `canonical_bytes`, copied verbatim -- the digest with `hashlib.sha256`, and the tag
//! with `hmac.new(..., hashlib.sha256)`. None of those three is this crate, which is the point: a vector is a
//! claim two implementations can disagree about.
//!
//! Regenerate with:
//!     python3 scripts/ref-evidence-manifest.py > crates/evidence-manifest/tests/vectors/reference.json

mod support;

use canonical_json::Value;
use evidence_manifest::{Signer, digest_of};
use sha2::{Digest, Sha256};

use support::{ARTIFACT_ID, PAYLOAD, SCOPE, contract, manifest, table};

fn vectors() -> Value {
    support::vector("reference.json")
}

fn case<'a>(vectors: &'a Value, name: &str) -> &'a Value {
    let Value::Object(map) = vectors else {
        panic!("an object");
    };
    let Some(Value::Array(cases)) = map.get("cases") else {
        panic!("a case list");
    };
    cases
        .iter()
        .find(|entry| {
            entry
                .as_object()
                .and_then(|entry| entry.get("case"))
                .is_some_and(|case| *case == Value::Text(name.to_owned()))
        })
        .unwrap_or_else(|| panic!("the reference has no case {name:?}"))
}

fn text<'a>(case: &'a Value, field: &str) -> &'a str {
    match case.as_object().and_then(|map| map.get(field)) {
        Some(Value::Text(text)) => text,
        other => panic!("{field} is not a string: {other:?}"),
    }
}

fn hex_sha256(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// The bytes a signature covers, as text, so a mismatch prints both answers.
fn canonical_text(record: &evidence_manifest::Manifest) -> String {
    String::from_utf8(record.canonical().expect("bytes")).expect("utf-8")
}

#[test]
fn the_port_reproduces_the_reference_canonical_bytes() {
    let vectors = vectors();
    let entry = case(&vectors, "the_canonical_bytes");
    let bytes = manifest().canonical().expect("bytes");
    assert_eq!(
        String::from_utf8(bytes.clone()).expect("utf-8"),
        text(entry, "canonical"),
        "the bytes a signature would cover"
    );
    assert_eq!(
        hex_sha256(&bytes),
        text(entry, "canonical_sha256"),
        "the digest of those bytes"
    );
    let Some(Value::Integer(length)) = entry.as_object().and_then(|map| map.get("canonical_bytes"))
    else {
        panic!("a length");
    };
    assert_eq!(
        u64::try_from(bytes.len()).expect("a small document"),
        u64::try_from(*length).expect("a positive length")
    );
}

#[test]
fn the_port_produces_the_reference_tag() {
    let vectors = vectors();
    let entry = case(&vectors, "the_signature_tag");
    let record = manifest();
    let block = evidence_manifest::sign::sign(
        &record,
        &support::signer(),
        text(entry, "key_id"),
        support::SCOPE,
    )
    .expect("a block");
    assert_eq!(block.value.as_str(), text(entry, "tag"));
    assert_eq!(block.signed_what, text(entry, "signed_what"));
    assert_eq!(block.algorithm.to_string(), "hmac-sha256");
}

// The reference canonicalises the scoped document and inserts a tag over those bytes; the two agree. That is
// the whole reason a document may carry its own signature, and it is recorded rather than assumed.
#[test]
fn the_port_reproduces_the_reference_exclusion_claim() {
    let vectors = vectors();
    let entry = case(&vectors, "the_signature_field_is_excluded");
    let mut record = manifest();
    record.storage.signed_what = Some(SCOPE.to_owned());
    let scoped = canonical_text(&record);
    assert_eq!(scoped, text(entry, "scoped_canonical"));

    let tag = support::signer()
        .sign(support::KEY_ID, scoped.as_bytes())
        .expect("a tag");
    record.storage.signed_manifest = Some(tag.as_str().to_owned());
    assert_eq!(canonical_text(&record), scoped);

    assert_eq!(
        entry.as_object().and_then(|map| map.get("equal")),
        Some(&Value::Bool(true)),
        "the reference found the bytes unchanged"
    );
}

#[test]
fn the_port_matches_the_reference_payload_digest() {
    let vectors = vectors();
    let entry = case(&vectors, "the_payload_digest");
    assert_eq!(
        String::from_utf8(PAYLOAD.to_vec()).expect("utf-8"),
        text(entry, "payload")
    );
    assert_eq!(digest_of(PAYLOAD), text(entry, "digest"));
    assert!(
        ARTIFACT_ID.ends_with(text(entry, "digest")),
        "the fixture's artifact id is the digest of the fixture payload"
    );
    assert_eq!(
        manifest().digest(&contract().address).expect("a digest"),
        text(entry, "digest")
    );
}

// ported: docs/canonicalization.md (the rule normalises a typed timestamp; a string is never touched)
#[test]
fn the_reference_records_that_a_string_timestamp_is_not_normalised() {
    let vectors = vectors();
    let entry = case(&vectors, "a_string_timestamp_keeps_its_spelling");
    assert_eq!(
        entry.as_object().and_then(|map| map.get("equal")),
        Some(&Value::Bool(false)),
        "a quoted timestamp is a string, and strings are left alone"
    );

    // The port keeps the spelling the producer wrote, which is what makes the bytes reproducible.
    let record = manifest();
    assert!(
        canonical_text(&record).contains("2026-09-22T12:00:00+02:00"),
        "the offset survives into the canonical bytes"
    );

    // A loader that typed the scalar as a timestamp gets the normalised form, which is the only form a
    // verifier reading a typed document can reproduce.
    assert_eq!(
        evidence_manifest::time::normalise("2026-09-22T12:00:00+02:00").expect("a timestamp"),
        "2026-09-22T10:00:00Z"
    );
}

#[test]
fn the_port_reads_the_reference_vocabulary() {
    let vectors = vectors();
    let entry = case(&vectors, "the_retention_table");
    let table = table();
    assert_eq!(table.registry(), text(entry, "registry"));
    assert_eq!(table.version(), Some(text(entry, "version")));

    let Some(Value::Object(names)) = entry.as_object().and_then(|map| map.get("names")) else {
        panic!("a name table");
    };
    assert!(!names.is_empty(), "the reference answered no questions");
    for (name, answer) in names {
        let expected = match answer {
            Value::Text(text) => text.as_str(),
            other => panic!("an answer is not a string: {other:?}"),
        };
        let observed = match table.resolve(name) {
            Ok(evidence_manifest::Assignment::Class(_)) => "class",
            Ok(evidence_manifest::Assignment::Unclassed(_)) => "marker",
            Err(_) => "unregistered",
        };
        assert_eq!(observed, expected, "{name}");
    }

    let Some(Value::Object(windows)) = entry.as_object().and_then(|map| map.get("windows")) else {
        panic!("a window table");
    };
    for (name, window) in windows {
        let Value::Text(window) = window else {
            panic!("a window is not a string");
        };
        assert_eq!(
            table.class(name).expect("a class").default_window,
            *window,
            "{name}"
        );
    }
}

#[test]
fn the_vector_file_records_every_case_it_ships() {
    let vectors = vectors();
    let Value::Object(map) = &vectors else {
        panic!("an object");
    };
    let Some(Value::Array(cases)) = map.get("cases") else {
        panic!("a case list");
    };
    let Some(Value::Integer(count)) = map.get("case_count") else {
        panic!("a case count");
    };
    assert_eq!(
        i64::try_from(cases.len()).expect("a small list"),
        *count,
        "the recorded count moved"
    );
    for required in [
        "the_canonical_bytes",
        "the_signature_tag",
        "the_payload_digest",
        "a_string_timestamp_keeps_its_spelling",
        "the_signature_field_is_excluded",
        "the_retention_table",
    ] {
        assert!(
            cases.iter().any(|entry| {
                entry
                    .as_object()
                    .and_then(|entry| entry.get("case"))
                    .is_some_and(|case| *case == Value::Text(required.to_owned()))
            }),
            "{required} is missing"
        );
    }
}
