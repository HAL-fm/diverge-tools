//! The configuration surface: what an empty declaration does, and what a broken one says.
//!
//! Nothing here is a behaviour of a source shape; it is the contract between the caller and this
//! crate, which is why it has its own file. The empty case is the one that matters most: a mapper
//! handed nothing must refuse or degrade, never guess.

use feed_normalize::{
    AggregatedPost, AggregatorRules, BridgeEntry, BridgeRule, ChatEvent, ChatRules, Config,
    ConfigError, Epistemic, EpistemicRules, HandleShape, PostView, aggregator, chat,
};

#[test]
fn an_empty_config_is_empty_and_valid() {
    let config = Config::empty();
    assert!(config.is_empty());
    assert_eq!(config, Config::default());
    assert!(config.validate().is_ok());
    assert!(config.aggregator.community_prefix.is_none());
    assert!(config.aggregator.mention_url_template.is_none());
    assert!(config.aggregator.epistemic.thresholds.is_none());
    assert!(config.chat.bridges.is_empty());
    assert!(config.chat.bridge_rules.is_empty());
    assert!(config.chat.homeservers.is_empty());
    assert!(config.chat.message_kinds.is_empty());
    assert!(config.chat.venue_prefix.is_none());
}

#[test]
fn an_empty_config_maps_a_status_and_refuses_a_room_event() {
    // The status mapper needs nothing, so it maps. The chat mapper needs the kinds declared, so it
    // refuses; it does not fall back to a set of kinds it knows.
    let status = feed_normalize::Status {
        id: Some("1"),
        created_at: Some("2026-01-01T00:00:00Z"),
        content: Some("<p>x</p>"),
        ..feed_normalize::Status::default()
    };
    assert!(feed_normalize::parse_status(&status).is_some());

    let event = ChatEvent {
        id: Some("$evt"),
        kind: Some("note"),
        sender: Some("@alice:example.com"),
        timestamp_ms: Some(1),
        message_type: Some("text"),
        body: Some("hello"),
        ..ChatEvent::default()
    };
    assert!(chat::parse_event(&event, "team-room", None, &Config::empty()).is_none());
}

#[test]
fn an_empty_config_records_counts_and_derives_no_state() {
    let view = PostView {
        post: AggregatedPost {
            id: Some("1"),
            body: Some("<p>x</p>"),
            published: Some("2026-01-01T00:00:00Z"),
            tags: &["!rust@example.com"],
            ..AggregatedPost::default()
        },
        counts: Some(feed_normalize::Counts {
            score: Some(40),
            upvotes: Some(40),
            downvotes: Some(0),
            comments: Some(0),
        }),
        ..PostView::default()
    };
    let post =
        aggregator::parse_post(&view, &Config::empty()).expect("an aggregator post still maps");
    assert_eq!(post.epistemic, None, "no thresholds, no state");
    assert_eq!(post.community, None, "no prefix, no tag community");
    assert_eq!(post.tags[0].url, None, "no template, no invented link");
    assert_eq!(post.score, 40, "the counts are still recorded");
    assert_ne!(post.epistemic, Some(Epistemic::Corroborated));
}

#[test]
fn a_tag_or_a_marker_settles_a_claim_without_any_threshold() {
    let rules = EpistemicRules {
        crystallized_tags: Vec::new(),
        graduated_tags: vec!["settled".to_owned()],
        graduation_markers: Vec::new(),
        thresholds: None,
    };
    let mut config = Config::empty();
    config.aggregator.epistemic = rules;
    let view = PostView {
        post: AggregatedPost {
            id: Some("1"),
            published: Some("2026-01-01T00:00:00Z"),
            tags: &["Settled"],
            ..AggregatedPost::default()
        },
        ..PostView::default()
    };
    let post = aggregator::parse_post(&view, &config).expect("maps");
    assert_eq!(post.epistemic, Some(Epistemic::Crystallized));
}

#[test]
fn an_empty_pattern_is_refused_because_it_can_never_match() {
    let mut config = Config::empty();
    config.chat.bridge_rules.push(BridgeRule::Sender {
        prefix: String::new(),
        label: "microblog".to_owned(),
    });
    let error = config.validate().expect_err("an empty prefix is unusable");
    assert_eq!(error.code(), "empty_pattern");
    assert!(error.to_string().contains("empty"));

    let mut homeserver = Config::empty();
    homeserver.chat.homeservers.push(String::new());
    assert_eq!(
        homeserver
            .validate()
            .expect_err("an empty homeserver is unusable")
            .code(),
        "empty_pattern"
    );

    let mut community = Config::empty();
    community.aggregator.community_prefix = Some(String::new());
    assert_eq!(
        community
            .validate()
            .expect_err("an empty prefix is unusable")
            .code(),
        "empty_pattern"
    );

    let mut marker = Config::empty();
    marker
        .aggregator
        .epistemic
        .graduation_markers
        .push(String::new());
    assert_eq!(
        marker
            .validate()
            .expect_err("an empty marker is unusable")
            .code(),
        "empty_pattern"
    );
}

#[test]
fn a_rule_that_names_an_undeclared_bridge_is_refused() {
    let mut config = Config::empty();
    config.chat.bridge_rules.push(BridgeRule::Room {
        marker: "a-room".to_owned(),
        label: "nowhere".to_owned(),
    });
    let error = config.validate().expect_err("the label is not declared");
    assert_eq!(error.code(), "unknown_bridge");
    assert!(error.to_string().contains("nowhere"));
}

#[test]
fn two_bridges_with_one_label_are_refused_because_the_shape_is_ambiguous() {
    let mut config = Config::empty();
    config.chat.bridges.push(BridgeEntry {
        label: "one".to_owned(),
        shape: HandleShape::Verbatim,
    });
    config.chat.bridges.push(BridgeEntry {
        label: "one".to_owned(),
        shape: HandleShape::AccountAtHost,
    });
    let error = config.validate().expect_err("the label is written twice");
    assert_eq!(error.code(), "duplicate_bridge");
}

#[test]
fn a_config_with_one_declaration_is_not_empty() {
    let mut config = Config::empty();
    config.aggregator = AggregatorRules {
        community_prefix: Some("!".to_owned()),
        ..AggregatorRules::empty()
    };
    assert!(!config.is_empty());

    let mut chat = Config::empty();
    chat.chat = ChatRules {
        message_kinds: vec!["note".to_owned()],
        ..ChatRules::empty()
    };
    assert!(!chat.is_empty());
}

#[test]
fn a_rule_naming_an_undeclared_bridge_still_maps_a_handle_verbatim() {
    // Validation is a caller's choice made once; a mapper takes what it was handed.
    let mut config = Config::empty();
    config.chat.message_kinds = vec!["note".to_owned()];
    config.chat.text_message_types = vec!["text".to_owned()];
    config.chat.bridge_rules.push(BridgeRule::Sender {
        prefix: "_ghost_".to_owned(),
        label: "undeclared".to_owned(),
    });
    assert_eq!(
        config.validate().expect_err("still a misuse").code(),
        "unknown_bridge"
    );
    let event = ChatEvent {
        id: Some("$evt"),
        kind: Some("note"),
        sender: Some("@_ghost_alice:example.com"),
        timestamp_ms: Some(1),
        message_type: Some("text"),
        body: Some("hello"),
        ..ChatEvent::default()
    };
    let post = chat::parse_event(&event, "team-room", None, &config).expect("maps");
    assert_eq!(post.author.handle, "alice");
    assert_eq!(
        post.author.bridge,
        feed_normalize::Bridge::Bridged {
            label: "undeclared".to_owned()
        }
    );
}

#[test]
fn a_config_error_carries_a_display_line_a_reader_can_act_on() {
    let error = ConfigError::UnknownBridge {
        label: "x".to_owned(),
    };
    assert_eq!(error.code(), "unknown_bridge");
    assert!(!error.to_string().is_empty());
}
