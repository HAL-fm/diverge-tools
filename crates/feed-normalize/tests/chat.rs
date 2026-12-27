//! The chat mapper: ghost handles with and without a homeserver, bridged and native events, the two
//! event shapes, and the precedence rules the caller's declaration controls.
//!
//! ported: the chat-event test module::TestParseEvent, ::TestBridgeProtocolDetection,
//! ::TestAuthorIdentityParsing, ::TestMSC4501AndRichEvents.

use feed_normalize::{
    Bridge, BridgeEntry, BridgeRule, ChatEvent, ChatMedia, ChatRules, Config, HandleShape,
    MediaType, Origin, chat,
};

fn rules() -> ChatRules {
    ChatRules {
        bridges: vec![
            BridgeEntry {
                label: "microblog".to_owned(),
                shape: HandleShape::AccountAtHost,
            },
            BridgeEntry {
                label: "chat".to_owned(),
                shape: HandleShape::Labelled {
                    scheme: "chat".to_owned(),
                },
            },
            BridgeEntry {
                label: "agent".to_owned(),
                shape: HandleShape::Agent {
                    label: "Agent".to_owned(),
                },
            },
        ],
        bridge_rules: vec![
            BridgeRule::Room {
                marker: "agent-traces".to_owned(),
                label: "agent".to_owned(),
            },
            BridgeRule::Sender {
                prefix: "_agent_".to_owned(),
                label: "agent".to_owned(),
            },
            BridgeRule::Sender {
                prefix: "_micro_".to_owned(),
                label: "microblog".to_owned(),
            },
            BridgeRule::Event {
                prefix: "social.".to_owned(),
                label: "microblog".to_owned(),
            },
            BridgeRule::Sender {
                prefix: "_chat_".to_owned(),
                label: "chat".to_owned(),
            },
        ],
        homeservers: vec!["example.com".to_owned()],
        message_kinds: vec!["note".to_owned()],
        post_kinds: vec!["social.post".to_owned()],
        text_message_types: vec!["text".to_owned()],
        media_kinds: vec![feed_normalize::MediaKindRule {
            message_type: "video".to_owned(),
            media: MediaType::Video,
        }],
        pointer_prefixes: vec!["attachment://".to_owned()],
        venue_prefix: Some("chat:".to_owned()),
    }
}

fn config() -> Config {
    Config {
        chat: rules(),
        ..Config::empty()
    }
}

fn note() -> ChatEvent<'static> {
    ChatEvent {
        id: Some("$evt1"),
        kind: Some("note"),
        sender: Some("@alice:example.com"),
        timestamp_ms: Some(1_767_225_600_000),
        message_type: Some("text"),
        body: Some("hello room"),
        ..ChatEvent::default()
    }
}

#[test]
fn a_message_maps_to_one_record_in_its_room() {
    let post = chat::parse_event(&note(), "team-room", None, &config()).expect("maps");
    assert_eq!(post.id, "$evt1");
    assert_eq!(post.origin, Origin::Chat);
    assert_eq!(post.content, "hello room");
    assert_eq!(post.community.as_deref(), Some("team-room"));
    assert_eq!(post.url.as_deref(), Some("chat:room/team-room/$evt1"));
    assert_eq!(post.created_at.to_rfc3339(), "2026-01-01T00:00:00+00:00");
    assert_eq!(post.author.bridge, Bridge::Native);
    assert_eq!(post.author.homeserver.as_deref(), Some("example.com"));
    assert_eq!(post.author.local, Some(true));
}

#[test]
fn a_ghost_sender_is_decoded_by_the_prefix_the_caller_declared() {
    let mut ghost = note();
    ghost.sender = Some("@_micro_alice_social.example:example.com");
    let post = chat::parse_event(&ghost, "team-room", None, &config()).expect("maps");
    assert_eq!(post.author.handle, "alice@social.example");
    assert_eq!(post.author.display_name, "alice@social.example");
    assert_eq!(
        post.author.bridge,
        Bridge::Bridged {
            label: "microblog".to_owned()
        }
    );

    // A ghost with no homeserver suffix decodes the same way: the handle is inside the local part.
    let mut no_host = note();
    no_host.sender = Some("@_micro_alice_social.example");
    let post = chat::parse_event(&no_host, "team-room", None, &config()).expect("maps");
    assert_eq!(post.author.handle, "alice@social.example");
    assert_eq!(post.author.homeserver, None);
    assert_eq!(
        post.author.local,
        Some(false),
        "a sender with no stated homeserver is not one the caller declared"
    );

    // A ghost whose local part holds no separator is a handle on its own.
    let mut bare = note();
    bare.sender = Some("@_micro_alice:example.com");
    assert_eq!(
        chat::parse_event(&bare, "team-room", None, &config())
            .expect("maps")
            .author
            .handle,
        "alice"
    );
}

#[test]
fn a_labelled_bridge_handle_carries_its_scheme_and_an_agent_gets_a_display_fallback() {
    let mut chat_ghost = note();
    chat_ghost.sender = Some("@_chat_9876543210:example.com");
    assert_eq!(
        chat::parse_event(&chat_ghost, "team-room", None, &config())
            .expect("maps")
            .author
            .handle,
        "chat:9876543210"
    );

    let mut agent = note();
    agent.sender = Some("@_agent_reconciler:example.com");
    let post = chat::parse_event(&agent, "team-room", None, &config()).expect("maps");
    assert_eq!(post.author.handle, "reconciler");
    assert_eq!(post.author.display_name, "Agent [reconciler]");

    // A stated display name always wins over the fallback.
    let post = chat::parse_event(&agent, "team-room", Some("Reconciler"), &config()).expect("maps");
    assert_eq!(post.author.display_name, "Reconciler");
}

#[test]
fn a_bridged_event_is_detected_by_its_kind_even_for_a_native_sender() {
    let mut post_style = note();
    post_style.kind = Some("social.post");
    post_style.message_type = None;
    let post = chat::parse_event(&post_style, "team-room", None, &config()).expect("maps");
    assert_eq!(
        post.author.bridge,
        Bridge::Bridged {
            label: "microblog".to_owned()
        }
    );
    assert_eq!(post.author.handle, "alice");
}

#[test]
fn the_first_matching_rule_wins() {
    // A room marker beats a sender prefix, and a sender prefix beats an event kind: that is the
    // order the caller wrote, and this crate does not have an order of its own.
    let mut agent_in_agent_room = note();
    agent_in_agent_room.kind = Some("social.post");
    agent_in_agent_room.sender = Some("@_agent_reconciler:example.com");
    let post =
        chat::parse_event(&agent_in_agent_room, "agent-traces", None, &config()).expect("maps");
    assert_eq!(
        post.author.bridge,
        Bridge::Bridged {
            label: "agent".to_owned()
        },
        "the room rule is first"
    );

    let mut reordered = config();
    reordered.chat.bridge_rules.swap(0, 3);
    let post =
        chat::parse_event(&agent_in_agent_room, "agent-traces", None, &reordered).expect("maps");
    assert_eq!(
        post.author.bridge,
        Bridge::Bridged {
            label: "microblog".to_owned()
        },
        "moving the event rule first changes the answer, because the order is the priority"
    );
}

#[test]
fn localness_is_reported_only_against_declared_homeservers() {
    let mut elsewhere = note();
    elsewhere.sender = Some("@joe:other.example");
    assert_eq!(
        chat::parse_event(&elsewhere, "team-room", None, &config())
            .expect("maps")
            .author
            .local,
        Some(false)
    );

    let mut undeclared = config();
    undeclared.chat.homeservers = Vec::new();
    let post = chat::parse_event(&elsewhere, "team-room", None, &undeclared).expect("maps");
    assert_eq!(
        post.author.local, None,
        "no declared homeservers means the question is not answered"
    );
    assert_eq!(post.author.homeserver.as_deref(), Some("other.example"));
}

#[test]
fn an_event_kind_that_is_not_declared_is_refused() {
    let mut membership = note();
    membership.kind = Some("membership");
    assert!(chat::parse_event(&membership, "team-room", None, &config()).is_none());

    let empty = Config::empty();
    assert!(
        chat::parse_event(&note(), "team-room", None, &empty).is_none(),
        "with no kind declared, nothing maps"
    );
}

#[test]
fn an_event_with_no_time_no_id_or_no_content_is_refused() {
    let mut no_time = note();
    no_time.timestamp_ms = None;
    assert!(chat::parse_event(&no_time, "team-room", None, &config()).is_none());

    let mut no_id = note();
    no_id.id = Some("");
    assert!(chat::parse_event(&no_id, "team-room", None, &config()).is_none());

    let mut empty = note();
    empty.body = Some("   ");
    assert!(chat::parse_event(&empty, "team-room", None, &config()).is_none());
}

#[test]
fn a_stated_message_type_that_is_not_text_has_no_body() {
    let mut location = note();
    location.message_type = Some("location");
    location.body = Some("geo:1,2");
    assert!(
        chat::parse_event(&location, "team-room", None, &config()).is_none(),
        "a coordinate string is not a record, and there is nothing else in the event"
    );

    let mut bare = note();
    bare.message_type = None;
    assert_eq!(
        chat::parse_event(&bare, "team-room", None, &config())
            .expect("a body with no stated type is text")
            .content,
        "hello room"
    );
}

#[test]
fn a_post_style_event_falls_back_to_its_own_text_field() {
    let mut post_style = ChatEvent {
        id: Some("$post1"),
        kind: Some("social.post"),
        sender: Some("@alice:example.com"),
        timestamp_ms: Some(1),
        body: None,
        post_text: Some("  from the text field  "),
        ..ChatEvent::default()
    };
    assert_eq!(
        chat::parse_event(&post_style, "team-room", None, &config())
            .expect("maps")
            .content,
        "from the text field"
    );

    // The body is preferred when both are present.
    post_style.body = Some("from the body");
    assert_eq!(
        chat::parse_event(&post_style, "team-room", None, &config())
            .expect("maps")
            .content,
        "from the body"
    );
}

#[test]
fn an_attachment_takes_its_kind_from_the_message_type_then_the_mime_type() {
    let mut video = note();
    video.message_type = Some("video");
    video.body = None;
    video.media = Some(ChatMedia {
        url: Some("attachment://example/v"),
        mimetype: Some("audio/ogg"),
        ..ChatMedia::default()
    });
    let post = chat::parse_event(&video, "team-room", None, &config()).expect("maps");
    assert_eq!(
        post.attachments[0].media,
        MediaType::Video,
        "the declared type wins"
    );

    let mut by_mime = note();
    by_mime.message_type = Some("image");
    by_mime.body = None;
    by_mime.media = Some(ChatMedia {
        url: Some("attachment://example/x"),
        mimetype: Some("video/mp4"),
        ..ChatMedia::default()
    });
    let post = chat::parse_event(&by_mime, "team-room", None, &config()).expect("maps");
    assert_eq!(post.attachments[0].media, MediaType::Video);

    let mut image = note();
    image.message_type = Some("image");
    image.body = None;
    image.media = Some(ChatMedia {
        url: Some("attachment://example/i"),
        mimetype: Some("image/png"),
        width: Some(640),
        height: Some(480),
        ..ChatMedia::default()
    });
    let post = chat::parse_event(&image, "team-room", None, &config()).expect("maps");
    assert_eq!(post.attachments[0].media, MediaType::Image);
    assert_eq!(
        (post.attachments[0].width, post.attachments[0].height),
        (Some(640), Some(480))
    );
    assert_eq!(
        post.attachments[0].remote_id.as_deref(),
        Some("attachment://example/i"),
        "the location is also the source's own handle for it"
    );
}

#[test]
fn an_attachment_can_be_named_by_the_body_with_a_declared_pointer_prefix() {
    let mut pointed = note();
    pointed.message_type = Some("image");
    pointed.body = Some("see attachment://example/xyz for the picture");
    let post = chat::parse_event(&pointed, "team-room", None, &config()).expect("maps");
    assert_eq!(post.content, "");
    assert_eq!(
        post.attachments[0].url, "attachment://example/xyz",
        "the token ends at the space, not at the end of the body"
    );

    let mut undeclared = config();
    undeclared.chat.pointer_prefixes = Vec::new();
    assert!(
        chat::parse_event(&pointed, "team-room", None, &undeclared).is_none(),
        "with no prefix declared, the body names no attachment"
    );
}

#[test]
fn labels_keep_their_order_and_hashtags_follow_them_without_repeats() {
    let tags = ["Alpha", "alpha", "beta"];
    let mut labelled = note();
    labelled.tags = &tags;
    labelled.body = Some("hello #one #One #two");
    let post = chat::parse_event(&labelled, "team-room", None, &config()).expect("maps");
    assert_eq!(
        post.tags
            .iter()
            .map(|tag| tag.name.as_str())
            .collect::<Vec<&str>>(),
        vec!["Alpha", "beta", "one", "two"],
        "the first spelling is kept and a later one that differs only in case is dropped"
    );
}

#[test]
fn a_reply_carries_its_target_and_a_room_with_no_prefix_builds_no_location() {
    let mut reply = note();
    reply.reply_to = Some("$parent");
    let post = chat::parse_event(&reply, "team-room", None, &config()).expect("maps");
    assert_eq!(post.in_reply_to.as_deref(), Some("$parent"));

    let mut no_prefix = config();
    no_prefix.chat.venue_prefix = None;
    assert_eq!(
        chat::parse_event(&reply, "team-room", None, &no_prefix)
            .expect("maps")
            .url,
        None,
        "no prefix means no invented location"
    );

    let mut external = note();
    external.external_url = Some("https://social.example/@bob/1");
    external.source_url = Some("https://chat.example/1/2/3");
    let post = chat::parse_event(&external, "team-room", None, &config()).expect("maps");
    assert_eq!(post.url.as_deref(), Some("https://social.example/@bob/1"));
}

#[test]
fn a_page_keeps_its_order_and_drops_only_the_refused_rows() {
    let first = note();
    let mut refused = note();
    refused.kind = Some("membership");
    let mut third = ChatEvent {
        id: Some("$evt3"),
        ..note()
    };
    third.body = Some("third");
    let page = [first, refused, third];
    let ids = chat::parse_events(&page, "team-room", &config())
        .iter()
        .map(|post| post.id.clone())
        .collect::<Vec<String>>();
    assert_eq!(ids, vec!["$evt1", "$evt3"]);
}
