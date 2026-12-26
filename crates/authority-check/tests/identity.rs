//! The ported identity-resolution cases.
//!
//! The source returned a dictionary with `actor` (or `None`), `matched_rule`, `host_capability` and
//! `host_attested`, and the caller failed closed on a `None` actor. The port returns the resolution or a
//! [`Refusal`], so the `None` case is a value nobody can ignore, and the capability test -- which the source
//! spelled as three string keywords, one of them naming two legs -- is a typed requirement with the legs in
//! the table.

use authority_check::{
    ActorResolution, AttributeMatch, CapabilityRequirement, Conditions, MatchMode, Refusal,
    ResolutionRules, Rule, Signals,
};

fn signals() -> Signals {
    Signals::new()
        .with_capability("leg-a")
        .with_attribute("flow", "/jobs/nightly/build")
        .with_attribute("worker_group", "Builders")
        .with_attribute("permissioned_as", "service-account:builder@example")
}

fn table<I>(rules: I, mode: MatchMode) -> ResolutionRules
where
    I: IntoIterator<Item = Rule>,
{
    ResolutionRules::build(rules, mode).expect("a well-formed table")
}

// ported: scripts/identity/identity_resolver.py::resolve (every signal in `when` must hit)
#[test]
fn a_rule_matches_when_every_signal_hits() {
    let rules = table(
        [Rule::new("builder", "actor:builder").when(
            Conditions::for_procedure("repos:write")
                .with_signal(
                    "worker_group",
                    AttributeMatch::ExactIgnoreCase("builders".to_owned()),
                )
                .with_signal("flow", AttributeMatch::Prefix("/jobs/".to_owned())),
        )],
        MatchMode::Unique,
    );
    let resolution = rules
        .resolve("repos:write", &signals())
        .expect("both signals hit");
    assert_eq!(
        resolution,
        ActorResolution {
            actor: "actor:builder".to_owned(),
            rule: "builder".to_owned(),
            attested: vec!["leg-a".to_owned()],
        }
    );
}

// ported: scripts/identity/identity_resolver.py::resolve (one missed signal skips the rule)
#[test]
fn a_rule_is_skipped_when_one_signal_misses() {
    let rules = table(
        [Rule::new("auditor", "actor:auditor").when(
            Conditions::any()
                .with_signal(
                    "worker_group",
                    AttributeMatch::ExactIgnoreCase("builders".to_owned()),
                )
                .with_signal(
                    "permissioned_as",
                    AttributeMatch::ContainsIgnoreCase("auditor".to_owned()),
                ),
        )],
        MatchMode::Unique,
    );
    assert_eq!(
        rules
            .resolve("repos:write", &signals())
            .expect_err("the principal is a builder, not an auditor")
            .code(),
        "actor_unresolved"
    );
}

// ported: scripts/identity/identity_resolver.py::resolve (an absent attribute never matches a pattern)
#[test]
fn an_attribute_the_host_did_not_attest_matches_no_pattern() {
    let thin = Signals::new().with_capability("leg-a");
    for matcher in [
        AttributeMatch::Exact("build".to_owned()),
        AttributeMatch::ExactIgnoreCase("build".to_owned()),
        AttributeMatch::ContainsIgnoreCase("build".to_owned()),
        AttributeMatch::Basename("build".to_owned()),
        AttributeMatch::Prefix("/jobs".to_owned()),
    ] {
        let rules = table(
            [Rule::new("flow", "actor:builder")
                .when(Conditions::any().with_signal("flow", matcher.clone()))],
            MatchMode::Unique,
        );
        assert_eq!(
            rules
                .resolve("repos:write", &thin)
                .expect_err("nothing attested")
                .code(),
            "actor_unresolved",
            "matcher {matcher:?} matched an absent attribute"
        );
    }
}

// ported: scripts/identity/identity_resolver.py::resolve (the flow match tried the last path segment)
#[test]
fn a_flow_matches_by_its_last_segment() {
    let rules = table(
        [Rule::new("flow", "actor:builder").when(
            Conditions::any().with_signal("flow", AttributeMatch::Basename("build".to_owned())),
        )],
        MatchMode::Unique,
    );
    assert_eq!(
        rules
            .resolve("repos:write", &signals())
            .expect("the flow ends in build")
            .actor,
        "actor:builder"
    );
}

// ported: scripts/identity/identity_resolver.py::resolve (worker group compared case-insensitively)
#[test]
fn a_worker_group_is_matched_ignoring_case() {
    let rules = table(
        [
            Rule::new("group", "actor:builder").when(Conditions::any().with_signal(
                "worker_group",
                AttributeMatch::ExactIgnoreCase("BUILDERS".to_owned()),
            )),
        ],
        MatchMode::Unique,
    );
    assert!(rules.resolve("repos:write", &signals()).is_ok());
}

// ported: scripts/identity/identity_resolver.py::resolve (permissioned-as matched by substring)
#[test]
fn a_permissioned_principal_is_matched_by_substring() {
    let rules = table(
        [
            Rule::new("principal", "actor:builder").when(Conditions::any().with_signal(
                "permissioned_as",
                AttributeMatch::ContainsIgnoreCase("service-account:builder".to_owned()),
            )),
        ],
        MatchMode::Unique,
    );
    assert!(rules.resolve("repos:write", &signals()).is_ok());
}

// ported: scripts/identity/identity_resolver.py::resolve (first-match-wins over declared order)
#[test]
fn the_first_matching_rule_wins_when_the_table_says_so() {
    let rules = table(
        [
            Rule::new("first", "actor:builder"),
            Rule::new("second", "actor:operator"),
        ],
        MatchMode::FirstMatchWins,
    );
    assert_eq!(rules.mode(), MatchMode::FirstMatchWins);
    let resolution = rules
        .resolve("repos:write", &signals())
        .expect("the first rule");
    assert_eq!(resolution.rule, "first");
    assert_eq!(resolution.actor, "actor:builder");
}

// ported: scripts/identity/identity_resolver.py::resolve (divergence: the source ignored later matches,
// so two rules naming different actors silently resolved to the first; the default mode refuses that)
#[test]
fn two_rules_that_disagree_on_the_actor_are_ambiguous() {
    let rules = table(
        [
            Rule::new("first", "actor:builder"),
            Rule::new("second", "actor:operator"),
        ],
        MatchMode::Unique,
    );
    match rules.resolve("repos:write", &signals()) {
        Err(refusal @ Refusal::AmbiguousActor { .. }) => {
            assert_eq!(refusal.code(), "ambiguous_actor");
            assert_eq!(
                refusal,
                Refusal::AmbiguousActor {
                    procedure: "repos:write".to_owned(),
                    rules: vec!["first".to_owned(), "second".to_owned()],
                }
            );
        }
        other => panic!("expected an ambiguous-actor refusal, got {other:?}"),
    }
}

#[test]
fn two_rules_that_agree_on_the_actor_are_not_ambiguous() {
    let rules = table(
        [
            Rule::new("by-flow", "actor:builder").when(
                Conditions::any().with_signal("flow", AttributeMatch::Basename("build".to_owned())),
            ),
            Rule::new("by-group", "actor:builder").when(Conditions::any().with_signal(
                "worker_group",
                AttributeMatch::ExactIgnoreCase("builders".to_owned()),
            )),
        ],
        MatchMode::Unique,
    );
    let resolution = rules
        .resolve("repos:write", &signals())
        .expect("both rules agree");
    assert_eq!(resolution.actor, "actor:builder");
    assert_eq!(resolution.rule, "by-flow");
}

// ported: scripts/identity/identity_resolver.py::resolve (no rule matched, so the caller failed closed)
#[test]
fn an_unmatched_request_resolves_no_actor() {
    let rules = table(
        [Rule::new("auditor", "actor:auditor").when(Conditions::for_procedure("audit:read"))],
        MatchMode::Unique,
    );
    match rules.resolve("repos:write", &signals()) {
        Err(refusal @ Refusal::ActorUnresolved { .. }) => {
            assert_eq!(refusal.code(), "actor_unresolved");
            assert_eq!(refusal.procedure(), Some("repos:write"));
        }
        other => panic!("expected an unresolved-actor refusal, got {other:?}"),
    }
}

// ported: scripts/identity/identity_resolver.py::_capability_satisfied (no `host_capability` key)
#[test]
fn requiring_no_capability_is_satisfied_by_no_attestation() {
    assert!(CapabilityRequirement::None.satisfied(&Signals::new()));
    let rules = table([Rule::new("any", "actor:builder")], MatchMode::Unique);
    assert_eq!(
        rules
            .resolve("repos:write", &Signals::new())
            .expect("no signals to check")
            .actor,
        "actor:builder"
    );
}

// ported: scripts/identity/identity_resolver.py::_capability_satisfied ("any")
#[test]
fn requiring_any_capability_needs_at_least_one_leg() {
    let any = CapabilityRequirement::Any;
    assert!(!any.satisfied(&Signals::new()));
    assert!(any.satisfied(&Signals::new().with_capability("leg-a")));
}

// ported: scripts/identity/identity_resolver.py::_capability_satisfied ("both", generalised to a list)
#[test]
fn requiring_all_capabilities_needs_every_named_leg() {
    let all = CapabilityRequirement::All(vec!["leg-a".to_owned(), "leg-b".to_owned()]);
    let one = Signals::new().with_capability("leg-a");
    assert!(!all.satisfied(&one));
    assert!(all.satisfied(&one.clone().with_capability("leg-b")));

    let rules = table(
        [Rule::new("two-legs", "actor:builder").when(Conditions::any().requiring(all))],
        MatchMode::Unique,
    );
    assert_eq!(
        rules
            .resolve("repos:write", &one)
            .expect_err("only one leg attested")
            .code(),
        "actor_unresolved"
    );
}

// ported: scripts/identity/identity_resolver.py::_capability_satisfied (a named leg)
#[test]
fn requiring_one_capability_needs_that_leg() {
    let one = CapabilityRequirement::One("leg-b".to_owned());
    assert!(!one.satisfied(&Signals::new().with_capability("leg-a")));
    assert!(one.satisfied(&Signals::new().with_capability("leg-b")));
}

// ported: scripts/identity/identity_resolver.py::resolve (a rule with an empty `when` matches anything)
#[test]
fn conditions_without_signals_match_every_request() {
    let rules = table(
        [Rule::new("catch-all", "actor:operator")],
        MatchMode::Unique,
    );
    assert_eq!(
        rules
            .resolve("anything:at-all", &Signals::new())
            .expect("a catch-all")
            .actor,
        "actor:operator"
    );
}

#[test]
fn a_rule_without_an_actor_is_refused_at_build_time() {
    match ResolutionRules::unique([Rule::new("nameless", "")]) {
        Err(refusal @ Refusal::InvalidRule { .. }) => {
            assert_eq!(refusal.code(), "invalid_rule");
            assert_eq!(
                refusal,
                Refusal::InvalidRule {
                    index: 0,
                    problem: "rule actor is empty"
                }
            );
        }
        other => panic!("expected an invalid-rule refusal, got {other:?}"),
    }
}

#[test]
fn a_rule_without_a_name_is_refused_at_build_time() {
    assert_eq!(
        ResolutionRules::unique([Rule::new(" ", "actor:builder")])
            .expect_err("a rule no verdict can cite")
            .code(),
        "invalid_rule"
    );
}

#[test]
fn two_rules_with_one_name_are_refused_at_build_time() {
    assert_eq!(
        ResolutionRules::unique([Rule::new("dup", "actor:a"), Rule::new("dup", "actor:b")])
            .expect_err("a name has to identify one rule")
            .code(),
        "invalid_rule"
    );
}

#[test]
fn a_capability_requirement_that_names_no_leg_is_refused_at_build_time() {
    assert_eq!(
        ResolutionRules::unique([Rule::new("empty", "actor:a")
            .when(Conditions::any().requiring(CapabilityRequirement::All(Vec::new())))])
        .expect_err("an `all` over nothing is a typo, not a policy")
        .code(),
        "invalid_rule"
    );
}

#[test]
fn a_signal_with_an_empty_pattern_is_refused_at_build_time() {
    assert_eq!(
        ResolutionRules::unique([Rule::new("blank", "actor:a")
            .when(Conditions::any().with_signal("flow", AttributeMatch::Exact(String::new())))])
        .expect_err("a pattern of nothing matches nothing")
        .code(),
        "invalid_rule"
    );
}

#[test]
fn matching_reports_every_rule_that_would_have_fired() {
    let rules = table(
        [
            Rule::new("by-flow", "actor:builder").when(
                Conditions::any().with_signal("flow", AttributeMatch::Basename("build".to_owned())),
            ),
            Rule::new("by-auditor", "actor:auditor").when(Conditions::any().with_signal(
                "permissioned_as",
                AttributeMatch::ContainsIgnoreCase("auditor".to_owned()),
            )),
            Rule::new("elsewhere", "actor:operator").when(Conditions::for_procedure("audit:read")),
        ],
        MatchMode::Unique,
    );
    let matched: Vec<&str> = rules
        .matching("repos:write", &signals())
        .iter()
        .map(|rule| rule.name.as_str())
        .collect();
    assert_eq!(matched, vec!["by-flow"]);
}
