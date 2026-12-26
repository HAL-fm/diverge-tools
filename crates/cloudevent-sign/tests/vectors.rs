//! The port against the reference's own bytes.
//!
//! `scripts/ref-cloudevent.py` carries the reference functions copied unchanged and emits these vectors:
//! the canonical bytes, the HMAC tag, and the feed line, for a fixture whose clock and id are pinned. A
//! hand-written expectation would test the port against itself; this tests it against the code it was
//! ported from.
//!
//! Regenerate with:
//!     python3 scripts/ref-cloudevent.py --emit-dir crates/cloudevent-sign/tests/vectors

use std::collections::BTreeMap;

use canonical_json::Value;
use cloudevent_sign::{
    Event, FixedClock, HmacSha256, Outcome, Record, Signature, Signer, Spec, envelope,
};

use cloudevent_sign::IdSource;

struct FixedId(String);

impl IdSource for FixedId {
    fn next_id(&self) -> String {
        self.0.clone()
    }
}

fn vector(name: &str) -> Value {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors/");
    let text = std::fs::read_to_string(format!("{path}{name}.json"))
        .unwrap_or_else(|error| panic!("read {name}.json: {error}"));
    canonical_json::from_json(&text).unwrap_or_else(|error| panic!("parse {name}.json: {error}"))
}

fn field<'a>(value: &'a Value, key: &str) -> &'a Value {
    value
        .as_object()
        .unwrap_or_else(|| panic!("vector is an object"))
        .get(key)
        .unwrap_or_else(|| panic!("vector has {key}"))
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    match field(value, key) {
        Value::Text(text) => text,
        other => panic!("{key} is not text: {other:?}"),
    }
}

fn integer(value: &Value, key: &str) -> i64 {
    match field(value, key) {
        Value::Integer(number) => *number,
        other => panic!("{key} is not an integer: {other:?}"),
    }
}

fn event_of(vector: &Value) -> Event {
    let fixture = field(vector, "fixture")
        .as_object()
        .expect("the fixture is an object")
        .clone();
    let text_of = |key: &str| -> String {
        match fixture.get(key) {
            Some(Value::Text(text)) => text.clone(),
            other => panic!("fixture.{key} is not text: {other:?}"),
        }
    };
    let detail = match fixture.get("detail") {
        Some(Value::Text(text)) => Some(text.clone()),
        Some(Value::Null) | None => None,
        other => panic!("fixture.detail is neither text nor null: {other:?}"),
    };
    let mut data = BTreeMap::new();
    if let Some(Value::Object(map)) = fixture.get("data") {
        data = map.clone();
    }
    Event {
        name: text_of("name"),
        outcome: Outcome::parse(&text_of("outcome")).expect("a known outcome"),
        tenant: text_of("tenant"),
        system: text_of("system"),
        procedure: text_of("procedure"),
        detail,
        data,
    }
}

fn spec_of(vector: &Value) -> Spec {
    // The vector's source is `/<prefix>/<tenant>/<system>`; the prefix is derived from it so the vector
    // exercises the port's own derivation rather than a constant copied out of the oracle.
    let source = text(vector, "source");
    let mut parts = source.split('/');
    assert_eq!(parts.next(), Some(""), "the source is absolute: {source}");
    let prefix = parts.next().expect("a prefix segment");
    Spec::new(format!("/{prefix}/")).expect("a valid prefix")
}

#[test]
fn the_port_reproduces_every_reference_vector() {
    // Every fixture in `tests/vectors/` — the oracle writes one file per fixture, so a fixture added
    // there without a matching run here shows up as a vector nobody graded.
    let dir = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/vectors"))
        .expect("the vectors directory");
    let mut names: Vec<String> = Vec::new();
    for entry in dir {
        let path = entry.expect("an entry").path();
        if path.extension().is_some_and(|ext| ext == "json") {
            names.push(
                path.file_stem()
                    .expect("a stem")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    names.sort();
    assert!(
        names.len() >= 3,
        "expected the reference's fixtures, found {names:?}"
    );

    let key_bytes = vec![b'k'; 32];
    let signer = HmacSha256::new(&key_bytes).expect("a key");

    for name in names {
        let vector = vector(&name);
        let event = event_of(&vector);
        let ids = FixedId(text(&vector, "event_id").to_owned());
        let clock = FixedClock(integer(&vector, "epoch_seconds"));

        let built = envelope(&event, &spec_of(&vector), &clock, &ids).expect("an envelope");
        let canonical = String::from_utf8(built.canonical().expect("canonical bytes"))
            .expect("utf-8 is what the rule writes");
        assert_eq!(
            canonical,
            text(&vector, "canonical"),
            "{name}: canonical bytes differ"
        );

        let signature = signer
            .sign(&built.canonical().expect("bytes"))
            .expect("a tag");
        assert_eq!(
            signature.as_str(),
            text(&vector, "signature"),
            "{name}: signature differs"
        );

        // And the whole record, as a feed line, verifies with its own tag.
        let record = Record {
            envelope: built,
            signature: Signature::parse(text(&vector, "signature")).expect("the reference tag"),
        };
        record.verify(&signer).expect("the reference tag verifies");
        let reparsed = Record::from_json(&record.to_json().expect("a line")).expect("parsed");
        assert_eq!(reparsed, record, "{name}: the line does not round-trip");

        assert_eq!(
            event.line(),
            text(&vector, "line"),
            "{name}: the feed line differs"
        );
    }
}

#[test]
fn the_payload_override_is_visible_in_the_reference_vector() {
    // The `created` fixture sends `tenant: forged-tenant` in its payload. If the port merged the payload
    // over the envelope's own fields, the canonical bytes would differ — and this pins that they do not by
    // reading the expected value out of the vector rather than restating it.
    let vector = vector("created");
    let canonical = text(&vector, "canonical");
    assert!(canonical.contains("\"tenant\":\"tenant-1\""), "{canonical}");
    assert!(!canonical.contains("forged-tenant"), "{canonical}");
    assert!(
        canonical.contains("\"actor\":\"user@example.test\""),
        "{canonical}"
    );
}
