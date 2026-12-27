//! Order independence, proved by enumeration rather than asserted in prose.
//!
//! Four claims are made in the crate documentation, and each has a test here that would fail on the
//! second permutation if the claim were false:
//!
//! 1. A profile's declared order is not an input: every ordering of the same declarations builds the
//!    same profile and classifies every token the same way.
//! 2. A profile refusal names a declaration, not the first one met: permuting the declarations
//!    permutes nothing about the message.
//! 3. The reason reported for a multi-fault token is the fault at the lowest position: the same
//!    faulty segments are permuted through the same slots and the reason follows the earliest slot.
//! 4. A list of findings is sorted by field, then value, then code: the same document written in
//!    another order produces an identical list.

use identifier_registry::{
    CrossReferenceRule, Finding, Grammar, PrefixDecl, Profile, ProfileRefusal, ProhibitedDecl,
    ReferenceDoc,
};

/// Every ordering of a short list, by insertion: take each element out, put it next, recurse, put it
/// back.
fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    fn walk<T: Clone>(prefix: &mut Vec<T>, rest: &mut Vec<T>, out: &mut Vec<Vec<T>>) {
        if rest.is_empty() {
            out.push(prefix.clone());
            return;
        }
        for index in 0..rest.len() {
            let item = rest.remove(index);
            prefix.push(item.clone());
            walk(prefix, rest, out);
            prefix.pop();
            rest.insert(index, item);
        }
    }

    let mut out = Vec::new();
    let mut prefix = Vec::new();
    let mut rest = items.to_vec();
    walk(&mut prefix, &mut rest, &mut out);
    out
}

/// The tokens every profile in this file is exercised on, chosen to cover each outcome once.
const PROBES: &[&str] = &[
    "a1:b7:store:a1",
    "a1:c9:gate:b7",
    "a1:zzz:store:a1",
    "a1:b7:audit:a1",
    "a1:b7:store:BAD",
    "a1:b7",
    "a1",
    "a1:",
    "legacy:store:a1",
    "other:store:a1",
    "",
    "a1:b7:store",
];

fn build(
    prefixes: &[PrefixDecl],
    roles: &[&str],
    prohibited: &[ProhibitedDecl],
    rules: &[CrossReferenceRule],
) -> Result<Profile, ProfileRefusal> {
    let mut builder = Profile::builder().grammar(Grammar::colon());
    for prefix in prefixes {
        builder = builder.prefix(prefix.clone());
    }
    for role in roles {
        builder = builder.role(role);
    }
    for entry in prohibited {
        builder = builder.prohibit(entry.clone());
    }
    for rule in rules {
        builder = builder.rule(rule.clone());
    }
    builder.build()
}

#[test]
fn a_profiles_declared_order_is_not_an_input() {
    let prefixes = [
        PrefixDecl::new("a1:").dialects(&["b7", "c9"]),
        PrefixDecl::new("dock:"),
    ];
    let roles = ["store", "reader", "gate"];
    let prohibited = [
        ProhibitedDecl::new("legacy:", "retired").replacing("dock:"),
        ProhibitedDecl::new("stale:", "superseded"),
    ];
    let rules = [
        CrossReferenceRule::new("owner", &["store"]),
        CrossReferenceRule::new("witness", &["reader", "gate"]).optional(),
    ];

    let reference = build(&prefixes, &roles, &prohibited, &rules).expect("the reference profile");
    let mut compared = 0_usize;
    for prefix_order in permutations(&prefixes) {
        for role_order in permutations(&roles) {
            for prohibited_order in permutations(&prohibited) {
                for rule_order in permutations(&rules) {
                    let profile = build(&prefix_order, &role_order, &prohibited_order, &rule_order)
                        .expect("every ordering builds the same profile");
                    assert_eq!(profile, reference, "profiles are equal by value");
                    for token in PROBES {
                        assert_eq!(
                            profile.classify(token),
                            reference.classify(token),
                            "{token:?} classifies the same under every ordering"
                        );
                    }
                    compared += 1;
                }
            }
        }
    }
    assert_eq!(compared, 2 * 6 * 2 * 2, "every ordering was compared");
}

#[test]
fn a_profile_refusal_names_a_declaration_not_the_first_one_met() {
    // Two roles are declared twice. The refusal names the alphabetically first of them whatever
    // order the four declarations arrive in.
    let roles = ["gate", "gate", "store", "store"];
    let prefixes = [PrefixDecl::new("dock:")];
    let mut messages: Vec<String> = Vec::new();
    for role_order in permutations(&roles) {
        let refusal = build(&prefixes, &role_order, &[], &[]).expect_err("a duplicate role");
        assert_eq!(refusal.code(), "duplicate_role");
        messages.push(refusal.to_string());
    }
    messages.sort_unstable();
    messages.dedup();
    assert_eq!(
        messages,
        ["the role \"gate\" is declared twice"],
        "one message, whichever order the duplicates arrived in"
    );
}

#[test]
fn a_prefix_fault_outranks_a_role_fault_whatever_the_order() {
    let prefixes = [PrefixDecl::new("dock:"), PrefixDecl::new("dock:")];
    let roles = ["store", "store"];
    for prefix_order in permutations(&prefixes) {
        for role_order in permutations(&roles) {
            let refusal =
                build(&prefix_order, &role_order, &[], &[]).expect_err("two faults, one refusal");
            assert_eq!(
                refusal.code(),
                "duplicate_prefix",
                "the prefix declaration is checked before the role declaration"
            );
        }
    }
}

/// The fault a value carries in a slot, or none. This table is the stated rule: shape before
/// vocabulary at one position, and a dialect slot reads its value as a dialect.
fn fault_at(slot: usize, value: &str) -> Option<&'static str> {
    if value
        .chars()
        .any(|character| character.is_ascii_uppercase())
    {
        return Some("malformed");
    }
    match slot {
        0 => Some("unknown_dialect"),
        1 => Some("unknown_role"),
        _ => None,
    }
}

#[test]
fn the_reason_is_the_fault_at_the_lowest_position() {
    let profile = Profile::builder()
        .prefix(PrefixDecl::new("a1:").dialects(&["b7", "c9"]))
        .role("store")
        .role("gate")
        .build()
        .expect("the fixture profile builds");

    // Three faulty values, permuted through the three slots of `a1:<dialect>:<role>:<id>`.
    let values = ["zzz", "audit", "BAD"];
    let mut seen = Vec::new();
    for ordering in permutations(&values) {
        let token = format!("a1:{}:{}:{}", ordering[0], ordering[1], ordering[2]);
        let expected =
            (0..3).find_map(|slot| fault_at(slot, ordering[slot]).map(|code| (slot, code)));
        let (slot, code) = expected.expect("every ordering carries at least one fault");
        let refusal = profile
            .classify(&token)
            .expect_err("a multi-fault token is refused");
        assert_eq!(refusal.code(), code, "for {token:?}");
        assert_eq!(refusal.position(), Some(slot), "for {token:?}");
        seen.push((ordering.to_vec(), code, slot));
    }
    assert_eq!(seen.len(), 6, "all six orderings were checked");
    // The three orderings disagree about which fault is reported, which is the point: the answer
    // tracks the position, not the value.
    let mut codes: Vec<&str> = seen.iter().map(|(_, code, _)| *code).collect();
    codes.sort_unstable();
    codes.dedup();
    assert!(codes.len() > 1, "the orderings produce different reasons");
}

#[test]
fn the_whole_token_ladder_precedes_the_prefix_and_the_prefix_precedes_the_segments() {
    let profile = Profile::builder()
        .prefix(PrefixDecl::new("dock:"))
        .role("store")
        .prohibit(ProhibitedDecl::new("legacy:", "retired"))
        .build()
        .expect("the fixture profile builds");

    let cases = [
        // Whole-token faults beat a prohibited prefix.
        ("legacy:store:a1\u{7}", "control_character"),
        ("legacy:store:a\u{e9}", "non_ascii"),
        ("", "empty"),
        // A prohibited prefix beats a malformed role.
        ("legacy:Store:a1", "prohibited_prefix"),
        // An unregistered prefix beats a malformed role.
        ("other:Store:a1", "unregistered_prefix"),
        // At segment level, the leftmost fault is the one reported.
        ("dock:Store:a1\u{0}", "control_character"),
        ("dock:Store:A1", "malformed"),
    ];
    for (token, expected) in cases {
        let refusal = profile.classify(token).expect_err("refused");
        assert_eq!(refusal.code(), expected, "for {token:?}");
    }

    let long = format!("legacy:store:{}", "a".repeat(600));
    let refusal = profile.classify(&long).expect_err("over the token bound");
    assert_eq!(refusal.code(), "name_too_long");
}

#[test]
fn a_dialect_fault_precedes_a_later_malformed_segment() {
    let profile = Profile::builder()
        .prefix(PrefixDecl::new("a1:").dialects(&["b7"]))
        .role("store")
        .build()
        .expect("the fixture profile builds");
    let refusal = profile
        .classify("a1:zzz:store:BAD")
        .expect_err("two faults, the earlier one is reported");
    assert_eq!(refusal.code(), "unknown_dialect");
    assert_eq!(refusal.position(), Some(0));
}

#[test]
fn a_list_of_findings_is_sorted_not_arrival_ordered() {
    let profile = Profile::builder()
        .prefix(PrefixDecl::new("dock:"))
        .role("store")
        .role("reader")
        .rule(CrossReferenceRule::new("owner", &["store"]))
        .rule(CrossReferenceRule::new("witness", &["reader"]).optional())
        .build()
        .expect("the fixture profile builds");

    let fields = [
        ("owner", vec!["dock:reader:b7", "dock:reader:a1"]),
        ("witness", vec!["dock:store:a1", "gate-a1"]),
    ];
    // The same document with its fields in the other order, and its values reversed.
    let reversed = ReferenceDoc::new()
        .with_field("owner", &["dock:reader:a1", "dock:reader:b7"])
        .with_field("witness", &["gate-a1", "dock:store:a1"]);
    let mut lists: Vec<Vec<String>> = Vec::new();
    for order in permutations(&fields) {
        let mut doc = ReferenceDoc::new();
        for (field, values) in &order {
            doc.push(field, values);
        }
        let findings: Vec<Finding> = profile.check_references(&doc);
        assert_eq!(
            profile.check_references(&doc),
            profile.check_references(&reversed)
        );
        lists.push(
            findings
                .iter()
                .map(|finding| format!("{}:{}", finding.field(), finding.value()))
                .collect(),
        );
    }
    lists.sort();
    lists.dedup();
    assert_eq!(
        lists.len(),
        1,
        "one list, whichever order the document uses"
    );
    assert_eq!(
        lists[0],
        [
            "owner:dock:reader:a1",
            "owner:dock:reader:b7",
            "witness:dock:store:a1",
            "witness:gate-a1",
        ]
    );
}
