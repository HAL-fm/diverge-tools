//! Signing, verification, and the fail-closed edges of both.
//!
//! Ported from `tests/test_events.py::TestCloudEventsEnvelope` (the round trip, the wrong key, the
//! tampered envelope, the failed signature) and `TestSigningSink` (the record that verifies, the
//! append-only order).

mod support;

use canonical_json::Value;
use cloudevent_sign::envelope::Envelope;
use cloudevent_sign::{
    Algorithm, Error, FixedClock, HmacSha256, Record, Signature, Signer, Verifier,
};

use support::{FixedId, KeylessSigner, created, failed, spec};

const EPOCH: i64 = 1_767_225_600;
/// Zero entropy on purpose: the leak scan has nothing to find, and the pattern still matches.
fn key() -> Vec<u8> {
    vec![b'k'; 32]
}

fn signer() -> HmacSha256 {
    HmacSha256::new(&key()).expect("a key with bytes in it")
}

// ported: tests/test_events.py::TestCloudEventsEnvelope::test_sign_and_verify_roundtrip
#[test]
fn sign_and_verify_roundtrip() {
    let record = Record::sign(
        &created(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed"),
        &signer(),
    )
    .expect("a signed record");
    record.verify(&signer()).expect("the signature verifies");
}

// ported: tests/test_events.py::TestCloudEventsEnvelope::test_verify_rejects_a_wrong_key
#[test]
fn a_wrong_key_is_refused() {
    let record = Record::sign(
        &created(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed"),
        &signer(),
    )
    .expect("a signed record");
    let other = HmacSha256::new(&[b'm'; 32]).expect("a key");
    assert_eq!(record.verify(&other), Err(Error::Mismatch));
}

// ported: tests/test_events.py::TestCloudEventsEnvelope::test_verify_rejects_a_tampered_envelope
#[test]
fn a_tampered_envelope_is_refused() {
    let record = Record::sign(
        &failed(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed"),
        &signer(),
    )
    .expect("a signed record");

    // The outcome flipped on the wire, the tag left alone.
    let mut tampered = record.clone();
    let mut data = tampered
        .envelope
        .data
        .as_ref()
        .and_then(Value::as_object)
        .expect("data is an object")
        .clone();
    data.insert("outcome".to_owned(), Value::Text("ok".to_owned()));
    tampered.envelope.data = Some(Value::Object(data));
    assert_eq!(tampered.verify(&signer()), Err(Error::Mismatch));

    // The subject moved, which is a different routing decision.
    let mut tampered = record.clone();
    tampered.envelope.subject = Some("another.procedure".to_owned());
    assert_eq!(tampered.verify(&signer()), Err(Error::Mismatch));

    // An attribute added: a signature that did not cover the whole attribute set would pass.
    let mut tampered = record;
    tampered
        .envelope
        .extensions
        .insert("traceparent".to_owned(), Value::Text("injected".to_owned()));
    assert_eq!(tampered.verify(&signer()), Err(Error::Mismatch));
}

// ported: tests/test_events.py::TestTransitSigning::test_a_failed_signature_writes_no_line
#[test]
fn a_signer_that_cannot_sign_produces_no_record() {
    // There is no unsigned path through `Record`: the only way to have one is to have a tag.
    assert_eq!(
        Record::sign(
            &created(),
            &spec(),
            &FixedClock(EPOCH),
            &FixedId("fixed"),
            &KeylessSigner
        ),
        Err(Error::Key)
    );
}

// ported: tests/test_events.py::TestSigningSink::test_signing_sink_writes_verifiable_signed_envelopes
#[test]
fn a_signed_record_round_trips_through_one_line() {
    let record = Record::sign(
        &created(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed"),
        &signer(),
    )
    .expect("a signed record");
    let line = record.to_json().expect("a line");

    assert_eq!(line.split('\n').count(), 1, "{line}");
    let parsed = Record::from_json(&line).expect("a parsed record");
    assert_eq!(parsed, record);
    parsed
        .verify(&signer())
        .expect("the parsed record verifies");
    assert_eq!(parsed.envelope.kind, "tenant.namespace.created");
    assert_eq!(parsed.envelope.id, "fixed");
}

// ported: tests/test_events.py::TestSigningSink::test_signing_sink_feed_is_append_only
#[test]
fn records_keep_their_order_through_the_line_format() {
    let first = Record::sign(
        &created(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("one"),
        &signer(),
    )
    .expect("a record");
    let second = Record::sign(
        &failed(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("two"),
        &signer(),
    )
    .expect("a record");
    let lines = [
        first.to_json().expect("a line"),
        second.to_json().expect("a line"),
    ];
    let read: Vec<Record> = lines
        .iter()
        .map(|line| Record::from_json(line).expect("a parsed record"))
        .collect();
    assert_eq!(read[0].envelope.id, "one");
    assert_eq!(read[1].envelope.id, "two");
    assert_ne!(read[0].signature, read[1].signature);
}

#[test]
fn an_empty_key_is_refused() {
    // HMAC over an empty key is a perfectly valid tag over a key the whole world knows.
    assert!(matches!(HmacSha256::new(&[]), Err(Error::Key)));
}

#[test]
fn an_unknown_algorithm_is_refused() {
    assert_eq!(
        Algorithm::parse("hmac-sha256").expect("known"),
        Algorithm::HmacSha256
    );
    assert_eq!(
        Algorithm::parse("HMAC-SHA256").expect("case is transport"),
        Algorithm::HmacSha256
    );
    for name in ["sha1", "md5", "hs256", "ed25519", "hmac-sha512", ""] {
        assert!(
            matches!(Algorithm::parse(name), Err(Error::Algorithm(_))),
            "{name} was accepted"
        );
    }
}

#[test]
fn a_malformed_tag_is_refused() {
    for text in [
        "",
        "abc",
        &"7".repeat(63),
        &"7".repeat(65),
        &format!("{}z", "7".repeat(63)),
    ] {
        assert!(
            matches!(Signature::parse(text), Err(Error::Signature(_))),
            "{text}"
        );
    }
    assert!(Signature::parse(&"7".repeat(64)).is_ok());
}

#[test]
fn a_tag_is_compared_as_bytes_not_as_text() {
    // Uppercase hex is the same tag. A comparison on the text would refuse a tag that an intermediate
    // system re-cased; a comparison on bytes accepts it.
    let record = Record::sign(
        &created(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed"),
        &signer(),
    )
    .expect("a signed record");
    let upper = record.signature.as_str().to_uppercase();
    let reparsed = Signature::parse(&upper).expect("uppercase hex is hex");
    assert_eq!(reparsed.as_str(), record.signature.as_str());
    assert_eq!(reparsed.to_bytes(), record.signature.to_bytes());

    let mut recased = record;
    recased.signature = reparsed;
    recased.verify(&signer()).expect("the same tag verifies");
}

#[test]
fn a_reordered_line_still_verifies_but_is_not_canonical() {
    // The tag covers the canonical bytes of the parsed envelope, so a reflowed line verifies. A caller that
    // needs the stronger property — the bytes it received are the bytes that were signed — asks for it
    // separately, and this test is why the two are different questions.
    let record = Record::sign(
        &created(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed"),
        &signer(),
    )
    .expect("a signed record");
    let canonical = record.to_json().expect("a line");
    let reordered = format!(
        "{{ \"signature\" : \"{}\" , \"envelope\" : {} }}",
        record.signature,
        {
            let value = record.envelope.to_value();
            canonical_json::canonical_string(&value).expect("canonical")
        }
    );

    let parsed = Record::from_json(&reordered).expect("a parsed record");
    parsed
        .verify(&signer())
        .expect("the content is unchanged, so the tag covers it");
    assert!(!parsed.is_canonical_text(&reordered).expect("compared"));
    assert!(parsed.is_canonical_text(&canonical).expect("compared"));
}

#[test]
fn a_line_that_is_not_a_record_is_refused() {
    assert!(matches!(
        Record::from_json("not json"),
        Err(Error::Canonical(_))
    ));
    assert!(matches!(Record::from_json("[]"), Err(Error::Shape(_))));
    assert!(matches!(
        Record::from_json(r#"{"envelope": {}}"#),
        Err(Error::Shape(_))
    ));
}

#[test]
fn a_record_with_an_extra_field_is_refused() {
    // A record is exactly two fields. Accepting a third would let a sender attach a field a consumer
    // might read while the signature covers nothing of it.
    let record = Record::sign(
        &created(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed"),
        &signer(),
    )
    .expect("a signed record");
    let line = record.to_json().expect("a line");
    let widened = line.replacen('{', "{\"note\":\"extra\",", 1);
    assert!(matches!(Record::from_json(&widened), Err(Error::Shape(_))));
}

#[test]
fn a_record_whose_envelope_is_malformed_is_refused_before_it_is_verified() {
    let record = Record::sign(
        &created(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed"),
        &signer(),
    )
    .expect("a signed record");
    let line = record.to_json().expect("a line");
    // Drop the required `type` attribute: the record must not reach a comparison.
    let envelope = record.envelope.to_value();
    let Value::Object(mut map) = envelope else {
        panic!("an envelope is an object");
    };
    map.remove("type");
    let broken = format!(
        "{{\"envelope\":{},\"signature\":\"{}\"}}",
        canonical_json::canonical_string(&Value::Object(map)).expect("canonical"),
        record.signature
    );
    assert_ne!(line, broken);
    assert!(matches!(
        Record::from_json(&broken),
        Err(Error::Attribute { name: "type", .. })
    ));
}

#[test]
fn a_signature_that_is_not_64_hex_is_refused_when_the_line_is_read() {
    let record = Record::sign(
        &created(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed"),
        &signer(),
    )
    .expect("a signed record");
    let line = record.to_json().expect("a line");
    let truncated = line.replace(record.signature.as_str(), "deadbeef");
    assert!(matches!(
        Record::from_json(&truncated),
        Err(Error::Signature(_))
    ));
}

#[test]
fn the_algorithm_a_signer_reports_is_the_one_it_signs_with() {
    assert_eq!(signer().algorithm(), Algorithm::HmacSha256);
    assert_eq!(signer().algorithm().as_str(), "hmac-sha256");
    assert_eq!(signer().algorithm().to_string(), "hmac-sha256");
}

#[test]
fn an_envelope_parsed_from_bytes_verifies_against_the_same_tag() {
    // The verifier's whole job: take what a transport delivered, canonicalise it, and compare. No part of
    // the tag depends on the text the envelope arrived in.
    let record = Record::sign(
        &failed(),
        &spec(),
        &FixedClock(EPOCH),
        &FixedId("fixed"),
        &signer(),
    )
    .expect("a signed record");
    let text = canonical_json::canonical_string(&record.envelope.to_value()).expect("canonical");
    let value = canonical_json::from_json(&text).expect("json");
    let reparsed = Envelope::parse(&value).expect("an envelope");
    signer()
        .verify(&reparsed.canonical().expect("bytes"), &record.signature)
        .expect("the tag covers these bytes");
}
