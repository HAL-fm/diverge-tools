//! The canonical form against the reference's bytes.
//!
//! Every hex and every byte string here was produced by running the reference's canonicaliser
//! over the same payload; `tests/vectors/chain.json` holds the same cases as data, and this file
//! pins them a second time as literals so a failure names the case rather than a table index.
//!
//! The non-ASCII payloads are built from `\u{...}` escapes and the expected bytes are written as
//! `\x` byte strings, so this source file stays ASCII while the vectors pin UTF-8.

use hash_chain_manifest::{CANONICAL_FORM, Error, Integer, MAX_DEPTH, Value, canonical_bytes};

fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("canonical bytes are UTF-8")
}

// ported: tests/test_manifest.py::test_canonical_ignores_key_order
// covers canonical(): object keys are sorted at every level, compact separators, and the exact
// bytes of a nested object.
#[test]
fn canonical_ignores_key_order() {
    let first = Value::object([("b", Value::integer(1)), ("a", Value::integer(2))]);
    let second = Value::object([("a", Value::integer(2)), ("b", Value::integer(1))]);
    assert_eq!(
        canonical_bytes(&first).expect("integers only"),
        canonical_bytes(&second).expect("integers only")
    );

    let nested = Value::object([(
        "a",
        Value::Array(vec![
            Value::integer(1),
            Value::object([("z", Value::integer(0)), ("y", Value::integer(1))]),
        ]),
    )]);
    assert_eq!(
        text(&canonical_bytes(&nested).expect("integers only")),
        "{\"a\":[1,{\"y\":1,\"z\":0}]}"
    );
}

#[test]
fn canonical_writes_non_ascii_as_utf8_not_as_escapes() {
    let payload = Value::object([("s", Value::text("caf\u{e9} \u{2014} \u{65e5}".to_owned()))]);
    assert_eq!(
        canonical_bytes(&payload).expect("text only"),
        b"{\"s\":\"caf\xc3\xa9 \xe2\x80\x94 \xe6\x97\xa5\"}"
    );
}

#[test]
fn canonical_writes_integers_of_any_size_and_the_three_literals() {
    let payload = Value::object([
        ("n", Value::integer(-5)),
        (
            "big",
            Value::Integer(Integer::from_decimal("1180591620717411303424").expect("decimal")),
        ),
        ("t", Value::Bool(true)),
        ("z", Value::Null),
    ]);
    assert_eq!(
        text(&canonical_bytes(&payload).expect("no floats")),
        "{\"big\":1180591620717411303424,\"n\":-5,\"t\":true,\"z\":null}"
    );
}

#[test]
fn canonical_escapes_the_control_characters() {
    let controls = "\u{0}\u{1}\u{7}\u{8}\t\n\u{b}\u{c}\r\u{1f}\u{7f}";
    let payload = Value::object([("ctrl", Value::text(controls))]);
    assert_eq!(
        text(&canonical_bytes(&payload).expect("text only")),
        "{\"ctrl\":\"\\u0000\\u0001\\u0007\\b\\t\\n\\u000b\\f\\r\\u001f\u{7f}\"}"
    );
}

#[test]
fn canonical_escapes_quotes_and_backslashes() {
    let payload = Value::object([("q", Value::text("a\"b\\c"))]);
    assert_eq!(
        text(&canonical_bytes(&payload).expect("text only")),
        "{\"q\":\"a\\\"b\\\\c\"}"
    );
}

#[test]
fn canonical_writes_line_and_paragraph_separators_raw() {
    // `json.dumps(..., ensure_ascii=False)` escapes these only when it escapes everything; the
    // reference does not, so neither does this crate.
    let payload = Value::object([("u", Value::text("\u{2028}\u{2029}"))]);
    assert_eq!(
        canonical_bytes(&payload).expect("text only"),
        b"{\"u\":\"\xe2\x80\xa8\xe2\x80\xa9\"}"
    );
}

#[test]
fn canonical_writes_no_negative_zero() {
    // The reference's integers are Python's: `-0` is `0` and `-2 ** 70` keeps its sign.
    let payload = Value::object([
        ("neg0", Value::integer(0)),
        (
            "bigN",
            Value::Integer(
                Integer::from_decimal("-0001180591620717411303424")
                    .expect("decimal with leading zeros"),
            ),
        ),
    ]);
    assert_eq!(
        text(&canonical_bytes(&payload).expect("no floats")),
        "{\"bigN\":-1180591620717411303424,\"neg0\":0}"
    );
    assert_eq!(
        Integer::from_decimal("-0").expect("decimal").to_string(),
        "0"
    );
}

// gotcha 1: the reference's docstring refused floats and its serialiser wrote them. The type is
// refused here, with a stable code, so no chain is ever sealed over one language's formatting of
// a number.
#[test]
fn canonical_refuses_every_float() {
    for float in [
        1.5,
        0.1,
        1e300,
        1e-7,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        let payload = Value::object([("f", Value::Float(float))]);
        let refused = canonical_bytes(&payload).expect_err("a float is refused");
        assert_eq!(refused.code(), "float_refused", "{float:?}");
        assert!(matches!(refused, Error::FloatRefused { .. }), "{float:?}");
    }
}

#[test]
fn canonical_refuses_a_float_nested_anywhere() {
    let payload = Value::object([(
        "rows",
        Value::Array(vec![Value::object([("amount", Value::Float(2.5))])]),
    )]);
    assert_eq!(
        canonical_bytes(&payload)
            .expect_err("a nested float is refused")
            .code(),
        "float_refused"
    );
}

#[test]
fn canonical_refuses_a_value_that_nests_past_the_bound() {
    let mut deep = Value::Null;
    for _ in 0..MAX_DEPTH {
        deep = Value::Array(vec![deep]);
    }
    assert!(
        canonical_bytes(&deep).is_ok(),
        "value nested exactly to the bound still writes"
    );
    let too_deep = Value::Array(vec![deep]);
    assert_eq!(
        canonical_bytes(&too_deep)
            .expect_err("one past the bound")
            .code(),
        "too_deep"
    );
}

#[test]
fn canonical_form_is_named() {
    assert_eq!(CANONICAL_FORM, "compact-sorted-json/v1");
}

#[test]
fn integer_reads_json_decimal_text() {
    for (text, shown) in [
        ("0", "0"),
        ("-0", "0"),
        ("000", "0"),
        ("7", "7"),
        ("-7", "-7"),
        ("-007", "-7"),
    ] {
        assert_eq!(
            Integer::from_decimal(text)
                .expect("json integer text")
                .to_string(),
            shown,
            "{text:?}"
        );
    }
    for refused in ["", "-", "+1", "1.5", "1e5", " 1", "1 ", "--1", "0x10"] {
        assert_eq!(
            Integer::from_decimal(refused)
                .expect_err("not an integer")
                .code(),
            "not_an_integer",
            "{refused:?}"
        );
    }
}

#[test]
fn integer_reads_back_as_i64_when_it_fits() {
    assert_eq!(Integer::from_i64(-7).as_i64(), Some(-7));
    assert_eq!(Integer::from_i64(0).as_i64(), Some(0));
    assert_eq!(Integer::from_usize(3).as_i64(), Some(3));
    assert_eq!(
        Integer::from_decimal("1180591620717411303424")
            .expect("decimal")
            .as_i64(),
        None
    );
}

// gotcha 6: a JSON object key is text here, so the reference's mixed-key `TypeError` and its
// `true` -> "true" rewrite cannot be built.
#[test]
fn object_keys_are_text_only() {
    let object = Value::object([("true", Value::integer(1))]);
    assert_eq!(
        text(&canonical_bytes(&object).expect("no floats")),
        "{\"true\":1}"
    );
    // The reference wrote `{"true":1}` for a boolean key and raised when a string key sat beside
    // it. There is no shape here to express either; a key is a `String` by construction.
    assert_eq!(
        object
            .as_object()
            .and_then(|map| map.keys().next())
            .map(String::as_str),
        Some("true")
    );
}
