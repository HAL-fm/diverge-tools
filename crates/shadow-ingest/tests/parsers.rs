//! The four parsers, against the reference's own cases.
//!
//! ported: `tests/test_shadow.py::TestParsers`, one test per payload shape. The source's test names
//! carry four product names, so each test here is named for the shape it covers and the comment
//! above says which source case it is. The fixtures are the source's, with every product name,
//! product host and product identifier replaced by a generic example.

mod support;

use shadow_ingest::{
    Access, FederatedStatus, FeedItem, Media, MediaType, PublicRecord, RecordBody, SyndicationItem,
    parse_federated_status, parse_feed_item, parse_public_record, parse_syndication_item,
};
use support::{config, target};

#[test]
fn syndication_item_maps_to_one_read_only_record() {
    // ported: tests/test_shadow.py::TestParsers, the syndication case
    let config = config();
    let target = {
        let mut target = target("wt-1", shadow_ingest::Source::Syndication, "@developer");
        target.display_name = Some("Dev User".to_owned());
        target
    };
    let media = [Media {
        id: Some("9988"),
        url: Some("https://cdn.example/media/test.jpg"),
        alternate_url: None,
        kind: Some("photo"),
        alt: Some("Agent Architecture"),
    }];
    let hashtags = [Some("agents"), Some("design")];
    let item = SyndicationItem {
        id_str: Some("1234567890"),
        full_text: Some("Building sovereign agents with a public protocol! #agents #design"),
        created_at: Some("Wed Oct 10 20:19:24 +0000 2018"),
        extended_media: &media,
        hashtags: &hashtags,
        ..SyndicationItem::default()
    };

    let record = parse_syndication_item(&item, &target, &config).expect("the item maps");

    assert_eq!(record.id, "syndication-1234567890");
    assert_eq!(record.access, Access::ReadOnly);
    assert!(!record.is_writable());
    assert_eq!(record.source_label(), "syndication");
    assert_eq!(
        record.target_handle, "@developer",
        "the handle as registered"
    );
    assert_eq!(record.author.handle, "developer", "the cleaned handle");
    assert_eq!(record.author.display_name, "Dev User");
    assert!(record.content.contains("sovereign agents"));
    assert_eq!(record.attachments.len(), 1);
    assert_eq!(record.attachments[0].media, MediaType::Image);
    assert_eq!(
        record.attachments[0].url,
        "https://cdn.example/media/test.jpg"
    );
    assert_eq!(
        record.attachments[0].alt.as_deref(),
        Some("Agent Architecture")
    );
    assert_eq!(
        record
            .tags
            .iter()
            .map(|tag| tag.name.as_str())
            .collect::<Vec<&str>>(),
        ["agents", "design"]
    );
    assert_eq!(
        record.url.as_deref(),
        Some("https://syndication.example/developer/status/1234567890")
    );
}

#[test]
fn federated_status_maps_markup_to_text() {
    // ported: tests/test_shadow.py::TestParsers, the federated-status case
    let config = config();
    let target = {
        let mut target = target(
            "wt-2",
            shadow_ingest::Source::FederatedStatus,
            "bot@social.example",
        );
        target.display_name = Some("Public Bot".to_owned());
        target
    };
    let media = [Media {
        id: Some("med-1"),
        url: Some("https://social.example/media/video.mp4"),
        alternate_url: None,
        kind: Some("video"),
        alt: Some("Demo video"),
    }];
    let tags = [Some("protocol"), None];
    let status = FederatedStatus {
        id: Some("10987654321"),
        content: Some("<p>Hello from <strong>the public web</strong>!</p>"),
        created_at: Some("2026-03-15T12:00:00Z"),
        url: Some("https://social.example/@bot/10987654321"),
        media: &media,
        tags: &tags,
    };

    let record = parse_federated_status(&status, &target, &config).expect("the status maps");

    assert_eq!(record.id, "federated-status-10987654321");
    assert_eq!(record.access, Access::ReadOnly);
    assert_eq!(record.source_label(), "federated-status");
    assert_eq!(record.content, "Hello from the public web!");
    assert_eq!(record.attachments.len(), 1);
    assert_eq!(record.attachments[0].media, MediaType::Video);
    assert_eq!(
        record.attachments[0].url,
        "https://social.example/media/video.mp4"
    );
    assert_eq!(record.tags.len(), 1, "a tag entry with no name is skipped");
    assert_eq!(record.tags[0].name, "protocol");
}

#[test]
fn public_record_keys_on_the_last_path_segment() {
    // ported: tests/test_shadow.py::TestParsers, the public-record case
    let config = config();
    let target = target(
        "wt-3",
        shadow_ingest::Source::PublicRecord,
        "alice.record.example",
    );
    let images = [shadow_ingest::EmbedImage {
        thumb: Some("https://cdn.example/img/thumb.jpg"),
        blob_link: None,
        alt: Some("Artwork"),
    }];
    let record_input = PublicRecord {
        uri: Some("store://subject-123/role.record.post/3jxk7"),
        cid: Some("bafyreicid"),
        value: Some(RecordBody {
            text: Some("Decentralized record post"),
            created_at: Some("2026-04-01T10:00:00.000Z"),
            embed_kind: Some("role.embed.images"),
            images: &images,
        }),
        record: RecordBody::default(),
    };

    let record = parse_public_record(&record_input, &target, &config).expect("the record maps");

    assert_eq!(record.id, "public-record-3jxk7");
    assert_eq!(record.access, Access::ReadOnly);
    assert_eq!(record.source_label(), "public-record");
    assert_eq!(record.content, "Decentralized record post");
    assert_eq!(record.attachments.len(), 1);
    assert_eq!(record.attachments[0].media, MediaType::Image);
    assert_eq!(
        record.attachments[0].url,
        "https://cdn.example/img/thumb.jpg"
    );
    assert_eq!(
        record.url.as_deref(),
        Some("https://record.example/profile/alice.record.example/post/3jxk7")
    );
}

#[test]
fn feed_item_composes_the_title_and_the_description() {
    // ported: tests/test_shadow.py::TestParsers, the feed case
    let config = config();
    let target = {
        let mut target = target("wt-4", shadow_ingest::Source::Feed, "news-desk");
        target.display_name = Some("News Desk".to_owned());
        target.endpoint_url = Some("https://news.example/feed.xml".to_owned());
        target
    };
    let item = FeedItem {
        guid: Some("post-987"),
        title: Some("Quantum Mesh Unveiled"),
        description: Some("<p>A breakthrough in zero-trust mesh architecture.</p>"),
        pub_date: Some("Mon, 16 Mar 2026 14:30:00 GMT"),
        link: Some("https://news.example/post-987"),
        enclosure: Some(shadow_ingest::Enclosure {
            url: Some("https://news.example/audio/ep1.mp3"),
            mime: Some("audio/mpeg"),
        }),
        ..FeedItem::default()
    };

    let record = parse_feed_item(&item, &target, &config).expect("the item maps");

    assert_eq!(record.id, "feed-post-987");
    assert_eq!(record.access, Access::ReadOnly);
    assert_eq!(record.source_label(), "feed");
    assert!(record.content.contains("Quantum Mesh Unveiled"));
    assert!(record.content.contains("zero-trust mesh"));
    assert_eq!(record.attachments.len(), 1);
    assert_eq!(record.attachments[0].media, MediaType::Audio);
    assert_eq!(
        record.attachments[0].url,
        "https://news.example/audio/ep1.mp3"
    );
    assert_eq!(record.url.as_deref(), Some("https://news.example/post-987"));
}
