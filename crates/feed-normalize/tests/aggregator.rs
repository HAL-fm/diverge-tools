//! The aggregator mapper: the lifecycle rule, the title composition, the community fallback, and
//! what an empty config does instead.
//!
//! ported: the post-view parser cases in tests/test_backends.py, and ::test_derive_epistemic_status_lifecycle.

use feed_normalize::{
    AggregatedPost, AggregatorRules, Config, Counts, Epistemic, EpistemicRules,
    EpistemicThresholds, MediaType, PostView, aggregator,
};

fn rules() -> AggregatorRules {
    AggregatorRules {
        community_prefix: Some("!".to_owned()),
        mention_url_template: Some("https://{host}/u/{user}".to_owned()),
        epistemic: EpistemicRules {
            crystallized_tags: vec!["crystallized".to_owned()],
            graduated_tags: vec!["graduated".to_owned()],
            graduation_markers: vec!["urn:example:".to_owned()],
            thresholds: Some(EpistemicThresholds::default()),
        },
    }
}

fn config() -> Config {
    Config {
        aggregator: rules(),
        ..Config::empty()
    }
}

fn view<'a>(tags: &'a [&'a str], counts: Option<Counts>) -> PostView<'a> {
    PostView {
        post: AggregatedPost {
            id: Some("501"),
            title: None,
            body: Some("<p>hello <b>there</b></p>"),
            url: Some("https://agg.example/post/501"),
            published: Some("2026-09-29T12:00:00.000Z"),
            tags,
            ..AggregatedPost::default()
        },
        community_title: Some("Rust"),
        counts,
        ..PostView::default()
    }
}

fn counts(score: i64, upvotes: i64, downvotes: i64, comments: i64) -> Counts {
    Counts {
        score: Some(score),
        upvotes: Some(upvotes),
        downvotes: Some(downvotes),
        comments: Some(comments),
    }
}

#[test]
fn a_post_view_maps_with_its_counts_and_community() {
    let post =
        aggregator::parse_post(&view(&[], Some(counts(12, 14, 2, 7))), &config()).expect("maps");
    assert_eq!(post.id, "501");
    assert_eq!(post.content, "hello there");
    assert_eq!(post.community.as_deref(), Some("Rust"));
    assert_eq!(
        (post.score, post.upvotes, post.downvotes, post.comments),
        (12, 14, 2, 7)
    );
    assert_eq!(post.epistemic, Some(Epistemic::Corroborated));
}

#[test]
fn a_post_with_no_counts_has_zeroes_and_is_not_refused() {
    let post = aggregator::parse_post(&view(&[], None), &config()).expect("maps");
    assert_eq!(
        (post.score, post.upvotes, post.downvotes, post.comments),
        (0, 0, 0, 0)
    );
    assert_eq!(post.epistemic, Some(Epistemic::Hypothesis));
}

#[test]
fn the_title_is_kept_and_prefixed_only_when_the_body_does_not_hold_it() {
    let mut named = view(&[], None);
    named.post.title = Some("  Findings: drift  ");
    named.post.body = Some("<p>Observed drift.</p>");
    let post = aggregator::parse_post(&named, &config()).expect("maps");
    assert_eq!(post.title.as_deref(), Some("Findings: drift"));
    assert_eq!(post.content, "[Findings: drift]\n\nObserved drift.");

    let mut repeated = view(&[], None);
    repeated.post.title = Some("drift");
    repeated.post.body = Some("<p>Observed drift.</p>");
    assert_eq!(
        aggregator::parse_post(&repeated, &config())
            .expect("maps")
            .content,
        "Observed drift."
    );

    let mut title_only = view(&[], None);
    title_only.post.title = Some("Title only");
    title_only.post.body = Some("");
    let post = aggregator::parse_post(&title_only, &config()).expect("maps");
    assert_eq!(post.title.as_deref(), Some("Title only"));
    assert_eq!(post.content, "Title only");

    let mut neither = view(&[], None);
    neither.post.title = None;
    neither.post.body = Some("");
    let post = aggregator::parse_post(&neither, &config()).expect("maps");
    assert_eq!(post.title, None);
    assert_eq!(post.content, "");
}

#[test]
fn the_thumbnail_and_the_embedded_link_become_attachments_without_duplicates() {
    let mut embedded = view(&[], None);
    embedded.thumbnail = Some(feed_normalize::MediaRef {
        url: Some("https://agg.example/t.png"),
        alt: Some("thumb"),
        width: Some(100),
        height: Some(50),
    });
    embedded.embed_url = Some("https://news.example/a");
    let post = aggregator::parse_post(&embedded, &config()).expect("maps");
    assert_eq!(post.attachments.len(), 2);
    assert_eq!(post.attachments[0].media, MediaType::Image);
    assert_eq!(post.attachments[0].alt.as_deref(), Some("thumb"));
    assert_eq!(post.attachments[1].media, MediaType::Link);
    assert_eq!(post.evidence_url.as_deref(), Some("https://news.example/a"));

    let mut same = view(&[], None);
    same.thumbnail = Some(feed_normalize::MediaRef {
        url: Some("https://agg.example/t.png"),
        ..feed_normalize::MediaRef::default()
    });
    same.embed_url = Some("https://agg.example/t.png");
    assert_eq!(
        aggregator::parse_post(&same, &config())
            .expect("maps")
            .attachments
            .len(),
        1,
        "the same location is not attached twice"
    );
}

#[test]
fn the_evidence_link_is_the_embedded_one_or_the_link_field_never_the_permalink() {
    let mut linked = view(&[], None);
    linked.post.link = Some("https://news.example/b");
    let post = aggregator::parse_post(&linked, &config()).expect("maps");
    assert_eq!(post.evidence_url.as_deref(), Some("https://news.example/b"));
    assert_eq!(post.url.as_deref(), Some("https://agg.example/post/501"));

    let mut both = view(&[], None);
    both.post.link = Some("https://news.example/b");
    both.embed_url = Some("https://news.example/a");
    assert_eq!(
        aggregator::parse_post(&both, &config())
            .expect("maps")
            .evidence_url
            .as_deref(),
        Some("https://news.example/a"),
        "the embedded link wins"
    );
}

#[test]
fn the_community_falls_back_to_a_prefixed_tag() {
    let tags = ["!rust@example.com", "@bob@other.social"];
    let mut without_title = view(&tags, None);
    without_title.community_title = None;
    assert_eq!(
        aggregator::parse_post(&without_title, &config())
            .expect("maps")
            .community
            .as_deref(),
        Some("rust")
    );

    let mut no_prefix = config();
    no_prefix.aggregator.community_prefix = None;
    assert_eq!(
        aggregator::parse_post(&without_title, &no_prefix)
            .expect("maps")
            .community,
        None,
        "with no prefix declared, no tag is a community"
    );
}

#[test]
fn a_mention_shaped_tag_gets_a_link_only_when_a_template_is_declared() {
    let tags = ["@bob@other.social", "!rust@example.com", "@not-a-mention"];
    let post = aggregator::parse_post(&view(&tags, None), &config()).expect("maps");
    assert_eq!(
        post.tags
            .iter()
            .map(|tag| tag.url.clone())
            .collect::<Vec<_>>(),
        vec![Some("https://other.social/u/bob".to_owned()), None, None]
    );

    let mut bare = config();
    bare.aggregator.mention_url_template = None;
    let post = aggregator::parse_post(&view(&tags, None), &bare).expect("maps");
    assert!(post.tags.iter().all(|tag| tag.url.is_none()));
}

#[test]
fn the_lifecycle_rule_is_the_declared_thresholds_in_the_declared_order() {
    let classify = |counts: Counts| {
        aggregator::parse_post(&view(&[], Some(counts)), &config())
            .expect("maps")
            .epistemic
    };
    assert_eq!(classify(counts(1, 1, 0, 0)), Some(Epistemic::Hypothesis));
    assert_eq!(classify(counts(5, 4, 0, 0)), Some(Epistemic::Corroborated));
    assert_eq!(classify(counts(4, 2, 0, 0)), Some(Epistemic::Hypothesis));
    assert_eq!(classify(counts(3, 3, 0, 0)), Some(Epistemic::Corroborated));
    assert_eq!(classify(counts(0, 3, 3, 0)), Some(Epistemic::Contested));
    assert_eq!(classify(counts(2, 10, 1, 5)), Some(Epistemic::Contested));
    assert_eq!(classify(counts(3, 10, 1, 4)), Some(Epistemic::Hypothesis));
    assert_eq!(
        classify(counts(9, 9, 1, 0)),
        Some(Epistemic::Corroborated),
        "one downvote against nine upvotes and a score of nine is not contest enough"
    );
}

#[test]
fn different_thresholds_give_different_states_for_the_same_counts() {
    let mut strict = config();
    strict.aggregator.epistemic.thresholds = Some(EpistemicThresholds {
        contested_comments: 2,
        contested_score_ceiling: 10,
        corroborated_score: 50,
        corroborated_upvotes: 40,
    });
    let post = aggregator::parse_post(&view(&[], Some(counts(9, 9, 1, 3))), &strict).expect("maps");
    assert_eq!(
        post.epistemic,
        Some(Epistemic::Contested),
        "one downvote, three replies and a score of nine is contested at these thresholds"
    );
    assert_eq!(post.score, 9, "the counts are still recorded as stated");
}

#[test]
fn no_thresholds_means_no_state_and_the_counts_are_kept() {
    let mut bare = config();
    bare.aggregator.epistemic.thresholds = None;
    let post = aggregator::parse_post(&view(&[], Some(counts(9, 9, 0, 0))), &bare).expect("maps");
    assert_eq!(post.epistemic, None);
    assert_eq!(post.upvotes, 9);
}

#[test]
fn a_settled_claim_names_the_identifier_that_settled_it() {
    let mut marked = view(&[], None);
    marked.post.body = Some("<p>See urn:example:research:sec:case-0042 for the record.</p>");
    let post = aggregator::parse_post(&marked, &config()).expect("maps");
    assert_eq!(post.epistemic, Some(Epistemic::Crystallized));
    assert_eq!(
        post.graduated_ref.as_deref(),
        Some("urn:example:research:sec:case-0042"),
        "the trailing full stop is not part of the identifier"
    );

    let tags = ["Crystallized"];
    let by_tag = aggregator::parse_post(&view(&tags, None), &config()).expect("maps");
    assert_eq!(by_tag.epistemic, Some(Epistemic::Crystallized));
    assert_eq!(by_tag.graduated_ref, None);
}

#[test]
fn a_marker_only_counts_at_a_word_boundary_and_the_earliest_one_wins() {
    let mut inside = view(&[], None);
    inside.post.body = Some("<p>xurn:example:one</p>");
    assert_eq!(
        aggregator::parse_post(&inside, &config())
            .expect("maps")
            .epistemic,
        Some(Epistemic::Hypothesis),
        "a marker inside a longer word is not a marker"
    );

    let mut two = view(&[], None);
    two.post.body = Some("<p>urn:example:two and urn:example:one</p>");
    assert_eq!(
        aggregator::parse_post(&two, &config())
            .expect("maps")
            .graduated_ref
            .as_deref(),
        Some("urn:example:two")
    );
}

#[test]
fn a_view_with_no_id_or_no_usable_time_is_refused() {
    let mut missing_id = view(&[], None);
    missing_id.post.id = None;
    assert!(aggregator::parse_post(&missing_id, &config()).is_none());

    let mut missing_time = view(&[], None);
    missing_time.post.published = None;
    assert!(aggregator::parse_post(&missing_time, &config()).is_none());

    let mut bad_time = view(&[], None);
    bad_time.post.published = Some("soon");
    assert!(aggregator::parse_post(&bad_time, &config()).is_none());
}

#[test]
fn the_author_handle_is_the_last_path_segment_and_the_display_name_is_not_the_handle() {
    let mut author = view(&[], None);
    author.author = Some(feed_normalize::AggregatorAuthor {
        actor: Some("https://agg.example/u/carol/"),
        display_name: None,
        name: None,
        bot: true,
    });
    let post = aggregator::parse_post(&author, &config()).expect("maps");
    assert_eq!(post.author.handle, "carol");
    assert_eq!(post.author.display_name, "");
    assert!(post.is_agent);

    let mut missing = view(&[], None);
    missing.author = None;
    let post = aggregator::parse_post(&missing, &config()).expect("maps");
    assert_eq!(post.author.handle, "");
    assert!(!post.is_agent);
}

#[test]
fn an_updated_time_is_kept_and_a_bad_one_is_dropped_rather_than_fatal() {
    let mut updated = view(&[], None);
    updated.post.updated = Some("2026-09-30T00:00:00.000Z");
    assert_eq!(
        aggregator::parse_post(&updated, &config())
            .expect("maps")
            .updated_at
            .map(|value| value.to_rfc3339()),
        Some("2026-09-30T00:00:00+00:00".to_owned())
    );

    let mut bad = view(&[], None);
    bad.post.updated = Some("later");
    let post = aggregator::parse_post(&bad, &config()).expect("maps");
    assert_eq!(post.updated_at, None);
}

#[test]
fn a_page_keeps_its_order_and_drops_only_the_refused_rows() {
    let first = view(&[], None);
    let mut broken = view(&[], None);
    broken.post.id = None;
    let mut third = view(&[], None);
    third.post.id = Some("503");
    let page = [first, broken, third];
    let ids = aggregator::parse_posts(&page, &config())
        .iter()
        .map(|post| post.id.clone())
        .collect::<Vec<String>>();
    assert_eq!(ids, vec!["501", "503"]);
}
