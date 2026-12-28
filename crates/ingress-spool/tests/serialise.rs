//! The reference's serialisation, pinned case by case.
//!
//! Every test here is `shim.py::serialize_message` (line 40), measured against a running copy of
//! the reference and then restated as a literal. The reference's own test suite does not exist for
//! this module, so each case names the line it came from and what it fixes.

mod support;

use ingress_spool::{Payload, RawValue};
use support::{payload, payload_with};

/// ported: shim.py::serialize_message, lines 47-53. Two headers, then a blank line, then the body.
#[test]
fn headers_then_a_blank_line_then_the_contents() {
    let payload = payload(
        &[("Subject", "Hello"), ("From", "a@example")],
        "Body line\n",
    );
    assert_eq!(
        payload.render(),
        "Subject: Hello\r\nFrom: a@example\r\n\r\nBody line\n"
    );
}

/// ported: shim.py::serialize_message, line 47. `server_headers + headers`: server headers first,
/// and both lists in the order they arrived.
#[test]
fn server_headers_come_first() {
    let payload = payload_with(&[("Received", "by mx")], &[("Subject", "Hello")], "B");
    assert_eq!(
        payload.render(),
        "Received: by mx\r\nSubject: Hello\r\n\r\nB"
    );
}

/// ported: shim.py::serialize_message, line 50. `(value or "").strip()` removes the trailing
/// carriage return a server's header arrives with, which is why the comment there says every
/// header would otherwise be followed by a blank line.
#[test]
fn a_trailing_carriage_return_is_stripped() {
    let payload = payload(&[("Subject", "Hello\r")], "B");
    assert_eq!(payload.render(), "Subject: Hello\r\n\r\nB");
}

/// ported: shim.py::serialize_message, line 50. The same strip removes a leading space.
#[test]
fn a_leading_space_is_stripped() {
    let payload = payload(&[("Subject", " Hello")], "B");
    assert_eq!(payload.render(), "Subject: Hello\r\n\r\nB");
}

/// ported: shim.py::serialize_message, line 50. Both ends at once, carriage return and all.
#[test]
fn whitespace_at_both_ends_is_stripped() {
    let payload = payload(&[("Subject", " Hello \r\n")], "B");
    assert_eq!(payload.render(), "Subject: Hello\r\n\r\nB");
}

/// ported: shim.py::serialize_message, line 50. A null value renders empty, and the line still
/// carries the space after the colon.
#[test]
fn a_null_value_renders_empty() {
    let message = RawValue::map(vec![
        (
            "headers".to_owned(),
            RawValue::list(vec![RawValue::list(vec![
                RawValue::text("X-Empty"),
                RawValue::null(),
            ])]),
        ),
        ("contents".to_owned(), RawValue::text("B")),
    ]);
    let payload = Payload::from_message(&message).expect("a null value is allowed");
    assert_eq!(payload.render(), "X-Empty: \r\n\r\nB");
}

/// ported: shim.py::serialize_message, line 50. An empty string renders exactly as a null does.
#[test]
fn an_empty_value_renders_empty() {
    let payload = payload(&[("X-Empty", "")], "B");
    assert_eq!(payload.render(), "X-Empty: \r\n\r\nB");
}

/// ported: shim.py::serialize_message, lines 41-44. `payload.get("message", {}) or {}`: a body with
/// no message renders as the one line break the blank line adds.
#[test]
fn an_absent_message_renders_one_line_break() {
    let body = RawValue::map(Vec::new());
    let payload = Payload::from_message(body.field("message")).expect("an absent message is empty");
    assert_eq!(payload.render(), "\r\n");
}

/// ported: shim.py::serialize_message, lines 41-44. `or {}` turns a null message into an empty one.
#[test]
fn a_null_message_renders_one_line_break() {
    let payload = Payload::from_message(&RawValue::null()).expect("a null message is empty");
    assert_eq!(payload.render(), "\r\n");
}

/// ported: shim.py::serialize_message, lines 42-44. Null headers, null contents and null server
/// headers each read as empty, so the body is the blank line alone.
#[test]
fn null_headers_and_contents_render_one_line_break() {
    let message = RawValue::map(vec![
        ("headers".to_owned(), RawValue::null()),
        ("contents".to_owned(), RawValue::null()),
        ("serverHeaders".to_owned(), RawValue::null()),
    ]);
    let payload = Payload::from_message(&message).expect("nulls read as empty");
    assert_eq!(payload.render(), "\r\n");
}

/// ported: shim.py::serialize_message, lines 51-53. The contents are appended as one line, so their
/// own CRLF endings survive.
#[test]
fn contents_keep_crlf_endings() {
    let payload = payload(&[("Subject", "Hello")], "a\r\nb\r\n");
    assert_eq!(payload.render(), "Subject: Hello\r\n\r\na\r\nb\r\n");
}

/// ported: shim.py::serialize_message, lines 51-53. Bare LF endings survive too: the contents are
/// never split, joined or translated.
#[test]
fn contents_keep_lf_endings() {
    let payload = payload(&[("Subject", "Hello")], "a\nb");
    assert_eq!(payload.render(), "Subject: Hello\r\n\r\na\nb");
}

/// ported: shim.py::serialize_message, lines 46-53. No headers at all: the blank line is the first
/// thing in the body.
#[test]
fn no_headers_leaves_the_body_only() {
    let payload = payload(&[], "only body");
    assert_eq!(payload.render(), "\r\nonly body");
}

/// ported: shim.py::serialize_message, lines 50-53. Everything is a Python `str`, so UTF-8 arrives
/// and leaves unchanged.
#[test]
fn unicode_is_kept() {
    let payload = payload(&[("Subject", "caf\u{e9}")], "na\u{ef}ve\n");
    assert_eq!(payload.render(), "Subject: caf\u{e9}\r\n\r\nna\u{ef}ve\n");
}

/// ported: shim.py::serialize_message, line 50. A folded value is one line break and a leading
/// space, which the strip leaves alone because it is not at either end.
#[test]
fn a_folded_value_is_kept() {
    let payload = payload(&[("Subject", "line1\r\n line2")], "B");
    assert_eq!(payload.render(), "Subject: line1\r\n line2\r\n\r\nB");
}

/// ported: shim.py::serialize_message, line 50. A value that is whitespace only strips to nothing,
/// so the line keeps the space after the colon and nothing else.
#[test]
fn a_whitespace_only_value_renders_empty() {
    let payload = payload(&[("X-Blank", " \t ")], "B");
    assert_eq!(payload.render(), "X-Blank: \r\n\r\nB");
}
