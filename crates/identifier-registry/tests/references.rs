//! Cross-reference rules: by role, sorted, and never arrival-ordered.
//!
//! Ported from `// ported: scripts/validate_identifiers.py::check_declared_fields` for the shape of
//! the check (a declared field holds a canonical identifier or is a finding) and from
//! `// ported: orchestrator/hooks/identifier_gate.py::_check_declared_fields` for the bare-name
//! distinction. The vocabulary is invented: `dock:` and `lane:` are made-up prefixes.

use identifier_registry::{
    CrossReferenceRule, Finding, Identifier, PrefixDecl, Profile, ProhibitedDecl, ReferenceDoc,
};

fn fixture() -> Profile {
    Profile::builder()
        .prefix(PrefixDecl::new("dock:"))
        .prefix(PrefixDecl::new("lane:").dialects(&["cold", "warm"]))
        .role("store")
        .role("reader")
        .role("gate")
        .prohibit(ProhibitedDecl::new("legacy:", "retired scheme"))
        .rule(CrossReferenceRule::new("owner", &["store"]))
        .rule(CrossReferenceRule::new("witness", &["reader", "gate"]).optional())
        .rule(
            CrossReferenceRule::new("note", &["gate"])
                .optional()
                .warning(),
        )
        .build()
        .expect("the fixture profile must build")
}

fn target(token: &str) -> Identifier {
    let profile = fixture();
    let identifier = profile
        .classify(token)
        .expect("the target must classify")
        .identifier()
        .cloned();
    identifier.expect("a target is an identifier, not a declaration")
}

fn codes(findings: &[Finding]) -> Vec<&'static str> {
    findings.iter().map(Finding::code).collect()
}

#[test]
fn a_permitted_reference_is_clean() {
    let profile = fixture();
    let doc = ReferenceDoc::new().with_field("owner", &["dock:store:a1"]);
    assert!(profile.check_references(&doc).is_empty());

    // A dialect-bearing prefix works the same way: the role decides, not the prefix.
    let doc = ReferenceDoc::new().with_field("owner", &["lane:cold:store:b7"]);
    assert!(profile.check_references(&doc).is_empty());
}

#[test]
fn a_reference_of_the_wrong_role_is_a_finding() {
    let profile = fixture();
    let doc = ReferenceDoc::new().with_field("owner", &["dock:reader:b7"]);
    let findings = profile.check_references(&doc);
    assert_eq!(codes(&findings), ["wrong_role"]);
    assert_eq!(findings[0].field(), "owner");
    assert_eq!(findings[0].value(), "dock:reader:b7");
    assert!(findings[0].severity().is_error());
}

// ported: orchestrator/hooks/identifier_gate.py::_check_declared_fields (a bare slug)
#[test]
fn a_bare_name_with_no_prefix_is_bare_slug() {
    let profile = fixture();
    let doc = ReferenceDoc::new().with_field("owner", &["gate-a1"]);
    let findings = profile.check_references(&doc);
    assert_eq!(codes(&findings), ["bare_slug"]);
}

#[test]
fn a_reference_that_does_not_classify_is_dangling() {
    let profile = fixture();
    for value in [
        "other:store:a1",
        "dock:store:A1",
        "dock:audit:a1",
        "lane:hot:store:a1",
        "legacy:store:a1",
        "dock",
        "store",
    ] {
        let doc = ReferenceDoc::new().with_field("owner", &[value]);
        let findings = profile.check_references(&doc);
        assert_eq!(codes(&findings), ["dangling"], "for {value:?}");
    }
}

#[test]
fn a_required_field_that_is_absent_is_missing() {
    let profile = fixture();
    let doc = ReferenceDoc::new();
    let findings = profile.check_references(&doc);
    assert_eq!(codes(&findings), ["missing"]);
    assert_eq!(findings[0].field(), "owner");
    assert_eq!(findings[0].value(), "");
    // The optional fields say nothing when they are absent.
    assert!(findings.iter().all(|finding| finding.field() == "owner"));
}

#[test]
fn an_empty_value_is_not_an_identifier() {
    let profile = fixture();
    let doc = ReferenceDoc::new()
        .with_field("owner", &[""])
        .with_field("witness", &[""]);
    let findings = profile.check_references(&doc);
    let fields: Vec<&str> = findings.iter().map(Finding::field).collect();
    assert_eq!(fields, ["owner", "witness"]);
    assert_eq!(codes(&findings), ["missing", "missing"]);
}

#[test]
fn a_permitted_identifier_that_names_no_target_is_unresolved() {
    let profile = fixture();
    let targets = [target("dock:store:a1")];
    let resolved = ReferenceDoc::new().with_field("owner", &["dock:store:a1"]);
    assert!(
        profile
            .check_references_against(&resolved, &targets)
            .is_empty()
    );

    let nowhere = ReferenceDoc::new().with_field("owner", &["dock:store:b7"]);
    let findings = profile.check_references_against(&nowhere, &targets);
    assert_eq!(codes(&findings), ["unresolved"]);
    assert_eq!(findings[0].value(), "dock:store:b7");
}

#[test]
fn an_empty_target_set_resolves_nothing() {
    let profile = fixture();
    let doc = ReferenceDoc::new().with_field("owner", &["dock:store:a1"]);
    let findings = profile.check_references_against(&doc, &[]);
    assert_eq!(codes(&findings), ["unresolved"]);
}

#[test]
fn a_finding_about_shape_outranks_a_finding_about_identity() {
    let profile = fixture();
    let targets = [target("dock:store:a1")];
    // A wrong role is reported as a wrong role even when no target would match it either.
    let doc = ReferenceDoc::new().with_field("owner", &["dock:reader:b7"]);
    let findings = profile.check_references_against(&doc, &targets);
    assert_eq!(codes(&findings), ["wrong_role"]);
}

#[test]
fn findings_are_sorted_by_field_then_value_and_duplicates_collapse() {
    let profile = fixture();
    let doc = ReferenceDoc::new()
        .with_field(
            "witness",
            &["dock:gate:a9", "dock:store:a1", "dock:gate:a9"],
        )
        .with_field("owner", &["dock:reader:b7", "dock:reader:a1"]);
    let findings = profile.check_references(&doc);
    let rendered: Vec<(&str, &str)> = findings
        .iter()
        .map(|finding| (finding.field(), finding.value()))
        .collect();
    assert_eq!(
        rendered,
        [
            ("owner", "dock:reader:a1"),
            ("owner", "dock:reader:b7"),
            ("witness", "dock:store:a1"),
        ]
    );
    // `dock:store:a1` appears twice in the document but is one finding: same field, value and code.
    assert_eq!(codes(&findings), ["wrong_role", "wrong_role", "wrong_role"]);
}

#[test]
fn the_severity_is_the_rules_and_never_the_crates() {
    let profile = fixture();
    let doc = ReferenceDoc::new()
        .with_field("owner", &["dock:store:a1"])
        .with_field("note", &["gate-a1"]);
    let findings = profile.check_references(&doc);
    assert_eq!(codes(&findings), ["bare_slug"]);
    assert!(!findings[0].severity().is_error());
    assert_eq!(findings[0].severity().as_str(), "warning");
}

#[test]
fn a_finding_renders_on_one_line_with_its_field_and_value() {
    let profile = fixture();
    let doc = ReferenceDoc::new().with_field("owner", &["dock:reader:b7"]);
    let findings = profile.check_references(&doc);
    let rendered = findings[0].to_string();
    assert!(rendered.starts_with("error: owner: "));
    assert!(rendered.contains("dock:reader:b7"));
    assert!(!rendered.contains('\n'));
}

#[test]
fn a_profile_with_no_rules_reports_nothing() {
    let profile = Profile::default_profile();
    let doc = ReferenceDoc::new()
        .with_field("owner", &["nonsense"])
        .with_field("witness", &[]);
    assert!(profile.check_references(&doc).is_empty());
}

#[test]
fn a_field_declared_twice_in_a_document_is_one_field() {
    let profile = fixture();
    let mut doc = ReferenceDoc::new();
    doc.push("owner", &["dock:store:a1"]);
    doc.push("owner", &["dock:reader:b7"]);
    assert_eq!(doc.fields().len(), 1);
    assert_eq!(doc.fields()[0].values().len(), 2);
    let findings = profile.check_references(&doc);
    assert_eq!(codes(&findings), ["wrong_role"]);
    assert_eq!(findings[0].value(), "dock:reader:b7");
}

#[test]
fn a_target_from_another_prefix_does_not_resolve() {
    let profile = fixture();
    let other = Profile::default_profile();
    let foreign = other
        .classify("diverge:store:a1")
        .expect("the default profile accepts its own shape")
        .identifier()
        .cloned()
        .expect("an identifier");
    let doc = ReferenceDoc::new().with_field("owner", &["diverge:store:a1"]);
    // The value does not classify under this profile at all, so it is dangling before targets
    // are consulted.
    let findings = profile.check_references_against(&doc, &[foreign]);
    assert_eq!(codes(&findings), ["dangling"]);
}
