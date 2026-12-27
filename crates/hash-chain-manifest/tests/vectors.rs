//! The crate against the reference's own answers, as data.
//!
//! `tests/vectors/chain.json` was produced by running the reference implementation over the
//! inputs in the file: canonical bytes for a table of payloads, one manifest's rows, head and
//! document, the empty manifest, and two diffs. None of it was produced by this crate, which is
//! the point - a vector is a claim two implementations can disagree about.
//!
//! The file writes an integer outside JSON's own range as `{"$decimal": "<digits>"}`; the
//! converter below reads that as a plain integer, which is what it is to the reference. Nothing
//! in the file is a float: those are refused.

use hash_chain_manifest::{Integer, Manifest, Value, canonical_bytes, verify};
use serde_json::Value as Json;

fn vector() -> Json {
    let path = format!("{}/tests/vectors/chain.json", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).expect("the vector file");
    serde_json::from_str(&text).expect("valid json")
}

fn value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(flag) => Value::Bool(*flag),
        Json::Number(number) => {
            let integer = number.as_i64().expect("a vector integer fits i64");
            Value::integer(integer)
        }
        Json::String(text) => Value::text(text.as_str()),
        Json::Array(items) => Value::Array(items.iter().map(value).collect()),
        Json::Object(map) => {
            if let (1, Some(Json::String(digits))) = (map.len(), map.get("$decimal")) {
                return Value::Integer(Integer::from_decimal(digits).expect("a decimal"));
            }
            Value::Object(
                map.iter()
                    .map(|(key, item)| (key.clone(), value(item)))
                    .collect(),
            )
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn manifest_from(vector: &Json, entries: &[Json]) -> Manifest {
    let mut man = Manifest::with_schema(
        vector["domain"].as_str().expect("a domain"),
        vector["source"].as_str().expect("a source"),
        vector["schema"].as_str().expect("a schema"),
    );
    for entry in entries {
        man.add(entry["urn"].as_str().expect("a urn"), value(&entry["body"]))
            .expect("a urn is added once");
    }
    man
}

#[test]
fn every_canonical_vector_matches_the_reference() {
    let vectors = vector();
    let cases = vectors["canonical"].as_array().expect("canonical cases");
    assert!(!cases.is_empty(), "the vector file has canonical cases");
    for case in cases {
        let payload = value(&case["payload"]);
        let expected = case["canonical_hex"].as_str().expect("canonical hex");
        assert_eq!(
            hex(&canonical_bytes(&payload).expect("no vector payload holds a float")),
            expected,
            "payload {:?}",
            case["payload"]
        );
    }
}

#[test]
fn the_rows_and_head_match_the_reference() {
    let vectors = vector();
    let chain = &vectors["chain"];
    let entries = chain["entries"].as_array().expect("entries");
    let man = manifest_from(&vectors, entries);
    let rows = man.rows().expect("sealed");
    let expected = chain["rows"].as_array().expect("rows");
    assert_eq!(rows.len(), expected.len());
    for (row, case) in rows.iter().zip(expected) {
        assert_eq!(row.urn, case["urn"].as_str().expect("a urn"));
        assert_eq!(
            row.prev_hash,
            case["prev_hash"].as_str().expect("a previous hash")
        );
        assert_eq!(row.hash, case["hash"].as_str().expect("a hash"));
    }
    assert_eq!(
        man.head().expect("sealed"),
        chain["head"].as_str().expect("a head")
    );
}

#[test]
fn the_document_bytes_are_the_reference_bytes() {
    let vectors = vector();
    let chain = &vectors["chain"];
    let man = manifest_from(&vectors, chain["entries"].as_array().expect("entries"));
    assert_eq!(
        hex(&man.to_bytes().expect("sealed")),
        chain["document_hex"].as_str().expect("document hex")
    );
    assert_eq!(
        man.document().expect("sealed"),
        value(&chain["document"]),
        "the document the reference wrote, field for field"
    );
}

#[test]
fn the_empty_manifest_matches_the_reference() {
    let vectors = vector();
    let empty = &vectors["empty"];
    let man = Manifest::with_schema(
        vectors["domain"].as_str().expect("a domain"),
        vectors["source"].as_str().expect("a source"),
        vectors["schema"].as_str().expect("a schema"),
    );
    assert_eq!(
        man.head().expect("sealed"),
        empty["head"].as_str().expect("a head")
    );
    assert_eq!(
        hex(&man.to_bytes().expect("sealed")),
        empty["document_hex"].as_str().expect("document hex")
    );
    assert_eq!(man.document().expect("sealed"), value(&empty["document"]));
}

#[test]
fn the_vector_document_verifies_clean() {
    let vectors = vector();
    let document = value(&vectors["chain"]["document"]);
    let breaks = verify(&document).expect("the reference's own document is readable");
    assert!(
        breaks.is_empty(),
        "the reference's own document has no breaks: {breaks:?}"
    );
}

#[test]
fn the_diffs_match_the_reference() {
    let vectors = vector();
    let cases = vectors["diffs"].as_array().expect("diff cases");
    assert!(!cases.is_empty(), "the vector file has diff cases");
    for case in cases {
        let after = manifest_from(&vectors, case["after"].as_array().expect("after entries"));
        let named = after
            .differs_from(&value(&case["before"]))
            .expect("the before document is readable");
        let expected: Vec<String> = case["changed"]
            .as_array()
            .expect("changed urns")
            .iter()
            .map(|urn| urn.as_str().expect("a urn").to_owned())
            .collect();
        assert_eq!(named, expected, "{:?}", case["note"]);
    }
}
