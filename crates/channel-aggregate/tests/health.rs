//! Health: the snapshot the caller supplies, the states it can report, and what a channel says.
//!
//! The centre of this file is the pair of tests that prove an **unmeasured** bridge takes the same
//! path as an offline one. That is the arm the crate exists for: a bridge nobody measured used to
//! read as healthy, and a channel reads as trustworthy exactly when that is not true.

mod support;

use channel_aggregate::{
    BridgeReport, BridgeState, ChannelHealthSummary, HealthSnapshot, HealthStatus, OnUnavailable,
    RoutePolicy, SourceType, Timeline,
};
use support::{bridge, channel, name, post, reading, snapshot, source, source_id};

fn annotated_ids(timeline: &Timeline) -> Vec<&str> {
    timeline
        .entries()
        .iter()
        .filter(|entry| entry.is_annotated())
        .map(|entry| entry.post().id().as_str())
        .collect()
}

fn omitted_sources(timeline: &Timeline) -> Vec<&str> {
    timeline
        .omissions()
        .iter()
        .map(|omission| omission.source().as_str())
        .collect()
}

#[test]
fn a_healthy_bridge_annotates_nothing() {
    let channel = channel(
        "ch-healthy",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-a")),
        ],
    );
    let health = snapshot(vec![reading("bridge-a", BridgeState::Healthy, "4ms")]);
    let posts = [post("f-1", 0).through(bridge("bridge-a"))];

    let timeline = Timeline::aggregate(&channel, &health, &posts);

    assert_eq!(timeline.len(), 1);
    assert!(timeline.entries()[0].annotations().is_empty());
    assert!(timeline.omissions().is_empty());
}

#[test]
fn an_offline_bridge_is_annotated_with_what_was_wrong() {
    let channel = channel(
        "ch-offline",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-a")),
        ],
    );
    let health = snapshot(vec![reading(
        "bridge-a",
        BridgeState::Offline,
        "upstream answered 503",
    )]);
    let posts = [post("f-1", 0).through(bridge("bridge-a"))];

    let timeline = Timeline::aggregate(&channel, &health, &posts);

    assert_eq!(annotated_ids(&timeline), ["f-1"]);
    let annotation = &timeline.entries()[0].annotations()[0];
    assert_eq!(annotation.source(), &source_id("s-a"));
    assert_eq!(annotation.bridge(), &bridge("bridge-a"));
    assert_eq!(annotation.state(), BridgeState::Offline);
    assert_eq!(annotation.reason(), "upstream answered 503");

    let rendered = annotation.to_string();
    assert!(rendered.contains("bridge-a"), "{rendered}");
    assert!(rendered.contains("offline"), "{rendered}");
    assert!(rendered.contains("upstream answered 503"), "{rendered}");
    assert!(
        rendered.contains("may be missing posts"),
        "an annotation has to say the timeline may be incomplete: {rendered}"
    );
}

#[test]
fn an_offline_bridge_is_dropped_when_the_source_declares_drop() {
    let channel = channel(
        "ch-drop",
        vec![source("s-a", OnUnavailable::Drop, RoutePolicy::Refuse).through(bridge("bridge-a"))],
    );
    let health = snapshot(vec![reading(
        "bridge-a",
        BridgeState::Offline,
        "upstream answered 503",
    )]);
    let posts = [post("f-1", 0).through(bridge("bridge-a"))];

    let timeline = Timeline::aggregate(&channel, &health, &posts);

    assert!(timeline.is_empty());
    assert_eq!(omitted_sources(&timeline), ["s-a"]);
    let omission = &timeline.omissions()[0];
    assert_eq!(omission.bridge(), &bridge("bridge-a"));
    assert_eq!(omission.state(), BridgeState::Offline);
    assert_eq!(omission.reason(), "upstream answered 503");
    assert!(
        timeline.to_string().contains("1 sources dropped"),
        "a drop is printed on the timeline, not silent: {timeline}"
    );
}

#[test]
fn a_degraded_bridge_is_annotated_when_the_source_declares_annotate() {
    let channel = channel(
        "ch-degraded",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-a")),
        ],
    );
    let health = snapshot(vec![reading(
        "bridge-a",
        BridgeState::Degraded,
        "latency 1400ms",
    )]);
    let posts = [post("f-1", 0).through(bridge("bridge-a"))];

    let timeline = Timeline::aggregate(&channel, &health, &posts);

    assert_eq!(annotated_ids(&timeline), ["f-1"]);
    assert_eq!(
        timeline.entries()[0].annotations()[0].state(),
        BridgeState::Degraded
    );
    assert_eq!(
        timeline.entries()[0].annotations()[0].reason(),
        "latency 1400ms"
    );
}

#[test]
fn a_degraded_bridge_is_dropped_when_the_source_declares_drop() {
    // The reference's drop flag applied to an offline bridge only, so a degraded bridge was always
    // kept. Here the declared policy is the policy, for every state that is not healthy.
    let channel = channel(
        "ch-degraded-drop",
        vec![source("s-a", OnUnavailable::Drop, RoutePolicy::Refuse).through(bridge("bridge-a"))],
    );
    let health = snapshot(vec![reading(
        "bridge-a",
        BridgeState::Degraded,
        "latency 1400ms",
    )]);
    let posts = [post("f-1", 0).through(bridge("bridge-a"))];

    let timeline = Timeline::aggregate(&channel, &health, &posts);

    assert!(timeline.is_empty());
    assert_eq!(omitted_sources(&timeline), ["s-a"]);
    assert_eq!(timeline.omissions()[0].state(), BridgeState::Degraded);
}

#[test]
fn a_bridge_missing_from_the_snapshot_is_unmeasured_not_healthy() {
    let health = HealthSnapshot::empty();
    assert_eq!(health.state(&bridge("bridge-a")), BridgeState::Unmeasured);
    let report = health.report(&bridge("bridge-a"));
    assert_eq!(report.bridge(), &bridge("bridge-a"));
    assert_eq!(report.state(), BridgeState::Unmeasured);
    assert!(
        report
            .reason()
            .contains("nothing establishes that it is well"),
        "{}",
        report.reason()
    );
}

#[test]
fn an_unmeasured_bridge_is_not_healthy_and_annotates_when_the_source_declares_annotate() {
    let channel = channel(
        "ch-unmeasured-annotate",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-a")),
        ],
    );
    // No reading for bridge-a at all.
    let posts = [post("f-1", 0).through(bridge("bridge-a"))];

    let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &posts);

    assert_eq!(annotated_ids(&timeline), ["f-1"]);
    let annotation = &timeline.entries()[0].annotations()[0];
    assert_eq!(annotation.state(), BridgeState::Unmeasured);
    assert!(!annotation.state().is_healthy());
    assert!(
        annotation
            .reason()
            .contains("no reading for it was supplied"),
        "{}",
        annotation.reason()
    );
}

#[test]
fn an_unmeasured_bridge_drops_when_the_source_declares_drop() {
    let channel = channel(
        "ch-unmeasured-drop",
        vec![source("s-a", OnUnavailable::Drop, RoutePolicy::Refuse).through(bridge("bridge-a"))],
    );
    let posts = [post("f-1", 0).through(bridge("bridge-a"))];

    let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &posts);

    assert!(timeline.is_empty());
    assert_eq!(omitted_sources(&timeline), ["s-a"]);
    assert_eq!(timeline.omissions()[0].state(), BridgeState::Unmeasured);
}

#[test]
fn unmeasured_takes_exactly_the_same_path_as_offline_for_each_policy() {
    // The rule, stated as an equivalence: for a declared policy, the shape of the timeline is the
    // same whether the bridge is offline or unmeasured. Only the reason differs, because the two are
    // different absences of evidence.
    let posts = [post("f-1", 0).through(bridge("bridge-a"))];
    for policy in [OnUnavailable::Drop, OnUnavailable::Annotate] {
        let channel = channel(
            "ch-equivalence",
            vec![source("s-a", policy, RoutePolicy::Refuse).through(bridge("bridge-a"))],
        );
        let offline = Timeline::aggregate(
            &channel,
            &snapshot(vec![reading("bridge-a", BridgeState::Offline, "no answer")]),
            &posts,
        );
        let unmeasured = Timeline::aggregate(&channel, &snapshot(Vec::new()), &posts);

        assert_eq!(offline.len(), unmeasured.len());
        assert_eq!(annotated_ids(&offline), annotated_ids(&unmeasured));
        assert_eq!(omitted_sources(&offline), omitted_sources(&unmeasured));
        assert_eq!(offline.is_empty(), unmeasured.is_empty());
        match policy {
            OnUnavailable::Drop => {
                assert!(offline.is_empty());
                assert_eq!(omitted_sources(&offline), ["s-a"]);
            }
            OnUnavailable::Annotate => {
                assert_eq!(annotated_ids(&offline), ["f-1"]);
                assert!(!offline.is_empty());
            }
        }
    }
}

#[test]
fn an_explicitly_unmeasured_reading_is_the_same_state_as_an_absent_one() {
    let health = snapshot(vec![BridgeReport::new(
        bridge("bridge-a"),
        BridgeState::Unmeasured,
    )]);
    assert_eq!(health.state(&bridge("bridge-a")), BridgeState::Unmeasured);
    assert!(health.state(&bridge("bridge-a")).is_unavailable());
    assert!(!health.state(&bridge("bridge-a")).is_healthy());
}

#[test]
fn a_snapshot_refuses_two_readings_of_one_bridge() {
    let refused = HealthSnapshot::new(vec![
        reading("bridge-a", BridgeState::Healthy, "4ms"),
        reading("bridge-a", BridgeState::Offline, "no answer"),
    ])
    .expect_err("two readings of one bridge");

    assert_eq!(refused.code(), "duplicate_measurement");
    assert!(refused.to_string().contains("bridge-a"), "{refused}");
}

#[test]
fn a_channel_summary_is_healthy_only_when_every_active_source_is() {
    let cases = [
        (
            vec![reading("bridge-a", BridgeState::Healthy, "4ms")],
            HealthStatus::Healthy,
        ),
        (
            vec![reading("bridge-a", BridgeState::Degraded, "latency 1400ms")],
            HealthStatus::Degraded,
        ),
        (
            vec![reading("bridge-a", BridgeState::Offline, "no answer")],
            HealthStatus::Offline,
        ),
        (Vec::new(), HealthStatus::Unmeasured),
    ];
    for (readings, expected) in cases {
        let channel = channel(
            "ch-verdict",
            vec![
                source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse)
                    .through(bridge("bridge-a")),
            ],
        );
        let summary = channel.health(&snapshot(readings));
        assert_eq!(summary.status(), expected);
        assert_eq!(summary.is_healthy(), expected.is_healthy());
        assert_eq!(summary.channel().as_str(), "ch-verdict");
    }
}

#[test]
fn an_unmeasured_bridge_names_the_channel_unmeasured_rather_than_healthy() {
    let channel = channel(
        "ch-unmeasured-summary",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-a")),
        ],
    );
    let summary: ChannelHealthSummary = channel.health(&HealthSnapshot::empty());

    assert_eq!(summary.status(), HealthStatus::Unmeasured);
    assert!(!summary.is_healthy());
    assert!(summary.healthy().is_empty());
    assert_eq!(summary.unmeasured().len(), 1);
    assert_eq!(summary.unmeasured()[0].bridge(), &bridge("bridge-a"));
}

#[test]
fn a_channel_with_no_active_source_is_not_healthy() {
    let channel = channel("ch-empty", Vec::new());
    let summary = channel.health(&HealthSnapshot::empty());
    assert_eq!(summary.status(), HealthStatus::Unmeasured);
    assert!(!summary.is_healthy());
    assert!(
        summary.to_string().contains("unmeasured"),
        "an empty channel says why: {summary}"
    );
}

#[test]
fn offline_outranks_unmeasured_which_outranks_degraded() {
    let channel = channel(
        "ch-order",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-a")),
            source("s-b", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-b")),
            source("s-c", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-c")),
        ],
    );
    let health = snapshot(vec![
        reading("bridge-a", BridgeState::Offline, "no answer"),
        reading("bridge-b", BridgeState::Degraded, "latency 1400ms"),
    ]);
    // bridge-c is unmeasured.
    let summary = channel.health(&health);
    assert_eq!(summary.status(), HealthStatus::Offline);
    assert_eq!(summary.offline().len(), 1);
    assert_eq!(summary.degraded().len(), 1);
    assert_eq!(summary.unmeasured().len(), 1);
}

#[test]
fn a_stream_and_an_inactive_source_are_named_rather_than_counted_either_way() {
    let channel = channel(
        "ch-named",
        vec![
            source("s-stream", OnUnavailable::Drop, RoutePolicy::Refuse)
                .of_kind(SourceType::Stream),
            source("s-off", OnUnavailable::Annotate, RoutePolicy::Refuse).inactive(),
            source("s-live", OnUnavailable::Annotate, RoutePolicy::Refuse),
        ],
    );
    let summary = channel.health(&HealthSnapshot::empty());

    assert_eq!(summary.status(), HealthStatus::Healthy);
    assert_eq!(
        summary.healthy(),
        [source_id("s-live")],
        "a source with no bridge has no bridge to be unwell"
    );
    assert_eq!(summary.stream(), [source_id("s-stream")]);
    assert_eq!(summary.inactive(), [source_id("s-off")]);
    let rendered = summary.to_string();
    assert!(
        rendered.contains("stream (no bridge): s-stream"),
        "{rendered}"
    );
    assert!(rendered.contains("inactive: s-off"), "{rendered}");
    assert!(rendered.contains("healthy: s-live"), "{rendered}");
    assert_eq!(
        name("Fixture channel").as_str(),
        summary.name().as_str(),
        "the summary carries the channel's label"
    );
}
