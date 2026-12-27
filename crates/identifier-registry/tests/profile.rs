//! The profile is data, and a profile that cannot be read one way does not load.
//!
//! Every case here is an invented vocabulary: `lane:`, `dock:` and `a1:` are made-up prefixes,
//! `cold` and `warm` are made-up dialects. Each profile refusal has a row below, so a code cannot be
//! renamed or a check dropped without failing here.

use identifier_registry::{
    CrossReferenceRule, Grammar, PrefixDecl, Profile, ProfileBuilder, ProfileRefusal,
    ProhibitedDecl,
};

fn roles(builder: ProfileBuilder) -> ProfileBuilder {
    builder.role("store").role("reader")
}

fn refusal(builder: ProfileBuilder) -> ProfileRefusal {
    builder.build().expect_err("this profile must be refused")
}

#[test]
fn the_generic_default_profile_declares_its_shape_and_nothing_else() {
    let profile = Profile::default_profile();
    let prefixes: Vec<&str> = profile.prefixes().map(|prefix| prefix.as_str()).collect();
    assert_eq!(prefixes, ["diverge:"]);
    assert_eq!(profile.roles(), ["gate", "reader", "store"]);
    assert!(profile.declares_role("store"));
    assert!(!profile.declares_role("audit"));
    assert!(profile.dialects_of("diverge:").is_empty());
    assert_eq!(profile.prohibited().count(), 0);
    assert!(profile.rules().is_empty());
    assert_eq!(profile, Profile::default_profile());
}

#[test]
fn the_estate_name_is_the_operators_to_choose_and_is_a_root_not_an_alias() {
    let profile = Profile::default_profile_for_estate("acme").expect("acme is a name");
    let prefixes: Vec<&str> = profile.prefixes().map(|prefix| prefix.as_str()).collect();
    assert_eq!(prefixes, ["acme:"]);
    assert!(profile.classify("acme:store:a1").is_ok());
    // The name is a root: another estate's identifiers do not classify under it.
    let refusal = profile
        .classify("diverge:store:a1")
        .expect_err("a profile rooted at acme: refuses diverge:");
    assert_eq!(refusal.code(), "unregistered_prefix");
}

#[test]
fn an_estate_name_that_is_not_a_name_is_refused() {
    let mut refused = vec![
        String::new(),
        "Acme".to_owned(),
        "acme-".to_owned(),
        "-acme".to_owned(),
        "acme!".to_owned(),
    ];
    refused.push("a".repeat(32));
    for estate in &refused {
        let refusal = Profile::default_profile_for_estate(estate)
            .expect_err(&format!("{estate:?} is not a name"));
        assert_eq!(refusal.code(), "invalid_estate", "for {estate:?}");
    }
    assert!(Profile::default_profile_for_estate("acme-2").is_ok());
    assert!(Profile::default_profile_for_estate("a").is_ok());
}

#[test]
fn a_profile_with_no_prefix_or_no_role_is_refused() {
    let empty = ProfileBuilder::new()
        .role("store")
        .build()
        .expect_err("nothing is registered");
    assert_eq!(empty.code(), "no_prefixes");
    assert_eq!(
        empty.to_string(),
        "a profile must register at least one prefix"
    );

    let roleless = ProfileBuilder::new()
        .prefix(PrefixDecl::new("dock:"))
        .build()
        .expect_err("no role is declared");
    assert_eq!(roleless.code(), "no_roles");
}

#[test]
fn a_prefix_must_end_at_a_segment_boundary() {
    let empty = refusal(roles(ProfileBuilder::new()).prefix(PrefixDecl::new("")));
    assert_eq!(empty.code(), "empty_prefix");
    assert_eq!(
        empty.to_string(),
        "an empty registered prefix admits no token"
    );

    let unbounded = refusal(roles(ProfileBuilder::new()).prefix(PrefixDecl::new("dock")));
    assert_eq!(unbounded.code(), "prefix_without_separator");
}

#[test]
fn a_prefix_declared_twice_is_refused() {
    let duplicate = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("dock:"))
            .prefix(PrefixDecl::new("dock:")),
    );
    assert_eq!(duplicate.code(), "duplicate_prefix");
    assert_eq!(
        duplicate.to_string(),
        "the registered prefix \"dock:\" is declared twice"
    );

    let prohibited_twice = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("dock:"))
            .prohibit(ProhibitedDecl::new("legacy:", "retired"))
            .prohibit(ProhibitedDecl::new("legacy:", "retired again")),
    );
    assert_eq!(prohibited_twice.code(), "duplicate_prefix");
}

#[test]
fn a_registered_prefix_and_a_prohibited_one_may_not_overlap() {
    let registers_under_the_prohibition = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("dock:deep:"))
            .prohibit(ProhibitedDecl::new("dock:", "retired")),
    );
    assert_eq!(registers_under_the_prohibition.code(), "ambiguous_prefix");

    let prohibition_covers_a_registration = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("dock:"))
            .prohibit(ProhibitedDecl::new("dock:legacy:", "retired")),
    );
    assert_eq!(prohibition_covers_a_registration.code(), "ambiguous_prefix");
    // The pair is named in alphabetical order, whichever was declared first.
    assert!(
        prohibition_covers_a_registration
            .to_string()
            .contains("\"dock:\" and \"dock:legacy:\"")
    );
}

#[test]
fn two_prefixes_that_give_one_token_two_parses_are_refused() {
    // A token under this prefix has two complete readings: as `a1:` with dialect `b7`, role
    // `store`, id `c9`, and as `a1:b7:` with role `store`, id `c9`.
    let ambiguous = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("a1:").dialect("b7"))
            .prefix(PrefixDecl::new("a1:b7:")),
    );
    assert_eq!(ambiguous.code(), "ambiguous_prefix");
    assert_eq!(
        ambiguous.to_string(),
        "the prefixes \"a1:\" and \"a1:b7:\" are ambiguous: the longer prefix extends the shorter \
         one by a dialect the shorter one declares, so one token has two complete parses"
    );

    // The same nesting without a dialect vocabulary is not ambiguous: only the longer prefix can
    // produce a complete identifier there, so the longest match decides.
    let nested = roles(ProfileBuilder::new())
        .prefix(PrefixDecl::new("a1:"))
        .prefix(PrefixDecl::new("a1:b7:"))
        .build()
        .expect("nesting without a dialect vocabulary is decidable");
    let narrow = nested
        .prefixes()
        .map(|prefix| prefix.as_str())
        .collect::<Vec<_>>();
    assert_eq!(narrow, ["a1:b7:", "a1:"], "longest first");
    assert!(nested.classify("a1:b7:store:c9").is_ok());
}

#[test]
fn a_role_that_is_not_a_role_segment_is_refused() {
    for role in ["Store", "store!", "-store", "store-", "store--x"] {
        let refusal = refusal(
            ProfileBuilder::new()
                .prefix(PrefixDecl::new("dock:"))
                .role(role),
        );
        assert_eq!(refusal.code(), "invalid_role_name", "for {role:?}");
    }
}

#[test]
fn a_role_declared_twice_is_refused() {
    let duplicate = refusal(
        ProfileBuilder::new()
            .prefix(PrefixDecl::new("dock:"))
            .role("store")
            .role("store"),
    );
    assert_eq!(duplicate.code(), "duplicate_role");
    assert_eq!(
        duplicate.to_string(),
        "the role \"store\" is declared twice"
    );
}

#[test]
fn a_dialect_must_be_a_declared_name() {
    let empty = refusal(roles(
        ProfileBuilder::new().prefix(PrefixDecl::new("lane:").dialect("")),
    ));
    assert_eq!(empty.code(), "empty_dialect");
    assert_eq!(
        empty.to_string(),
        "prefix \"lane:\" declares an empty dialect"
    );

    let ill_formed = refusal(roles(
        ProfileBuilder::new().prefix(PrefixDecl::new("lane:").dialect("Cold")),
    ));
    assert_eq!(ill_formed.code(), "invalid_dialect_name");

    let twice = refusal(roles(
        ProfileBuilder::new().prefix(PrefixDecl::new("lane:").dialect("cold").dialect("cold")),
    ));
    assert_eq!(twice.code(), "duplicate_dialect");
    assert_eq!(
        twice.to_string(),
        "prefix \"lane:\" declares the dialect \"cold\" twice"
    );
}

#[test]
fn a_prohibition_carries_the_reason_it_will_quote() {
    let reasonless = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("dock:"))
            .prohibit(ProhibitedDecl::new("legacy:", "   ")),
    );
    assert_eq!(reasonless.code(), "empty_reason");

    let profile = roles(ProfileBuilder::new())
        .prefix(PrefixDecl::new("dock:"))
        .prohibit(ProhibitedDecl::new("legacy:", "retired").replacing("dock:"))
        .build()
        .expect("a reasoned prohibition is a profile");
    let prohibited: Vec<&str> = profile
        .prohibited()
        .map(|entry| entry.prefix().as_str())
        .collect();
    assert_eq!(prohibited, ["legacy:"]);
    let entry = profile.prohibited().next().expect("one prohibition");
    assert_eq!(entry.reason(), "retired");
    assert_eq!(entry.replacement(), Some("dock:"));
}

#[test]
fn a_cross_reference_rule_must_be_answerable() {
    let fieldless = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("dock:"))
            .rule(CrossReferenceRule::new("", &["store"])),
    );
    assert_eq!(fieldless.code(), "empty_field");
    assert_eq!(
        fieldless.to_string(),
        "cross-reference rule 1 names no field"
    );

    let roleless = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("dock:"))
            .rule(CrossReferenceRule::new("owner", &[])),
    );
    assert_eq!(roleless.code(), "empty_rule_roles");

    let undeclared = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("dock:"))
            .rule(CrossReferenceRule::new("owner", &["audit"])),
    );
    assert_eq!(undeclared.code(), "unknown_rule_role");

    let twice = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("dock:"))
            .rule(CrossReferenceRule::new("owner", &["store"]))
            .rule(CrossReferenceRule::new("owner", &["reader"])),
    );
    assert_eq!(twice.code(), "duplicate_rule");
}

#[test]
fn a_rule_permits_only_what_it_says_and_is_canonical() {
    let profile = roles(ProfileBuilder::new())
        .prefix(PrefixDecl::new("dock:"))
        .rule(CrossReferenceRule::new("witness", &["reader", "store"]).optional())
        .build()
        .expect("a rule is a profile");
    let rule = profile.rules().first().expect("one rule");
    assert_eq!(rule.roles(), ["reader", "store"], "sorted, not as declared");
    assert!(rule.permits("store"));
    assert!(!rule.permits("audit"));
    assert!(!rule.is_required());
}

#[test]
fn a_grammar_that_cannot_describe_a_segment_is_refused() {
    let cases = [
        Grammar::with_bounds('a', 4, 16),
        Grammar::with_bounds(':', 0, 16),
        Grammar::with_bounds(':', 16, 4),
        Grammar::with_bounds('\u{e9}', 4, 16),
    ];
    for grammar in cases {
        let refusal = refusal(
            roles(ProfileBuilder::new())
                .grammar(grammar)
                .prefix(PrefixDecl::new("dock:")),
        );
        assert_eq!(refusal.code(), "invalid_grammar", "for {grammar:?}");
    }
    // A separator that is punctuation but not a colon is a grammar, not a fault.
    assert!(
        roles(ProfileBuilder::new())
            .grammar(Grammar::with_bounds('/', 8, 64))
            .prefix(PrefixDecl::new("dock/"))
            .build()
            .is_ok()
    );
}

#[test]
fn every_profile_refusal_code_is_reachable_and_stable() {
    let cases: Vec<(&str, ProfileBuilder)> = vec![
        ("no_prefixes", ProfileBuilder::new().role("store")),
        (
            "no_roles",
            ProfileBuilder::new().prefix(PrefixDecl::new("dock:")),
        ),
        (
            "invalid_grammar",
            roles(ProfileBuilder::new())
                .grammar(Grammar::with_bounds(':', 0, 16))
                .prefix(PrefixDecl::new("dock:")),
        ),
        (
            "empty_prefix",
            roles(ProfileBuilder::new()).prefix(PrefixDecl::new("")),
        ),
        (
            "prefix_without_separator",
            roles(ProfileBuilder::new()).prefix(PrefixDecl::new("dock")),
        ),
        (
            "duplicate_prefix",
            roles(ProfileBuilder::new())
                .prefix(PrefixDecl::new("dock:"))
                .prefix(PrefixDecl::new("dock:")),
        ),
        (
            "ambiguous_prefix",
            roles(ProfileBuilder::new())
                .prefix(PrefixDecl::new("dock:"))
                .prohibit(ProhibitedDecl::new("dock:legacy:", "retired")),
        ),
        (
            "invalid_role_name",
            ProfileBuilder::new()
                .prefix(PrefixDecl::new("dock:"))
                .role("Store"),
        ),
        (
            "duplicate_role",
            ProfileBuilder::new()
                .prefix(PrefixDecl::new("dock:"))
                .role("store")
                .role("store"),
        ),
        (
            "empty_dialect",
            roles(ProfileBuilder::new().prefix(PrefixDecl::new("lane:").dialect(""))),
        ),
        (
            "invalid_dialect_name",
            roles(ProfileBuilder::new().prefix(PrefixDecl::new("lane:").dialect("Cold"))),
        ),
        (
            "duplicate_dialect",
            roles(
                ProfileBuilder::new()
                    .prefix(PrefixDecl::new("lane:").dialect("cold").dialect("cold")),
            ),
        ),
        (
            "empty_reason",
            roles(ProfileBuilder::new())
                .prefix(PrefixDecl::new("dock:"))
                .prohibit(ProhibitedDecl::new("legacy:", " ")),
        ),
        (
            "empty_field",
            roles(ProfileBuilder::new())
                .prefix(PrefixDecl::new("dock:"))
                .rule(CrossReferenceRule::new("", &["store"])),
        ),
        (
            "empty_rule_roles",
            roles(ProfileBuilder::new())
                .prefix(PrefixDecl::new("dock:"))
                .rule(CrossReferenceRule::new("owner", &[])),
        ),
        (
            "unknown_rule_role",
            roles(ProfileBuilder::new())
                .prefix(PrefixDecl::new("dock:"))
                .rule(CrossReferenceRule::new("owner", &["audit"])),
        ),
        (
            "duplicate_rule",
            roles(ProfileBuilder::new())
                .prefix(PrefixDecl::new("dock:"))
                .rule(CrossReferenceRule::new("owner", &["store"]))
                .rule(CrossReferenceRule::new("owner", &["reader"])),
        ),
    ];
    let mut seen: Vec<&str> = Vec::new();
    for (expected, builder) in cases {
        let refused = refusal(builder);
        assert_eq!(refused.code(), expected);
        assert!(
            !refused.to_string().is_empty(),
            "{expected} renders a message"
        );
        seen.push(refused.code());
    }
    // `invalid_estate` is not a builder fault; it is checked above.
    seen.push("invalid_estate");
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), 18, "every code is distinct and reachable");
}

#[test]
fn a_builder_with_nothing_set_is_the_default_builder() {
    assert_eq!(ProfileBuilder::new(), ProfileBuilder::default());
    assert_eq!(Profile::builder(), ProfileBuilder::new());
}

// --------------------------------------------------------------------------- #
// Two entries at fault answer the same way whichever was declared first
// --------------------------------------------------------------------------- #

/// Two prefixes with *different* dialect faults: the alphabetically first prefix decides.
///
/// `a1:` carries an invalid dialect name and `dock:` an empty one, so a profile built with either
/// declaration order must report the `a1:` fault. Before this, the answer was whichever prefix the
/// caller happened to write first, which contradicted what `build` promises.
#[test]
fn two_dialect_faults_answer_the_same_way_in_either_order() {
    let a1_first = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("a1:").dialect("Cold"))
            .prefix(PrefixDecl::new("dock:").dialect("")),
    );
    let dock_first = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("dock:").dialect(""))
            .prefix(PrefixDecl::new("a1:").dialect("Cold")),
    );

    assert_eq!(a1_first.code(), "invalid_dialect_name");
    assert_eq!(a1_first.code(), dock_first.code());
    assert_eq!(a1_first.to_string(), dock_first.to_string());
    assert!(
        a1_first.to_string().contains("a1:"),
        "the alphabetically first prefix is the one reported: {a1_first}"
    );
}

/// Two prefixes with the *same* dialect fault: again the alphabetically first prefix decides.
#[test]
fn two_prefixes_with_the_same_dialect_fault_name_the_first_in_alphabetical_order() {
    let a1_first = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("a1:").dialect("Cold"))
            .prefix(PrefixDecl::new("dock:").dialect("Warm")),
    );
    let dock_first = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("dock:").dialect("Warm"))
            .prefix(PrefixDecl::new("a1:").dialect("Cold")),
    );

    assert_eq!(a1_first.code(), "invalid_dialect_name");
    assert_eq!(a1_first.code(), dock_first.code());
    assert_eq!(a1_first.to_string(), dock_first.to_string());
    assert!(
        a1_first.to_string().contains("a1:") && !a1_first.to_string().contains("dock:"),
        "only the first prefix at fault is named: {a1_first}"
    );
}

/// Two prohibitions with different faults: the alphabetically first text decides.
///
/// `dock` has no separator and `a1:` has a blank reason, so both orders must answer the `a1:` fault.
#[test]
fn two_prohibition_faults_answer_the_same_way_in_either_order() {
    let dock_first = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("lane:"))
            .prohibit(ProhibitedDecl::new("dock", "retired"))
            .prohibit(ProhibitedDecl::new("a1:", "   ")),
    );
    let a1_first = refusal(
        roles(ProfileBuilder::new())
            .prefix(PrefixDecl::new("lane:"))
            .prohibit(ProhibitedDecl::new("a1:", "   "))
            .prohibit(ProhibitedDecl::new("dock", "retired")),
    );

    assert_eq!(dock_first.code(), "empty_reason");
    assert_eq!(dock_first.code(), a1_first.code());
    assert_eq!(dock_first.to_string(), a1_first.to_string());
    assert!(
        dock_first.to_string().contains("a1:"),
        "the alphabetically first text is the one reported: {dock_first}"
    );
}
