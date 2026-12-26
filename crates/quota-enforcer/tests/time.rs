//! The RFC 3339 shape the reference accepts, and the shapes it refuses.
//!
//! Go parses `asOf` with `time.RFC3339`, so the port has to agree on what that means: seconds precision, an
//! optional fraction, `Z` or a numeric offset, and a civil date that exists. A parser that accepted more
//! would make the port's notion of "stale" reachable by text the reference refused.

use quota_enforcer::Timestamp;
use quota_enforcer::time::{days_in_month, is_leap_year};

const EPOCH_2026: i64 = 1_767_225_600;

#[test]
fn a_whole_second_timestamp_parses() {
    let stamp = Timestamp::parse_rfc3339("2026-01-01T00:00:00Z").expect("a timestamp");
    assert_eq!(stamp.secs(), EPOCH_2026);
    assert_eq!(stamp.nanos(), 0);
    assert_eq!(stamp.to_string(), "2026-01-01T00:00:00Z");
}

#[test]
fn an_offset_is_the_same_instant() {
    // The reference parses offsets; a port that only accepted `Z` would refuse what the producer sends.
    for text in [
        "2026-01-01T01:00:00+01:00",
        "2025-12-31T19:00:00-05:00",
        "2026-01-01T05:30:00+05:30",
        "2026-01-01T00:00:00+00:00",
    ] {
        let stamp =
            Timestamp::parse_rfc3339(text).unwrap_or_else(|error| panic!("{text}: {error}"));
        assert_eq!(stamp.secs(), EPOCH_2026, "{text}");
    }
}

#[test]
fn a_fraction_is_kept_to_the_nanosecond() {
    let cases = [
        ("2026-01-01T00:00:00.5Z", 500_000_000),
        ("2026-01-01T00:00:00.000000001Z", 1),
        ("2026-01-01T00:00:00.123456789Z", 123_456_789),
        ("2026-01-01T00:00:00.000Z", 0),
    ];
    for (text, nanos) in cases {
        let stamp =
            Timestamp::parse_rfc3339(text).unwrap_or_else(|error| panic!("{text}: {error}"));
        assert_eq!(stamp.nanos(), nanos, "{text}");
    }
}

#[test]
fn a_timestamp_this_parser_refuses_is_one_go_refuses() {
    for text in [
        "",
        "not-a-timestamp",
        "2026-01-01",                      // no time
        "2026-01-01T00:00:00",             // no offset
        "2026-01-01 00:00:00Z",            // a space instead of T
        "2026-01-01T00:00:00z",            // lowercase z
        "2026-13-01T00:00:00Z",            // a month that does not exist
        "2026-02-30T00:00:00Z",            // a day February does not have
        "2026-01-01T24:00:00Z",            // an hour out of range
        "2026-01-01T00:60:00Z",            // a minute out of range
        "2026-01-01T00:00:60Z", // a leap second: RFC 3339 permits 60, Go's layout does not
        "2026-01-01T00:00:00.Z", // a fraction with no digits
        "2026-01-01T00:00:00.1234567890Z", // more than nanosecond precision
        "2026-01-01T00:00:00Z ", // trailing space
        "2026-01-01T00:00:00+24:00", // an offset out of range
        "2026-01-01T00:00:00+0100", // an offset without the colon
        "2026-1-01T00:00:00Z",  // not zero padded
    ] {
        assert!(
            Timestamp::parse_rfc3339(text).is_err(),
            "{text:?} was accepted"
        );
    }
}

#[test]
fn a_leap_day_is_a_real_day_only_in_a_leap_year() {
    assert!(Timestamp::parse_rfc3339("2024-02-29T00:00:00Z").is_ok());
    assert!(Timestamp::parse_rfc3339("2025-02-29T00:00:00Z").is_err());
    assert!(Timestamp::parse_rfc3339("1900-02-29T00:00:00Z").is_err());
    assert!(Timestamp::parse_rfc3339("2000-02-29T00:00:00Z").is_ok());
}

#[test]
fn a_timestamp_before_the_epoch_parses() {
    // Not a refusal: a reading's age is a difference, and a difference is meaningful on either side.
    let stamp = Timestamp::parse_rfc3339("1969-12-31T23:59:59Z").expect("a timestamp");
    assert_eq!(stamp.secs(), -1);
    assert!(stamp < Timestamp::epoch());
}

#[test]
fn the_display_round_trips_and_keeps_a_fraction_only_when_there_is_one() {
    for text in [
        "2026-01-01T00:00:00Z",
        "2026-01-01T00:00:00.5Z",
        "2024-02-29T12:34:56Z",
        "1969-12-31T23:59:59Z",
    ] {
        let stamp = Timestamp::parse_rfc3339(text).expect("a timestamp");
        assert_eq!(stamp.to_string(), text);
        assert_eq!(
            Timestamp::parse_rfc3339(&stamp.to_string()).expect("re-parsed"),
            stamp
        );
    }
}

#[test]
fn an_age_is_signed_so_skew_is_visible() {
    let later = Timestamp::parse_rfc3339("2026-01-01T00:00:10Z").expect("a timestamp");
    let earlier = Timestamp::parse_rfc3339("2026-01-01T00:00:00Z").expect("a timestamp");
    assert_eq!(later.age_nanos(earlier), 10_000_000_000);
    assert_eq!(earlier.age_nanos(later), -10_000_000_000);
    assert_eq!(earlier.age_nanos(earlier), 0);
}

#[test]
fn an_age_crosses_a_day_boundary() {
    let before = Timestamp::parse_rfc3339("2025-12-31T23:59:59Z").expect("a timestamp");
    let after = Timestamp::parse_rfc3339("2026-01-01T00:00:01Z").expect("a timestamp");
    assert_eq!(after.age_nanos(before), 2_000_000_000);
    assert_eq!(after.secs() - before.secs(), 2);
}

#[test]
fn the_calendar_helpers_agree_with_the_parser() {
    assert!(is_leap_year(2024));
    assert!(!is_leap_year(2025));
    assert_eq!(days_in_month(2024, 2), 29);
    assert_eq!(days_in_month(2025, 2), 28);
    assert_eq!(days_in_month(2026, 12), 31);
    assert_eq!(days_in_month(2026, 13), 0);
}

#[test]
fn a_refused_timestamp_says_what_was_wrong() {
    let error = Timestamp::parse_rfc3339("2026-02-30T00:00:00Z").expect_err("an impossible date");
    assert_eq!(error.text(), "2026-02-30T00:00:00Z");
    assert!(!error.problem().is_empty());
    assert!(error.to_string().contains("2026-02-30"));
}
