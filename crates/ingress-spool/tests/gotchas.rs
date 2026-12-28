//! Each gotcha, pinned: what the reference does, measured where it could be measured, and what
//! this crate does instead with the reason.

mod support;

use ingress_spool::{Header, Payload, RawValue, Section, plan};
use support::{LIMIT, existing, parts, parts_with, payload};

/// Gotcha 1, the reference's half. `shim.py::maildir_new_filename` (lines 33-37) builds the name
/// from the clock, the process id and the host, so two messages in the same microsecond get the
/// same name, and `os.replace` (line 64) puts the second where the first was.
///
/// Measured: with the clock frozen at 1800000000.123456, two deliveries leave one file, and it
/// holds the second message.
#[test]
fn gotcha_1_two_messages_in_one_microsecond_share_a_name() {
    let first = parts(1_800_000_000, 123_456, 4242, "mail.example");
    let second = parts(1_800_000_000, 123_456, 4242, "mail.example");
    assert_eq!(first.render(), second.render());
}

/// Gotcha 1, this crate's half: a name that is already there is refused, so the plan cannot
/// replace a message.
#[test]
fn gotcha_1_an_occupied_name_yields_no_plan() {
    let taken = parts(1_800_000_000, 123_456, 4242, "mail.example");
    let present = existing(&[taken.render().as_str()]);
    let message = payload(&[("Subject", "second")], "two");
    let refusal = plan(&message, taken, LIMIT, &present).expect_err("the name is taken");
    assert_eq!(refusal.code(), "name_collision");
    assert!(refusal.to_string().contains("would replace"));
}

/// Gotcha 1, the way out: a caller-supplied suffix separates two messages that share a
/// microsecond, and the caller decides what makes it unique.
#[test]
fn gotcha_1_a_caller_supplied_suffix_separates_them() {
    let message = payload(&[("Subject", "second")], "two");
    let first = plan(
        &message,
        parts_with(1_800_000_000, 123_456, 4242, "mail.example", Some("0001")),
        LIMIT,
        &[],
    )
    .expect("a free name");
    let present = existing(&[first.destination_name().as_str()]);
    let second = plan(
        &message,
        parts_with(1_800_000_000, 123_456, 4242, "mail.example", Some("0002")),
        LIMIT,
        &present,
    )
    .expect("a second name that is free");
    assert_ne!(first.destination_name(), second.destination_name());
}

/// Gotcha 2. `shim.py::serialize_message`, line 50: the value is stripped at its ends and written,
/// so the recorded vector "injection as written" contains a second header line the sender never
/// had a header field for.
#[test]
fn gotcha_2_a_value_that_carries_a_header_is_refused() {
    let injected = Header::new("Subject", "Hello\r\nBcc: x@y").expect_err("a second header line");
    assert_eq!(injected.code(), "header_value_control");
    for value in ["a\rb", "a\r b", "a\nb", "a\r\n\r\nb"] {
        let refusal = Header::new("Subject", value).expect_err("a bare line break");
        assert_eq!(refusal.code(), "header_value_control", "value {value:?}");
    }
}

/// Gotcha 2. `shim.py::serialize_message`, line 50: the name is written as it arrives, so the
/// recorded vector "colon in name as written" is `Bad:Name: v`, which any reader splits into two
/// fields.
#[test]
fn gotcha_2_a_name_that_is_not_a_field_name_is_refused() {
    let refused = [
        ("Bad:Name", "a colon makes one line read as two fields"),
        ("Sub ject", "a space is a folded continuation"),
        ("Sub\tject", "a tab is a folded continuation"),
        ("Sub\nject", "a line break ends the header"),
        ("caf\u{e9}", "a field name is ASCII"),
        ("", "an empty name names nothing"),
    ];
    for (name, reason) in refused {
        assert!(
            Header::new(name, "v").is_err(),
            "name {name:?} was accepted: {reason}"
        );
    }
    let empty = Header::new("", "v").expect_err("an empty name");
    assert_eq!(empty.code(), "header_name_missing");
    let colon = Header::new("Bad:Name", "v").expect_err("a colon");
    assert_eq!(colon.code(), "header_name_char");
}

/// Gotcha 2, the line break that is a header value's own: CRLF followed by a space or a tab folds
/// the value into one line, which the reference also writes unchanged.
#[test]
fn gotcha_2_a_folded_continuation_is_allowed() {
    let folded = Header::new("Subject", "line1\r\n line2").expect("a folded value");
    assert_eq!(folded.value(), "line1\r\n line2");
    let tabbed = Header::new("Subject", "line1\r\n\tline2").expect("a tab-folded value");
    assert_eq!(tabbed.value(), "line1\r\n\tline2");
}

/// Gotcha 3. `shim.py::handle`, lines 73-77: the success body is `{"action": "accept"}` and the
/// failure body is `{"action": "accept", "error": ...}`, so a hook that reads the body treats a
/// lost message as delivered. Measured: every failure answers 500 with `action: accept`.
///
/// Here a refusal produces no plan, and therefore no acceptance.
#[test]
fn gotcha_3_a_refusal_is_never_an_acceptance() {
    let message = payload(&[("Subject", "Hello")], "B");
    let taken = parts(1_800_000_000, 123_456, 4242, "mail.example");
    let present = existing(&[taken.render().as_str()]);
    match plan(&message, taken, LIMIT, &present) {
        Ok(_) => panic!("the name is taken"),
        Err(refusal) => {
            let outcome = ingress_spool::Outcome::refused(refusal);
            assert!(!outcome.is_accepted());
            assert_eq!(outcome.code(), "name_collision");
        }
    }
}

/// Gotcha 4. `shim.py::maildir_new_filename`, lines 33-37, reads the clock twice, the process id
/// and the host. Every one of them is a value here, so the same parts give the same name and a
/// test can assert it.
#[test]
fn gotcha_4_every_ambient_reading_is_a_supplied_value() {
    let one = parts(1_800_000_000, 123_456, 4242, "mail.example");
    let two = parts(1_800_000_000, 123_456, 4242, "mail.example");
    assert_eq!(one, two);
    assert_eq!(one.render(), two.render());
    // A different pid, a different microsecond and a different host are all it takes to differ.
    assert_ne!(
        one.render(),
        parts(1_800_000_000, 123_456, 4243, "mail.example").render()
    );
    assert_ne!(
        one.render(),
        parts(1_800_000_000, 123_457, 4242, "mail.example").render()
    );
    assert_ne!(
        one.render(),
        parts(1_800_000_000, 123_456, 4242, "mx.mail.example").render()
    );
}

/// Gotcha 5. `shim.py::handle`, lines 69-72: the body is read at its declared length and handed
/// over, so one sender can fill the disk. The caller supplies the limit here.
#[test]
fn gotcha_5_a_payload_over_the_limit_is_refused() {
    let message = payload(&[("Subject", "Hello")], "Body");
    let size = message.byte_len();
    let refusal = plan(
        &message,
        parts(1_800_000_000, 123_456, 4242, "mail.example"),
        size - 1,
        &[],
    )
    .expect_err("one byte over the limit");
    assert_eq!(refusal.code(), "payload_too_large");
    let reported = refusal.to_string();
    assert!(
        reported.contains(&format!("{size} bytes")),
        "reported: {reported}"
    );
    assert!(reported.contains(&format!("{} bytes", size - 1)));
    assert!(
        plan(
            &message,
            parts(1_800_000_000, 123_456, 4242, "mail.example"),
            size,
            &[]
        )
        .is_ok()
    );
}

/// Gotcha 6. `shim.py::serialize_message`, lines 41-47. Measured: a one-element header list raises
/// `ValueError: not enough values to unpack (expected 2, got 1)`, a header that is a string raises
/// `ValueError: too many values to unpack (expected 2)`, and contents that are a number raise
/// `TypeError: sequence item 2: expected str instance, int found`.
#[test]
fn gotcha_6_every_malformed_body_is_a_typed_refusal() {
    let one_member = RawValue::map(vec![(
        "headers".to_owned(),
        RawValue::list(vec![RawValue::list(vec![RawValue::text("OnlyOne")])]),
    )]);
    let refusal = Payload::from_message(&one_member).expect_err("a one-element pair");
    assert_eq!(refusal.code(), "header_not_pair");

    let bare_string = RawValue::map(vec![(
        "headers".to_owned(),
        RawValue::list(vec![RawValue::text("Subject")]),
    )]);
    let refusal = Payload::from_message(&bare_string).expect_err("a header that is a string");
    assert_eq!(refusal.code(), "header_not_text");

    let number = RawValue::map(vec![("contents".to_owned(), RawValue::other("a number"))]);
    let refusal = Payload::from_message(&number).expect_err("contents that are a number");
    assert_eq!(refusal.code(), "contents_not_text");

    let list = RawValue::map(vec![("headers".to_owned(), RawValue::text("Subject"))]);
    let refusal = Payload::from_message(&list).expect_err("a header list that is a string");
    assert_eq!(refusal.code(), "headers_not_list");

    let text = RawValue::text("{}");
    let refusal = Payload::from_message(&text).expect_err("a message that is a string");
    assert_eq!(refusal.code(), "message_not_object");

    // The position is the entry's own, so a caller can point at it.
    let second = RawValue::map(vec![(
        "serverHeaders".to_owned(),
        RawValue::list(vec![
            RawValue::list(vec![RawValue::text("Received"), RawValue::text("by mx")]),
            RawValue::list(vec![RawValue::text("Broken")]),
        ]),
    )]);
    match Payload::from_message(&second) {
        Err(ingress_spool::Refusal::HeaderNotPair { section, position }) => {
            assert_eq!(section, Section::ServerHeaders);
            assert_eq!(position, 1);
        }
        other => panic!("expected a pair refusal, got {other:?}"),
    }
}

/// Gotcha 6, the shapes a wrong member takes: a null name and a value that is an object.
#[test]
fn gotcha_6_a_pair_whose_members_are_the_wrong_shape_is_refused() {
    let null_name = RawValue::map(vec![(
        "headers".to_owned(),
        RawValue::list(vec![RawValue::list(vec![
            RawValue::null(),
            RawValue::text("v"),
        ])]),
    )]);
    let refusal = Payload::from_message(&null_name).expect_err("a null name");
    assert_eq!(refusal.code(), "header_name_not_text");

    let object_value = RawValue::map(vec![(
        "headers".to_owned(),
        RawValue::list(vec![RawValue::list(vec![
            RawValue::text("Subject"),
            RawValue::map(Vec::new()),
        ])]),
    )]);
    let refusal = Payload::from_message(&object_value).expect_err("an object value");
    assert_eq!(refusal.code(), "header_value_not_text");
}

/// Gotcha 7. `shim.py::serialize_message`, lines 50-53, and the recorded delivery vector: header
/// lines are joined with CRLF while the contents keep the endings they arrived with. Delivering
/// `"a\nb\r\nc"` writes exactly `b"\r\na\nb\r\nc"`.
#[test]
fn gotcha_7_header_lines_are_crlf_and_the_contents_are_untouched() {
    let message = payload(&[("Subject", "Hello")], "a\nb\r\nc");
    assert_eq!(message.bytes(), b"Subject: Hello\r\n\r\na\nb\r\nc".to_vec());
    // And a body of bare LF line endings is not rewritten to CRLF on the way out.
    let bare = payload(&[("Subject", "Hello")], "a\nb\n");
    assert_eq!(bare.bytes(), b"Subject: Hello\r\n\r\na\nb\n".to_vec());
}
