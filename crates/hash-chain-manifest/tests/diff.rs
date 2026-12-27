//! The diff: which entry hashes moved, and which urns the previous document held that this one
//! does not.
//!
//! The reference's behaviour is kept, including its propagation: a row's hash covers the row
//! before it, so one changed early body makes every later hash differ and every later urn is
//! named. Gotcha 10 asks for exactly that to be documented rather than silently "fixed", so the
//! crate documents it on `differs_from` and this file pins it.

use hash_chain_manifest::{Error, Manifest, Value};

fn code(value: &str) -> Value {
    Value::object([("code", Value::text(value))])
}

fn manifest(domain: &str, source: &str, entries: &[(&str, &str)]) -> Manifest {
    let mut man = Manifest::new(domain, source);
    for (urn, body) in entries {
        man.add(*urn, code(body)).expect("a urn is added once");
    }
    man
}

// ported: tests/test_manifest.py::test_differs_from_names_changed_and_withdrawn_urns_only
// covers canonical.py differs_from(): a urn whose hash moved, and a urn the previous document
// held and this one does not, and nothing else.
#[test]
fn diff_names_changed_and_withdrawn_urns_only() {
    let before = manifest(
        "example",
        "ledger",
        &[("ledger:item/a", "A"), ("ledger:item/b", "B")],
    )
    .document()
    .expect("sealed");
    let after = manifest(
        "example",
        "ledger",
        &[("ledger:item/a", "A"), ("ledger:item/c", "C")],
    );
    assert_eq!(
        after.differs_from(&before).expect("a previous document"),
        ["ledger:item/b", "ledger:item/c"]
    );
    assert_eq!(
        after
            .differs_from(&after.document().expect("sealed"))
            .expect("a previous document"),
        Vec::<String>::new()
    );
}

#[test]
fn diff_reports_the_propagation_a_changed_body_causes() {
    let entries = [
        ("ledger:item/a", "A"),
        ("ledger:item/b", "B"),
        ("ledger:item/c", "C"),
    ];
    let before = manifest("example", "ledger", &entries)
        .document()
        .expect("sealed");
    let after = manifest(
        "example",
        "ledger",
        &[
            ("ledger:item/a", "A2"),
            ("ledger:item/b", "B"),
            ("ledger:item/c", "C"),
        ],
    );
    // The bodies of `b` and `c` did not change, and their hashes did, because each hash covers
    // the row before it. The answer is every urn a head comparison would have hidden.
    assert_eq!(
        after.differs_from(&before).expect("a previous document"),
        ["ledger:item/a", "ledger:item/b", "ledger:item/c"]
    );
}

#[test]
fn diff_answers_in_urn_order_not_insertion_order() {
    let before = manifest(
        "example",
        "ledger",
        &[("ledger:item/z", "Z"), ("ledger:item/B", "B")],
    )
    .document()
    .expect("sealed");
    let after = manifest(
        "example",
        "ledger",
        &[("ledger:item/a", "A"), ("ledger:item/C", "C")],
    );
    assert_eq!(
        after.differs_from(&before).expect("a previous document"),
        [
            "ledger:item/B",
            "ledger:item/C",
            "ledger:item/a",
            "ledger:item/z"
        ]
    );
}

#[test]
fn diff_ignores_domain_and_source_as_the_head_does() {
    let before = manifest("example", "ledger", &[("ledger:item/a", "A")])
        .document()
        .expect("sealed");
    let after = manifest(
        "another-domain",
        "another-source",
        &[("ledger:item/a", "A")],
    );
    assert_eq!(
        after.differs_from(&before).expect("a previous document"),
        Vec::<String>::new()
    );
}

// gotcha 5: the reference iterated a previous document that was not shaped like one and raised
// while sorting its answer (`None` against `str`). Every shape is a typed refusal here.
#[test]
fn diff_refuses_a_previous_document_it_cannot_read() {
    let after = manifest("example", "ledger", &[("ledger:item/a", "A")]);

    assert_eq!(
        after
            .differs_from(&Value::Null)
            .expect_err("null is not a document")
            .code(),
        "document_not_an_object"
    );

    let mut missing = manifest("example", "ledger", &[("ledger:item/a", "A")])
        .document()
        .expect("sealed");
    missing
        .as_object_mut()
        .expect("a document")
        .remove("entries");
    assert_eq!(
        after.differs_from(&missing).expect_err("no entries").code(),
        "entries_missing"
    );

    let mut object_entries = manifest("example", "ledger", &[("ledger:item/a", "A")])
        .document()
        .expect("sealed");
    object_entries.as_object_mut().expect("a document").insert(
        "entries".to_owned(),
        Value::object([("ledger:item/a", Value::Null)]),
    );
    assert_eq!(
        after
            .differs_from(&object_entries)
            .expect_err("object entries")
            .code(),
        "entries_not_an_array"
    );

    let mut unnamed = manifest("example", "ledger", &[("ledger:item/a", "A")])
        .document()
        .expect("sealed");
    let rows = unnamed
        .as_object_mut()
        .expect("a document")
        .get_mut("entries")
        .and_then(Value::as_array_mut)
        .expect("entries");
    rows.first_mut()
        .expect("a row")
        .as_object_mut()
        .expect("a row object")
        .remove("urn");
    let error = after
        .differs_from(&unnamed)
        .expect_err("a row with no urn cannot be named");
    assert_eq!(error.code(), "urn_missing");
    assert!(matches!(error, Error::UrnMissing { index: 0 }));
}

#[test]
fn diff_of_an_empty_previous_document_names_every_urn() {
    let empty = Manifest::new("example", "ledger")
        .document()
        .expect("sealed");
    let after = manifest(
        "example",
        "ledger",
        &[("ledger:item/b", "B"), ("ledger:item/a", "A")],
    );
    assert_eq!(
        after.differs_from(&empty).expect("a previous document"),
        ["ledger:item/a", "ledger:item/b"]
    );
}
