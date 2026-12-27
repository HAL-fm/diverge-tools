//! A post turned into a hypothesis: the title rules, the defaults, and the evidence URL that used to
//! be listed twice.

mod support;

use hypothesis_canonize::{PostView, Profile, Status, calculate_confidence, post_to_hypothesis};

// ported: tests/test_research.py::test_post_to_hypothesis
#[test]
fn a_post_maps_to_a_hypothesis() {
    let hypothesis = post_to_hypothesis(&support::post(), &Profile::default());
    assert_eq!(hypothesis.id, "post-42");
    assert_eq!(
        hypothesis.title,
        "Zero-Knowledge Identity Verification Latency"
    );
    assert_eq!(hypothesis.community, "cryptography");
    assert_eq!(hypothesis.status, Status::Crystallized);
    assert_eq!(
        hypothesis.evidence_url.as_deref(),
        Some("https://eprint.iacr.org/2026/001")
    );
    assert_eq!(hypothesis.citations, ["https://eprint.iacr.org/2026/001"]);
    assert_eq!(
        hypothesis.confidence,
        calculate_confidence(22, 2),
        "the confidence is derived from the counts"
    );
    // 23 / 26 = 0.8846..., which rounds to 0.88.
    assert_eq!(hypothesis.confidence, 0.88);
    assert_eq!(hypothesis.tags, ["proofs", "folding"]);
    assert_eq!(hypothesis.author_display_name, "Senior Cryptographer");
}

// ported: tests/test_research.py::test_post_to_hypothesis_untitled_fallback
#[test]
fn an_untitled_post_takes_its_first_line_and_the_default_community() {
    let post = PostView {
        id: "post-43",
        title: None,
        author_handle: "agent-2",
        author_display_name: Some("Agent Two"),
        content: "First line is the title\nSecond line is body",
        ..PostView::default()
    };
    let hypothesis = post_to_hypothesis(&post, &Profile::default());
    assert_eq!(hypothesis.title, "First line is the title");
    assert_eq!(hypothesis.community, "general-research");
    assert_eq!(hypothesis.status, Status::Hypothesis);
    assert_eq!(hypothesis.author_display_name, "Agent Two");
    // A post that states no display name falls back to the handle, the same rule a comment uses.
    let nameless = PostView {
        author_display_name: None,
        ..post
    };
    assert_eq!(
        post_to_hypothesis(&nameless, &Profile::default()).author_display_name,
        "agent-2"
    );
}

#[test]
fn a_post_with_no_title_and_no_content_takes_the_stated_default() {
    let post = PostView {
        id: "post-44",
        author_handle: "agent-3",
        ..PostView::default()
    };
    let profile = Profile::default();
    let hypothesis = post_to_hypothesis(&post, &profile);
    assert_eq!(hypothesis.title, profile.untitled_title);
    assert_eq!(hypothesis.title, "Untitled Hypothesis");
    // An empty content line is still a first line, which is what the reference's `or` chose: the
    // default is only for a post with no content at all.
    let empty_first_line = PostView {
        id: "post-45",
        author_handle: "agent-3",
        content: "\nbody",
        ..PostView::default()
    };
    assert_eq!(post_to_hypothesis(&empty_first_line, &profile).title, "");
}

#[test]
fn an_evidence_url_the_content_already_cites_appears_once() {
    // Gotcha 7: the reference appended the evidence URL after the content's citations even when the
    // content had already cited it, so the document listed one string twice.
    let post = PostView {
        id: "post-46",
        title: Some("One source"),
        author_handle: "alice",
        content: "The measurement is in https://example.org/paper, and the build is at \
                  https://example.org/build.",
        evidence_url: Some("https://example.org/paper"),
        ..PostView::default()
    };
    let hypothesis = post_to_hypothesis(&post, &Profile::default());
    assert_eq!(
        hypothesis.citations,
        ["https://example.org/paper", "https://example.org/build"]
    );

    // An evidence URL that is not cited is appended, and the dedupe is on the exact string: a
    // trailing difference is a different citation.
    let uncited = PostView {
        evidence_url: Some("https://example.org/paper/"),
        ..post
    };
    let hypothesis = post_to_hypothesis(&uncited, &Profile::default());
    assert_eq!(
        hypothesis.citations,
        [
            "https://example.org/paper",
            "https://example.org/build",
            "https://example.org/paper/",
        ]
    );

    // An empty evidence URL is not a citation at all, which is what the reference's truthiness test
    // did.
    let empty = PostView {
        evidence_url: Some(""),
        ..post
    };
    assert_eq!(
        post_to_hypothesis(&empty, &Profile::default()).citations,
        ["https://example.org/paper", "https://example.org/build"]
    );
}

#[test]
fn a_negative_count_is_recorded_as_supplied_and_ignored_by_the_formula() {
    // Gotcha 5: the metrics report the value, the formula treats it as no vote.
    let post = PostView {
        upvotes: -4,
        downvotes: 0,
        ..support::post()
    };
    let hypothesis = post_to_hypothesis(&post, &Profile::default());
    assert_eq!(hypothesis.upvotes, -4);
    assert_eq!(hypothesis.confidence, calculate_confidence(0, 0));
    assert_eq!(hypothesis.confidence, 0.5);
}
