//! The merge: same posts in any order, one order out.
//!
//! The determinism claim is two claims, and both are tested directly: the output does not depend on
//! the order the posts arrive in, and the tie-break is a rule rather than an accident.

use naming_profile::Profile;
use post_model::{Contract, Error, Post, PostKind, Rules, merge_posts};

fn rules() -> Rules {
    Rules::new(
        Profile::default_profile_for_estate("example").expect("an estate name"),
        Contract::default(),
    )
    .expect("the default profile declares subject")
}

fn post(rules: &Rules, source: &str, id: &str, body: &str, posted_at: &str) -> Post {
    Post::new(rules, source, id, PostKind::Note, body, posted_at).expect("a well-formed post")
}

fn keys(posts: &[Post]) -> Vec<String> {
    posts.iter().map(Post::dedupe_key).collect()
}

fn ordered<I>(posts: I) -> Vec<String>
where
    I: IntoIterator<Item = Post>,
{
    merge_posts(posts)
        .expect("a merge of distinct keys")
        .iter()
        .map(Post::dedupe_key)
        .collect()
}

#[test]
fn the_merge_is_newest_first() {
    let rules = rules();
    let merged = merge_posts(vec![
        post(
            &rules,
            "forum.example",
            "old",
            "first",
            "2026-12-01T10:00:00Z",
        ),
        post(
            &rules,
            "forum.example",
            "new",
            "third",
            "2027-01-15T10:00:00Z",
        ),
        post(
            &rules,
            "chat.example",
            "middle",
            "second",
            "2026-12-26T10:00:00Z",
        ),
    ])
    .expect("a merge");
    assert_eq!(
        keys(&merged),
        vec![
            "forum.example:new",
            "chat.example:middle",
            "forum.example:old"
        ]
    );
}

// The property the story asks for, rather than one arrangement of it.
#[test]
fn the_order_posts_arrive_in_does_not_change_the_merge() {
    let rules = rules();
    let posts = vec![
        post(&rules, "forum.example", "a", "a", "2026-12-01T10:00:00Z"),
        post(&rules, "chat.example", "b", "b", "2026-12-26T10:00:00Z"),
        post(&rules, "feed.example", "c", "c", "2027-01-15T10:00:00Z"),
        post(&rules, "forum.example", "d", "d", "2026-12-26T10:00:00Z"),
        post(&rules, "chat.example", "e", "e", "2025-01-01T00:00:00Z"),
        post(
            &rules,
            "feed.example",
            "f",
            "f",
            "2026-12-26T12:00:00+02:00",
        ),
    ];

    let forward = ordered(posts.clone());
    let backward = ordered(posts.iter().cloned().rev().collect::<Vec<_>>());
    let rotated = ordered(
        posts
            .iter()
            .cycle()
            .skip(3)
            .take(posts.len())
            .cloned()
            .collect::<Vec<_>>(),
    );
    // One order built by hand: every second post first, then the rest.
    let interleaved = ordered(
        posts
            .iter()
            .step_by(2)
            .chain(posts.iter().skip(1).step_by(2))
            .cloned()
            .collect::<Vec<_>>(),
    );

    assert_eq!(forward, backward);
    assert_eq!(forward, rotated);
    assert_eq!(forward, interleaved);
    assert_eq!(
        forward,
        vec![
            "feed.example:c",
            "chat.example:b",
            "feed.example:f",
            "forum.example:d",
            "forum.example:a",
            "chat.example:e",
        ],
        "newest first, and equal instants ordered by key"
    );
}

#[test]
fn equal_instants_are_ordered_by_key() {
    let rules = rules();
    // `feed.example:f` above is 12:00+02:00, which is 10:00Z and so ties with the others; the key
    // breaks the tie. Here the same rule is shown with nothing else in the merge.
    let merged = merge_posts(vec![
        post(&rules, "forum.example", "a", "a", "2026-12-26T10:00:00Z"),
        post(
            &rules,
            "chat.example",
            "z",
            "z",
            "2026-12-26T12:00:00+02:00",
        ),
    ])
    .expect("a merge");
    assert_eq!(
        keys(&merged),
        vec!["chat.example:z", "forum.example:a"],
        "ascending key order, whatever offset each instant was written with"
    );
}

#[test]
fn one_post_seen_twice_is_one_post() {
    let rules = rules();
    let one = post(&rules, "forum.example", "a", "a", "2026-12-26T10:00:00Z");
    let merged = merge_posts(vec![
        one.clone(),
        post(&rules, "chat.example", "b", "b", "2026-12-27T10:00:00Z"),
        one.clone(),
        one,
    ])
    .expect("identical copies collapse");
    assert_eq!(merged.len(), 2);
    assert_eq!(keys(&merged), vec!["chat.example:b", "forum.example:a"]);
}

// Two bodies under one key is a conflict, not a choice: a merge that picked one would answer
// differently depending on which arrived last.
#[test]
fn two_different_posts_under_one_key_are_refused() {
    let rules = rules();
    let first = post(
        &rules,
        "forum.example",
        "a",
        "as written",
        "2026-12-26T10:00:00Z",
    );
    let second = post(
        &rules,
        "forum.example",
        "a",
        "as edited",
        "2026-12-26T10:00:00Z",
    );
    assert_eq!(first.dedupe_key(), second.dedupe_key());
    let error = merge_posts(vec![first.clone(), second.clone()]).expect_err("a refusal");
    assert_eq!(error, Error::ConflictingPost("forum.example:a".to_owned()));
    assert_eq!(error.code(), "conflicting_post");
    // The refusal does not depend on which copy arrived first, and with two conflicts it names the
    // same one of them either way.
    let third = post(
        &rules,
        "chat.example",
        "b",
        "as edited",
        "2026-12-26T10:00:00Z",
    );
    let same_key = post(
        &rules,
        "chat.example",
        "b",
        "as written",
        "2026-12-26T10:00:00Z",
    );
    for order in [
        vec![
            first.clone(),
            second.clone(),
            third.clone(),
            same_key.clone(),
        ],
        vec![same_key, third, second, first],
    ] {
        assert_eq!(
            merge_posts(order).expect_err("a refusal"),
            Error::ConflictingPost("chat.example:b".to_owned())
        );
    }
}

#[test]
fn a_merge_refuses_an_instant_it_cannot_order() {
    let rules = rules();
    let mut broken = post(&rules, "forum.example", "a", "a", "2026-12-26T10:00:00Z");
    broken.posted_at = "yesterday".to_owned();
    let error = merge_posts(vec![
        broken,
        post(&rules, "chat.example", "b", "b", "2026-12-27T10:00:00Z"),
    ])
    .expect_err("a refusal");
    assert_eq!(error.code(), "invalid_timestamp");
}

#[test]
fn an_empty_merge_is_an_empty_order() {
    let merged = merge_posts(Vec::new()).expect("an empty merge");
    assert!(merged.is_empty());
}
