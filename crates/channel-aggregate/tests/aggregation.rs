//! Aggregation: what each source contributes, what the merge does with it, and the order.
//!
//! The first three tests are the reference's own, ported from `tests/test_channels.py` and built
//! from the same fixtures. What could not be ported is named at the bottom of this file.

mod support;

use channel_aggregate::{
    Author, Epistemic, Filters, Name, OnUnavailable, Post, PostId, RoutePolicy, SourceType,
    Timeline,
};
use support::{
    at, backend, bridge, channel, community, name, post, snapshot, source, source_id, tag,
};

/// A post with an explicit backend, so a fixture can put posts in several places.
fn placed(id: &str, backend_name: &str, offset: i64) -> Post {
    Post::new(
        PostId::parse(id).expect("a post id"),
        backend(backend_name),
        Author::parse("reader@node-a").expect("an author"),
        &format!("{id} body"),
        at(offset),
    )
    .expect("a post")
}

fn ids(timeline: &Timeline) -> Vec<&str> {
    timeline
        .entries()
        .iter()
        .map(|entry| entry.post().id().as_str())
        .collect()
}

// ported: tests/test_channels.py::test_aggregate_channel_timeline
#[test]
fn aggregate_channel_timeline() {
    let sources = vec![
        channel_aggregate::ChannelSource::new(
            source_id("s-linear"),
            name("Linear A"),
            SourceType::Stream,
            OnUnavailable::Drop,
            RoutePolicy::Refuse,
        ),
        channel_aggregate::ChannelSource::new(
            source_id("s-feed"),
            name("Feed A"),
            SourceType::Federated,
            OnUnavailable::Annotate,
            RoutePolicy::Refuse,
        )
        .of_backend(backend("microblog"))
        .filtered_by(Filters::none().tagging(vec![tag("alpha")])),
        channel_aggregate::ChannelSource::new(
            source_id("s-room"),
            name("Room A"),
            SourceType::Federated,
            OnUnavailable::Annotate,
            RoutePolicy::Refuse,
        )
        .of_backend(backend("room"))
        .in_community(community("room-alpha")),
        channel_aggregate::ChannelSource::new(
            source_id("s-shadow"),
            name("Shadow A"),
            SourceType::Shadow,
            OnUnavailable::Annotate,
            RoutePolicy::Refuse,
        )
        .of_backend(backend("shadowfeed")),
        channel_aggregate::ChannelSource::new(
            source_id("s-trace"),
            name("Trace A"),
            SourceType::AgentTrace,
            OnUnavailable::Annotate,
            RoutePolicy::Refuse,
        )
        .of_backend(backend("room"))
        .in_community(community("trace-a")),
    ];
    let channel = channel("ch-compound", sources);

    let posts = vec![
        placed("fed-1", "microblog", 0).with_tags(vec![tag("alpha")]),
        placed("fed-2", "microblog", 300).with_tags(vec![tag("beta")]),
        placed("fed-3", "room", 600).in_community(community("room-alpha")),
        placed("x-99901", "shadowfeed", 900),
        placed("trace-1", "room", 1_200).in_community(community("trace-a")),
    ];

    let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &posts);

    // The tagged-only source excludes fed-2, the room source takes only its own room, and the trace
    // source only its own trace. What is left is newest first.
    assert_eq!(timeline.len(), 4);
    assert_eq!(ids(&timeline), ["trace-1", "x-99901", "fed-3", "fed-1"]);
    assert!(!timeline.is_empty());
    assert!(timeline.omissions().is_empty());
}

// ported: tests/test_channels.py::test_channel_bridge_protocol_filtering
#[test]
fn channel_bridge_protocol_filtering() {
    let sources = vec![
        source("s-ap", OnUnavailable::Annotate, RoutePolicy::Refuse)
            .of_backend(backend("room"))
            .through(bridge("bridge-a")),
        source("s-bridge-b", OnUnavailable::Annotate, RoutePolicy::Refuse)
            .of_backend(backend("room"))
            .through(bridge("bridge-b")),
    ];
    let channel = channel("ch-bridge-feed", sources);

    let posts = vec![
        placed("ap-1", "room", 300).through(bridge("bridge-a")),
        placed("bridge-b-1", "room", 600).through(bridge("bridge-b")),
        placed("other-1", "room", 900).through(bridge("bridge-c")),
    ];
    let health = snapshot(vec![
        support::reading("bridge-a", channel_aggregate::BridgeState::Healthy, "ok"),
        support::reading("bridge-b", channel_aggregate::BridgeState::Healthy, "ok"),
    ]);

    let timeline = Timeline::aggregate(&channel, &health, &posts);

    // The post through a bridge no source declares is not in the channel, and each source takes only
    // its own bridge's posts.
    assert_eq!(ids(&timeline), ["bridge-b-1", "ap-1"]);
}

// ported: tests/test_channels.py::test_channel_epistemic_filtering
#[test]
fn channel_epistemic_filtering() {
    let sources = vec![
        source("s-research", OnUnavailable::Annotate, RoutePolicy::Refuse)
            .of_backend(backend("linkfeed"))
            .filtered_by(
                Filters::none()
                    .scoring_at_least(5)
                    .asserting(vec![Epistemic::Corroborated, Epistemic::Crystallized])
                    .bots_only(),
            ),
    ];
    let channel = channel("ch-research", sources);

    let posts = vec![
        placed("l-1", "linkfeed", 0)
            .scored(1)
            .asserting(Epistemic::Hypothesis)
            .by_bot(),
        placed("l-2", "linkfeed", 300)
            .scored(8)
            .asserting(Epistemic::Corroborated)
            .by_bot(),
        placed("l-3", "linkfeed", 600)
            .scored(10)
            .asserting(Epistemic::Corroborated),
    ];

    let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &posts);

    // l-1 is below the score threshold and not corroborated; l-3 is not a bot.
    assert_eq!(ids(&timeline), ["l-2"]);
    assert_eq!(
        timeline.entries()[0].post().epistemic(),
        Some(Epistemic::Corroborated)
    );
}

#[test]
fn an_empty_channel_has_no_entries_and_no_omissions() {
    let channel = channel("ch-empty", Vec::new());
    let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &[post("f-1", 0)]);
    assert!(timeline.is_empty());
    assert_eq!(timeline.len(), 0);
    assert!(timeline.omissions().is_empty());
    assert_eq!(timeline.to_string(), "0 entries (newest first)");
}

#[test]
fn one_post_from_two_sources_is_one_entry_naming_both() {
    let channel = channel(
        "ch-two",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse)
                .filtered_by(Filters::none().tagging(vec![tag("alpha")])),
            source("s-b", OnUnavailable::Annotate, RoutePolicy::Refuse)
                .filtered_by(Filters::none().tagging(vec![tag("ops")])),
        ],
    );
    let posts = vec![post("d-1", 0).with_tags(vec![tag("alpha"), tag("ops")])];

    let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &posts);

    assert_eq!(timeline.len(), 1);
    let sources = timeline.entries()[0]
        .sources()
        .iter()
        .map(|source| source.as_str())
        .collect::<Vec<&str>>();
    assert_eq!(sources, ["s-a", "s-b"]);
}

#[test]
fn the_more_complete_copy_wins_whatever_the_order() {
    let channel = channel(
        "ch-dedupe",
        vec![source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse)],
    );
    let sparse = post("d-1", 0);
    let complete = post("d-1", 0)
        .titled("Full copy")
        .expect("a title")
        .linking("https://example.test/d-1")
        .expect("a link")
        .with_tags(vec![tag("alpha")]);

    for pool in [
        vec![sparse.clone(), complete.clone()],
        vec![complete.clone(), sparse.clone()],
    ] {
        let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &pool);
        assert_eq!(timeline.len(), 1);
        let held = timeline.entries()[0].post();
        assert_eq!(held.title(), Some("Full copy"));
        assert_eq!(held.tags().len(), 1);
    }
}

#[test]
fn two_posts_at_one_instant_are_ordered_by_their_identity() {
    let channel = channel(
        "ch-tie",
        vec![source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse)],
    );
    let z = post("t-z", 0);
    let a = post("t-a", 0);

    for pool in [vec![z.clone(), a.clone()], vec![a.clone(), z.clone()]] {
        let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &pool);
        assert_eq!(ids(&timeline), ["t-a", "t-z"]);
    }
}

#[test]
fn an_inactive_source_contributes_nothing() {
    let channel = channel(
        "ch-inactive",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse).inactive(),
            source("s-b", OnUnavailable::Annotate, RoutePolicy::Refuse),
        ],
    );
    let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &[post("f-1", 0)]);
    assert_eq!(timeline.len(), 1);
    assert_eq!(
        timeline.entries()[0].sources(),
        [source_id("s-b")],
        "only the active source contributes"
    );
}

#[test]
fn a_timeline_renders_its_entries_newest_first_and_names_its_sources() {
    let channel = channel(
        "ch-render",
        vec![source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse)],
    );
    let timeline = Timeline::aggregate(
        &channel,
        &snapshot(Vec::new()),
        &[post("n-1", 0), post("n-2", 60)],
    );

    let rendered = timeline.to_string();
    assert_eq!(timeline.entries().len(), 2);
    assert!(
        rendered.starts_with("2 entries (newest first)\n1. 2026-03-20T10:01:00Z microblog:n-2"),
        "{rendered}"
    );
    assert!(
        rendered.contains("2. 2026-03-20T10:00:00Z microblog:n-1"),
        "{rendered}"
    );
    assert!(rendered.contains("[sources: s-a]"), "{rendered}");
    assert_eq!(at(60).to_string(), "2026-03-20T10:01:00Z");
}

#[test]
fn a_stream_source_contributes_no_posts() {
    // A stream is a linear feed; the reference's aggregation had no arm for it, and an unscoped one
    // must not become the widest source in the channel.
    let channel = channel(
        "ch-stream",
        vec![
            source("s-linear", OnUnavailable::Drop, RoutePolicy::Refuse)
                .of_kind(SourceType::Stream),
        ],
    );
    let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &[post("f-1", 0)]);
    assert!(timeline.is_empty());
    assert!(
        timeline.omissions().is_empty(),
        "a stream is not a source dropped for its bridge"
    );
}

#[test]
fn a_channel_refuses_two_sources_under_one_identifier() {
    let refused = channel_aggregate::Channel::new(
        channel_aggregate::ChannelId::parse("ch-dup").expect("a channel id"),
        Name::parse("Duplicate").expect("a name"),
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse),
            source("s-a", OnUnavailable::Drop, RoutePolicy::Refuse),
        ],
    )
    .expect_err("a duplicate source");

    assert_eq!(refused.code(), "duplicate_source");
    assert_eq!(
        refused.to_string(),
        "channel ch-dup declares source s-a twice, so its contribution to the timeline would be \
         ambiguous"
    );
}

// Not ported from tests/test_channels.py, and why:
//
// - `test_channel_lifecycle`, the channel manager's create/add/remove/delete. That is storage and
//   identity over time; a channel here is a declaration and the caller owns what holds it.
// - `test_single_purpose_channel_is_not_compound` and `test_compound_channel_combining_stream_and_social`,
//   which read `is_compound` and the stream/social partition. The partition is a presentation
//   grouping with no rule behind it, and the stream label is kept only as the one kind of source that
//   carries no outbound dispatch.
// - `TestStreamMetadata` and the trace-event converter test, which are the reference's ingestion
//   clients: they read a platform's own shape and produce a post. A post arrives here already
//   normalised.
