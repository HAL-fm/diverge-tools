//! The same inputs give the same ranking, walk and rendering, whatever order they arrived in.
//!
//! The corpus is ordered by key, the ranking is the total order `(score, key)`, and the walk is
//! breadth-first with roots in rank order and links in declared order. Nothing here uses a rendered
//! string as an identity or as a tie-break: two entries whose text and links are identical are
//! still two entries, ordered by key.

mod support;

use hyperdex_search::{Broker, Corpus, Entry, answer, rank, retrieve, search_reply, tokens};
use support::{Fixed, boxed, corpus, profile};

/// The corpus assembled from the keys in one order.
fn assembled(order: &[usize]) -> Corpus {
    let source = [
        (
            "entry::spec::lease",
            "lease",
            "A lease bounds one story in time.",
        ),
        ("entry::spec::claim", "claim", "A claim is signed evidence."),
        (
            "entry::story::sm-002",
            "Story SM-002",
            "The body covers leases.",
        ),
        (
            "entry::story::sm-003",
            "Story of many leases",
            "Kept short.",
        ),
    ];
    let mut corpus = Corpus::new();
    for index in order {
        if let Some((key, question, answer)) = source.get(*index) {
            corpus.insert((*key).to_string(), Entry::new(*question, *answer));
        }
    }
    corpus
}

#[test]
fn the_ranking_is_the_same_whatever_order_the_entries_arrived_in() {
    let profile = profile();
    let query = tokens("story leases", &profile);
    let forwards = rank(&assembled(&[0, 1, 2, 3]), &query, &profile);
    let backwards = rank(&assembled(&[3, 2, 1, 0]), &query, &profile);
    let shuffled = rank(&assembled(&[2, 0, 3, 1]), &query, &profile);
    assert_eq!(forwards, backwards);
    assert_eq!(forwards, shuffled);
    assert!(!forwards.is_empty());
}

#[test]
fn the_walk_is_the_same_whatever_order_the_entries_arrived_in() {
    let profile = profile();
    let forwards = retrieve(&corpus(), "story", 3, 6, &profile);
    let mut reversed = Corpus::new();
    for (key, entry) in corpus().into_iter().rev() {
        reversed.insert(key, entry);
    }
    let backwards = retrieve(&reversed, "story", 3, 6, &profile);
    assert_eq!(
        forwards
            .iter()
            .map(|row| (row.key.clone(), row.level))
            .collect::<Vec<(String, i32)>>(),
        backwards
            .iter()
            .map(|row| (row.key.clone(), row.level))
            .collect::<Vec<(String, i32)>>()
    );
}

#[test]
fn the_rendered_views_are_the_same_on_every_call() {
    let profile = profile();
    let first = search_reply(&corpus(), "story", 2, &profile);
    let second = search_reply(&corpus(), "story", 2, &profile);
    assert_eq!(first, second);
    let answer_first = answer("!find index", &corpus(), &profile);
    let answer_second = answer("!find index", &corpus(), &profile);
    assert_eq!(answer_first, answer_second);
}

#[test]
fn two_identical_entries_are_ordered_by_key_and_not_by_anything_rendered() {
    let profile = profile();
    let mut corpus = Corpus::new();
    for key in ["entry::spec::b", "entry::spec::a", "entry::spec::c"] {
        corpus.insert(key.to_string(), Entry::new("same question", "same answer"));
    }
    let ranked = rank(&corpus, &tokens("same", &profile), &profile);
    assert_eq!(
        ranked
            .iter()
            .map(|(score, key)| (*score, key.as_str()))
            .collect::<Vec<(u32, &str)>>(),
        vec![
            (4, "entry::spec::c"),
            (4, "entry::spec::b"),
            (4, "entry::spec::a")
        ]
    );
}

#[test]
fn the_merge_does_not_depend_on_the_order_of_disjoint_stores() {
    let mut records = Corpus::new();
    records.insert("entry::spec::lease".to_string(), Entry::new("lease", "a"));
    let mut state = Corpus::new();
    state.insert("entry::story::sm-002".to_string(), Entry::new("story", "b"));

    let mut forwards = Broker::new(vec![
        boxed(Fixed::new("records", records.clone())),
        boxed(Fixed::new("state-store", state.clone())),
    ]);
    let mut backwards = Broker::new(vec![
        boxed(Fixed::new("state-store", state)),
        boxed(Fixed::new("records", records)),
    ]);
    assert_eq!(forwards.entries(0), backwards.entries(0));
    assert_eq!(
        forwards.status_line(0),
        "records: 1 entries, 0ms | state-store: 1 entries, 0ms"
    );
    assert_eq!(
        backwards.status_line(0),
        "state-store: 1 entries, 0ms | records: 1 entries, 0ms"
    );
}

#[test]
fn a_link_is_followed_in_declared_order() {
    let profile = profile();
    let mut corpus = Corpus::new();
    corpus.insert(
        "entry::spec::root".to_string(),
        Entry::new("root", "a root").with_links(vec![
            "entry::spec::z".to_string(),
            "entry::spec::a".to_string(),
        ]),
    );
    corpus.insert("entry::spec::a".to_string(), Entry::new("a", "a"));
    corpus.insert("entry::spec::z".to_string(), Entry::new("z", "z"));
    let rows = retrieve(&corpus, "root", 2, 6, &profile);
    assert_eq!(
        rows.iter()
            .map(|row| (row.key.as_str(), row.level))
            .collect::<Vec<(&str, i32)>>(),
        vec![
            ("entry::spec::root", 1),
            ("entry::spec::z", 2),
            ("entry::spec::a", 2)
        ]
    );
}
