//! One argument in a deliberation, mapped from a flat view.

use hypothesis_canonize::{CommentView, Timestamp, parse_comment};

// ported: tests/test_research.py::test_parse_comment_success
#[test]
fn a_comment_maps_with_its_author_stance_and_citation() {
    let view = CommentView {
        id: Some("101"),
        post_id: Some("42"),
        parent_id: None,
        content: Some("Corroborated by benchmarks at https://perf.example.org/run1"),
        published_at: Some("2026-10-30T14:00:00Z"),
        author_name: Some("benchmark-agent"),
        author_display_name: Some("Benchmark Agent Alpha"),
        actor_id: Some("https://forum.example.org/u/benchmark-agent"),
        score: Some(5),
        upvotes: Some(5),
        downvotes: Some(0),
    };

    let comment = parse_comment(&view).expect("a comment with an id is a comment");
    assert_eq!(comment.id, "101");
    assert_eq!(comment.post_id, "42");
    assert_eq!(comment.parent_id, None);
    // The handle is the last segment of the actor identifier, not the account name beside it.
    assert_eq!(comment.author_handle, "benchmark-agent");
    assert_eq!(comment.author_display_name, "Benchmark Agent Alpha");
    assert_eq!(comment.score, 5);
    assert_eq!(comment.upvotes, 5);
    assert_eq!(comment.downvotes, 0);
    assert!(comment.is_corroborating);
    assert_eq!(comment.citations, ["https://perf.example.org/run1"]);
    assert_eq!(comment.created_at, Timestamp::parse("2026-10-30T14:00:00Z"));
    assert_eq!(
        comment.created_at.expect("a readable instant").to_iso8601(),
        "2026-10-30T14:00:00+00:00"
    );
}

// ported: tests/test_research.py::test_parse_comment_refutation
#[test]
fn a_comment_that_refutes_dissents_and_a_naive_instant_is_utc() {
    let view = CommentView {
        id: Some("102"),
        post_id: Some("42"),
        parent_id: Some("101"),
        content: Some("This hypothesis fails under high packet loss. I disagree with the claim."),
        published_at: Some("2026-10-30T15:00:00"),
        author_name: Some("skeptic-bot"),
        author_display_name: None,
        actor_id: None,
        score: Some(-2),
        upvotes: Some(1),
        downvotes: Some(3),
    };

    let comment = parse_comment(&view).expect("a comment with an id is a comment");
    assert_eq!(comment.id, "102");
    assert_eq!(comment.parent_id.as_deref(), Some("101"));
    // No actor identifier, so the account name is the handle, and the display name falls back to it.
    assert_eq!(comment.author_handle, "skeptic-bot");
    assert_eq!(comment.author_display_name, "skeptic-bot");
    assert_eq!(comment.score, -2);
    assert!(!comment.is_corroborating);
    // A naive timestamp is read as UTC rather than refused.
    assert_eq!(
        comment
            .created_at
            .expect("a naive instant is an instant")
            .to_iso8601(),
        "2026-10-30T15:00:00+00:00"
    );
}

// ported: tests/test_research.py::test_parse_comment_invalid
#[test]
fn a_comment_with_no_id_is_no_comment() {
    assert_eq!(parse_comment(&CommentView::default()), None);
    assert_eq!(
        parse_comment(&CommentView {
            post_id: Some("42"),
            content: Some("text without an id"),
            ..CommentView::default()
        }),
        None
    );

    // The reference substituted the current time for a timestamp it could not read, which made two
    // runs over one payload disagree. Gotcha 3 removes the clock: an unreadable instant is None, and
    // the rest of the comment still maps.
    let comment = parse_comment(&CommentView {
        id: Some("999"),
        post_id: Some("42"),
        content: Some("No timestamp"),
        published_at: Some("invalid-iso"),
        ..CommentView::default()
    })
    .expect("a comment with an id is a comment");
    assert_eq!(comment.created_at, None);
    assert_eq!(comment.author_handle, "anonymous");
    assert_eq!(comment.author_display_name, "anonymous");
    assert_eq!(comment.score, 0);
    assert_eq!(comment.upvotes, 0);
    assert_eq!(comment.downvotes, 0);
    assert!(
        comment.is_corroborating,
        "zero score and no marker corroborates"
    );
}

#[test]
fn a_missing_count_is_zero_and_a_negative_score_is_not_corroborating() {
    let view = CommentView {
        id: Some("7"),
        score: Some(-1),
        content: Some("A measured objection with no marker word."),
        ..CommentView::default()
    };
    let comment = parse_comment(&view).expect("a comment with an id is a comment");
    assert_eq!(comment.score, -1);
    assert!(!comment.is_corroborating, "a negative score dissents");
    assert_eq!((comment.upvotes, comment.downvotes), (0, 0));
}

#[test]
fn a_marker_is_matched_case_insensitively_against_the_untrimmed_text() {
    let view = CommentView {
        id: Some("8"),
        score: Some(10),
        content: Some("  A FLAW in the measurement, and the claim FAILS.  "),
        ..CommentView::default()
    };
    let comment = parse_comment(&view).expect("a comment with an id is a comment");
    assert!(
        !comment.is_corroborating,
        "a high score does not outvote a marker"
    );
    assert_eq!(
        comment.content,
        "A FLAW in the measurement, and the claim FAILS."
    );
}

#[test]
fn an_actor_identifier_that_is_only_a_slash_leaves_an_empty_handle() {
    // The reference stripped trailing slashes and took the last segment, which for a bare slash is
    // the empty string; the shape is kept rather than repaired, because a handle is data.
    let comment = parse_comment(&CommentView {
        id: Some("9"),
        actor_id: Some("/"),
        author_name: Some("named"),
        ..CommentView::default()
    })
    .expect("a comment with an id is a comment");
    assert_eq!(comment.author_handle, "");
    assert_eq!(comment.author_display_name, "");
}
