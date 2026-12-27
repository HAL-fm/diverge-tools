//! Classification: the parts, the declarations, and every refusal a token can earn.
//!
//! The fixtures are invented. `lane:` and `dock:` are made-up prefixes, `cold` and `warm` are
//! made-up dialects, and `store`, `reader` and `gate` are generic roles. Nothing here is a name from
//! any registry this crate was ported from.
//!
//! Ported behaviours cite the source function they came from:
//!
//! - `// ported: scripts/validate_identifiers.py::classify` - the registered-prefix, pattern,
//!   prohibited and unregistered verdicts.
//! - `// ported: scripts/validate_identifiers.py::classify` (declaration branch) - a bare prefix and
//!   a namespace root are declarations, not instances.
//! - `// ported: scripts/validate_identifiers.py::dialect_error` - an unregistered dialect is refused
//!   even though the grammar admits it.
//! - `// ported: orchestrator/hooks/identifier_gate.py::Registry.classify` - the same three verdicts,
//!   reported in the gate rather than in the checker.

use identifier_registry::{
    Classified, CrossReferenceRule, Grammar, PrefixDecl, Profile, ProhibitedDecl, Refusal,
};

fn fixture() -> Profile {
    Profile::builder()
        .prefix(PrefixDecl::new("diverge:"))
        .prefix(PrefixDecl::new("lane:").dialects(&["cold", "warm"]))
        .prefix(PrefixDecl::new("dock:"))
        .role("store")
        .role("reader")
        .role("gate")
        .prohibit(ProhibitedDecl::new("legacy:", "retired scheme").replacing("dock:"))
        .rule(CrossReferenceRule::new("owner", &["store"]))
        .build()
        .expect("the fixture profile must build")
}

fn code(profile: &Profile, token: &str) -> &'static str {
    match profile.classify(token) {
        Ok(_) => "ok",
        Err(refusal) => refusal.code(),
    }
}

#[test]
fn the_generic_default_profile_is_role_shaped() {
    let profile = Profile::default_profile();
    assert_eq!(profile.roles(), ["gate", "reader", "store"]);
    let prefixes: Vec<&str> = profile.prefixes().map(|prefix| prefix.as_str()).collect();
    assert_eq!(prefixes, ["diverge:"]);
    assert_eq!(profile.grammar().separator(), ':');
    assert!(profile.dialects_of("diverge:").is_empty());
    assert_eq!(profile.prohibited().count(), 0);
    assert!(profile.rules().is_empty());
}

#[test]
fn classify_splits_an_identifier_into_its_parts() {
    let profile = Profile::default_profile();
    let classified = profile
        .classify("diverge:store:a1")
        .expect("the default profile must accept its own shape");
    let identifier = classified
        .identifier()
        .expect("a complete token is an identifier, not a declaration");
    assert_eq!(identifier.prefix().as_str(), "diverge:");
    assert_eq!(identifier.prefix().root(), "diverge");
    assert_eq!(identifier.dialect(), None);
    assert_eq!(identifier.role().as_str(), "store");
    assert_eq!(identifier.id().as_str(), "a1");
    assert!(classified.declaration().is_none());
}

#[test]
fn classification_is_lossless() {
    let profile = fixture();
    for token in ["diverge:store:a1", "dock:reader:b7", "lane:cold:gate:a1-2"] {
        let classified = profile.classify(token).expect("accepted");
        let identifier = classified.identifier().expect("an identifier");
        assert_eq!(identifier.to_string(), token);
    }
}

#[test]
fn a_dialect_prefix_puts_a_dialect_between_prefix_and_role() {
    let profile = fixture();
    let classified = profile
        .classify("lane:cold:store:a1")
        .expect("a declared dialect is accepted");
    let identifier = classified.identifier().expect("an identifier");
    assert_eq!(identifier.prefix().as_str(), "lane:");
    assert_eq!(
        identifier.dialect().map(|dialect| dialect.as_str()),
        Some("cold")
    );
    assert_eq!(identifier.role().as_str(), "store");
    assert_eq!(identifier.id().as_str(), "a1");
}

// ported: scripts/validate_identifiers.py::classify (declaration branch)
#[test]
fn a_bare_prefix_is_a_declaration_not_an_identifier() {
    let profile = Profile::default_profile();
    for token in ["diverge:", "diverge"] {
        let classified = profile
            .classify(token)
            .expect("a prefix mention is accepted");
        assert!(
            classified.identifier().is_none(),
            "{token:?} names the scheme, it does not use it"
        );
        assert!(classified.declaration().is_some());
    }
}

#[test]
fn a_prefix_and_a_declared_dialect_are_a_namespace_root() {
    let profile = fixture();
    let classified = profile
        .classify("lane:cold")
        .expect("a declared dialect is a namespace, not an identifier");
    let declaration = classified.declaration().expect("a declaration");
    assert_eq!(declaration.prefix().as_str(), "lane:");
    assert!(classified.identifier().is_none());
}

#[test]
fn a_role_the_profile_does_not_declare_is_refused() {
    let profile = Profile::default_profile();
    let refusal = profile
        .classify("diverge:audit:a1")
        .expect_err("audit is not a declared role");
    assert_eq!(refusal.code(), "unknown_role");
    assert_eq!(refusal.position(), Some(0));
    assert_eq!(refusal.token(), Some("diverge:audit:a1"));
}

#[test]
fn a_role_may_be_dotted_and_an_id_may_start_with_a_digit() {
    let profile = Profile::builder()
        .prefix(PrefixDecl::new("dock:"))
        .role("subject.placement")
        .build()
        .expect("a dotted role is a role segment");
    let classified = profile
        .classify("dock:subject.placement:7b")
        .expect("a dotted role and a digit-led id are both legal");
    let identifier = classified.identifier().expect("an identifier");
    assert_eq!(identifier.role().as_str(), "subject.placement");
    assert_eq!(identifier.id().as_str(), "7b");
}

#[test]
fn shape_faults_are_malformed_and_name_the_position() {
    let profile = fixture();
    // A prefix on its own is a declaration, checked before any segment: not malformed.
    assert!(profile.classify("dock:").is_ok());
    let cases = [
        ("dock::a1", 0, "an empty role segment"),
        ("dock:store", 1, "no id segment"),
        ("dock:store:", 1, "an empty id segment"),
        ("dock:store:a1:b7", 2, "one segment too many"),
        (
            "dock:Store:a1",
            0,
            "a role segment may not start with an uppercase letter",
        ),
        (
            "dock:store:A1",
            1,
            "an id segment may not start with an uppercase letter",
        ),
        (
            "dock:store:a1-",
            1,
            "an id segment may not end with a separator",
        ),
        (
            "dock:store:-a1",
            1,
            "an id segment may not start with a separator",
        ),
        (
            "dock:store:a1--b7",
            1,
            "an id segment may not carry two separators in a row",
        ),
        (
            "lane:COLD:store:a1",
            0,
            "a dialect segment may not be uppercase",
        ),
        ("lane::store:a1", 0, "an empty dialect segment"),
    ];
    for (token, position, why) in cases {
        let refusal = profile
            .classify(token)
            .expect_err(&format!("{token:?} must be refused: {why}"));
        assert_eq!(refusal.code(), "malformed", "{token:?}: {why}");
        assert_eq!(refusal.position(), Some(position), "{token:?}: {why}");
    }
}

// ported: scripts/validate_identifiers.py::classify (unregistered branch)
#[test]
fn an_unregistered_prefix_is_refused() {
    let profile = Profile::default_profile();
    let refusal = profile
        .classify("other:store:a1")
        .expect_err("other: is nobody's prefix");
    assert_eq!(refusal.code(), "unregistered_prefix");
    assert_eq!(refusal.position(), None);
    assert!(!profile.in_scope("other:store:a1"));
}

// ported: scripts/validate_identifiers.py::classify (prohibited branch)
#[test]
fn a_prohibited_prefix_is_refused_with_its_reason() {
    let profile = fixture();
    let refusal = profile
        .classify("legacy:store:a1")
        .expect_err("legacy: is prohibited");
    assert_eq!(refusal.code(), "prohibited_prefix");
    match &refusal {
        Refusal::Prohibited {
            prefix,
            replacement,
            ..
        } => {
            assert_eq!(prefix, "legacy:");
            assert_eq!(replacement.as_deref(), Some("dock:"));
        }
        other => panic!("expected a prohibition, got {other:?}"),
    }
    // A prohibited prefix is still in scope: a scanner must not skip it.
    assert!(profile.in_scope("legacy:store:a1"));
}

// ported: scripts/validate_identifiers.py::dialect_error
#[test]
fn an_undeclared_dialect_is_refused_even_though_the_grammar_admits_it() {
    let profile = fixture();
    let refusal = profile
        .classify("lane:hot:store:a1")
        .expect_err("hot is not a declared dialect");
    assert_eq!(refusal.code(), "unknown_dialect");
    assert_eq!(refusal.position(), Some(0));
    // And at the root too: a declaration is not an escape from registration.
    assert_eq!(code(&profile, "lane:hot"), "unknown_dialect");
    // The segment after a dialect-bearing prefix is read as a dialect, never as a role.
    assert_eq!(code(&profile, "lane:store:a1"), "unknown_dialect");
    // The declared ones are accepted.
    assert_eq!(code(&profile, "lane:warm:store:a1"), "ok");
}

#[test]
fn case_is_exact() {
    let profile = Profile::default_profile();
    assert_eq!(code(&profile, "diverge:Store:a1"), "malformed");
    assert_eq!(code(&profile, "diverge:store:A1"), "malformed");
    assert_eq!(code(&profile, "Diverge:store:a1"), "unregistered_prefix");
}

#[test]
fn a_value_that_is_not_printable_ascii_is_refused_before_its_shape() {
    let profile = Profile::default_profile();
    assert_eq!(code(&profile, "diverge:store:a1\u{7}"), "control_character");
    assert_eq!(code(&profile, "diverge:store:a\u{e9}"), "non_ascii");
    assert_eq!(code(&profile, ""), "empty");
    let long = format!("diverge:store:{}", "a".repeat(600));
    assert_eq!(code(&profile, &long), "name_too_long");
    let refusal = profile
        .classify("diverge:store:a1\n")
        .expect_err("a trailing newline is a control character");
    assert_eq!(refusal.code(), "control_character");
    assert_eq!(refusal.position(), None);
}

#[test]
fn a_bound_is_a_grammar_and_a_caller_may_change_it() {
    let profile = Profile::builder()
        .grammar(Grammar::with_bounds(':', 4, 16))
        .prefix(PrefixDecl::new("dock:"))
        .role("gate")
        .build()
        .expect("a shorter bound is a grammar");
    assert_eq!(code(&profile, "dock:gate:a1"), "ok");
    assert_eq!(code(&profile, "dock:gate:a1b2c"), "malformed");
}

#[test]
fn every_refusal_code_is_reachable_and_stable() {
    let profile = fixture();
    let long = format!("diverge:store:{}", "a".repeat(600));
    let cases = [
        ("", "empty"),
        ("diverge:store:a1\u{7}", "control_character"),
        ("diverge:store:a\u{e9}", "non_ascii"),
        (long.as_str(), "name_too_long"),
        ("legacy:store:a1", "prohibited_prefix"),
        ("other:store:a1", "unregistered_prefix"),
        ("diverge:store:A1", "malformed"),
        ("diverge:audit:a1", "unknown_role"),
        ("lane:hot:store:a1", "unknown_dialect"),
    ];
    let mut seen: Vec<&str> = cases
        .iter()
        .map(|(token, expected)| {
            let actual = code(&profile, token);
            assert_eq!(actual, *expected, "for {token:?}");
            actual
        })
        .collect();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), cases.len(), "the codes are distinct");
}

#[test]
fn a_refusal_renders_the_refused_value_on_one_line() {
    let profile = Profile::default_profile();
    let refusal = profile
        .classify("diverge:store:a1\t")
        .expect_err("a tab is a control character");
    let rendered = refusal.to_string();
    assert!(!rendered.contains('\t'), "the rendering stays on one line");
    assert!(rendered.contains("\\t"), "the value is quoted with escapes");
}

#[test]
fn declarations_render_their_scheme() {
    let profile = fixture();
    let classified = profile.classify("lane:cold").expect("a namespace root");
    let declaration = classified.declaration().expect("a declaration");
    let rendered = declaration.to_string();
    assert!(rendered.contains("lane:"));
    assert!(rendered.contains("cold"));
}

#[test]
fn a_refusal_is_an_error_a_caller_can_box() {
    let profile = Profile::default_profile();
    let error: Box<dyn std::error::Error> = Box::new(
        profile
            .classify("diverge:audit:a1")
            .expect_err("an undeclared role"),
    );
    assert!(error.to_string().contains("audit"));
}

#[test]
fn the_outcome_says_which_kind_it_is() {
    let profile = Profile::default_profile();
    let identifier = profile.classify("diverge:gate:b7").expect("accepted");
    assert!(matches!(identifier, Classified::Identifier(_)));
    let declaration = profile.classify("diverge").expect("a prefix mention");
    assert!(matches!(declaration, Classified::Declaration(_)));
}
