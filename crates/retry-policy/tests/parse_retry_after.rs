//! The Retry-After vectors: an ASCII decimal number of seconds, and everything else absent.
//!
//! The reference's parser was the language's general-purpose number parser, which also accepted
//! `nan`, `inf`, underscore separators and non-ASCII decimal digits. Those are refusals here, and
//! so are a negative value and exponent notation; each case below records which side of that line
//! it falls on and why the caller sees the backoff either way.

mod support;

use retry_policy::{JitterSample, RetryPolicy, parse_retry_after};
use support::header;

// ported: tests/test_retry.py::test_unparseable_retry_after_is_ignored
// covers: seconds are read, an HTTP date and an absent header are not.
#[test]
fn unparseable_retry_after_is_ignored() {
    assert_eq!(parse_retry_after(None), None);
    assert_eq!(
        parse_retry_after(Some("Wed, 21 Oct 2026 07:28:00 GMT")),
        None
    );
    assert_eq!(header("5"), Some(5.0));
}

// ported: retry.py::parse_retry_after lines 141-149
// covers: every decimal spelling the reference read, which this crate reads to the same value.
#[test]
fn decimal_seconds_are_read() {
    let accepted = [
        ("5", 5.0),
        ("5.5", 5.5),
        (" 5 ", 5.0),
        ("+5", 5.0),
        (".5", 0.5),
        ("0", 0.0),
        ("\t5\t", 5.0),
        ("007", 7.0),
        ("5.50", 5.5),
        ("  +12.25\t", 12.25),
    ];
    for (text, seconds) in accepted {
        assert_eq!(header(text), Some(seconds), "{text:?}");
    }
}

// ported: retry.py::parse_retry_after (values the general-purpose parser accepted)
// covers: the spellings the reference's number parser took that are not a decimal number of
// seconds, each treated as an absent header rather than as a delay.
#[test]
fn values_that_are_not_seconds_are_absent() {
    let refused = [
        "-3",  // a negative wait is not a wait; the reference read -3.0 and ignored it
        "1e3", // exponent notation; the reference read 1000.0
        "1E3",
        "1_0", // an underscore separator; the reference read 10.0
        "nan", // the reference read a NaN, which no clamp repairs
        "inf", // the reference read an infinity, which the cap turned into 30
        "Infinity",
        "5.",       // a trailing dot with no fraction
        ".",        // no digits at all
        "1.2.3",    // two decimal points
        "0x10",     // hexadecimal
        "5, 6",     // a list
        "",         // an empty value
        " ",        // whitespace only
        "+",        // a sign with no digits
        "\u{0665}", // an Arabic-Indic digit, which a general-purpose parser also reads
        "\u{FF15}", // a full-width digit
        "5 seconds",
    ];
    for text in refused {
        assert_eq!(parse_retry_after(Some(text)), None, "{text:?}");
    }
}

// ported: retry.py::delay_for line 86 (`retry_after > 0`)
// covers: an unreadable header leaves the policy on its backoff, so the decision does not depend
// on how the header was refused.
#[test]
fn an_absent_header_falls_through_to_the_backoff() {
    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    for text in ["nan", "-5", "inf", "1e3", ""] {
        let delay = p
            .delay_for(1, parse_retry_after(Some(text)), JitterSample::FULL)
            .expect("attempt 1 is valid");
        assert_eq!(delay.as_secs_f64(), 1.0, "{text:?} must use the backoff");
    }
}

// ported: retry.py::delay_for line 86 (`retry_after > 0`)
// covers: a zero-second header is not a wait, so the backoff is used, exactly as the reference's
// positivity gate did.
#[test]
fn a_zero_second_header_is_not_a_wait() {
    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    let header = parse_retry_after(Some("0")).expect("zero is a number of seconds");
    let delay = p
        .delay_for(1, Some(header), JitterSample::FULL)
        .expect("attempt 1 is valid");
    assert_eq!(delay.as_secs_f64(), 1.0);
}

// ported: retry.py::parse_retry_after (a value with no bound)
// covers: a number of seconds too large for a float saturates rather than becoming an infinity, so
// the policy's cap decides the wait and no delay is ever infinite.
#[test]
fn an_unrepresentable_number_of_seconds_saturates() {
    let digits = "9".repeat(400);
    let header = parse_retry_after(Some(&digits)).expect("a decimal number of seconds");
    assert!(header.as_secs_f64().is_finite());

    let p = RetryPolicy::new(1.0, 30.0, 4).expect("a valid policy");
    let delay = p
        .delay_for(1, Some(header), JitterSample::FULL)
        .expect("attempt 1 is valid");
    assert_eq!(delay.as_secs_f64(), 30.0);
}
