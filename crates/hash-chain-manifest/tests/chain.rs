//! The chain: urn order, the link, the head, and the bytes.
//!
//! The row hashes and the head are the reference's, computed from the same entries; the full
//! document bytes for the same fixture are pinned in `tests/vectors/chain.json` and checked by
//! `tests/vectors.rs`.

use hash_chain_manifest::{
    DEFAULT_SCHEMA, Error, GENESIS, Manifest, Value, canonical_bytes, entry_hash, head_of,
};

fn code(value: &str) -> Value {
    Value::object([("code", Value::text(value))])
}

fn manifest(entries: &[(&str, &str)]) -> Manifest {
    let mut man = Manifest::new("example", "ledger");
    for (urn, body) in entries {
        man.add(*urn, code(body)).expect("a urn is added once");
    }
    man
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("canonical bytes are UTF-8")
}

// ported: tests/test_manifest.py::test_chain_links_each_entry_to_the_one_before_in_urn_order
// covers canonical.py rows(): entries in urn order, the first linked to genesis and each of the
// rest to the row before it, and each hash equal to entry_hash(previous hash, payload).
#[test]
fn chain_links_each_entry_to_the_one_before_in_urn_order() {
    let man = manifest(&[("ledger:item/z", "Z"), ("ledger:item/a", "A")]);
    let rows = man.rows().expect("bodies canonicalise");
    let urns: Vec<&str> = rows.iter().map(|row| row.urn.as_str()).collect();
    assert_eq!(urns, ["ledger:item/a", "ledger:item/z"]);
    assert_eq!(rows[0].prev_hash, GENESIS);
    assert_eq!(rows[1].prev_hash, rows[0].hash);
    assert_eq!(
        rows[1].hash,
        entry_hash(
            &rows[0].hash,
            &Value::object([("urn", Value::text("ledger:item/z")), ("body", code("Z"))])
        )
        .expect("the previous hash is a digest")
    );
}

// ported: tests/test_manifest.py::test_head_is_stable_under_insertion_order_but_moves_with_content
// covers canonical.py head(): insertion order does not move the head, and a changed body or an
// added entry does.
#[test]
fn head_is_stable_under_insertion_order_but_moves_with_content() {
    let first = manifest(&[("ledger:item/a", "A"), ("ledger:item/b", "B")]);
    let reversed = manifest(&[("ledger:item/b", "B"), ("ledger:item/a", "A")]);
    let changed = manifest(&[("ledger:item/a", "A"), ("ledger:item/b", "B2")]);
    let extended = manifest(&[
        ("ledger:item/a", "A"),
        ("ledger:item/b", "B"),
        ("ledger:item/c", "C"),
    ]);
    assert_eq!(
        first.head().expect("sealed"),
        reversed.head().expect("sealed")
    );
    assert_ne!(
        first.head().expect("sealed"),
        changed.head().expect("sealed")
    );
    assert_ne!(
        first.head().expect("sealed"),
        extended.head().expect("sealed")
    );
}

// ported: tests/test_manifest.py::test_duplicate_urn_is_refused
// covers canonical.py add(): one urn holds one body.
#[test]
fn duplicate_urn_is_refused() {
    let mut man = manifest(&[("ledger:item/a", "A")]);
    let refused = man.add("ledger:item/a", code("A")).expect_err("refused");
    assert_eq!(refused.code(), "duplicate_urn");
    assert!(refused.to_string().contains("duplicate urn"), "{refused}");
    assert_eq!(man.len(), 1);
}

#[test]
fn rows_and_head_are_the_reference_values() {
    let man = manifest(&[("ledger:item/z", "Z"), ("ledger:item/a", "A")]);
    let rows = man.rows().expect("sealed");
    let hashes: Vec<&str> = rows.iter().map(|row| row.hash.as_str()).collect();
    assert_eq!(
        hashes,
        [
            "866dc31d1d9bfbc4e7bd75bb70239d9a63f7a6002f39b18bfe9089d7a3e817fd",
            "b89fbf2492223a4310772f8bc0fc374c63e402baed6f7d39d7b1a6be7826e158",
        ]
    );
    assert_eq!(rows[0].prev_hash, GENESIS);
    assert_eq!(
        man.head().expect("sealed"),
        "b89fbf2492223a4310772f8bc0fc374c63e402baed6f7d39d7b1a6be7826e158"
    );
    // The same hash the reference computes for the first row's payload, from genesis.
    assert_eq!(
        entry_hash(
            GENESIS,
            &Value::object([("urn", Value::text("ledger:item/a")), ("body", code("A"))])
        )
        .expect("genesis is a digest"),
        rows[0].hash
    );
}

#[test]
fn an_empty_manifest_has_the_genesis_head_and_no_entries() {
    let man = Manifest::new("example", "ledger");
    assert!(man.is_empty());
    assert_eq!(man.len(), 0);
    assert_eq!(man.head().expect("sealed"), GENESIS);
    let document = man.document().expect("sealed");
    assert_eq!(
        document
            .as_object()
            .expect("a document is an object")
            .get("count")
            .and_then(Value::as_integer)
            .and_then(hash_chain_manifest::Integer::as_i64),
        Some(0)
    );
    assert_eq!(
        text(&man.to_bytes().expect("sealed")),
        "{\"count\":0,\"domain\":\"example\",\"entries\":[],\"head\":\"0000000000000000000000000000000000000000000000000000000000000000\",\"manifest\":\"diverge.manifest/v1\",\"source\":\"ledger\"}"
    );
}

#[test]
fn insertion_order_does_not_change_rows_head_or_bytes() {
    let forward = manifest(&[
        ("ledger:item/a", "A"),
        ("ledger:item/b", "B"),
        ("ledger:item/c", "C"),
    ]);
    let backward = manifest(&[
        ("ledger:item/c", "C"),
        ("ledger:item/b", "B"),
        ("ledger:item/a", "A"),
    ]);
    let middle = manifest(&[
        ("ledger:item/b", "B"),
        ("ledger:item/a", "A"),
        ("ledger:item/c", "C"),
    ]);
    assert_eq!(
        forward.rows().expect("sealed"),
        backward.rows().expect("sealed")
    );
    assert_eq!(
        forward.rows().expect("sealed"),
        middle.rows().expect("sealed")
    );
    assert_eq!(
        forward.to_bytes().expect("sealed"),
        backward.to_bytes().expect("sealed")
    );
    assert_eq!(
        forward.head().expect("sealed"),
        middle.head().expect("sealed")
    );
}

#[test]
fn urns_sort_by_code_point() {
    let man = manifest(&[
        ("ledger:item/B", "B"),
        ("ledger:item/Z", "Z"),
        ("ledger:item/a", "a"),
        ("ledger:item/\u{e9}", "e"),
    ]);
    let urns: Vec<String> = man
        .rows()
        .expect("sealed")
        .into_iter()
        .map(|row| row.urn)
        .collect();
    assert_eq!(
        urns,
        [
            "ledger:item/B",
            "ledger:item/Z",
            "ledger:item/a",
            "ledger:item/\u{e9}",
        ]
    );
    // `z` is U+007A and `e-acute` is U+00E9, so the lower-case z sorts before the accented urn.
    let two = manifest(&[("ledger:item/\u{e9}", "e"), ("ledger:item/z", "z")]);
    let order: Vec<String> = two
        .rows()
        .expect("sealed")
        .into_iter()
        .map(|row| row.urn)
        .collect();
    assert_eq!(order, ["ledger:item/z", "ledger:item/\u{e9}"]);
}

// gotcha 2: the reference compared the length of `prev_hash` only, so sixty-four `z`s were a
// link. A link that is not a digest is refused.
#[test]
fn entry_hash_requires_sixty_four_lowercase_hex() {
    let payload = Value::object([("urn", Value::text("ledger:item/a")), ("body", code("A"))]);
    assert!(entry_hash(GENESIS, &payload).is_ok());
    for refused in [
        String::new(),
        "z".repeat(64),
        "F".repeat(64),
        "866DC31D1D9BFBC4E7BD75BB70239D9A63F7A6002F39B18BFE9089D7A3E817FD".to_owned(),
        "0".repeat(63),
        "0".repeat(65),
        "0".repeat(63) + "g",
    ] {
        let error = entry_hash(&refused, &payload).expect_err("not a digest");
        assert_eq!(error.code(), "prev_hash_not_hex", "{refused:?}");
        assert!(matches!(error, Error::PrevHashNotHex { .. }));
    }
}

// gotcha 9: the head is a commitment to the entry set, not to the metadata around it.
#[test]
fn metadata_is_not_in_the_chain() {
    let mut man = Manifest::new("example", "ledger");
    man.add("ledger:item/a", code("A")).expect("one add");
    let mut other = Manifest::with_schema("another-domain", "another-source", "example.schema/v2");
    other.add("ledger:item/a", code("A")).expect("one add");
    assert_eq!(man.head().expect("sealed"), other.head().expect("sealed"));
    assert_ne!(
        man.to_bytes().expect("sealed"),
        other.to_bytes().expect("sealed")
    );
    let head = man.head().expect("sealed");
    let document = man.document().expect("sealed");
    assert_eq!(head_of(&document), Some(head.as_str()));
}

#[test]
fn the_schema_identifier_is_the_callers() {
    assert_eq!(DEFAULT_SCHEMA, "diverge.manifest/v1");
    let man = Manifest::new("example", "ledger");
    assert_eq!(man.schema(), DEFAULT_SCHEMA);
    let custom = Manifest::with_schema("example", "ledger", "example.manifest/v9");
    assert_eq!(custom.schema(), "example.manifest/v9");
    assert_eq!(custom.domain(), "example");
    assert_eq!(custom.source(), "ledger");
    let bytes = custom.to_bytes().expect("sealed");
    assert_eq!(
        text(&bytes),
        "{\"count\":0,\"domain\":\"example\",\"entries\":[],\"head\":\"0000000000000000000000000000000000000000000000000000000000000000\",\"manifest\":\"example.manifest/v9\",\"source\":\"ledger\"}"
    );
}

// gotcha 1, at the seal: a body the canonical form refuses cannot be hashed, so the chain that
// would cover it cannot exist.
#[test]
fn a_body_with_a_float_cannot_be_sealed() {
    let mut man = Manifest::new("example", "ledger");
    man.add(
        "ledger:item/a",
        Value::object([("amount", Value::Float(1.5))]),
    )
    .expect("the urn is free");
    assert_eq!(
        man.rows().expect_err("a float is refused").code(),
        "float_refused"
    );
    assert_eq!(
        man.head().expect_err("a float is refused").code(),
        "float_refused"
    );
    assert_eq!(
        man.to_bytes().expect_err("a float is refused").code(),
        "float_refused"
    );
}

#[test]
fn a_row_is_the_four_fields_the_document_writes() {
    let man = manifest(&[("ledger:item/a", "A")]);
    let row = man.rows().expect("sealed").remove(0);
    assert_eq!(
        text(&canonical_bytes(&row.to_value()).expect("canonical")),
        "{\"body\":{\"code\":\"A\"},\"hash\":\"866dc31d1d9bfbc4e7bd75bb70239d9a63f7a6002f39b18bfe9089d7a3e817fd\",\"prev_hash\":\"0000000000000000000000000000000000000000000000000000000000000000\",\"urn\":\"ledger:item/a\"}"
    );
}
