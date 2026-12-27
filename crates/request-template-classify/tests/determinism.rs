//! Determinism: the same inputs give the same class, reason and confidence, and no collection a
//! caller can observe has an order the caller did not choose.

mod support;

use request_template_classify::{
    Class, ClassifyError, Reason, Rules, Statuses, UserAgents, Verdict, classify, normalise,
};
use support::{rules, verdict};

#[test]
fn the_same_inputs_give_the_same_verdict_every_time() {
    let mut statuses = Statuses::new();
    statuses.insert("500", 1).expect("a count");
    let user_agents = UserAgents::of(["scan-agent/2.1", "curl/8.5.0"]);
    let rules = rules();
    let first = classify("/x", &statuses, &user_agents, &rules).expect("no overflow");
    for _ in 0..3 {
        let again = classify("/x", &statuses, &user_agents, &rules).expect("no overflow");
        assert_eq!(again.class, first.class);
        assert_eq!(again.reason, first.reason);
        assert_eq!(again.confidence, first.confidence);
        assert_eq!(again, first);
    }
    // And normalisation is a function of its input alone.
    assert_eq!(normalise("/a//b?c=d"), normalise("/a//b?c=d"));
}

#[test]
fn two_rule_sets_built_in_a_different_order_are_the_same_rule_set() {
    let one = Rules::empty()
        .with_scanner("scan-agent")
        .with_scanner("probe-bot")
        .with_sensitive_prefix("search/")
        .with_sensitive_prefix(".env")
        .with_auth(request_template_classify::AuthRule::segment("admin"))
        .with_auth(request_template_classify::AuthRule::prefix("login"));
    let other = Rules::empty()
        .with_scanner("probe-bot")
        .with_scanner("scan-agent")
        .with_sensitive_prefix(".env")
        .with_sensitive_prefix("search/")
        .with_auth(request_template_classify::AuthRule::prefix("login"))
        .with_auth(request_template_classify::AuthRule::segment("admin"));
    assert_eq!(one, other);
    assert_eq!(one.scanner_user_agents(), other.scanner_user_agents());
    assert_eq!(one.sensitive_prefixes(), other.sensitive_prefixes());
    assert_eq!(one.auth_rules(), other.auth_rules());
    // Adding the same entry twice does not double it.
    let twice = one.clone().with_scanner("scan-agent");
    assert_eq!(twice, one);
    let agents = UserAgents::of(["scan-agent/2.1", "scan-agent/2.1"]);
    assert_eq!(agents.len(), 1);
}

#[test]
fn the_rule_lists_are_sorted() {
    let set = rules();
    let scanners = set.scanner_user_agents().to_vec();
    let mut sorted = scanners.clone();
    sorted.sort();
    assert_eq!(scanners, sorted);
    let prefixes = set.sensitive_prefixes().to_vec();
    let mut sorted = prefixes.clone();
    sorted.sort();
    assert_eq!(prefixes, sorted);
}

#[test]
fn observed_statuses_are_iterated_in_key_order() {
    let mut statuses = Statuses::new();
    for key in ["500", "200", "404"] {
        statuses.insert(key, 1).expect("a count");
    }
    let keys: Vec<&str> = statuses.iter().map(|(key, _count)| key).collect();
    assert_eq!(keys, vec!["200", "404", "500"]);
}

#[test]
fn verdicts_order_by_their_fields_and_not_by_their_rendering() {
    // `access` sorts before `unknown` because the class is the first field, and 0.85 before 0.90
    // because confidence is the third. No string is compared.
    let mut verdicts = vec![
        Verdict::unknown(),
        verdict(Class::Access, Reason::Routine, 90),
        verdict(Class::Access, Reason::Routine, 85),
    ];
    verdicts.sort();
    assert_eq!(
        verdicts,
        vec![
            verdict(Class::Access, Reason::Routine, 85),
            verdict(Class::Access, Reason::Routine, 90),
            Verdict::unknown(),
        ]
    );
}

#[test]
fn a_refusal_is_reproducible() {
    let mut first = Statuses::new();
    let mut second = Statuses::new();
    let one = first.insert("200", -1).expect_err("refused");
    let other = second.insert("200", -1).expect_err("refused");
    assert_eq!(one, other);
    assert_eq!(
        one,
        ClassifyError::NegativeCount { count: -1 },
        "the same malformed input gives the same refusal"
    );
}
