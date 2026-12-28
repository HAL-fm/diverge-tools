//! The eleven broker tests, ported, and nothing else.
//!
//! The reference stitched together two stores with a broker. The parts that read a store - HTTP,
//! credentials, the state fetch - stay with the caller here, so each ported test asserts the same
//! behaviour one seam further in: a store's rows and events are handed in, the merge, the precedence,
//! the isolation and the cache are this crate's.
//!
//! Every test names the source test it came from and the functions it exercises.

mod support;

use std::collections::BTreeMap;

use hyperdex_search::{Broker, Corpus, Entry, Row, project_events, project_rows};
use support::{Counting, Failing, Fixed, boxed, event, profile, records_rows};

// --- projection: a row becomes an entry (broker L120 `load`, L39 `content`) ---------------

// ported: tests/test_broker.py::TestProjection::test_a_row_becomes_state_shaped_content
#[test]
fn a_row_becomes_an_entry() {
    let entries = project_rows(&records_rows()).expect("the rows project");
    let entry = entries.get("entry::spec::lease").expect("the lease row");
    assert_eq!(entry.question, "lease");
    assert!(entry.answer.starts_with("A lease bounds"));
    assert_eq!(entry.see, vec!["repo-a@abc:docs/spec.md".to_string()]);
    assert_eq!(
        entry.provenance.get("repo").map(String::as_str),
        Some("repo-a")
    );
}

// ported: tests/test_broker.py::TestProjection::test_dependencies_become_links_in_order
#[test]
fn dependencies_become_links_in_order() {
    let entries = project_rows(&records_rows()).expect("the rows project");
    assert_eq!(
        entries
            .get("entry::spec::lease")
            .expect("the lease row")
            .links,
        vec![
            "entry::story::sm-002".to_string(),
            "entry::spec::ward".to_string()
        ]
    );
}

// ported: tests/test_broker.py::TestProjection::test_malformed_json_fields_do_not_break_the_entry
#[test]
fn a_field_that_cannot_be_read_does_not_break_the_entry() {
    // The reference's `see` and `provenance` columns were JSON text, and `_json_list` /
    // `_json_dict` answered an empty value for text that did not parse (broker L182, L192).
    // Decoding is the caller's here; a value it could not read arrives as `Unreadable` and
    // contributes nothing, so the entry still exists.
    let rows = vec![
        Row::new("entry::x::y")
            .with_question("q")
            .with_answer("a")
            .with_unreadable_see()
            .with_unreadable_provenance()
            .with_dependencies(Vec::new()),
    ];
    let entries = project_rows(&rows).expect("the row projects");
    let entry = entries.get("entry::x::y").expect("the entry");
    assert!(entry.see.is_empty());
    assert!(entry.provenance.is_empty());
}

// --- precedence (broker L252, `merged.setdefault`) ---------------------------------------

// ported: tests/test_broker.py::TestPrecedence::test_the_authoritative_store_wins_a_duplicate_key
#[test]
fn the_authoritative_store_wins_a_duplicate_key() {
    let records = project_rows(&records_rows()).expect("the rows project");
    let state = project_events(
        &[event(
            Some("entry::spec::lease"),
            Some(Entry::new("lease", "stale copy from state")),
        )],
        profile().node_kind(),
    )
    .entries;
    let mut broker = Broker::new(vec![
        boxed(Fixed::new("records", records)),
        boxed(Fixed::new("state-store", state)),
    ]);
    let entries = broker.entries(0);
    assert!(
        entries
            .get("entry::spec::lease")
            .expect("the lease entry")
            .answer
            .starts_with("A lease bounds")
    );
}

// ported: tests/test_broker.py::TestPrecedence (a key only the second store holds), broker L252
#[test]
fn the_second_store_still_supplies_keys_the_first_does_not_hold() {
    let records = project_rows(&records_rows()).expect("the rows project");
    let state = project_events(
        &[event(
            Some("entry::system::infra"),
            Some(Entry::new("infra", "here")),
        )],
        profile().node_kind(),
    )
    .entries;
    let mut broker = Broker::new(vec![
        boxed(Fixed::new("records", records)),
        boxed(Fixed::new("state-store", state)),
    ]);
    assert!(broker.entries(0).contains_key("entry::system::infra"));
}

// --- failure isolation (broker L239, the guard around `provider.load()`) ------------------

// ported: tests/test_broker.py::TestFailureIsolation::test_a_failed_provider_does_not_deny_the_answer
#[test]
fn a_failed_provider_does_not_deny_the_answer() {
    let state = project_events(
        &[event(Some("entry::a::b"), Some(Entry::new("q", "a")))],
        profile().node_kind(),
    )
    .entries;
    let mut broker = Broker::new(vec![
        boxed(Failing { name: "records" }),
        boxed(Fixed::new("state-store", state)),
    ]);
    assert!(broker.entries(0).contains_key("entry::a::b"));
    let statuses: BTreeMap<String, _> = broker
        .status(0)
        .into_iter()
        .map(|status| (status.name.clone(), status))
        .collect();
    assert!(!statuses["records"].ok);
    assert!(statuses["records"].error.contains("503"));
}

// ported: tests/test_broker.py::TestFailureIsolation::test_status_line_names_the_failure
#[test]
fn the_status_line_names_the_failure() {
    let state = project_events(
        &[event(Some("entry::a::b"), Some(Entry::new("q", "a")))],
        profile().node_kind(),
    )
    .entries;
    let mut broker = Broker::new(vec![
        boxed(Failing { name: "records" }),
        boxed(Fixed::new("state-store", state)),
    ]);
    let line = broker.status_line(0);
    assert!(line.contains("records: FAILED"), "{line}");
    assert!(line.contains("state-store: 1 entries"), "{line}");
}

// --- the cache (broker L230, `refresh`) ---------------------------------------------------

// ported: tests/test_broker.py::TestCache::test_entries_are_cached_within_the_ttl
#[test]
fn entries_are_cached_within_the_ttl() {
    let provider = Counting::new("counting", Corpus::new());
    let counter = provider.counter();
    let mut broker = Broker::with_ttl(vec![boxed(provider)], 60_000);
    broker.entries(0);
    broker.entries(0);
    assert_eq!(counter.calls(), 1);
}

// ported: tests/test_broker.py::TestCache::test_refresh_force_rereads
#[test]
fn refresh_force_rereads() {
    let provider = Counting::new("counting", Corpus::new());
    let counter = provider.counter();
    let mut broker = Broker::with_ttl(vec![boxed(provider)], 60_000);
    broker.entries(0);
    broker.snapshot(0, true);
    assert_eq!(counter.calls(), 2);
}

// --- the state store (broker L76, `load`) -------------------------------------------------

// ported: tests/test_broker.py (the state store)::test_a_tombstone_is_not_an_entry, broker L76 L84
#[test]
fn a_tombstone_is_not_an_entry() {
    let projection = project_events(
        &[
            event(Some("entry::a::b"), Some(Entry::new("q", "a"))),
            event(Some("entry::gone::x"), None),
        ],
        profile().node_kind(),
    );
    assert_eq!(
        projection.entries.keys().cloned().collect::<Vec<String>>(),
        vec!["entry::a::b".to_string()]
    );
    assert_eq!(projection.skipped, 0);
}

// ported: tests/test_broker.py (the state store)::test_other_state_is_ignored, broker L79
#[test]
fn other_state_is_ignored() {
    let other = hyperdex_search::StateEvent::new(
        "diverge:room:name",
        Some(String::new()),
        Some(Entry::new("a name", "")),
    );
    let projection = project_events(&[other], profile().node_kind());
    assert!(projection.entries.is_empty());
    assert_eq!(projection.skipped, 0);
}
