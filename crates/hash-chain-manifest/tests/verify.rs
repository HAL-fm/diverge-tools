//! Verification: every break the reference found, every break it skipped, and every document it
//! could not read.
//!
//! A comment above each expected list says what the reference answered for the same mutation, so
//! a reviewer can see where this crate deviates and why (gotchas 2 to 5).

use std::collections::BTreeMap;

use hash_chain_manifest::{Break, BreakKind, Error, GENESIS, Manifest, Value, verify};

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

/// The pinned fixture: `ledger:item/a` holds `{"code":"A"}`, `ledger:item/z` holds `{"code":"Z"}`.
fn pinned_document() -> Value {
    manifest(&[("ledger:item/z", "Z"), ("ledger:item/a", "A")])
        .document()
        .expect("sealed")
}

fn one_entry_document() -> Value {
    manifest(&[("ledger:item/a", "A")])
        .document()
        .expect("sealed")
}

fn empty_document() -> Value {
    Manifest::new("example", "ledger")
        .document()
        .expect("sealed")
}

fn fields(document: &mut Value) -> &mut BTreeMap<String, Value> {
    document.as_object_mut().expect("a document is an object")
}

fn entries(document: &mut Value) -> &mut Vec<Value> {
    fields(document)
        .get_mut("entries")
        .expect("a document has entries")
        .as_array_mut()
        .expect("entries is an array")
}

fn entry(document: &mut Value, index: usize) -> &mut BTreeMap<String, Value> {
    entries(document)
        .get_mut(index)
        .expect("the entry exists")
        .as_object_mut()
        .expect("an entry is an object")
}

fn reported(breaks: &[Break]) -> Vec<String> {
    breaks.iter().map(Break::reported).collect()
}

fn kinds(breaks: &[Break]) -> Vec<BreakKind> {
    breaks.iter().map(Break::kind).collect()
}

/// The breaks the reference's own walk would have produced: a link or a hash, nothing structural.
fn walk(breaks: &[Break]) -> Vec<String> {
    breaks
        .iter()
        .filter(|found| matches!(found.kind(), BreakKind::Link | BreakKind::Hash))
        .map(Break::reported)
        .collect()
}

#[test]
fn verify_accepts_a_clean_document() {
    // reference: []
    assert_eq!(
        reported(&verify(&pinned_document()).expect("readable")),
        Vec::<String>::new()
    );
    assert_eq!(
        reported(&verify(&one_entry_document()).expect("readable")),
        Vec::<String>::new()
    );
    assert_eq!(
        reported(&verify(&empty_document()).expect("readable")),
        Vec::<String>::new()
    );
}

// ported: tests/test_manifest.py::test_verify_finds_a_rewritten_body_and_the_head
// covers canonical.py verify(): a rewritten body reports its urn, and a clean document reports
// nothing.
#[test]
fn verify_finds_a_rewritten_body() {
    let mut document = one_entry_document();
    entry(&mut document, 0)
        .get_mut("body")
        .expect("a body")
        .as_object_mut()
        .expect("a body object")
        .insert("code".to_owned(), Value::text("A2"));
    // reference: ["ledger:item/a"]
    assert_eq!(
        reported(&verify(&document).expect("readable")),
        ["ledger:item/a"]
    );
    assert_eq!(
        kinds(&verify(&document).expect("readable")),
        [BreakKind::Hash]
    );
}

#[test]
fn verify_reports_the_whole_tail_a_rewritten_body_breaks() {
    let mut document = pinned_document();
    entry(&mut document, 0)
        .get_mut("body")
        .expect("a body")
        .as_object_mut()
        .expect("a body object")
        .insert("code".to_owned(), Value::text("A2"));
    let breaks = verify(&document).expect("readable");
    // reference: ["ledger:item/a", "ledger:item/z", "ledger:item/z"]
    assert_eq!(
        reported(&breaks),
        ["ledger:item/a", "ledger:item/z", "ledger:item/z"]
    );
    // The later row breaks twice: its link no longer matches, and the hash recomputed from the
    // running link is not the hash it claims.
    assert_eq!(
        kinds(&breaks),
        [BreakKind::Hash, BreakKind::Link, BreakKind::Hash]
    );
}

// ported: tests/test_manifest.py::test_verify_finds_a_moved_head
// covers canonical.py verify(): the head comparison reports the literal `<head>`, not the head.
#[test]
fn verify_finds_a_moved_head() {
    let mut document = one_entry_document();
    fields(&mut document).insert("head".to_owned(), Value::text("f".repeat(64)));
    let breaks = verify(&document).expect("readable");
    // reference: ["<head>"]
    assert_eq!(reported(&breaks), ["<head>"]);
    assert_eq!(kinds(&breaks), [BreakKind::Head]);
    assert_eq!(breaks.first().and_then(Break::urn), None);
    assert_eq!(
        breaks.first().map(ToString::to_string),
        Some(String::from("<head> (head)"))
    );
}

// gotcha 3: the head check was skipped when `head` was absent, null or empty, and the count was
// never compared. Both are breaks now. The reference read all of these as []
// (dropped tail with the head kept answered ["<head>"], which this reproduces once the count
// agrees with the entries that remain).
#[test]
fn verify_finds_a_dropped_tail_through_the_head_when_the_count_agrees() {
    let mut document = pinned_document();
    entries(&mut document).pop().expect("a tail to drop");
    fields(&mut document).insert("count".to_owned(), Value::integer(1));
    // reference: ["<head>"]
    assert_eq!(reported(&verify(&document).expect("readable")), ["<head>"]);
}

#[test]
fn verify_reports_a_stale_count_before_the_head() {
    let mut document = pinned_document();
    entries(&mut document).pop().expect("a tail to drop");
    // head kept, count left at 2: the count is the first thing that disagrees, and the head
    // comparison is gated on everything before it holding, as the reference gated it.
    let breaks = verify(&document).expect("readable");
    assert_eq!(reported(&breaks), ["<count>"]);
    assert_eq!(kinds(&breaks), [BreakKind::Count]);
}

#[test]
fn verify_reports_a_count_that_is_absent_or_wrong() {
    let mut document = pinned_document();
    fields(&mut document).insert("count".to_owned(), Value::integer(99));
    // reference: [] - the count was never read
    assert_eq!(reported(&verify(&document).expect("readable")), ["<count>"]);

    let mut document = pinned_document();
    fields(&mut document).remove("count");
    assert_eq!(reported(&verify(&document).expect("readable")), ["<count>"]);

    let mut document = pinned_document();
    fields(&mut document).insert("count".to_owned(), Value::text("2"));
    assert_eq!(reported(&verify(&document).expect("readable")), ["<count>"]);
}

#[test]
fn verify_reports_a_head_that_is_absent_null_empty_or_not_text() {
    // reference: [] for each of these, because a falsy head skipped the check.
    for head in [None, Some(Value::Null), Some(Value::text(""))] {
        let mut document = pinned_document();
        match head {
            Some(value) => {
                fields(&mut document).insert("head".to_owned(), value);
            }
            None => {
                fields(&mut document).remove("head");
            }
        }
        assert_eq!(
            reported(&verify(&document).expect("readable")),
            ["<missing-head>"]
        );
    }
    let mut document = pinned_document();
    fields(&mut document).insert("head".to_owned(), Value::integer(5));
    assert_eq!(
        reported(&verify(&document).expect("readable")),
        ["<missing-head>"]
    );
}

#[test]
fn verify_reports_a_missing_link() {
    // reference: [] - an absent or null prev_hash skipped the link check.
    let mut document = pinned_document();
    for row in entries(&mut document) {
        row.as_object_mut().expect("a row").remove("prev_hash");
    }
    let breaks = verify(&document).expect("readable");
    assert_eq!(reported(&breaks), ["ledger:item/a", "ledger:item/z"]);
    assert_eq!(
        kinds(&breaks),
        [BreakKind::MissingLink, BreakKind::MissingLink]
    );

    let mut document = pinned_document();
    for row in entries(&mut document) {
        row.as_object_mut()
            .expect("a row")
            .insert("prev_hash".to_owned(), Value::Null);
    }
    assert_eq!(
        kinds(&verify(&document).expect("readable")),
        [BreakKind::MissingLink, BreakKind::MissingLink]
    );
}

#[test]
fn verify_reports_a_link_that_points_elsewhere_without_also_blaming_the_hash() {
    let mut document = pinned_document();
    entry(&mut document, 1).insert("prev_hash".to_owned(), Value::text("f".repeat(64)));
    let breaks = verify(&document).expect("readable");
    // The row's own hash is still the hash of its content, so only the link is wrong.
    assert_eq!(kinds(&breaks), [BreakKind::Link]);
    assert_eq!(reported(&breaks), ["ledger:item/z"]);
}

// gotcha 2: the reference accepted `z` repeated sixty-four times as a previous hash, because it
// compared the length only. Sixty-four characters that are not a digest cannot equal a running
// hash, so the row is a link break and the document is not read as sound.
#[test]
fn verify_reports_a_previous_hash_that_is_not_a_digest() {
    for refused in ["z".repeat(64), "F".repeat(64), "0".repeat(63)] {
        let mut document = pinned_document();
        entry(&mut document, 0).insert("prev_hash".to_owned(), Value::text(refused));
        let breaks = verify(&document).expect("readable");
        assert_eq!(kinds(&breaks), [BreakKind::Link]);
        assert_eq!(reported(&breaks), ["ledger:item/a"]);
    }
}

#[test]
fn verify_reports_a_hash_that_is_not_the_one_the_row_computes() {
    let mut document = pinned_document();
    let claimed = entry(&mut document, 0)
        .get("hash")
        .and_then(Value::as_text)
        .expect("a hash")
        .to_uppercase();
    entry(&mut document, 0).insert("hash".to_owned(), Value::text(claimed));
    // reference: ["ledger:item/a"] - the comparison is over text, so case matters.
    assert_eq!(
        reported(&verify(&document).expect("readable")),
        ["ledger:item/a"]
    );
    assert_eq!(
        kinds(&verify(&document).expect("readable")),
        [BreakKind::Hash]
    );
}

// gotcha 4: verification sorted the entries, so an out-of-order document verified clean and a
// duplicate urn was caught only through the hash of the row after it.
#[test]
fn verify_reports_entries_out_of_urn_order() {
    let mut document = pinned_document();
    entries(&mut document).reverse();
    let breaks = verify(&document).expect("readable");
    // reference: [] - the walk sorted first and every row was sound.
    assert_eq!(kinds(&breaks), [BreakKind::Order]);
    assert_eq!(reported(&breaks), ["ledger:item/a"]);
    assert_eq!(walk(&breaks), Vec::<String>::new());
}

#[test]
fn verify_reports_a_duplicate_urn_and_the_propagation_it_causes() {
    let mut document = pinned_document();
    let first = entries(&mut document)
        .first()
        .cloned()
        .expect("a first entry");
    entries(&mut document).push(first);
    let breaks = verify(&document).expect("readable");
    // reference: ["ledger:item/a", "ledger:item/a", "ledger:item/z", "ledger:item/z"] - the
    // duplicate was caught as a link break and a hash break at `a` and again at `z`. This crate
    // names the ordering fault and the duplicate as well, and then reports the same walk.
    assert_eq!(
        kinds(&breaks),
        [
            BreakKind::Order,
            BreakKind::Duplicate,
            BreakKind::Link,
            BreakKind::Hash,
            BreakKind::Link,
            BreakKind::Hash,
            // The duplicate was appended without the count moving, which is the stale count the
            // reference never read.
            BreakKind::Count,
        ]
    );
    assert_eq!(
        walk(&breaks),
        [
            "ledger:item/a",
            "ledger:item/a",
            "ledger:item/z",
            "ledger:item/z"
        ]
    );
    assert_eq!(
        breaks.first().and_then(Break::urn),
        Some("ledger:item/a"),
        "the duplicate is reported at its urn"
    );
}

#[test]
fn verify_reports_a_urn_that_is_not_text() {
    // gotcha 5: the reference sorted None against str and raised TypeError. A null urn is
    // refused; only an absent urn is an unnamed row.
    let mut document = pinned_document();
    entry(&mut document, 0).insert("urn".to_owned(), Value::Null);
    let error = verify(&document).expect_err("a null urn is refused");
    assert_eq!(error.code(), "urn_not_a_string");
    assert!(matches!(error, Error::UrnNotAString { index: 0 }));

    let mut document = pinned_document();
    entry(&mut document, 1).insert("urn".to_owned(), Value::integer(7));
    assert_eq!(
        verify(&document)
            .expect_err("a numeric urn is refused")
            .code(),
        "urn_not_a_string"
    );
}

// The no-urn vector, pinned by construction. `verify` reports a row with no urn key as the
// literal `<unnamed>`, exactly as the reference did, while a urn that is present and is not text
// is a refusal - so the only construction that yields a *single* `<unnamed>` is a one-entry
// document whose row has no urn key and a hash that is not the hash of its content. Removing the
// urn from a multi-entry document reports more than one break, because every row after the
// unnamed one links to a hash the walk no longer reaches; both of those constructions are pinned
// here so the difference is on the record.
#[test]
fn verify_reports_a_row_with_no_urn_as_the_literal_unnamed() {
    // (a) the sole row has no urn key and a wrong hash: exactly one report.
    let mut document = one_entry_document();
    entry(&mut document, 0).remove("urn");
    entry(&mut document, 0).insert("hash".to_owned(), Value::text("0".repeat(64)));
    let breaks = verify(&document).expect("readable");
    // reference: ["<unnamed>"]
    assert_eq!(reported(&breaks), ["<unnamed>"]);
    assert_eq!(kinds(&breaks), [BreakKind::Hash]);
    assert_eq!(breaks.first().and_then(Break::urn), None);

    // (b) the first row of a two-entry document loses its urn: the tail breaks behind it.
    let mut document = pinned_document();
    entry(&mut document, 0).remove("urn");
    let breaks = verify(&document).expect("readable");
    // reference: ["<unnamed>", "ledger:item/z", "ledger:item/z"]
    assert_eq!(
        reported(&breaks),
        ["<unnamed>", "ledger:item/z", "ledger:item/z"]
    );

    // (c) the second row loses its urn: it sorts first, so it also arrives out of order.
    let mut document = pinned_document();
    entry(&mut document, 1).remove("urn");
    let breaks = verify(&document).expect("readable");
    assert_eq!(kinds(&breaks).first(), Some(&BreakKind::Order));
    assert_eq!(
        walk(&breaks),
        // reference: ["<unnamed>", "<unnamed>", "ledger:item/a", "ledger:item/a"]
        ["<unnamed>", "<unnamed>", "ledger:item/a", "ledger:item/a"]
    );
}

// gotcha 5: the reference raised for null entries, a non-object entry or a non-object document,
// and read an object-shaped `entries` as an empty chain. Every one of them is a typed refusal.
#[test]
fn verify_refuses_every_malformed_document() {
    let mut document = pinned_document();
    fields(&mut document).remove("entries");
    assert_eq!(
        verify(&document).expect_err("no entries").code(),
        "entries_missing"
    );

    let mut document = pinned_document();
    fields(&mut document).insert("entries".to_owned(), Value::Null);
    assert_eq!(
        verify(&document).expect_err("null entries").code(),
        "entries_not_an_array"
    );

    let mut document = pinned_document();
    fields(&mut document).insert("entries".to_owned(), Value::object([("a", Value::Null)]));
    assert_eq!(
        verify(&document).expect_err("object entries").code(),
        "entries_not_an_array"
    );

    let mut document = pinned_document();
    entries(&mut document).push(Value::text("not an entry"));
    let error = verify(&document).expect_err("a non-object entry");
    assert_eq!(error.code(), "entry_not_an_object");
    assert!(matches!(error, Error::EntryNotAnObject { index: 2 }));

    assert_eq!(
        verify(&Value::Array(Vec::new()))
            .expect_err("a list is not a document")
            .code(),
        "document_not_an_object"
    );
    assert_eq!(
        verify(&Value::Null)
            .expect_err("null is not a document")
            .code(),
        "document_not_an_object"
    );
}

// gotcha 1: a body the canonical form refuses cannot be walked, because the bytes a row hashes
// do not exist.
#[test]
fn verify_refuses_a_body_it_cannot_canonicalise() {
    let mut document = pinned_document();
    entry(&mut document, 0)
        .get_mut("body")
        .expect("a body")
        .as_object_mut()
        .expect("a body object")
        .insert("amount".to_owned(), Value::Float(1.5));
    assert_eq!(
        verify(&document).expect_err("a float is refused").code(),
        "float_refused"
    );
}

#[test]
fn verify_reports_every_fault_it_finds() {
    let mut document = pinned_document();
    fields(&mut document).remove("head");
    fields(&mut document).insert("count".to_owned(), Value::integer(3));
    // A structural fault is reported whatever else is wrong: the missing head cannot be hidden
    // by the count, and the count cannot be hidden by the head.
    assert_eq!(
        reported(&verify(&document).expect("readable")),
        ["<count>", "<missing-head>"]
    );
}

// gotcha 3, the part that stays true: a chain commits to its last hash. A document whose tail was
// dropped and whose head and count were rewritten to agree verifies clean, and only a verifier
// that knows the head it expects can tell.
#[test]
fn verify_cannot_detect_a_truncation_that_agrees_with_the_count_and_the_head() {
    let mut document = pinned_document();
    entries(&mut document).pop().expect("a tail to drop");
    let remaining = entries(&mut document)
        .first()
        .and_then(|row| row.as_object())
        .and_then(|row| row.get("hash"))
        .and_then(Value::as_text)
        .expect("a hash")
        .to_owned();
    fields(&mut document).insert("count".to_owned(), Value::integer(1));
    fields(&mut document).insert("head".to_owned(), Value::text(remaining));
    assert_eq!(
        reported(&verify(&document).expect("readable")),
        Vec::<String>::new()
    );
}

#[test]
fn verify_reports_urns_in_code_point_order() {
    let mut document = manifest(&[("ledger:item/a", "A"), ("ledger:item/B", "B")])
        .document()
        .expect("sealed");
    // Documents written by hand can arrive in any order; the walk sorts, so the reports follow
    // urn order and not document order.
    entries(&mut document).reverse();
    let breaks = verify(&document).expect("readable");
    assert_eq!(kinds(&breaks), [BreakKind::Order]);
    assert_eq!(
        reported(&breaks),
        ["ledger:item/B"],
        "the descending urn is the one reported"
    );
}

#[test]
fn the_genesis_constant_is_sixty_four_zeros() {
    assert_eq!(GENESIS, "0".repeat(64));
    assert_eq!(GENESIS.len(), 64);
}
