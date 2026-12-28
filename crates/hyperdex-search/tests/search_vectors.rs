//! The search vectors, measured against the reference before the port was written.
//!
//! The reference has no tests for these functions - tokenising, scoring, ranking, the walk and the
//! command answer were only ever exercised by hand - so every value here was measured by running
//! the reference's own functions over the same corpus. The corpus lives in `support`, and its shape
//! is part of the vector: `sm-003` is spelled `leases`, the lease entry's answer contains `story`,
//! and the lease entry points at `sm-002` and at a key no entry holds.

mod support;

use std::collections::BTreeMap;

use hyperdex_search::{
    AnswerError, Broker, Corpus, Entry, MAX_RETRIEVE_LIMIT, Retrieved, answer, rank, retrieve,
    score, search_reply, tokens,
};
use support::{corpus, profile};

fn keys(rows: &[Retrieved]) -> Vec<(String, i32)> {
    rows.iter()
        .map(|row| (row.key.clone(), row.level))
        .collect()
}

fn pairs(items: &[(&str, i32)]) -> Vec<(String, i32)> {
    items
        .iter()
        .map(|(key, level)| ((*key).to_string(), *level))
        .collect()
}

// --- tokens (bot L122) -------------------------------------------------------------------

#[test]
fn tokens_keep_one_hyphenated_word() {
    let profile = profile();
    let tokens = tokens("What is the Context-Cap?", &profile);
    assert_eq!(tokens.len(), 1);
    assert!(tokens.contains("context-cap"));
}

#[test]
fn tokens_split_a_key_into_its_parts() {
    let profile = profile();
    let tokens = tokens("entry::story::sm-002", &profile);
    assert_eq!(
        tokens.into_iter().collect::<Vec<String>>(),
        vec![
            "entry".to_string(),
            "sm-002".to_string(),
            "story".to_string()
        ]
    );
}

#[test]
fn tokens_drop_every_character_that_is_not_a_letter_a_digit_or_held_punctuation() {
    let profile = profile();
    assert!(tokens("don't", &profile).contains("don"));
    assert!(tokens("a I x", &profile).is_empty());
    assert_eq!(
        tokens("snake_case word", &profile)
            .into_iter()
            .collect::<Vec<String>>(),
        vec!["snake_case".to_string(), "word".to_string()]
    );
}

#[test]
fn tokens_lower_case_accented_letters_and_keep_two_digit_numbers() {
    let profile = profile();
    assert_eq!(
        tokens("\u{dc}ber caf\u{e9}", &profile)
            .into_iter()
            .collect::<Vec<String>>(),
        vec!["caf\u{e9}".to_string(), "\u{fc}ber".to_string()]
    );
    assert_eq!(
        tokens("123 45", &profile)
            .into_iter()
            .collect::<Vec<String>>(),
        vec!["123".to_string(), "45".to_string()]
    );
    assert!(tokens("MiXeD", &profile).contains("mixed"));
}

#[test]
fn tokens_drop_stop_words() {
    let profile = profile();
    assert!(tokens("the", &profile).is_empty());
    assert_eq!(
        tokens("story:", &profile)
            .into_iter()
            .collect::<Vec<String>>(),
        vec!["story".to_string()]
    );
}

// --- score (bot L127) --------------------------------------------------------------------

#[test]
fn a_question_match_counts_three_and_an_answer_match_counts_one() {
    let profile = profile();
    let entry = Entry::new("context cap ward", "the ward answer with context and cap");
    let (points, hits) = score(&tokens("context cap", &profile), &entry, &profile);
    assert_eq!(points, 8);
    assert_eq!(
        hits.into_iter().collect::<Vec<String>>(),
        vec!["cap".to_string(), "context".to_string()]
    );
}

#[test]
fn an_answer_only_match_counts_one() {
    let profile = profile();
    let entry = Entry::new("context", "prequalifier");
    assert_eq!(
        score(&tokens("prequalifier", &profile), &entry, &profile).0,
        1
    );
}

#[test]
fn a_question_and_answer_match_counts_four() {
    let profile = profile();
    let entry = Entry::new("context cap ward", "ward");
    assert_eq!(score(&tokens("ward", &profile), &entry, &profile).0, 4);
}

#[test]
fn no_match_and_a_stop_word_score_zero() {
    let profile = profile();
    let entry = Entry::new("context cap ward", "ward");
    assert_eq!(score(&tokens("nothing", &profile), &entry, &profile).0, 0);
    assert_eq!(score(&tokens("the", &profile), &entry, &profile).0, 0);
}

// --- rank (bot L366) ---------------------------------------------------------------------

#[test]
fn a_tie_is_a_total_order_and_the_highest_key_wins() {
    let profile = profile();
    let mut corpus = Corpus::new();
    corpus.insert("entry::spec::a".to_string(), Entry::new("alpha", "same"));
    corpus.insert("entry::spec::b".to_string(), Entry::new("alpha", "same"));
    corpus.insert("entry::spec::c".to_string(), Entry::new("alpha", "same"));
    let ranked = rank(&corpus, &tokens("alpha", &profile), &profile);
    assert_eq!(
        ranked
            .iter()
            .map(|(_, key)| key.as_str())
            .collect::<Vec<&str>>(),
        vec!["entry::spec::c", "entry::spec::b", "entry::spec::a"]
    );
}

#[test]
fn score_zero_is_not_a_match() {
    let profile = profile();
    let ranked = rank(&corpus(), &tokens("zzz", &profile), &profile);
    assert!(ranked.is_empty());
}

// --- the walk (bot L480) -----------------------------------------------------------------

#[test]
fn depth_one_shows_the_entry_and_nothing_it_points_at() {
    let profile = profile();
    let rows = retrieve(&corpus(), "lease", 1, 6, &profile);
    assert_eq!(keys(&rows), pairs(&[("entry::spec::lease", 1)]));
}

#[test]
fn depth_zero_and_below_show_nothing() {
    let profile = profile();
    assert!(retrieve(&corpus(), "lease", 0, 6, &profile).is_empty());
    assert!(retrieve(&corpus(), "lease", -1, 6, &profile).is_empty());
}

// --- the frontier budget ----------------------------------------------------------------
//
// The walk enqueues every link it can reach and stops once it has enough rows; it must not count
// what is already queued against that budget, because a link that has already been seen, or one
// declared twice, would then push a reachable unseen link out of the walk. Both corpora below are
// measured against the reference, which has no budget of its own.

fn linked(question: &str, links: &[&str]) -> Entry {
    Entry::content(
        question,
        "a body",
        links.iter().map(|link| (*link).to_string()).collect(),
        Vec::new(),
        BTreeMap::new(),
    )
}

#[test]
fn a_self_link_does_not_spend_the_budget_of_a_link_after_it() {
    let profile = profile();
    let mut corpus = Corpus::new();
    corpus.insert(
        "entry::spec::alpha".to_string(),
        linked("alpha", &["entry::spec::alpha", "entry::spec::beta"]),
    );
    corpus.insert(
        "entry::spec::beta".to_string(),
        Entry::new("beta", "a body"),
    );
    corpus.insert(
        "entry::spec::gamma".to_string(),
        Entry::new("gamma", "a body"),
    );

    let rows = retrieve(&corpus, "alpha", 3, 2, &profile);
    assert_eq!(
        keys(&rows),
        pairs(&[("entry::spec::alpha", 1), ("entry::spec::beta", 2)])
    );
}

#[test]
fn a_duplicate_link_does_not_spend_the_budget_of_the_link_after_it() {
    let profile = profile();
    let mut corpus = Corpus::new();
    corpus.insert(
        "entry::spec::alpha".to_string(),
        linked(
            "alpha",
            &[
                "entry::spec::beta",
                "entry::spec::beta",
                "entry::spec::gamma",
            ],
        ),
    );
    corpus.insert(
        "entry::spec::beta".to_string(),
        Entry::new("beta", "a body"),
    );
    corpus.insert(
        "entry::spec::gamma".to_string(),
        Entry::new("gamma", "a body"),
    );

    let rows = retrieve(&corpus, "alpha", 2, 3, &profile);
    assert_eq!(
        keys(&rows),
        pairs(&[
            ("entry::spec::alpha", 1),
            ("entry::spec::beta", 2),
            ("entry::spec::gamma", 2),
        ])
    );
}

#[test]
fn depth_two_follows_a_declared_link() {
    let profile = profile();
    let rows = retrieve(&corpus(), "lease", 2, 6, &profile);
    assert_eq!(
        keys(&rows),
        pairs(&[("entry::spec::lease", 1), ("entry::story::sm-002", 2)])
    );
}

#[test]
fn a_dependency_no_entry_holds_is_skipped_so_depth_three_equals_depth_two() {
    let profile = profile();
    assert_eq!(
        keys(&retrieve(&corpus(), "lease", 3, 6, &profile)),
        keys(&retrieve(&corpus(), "lease", 2, 6, &profile))
    );
}

#[test]
fn the_limit_bounds_the_rows() {
    let profile = profile();
    let rows = retrieve(&corpus(), "lease", 2, 2, &profile);
    assert_eq!(rows.len(), 2);
    let capped = retrieve(&corpus(), "lease", 2, MAX_RETRIEVE_LIMIT + 1, &profile);
    assert!(capped.len() <= MAX_RETRIEVE_LIMIT);
}

#[test]
fn a_query_that_matches_three_entries_starts_three_roots_at_level_one() {
    let profile = profile();
    let rows = retrieve(&corpus(), "story", 2, 6, &profile);
    assert_eq!(
        keys(&rows),
        pairs(&[
            ("entry::story::sm-003", 1),
            ("entry::story::sm-002", 1),
            ("entry::spec::lease", 1),
        ])
    );
}

#[test]
fn the_walk_renders_its_depth_and_its_rows() {
    let profile = profile();
    let reply = search_reply(&corpus(), "story", 2, &profile);
    assert!(reply.starts_with("**corpus search | depth 2 | 3 entries**"));
    let first = reply.find("`entry::story::sm-003` (d1)");
    let second = reply.find("`entry::story::sm-002` (d1)");
    let third = reply.find("`entry::spec::lease` (d1)");
    match (first, second, third) {
        (Some(first), Some(second), Some(third)) => {
            assert!(first < second && second < third, "{reply}");
        }
        _ => panic!("every row renders: {reply}"),
    }
    assert!(search_reply(&corpus(), "zzz", 2, &profile).contains("nothing matches"));
    assert!(search_reply(&corpus(), "", 2, &profile).contains("usage:"));
}

// --- the command (bot L298) --------------------------------------------------------------

fn reply(body: &str) -> (String, Option<String>) {
    let profile = profile();
    let reply = answer(body, &corpus(), &profile).expect("the body carries the prefix");
    (reply.text, reply.key)
}

#[test]
fn a_word_names_the_entry_that_answers_it() {
    assert_eq!(
        reply("!find lease").1.as_deref(),
        Some("entry::spec::lease")
    );
    assert_eq!(
        reply("!find leases").1.as_deref(),
        Some("entry::story::sm-003")
    );
    assert_eq!(
        reply("!find claim signed").1.as_deref(),
        Some("entry::spec::claim")
    );
}

#[test]
fn a_scope_restricts_the_search_to_one_domain() {
    assert_eq!(
        reply("!find story:sm-002").1.as_deref(),
        Some("entry::story::sm-002")
    );
    assert_eq!(
        reply("!find story:SM-002").1.as_deref(),
        Some("entry::story::sm-002"),
        "the slug is lower-cased before it is looked up"
    );
    assert_eq!(
        reply("!find story:sm-002 leases").1.as_deref(),
        Some("entry::story::sm-002")
    );
}

#[test]
fn a_head_that_names_no_domain_is_part_of_the_query() {
    // `entry` is the key root, `nosuch` names no domain and `stories` is not `story`: none of them
    // scopes anything, so the head is tokenised with the rest and the lease entry still wins.
    for body in [
        "!find entry:lease",
        "!find nosuch:lease",
        "!find stories:lease",
    ] {
        assert_eq!(
            reply(body).1.as_deref(),
            Some("entry::spec::lease"),
            "{body}"
        );
    }
}

#[test]
fn a_scope_with_a_space_before_the_term_matches_nothing() {
    // Measured: the reference narrows the scope and then searches the single word, which no story
    // entry contains, so the answer is a miss and not an error.
    let (text, key) = reply("!find story: lease");
    assert_eq!(key, None);
    assert!(text.contains("nothing matches *lease*"), "{text}");
}

#[test]
fn the_index_lists_every_entry_in_key_order() {
    let (text, key) = reply("!find index");
    assert_eq!(key, None);
    assert!(text.starts_with("**4 entries**"), "{text}");
    let claim = text.find("`entry::spec::claim`").expect("the claim row");
    let sm3 = text.find("`entry::story::sm-003`").expect("the sm-003 row");
    assert!(claim < sm3);
}

#[test]
fn show_and_links_answer_for_one_key() {
    let (text, key) = reply("!find show entry::spec::lease");
    assert_eq!(key.as_deref(), Some("entry::spec::lease"));
    assert!(text.contains("Q: lease"), "{text}");
    let (text, key) = reply("!find links entry::story::sm-002");
    assert_eq!(key.as_deref(), Some("entry::story::sm-002"));
    assert!(text.contains("-> (none)"), "{text}");
    assert!(text.contains("<- entry::spec::lease"), "{text}");
}

#[test]
fn a_missing_key_says_so() {
    let (text, key) = reply("!find show nope");
    assert_eq!(key, None);
    assert!(text.contains("no entry `nope`"), "{text}");
}

#[test]
fn a_command_that_needs_a_store_is_delegated() {
    let profile = profile();
    assert_eq!(
        answer("!find providers", &corpus(), &profile),
        Err(AnswerError::Reserved("providers".to_string()))
    );
}

#[test]
fn an_empty_corpus_says_so() {
    let profile = profile();
    let reply = answer("!find lease", &Corpus::new(), &profile).expect("the prefix is there");
    assert!(reply.text.contains("no entries in the corpus yet"));
    assert_eq!(reply.key, None);
}

#[test]
fn help_names_the_profile_s_own_prefix_and_words() {
    let (text, key) = reply("!find");
    assert_eq!(key, None);
    assert!(text.contains("!find index"), "{text}");
    let (text, _) = reply("!find help");
    assert!(text.contains("!find show <key>"), "{text}");
}

#[test]
fn a_broker_feeds_the_answer_from_its_merge() {
    // The seam, end to end: two providers merge, the corpus answers, and the reply names the
    // entry the first provider was authoritative for.
    let mut broker = Broker::new(vec![support::boxed(support::Fixed::new(
        "records",
        corpus(),
    ))]);
    let merged = broker.entries(0);
    let profile = profile();
    let reply = answer("!find lease", &merged, &profile).expect("the prefix is there");
    assert_eq!(reply.key.as_deref(), Some("entry::spec::lease"));
}
