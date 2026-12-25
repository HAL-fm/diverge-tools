//! Golden vectors for `reliquary.canonical/v1`.
//!
//! The expected values here were produced by `scripts/ref-canonical.py`, which carries the
//! reference implementation from loom `scripts/validate.py` unchanged. A port that passes its own
//! tests and disagrees with that script is not a port; it is a second opinion.

use canonical_json::{Kind, Value, canonical_bytes, canonical_sha256, canonical_string, from_json};

const FIXTURE_A: &str = include_str!("vectors/a-as-authored.json");
const FIXTURE_B: &str = include_str!("vectors/b-reformatted.json");

/// `scripts/ref-canonical.py crates/canonical-json/tests/vectors/a-as-authored.json`
const EXPECTED_SHA: &str = "080f1b5d5b16e9fcf3cced3520d0d8f11b320082660e48e999ac0633ea1d8adc";
const EXPECTED_LEN: usize = 763;

fn object(pairs: Vec<(&str, Value)>) -> Value {
    Value::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
}

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

#[test]
fn the_fixture_pair_reaches_identical_bytes() {
    // Different key order, different indentation, signature field present in one and absent in the
    // other: the bytes a signature would cover must not move.
    let a = canonical_bytes(&from_json(FIXTURE_A).expect("fixture A parses")).expect("A");
    let b = canonical_bytes(&from_json(FIXTURE_B).expect("fixture B parses")).expect("B");
    assert_eq!(a, b);
    assert_eq!(a.len(), EXPECTED_LEN);
}

#[test]
fn the_bytes_match_the_reference_implementation() {
    let digest = canonical_sha256(&from_json(FIXTURE_A).expect("fixture A parses")).expect("A");
    assert_eq!(digest, EXPECTED_SHA);
    let digest = canonical_sha256(&from_json(FIXTURE_B).expect("fixture B parses")).expect("B");
    assert_eq!(digest, EXPECTED_SHA);
}

#[test]
fn the_form_is_sorted_compact_utf8_with_no_trailing_newline() {
    let doc = object(vec![
        ("b", Value::Integer(2)),
        ("a", text("x")),
        ("c", Value::Array(vec![Value::Null, Value::Bool(true)])),
    ]);
    assert_eq!(
        canonical_string(&doc).expect("canonical"),
        r#"{"a":"x","b":2,"c":[null,true]}"#
    );
}

#[test]
fn a_float_is_refused_and_the_refusal_names_the_path() {
    let doc = object(vec![(
        "metrics",
        object(vec![("ratio", Value::Float(0.5))]),
    )]);
    let error = canonical_bytes(&doc).expect_err("a float must be refused");
    assert_eq!(error.path(), "root.metrics.ratio");
    assert!(matches!(error.kind(), Kind::FloatRefused(_)), "{error}");
}

#[test]
fn a_failed_parse_of_json_is_an_error_not_a_panic() {
    let error = from_json("{\"a\": }").expect_err("bad JSON must be refused");
    assert!(matches!(error.kind(), Kind::Unparseable(_)), "{error}");
}

#[test]
fn a_float_in_the_input_survives_parsing_so_it_can_be_refused_with_a_path() {
    let parsed = from_json(r#"{"n": 1.5}"#).expect("parses");
    let error = canonical_bytes(&parsed).expect_err("a float must be refused");
    assert_eq!(error.path(), "root.n");
}

#[test]
fn a_non_ascii_key_is_refused() {
    let doc = object(vec![("clé", text("v"))]);
    let error = canonical_bytes(&doc).expect_err("a non-ASCII key must be refused");
    assert!(matches!(error.kind(), Kind::NonAsciiKey(_)), "{error}");
}

#[test]
fn a_non_ascii_value_is_written_as_raw_utf8() {
    // ensure_ascii=False in the reference: values are not escaped.
    let doc = object(vec![("note", text("café ✓"))]);
    let bytes = canonical_bytes(&doc).expect("canonical");
    assert_eq!(
        String::from_utf8(bytes).expect("utf-8"),
        "{\"note\":\"café ✓\"}"
    );
}

#[test]
fn control_characters_use_the_short_escapes_and_lowercase_unicode_escapes() {
    let doc = object(vec![("s", text("a\nb\tc\u{1}d\"e\\f"))]);
    assert_eq!(
        canonical_string(&doc).expect("canonical"),
        r#"{"s":"a\nb\tc\u0001d\"e\\f"}"#
    );
}

#[test]
fn the_signature_field_is_stripped_at_its_root_relative_path_only() {
    let document = object(vec![
        (
            "storage",
            object(vec![
                ("kind", text("controlled-object-store")),
                ("signed_manifest", text("vault:v1:signature")),
            ]),
        ),
        (
            "nested",
            object(vec![(
                "storage",
                object(vec![("signed_manifest", text("not a signature"))]),
            )]),
        ),
    ]);
    let canonical = canonical_string(&document).expect("canonical");
    assert!(!canonical.contains("vault:v1:signature"), "{canonical}");
    assert!(canonical.contains("not a signature"), "{canonical}");
}

// --- timestamps -------------------------------------------------------------

#[test]
fn an_aware_timestamp_becomes_utc_with_a_trailing_z() {
    let typed = object(vec![(
        "at",
        Value::Timestamp("2026-09-22T12:00:00+02:00".into()),
    )]);
    let literal = object(vec![("at", text("2026-09-22T10:00:00Z"))]);
    assert_eq!(
        canonical_bytes(&typed).expect("typed"),
        canonical_bytes(&literal).expect("literal")
    );
}

#[test]
fn an_offset_timestamp_crosses_a_day_boundary_correctly() {
    let typed = object(vec![(
        "at",
        Value::Timestamp("2026-03-01T01:30:00+02:00".into()),
    )]);
    let literal = object(vec![("at", text("2026-02-28T23:30:00Z"))]);
    assert_eq!(
        canonical_bytes(&typed).expect("typed"),
        canonical_bytes(&literal).expect("literal")
    );
}

#[test]
fn a_naive_timestamp_is_written_as_it_is_with_no_zone_invented() {
    let typed = object(vec![("at", Value::Timestamp("2026-09-22T10:00:00".into()))]);
    assert_eq!(
        canonical_string(&typed).expect("canonical"),
        r#"{"at":"2026-09-22T10:00:00"}"#
    );
}

#[test]
fn a_quoted_offset_string_is_never_rewritten() {
    // The trap this crate exists to avoid: the reference normalises datetime *objects*, not
    // strings. A loader that typed everything as text would have to guess, and guessing moves bytes
    // a Python signer never signed.
    let doc = object(vec![("at", text("2026-09-22T12:00:00+02:00"))]);
    assert_eq!(
        canonical_string(&doc).expect("canonical"),
        r#"{"at":"2026-09-22T12:00:00+02:00"}"#
    );
}

#[test]
fn the_fraction_is_written_with_six_digits_or_omitted() {
    // datetime.isoformat(): six digits when there are microseconds, nothing when there are none.
    let doc = object(vec![(
        "at",
        Value::Timestamp("2026-09-22T10:00:00.12Z".into()),
    )]);
    assert_eq!(
        canonical_string(&doc).expect("canonical"),
        r#"{"at":"2026-09-22T10:00:00.120000Z"}"#
    );
    let doc = object(vec![(
        "at",
        Value::Timestamp("2026-09-22T10:00:00.000Z".into()),
    )]);
    assert_eq!(
        canonical_string(&doc).expect("canonical"),
        r#"{"at":"2026-09-22T10:00:00Z"}"#
    );
}

#[test]
fn a_typed_date_is_written_as_a_plain_date() {
    let doc = object(vec![("day", Value::Date("2026-09-22".into()))]);
    assert_eq!(
        canonical_string(&doc).expect("canonical"),
        r#"{"day":"2026-09-22"}"#
    );
}

#[test]
fn something_that_is_not_a_timestamp_is_refused() {
    let doc = object(vec![("at", Value::Timestamp("yesterday".into()))]);
    let error = canonical_bytes(&doc).expect_err("must be refused");
    assert!(matches!(error.kind(), Kind::NotATimestamp(_)), "{error}");
}

// --- integers ---------------------------------------------------------------

#[test]
fn an_integer_above_i64_max_is_written_verbatim() {
    let doc = object(vec![("n", Value::UInteger(u64::MAX))]);
    assert_eq!(
        canonical_string(&doc).expect("canonical"),
        format!(r#"{{"n":{}}}"#, u64::MAX)
    );
}

#[test]
fn canonicalisation_is_idempotent() {
    let once = canonical_string(&from_json(FIXTURE_A).expect("parses")).expect("canonical");
    let twice = canonical_string(&from_json(&once).expect("reparses")).expect("canonical");
    assert_eq!(once, twice);
}
