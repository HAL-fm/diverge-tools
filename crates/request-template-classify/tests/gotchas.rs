//! The gotchas, each with the reference's answer recorded beside this crate's.
//!
//! Where the crate keeps a reference quirk the test says so; where it deviates the test says why
//! and pins the deviation, so a later reader can tell a decision from a drift.

mod support;

use request_template_classify::{
    AuthRule, Class, ClassifyError, Reason, Rules, Statuses, UserAgents, classify, normalise,
};
use support::{rules, verdict};

/// Classify one template with the vector lists.
fn class_of(template: &str, statuses: &Statuses, user_agents: &UserAgents) -> Class {
    classify(template, statuses, user_agents, &rules())
        .expect("the counts do not overflow")
        .class
}

/// The verdict for a template with no statuses and no user agent.
fn plain(template: &str) -> request_template_classify::Verdict {
    classify(template, &Statuses::new(), &UserAgents::new(), &rules())
        .expect("the counts do not overflow")
}

// --- gotcha 1: normalisation erases some injection markers ------------------------------

#[test]
fn gotcha_1_a_digit_marker_is_erased_before_classification() {
    // `1` becomes `{n}`, so the `or ... 1=1` marker is gone by the time the template is classified.
    // The reference's answer is kept: the template is unknown.
    assert_eq!(normalise("/or 1=1"), "/or {n}={n}");
    assert_eq!(
        plain("/or {n}={n}"),
        verdict(Class::Unknown, Reason::Unclassified, 0)
    );
    // The marker is real before normalisation, which is why the erasure is worth recording rather
    // than dismissing: the same string, classified directly, is an injection.
    assert_eq!(
        plain("/or 1=1"),
        verdict(Class::Injection, Reason::InjectionMarker, 90)
    );
}

#[test]
fn gotcha_1_double_encoding_is_decoded_then_digit_replaced() {
    // One decode leaves `%2e`, and the digit pass then turns the `2` into `{n}`, so the traversal
    // marker `%2e%2e` never appears. The reference's answer is kept: unknown.
    assert_eq!(normalise("/%252e%252e/"), "/%{n}e%{n}e/");
    assert_eq!(
        plain("/%{n}e%{n}e/"),
        verdict(Class::Unknown, Reason::Unclassified, 0)
    );
}

// --- gotcha 2: the query is discarded ---------------------------------------------------

#[test]
fn gotcha_2_an_injection_in_the_query_is_not_classified() {
    assert_eq!(normalise("/x?q=union+select"), "/x");
    assert_eq!(
        class_of("/x", &Statuses::new(), &UserAgents::new()),
        Class::Unknown
    );
    // The string itself carries the marker; the template does not. That is the whole gap.
    assert_eq!(plain("/x?q=union+select").class, Class::Injection);
}

// --- gotcha 3: traversal detection needs its marker -------------------------------------

#[test]
fn gotcha_3_traversal_needs_the_marker_the_reference_looked_for() {
    for template in ["/x/..", "/..", "/x/..\\y", "/x\u{0}y"] {
        assert_eq!(
            plain(template).class,
            Class::Unknown,
            "{template:?} carries no traversal marker"
        );
    }
    // The marker, and only the marker, is what fires.
    assert_eq!(plain("/x/../y").class, Class::Injection);
    assert_eq!(plain("/x/%2e%2e/y").class, Class::Injection);
}

// --- gotcha 4: the user agent is a set --------------------------------------------------

#[test]
fn gotcha_4_the_verdict_is_independent_of_the_record_order() {
    // The reference kept the first record's user agent per template. Grouping the same two records
    // in the other order gave the other verdict: `unknown` one way, `tooling` the other. Taking
    // the whole set removes the order from the answer.
    let ordinary_then_scanner = UserAgents::of(["curl/8.5.0", "scan-agent/2.1"]);
    let scanner_then_ordinary = UserAgents::of(["scan-agent/2.1", "curl/8.5.0"]);
    assert_eq!(ordinary_then_scanner, scanner_then_ordinary);
    let forward = classify("/x", &Statuses::new(), &ordinary_then_scanner, &rules())
        .expect("the counts do not overflow");
    let reverse = classify("/x", &Statuses::new(), &scanner_then_ordinary, &rules())
        .expect("the counts do not overflow");
    assert_eq!(forward, reverse);
    assert_eq!(
        forward,
        verdict(Class::Tooling, Reason::ScannerUa, 80),
        "a scanner anywhere in the set wins"
    );
    // One ordinary agent alone is still unknown: the change is order independence, not a
    // looser rule.
    let ordinary_only = UserAgents::of(["curl/8.5.0"]);
    assert_eq!(
        classify("/x", &Statuses::new(), &ordinary_only, &rules())
            .expect("the counts do not overflow")
            .class,
        Class::Unknown
    );
}

// --- gotcha 5: the method is not an input -----------------------------------------------

#[test]
fn gotcha_5_there_is_no_method_to_change_the_class() {
    // The reference took a `method` argument, never read it, and always passed `GET`. There is no
    // such argument here, so the only way to express "the same request with another method" is the
    // same call -- and it has one answer.
    let first = plain("/x");
    let second = plain("/x");
    assert_eq!(first, second);
}

// --- gotcha 6: malformed inputs are typed errors ----------------------------------------

#[test]
fn gotcha_6_a_count_that_is_not_an_integer_is_refused() {
    let mut statuses = Statuses::new();
    let refused = statuses
        .insert_parsed("500", "three")
        .expect_err("a word is not a count");
    assert_eq!(refused.code(), "count_not_an_integer");
    assert_eq!(
        refused,
        ClassifyError::CountNotAnInteger {
            text: "three".to_owned()
        }
    );
    assert!(statuses.is_empty(), "a refusal writes nothing");
}

#[test]
fn gotcha_6_a_count_from_text_is_accepted_when_it_is_an_integer() {
    let mut statuses = Statuses::new();
    statuses
        .insert_parsed("500", "2")
        .expect("two is an integer");
    assert_eq!(statuses.get("500"), Some(2));
    let refused = statuses
        .insert_parsed("500", "-1")
        .expect_err("a negative count is still refused");
    assert_eq!(refused.code(), "negative_count");
}

#[test]
fn gotcha_6_the_shapes_that_cannot_be_spelled_are_compile_errors() {
    // A path that is not a string, a missing count, an integer status key and a string count have
    // no value in these types: `classify` takes `&str` for the template, `Statuses::insert` takes
    // an `i64` count and a `&str` key, and `insert_parsed` is the one door a string count comes
    // through. The runtime refusal that remains is a negative count.
    //
    // An absent status set is the empty set, and it classifies as the reference did for an empty
    // dictionary: not an error, and not an error response either.
    let empty = Statuses::new();
    assert!(empty.is_empty());
    assert_eq!(empty.len(), 0);
    assert_eq!(class_of("/x", &empty, &UserAgents::new()), Class::Unknown);
}

// --- gotcha 7: status keys are matched by prefix ----------------------------------------

#[test]
fn gotcha_7_a_status_key_is_matched_by_prefix() {
    let mut five = Statuses::new();
    five.insert("5", 1).expect("a count");
    assert_eq!(class_of("/x", &five, &UserAgents::new()), Class::Error);

    let mut padded = Statuses::new();
    padded.insert("0500", 1).expect("a count");
    assert_eq!(
        class_of("/x", &padded, &UserAgents::new()),
        Class::Unknown,
        "a padded key is a different key, not a different status"
    );
}

// --- gotcha 8: the empty template -------------------------------------------------------

#[test]
fn gotcha_8_an_empty_template_becomes_a_slash_here_and_not_at_the_edge() {
    // The reference baker returns `/` for an empty result; the edge-side pass that consumes the
    // same table looks up the empty string instead. Ported as the baker has it.
    assert_eq!(normalise(""), "/");
    assert_eq!(plain("/"), verdict(Class::Access, Reason::Routine, 85));
    // The edge's key for that request -- the empty string -- is not the same template, and is
    // classified on its own terms. A lookup miss caused by that difference is a caller mismatch.
    assert_eq!(plain(""), verdict(Class::Unknown, Reason::Unclassified, 0));
}

// --- gotcha 9: a negative count ---------------------------------------------------------

#[test]
fn gotcha_9_a_negative_count_is_refused_rather_than_summed() {
    // The reference summed `{500: 1, 200: -1}` to zero, replaced zero with one, and then found the
    // 5xx count of one equal to it, so a malformed corpus read as `error`. The count is refused
    // here, and the class is never reached.
    let mut statuses = Statuses::new();
    statuses.insert("500", 1).expect("a count");
    let refused = statuses
        .insert("200", -1)
        .expect_err("a negative count is refused");
    assert_eq!(refused.code(), "negative_count");
    assert_eq!(refused, ClassifyError::NegativeCount { count: -1 });
    assert_eq!(
        statuses.get("200"),
        None,
        "the refused count is not in the set"
    );
    // With the malformed key simply absent, the set is a real all-5xx set.
    assert_eq!(class_of("/x", &statuses, &UserAgents::new()), Class::Error);
}

// --- gotcha 10: the lists are the caller's ----------------------------------------------

#[test]
fn gotcha_10_nothing_matches_a_scanner_or_an_automation_path_by_default() {
    // The neutral default names no scanner and no automation path: both are facts about a
    // deployment.
    let default = Rules::default();
    assert_eq!(default.own_automation(), None);
    assert!(default.scanner_user_agents().is_empty());
    let scanner = UserAgents::of(["scan-agent/2.1"]);
    assert_eq!(
        classify("/x", &Statuses::new(), &scanner, &default)
            .expect("the counts do not overflow")
            .class,
        Class::Unknown
    );
    assert_eq!(
        classify(
            "/svc/internal/ping",
            &Statuses::new(),
            &UserAgents::new(),
            &default
        )
        .expect("the counts do not overflow")
        .class,
        Class::Unknown
    );
    // The same template and the same agent, with the caller's lists: both classifications exist.
    assert_eq!(
        classify("/x", &Statuses::new(), &scanner, &rules())
            .expect("the counts do not overflow")
            .class,
        Class::Tooling
    );
    assert_eq!(
        classify(
            "/svc/internal/ping",
            &Statuses::new(),
            &UserAgents::new(),
            &rules()
        )
        .expect("the counts do not overflow")
        .class,
        Class::Noise
    );
}

#[test]
fn gotcha_10_a_caller_may_add_a_rule_without_naming_it_in_the_crate() {
    let local = Rules::empty().with_auth(AuthRule::nested("legacy/api", "session"));
    assert_eq!(
        classify(
            "/legacy/api/v2/session",
            &Statuses::new(),
            &UserAgents::new(),
            &local
        )
        .expect("the counts do not overflow"),
        verdict(Class::AuthProbe, Reason::AuthEndpoint, 75)
    );
}
