//! The four filters, one at a time and together, and the scope that is checked before them.
//!
//! A filter is the source's, never a channel-wide switch, so every test here builds the narrow
//! source and the wide one side by side and checks that neither answers for the other.

mod support;

use channel_aggregate::{Epistemic, Filters, OnUnavailable, RoutePolicy, Timeline};
use support::{backend, bridge, channel, community, post, snapshot, source, tag};

fn admitted(filters: Filters, posts: &[channel_aggregate::Post]) -> Vec<String> {
    let channel = channel(
        "ch-filter",
        vec![source("s-a", OnUnavailable::Annotate, RoutePolicy::Refuse).filtered_by(filters)],
    );
    let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), posts);
    timeline
        .entries()
        .iter()
        .map(|entry| entry.post().id().to_string())
        .collect()
}

#[test]
fn an_undeclared_filter_selects_everything() {
    let posts = [
        post("p-1", 0),
        post("p-2", 60).with_tags(vec![tag("beta")]).scored(9),
        post("p-3", 120).by_bot(),
    ];
    assert_eq!(admitted(Filters::none(), &posts), ["p-3", "p-2", "p-1"]);
}

#[test]
fn the_tag_filter_admits_a_post_carrying_any_declared_tag() {
    let posts = [
        post("p-alpha", 0).with_tags(vec![tag("alpha")]),
        post("p-beta", 60).with_tags(vec![tag("beta")]),
        post("p-both", 120).with_tags(vec![tag("beta"), tag("alpha")]),
    ];
    assert_eq!(
        admitted(Filters::none().tagging(vec![tag("alpha")]), &posts),
        ["p-both", "p-alpha"]
    );
    assert_eq!(
        admitted(
            Filters::none().tagging(vec![tag("alpha"), tag("beta")]),
            &posts
        ),
        ["p-both", "p-beta", "p-alpha"]
    );
}

#[test]
fn the_tag_filter_ignores_ascii_case_on_both_sides() {
    // The reference lowercased the declared tags and the post's tags; the rule kept is that the
    // comparison ignores ASCII case, which answers the same for these fixtures.
    let posts = [post("p-1", 0).with_tags(vec![tag("ALPHA")])];
    assert_eq!(
        admitted(Filters::none().tagging(vec![tag("alpha")]), &posts),
        ["p-1"]
    );
    let posts = [post("p-1", 0).with_tags(vec![tag("alpha")])];
    assert_eq!(
        admitted(Filters::none().tagging(vec![tag("ALPHA")]), &posts),
        ["p-1"]
    );
}

#[test]
fn an_empty_tag_list_selects_everything_rather_than_nothing() {
    let posts = [post("p-1", 0), post("p-2", 60)];
    assert_eq!(
        admitted(Filters::none().tagging(Vec::new()), &posts),
        ["p-2", "p-1"]
    );
}

#[test]
fn the_score_filter_passes_a_post_at_exactly_the_threshold() {
    // The reference used a strict less-than, so a post whose score equals the minimum is admitted.
    let posts = [
        post("p-low", 0).scored(4),
        post("p-at", 60).scored(5),
        post("p-high", 120).scored(6),
    ];
    assert_eq!(
        admitted(Filters::none().scoring_at_least(5), &posts),
        ["p-high", "p-at"]
    );
}

#[test]
fn a_negative_score_threshold_is_a_real_threshold() {
    let posts = [post("p-neg", 0).scored(-3), post("p-zero", 60).scored(0)];
    assert_eq!(
        admitted(Filters::none().scoring_at_least(-1), &posts),
        ["p-zero"]
    );
    assert_eq!(
        admitted(Filters::none().scoring_at_least(-3), &posts),
        ["p-zero", "p-neg"]
    );
}

#[test]
fn the_epistemic_filter_admits_the_declared_states_and_nothing_else() {
    let posts = [
        post("p-hyp", 0).asserting(Epistemic::Hypothesis),
        post("p-corr", 60).asserting(Epistemic::Corroborated),
        post("p-none", 120),
    ];
    assert_eq!(
        admitted(
            Filters::none().asserting(vec![Epistemic::Corroborated, Epistemic::Crystallized]),
            &posts
        ),
        ["p-corr"]
    );
    // A post whose source asserts nothing is not admitted by a filter over states: it has not been
    // shown to be in one.
    assert_eq!(
        admitted(
            Filters::none().asserting(vec![Epistemic::Hypothesis]),
            &posts
        ),
        ["p-hyp"]
    );
}

#[test]
fn an_empty_epistemic_list_selects_everything() {
    let posts = [
        post("p-hyp", 0).asserting(Epistemic::Hypothesis),
        post("p-none", 60),
    ];
    assert_eq!(
        admitted(Filters::none().asserting(Vec::new()), &posts),
        ["p-none", "p-hyp"]
    );
}

#[test]
fn the_bots_only_filter_admits_only_a_bot_author() {
    let posts = [post("p-bot", 0).by_bot(), post("p-human", 60)];
    assert_eq!(admitted(Filters::none().bots_only(), &posts), ["p-bot"]);
}

#[test]
fn all_four_filters_together_admit_the_one_post_that_satisfies_every_one() {
    let posts = [
        post("p-score", 0)
            .scored(1)
            .asserting(Epistemic::Corroborated)
            .by_bot()
            .with_tags(vec![tag("alpha")]),
        post("p-tag", 60)
            .scored(9)
            .asserting(Epistemic::Corroborated)
            .by_bot()
            .with_tags(vec![tag("beta")]),
        post("p-human", 120)
            .scored(9)
            .asserting(Epistemic::Corroborated)
            .with_tags(vec![tag("alpha")]),
        post("p-state", 180)
            .scored(9)
            .asserting(Epistemic::Hypothesis)
            .by_bot()
            .with_tags(vec![tag("alpha")]),
        post("p-good", 240)
            .scored(9)
            .asserting(Epistemic::Corroborated)
            .by_bot()
            .with_tags(vec![tag("alpha")]),
    ];
    assert_eq!(
        admitted(
            Filters::none()
                .tagging(vec![tag("alpha")])
                .scoring_at_least(5)
                .asserting(vec![Epistemic::Corroborated, Epistemic::Crystallized])
                .bots_only(),
            &posts
        ),
        ["p-good"]
    );
}

#[test]
fn a_filter_is_the_sources_own_and_never_a_channel_wide_switch() {
    let channel = channel(
        "ch-two-filters",
        vec![
            source("s-narrow", OnUnavailable::Annotate, RoutePolicy::Refuse)
                .filtered_by(Filters::none().tagging(vec![tag("beta")])),
            source("s-wide", OnUnavailable::Annotate, RoutePolicy::Refuse),
        ],
    );
    let posts = [
        post("p-beta", 0).with_tags(vec![tag("beta")]),
        post("p-alpha", 60).with_tags(vec![tag("alpha")]),
    ];

    let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &posts);

    // Both posts are in the timeline: the wide source contributes both, the narrow one only p-beta.
    assert_eq!(timeline.len(), 2);
    let held = timeline.entry(&posts[0].dedupe_key()).expect("p-beta");
    assert_eq!(
        held.sources().len(),
        2,
        "p-beta is admitted by both sources"
    );
    let held = timeline.entry(&posts[1].dedupe_key()).expect("p-alpha");
    assert_eq!(
        held.sources().len(),
        1,
        "p-alpha is admitted only by the wide source"
    );
}

#[test]
fn scope_is_exact_and_checked_before_the_filters() {
    let channel = channel(
        "ch-scope",
        vec![
            source("s-backend", OnUnavailable::Annotate, RoutePolicy::Refuse)
                .of_backend(backend("microblog")),
            source("s-bridge", OnUnavailable::Annotate, RoutePolicy::Refuse)
                .through(bridge("bridge-a")),
            source("s-community", OnUnavailable::Annotate, RoutePolicy::Refuse)
                .in_community(community("room-1")),
        ],
    );
    let posts = [
        post("p-microblog", 0),
        support::post_on("p-linkfeed", "linkfeed", 60),
        post("p-bridge-a", 120).through(bridge("bridge-a")),
        post("p-bridge-b", 180).through(bridge("bridge-b")),
        post("p-room-1", 240).in_community(community("room-1")),
        post("p-room-2", 300).in_community(community("room-2")),
    ];

    let timeline = Timeline::aggregate(&channel, &snapshot(Vec::new()), &posts);

    // Every post but one is in some source's intersection. p-linkfeed is nobody's: the only source
    // scoped to microblog is the first, and a post from another backend is not judged by a filter it
    // was never in scope for.
    assert_eq!(timeline.len(), 5);
    assert!(timeline.entry(&posts[1].dedupe_key()).is_none());
}
