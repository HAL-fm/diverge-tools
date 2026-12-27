//! The port against the reference's own answers.
//!
//! `tests/vectors/reference.json` holds every case this crate was built against, recorded by running
//! the reference implementation at the pinned commit over the same input. Each case asserts the
//! recorded answer, and a case that carries `port` asserts the divergence instead - with its reason
//! on the same line, and with a check that the two answers really differ, so a stale divergence
//! cannot sit in the file pretending to be evidence.
//!
//! The reference cases are cited where they came from: `tests/test_backends.py` for the two
//! text-shaped sources and the chat-event test module for the chat-shaped one.

mod support;

use feed_normalize::reaction::ReactionEvent;
use feed_normalize::{Config, Timestamp, aggregator, apply_reactions, chat, strip_html};
use serde_json::Value;
use support::{
    check, config, items, map_event, map_status, map_statuses, map_view, number, text, vectors,
};

#[test]
fn text_extraction_matches_the_reference_where_it_can_and_says_where_it_does_not() {
    // ported: tests/test_backends.py::TestStripHtml, plus the hostile shapes a bracket stripper fails
    let vectors = vectors();
    let cases = items(&vectors["text"], "cases");
    assert!(cases.len() >= 20, "the hostile shape set shrank");
    for case in cases {
        let raw = text(case, "raw").expect("a raw body");
        let actual = Value::String(strip_html(raw));
        if let Some(expected) = case.get("port") {
            assert!(
                text(case, "note").is_some(),
                "{raw:?}: a divergence needs a reason"
            );
            assert_ne!(
                expected, &case["reference"],
                "{raw:?}: recorded twice but not divergent"
            );
            assert_eq!(&actual, expected, "{raw:?}");
        } else {
            assert_eq!(&actual, &case["reference"], "{raw:?}");
        }
    }
}

#[test]
fn microblog_statuses_match_the_reference() {
    // ported: tests/test_backends.py (the status parser)
    let vectors = vectors();
    let cases = vectors["microblog"]["cases"].as_object().expect("case map");
    assert!(cases.len() >= 30, "the status case set shrank");
    for (name, case) in cases {
        let post = map_status(&case["input"]);
        check(name, case, post.as_ref());
    }
}

#[test]
fn microblog_page_order_is_the_input_order() {
    // ported: tests/test_backends.py::test_parse_statuses_drops_bad_rows
    let vectors = vectors();
    let section = &vectors["microblog"]["statuses"];
    let recorded = section["reference"]
        .as_array()
        .expect("a recorded id list")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect::<Vec<String>>();

    let ids = map_statuses(items(section, "input"))
        .iter()
        .map(|post| post.id.clone())
        .collect::<Vec<String>>();
    assert_eq!(ids, recorded);
}

#[test]
fn aggregator_post_views_match_the_reference() {
    // ported: tests/test_backends.py (the post-view parser)
    let vectors = vectors();
    let config = config();
    let cases = vectors["aggregator"]["cases"]
        .as_object()
        .expect("case map");
    assert!(cases.len() >= 20, "the post view case set shrank");
    for (name, case) in cases {
        let post = map_view(&case["input"], &config);
        check(name, case, post.as_ref());
    }
}

#[test]
fn epistemic_thresholds_match_the_reference() {
    // ported: tests/test_backends.py::test_derive_epistemic_status_lifecycle
    let vectors = vectors();
    let config = config();
    let cases = vectors["epistemic"]["cases"].as_object().expect("case map");
    assert!(cases.len() >= 11, "the threshold case set shrank");
    for (name, case) in cases {
        let post = map_view(&case["input"], &config);
        check(name, case, post.as_ref());
    }
}

#[test]
fn settled_claims_match_the_reference() {
    // ported: tests/test_backends.py::test_derive_epistemic_status_lifecycle (the settled arm)
    let vectors = vectors();
    let config = config();
    let cases = vectors["settled"]["cases"].as_object().expect("case map");
    for (name, case) in cases {
        let post = map_view(&case["input"], &config);
        check(name, case, post.as_ref());
    }
}

#[test]
fn chat_events_match_the_reference() {
    // ported: the chat-event test module::TestParseEvent
    let vectors = vectors();
    let config = config();
    let cases = vectors["chat"]["cases"].as_object().expect("case map");
    assert!(cases.len() >= 20, "the event case set shrank");
    for (name, case) in cases {
        let post = map_event(&case["input"], "team-room", &config);
        check(name, case, post.as_ref());
    }
}

#[test]
fn bridged_identities_match_the_reference() {
    // ported: the chat-event test module::TestBridgeProtocolDetection, TestAuthorIdentityParsing
    let vectors = vectors();
    let config = config();
    let cases = items(&vectors["bridge"], "cases");
    assert_eq!(cases.len(), 15, "the bridge case set shrank");
    for case in cases {
        let sender = text(case, "sender").expect("a sender");
        let room = text(case, "room").expect("a room");
        let kind = text(case, "kind").expect("a kind");
        let input = chat::ChatEvent {
            id: Some("$evt"),
            kind: Some(kind),
            sender: Some(sender),
            timestamp_ms: Some(1),
            message_type: Some("text"),
            body: Some("x"),
            ..chat::ChatEvent::default()
        };
        let post = chat::parse_event(&input, room, None, &config)
            .unwrap_or_else(|| panic!("{sender:?} in {room:?} is not mappable"));
        let recorded = &case["reference"];
        assert_eq!(
            Value::String(post.author.handle.clone()),
            recorded["handle"],
            "{sender:?}: handle"
        );
        assert_eq!(
            Value::String(post.author.display_name.clone()),
            recorded["display_name"],
            "{sender:?}: display name"
        );
        let bridge = match &post.author.bridge {
            feed_normalize::Bridge::Native => "native".to_owned(),
            feed_normalize::Bridge::Bridged { label } => label.clone(),
        };
        assert_eq!(
            Value::String(bridge),
            recorded["bridge"],
            "{sender:?}: bridge"
        );
    }
}

#[test]
fn chat_timestamps_match_the_reference() {
    // ported: the chat-event test module::TestTimestamps
    let vectors = vectors();
    for case in items(&vectors["chat_timestamps"], "cases") {
        let millis = number(case, "millis").expect("a millisecond count");
        let actual = Timestamp::from_unix_millis(millis).to_rfc3339();
        assert_eq!(Value::String(actual), case["reference"], "{millis}");
    }
}

#[test]
fn reaction_counts_match_the_reference() {
    // ported: the chat-event test module::TestReactions
    let vectors = vectors();
    let config = config();
    let cases = vectors["reactions"]["cases"].as_object().expect("case map");
    for (name, case) in cases {
        let mut post = map_event(&vectors["reactions"]["base"], "team-room", &config)
            .unwrap_or_else(|| panic!("{name}: the base record maps"));
        let input = case["input"].as_array().expect("an event list");
        let events = input
            .iter()
            .map(|entry| ReactionEvent {
                target: text(entry, "target"),
                key: text(entry, "key"),
                is_annotation: true,
            })
            .collect::<Vec<ReactionEvent<'_>>>();
        apply_reactions(std::slice::from_mut(&mut post), &events);
        let mut actual = serde_json::Map::new();
        for reaction in &post.reactions {
            actual.insert(reaction.key.clone(), Value::from(reaction.count));
        }
        assert_eq!(Value::Object(actual), case["reference"], "{name}");
    }
}

#[test]
fn an_empty_config_refuses_a_chat_event_and_classifies_nothing() {
    let empty = Config::empty();
    assert!(empty.is_empty());
    assert!(empty.validate().is_ok());

    let input = chat::ChatEvent {
        id: Some("$evt"),
        kind: Some("note"),
        sender: Some("@alice:example.com"),
        timestamp_ms: Some(1),
        message_type: Some("text"),
        body: Some("hello"),
        ..chat::ChatEvent::default()
    };
    assert!(chat::parse_event(&input, "team-room", None, &empty).is_none());

    let view = aggregator::PostView {
        post: aggregator::AggregatedPost {
            id: Some("1"),
            body: Some("<p>x</p>"),
            published: Some("2026-01-01T00:00:00Z"),
            tags: &["!rust@example.com"],
            ..aggregator::AggregatedPost::default()
        },
        counts: Some(aggregator::Counts {
            score: Some(99),
            upvotes: Some(99),
            downvotes: Some(0),
            comments: Some(0),
        }),
        ..aggregator::PostView::default()
    };
    let post = aggregator::parse_post(&view, &empty).expect("an aggregator post still maps");
    assert_eq!(
        post.epistemic, None,
        "no thresholds means no state, not a guess"
    );
    assert_eq!(
        post.community, None,
        "no community prefix means no tag community"
    );
    assert_eq!(post.tags[0].url, None, "no template means no invented link");
    assert_eq!(post.score, 99);
}
