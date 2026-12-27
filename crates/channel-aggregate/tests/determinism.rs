//! Order independence, proved by enumeration rather than asserted in prose.
//!
//! The rule this file exists to defend: every output - the entries, every rendering, the dispatch
//! plan and the health summary - is a function of the *sets* of sources, posts and readings, and
//! never of the order they were presented in.
//!
//! The proof is exhaustive over the small lists these tests use. Every permutation of the source
//! list and every permutation of the post pool is built, aggregated, and compared to the first
//! answer by value, by id and by rendered text. A merge that kept the first copy it met, or a sort
//! that leaned on input order, fails on the second permutation.

mod support;

use channel_aggregate::{
    BridgeState, Channel, Community, Filters, OnUnavailable, Post, RoutePolicy, SourceType,
    Timeline,
};
use support::{backend, bridge, channel, community, post, reading, snapshot, source, tag};

/// Every permutation of `0..count`, by insertion: each element is removed, placed next, and put back.
fn permutations(count: usize) -> Vec<Vec<usize>> {
    fn walk(prefix: &mut Vec<usize>, rest: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if rest.is_empty() {
            out.push(prefix.clone());
            return;
        }
        for index in 0..rest.len() {
            let item = rest.remove(index);
            prefix.push(item);
            walk(prefix, rest, out);
            rest.insert(index, item);
            prefix.pop();
        }
    }

    let mut out = Vec::new();
    walk(&mut Vec::new(), &mut (0..count).collect(), &mut out);
    out
}

#[test]
fn the_permutation_helper_is_exhaustive() {
    // A wrong helper would make every test below vacuous, so the helper is checked first.
    let all = permutations(3);
    assert_eq!(all.len(), 6);
    let distinct: std::collections::BTreeSet<Vec<usize>> = all.iter().cloned().collect();
    assert_eq!(distinct.len(), 6);
    assert!(all.contains(&vec![2, 1, 0]));
    assert_eq!(permutations(4).len(), 24);
}

fn sources() -> Vec<channel_aggregate::ChannelSource> {
    vec![
        source(
            "s-a",
            OnUnavailable::Annotate,
            RoutePolicy::Reroute {
                native: backend("native-a"),
            },
        )
        .through(bridge("bridge-a"))
        .filtered_by(Filters::none().tagging(vec![tag("alpha")])),
        source("s-b", OnUnavailable::Drop, RoutePolicy::Refuse).through(bridge("bridge-b")),
        source("s-c", OnUnavailable::Annotate, RoutePolicy::Refuse)
            .of_backend(backend("room"))
            .in_community(community("room-1")),
        source("s-d", OnUnavailable::Annotate, RoutePolicy::Refuse)
            .of_kind(SourceType::Shadow)
            .of_backend(backend("shadowfeed")),
    ]
}

fn posts() -> Vec<Post> {
    vec![
        post("p-1", -60)
            .through(bridge("bridge-a"))
            .with_tags(vec![tag("alpha")]),
        post("p-1", -60)
            .through(bridge("bridge-a"))
            .titled("Full copy")
            .expect("a title")
            .with_tags(vec![tag("alpha")]),
        support::post_on("p-3", "room", 0).in_community(community("room-1")),
        support::post_on("p-4", "shadowfeed", 0),
        post("p-5", -30).through(bridge("bridge-b")),
    ]
}

fn readings() -> Vec<channel_aggregate::BridgeReport> {
    vec![
        reading("bridge-a", BridgeState::Offline, "upstream answered 503"),
        reading("bridge-b", BridgeState::Degraded, "latency 1400ms"),
    ]
}

fn ordered_sources(permutation: &[usize]) -> Vec<channel_aggregate::ChannelSource> {
    let all = sources();
    permutation
        .iter()
        .map(|index| all[*index].clone())
        .collect()
}

fn ordered_posts(permutation: &[usize]) -> Vec<Post> {
    let all = posts();
    permutation
        .iter()
        .map(|index| all[*index].clone())
        .collect()
}

#[test]
fn the_timeline_is_the_same_for_every_order_of_sources_and_posts() {
    let health = snapshot(readings());
    let mut expected: Option<(String, Vec<String>)> = None;

    for source_order in permutations(4) {
        let channel = channel("ch-order", ordered_sources(&source_order));
        for post_order in permutations(5) {
            let pool = ordered_posts(&post_order);
            let timeline = Timeline::aggregate(&channel, &health, &pool);

            let ids = timeline
                .entries()
                .iter()
                .map(|entry| entry.post().id().to_string())
                .collect::<Vec<String>>();
            let rendered = timeline.to_string();

            // The answer itself, on the first permutation.
            if expected.is_none() {
                assert_eq!(ids, ["p-3", "p-4", "p-1"]);
                assert_eq!(timeline.omissions().len(), 1);
                assert_eq!(timeline.omissions()[0].source().as_str(), "s-b");
                assert!(timeline.entries()[2].is_annotated());
                assert_eq!(
                    timeline.entries()[2].post().title(),
                    Some("Full copy"),
                    "the more complete copy of p-1 wins"
                );
                expected = Some((rendered.clone(), ids.clone()));
            }

            match &expected {
                Some((first_rendered, first_ids)) => {
                    assert_eq!(first_ids, &ids, "entry order moved with the input order");
                    assert_eq!(
                        first_rendered, &rendered,
                        "the rendering moved with the input order"
                    );
                }
                None => unreachable!("the first permutation sets the expectation"),
            }
        }
    }
}

#[test]
fn the_dispatch_plan_is_the_same_for_every_order_of_sources() {
    let health = snapshot(readings());
    let mut expected: Option<String> = None;

    for source_order in permutations(4) {
        let channel = channel("ch-dispatch-order", ordered_sources(&source_order));
        let plan = channel.dispatch(&health);
        let rendered = plan.to_string();

        assert!(plan.is_complete());
        assert_eq!(plan.routes().len(), 4);
        let sources = plan
            .routes()
            .iter()
            .map(|route| route.source().as_str())
            .collect::<Vec<&str>>();
        assert_eq!(
            sources,
            ["s-a", "s-b", "s-c", "s-d"],
            "routes are ordered by source identifier, not by declaration"
        );

        match &expected {
            None => expected = Some(rendered),
            Some(first) => assert_eq!(first, &rendered, "the plan moved with the input order"),
        }
    }
}

#[test]
fn the_health_summary_is_the_same_for_every_order_of_sources() {
    let health = snapshot(readings());
    let mut expected: Option<String> = None;

    for source_order in permutations(4) {
        let channel = channel("ch-health-order", ordered_sources(&source_order));
        let summary = channel.health(&health);
        let rendered = summary.to_string();

        assert_eq!(summary.status(), channel_aggregate::HealthStatus::Offline);
        assert_eq!(summary.healthy().len(), 2, "s-c and s-d have no bridge");

        match &expected {
            None => expected = Some(rendered),
            Some(first) => assert_eq!(first, &rendered, "the summary moved with the input order"),
        }
    }
}

#[test]
fn a_channel_built_in_any_order_declares_the_same_sources() {
    let reference: Channel = channel("ch-same", sources());
    for source_order in permutations(4) {
        let permuted = channel("ch-same", ordered_sources(&source_order));
        assert_eq!(permuted.len(), reference.len());
        for source in reference.sources() {
            let held = permuted.source(source.id()).expect("the same source");
            assert_eq!(held, source);
        }
    }
}

#[test]
fn the_dedupe_winner_and_the_sort_do_not_lean_on_the_pool_order() {
    // The smallest case the rules could get wrong, stated on its own: two copies of one post and two
    // posts at one instant, in both orders.
    let channel = channel(
        "ch-two-orders",
        vec![source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse)],
    );
    let health = snapshot(Vec::new());
    let sparse = post("d-1", 0);
    let complete = post("d-1", 0).titled("Full copy").expect("a title");
    let z = post("t-z", 0);
    let a = post("t-a", 0);

    for pool in [
        vec![sparse.clone(), complete.clone(), z.clone(), a.clone()],
        vec![a.clone(), z.clone(), complete.clone(), sparse.clone()],
    ] {
        let timeline = Timeline::aggregate(&channel, &health, &pool);
        let ids = timeline
            .entries()
            .iter()
            .map(|entry| entry.post().id().as_str())
            .collect::<Vec<&str>>();
        assert_eq!(ids, ["d-1", "t-a", "t-z"]);
        let held = timeline
            .entry(&sparse.dedupe_key())
            .expect("the merged entry");
        assert_eq!(held.post().title(), Some("Full copy"));
        assert_eq!(held.post().content(), "d-1 body");
    }
}

// --------------------------------------------------------------------------- #
// Two copies that render alike are not the same post
// --------------------------------------------------------------------------- #

/// One bridge-less, unfiltered source, so the pool is admitted whatever the health snapshot says.
fn bare_channel() -> Channel {
    channel(
        "ch-tie",
        vec![source(
            "s-tie",
            OnUnavailable::Annotate,
            RoutePolicy::Refuse,
        )],
    )
}

/// Copies of one post whose optional parts differ only in which slot holds a literal `-`.
///
/// The rendering writes an absent part as `-`, so a title of `-` with no url renders exactly like no
/// title with a url of `-`. A tie-break built on the rendering cannot separate those two and kept
/// whichever copy the pool offered first, so the timeline followed pool order even though the copies
/// are different posts. The comparison is on the fields now, presence and absence included.
#[test]
fn copies_that_render_alike_are_ordered_by_their_fields_not_by_the_pool() {
    let health = snapshot(readings());
    let channel = bare_channel();

    // A title of "-" with no url, against no title with a url of "-".
    let titled_dash = post("tie-1", 0).titled("-").expect("a title");
    let linked_dash = post("tie-1", 0).linking("-").expect("a url");
    assert_eq!(
        titled_dash.completeness(),
        linked_dash.completeness(),
        "they tie on completeness, so the field comparison decides"
    );
    assert_eq!(
        titled_dash.render(),
        linked_dash.render(),
        "and they render alike, which is the trap"
    );

    let forward = Timeline::aggregate(
        &channel,
        &health,
        &[titled_dash.clone(), linked_dash.clone()],
    );
    let backward = Timeline::aggregate(&channel, &health, &[linked_dash, titled_dash]);
    assert_eq!(
        forward.entries().len(),
        1,
        "the copy is merged, so the test is not vacuous"
    );
    assert_eq!(
        forward, backward,
        "the winner is a function of the posts, not of pool order"
    );
}

/// The same trap in the title-versus-community slots.
#[test]
fn a_title_of_dash_and_a_community_of_dash_are_still_ordered() {
    let health = snapshot(readings());
    let channel = bare_channel();

    let titled_dash = post("tie-2", 0).titled("-").expect("a title");
    let community_dash = post("tie-2", 0).in_community(Community::parse("-").expect("a community"));
    assert_eq!(
        titled_dash.completeness(),
        community_dash.completeness(),
        "one optional part each"
    );
    assert_eq!(
        titled_dash.render(),
        community_dash.render(),
        "absent and present both render as -"
    );

    let forward = Timeline::aggregate(
        &channel,
        &health,
        &[titled_dash.clone(), community_dash.clone()],
    );
    let backward = Timeline::aggregate(&channel, &health, &[community_dash, titled_dash]);
    assert_eq!(forward.entries().len(), 1, "merged, not vacuous");
    assert_eq!(forward, backward, "the winner does not follow pool order");
}

/// The control: a copy carrying strictly more optional parts still wins, in either order.
#[test]
fn a_more_complete_copy_still_wins_in_either_order() {
    let health = snapshot(readings());
    let channel = bare_channel();

    let sparse = post("tie-3", 0);
    let rich = post("tie-3", 0)
        .titled("a title")
        .expect("a title")
        .linking("https://a.example/1")
        .expect("a url");
    assert!(rich.completeness() > sparse.completeness());

    let forward = Timeline::aggregate(&channel, &health, &[sparse.clone(), rich.clone()]);
    let backward = Timeline::aggregate(&channel, &health, &[rich, sparse]);
    assert_eq!(forward.entries().len(), 1);
    assert_eq!(forward, backward);
    assert_eq!(
        forward.entries()[0].post().title(),
        Some("a title"),
        "completeness decides before the field comparison does"
    );
}
