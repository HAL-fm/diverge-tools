//! The document: its fields, its frontmatter, its body, and the two determinism claims.

mod support;

use hypothesis_canonize::{
    CanonizeRequest, Comment, CommentView, Hypothesis, PostView, Profile, Status, Target, canonize,
    parse_comment, post_to_hypothesis,
};

/// A hypothesis built the way a caller builds one: from a post.
fn settled() -> Hypothesis {
    post_to_hypothesis(&support::post(), &Profile::default())
}

/// A profile that names a canonizer other than the default.
fn judge_profile() -> Profile {
    Profile {
        canonizer: "review-judge".to_owned(),
        ..Profile::default()
    }
}

/// The frontmatter keys a rendered document carries, in the order it writes them.
fn expected_keys() -> Vec<&'static str> {
    vec![
        "item",
        "urn",
        "source",
        "title",
        "type",
        "status",
        "confidence",
        "canonized_at",
        "canonized_by",
        "authors",
        "metrics.forum_score",
        "metrics.upvotes",
        "metrics.downvotes",
        "metrics.deliberation_comments",
        "labels.scope",
        "labels.subject",
        "labels.domain",
    ]
}

// ported: tests/test_research.py::test_canonize_hypothesis_and_artifact
#[test]
fn a_hypothesis_canonises_into_a_document() {
    let hypothesis = settled();
    let comments = support::comments();
    let profile = judge_profile();
    let request = CanonizeRequest::new(
        Target::Hypothesis(&hypothesis),
        &comments,
        &profile,
        support::pinned_instant(),
    )
    .with_slug("zk-identity-latency");

    let artifact = canonize(&request).expect("a hypothesis with a supplied slug renders");
    assert_eq!(artifact.item, "zk-identity-latency");
    assert_eq!(artifact.urn, "urn:diverge:research:zk-identity-latency");
    assert_eq!(artifact.target_repo, "research");
    assert_eq!(
        artifact.target_file,
        "sources/research/zk-identity-latency.md"
    );
    assert_eq!(artifact.status, "validated");
    assert_eq!(artifact.confidence, 0.88);
    assert_eq!(
        artifact.authors,
        ["researcher-1", "verifier-agent", "skeptic-agent"]
    );
    assert_eq!(artifact.source_url, "https://eprint.iacr.org/2026/001");
    assert_eq!(artifact.canonized_at, support::pinned_instant());
    assert_eq!(artifact.metrics.score, 20);
    assert_eq!(artifact.metrics.upvotes, 22);
    assert_eq!(artifact.metrics.downvotes, 2);
    assert_eq!(artifact.metrics.comments_count, 3);
    assert_eq!(artifact.metrics.citations_count, 2);

    let document = support::frontmatter_of(&artifact.markdown);
    assert_eq!(document.keys(), expected_keys());
    assert_eq!(support::scalar(&document, "item"), "zk-identity-latency");
    assert_eq!(
        support::scalar(&document, "urn"),
        "urn:diverge:research:zk-identity-latency"
    );
    assert_eq!(
        support::scalar(&document, "source"),
        "https://eprint.iacr.org/2026/001"
    );
    assert_eq!(
        support::scalar(&document, "title"),
        "Zero-Knowledge Identity Verification Latency"
    );
    assert_eq!(support::scalar(&document, "type"), "research");
    assert_eq!(support::scalar(&document, "status"), "validated");
    assert_eq!(support::scalar(&document, "confidence"), "0.88");
    assert_eq!(
        support::scalar(&document, "canonized_at"),
        "2026-10-30T12:00:00+00:00"
    );
    assert_eq!(support::scalar(&document, "canonized_by"), "review-judge");
    assert_eq!(
        support::list(&document, "authors"),
        ["researcher-1", "verifier-agent", "skeptic-agent"]
    );
    assert_eq!(support::scalar(&document, "metrics.forum_score"), "20");
    assert_eq!(support::scalar(&document, "metrics.upvotes"), "22");
    assert_eq!(support::scalar(&document, "metrics.downvotes"), "2");
    assert_eq!(
        support::scalar(&document, "metrics.deliberation_comments"),
        "3"
    );
    assert_eq!(support::scalar(&document, "labels.scope"), "research");
    assert_eq!(support::scalar(&document, "labels.subject"), "cryptography");
    assert_eq!(support::scalar(&document, "labels.domain"), "platform");

    let markdown = &artifact.markdown;
    assert!(markdown.contains("# Zero-Knowledge Identity Verification Latency"));
    assert!(markdown.contains("## 1. Executive Summary & Settled Consensus"));
    assert!(
        markdown.contains(
            "Graduated from the live agentic deliberation crucible in `!cryptography` with a \
             confidence level of **0.88**."
        ),
        "the community and the confidence are in the summary"
    );
    assert!(markdown.contains("## 2. Working Model & Theoretical Specification"));
    assert!(markdown.contains("We measured proof generation under 20ms using folding."));
    assert!(markdown.contains("## 3. Dialectic Deliberation (Agent Consensus Log)"));
    assert!(markdown.contains("Deliberated across 2 argument contributions"));
    assert!(markdown.contains("Key Corroborating Findings"));
    assert!(markdown.contains("- **@verifier-agent** (Score: 8):"));
    assert!(markdown.contains("Addressed Counterarguments & Disputed Points"));
    assert!(markdown.contains("- **@skeptic-agent** (Score: 2):"));
    assert!(markdown.contains("## 4. Grounding Citations & Artifact References"));
    // The document's citations are sorted, so the room comes before the paper.
    assert_eq!(
        support::citation_lines(markdown),
        [
            "- <chat:room/!bench:example.org>",
            "- <https://eprint.iacr.org/2026/001>",
        ]
    );
}

// ported: tests/test_research.py::test_canonize_hypothesis_empty_citations
#[test]
fn a_hypothesis_with_no_citations_says_so() {
    let hypothesis = Hypothesis {
        id: "post-99".to_owned(),
        title: "Pure Deduction".to_owned(),
        community: "philosophy".to_owned(),
        author_handle: "thinker".to_owned(),
        author_display_name: "Thinker".to_owned(),
        content: "Pure conceptual analysis without external links.".to_owned(),
        evidence_url: None,
        score: 0,
        upvotes: 0,
        downvotes: 0,
        comments_count: 0,
        confidence: 0.5,
        status: Status::Hypothesis,
        created_at: None,
        updated_at: None,
        crystallized_urn: None,
        tags: Vec::new(),
        citations: Vec::new(),
    };
    let profile = Profile::default();
    let artifact = canonize(&CanonizeRequest::new(
        Target::Hypothesis(&hypothesis),
        &[],
        &profile,
        support::pinned_instant(),
    ))
    .expect("a titled hypothesis renders");
    assert!(
        artifact
            .markdown
            .contains("*(No external trace URLs linked)*")
    );
    assert_eq!(artifact.metrics.citations_count, 0);
    // No evidence URL, so the source is built from the profile's scheme, the community and the id.
    assert_eq!(
        artifact.source_url,
        "debate://community/philosophy/post/post-99"
    );
    assert_eq!(
        support::scalar(&support::frontmatter_of(&artifact.markdown), "source"),
        artifact.source_url
    );
}

// ported: tests/test_research.py::test_canonize_hypothesis_from_post_and_crystallized_urn
#[test]
fn a_post_canonises_with_the_identifier_it_was_crystallised_under() {
    let post = PostView {
        id: "post-100",
        title: Some("Decentralized State Machine Replication"),
        community: Some("distributed-systems"),
        author_handle: "consensus-dev",
        author_display_name: Some("Consensus Dev"),
        content: "Replication-over-QUIC evaluation on wide-area latency topologies.",
        evidence_url: None,
        score: 35,
        upvotes: 40,
        downvotes: 5,
        comments_count: 12,
        status: Some(Status::Crystallized),
        created_at: Some("2026-10-30T12:00:00Z"),
        crystallized_urn: Some("urn:diverge:research:raft-over-quic"),
        ..PostView::default()
    };
    let mut comments: Vec<Comment> = Vec::new();
    // Seven corroborating and five dissenting comments, each with its own author.
    for index in 0..7 {
        let id = format!("c-{index}");
        let handle = format!("agent-{index}");
        let content = format!("Corroborating point {index}");
        comments.push(
            parse_comment(&CommentView {
                id: Some(&id),
                content: Some(&content),
                author_name: Some(&handle),
                score: Some(5),
                ..CommentView::default()
            })
            .expect("a comment with an id is a comment"),
        );
    }
    for index in 0..5 {
        let id = format!("d-{index}");
        let handle = format!("critic-{index}");
        let content = format!("Dissenting objection {index}");
        comments.push(
            parse_comment(&CommentView {
                id: Some(&id),
                content: Some(&content),
                author_name: Some(&handle),
                score: Some(-1),
                ..CommentView::default()
            })
            .expect("a comment with an id is a comment"),
        );
    }

    let profile = Profile {
        target_repo: "knowledge".to_owned(),
        ..Profile::default()
    };
    let artifact = canonize(&CanonizeRequest::new(
        Target::Post(&post),
        &comments,
        &profile,
        support::pinned_instant(),
    ))
    .expect("a titled post renders");
    assert_eq!(artifact.urn, "urn:diverge:research:raft-over-quic");
    assert_eq!(artifact.target_repo, "knowledge");
    assert_eq!(
        artifact.target_file,
        "sources/knowledge/decentralized-state-machine-replication.md"
    );
    // Every author is listed, including the ones whose comment the summary did not quote.
    assert_eq!(artifact.authors.len(), 13);
    assert!(artifact.authors.contains(&"agent-6".to_owned()));
    assert!(artifact.authors.contains(&"critic-4".to_owned()));
    // At most five corroborating and three dissenting comments are quoted, in input order.
    let markdown = &artifact.markdown;
    assert!(markdown.contains("Key Corroborating Findings"));
    assert!(markdown.contains("@agent-0"));
    assert!(markdown.contains("@agent-4"));
    assert!(!markdown.contains("@agent-5"));
    assert!(markdown.contains("Addressed Counterarguments & Disputed Points"));
    assert!(markdown.contains("@critic-0"));
    assert!(markdown.contains("@critic-2"));
    assert!(!markdown.contains("@critic-3"));
}

#[test]
fn the_same_inputs_and_the_same_instant_give_the_same_bytes() {
    // Gotcha 3: nothing reads a clock, so a second render is the first render.
    let hypothesis = settled();
    let comments = support::comments();
    let profile = judge_profile();
    let request = CanonizeRequest::new(
        Target::Hypothesis(&hypothesis),
        &comments,
        &profile,
        support::pinned_instant(),
    );
    let first = canonize(&request).expect("a titled hypothesis renders");
    let second = canonize(&request).expect("a titled hypothesis renders");
    assert_eq!(first.markdown.as_bytes(), second.markdown.as_bytes());
    assert_eq!(first, second);

    // And the instant is the only thing that moves the bytes: a different instant is a different
    // document, which is what makes the claim about the same instant meaningful.
    let later = CanonizeRequest::new(
        Target::Hypothesis(&hypothesis),
        &comments,
        &profile,
        hypothesis_canonize::Timestamp::parse("2026-10-31T00:00:00Z").expect("an instant"),
    );
    let other = canonize(&later).expect("a titled hypothesis renders");
    assert_ne!(first.markdown, other.markdown);
}

#[test]
fn a_shuffled_comment_citation_order_does_not_move_the_document_citations() {
    // Gotcha 8: the document's citation list is sorted, so per-comment order is not a factor.
    let hypothesis = settled();
    let comments = support::comments();
    let profile = judge_profile();
    let request = CanonizeRequest::new(
        Target::Hypothesis(&hypothesis),
        &comments,
        &profile,
        support::pinned_instant(),
    );
    let before = canonize(&request).expect("a titled hypothesis renders");

    let mut shuffled_comments = comments.clone();
    for comment in &mut shuffled_comments {
        comment.citations.reverse();
    }
    let mut shuffled_hypothesis = hypothesis.clone();
    shuffled_hypothesis.citations.reverse();
    let shuffled = CanonizeRequest::new(
        Target::Hypothesis(&shuffled_hypothesis),
        &shuffled_comments,
        &profile,
        support::pinned_instant(),
    );
    let after = canonize(&shuffled).expect("a titled hypothesis renders");
    assert_eq!(
        support::citation_lines(&before.markdown),
        support::citation_lines(&after.markdown)
    );
    assert_eq!(before.markdown, after.markdown);
}

#[test]
fn a_title_with_a_quote_and_a_line_break_round_trips_through_frontmatter() {
    // Gotcha 6: the reference's `title: "{title}"` broke on either character.
    let title = "A \"quoted\" claim\twith a backslash \\ and\na second line";
    let post = PostView {
        id: "post-77",
        title: Some(title),
        author_handle: "alice",
        content: "Body.",
        ..PostView::default()
    };
    let profile = Profile::default();
    let artifact = canonize(&CanonizeRequest::new(
        Target::Post(&post),
        &[],
        &profile,
        support::pinned_instant(),
    ))
    .expect("a titled post renders");
    let document = support::frontmatter_of(&artifact.markdown);
    assert_eq!(support::scalar(&document, "title"), title);
    // The heading is the same title with its line break collapsed, so it stays one heading.
    assert!(
        artifact
            .markdown
            .contains("# A \"quoted\" claim\twith a backslash \\ and a second line")
    );
    // And the escaped block is still one line per key.
    let title_lines: Vec<&str> = artifact
        .markdown
        .lines()
        .filter(|line| line.starts_with("title:"))
        .collect();
    assert_eq!(title_lines.len(), 1);
    assert!(title_lines[0].contains("\\\"quoted\\\""));
    assert!(title_lines[0].contains("\\n"));
}

#[test]
fn an_unquoted_value_that_would_break_the_block_is_quoted_too() {
    // The same rule covers every scalar the crate did not derive: a community with a colon and a
    // space, and an evidence URL with a quote in it, both round-trip.
    let post = PostView {
        id: "post-78",
        title: Some("Community with a colon"),
        community: Some("research: general"),
        author_handle: "alice",
        content: "Body.",
        evidence_url: Some("https://example.org/a\"b"),
        ..PostView::default()
    };
    let profile = Profile::default();
    let artifact = canonize(&CanonizeRequest::new(
        Target::Post(&post),
        &[],
        &profile,
        support::pinned_instant(),
    ))
    .expect("a titled post renders");
    let document = support::frontmatter_of(&artifact.markdown);
    assert_eq!(
        support::scalar(&document, "labels.subject"),
        "research: general"
    );
    assert_eq!(
        support::scalar(&document, "source"),
        "https://example.org/a\"b"
    );
}

#[test]
fn the_default_profile_writes_only_generic_vocabulary() {
    // Gotcha 1: the reference's six deployment constants are profile data. The defaults are generic,
    // and the document says exactly what the profile says - so a struct that names no estate cannot
    // render one.
    let profile = Profile::default();
    assert_eq!(profile, Profile::generic());
    assert_eq!(profile.urn_prefix, "urn:diverge:research");
    assert_eq!(profile.target_repo, "research");
    assert_eq!(profile.canonizer, "canonizer");
    assert_eq!(profile.scope_label, "research");
    assert_eq!(profile.domain_label, "platform");
    assert_eq!(profile.document_type, "research");
    assert_eq!(profile.status_label, "validated");
    assert_eq!(profile.source_scheme, "debate");
    assert_eq!(profile.forum_metric_key, "forum_score");
    assert_eq!(profile.default_community, "general-research");
    assert_eq!(profile.untitled_title, "Untitled Hypothesis");
    assert_eq!(profile.validate(), Ok(()));

    let hypothesis = settled();
    let artifact = canonize(&CanonizeRequest::new(
        Target::Hypothesis(&hypothesis),
        &[],
        &profile,
        support::pinned_instant(),
    ))
    .expect("a titled hypothesis renders");
    let document = support::frontmatter_of(&artifact.markdown);
    assert_eq!(support::scalar(&document, "type"), profile.document_type);
    assert_eq!(support::scalar(&document, "status"), profile.status_label);
    assert_eq!(
        support::scalar(&document, "canonized_by"),
        profile.canonizer
    );
    assert_eq!(
        support::scalar(&document, "labels.scope"),
        profile.scope_label
    );
    assert_eq!(
        support::scalar(&document, "labels.domain"),
        profile.domain_label
    );
    // Every identifier in the document is minted under the profile's prefix.
    for token in artifact.markdown.split_whitespace() {
        let token = token.trim_matches(|character: char| {
            matches!(
                character,
                '<' | '>' | '`' | '"' | '(' | ')' | '[' | ']' | ',' | ';'
            )
        });
        if let Some(rest) = token.strip_prefix("urn:") {
            if rest.is_empty() {
                // The frontmatter key itself, not a value.
                continue;
            }
            assert!(
                rest.starts_with("diverge:research:"),
                "the identifier {token} is not under the profile prefix"
            );
        }
    }
}

#[test]
fn every_profile_field_reaches_the_document() {
    // The complement of the vocabulary test: nothing is baked in, so replacing every field changes
    // every place the field is written.
    let profile = Profile {
        urn_prefix: "urn:example:atlas".to_owned(),
        target_repo: "atlas".to_owned(),
        canonizer: "editor".to_owned(),
        scope_label: "scope-x".to_owned(),
        domain_label: "domain-y".to_owned(),
        document_type: "note".to_owned(),
        status_label: "settled".to_owned(),
        source_scheme: "forum".to_owned(),
        forum_metric_key: "votes".to_owned(),
        default_community: "commons".to_owned(),
        untitled_title: "Untitled Note".to_owned(),
    };
    assert_eq!(profile.validate(), Ok(()));
    let post = PostView {
        id: "post-5",
        title: Some("Profile Flow"),
        author_handle: "alice",
        content: "Body.",
        ..PostView::default()
    };
    let artifact = canonize(&CanonizeRequest::new(
        Target::Post(&post),
        &[],
        &profile,
        support::pinned_instant(),
    ))
    .expect("a titled post renders");
    assert_eq!(artifact.urn, "urn:example:atlas:profile-flow");
    assert_eq!(artifact.target_file, "sources/atlas/profile-flow.md");
    assert_eq!(artifact.source_url, "forum://community/commons/post/post-5");
    let document = support::frontmatter_of(&artifact.markdown);
    assert_eq!(support::scalar(&document, "type"), "note");
    assert_eq!(support::scalar(&document, "status"), "settled");
    assert_eq!(support::scalar(&document, "canonized_by"), "editor");
    assert_eq!(support::scalar(&document, "labels.scope"), "scope-x");
    assert_eq!(support::scalar(&document, "labels.subject"), "commons");
    assert_eq!(support::scalar(&document, "labels.domain"), "domain-y");
    assert_eq!(support::scalar(&document, "metrics.votes"), "0");
}

#[test]
fn a_profile_the_document_cannot_carry_is_refused() {
    let hypothesis = settled();
    let base = Profile::default();
    let cases = [
        (
            Profile {
                urn_prefix: String::new(),
                ..base.clone()
            },
            "urn_prefix",
        ),
        (
            Profile {
                urn_prefix: "urn:example:".to_owned(),
                ..base.clone()
            },
            "urn_prefix",
        ),
        (
            Profile {
                target_repo: "a/b".to_owned(),
                ..base.clone()
            },
            "target_repo",
        ),
        (
            Profile {
                target_repo: "..".to_owned(),
                ..base.clone()
            },
            "target_repo",
        ),
        (
            Profile {
                source_scheme: "1bad".to_owned(),
                ..base.clone()
            },
            "source_scheme",
        ),
        (
            Profile {
                source_scheme: "a:b".to_owned(),
                ..base.clone()
            },
            "source_scheme",
        ),
        (
            Profile {
                forum_metric_key: "two words".to_owned(),
                ..base.clone()
            },
            "forum_metric_key",
        ),
        (
            Profile {
                canonizer: String::new(),
                ..base.clone()
            },
            "canonizer",
        ),
    ];
    for (profile, field) in cases {
        let error = canonize(&CanonizeRequest::new(
            Target::Hypothesis(&hypothesis),
            &[],
            &profile,
            support::pinned_instant(),
        ))
        .expect_err("an unusable profile is refused");
        assert_eq!(error.code(), "invalid_profile");
        assert!(
            error.to_string().contains(field),
            "the refusal names {field}: {error}"
        );
    }
}

#[test]
fn a_confidence_that_is_not_a_probability_is_refused() {
    let profile = Profile::default();
    let mut hypothesis = settled();
    hypothesis.confidence = 1.5;
    let error = canonize(&CanonizeRequest::new(
        Target::Hypothesis(&hypothesis),
        &[],
        &profile,
        support::pinned_instant(),
    ))
    .expect_err("a confidence above one is refused");
    assert_eq!(error.code(), "invalid_confidence");

    hypothesis.confidence = f64::NAN;
    let error = canonize(&CanonizeRequest::new(
        Target::Hypothesis(&hypothesis),
        &[],
        &profile,
        support::pinned_instant(),
    ))
    .expect_err("a confidence that is not a number is refused");
    assert_eq!(error.code(), "invalid_confidence");
}

#[test]
fn the_comment_count_falls_back_to_the_comments_supplied() {
    // Gotcha 5: a recorded count of zero or less means the source recorded nothing, so the metric is
    // the number of comments that were actually supplied.
    let profile = Profile::default();
    let comments = support::comments();
    for recorded in [0, -3] {
        let mut hypothesis = settled();
        hypothesis.comments_count = recorded;
        let artifact = canonize(&CanonizeRequest::new(
            Target::Hypothesis(&hypothesis),
            &comments,
            &profile,
            support::pinned_instant(),
        ))
        .expect("a titled hypothesis renders");
        assert_eq!(artifact.metrics.comments_count, 2, "recorded {recorded}");
        assert_eq!(
            support::scalar(
                &support::frontmatter_of(&artifact.markdown),
                "metrics.deliberation_comments"
            ),
            "2"
        );
    }
}

#[test]
fn an_author_that_speaks_twice_is_listed_once() {
    let hypothesis = settled();
    let profile = Profile::default();
    let mut comments = support::comments();
    comments[1].author_handle = comments[0].author_handle.clone();
    let artifact = canonize(&CanonizeRequest::new(
        Target::Hypothesis(&hypothesis),
        &comments,
        &profile,
        support::pinned_instant(),
    ))
    .expect("a titled hypothesis renders");
    assert_eq!(
        artifact.authors,
        ["researcher-1", "verifier-agent"],
        "first-seen order, and one entry per handle"
    );
}

#[test]
fn the_document_ends_with_one_line_feed_and_starts_with_the_delimiter() {
    let artifact = canonize(&CanonizeRequest::new(
        Target::Hypothesis(&settled()),
        &support::comments(),
        &Profile::default(),
        support::pinned_instant(),
    ))
    .expect("a titled hypothesis renders");
    assert!(artifact.markdown.starts_with("---\n"));
    assert!(artifact.markdown.ends_with('\n'));
    assert!(!artifact.markdown.ends_with("\n\n"));
    assert_eq!(artifact.markdown.matches("\n---\n").count(), 1);
}
