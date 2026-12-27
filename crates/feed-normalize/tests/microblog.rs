//! The microblog mapper: refusals, media, the author fallback, and page order.
//!
//! ported: tests/test_backends.py (the status parser) and ::TestStripHtml. Every case here is also
//! recorded in `tests/vectors/reference.json` with the reference's answer, so this file is the
//! behaviour a reader can check by eye rather than the whole evidence set.

use feed_normalize::{
    Account, Config, MediaType, Origin, Status, StatusMedia, StatusTag, microblog,
    parse_attachment, parse_status,
};

fn status() -> Status<'static> {
    Status {
        id: Some("110"),
        author: Some(Account {
            handle: Some("alice"),
            display_name: Some("Alice"),
        }),
        created_at: Some("2026-09-29T12:00:00.000Z"),
        content: Some("<p>first post</p>"),
        url: Some("https://social.example/@alice/110"),
        ..Status::default()
    }
}

#[test]
fn a_status_maps_to_one_record() {
    let post = parse_status(&status()).expect("a complete status maps");
    assert_eq!(post.id, "110");
    assert_eq!(post.origin, Origin::Microblog);
    assert_eq!(post.content, "first post");
    assert_eq!(post.author.handle, "alice");
    assert_eq!(post.author.display_name, "Alice");
    assert_eq!(post.author.bridge, feed_normalize::Bridge::Native);
    assert_eq!(post.created_at.to_rfc3339(), "2026-09-29T12:00:00+00:00");
    assert_eq!(
        post.url.as_deref(),
        Some("https://social.example/@alice/110")
    );
    assert!(post.attachments.is_empty());
    assert!(post.reactions.is_empty());
    assert_eq!(post.epistemic, None, "a status is never classified");
}

#[test]
fn a_status_needs_no_configuration_at_all() {
    let empty = Config::empty();
    assert!(empty.is_empty());
    let post = parse_status(&status()).expect("an empty config is enough");
    assert_eq!(post.content, "first post");
}

#[test]
fn a_status_with_no_id_or_no_usable_time_is_refused() {
    let mut missing_id = status();
    missing_id.id = None;
    assert!(parse_status(&missing_id).is_none());

    let mut missing_time = status();
    missing_time.created_at = None;
    assert!(parse_status(&missing_time).is_none());

    let mut bad_time = status();
    bad_time.created_at = Some("the day before yesterday");
    assert!(parse_status(&bad_time).is_none());

    let mut empty_time = status();
    empty_time.created_at = Some("");
    assert!(parse_status(&empty_time).is_none());
}

#[test]
fn an_empty_body_or_no_labels_is_still_a_record() {
    let mut sparse = status();
    sparse.content = None;
    sparse.author = None;
    let post = parse_status(&sparse).expect("a status with no body is still a record");
    assert_eq!(post.content, "");
    assert_eq!(post.author.handle, "");
    assert_eq!(post.author.display_name, "");
}

#[test]
fn each_attachment_kind_maps_and_a_kindless_one_is_unknown() {
    let media = [
        StatusMedia {
            id: Some("1"),
            kind: Some("image"),
            url: Some("https://s/i.png"),
            ..StatusMedia::default()
        },
        StatusMedia {
            id: Some("2"),
            kind: Some("video"),
            url: Some("https://s/v.mp4"),
            ..StatusMedia::default()
        },
        StatusMedia {
            id: Some("3"),
            kind: Some("gifv"),
            url: Some("https://s/g.mp4"),
            ..StatusMedia::default()
        },
        StatusMedia {
            id: Some("4"),
            kind: Some("audio"),
            url: Some("https://s/a.mp3"),
            ..StatusMedia::default()
        },
        StatusMedia {
            id: Some("5"),
            kind: Some("hologram"),
            url: Some("https://s/h.bin"),
            ..StatusMedia::default()
        },
        StatusMedia {
            id: Some("6"),
            url: Some("https://s/n.bin"),
            ..StatusMedia::default()
        },
    ];
    let kinds = media
        .iter()
        .map(|entry| {
            parse_attachment(entry)
                .expect("a located attachment maps")
                .media
        })
        .collect::<Vec<MediaType>>();
    assert_eq!(
        kinds,
        vec![
            MediaType::Image,
            MediaType::Video,
            MediaType::Video,
            MediaType::Audio,
            MediaType::Unknown,
            MediaType::Unknown,
        ]
    );

    let mut with_media = status();
    with_media.media = &media;
    let post = parse_status(&with_media).expect("the status survives its media");
    assert_eq!(post.attachments.len(), 6, "order and count are preserved");
    assert_eq!(post.attachments[0].url, "https://s/i.png");
}

#[test]
fn a_media_entry_with_no_location_is_skipped_not_fatal() {
    let media = [
        StatusMedia {
            id: Some("1"),
            kind: Some("image"),
            ..StatusMedia::default()
        },
        StatusMedia {
            id: Some("2"),
            kind: Some("image"),
            preview_url: Some("https://s/p.png"),
            description: Some(""),
            ..StatusMedia::default()
        },
    ];
    let mut with_media = status();
    with_media.media = &media;
    let post = parse_status(&with_media).expect("the status survives a broken attachment");
    assert_eq!(post.attachments.len(), 1);
    assert_eq!(post.attachments[0].url, "https://s/p.png");
    assert_eq!(
        post.attachments[0].alt, None,
        "an empty description is no description"
    );
}

#[test]
fn the_display_name_falls_back_to_the_handle_and_then_to_nothing() {
    let mut empty_name = status();
    empty_name.author = Some(Account {
        handle: Some("bob"),
        display_name: Some(""),
    });
    assert_eq!(
        parse_status(&empty_name).expect("maps").author.display_name,
        "bob"
    );

    let mut no_name = status();
    no_name.author = Some(Account {
        handle: Some("bob"),
        display_name: None,
    });
    assert_eq!(
        parse_status(&no_name).expect("maps").author.display_name,
        "bob"
    );
}

#[test]
fn labels_keep_their_order_and_an_unnamed_one_is_skipped() {
    let tags = [
        StatusTag {
            name: Some("rust"),
            url: Some("https://social.example/tags/rust"),
        },
        StatusTag {
            name: None,
            url: Some("https://social.example/tags/"),
        },
        StatusTag {
            name: Some("ops"),
            url: None,
        },
    ];
    let mut labelled = status();
    labelled.tags = &tags;
    let post = parse_status(&labelled).expect("maps");
    assert_eq!(
        post.tags
            .iter()
            .map(|tag| tag.name.as_str())
            .collect::<Vec<&str>>(),
        vec!["rust", "ops"]
    );
    assert_eq!(
        post.tags[0].url.as_deref(),
        Some("https://social.example/tags/rust")
    );
    assert_eq!(post.tags[1].url, None);
}

#[test]
fn the_location_prefers_the_first_field_and_there_is_none_when_neither_states_one() {
    let mut from_uri = status();
    from_uri.url = None;
    from_uri.uri = Some("https://social.example/users/alice/statuses/110");
    assert_eq!(
        parse_status(&from_uri).expect("maps").url.as_deref(),
        Some("https://social.example/users/alice/statuses/110")
    );

    let mut none = status();
    none.url = None;
    assert_eq!(parse_status(&none).expect("maps").url, None);
}

#[test]
fn visibility_is_recorded_verbatim_apart_from_case_and_padding() {
    let mut with_visibility = status();
    with_visibility.visibility = Some(" Public ");
    assert_eq!(
        parse_status(&with_visibility)
            .expect("maps")
            .visibility
            .as_deref(),
        Some("public")
    );

    let mut none = status();
    none.visibility = Some("  ");
    assert_eq!(parse_status(&none).expect("maps").visibility, None);
}

#[test]
fn a_page_keeps_its_order_and_drops_only_the_refused_rows() {
    let page = [
        Status {
            id: Some("1"),
            created_at: Some("2026-01-01T00:00:00Z"),
            content: Some("a"),
            ..Status::default()
        },
        Status {
            id: None,
            created_at: Some("2026-01-01T00:00:00Z"),
            ..Status::default()
        },
        Status {
            id: Some("3"),
            created_at: Some("2026-01-03T00:00:00Z"),
            content: Some("c"),
            ..Status::default()
        },
        Status {
            id: Some("2"),
            created_at: Some("2026-01-02T00:00:00Z"),
            content: Some("b"),
            ..Status::default()
        },
    ];
    let ids = microblog::parse_statuses(&page)
        .iter()
        .map(|post| post.id.clone())
        .collect::<Vec<String>>();
    assert_eq!(
        ids,
        vec!["1", "3", "2"],
        "page order is preserved, not sorted"
    );
}
