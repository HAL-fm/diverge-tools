//! One page in, records and an observation out.
//!
//! ported: `tests/test_shadow.py::TestShadowFollowRegistry::test_ingest_posts_updates_timestamp`,
//! changed under gotcha 8: the reference stamped `last_synced_at` on the target as it worked, so a
//! sync that dropped every item still claimed to have happened. Here the sync is reported.

mod support;

use shadow_ingest::{
    Config, FeedItem, Media, Payload, Source, SyndicationItem, Target, Timestamp, feed,
    ingest_posts,
};
use support::target;

fn items() -> Vec<SyndicationItem<'static>> {
    // The shapes are `'static` here because every field is a literal: the payloads of this test are
    // written down, not read from anywhere.
    vec![
        SyndicationItem {
            id_str: Some("100"),
            full_text: Some("Post 1"),
            created_at: Some("2026-01-01T00:00:00Z"),
            ..SyndicationItem::default()
        },
        SyndicationItem {
            id_str: Some("101"),
            full_text: Some("Post 2"),
            created_at: Some("2026-01-02T00:00:00Z"),
            ..SyndicationItem::default()
        },
    ]
}

fn syndication_target() -> Target {
    target("wt-1", Source::Syndication, "dev")
}

#[test]
fn ingest_reports_the_sync_instead_of_stamping_the_target() {
    // ported: tests/test_shadow.py::TestShadowFollowRegistry::test_ingest_posts_updates_timestamp
    let target = syndication_target();
    let before = target.clone();
    let page = items()
        .into_iter()
        .map(Payload::Syndication)
        .collect::<Vec<Payload<'_>>>();

    let ingested = ingest_posts(
        &target,
        &page,
        Timestamp::from_unix_seconds(1_000),
        &Config::empty(),
    );

    assert_eq!(ingested.records.len(), 2);
    assert!(ingested.records.iter().all(|record| !record.is_writable()));
    assert_eq!(ingested.observation.target_id, "wt-1");
    assert_eq!(ingested.observation.source, Source::Syndication);
    assert_eq!(
        ingested.observation.observed_at,
        Timestamp::from_unix_seconds(1_000)
    );
    assert_eq!(ingested.observation.received, 2);
    assert_eq!(ingested.observation.kept, 2);
    assert_eq!(ingested.observation.dropped, 0);
    assert!(ingested.observation.is_complete());
    assert!(
        !ingested.observation.is_empty(),
        "two records is not an empty sync"
    );
    assert_eq!(target, before, "the target was not written to");
}

#[test]
fn a_page_that_yielded_nothing_says_so() {
    // gotcha 8: the reference stamped the target even when every item was dropped.
    let target = syndication_target();
    let page = [
        SyndicationItem {
            full_text: Some("no identity"),
            ..SyndicationItem::default()
        },
        SyndicationItem {
            id_str: Some(""),
            full_text: Some("an empty identity is no identity"),
            ..SyndicationItem::default()
        },
    ];
    let payloads = page
        .iter()
        .map(|item| Payload::Syndication(*item))
        .collect::<Vec<Payload<'_>>>();

    let ingested = ingest_posts(
        &target,
        &payloads,
        Timestamp::from_unix_seconds(5),
        &Config::empty(),
    );

    assert!(ingested.records.is_empty());
    assert_eq!(ingested.observation.received, 2);
    assert_eq!(ingested.observation.kept, 0);
    assert_eq!(ingested.observation.dropped, 2);
    assert!(ingested.observation.is_empty());
    assert!(!ingested.observation.is_complete());
}

#[test]
fn a_payload_with_no_timestamp_parses_identically_whatever_the_observation_time() {
    // gotcha 2: the reference fell back to the wall clock, so the record was not a function of the
    // payload. Two different observation times must give the same records.
    let target = syndication_target();
    let page = [Payload::Syndication(SyndicationItem {
        id_str: Some("7"),
        full_text: Some("undated"),
        ..SyndicationItem::default()
    })];

    let early = ingest_posts(
        &target,
        &page,
        Timestamp::from_unix_seconds(0),
        &Config::empty(),
    );
    let late = ingest_posts(
        &target,
        &page,
        Timestamp::from_unix_seconds(1_900_000_000),
        &Config::empty(),
    );

    assert_eq!(early.records, late.records, "the record is a pure function");
    assert_eq!(early.records[0].created_at, None, "no time means no time");
    assert_ne!(
        early.observation.observed_at, late.observation.observed_at,
        "the observation carries the caller's time, and only the observation"
    );
}

#[test]
fn an_unreadable_time_is_absent_rather_than_the_clock() {
    // gotcha 2: a timestamp no grammar reads leaves the record without one.
    let target = syndication_target();
    let page = [Payload::Syndication(SyndicationItem {
        id_str: Some("8"),
        full_text: Some("unreadable date"),
        created_at: Some("yesterday, sometime"),
        ..SyndicationItem::default()
    })];
    let ingested = ingest_posts(
        &target,
        &page,
        Timestamp::from_unix_seconds(0),
        &Config::empty(),
    );
    assert_eq!(ingested.records[0].created_at, None);
}

#[test]
fn the_feed_date_chain_reaches_the_iso_grammar() {
    // gotcha 2: the reference decided whether to try the ISO grammar by comparing the parsed date to
    // the clock, which never matched, so an ISO-dated item got the wall clock instead.
    let target = target("wt-4", Source::Feed, "news-desk");
    let page = [Payload::Feed(FeedItem {
        guid: Some("post-8"),
        title: Some("Iso dated"),
        pub_date: Some("2026-03-15T12:00:00Z"),
        ..FeedItem::default()
    })];
    let ingested = ingest_posts(
        &target,
        &page,
        Timestamp::from_unix_seconds(0),
        &Config::empty(),
    );
    assert_eq!(
        ingested.records[0].created_at,
        Timestamp::parse("2026-03-15T12:00:00Z")
    );
}

#[test]
fn the_same_feed_item_parsed_twice_has_the_same_id() {
    // gotcha 1: the reference built the id from a per-process salted hash, so the same item got a
    // new id after every restart and nothing deduped.
    let target = target("wt-4", Source::Feed, "news-desk");
    let item = FeedItem {
        guid: Some("post-987"),
        title: Some("Stable"),
        ..FeedItem::default()
    };
    let page = [Payload::Feed(item)];

    let first = ingest_posts(
        &target,
        &page,
        Timestamp::from_unix_seconds(0),
        &Config::empty(),
    );
    let second = ingest_posts(
        &target,
        &page,
        Timestamp::from_unix_seconds(1),
        &Config::empty(),
    );

    assert_eq!(first.records[0].id, second.records[0].id);
    assert_eq!(first.records[0].id, "feed-post-987", "the guid verbatim");
    assert_eq!(feed::stable_key("post-987"), "post-987");
}

#[test]
fn a_guid_that_is_not_a_stable_token_names_its_record_by_a_stated_digest() {
    // gotcha 1: the second branch of the rule, spelled out so the value cannot drift silently.
    let odd = "a guid with spaces/and:odd?bytes";
    assert!(!feed::is_stable_token(odd));
    assert_eq!(feed::stable_key(odd), "digest-b85de2223aa0124b");
    assert_eq!(feed::stable_key(odd), feed::stable_key(odd));

    let target = target("wt-4", Source::Feed, "news-desk");
    let page = [Payload::Feed(FeedItem {
        guid: Some(odd),
        title: Some("Odd key"),
        ..FeedItem::default()
    })];
    let ingested = ingest_posts(
        &target,
        &page,
        Timestamp::from_unix_seconds(0),
        &Config::empty(),
    );
    assert_eq!(ingested.records[0].id, "feed-digest-b85de2223aa0124b");

    // A stable token is used verbatim, and the digest form is a separate namespace.
    assert_eq!(feed::stable_key("digest-abc"), "digest-abc");
    assert!(feed::is_stable_token(&"x".repeat(96)));
    assert!(!feed::is_stable_token(&"x".repeat(97)));
    assert!(!feed::is_stable_token("post 987"));
}

#[test]
fn records_come_back_in_the_order_the_payloads_arrived() {
    // ported behaviour: the reference appended in input order and dropped what a parser refused.
    let target = syndication_target();
    let page = [
        SyndicationItem {
            id_str: Some("3"),
            full_text: Some("third"),
            ..SyndicationItem::default()
        },
        SyndicationItem {
            full_text: Some("refused"),
            ..SyndicationItem::default()
        },
        SyndicationItem {
            id_str: Some("1"),
            full_text: Some("first"),
            ..SyndicationItem::default()
        },
    ];
    let payloads = page
        .iter()
        .map(|item| Payload::Syndication(*item))
        .collect::<Vec<Payload<'_>>>();
    let ingested = ingest_posts(
        &target,
        &payloads,
        Timestamp::from_unix_seconds(0),
        &Config::empty(),
    );
    assert_eq!(
        ingested
            .records
            .iter()
            .map(|record| record.id.as_str())
            .collect::<Vec<&str>>(),
        ["syndication-3", "syndication-1"]
    );
}

#[test]
fn a_payload_of_another_shape_is_dropped_and_counted() {
    // A target is watched as one shape, so a page for it holds that shape. A payload of another kind
    // cannot be parsed for this target, and the observation counts it rather than panicking.
    let target = syndication_target();
    let page = [
        Payload::Syndication(SyndicationItem {
            id_str: Some("1"),
            full_text: Some("mine"),
            ..SyndicationItem::default()
        }),
        Payload::Feed(FeedItem {
            guid: Some("other"),
            title: Some("not mine"),
            ..FeedItem::default()
        }),
    ];
    let ingested = ingest_posts(
        &target,
        &page,
        Timestamp::from_unix_seconds(0),
        &Config::empty(),
    );
    assert_eq!(ingested.records.len(), 1);
    assert_eq!(ingested.observation.dropped, 1);
    assert_eq!(page[1].source(), Source::Feed);
    assert_eq!(page[0].source(), Source::Syndication);
}

#[test]
fn media_with_no_location_is_skipped_and_the_item_survives() {
    // ported behaviour: the reference skipped a media entry with no url and kept the record.
    let target = syndication_target();
    let media = [Media::default()];
    let page = [Payload::Syndication(SyndicationItem {
        id_str: Some("9"),
        full_text: Some("nothing to show"),
        extended_media: &media,
        ..SyndicationItem::default()
    })];
    let ingested = ingest_posts(
        &target,
        &page,
        Timestamp::from_unix_seconds(0),
        &Config::empty(),
    );
    assert_eq!(ingested.records.len(), 1);
    assert!(ingested.records[0].attachments.is_empty());
}
