//! Dispatch: where a channel writes, and what happens when the bridge in front of it is not well.
//!
//! Two rules are what this file defends. An **unmeasured** bridge is not a destination - it reroutes
//! or refuses exactly as an offline one does. And no dispatch is ever silently dropped: every source
//! appears once, as a route or as an exclusion with a reason.

mod support;

use channel_aggregate::{BridgeState, OnUnavailable, Route, RoutePolicy, SourceType};
use support::{backend, bridge, channel, reading, snapshot, source, source_id};

fn refused(route: &Route) -> &channel_aggregate::RouteRefusal {
    route.refusal().expect("a refused route")
}

#[test]
fn a_healthy_bridge_dispatches_directly() {
    let channel = channel(
        "ch-direct",
        vec![
            source(
                "s-a",
                OnUnavailable::Annotate,
                RoutePolicy::Reroute {
                    native: backend("native-a"),
                },
            )
            .of_backend(backend("microblog"))
            .through(bridge("bridge-a")),
        ],
    );
    let plan = channel.dispatch(&snapshot(vec![reading(
        "bridge-a",
        BridgeState::Healthy,
        "4ms",
    )]));

    assert_eq!(plan.routes().len(), 1);
    assert_eq!(plan.routes()[0].code(), "direct");
    assert!(plan.routes()[0].is_delivered());
    assert!(plan.warnings().is_empty());
    assert!(plan.excluded().is_empty());
    assert_eq!(plan.fallbacks(), 0);
    assert!(plan.refusals().is_empty());
    assert_eq!(
        plan.routes()[0].target().backend(),
        Some(&backend("microblog"))
    );
}

#[test]
fn a_source_with_no_bridge_dispatches_directly() {
    let channel = channel(
        "ch-no-bridge",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse)
                .of_backend(backend("microblog")),
        ],
    );
    let plan = channel.dispatch(&snapshot(Vec::new()));
    assert_eq!(plan.routes()[0].code(), "direct");
    assert_eq!(plan.routes()[0].target().bridge(), None);
}

#[test]
fn a_degraded_bridge_delivers_with_a_warning_that_says_what_is_wrong() {
    let channel = channel(
        "ch-degraded",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-a")),
        ],
    );
    let plan = channel.dispatch(&snapshot(vec![reading(
        "bridge-a",
        BridgeState::Degraded,
        "latency 1400ms",
    )]));

    assert_eq!(plan.routes()[0].code(), "direct");
    assert_eq!(plan.warnings().len(), 1);
    let warning = &plan.warnings()[0];
    assert_eq!(warning.source(), &source_id("s-a"));
    assert_eq!(warning.bridge(), &bridge("bridge-a"));
    assert_eq!(warning.reason(), "latency 1400ms");
    let rendered = warning.to_string();
    assert!(rendered.contains("degraded"), "{rendered}");
    assert!(rendered.contains("latency 1400ms"), "{rendered}");
}

#[test]
fn an_offline_bridge_reroutes_to_the_declared_native_backend() {
    let channel = channel(
        "ch-reroute",
        vec![
            source(
                "s-a",
                OnUnavailable::Annotate,
                RoutePolicy::Reroute {
                    native: backend("native-a"),
                },
            )
            .of_backend(backend("microblog"))
            .through(bridge("bridge-a")),
        ],
    );
    let plan = channel.dispatch(&snapshot(vec![reading(
        "bridge-a",
        BridgeState::Offline,
        "upstream answered 503",
    )]));

    assert_eq!(plan.routes().len(), 1);
    match &plan.routes()[0] {
        Route::Fallback {
            from,
            to,
            because,
            reason,
            target,
            ..
        } => {
            assert_eq!(from, &bridge("bridge-a"));
            assert_eq!(to, &backend("native-a"));
            assert_eq!(*because, BridgeState::Offline);
            assert_eq!(reason, "upstream answered 503");
            assert_eq!(
                target.bridge(),
                Some(&bridge("bridge-a")),
                "the route still names the target the source declared"
            );
        }
        other => panic!("expected a fallback route, got {other:?}"),
    }
    assert_eq!(plan.fallbacks(), 1);
    assert!(plan.refusals().is_empty());
    assert!(
        plan.warnings().is_empty(),
        "a reroute is stated on the route"
    );
    let rendered = plan.routes()[0].to_string();
    assert!(rendered.contains("fallback"), "{rendered}");
    assert!(rendered.contains("native-a"), "{rendered}");
    assert!(rendered.contains("offline"), "{rendered}");
}

#[test]
fn an_offline_bridge_refuses_with_a_code_when_the_source_declares_refuse() {
    let channel = channel(
        "ch-refuse",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse)
                .of_backend(backend("microblog"))
                .through(bridge("bridge-a")),
        ],
    );
    let plan = channel.dispatch(&snapshot(vec![reading(
        "bridge-a",
        BridgeState::Offline,
        "upstream answered 503",
    )]));

    let route = &plan.routes()[0];
    assert_eq!(route.code(), "refused");
    assert!(!route.is_delivered());
    assert_eq!(refused(route).code(), "bridge_offline");
    assert_eq!(refused(route).bridge(), &bridge("bridge-a"));
    assert_eq!(refused(route).state(), BridgeState::Offline);
    assert_eq!(refused(route).reason(), "upstream answered 503");
    let rendered = route.to_string();
    assert!(rendered.contains("bridge_offline"), "{rendered}");
    assert!(rendered.contains("upstream answered 503"), "{rendered}");
    assert_eq!(plan.refusals().len(), 1);
}

#[test]
fn an_unmeasured_bridge_is_not_a_destination_and_reroutes() {
    // The arm the crate exists for: the reference saw status unknown, applied no fallback and
    // addressed the dispatch to the bridge anyway.
    let channel = channel(
        "ch-unmeasured-reroute",
        vec![
            source(
                "s-a",
                OnUnavailable::Annotate,
                RoutePolicy::Reroute {
                    native: backend("native-a"),
                },
            )
            .of_backend(backend("microblog"))
            .through(bridge("bridge-a")),
        ],
    );
    let plan = channel.dispatch(&snapshot(Vec::new()));

    match &plan.routes()[0] {
        Route::Fallback {
            because,
            reason,
            to,
            ..
        } => {
            assert_eq!(*because, BridgeState::Unmeasured);
            assert_eq!(to, &backend("native-a"));
            assert!(
                reason.contains("nothing establishes that it is well"),
                "{reason}"
            );
        }
        other => panic!("expected a fallback route, got {other:?}"),
    }
    assert_eq!(plan.fallbacks(), 1);
}

#[test]
fn an_unmeasured_bridge_refuses_with_bridge_unmeasured() {
    let channel = channel(
        "ch-unmeasured-refuse",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-a")),
        ],
    );
    let plan = channel.dispatch(&snapshot(Vec::new()));

    assert_eq!(plan.routes()[0].code(), "refused");
    assert_eq!(refused(&plan.routes()[0]).code(), "bridge_unmeasured");
    assert_eq!(refused(&plan.routes()[0]).state(), BridgeState::Unmeasured);
}

#[test]
fn unmeasured_and_offline_take_the_same_dispatch_path_for_each_policy() {
    for policy in [
        RoutePolicy::Reroute {
            native: backend("native-a"),
        },
        RoutePolicy::Refuse,
    ] {
        let channel = channel(
            "ch-equivalence",
            vec![source("s-a", OnUnavailable::Annotate, policy).through(bridge("bridge-a"))],
        );
        let offline = channel.dispatch(&snapshot(vec![reading(
            "bridge-a",
            BridgeState::Offline,
            "no answer",
        )]));
        let unmeasured = channel.dispatch(&snapshot(Vec::new()));

        assert_eq!(offline.routes().len(), unmeasured.routes().len());
        assert_eq!(offline.routes()[0].code(), unmeasured.routes()[0].code());
        assert_eq!(
            offline.routes()[0].fallback_to(),
            unmeasured.routes()[0].fallback_to()
        );
    }
}

#[test]
fn a_stream_source_is_excluded_with_a_reason_rather_than_skipped() {
    let channel = channel(
        "ch-stream",
        vec![
            source("s-stream", OnUnavailable::Drop, RoutePolicy::Refuse)
                .of_kind(SourceType::Stream),
        ],
    );
    let plan = channel.dispatch(&snapshot(Vec::new()));

    assert!(plan.routes().is_empty());
    assert_eq!(plan.excluded().len(), 1);
    assert_eq!(plan.excluded()[0].source(), &source_id("s-stream"));
    assert_eq!(
        plan.excluded()[0].code(),
        "stream_source_has_no_outbound_dispatch"
    );
    assert!(plan.is_complete());
}

#[test]
fn an_inactive_source_is_excluded_with_a_reason() {
    let channel = channel(
        "ch-inactive",
        vec![source("s-off", OnUnavailable::Annotate, RoutePolicy::Refuse).inactive()],
    );
    let plan = channel.dispatch(&snapshot(Vec::new()));

    assert!(plan.routes().is_empty());
    assert_eq!(plan.excluded()[0].code(), "inactive");
    assert!(plan.is_complete());
}

#[test]
fn every_declared_source_appears_exactly_once_in_a_mixed_plan() {
    let channel = channel(
        "ch-mixed",
        vec![
            source(
                "s-a",
                OnUnavailable::Annotate,
                RoutePolicy::Reroute {
                    native: backend("native-a"),
                },
            )
            .through(bridge("bridge-a")),
            source("s-b", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-b")),
            source("s-c", OnUnavailable::Drop, RoutePolicy::Refuse).through(bridge("bridge-c")),
            source("s-d", OnUnavailable::Annotate, RoutePolicy::Refuse)
                .of_backend(backend("microblog")),
            source("s-stream", OnUnavailable::Drop, RoutePolicy::Refuse)
                .of_kind(SourceType::Stream),
            source("s-off", OnUnavailable::Annotate, RoutePolicy::Refuse).inactive(),
        ],
    );
    let health = snapshot(vec![
        reading("bridge-a", BridgeState::Healthy, "4ms"),
        reading("bridge-b", BridgeState::Degraded, "latency 1400ms"),
        // bridge-c is unmeasured.
    ]);
    let plan = channel.dispatch(&health);

    assert!(plan.is_complete(), "{plan}");
    assert_eq!(plan.accounted(), channel.len());
    assert_eq!(plan.routes().len(), 4);
    assert_eq!(plan.excluded().len(), 2);
    assert_eq!(plan.warnings().len(), 1);
    assert_eq!(plan.fallbacks(), 0);

    let mut sources = plan
        .routes()
        .iter()
        .map(|route| route.source().as_str().to_owned())
        .chain(
            plan.excluded()
                .iter()
                .map(|exclusion| exclusion.source().as_str().to_owned()),
        )
        .collect::<Vec<String>>();
    sources.sort();
    sources.dedup();
    assert_eq!(
        sources.len(),
        channel.len(),
        "a source appears once: {sources:?}"
    );

    // s-c is unmeasured with the refuse policy, so it is refused rather than delivered.
    let refused_sources = plan
        .refusals()
        .iter()
        .map(|route| route.source().as_str().to_owned())
        .collect::<Vec<String>>();
    assert_eq!(refused_sources, ["s-c"]);
    assert_eq!(refused(&plan.routes()[2]).code(), "bridge_unmeasured");
}

#[test]
fn a_plan_renders_its_counts_and_every_line() {
    let channel = channel(
        "ch-render",
        vec![
            source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse).through(bridge("bridge-a")),
            source("s-b", OnUnavailable::Annotate, RoutePolicy::Refuse)
                .of_backend(backend("microblog")),
        ],
    );
    let plan = channel.dispatch(&snapshot(vec![reading(
        "bridge-a",
        BridgeState::Offline,
        "upstream answered 503",
    )]));
    let rendered = plan.to_string();

    assert!(
        rendered.starts_with("ch-render (Fixture channel): 2 sources"),
        "{rendered}"
    );
    assert!(rendered.contains("1 refused"), "{rendered}");
    assert!(
        rendered.contains("s-a refused (bridge_offline)"),
        "{rendered}"
    );
    assert!(rendered.contains("s-b direct"), "{rendered}");
}
