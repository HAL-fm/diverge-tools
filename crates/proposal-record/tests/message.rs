//! The message vectors, all measured against the reference's `parse_rfc822` (lines 56-69) before
//! they were written down here.
//!
//! Named by behaviour, with the vector inline. Non-ASCII text is written as escapes so this file
//! stays ASCII; the bytes it produces are the non-ASCII ones the reference was measured on.

mod support;

use proposal_record::{EMPTY_QUERY, Message, UNKNOWN_SENDER};

fn parsed(text: &str) -> (String, String, String) {
    let message = Message::parse(text);
    (
        message.from().to_owned(),
        message.subject().to_owned(),
        message.body().to_owned(),
    )
}

fn triplet(from: &str, subject: &str, body: &str) -> (String, String, String) {
    (from.to_owned(), subject.to_owned(), body.to_owned())
}

#[test]
fn crlf_and_lf_parse_alike() {
    let crlf = "From: a@example.com\r\nSubject: s\r\n\r\nbody";
    let lf = "From: a@example.com\nSubject: s\n\nbody";
    assert_eq!(parsed(crlf), parsed(lf));
    assert_eq!(parsed(crlf), triplet("a@example.com", "s", "body"));
}

#[test]
fn a_crlf_header_block_with_an_lf_separator_parses() {
    assert_eq!(
        parsed("From: a\r\nSubject: s\n\nbody"),
        triplet("a", "s", "body")
    );
}

#[test]
fn an_lf_header_block_with_a_crlf_separator_parses() {
    assert_eq!(
        parsed("From: a\nSubject: s\r\n\r\nbody"),
        triplet("a", "s", "body")
    );
}

#[test]
fn no_separator_means_all_headers_and_an_empty_body() {
    assert_eq!(
        parsed("From: a@example.com\nSubject: s"),
        triplet("a@example.com", "s", "")
    );
}

#[test]
fn an_empty_message_has_no_sender_no_subject_and_no_body() {
    assert_eq!(parsed(""), triplet(UNKNOWN_SENDER, "", ""));
    assert_eq!(UNKNOWN_SENDER, "unknown");
}

#[test]
fn a_body_only_message_has_an_unknown_sender_and_that_body() {
    assert_eq!(parsed("\n\nhello"), triplet(UNKNOWN_SENDER, "", "hello"));
}

#[test]
fn a_duplicate_from_keeps_the_first() {
    assert_eq!(
        parsed("From: first@example.com\nFrom: second@example.com\n\nb"),
        triplet("first@example.com", "", "b")
    );
}

#[test]
fn a_duplicate_subject_keeps_the_first() {
    assert_eq!(
        parsed("Subject: one\nSubject: two\n\nb"),
        triplet(UNKNOWN_SENDER, "one", "b")
    );
}

#[test]
fn header_names_are_case_insensitive() {
    assert_eq!(
        parsed("FROM: A@example.com\nSuBjEcT: S\n\nb"),
        triplet("A@example.com", "S", "b")
    );
}

#[test]
fn a_folded_continuation_line_is_dropped_and_the_header_keeps_its_first_part() {
    // The continuation has no colon, so it is not a header and the folded value is lost. Gotcha 5:
    // kept for parity, documented in `Message::parse`.
    assert_eq!(
        parsed("Subject: hello\n continued\n\nbody"),
        triplet(UNKNOWN_SENDER, "hello", "body")
    );
}

#[test]
fn a_continuation_with_a_colon_is_read_as_its_own_header() {
    // Gotcha 5, the other half: the folded line looks like a header, so the subject stays `hello`
    // and a header called `b` appears. Documented, not fixed.
    let message = Message::parse("Subject: hello\n b: c\n\nbody");
    assert_eq!(message.subject(), "hello");
    assert_eq!(message.body(), "body");
}

#[test]
fn a_value_keeps_its_inner_colons() {
    assert_eq!(
        parsed("Subject: re: hello: there\n\nb"),
        triplet(UNKNOWN_SENDER, "re: hello: there", "b")
    );
}

#[test]
fn a_line_without_a_colon_is_skipped() {
    assert_eq!(
        parsed("garbage line\nSubject: s\n\nb"),
        triplet(UNKNOWN_SENDER, "s", "b")
    );
}

#[test]
fn a_leading_space_before_a_header_name_is_stripped() {
    assert_eq!(
        parsed("  From: a@example.com\n\nb"),
        triplet("a@example.com", "", "b")
    );
}

#[test]
fn the_body_keeps_interior_blank_lines_and_is_stripped_at_both_ends() {
    assert_eq!(
        parsed("Subject: s\n\na\n\n\n b \n"),
        triplet(UNKNOWN_SENDER, "s", "a\n\n\n b")
    );
}

#[test]
fn non_ascii_headers_and_bodies_pass_through() {
    assert_eq!(
        parsed("From: caf\u{e9}@example.com\nSubject: b\u{f6}dy\n\n\u{e9}t\u{e9} \u{fffd}"),
        triplet(
            "caf\u{e9}@example.com",
            "b\u{f6}dy",
            "\u{e9}t\u{e9} \u{fffd}"
        )
    );
}

// --- query = body or subject or "(empty)" (`process`, line 112) --------------------------------

#[test]
fn a_non_empty_body_wins_the_query() {
    assert_eq!(
        Message::parse(support::RAW).query(),
        "please check the authority"
    );
}

#[test]
fn an_empty_body_falls_back_to_the_subject() {
    assert_eq!(Message::parse("Subject: s\n\n").query(), "s");
}

#[test]
fn a_whitespace_only_body_falls_back_to_the_subject() {
    // The body is stripped before the reference tests it, so whitespace is empty by then.
    assert_eq!(Message::parse("Subject: s\n\n  \t \n").query(), "s");
}

#[test]
fn an_empty_body_and_an_empty_subject_give_the_placeholder() {
    assert_eq!(Message::parse("").query(), EMPTY_QUERY);
    assert_eq!(EMPTY_QUERY, "(empty)");
    assert!(Message::parse("").is_empty());
}

#[test]
fn a_message_built_from_parts_answers_the_query_by_the_same_rule() {
    let blank_body = Message::from_parts("a@example.com", "subject", "  ");
    assert_eq!(blank_body.query(), "subject");
    let both = Message::from_parts("a@example.com", "", "");
    assert_eq!(both.query(), EMPTY_QUERY);
    let body = Message::from_parts("a@example.com", "subject", " body ");
    assert_eq!(body.query(), "body");
}
