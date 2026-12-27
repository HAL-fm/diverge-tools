//! The keys against the reference's own answers.
//!
//! `tests/vectors/keys.json` holds keys computed by the reference implementation from the same
//! expressions this crate ports: SHA-256 over its domain-tagged encoding, rendered lowercase hex.
//! None of it was produced by this crate, which is the point: a vector is a claim two
//! implementations can disagree about. Regenerate it by running the reference's key functions over
//! the inputs in the file; a digest here that disagrees with a vector is this crate's fault.
//!
//! The file covers what the two pinned vectors cannot on their own: a revision of zero, a negative
//! revision, an id at the top of the signed range, a slug with punctuation, and a realistic
//! 64-character seed hash.

use revision_identity::{draw_key, item_key};
use serde_json::Value;

fn vector() -> Value {
    let path = format!("{}/tests/vectors/keys.json", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).expect("the key vectors");
    serde_json::from_str(&text).expect("valid json")
}

fn integer(value: &Value) -> i64 {
    value.as_i64().expect("an integer field")
}

fn text(value: &Value) -> &str {
    value.as_str().expect("a string field")
}

#[test]
fn every_item_key_matches_the_reference() {
    let vectors = vector();
    let cases = vectors["items"].as_array().expect("item cases");
    assert!(!cases.is_empty(), "the vector file has item cases");
    for case in cases {
        let item = integer(&case["item"]);
        let revision = integer(&case["revision"]);
        assert_eq!(
            item_key(item, revision),
            text(&case["digest"]),
            "item {item} at revision {revision}"
        );
    }
}

#[test]
fn every_draw_key_matches_the_reference() {
    let vectors = vector();
    let cases = vectors["draws"].as_array().expect("draw cases");
    assert!(!cases.is_empty(), "the vector file has draw cases");
    for case in cases {
        let collection = text(&case["collection"]);
        let seed_hash = text(&case["seed_hash"]);
        let version = integer(&case["version"]);
        assert_eq!(
            draw_key(collection, seed_hash, version).expect("a vector input has no delimiter"),
            text(&case["digest"]),
            "collection {collection:?} seed hash {seed_hash:?} version {version}"
        );
    }
}
