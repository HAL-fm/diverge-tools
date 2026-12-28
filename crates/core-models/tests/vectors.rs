//! The golden vectors for the canonical form, read out of `tests/vectors/canonical.json`.
//!
//! The vectors were produced by the reference's own rule (models.py L333-353) and each case was
//! checked against the reference's `canonical_json()` before the deployment vocabulary was
//! substituted for the neutral profile's. They are claims two implementations can disagree about:
//! name order, the two separators, which absent fields are elided, which `null`s survive, how a
//! float is written, how non-ASCII text is written, what an offset timestamp looks like, and that
//! the signature is not in the bytes.

mod support;

use core_models::{Node, Profile, Value};
use support::value;

const VECTORS: &str = include_str!("vectors/canonical.json");

fn profile() -> Profile {
    Profile::neutral()
}

/// Every case in the vector file, decoded.
fn cases() -> Vec<(String, Value, String)> {
    let document: serde_json::Value =
        serde_json::from_str(VECTORS).expect("the vector file parses");
    let entries = document
        .get("cases")
        .and_then(serde_json::Value::as_array)
        .expect("a list of cases");
    entries
        .iter()
        .map(|entry| {
            let name = entry
                .get("case")
                .and_then(serde_json::Value::as_str)
                .expect("a case name")
                .to_string();
            let record = entry.get("document").expect("a document");
            let canonical = entry
                .get("canonical")
                .and_then(serde_json::Value::as_str)
                .expect("a canonical form")
                .to_string();
            (name, value(record), canonical)
        })
        .collect()
}

#[test]
fn every_vector_renders_the_references_bytes() {
    let collected = cases();
    assert!(collected.len() >= 5, "the vector file lost cases");
    for (name, document, canonical) in collected {
        let node = Node::from_value(&document, &profile())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(node.canonical_json(), canonical, "case {name}");
    }
}

#[test]
fn a_vector_renders_the_same_bytes_every_time() {
    for (name, document, canonical) in cases() {
        let node = Node::from_value(&document, &profile()).expect("parses");
        let first = node.canonical_json();
        let second = node.canonical_json();
        assert_eq!(first, second, "case {name}");
        assert_eq!(first, canonical, "case {name}");
    }
}

// The vector for a signed record is the vector for the same record unsigned, byte for byte: the
// signature is the one name the canonical form removes.
#[test]
fn the_signed_vector_matches_the_unsigned_one() {
    let collected = cases();
    let by_name = |wanted: &str| {
        collected
            .iter()
            .find(|(name, _, _)| name == wanted)
            .map(|(_, document, canonical)| (document.clone(), canonical.clone()))
            .expect("a case")
    };
    let (minimal_document, minimal) = by_name("minimal");
    let (signed_document, signed) = by_name("signed");
    assert_eq!(minimal, signed);

    let signed_node = Node::from_value(&signed_document, &profile()).expect("parses");
    assert!(signed_node.signature().is_some());
    let unsigned_node = Node::from_value(&minimal_document, &profile()).expect("parses");
    assert!(unsigned_node.signature().is_none());
    assert_eq!(signed_node.canonical_json(), unsigned_node.canonical_json());
}

// A vector document read into a record and written back out is the same document, so nothing is
// lost on the way through the types.
#[test]
fn a_vector_round_trips_through_the_record() {
    for (name, document, _) in cases() {
        let node = Node::from_value(&document, &profile()).expect("parses");
        let again = Node::from_value(&node.to_value(), &profile()).expect("parses");
        assert_eq!(node, again, "case {name}");
        assert_eq!(node.canonical_json(), again.canonical_json(), "case {name}");
    }
}
