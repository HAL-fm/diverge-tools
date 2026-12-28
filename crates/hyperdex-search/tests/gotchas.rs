//! The gotchas, each with the reference's measured answer recorded beside this crate's.
//!
//! Where the crate keeps a reference quirk the test says so; where it deviates the test says why
//! and pins the deviation, so a later reader can tell a decision from a drift. Each number matches
//! the list in the crate documentation.

mod support;

use hyperdex_search::{
    AnswerError, Broker, Corpus, Document, Entry, IngestSkip, Row, Shape, Snapshot, StateEvent,
    answer, ingest_document, opening_paragraph, project_events, project_rows, split_frontmatter,
};
use support::{Counting, Failing, Fixed, Wrong, boxed, corpus, event, profile};

fn one_entry() -> Corpus {
    let projection = project_events(
        &[event(Some("entry::a::b"), Some(Entry::new("q", "a")))],
        profile().node_kind(),
    );
    projection.entries
}

fn status_of(snapshot: &Snapshot, name: &str) -> hyperdex_search::Status {
    snapshot
        .statuses
        .iter()
        .find(|status| status.name == name)
        .cloned()
        .expect("the provider is reported")
}

// --- gotcha 1: a provider that answers with the wrong shape fails alone ---------------------

#[test]
fn gotcha_1_a_wrong_shape_does_not_deny_the_other_providers() {
    // The reference's guard covered only a raising `load`, so `None` raised
    // `TypeError: object of type 'NoneType' has no len()` and a list raised
    // `AttributeError: 'list' object has no attribute 'items'` *after* the guard, and either one
    // took the whole merge with it (measured). This test was shown red against an implementation
    // that aborted the merge the way the reference did.
    for (shape, named) in [
        (Shape::None, "none"),
        (Shape::Sequence, "a sequence"),
        (Shape::Scalar, "a scalar"),
    ] {
        let mut broker = Broker::new(vec![
            boxed(Wrong {
                name: "records",
                shape,
            }),
            boxed(Fixed::new("state-store", one_entry())),
        ]);
        let snapshot = broker.snapshot(0, false);
        assert!(
            snapshot.entries.contains_key("entry::a::b"),
            "the healthy store still answers"
        );
        let status = status_of(&snapshot, "records");
        assert!(!status.ok);
        assert!(
            status.error.contains("wrong_shape") && status.error.contains(named),
            "the status names the shape: {}",
            status.error
        );
        assert_eq!(status_of(&snapshot, "state-store").entries, 1);
    }
}

// --- gotcha 2: a malformed state event is skipped and counted -------------------------------

#[test]
fn gotcha_2_a_node_event_without_an_address_is_counted_not_fatal() {
    // The reference raised `KeyError: 'state_key'` out of the provider and lost the good entry
    // beside it (measured).
    let projection = project_events(
        &[
            event(Some("entry::a::b"), Some(Entry::new("q", "a"))),
            event(None, Some(Entry::new("q2", "a2"))),
        ],
        profile().node_kind(),
    );
    assert_eq!(
        projection.entries.keys().cloned().collect::<Vec<String>>(),
        vec!["entry::a::b".to_string()]
    );
    assert_eq!(projection.skipped, 1);
}

// --- gotcha 3: a dependency field that is not a list fails its provider ---------------------

#[test]
fn gotcha_3_a_dependency_value_that_is_not_a_list_never_becomes_letters() {
    // The reference did `[str(t) for t in targets]` over whatever it found, so `notalist` became
    // nine links of one character (measured). A store whose edges are that wrong is reported
    // failed, and the other stores still answer.
    let rows = vec![
        Row::new("entry::spec::x")
            .with_question("q")
            .with_answer("a")
            .with_unreadable_dependencies(),
    ];
    let error = project_rows(&rows).expect_err("the row is refused");
    assert_eq!(error.code(), "dependencies_not_a_list");
    assert!(error.detail().contains("not a list"), "{error}");

    // A row whose dependencies read correctly keeps whole keys, never their letters.
    let good =
        vec![Row::new("entry::spec::x").with_dependencies(vec!["entry::spec::dep".to_string()])];
    let entries = project_rows(&good).expect("the row projects");
    let links = entries
        .get("entry::spec::x")
        .expect("the entry")
        .links
        .clone();
    assert_eq!(links, vec!["entry::spec::dep".to_string()]);
}

// --- gotcha 4: a cached entry cannot be edited by a caller ----------------------------------

#[test]
fn gotcha_4_a_returned_entry_is_a_copy() {
    let mut broker = Broker::new(vec![boxed(Fixed::new("state-store", one_entry()))]);
    let mut entries = broker.entries(0);
    if let Some(entry) = entries.get_mut("entry::a::b") {
        entry.answer = "tampered".to_string();
    }
    let again = broker.get(0, "entry::a::b").expect("the entry is cached");
    assert_eq!(again.answer, "a", "the cache kept its own body");
    assert!(broker.entries(0).contains_key("entry::a::b"));
}

// --- gotcha 5: a legacy reference without a key is skipped, not fatal -----------------------

#[test]
fn gotcha_5_a_legacy_reference_without_a_key_is_counted() {
    // The reference raised `KeyError: 'key'` in `fields` for a nested `entries` item with no key
    // (measured).
    let entry = Entry::new("q", "a")
        .with_links(vec!["entry::spec::dep".to_string()])
        .with_legacy_refs([Some("entry::spec::good"), None, Some("entry::spec::also")]);
    assert_eq!(
        entry.links,
        vec![
            "entry::spec::dep".to_string(),
            "entry::spec::good".to_string(),
            "entry::spec::also".to_string()
        ]
    );
    assert_eq!(entry.skipped_refs, 1);
}

#[test]
fn gotcha_5_an_entry_with_no_reference_is_unchanged() {
    let entry = Entry::new("q", "a").with_legacy_refs([]);
    assert!(entry.links.is_empty());
    assert_eq!(entry.skipped_refs, 0);
}

// --- gotcha 6: an empty scope keeps the whole command ---------------------------------------

#[test]
fn gotcha_6_an_empty_scope_searches_for_the_scope_word() {
    // Measured: `story:` drops its empty remainder and searches for `story`, so the highest story
    // key wins. Kept, because it is useful and harmless.
    let reply = answer("!find story:", &corpus(), &profile()).expect("the prefix is there");
    assert_eq!(reply.key.as_deref(), Some("entry::story::sm-003"));
}

// --- gotcha 7: a body without the prefix is refused -----------------------------------------

#[test]
fn gotcha_7_a_body_without_the_prefix_is_refused() {
    // Measured: the reference sliced the prefix length off whatever it was given, so `lease`
    // searched for `se` and answered nothing - it did not raise.
    assert_eq!(
        answer("lease", &corpus(), &profile()),
        Err(AnswerError::MissingPrefix)
    );
    assert_eq!(
        answer("finds lease", &corpus(), &profile()),
        Err(AnswerError::MissingPrefix)
    );
}

#[test]
fn gotcha_7_the_prefix_is_matched_case_insensitively_and_the_rest_is_kept() {
    let reply = answer("!FIND lease", &corpus(), &profile()).expect("the prefix is there");
    assert_eq!(reply.key.as_deref(), Some("entry::spec::lease"));
}

// --- gotcha 8: an empty frontmatter block is not a block ------------------------------------

#[test]
fn gotcha_8_an_empty_block_is_left_in_the_body() {
    // Measured: the closing delimiter must be preceded by a newline inside the block, so `---`
    // immediately followed by `---` is not a block.
    let (meta, body) = split_frontmatter("---\n---\nBody");
    assert!(meta.is_empty());
    assert_eq!(body, "---\n---\nBody");
}

// --- gotcha 9: the fallback paragraph must be prose too -------------------------------------

#[test]
fn gotcha_9_a_badge_url_is_not_an_answer() {
    // Measured: the reference's fallback ignored the prose thresholds and answered the surviving
    // link text, so a badge became the answer and only the 20 character minimum could stop it.
    assert_eq!(opening_paragraph("[badge](https://x/y.png)\n"), "");
    assert_eq!(opening_paragraph("A twenty-four char line!!!\n"), "");
    let document = Document::new("docs/x.md", "[badge](https://x/y.png)\n");
    assert_eq!(
        ingest_document(&document, &profile()),
        Err(IngestSkip::NoProse)
    );
}

// --- gotcha 10: an underscore inside a word survives cleaning -------------------------------

#[test]
fn gotcha_10_a_word_with_an_underscore_keeps_it() {
    // Measured: the reference removed the underscore with the emphasis, so `snake_case_name`
    // became `snakecasename` while `tokens` kept it.
    let paragraph = opening_paragraph("A paragraph that quotes snake_case_name in a sentence.\n");
    assert!(paragraph.contains("snake_case_name"), "{paragraph}");
}

#[test]
fn gotcha_10_emphasis_is_still_removed() {
    let paragraph =
        opening_paragraph("A paragraph with **bold**, _italic_ and `code` in one sentence.\n");
    assert_eq!(
        paragraph,
        "A paragraph with bold, italic and code in one sentence."
    );
}

#[test]
fn gotcha_10_a_query_for_the_visible_word_matches_the_entry() {
    let profile = profile();
    let mut corpus = Corpus::new();
    let body = "The field snake_case_name is the one to set in the configuration file.\n";
    corpus.insert(
        "entry::spec::naming".to_string(),
        Entry::new("naming", opening_paragraph(body)),
    );
    let reply = answer("!find snake_case_name", &corpus, &profile).expect("the prefix is there");
    assert_eq!(reply.key.as_deref(), Some("entry::spec::naming"));
}

// --- gotcha 11: a total failure keeps the last good corpus and marks it stale ---------------

#[test]
fn gotcha_11_a_total_failure_returns_the_last_good_corpus_marked_stale() {
    // Measured: the reference cached the empty merge for the whole TTL, so one bad instant denied
    // every answer for a minute.
    let provider = Counting::new("counting", one_entry());
    let counter = provider.counter();
    let mut broker = Broker::with_ttl(vec![boxed(provider)], 60_000);
    assert_eq!(broker.entries(0).len(), 1);

    counter.fail();
    let snapshot = broker.snapshot(61_000, false);
    assert!(snapshot.stale, "the corpus is marked stale");
    assert_eq!(snapshot.entries.len(), 1, "the last good corpus answers");
    assert!(!snapshot.statuses[0].ok);
    assert!(broker.status_line(61_000).contains("stale"));
}

#[test]
fn gotcha_11_a_stale_answer_is_not_cached_so_the_next_call_asks_again() {
    let provider = Counting::new("counting", one_entry());
    let counter = provider.counter();
    let mut broker = Broker::with_ttl(vec![boxed(provider)], 60_000);
    broker.entries(0);
    counter.fail();
    broker.entries(61_000);
    let after_failure = counter.calls();

    counter.heal();
    let recovered = broker.entries(61_001);
    assert_eq!(recovered.len(), 1, "the store answers again at once");
    assert!(counter.calls() > after_failure);
    assert!(!broker.snapshot(61_001, false).stale);
}

#[test]
fn gotcha_11_a_total_failure_with_no_earlier_corpus_caches_nothing() {
    let mut broker = Broker::new(vec![boxed(Failing { name: "records" })]);
    let snapshot = broker.snapshot(0, false);
    assert!(!snapshot.stale);
    assert!(snapshot.entries.is_empty());
}

// --- the cache edge the reference also had --------------------------------------------------

#[test]
fn a_clock_that_went_backwards_reads_as_fresh() {
    // The reference compared `time.time() - loaded_at < ttl`, which is true for a negative age.
    let provider = Counting::new("counting", one_entry());
    let counter = provider.counter();
    let mut broker = Broker::with_ttl(vec![boxed(provider)], 60_000);
    broker.entries(120_000);
    broker.entries(0);
    assert_eq!(counter.calls(), 1);
}

#[test]
fn an_expired_cache_asks_the_providers_again() {
    let provider = Counting::new("counting", one_entry());
    let counter = provider.counter();
    let mut broker = Broker::with_ttl(vec![boxed(provider)], 60_000);
    broker.entries(0);
    broker.entries(60_001);
    assert_eq!(counter.calls(), 2);
}

#[test]
fn a_state_event_of_another_kind_is_not_counted_as_malformed() {
    let other = StateEvent::new("diverge:room:name", None, Some(Entry::new("q", "a")));
    let projection = project_events(&[other], profile().node_kind());
    assert!(projection.entries.is_empty());
    assert_eq!(projection.skipped, 0);
}
