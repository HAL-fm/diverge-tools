//! Date fields outside the calendar become unknown times, never overflows.
//!
//! The rule the module states is that a year which is not four digits is refused. It was stated and
//! not enforced: the digit reader multiplied without a bound, and the instant was assembled without
//! checked arithmetic, so a long enough year overflowed `i64` - a panic in debug, and in release a
//! bogus negative-year instant that looked like a real time.

mod support;

use shadow_ingest::{
    Config, FeedItem, Payload, PublicRecord, RecordBody, Source, Timestamp, ingest_posts,
    parse_feed_item, parse_public_record,
};
use support::target;

fn feed_target() -> shadow_ingest::Target {
    target("feed-1", Source::Feed, "reader@example.org")
}

fn feed_item<'a>(guid: Option<&'a str>, pub_date: Option<&'a str>) -> FeedItem<'a> {
    FeedItem {
        guid,
        title: Some("A title"),
        description: Some("A description"),
        pub_date,
        ..FeedItem::default()
    }
}

/// A year too long for `i64` is refused, not multiplied.
///
/// Nineteen digits is what panicked: `value * 10 + digit` walked past the type's range in the digit
/// reader before any calendar check could see it.
#[test]
fn a_year_that_cannot_fit_the_instant_is_refused() {
    assert_eq!(
        Timestamp::parse("Mon, 16 Mar 9999999999999999999 14:30:00 GMT"),
        None,
        "a nineteen-digit year is refused rather than overflowing"
    );
    assert_eq!(
        Timestamp::parse("Mon, 16 Mar 999999999999999 14:30:00 GMT"),
        None,
        "and so is one the arithmetic would overflow while assembling"
    );
}

/// A year that is not four digits is refused, which is what the module documents.
#[test]
fn a_year_that_is_not_four_digits_is_refused() {
    for year in ["12345", "123", "1", "00000"] {
        assert_eq!(
            Timestamp::parse(&format!("Mon, 16 Mar {year} 14:30:00 GMT")),
            None,
            "the year {year:?} is not four digits"
        );
    }
}

/// The control: a well-formed date still parses to the instant it names.
#[test]
fn a_four_digit_year_still_parses() {
    let parsed =
        Timestamp::parse("Mon, 16 Mar 2026 14:30:00 GMT").expect("a four-digit year is a time");
    assert_eq!(parsed.to_string(), "2026-03-16T14:30:00+00:00");
}

/// An absurd date in a payload leaves the record with no time, and the record still exists.
///
/// The record's identity does not depend on its timestamp, so a payload the crate cannot date is
/// still an item it can carry. The reference would have called it now, or here, overflowed.
#[test]
fn a_feed_item_with_an_unrepresentable_date_keeps_its_record_and_loses_its_time() {
    let target = feed_target();
    let item = feed_item(
        Some("item-1"),
        Some("Mon, 16 Mar 999999999999999 14:30:00 GMT"),
    );
    let ingested = ingest_posts(
        &target,
        &[Payload::Feed(item)],
        Timestamp::from_unix_seconds(0),
        &Config::default(),
    );

    assert_eq!(ingested.records.len(), 1, "the item is still a record");
    assert_eq!(
        ingested.records[0].created_at, None,
        "a time the crate cannot represent is unknown, not a wrapped instant"
    );
    assert_eq!(ingested.records[0].id, "feed-item-1");
}

/// A public record whose path ends in a slash still has a segment, and no empty key.
///
/// An untrimmed path ending in a slash used to yield an empty key, so the record's whole identity was
/// its source label and two such records collided on nothing.
#[test]
fn a_path_ending_in_a_slash_still_names_a_segment() {
    let target = target("pr-1", Source::PublicRecord, "reader@example.org");
    let record = PublicRecord {
        uri: Some("https://example.org/records/"),
        cid: Some("abcdef0123456789"),
        record: RecordBody {
            text: Some("a body"),
            ..RecordBody::default()
        },
        ..PublicRecord::default()
    };

    let parsed = parse_public_record(&record, &target, &Config::default())
        .expect("a path with a segment is a record");
    assert_eq!(
        parsed.id, "public-record-records",
        "the trailing slash is trimmed and the last segment is the key"
    );
}

/// A path with no segment takes its key from the content id.
#[test]
fn a_path_with_no_segment_takes_its_key_from_the_content_id() {
    let target = target("pr-2", Source::PublicRecord, "reader@example.org");
    let record = PublicRecord {
        uri: Some("/"),
        cid: Some("abcdef0123456789"),
        record: RecordBody {
            text: Some("a body"),
            ..RecordBody::default()
        },
        ..PublicRecord::default()
    };

    let parsed = parse_public_record(&record, &target, &Config::default())
        .expect("a content id supplies the key when the path has no segment");
    assert_eq!(
        parsed.id, "public-record-abcdef012345",
        "twelve characters of the id"
    );
}

/// A path with no segment and no content id is not a record at all.
#[test]
fn a_path_with_neither_segment_nor_content_id_is_not_a_record() {
    let target = target("pr-3", Source::PublicRecord, "reader@example.org");
    let record = PublicRecord {
        uri: Some("/"),
        cid: None,
        record: RecordBody {
            text: Some("a body"),
            ..RecordBody::default()
        },
        ..PublicRecord::default()
    };

    assert_eq!(
        parse_public_record(&record, &target, &Config::default()),
        None,
        "an empty key is not an identity"
    );
}

/// The feed placeholder names the key, which is what its documentation says.
///
/// A guid that is not a stable token is encoded into a key, and the placeholder used to be rendered
/// against the raw guid, so its output could carry characters the key had removed.
#[test]
fn the_feed_placeholder_is_rendered_against_the_key() {
    let target = feed_target();
    let config = Config {
        feed_placeholder: Some(
            shadow_ingest::Template::parse("https://example.org/{handle}/{id}")
                .expect("a template"),
        ),
        ..Config::default()
    };

    let item = feed_item(Some("a guid with spaces"), None);
    let parsed = parse_feed_item(&item, &target, &config).expect("an item with a body");

    let url = parsed.url.expect("the placeholder supplies a location");
    assert!(
        url.contains("digest-"),
        "the key for an unquotable guid is a digest, and the placeholder names the key: {url}"
    );
    assert!(
        !url.contains(' '),
        "the raw guid would have carried its space into the location: {url}"
    );
}
