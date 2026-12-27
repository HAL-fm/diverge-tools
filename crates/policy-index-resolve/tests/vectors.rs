//! The measured vectors, pinned.
//!
//! Every case here reproduces a result measured against the reference implementation: the shipped
//! three-policy shape, an unknown id, the empty id, the falsy-id set, the sorted duplicate order,
//! the ignored extensions, the nested source, case sensitivity, the whitespace id, the integer and
//! boolean ids, the list and scalar roots, and a repeated key inside one document.

mod support;

use policy_index_resolve::{Finding, IgnoredReason, PolicyDocument, Refusal, Value, build};
use support::{doc, text};

fn code(refusal: &Refusal) -> &'static str {
    refusal.code()
}

#[test]
fn declared_id_resolves_with_the_flag_true() {
    let index = build(&support::shipped(), "gamma").expect("shipped policies");
    let resolution = index.resolve("beta").expect("beta is declared");
    assert!(resolution.resolved());
    assert_eq!(resolution.source(), "beta.yaml");
}

#[test]
fn unknown_id_falls_back_with_the_flag_false() {
    let index = build(&support::shipped(), "gamma").expect("shipped policies");
    let resolution = index.resolve("does-not-exist").expect("gamma is present");
    assert!(!resolution.resolved());
    assert_eq!(resolution.source(), "gamma.yaml");
    assert_eq!(resolution.id(), "gamma");
    assert_eq!(resolution.requested(), "does-not-exist");
}

#[test]
fn empty_requested_id_falls_back() {
    let index = build(&support::shipped(), "gamma").expect("shipped policies");
    let resolution = index.resolve("").expect("gamma is present");
    assert!(!resolution.resolved());
    assert_eq!(resolution.source(), "gamma.yaml");
    assert_eq!(resolution.requested(), "");
}

#[test]
fn strict_load_of_an_unknown_id_refuses_to_fall_back() {
    let index = build(&support::shipped(), "gamma").expect("shipped policies");
    let refusal = index
        .load("does-not-exist", true)
        .expect_err("strict refuses");
    assert_eq!(code(&refusal), "strict_fallback");
}

#[test]
fn non_strict_load_of_an_unknown_id_returns_the_fallback_document() {
    let index = build(&support::shipped(), "gamma").expect("shipped policies");
    let resolution = index
        .load("does-not-exist", false)
        .expect("gamma is present");
    assert!(!resolution.resolved());
    assert_eq!(resolution.requested(), "does-not-exist");
    assert_eq!(
        resolution.document().root().get("tenant_id"),
        Some(&Value::text("gamma")),
        "the document carries the fallback's own declared id"
    );
}

#[test]
fn strict_load_of_a_declared_id_returns_that_document() {
    let index = build(&support::shipped(), "gamma").expect("shipped policies");
    let resolution = index.load("beta", true).expect("beta is declared");
    assert!(resolution.resolved());
    assert_eq!(resolution.id(), "beta");
}

#[test]
fn a_declared_id_wins_over_the_filename() {
    let documents = vec![doc("other.yaml", vec![("tenant_id", text("beta"))])];
    let index = build(&documents, "beta").expect("one policy");
    assert_eq!(index.ids(), ["beta"]);
    let resolution = index.resolve("beta").expect("declared");
    assert!(resolution.resolved());
    assert_eq!(resolution.source(), "other.yaml");
    assert!(
        index
            .findings()
            .iter()
            .any(|finding| finding.code() == "filename_mismatch"),
        "the mismatch is reported, not only logged"
    );
}

#[test]
fn a_filename_stem_is_not_an_id() {
    let documents = vec![doc("other.yaml", vec![("tenant_id", text("beta"))])];
    let index = build(&documents, "gamma").expect("one policy and a missing fallback");
    let refusal = index
        .resolve("other")
        .expect_err("no policy declares the stem");
    assert_eq!(code(&refusal), "no_policy_and_no_fallback");
}

#[test]
fn every_falsy_id_is_a_refusal_with_its_own_code() {
    let cases = [
        (
            "a missing field",
            doc("a.yaml", vec![("silenced", Value::boolean(true))]),
            "id_missing",
        ),
        (
            "an empty file",
            PolicyDocument::empty("a.yaml"),
            "id_missing",
        ),
        (
            "a comment-only file",
            PolicyDocument::empty("a.yaml"),
            "id_missing",
        ),
        (
            "tenant_id: null",
            doc("a.yaml", vec![("tenant_id", Value::Null)]),
            "id_not_text",
        ),
        (
            "tenant_id: \"\"",
            doc("a.yaml", vec![("tenant_id", text(""))]),
            "id_empty",
        ),
        (
            "tenant_id: false",
            doc("a.yaml", vec![("tenant_id", Value::boolean(false))]),
            "id_not_text",
        ),
        (
            "tenant_id: 0",
            doc("a.yaml", vec![("tenant_id", Value::integer(0))]),
            "id_not_text",
        ),
    ];
    for (label, document, expected) in cases {
        let refusal = build(&[document], "gamma").expect_err(label);
        assert_eq!(code(&refusal), expected, "case: {label}");
    }
    // The reference raised the same error for all seven; the refusal is kept and the code says
    // which of the three faults it is.
}

#[test]
fn a_duplicate_id_names_both_sources_in_sorted_order() {
    let documents = vec![
        doc("b.yaml", vec![("tenant_id", text("x"))]),
        doc("a.yaml", vec![("tenant_id", text("x"))]),
    ];
    let refusal = build(&documents, "gamma").expect_err("ambiguous");
    match refusal {
        Refusal::DuplicateId { id, first, second } => {
            assert_eq!(id, "x");
            assert_eq!(first, "a.yaml", "sorted order, not arrival order");
            assert_eq!(second, "b.yaml");
        }
        other => panic!("expected duplicate_id, got {other}"),
    }
}

#[test]
fn a_duplicate_of_three_sources_is_named_in_sorted_order() {
    let documents = vec![
        doc("z.yaml", vec![("tenant_id", text("d"))]),
        doc("m.yaml", vec![("tenant_id", text("d"))]),
        doc("a.yaml", vec![("tenant_id", text("d"))]),
    ];
    let refusal = build(&documents, "gamma").expect_err("ambiguous");
    match refusal {
        Refusal::DuplicateId { first, second, .. } => {
            assert_eq!(first, "a.yaml");
            assert_eq!(second, "m.yaml");
        }
        other => panic!("expected duplicate_id, got {other}"),
    }
}

#[test]
fn a_missing_fallback_refuses_the_unknown_id_and_the_fallback_id() {
    let documents = vec![doc("a.yaml", vec![("tenant_id", text("x"))])];
    let index = build(&documents, "gamma").expect("one policy");
    for requested in ["zzz", "gamma"] {
        let refusal = index.resolve(requested).expect_err("no fallback policy");
        assert_eq!(code(&refusal), "no_policy_and_no_fallback");
        match refusal {
            Refusal::NoPolicyAndNoFallback {
                requested,
                fallback,
            } => {
                assert_eq!(fallback, "gamma");
                assert!(!requested.is_empty());
            }
            other => panic!("expected no_policy_and_no_fallback, got {other}"),
        }
    }
}

#[test]
fn the_fallback_resolves_itself_as_a_normal_hit() {
    let index = build(&support::shipped(), "gamma").expect("shipped policies");
    let resolution = index.resolve("gamma").expect("gamma is declared");
    assert!(resolution.resolved());
    assert_eq!(resolution.source(), "gamma.yaml");
}

#[test]
fn a_yml_extension_is_ignored_and_reported() {
    let documents = vec![
        doc("x.yml", vec![("tenant_id", text("x"))]),
        doc("gamma.yaml", vec![("tenant_id", text("gamma"))]),
    ];
    let index = build(&documents, "gamma").expect("one selected policy");
    assert_eq!(index.ids(), ["gamma"]);
    assert_eq!(
        index.findings(),
        [Finding::IgnoredSource {
            source: "x.yml".to_owned(),
            reason: IgnoredReason::NotYaml,
        }]
    );
    let resolution = index.resolve("x").expect("gamma is present");
    assert!(!resolution.resolved(), "the skipped policy cannot answer");
    assert_eq!(resolution.source(), "gamma.yaml");
}

#[test]
fn an_uppercase_extension_is_ignored_and_reported() {
    let documents = vec![
        doc("x.YAML", vec![("tenant_id", text("x"))]),
        doc("gamma.yaml", vec![("tenant_id", text("gamma"))]),
    ];
    let index = build(&documents, "gamma").expect("one selected policy");
    assert_eq!(index.ids(), ["gamma"]);
    assert_eq!(index.findings()[0].code(), "ignored_source");
}

#[test]
fn a_nested_source_is_ignored_and_reported() {
    let documents = vec![
        doc("sub/z.yaml", vec![("tenant_id", text("z"))]),
        doc("gamma.yaml", vec![("tenant_id", text("gamma"))]),
    ];
    let index = build(&documents, "gamma").expect("one selected policy");
    assert_eq!(index.ids(), ["gamma"]);
    assert_eq!(
        index.findings(),
        [Finding::IgnoredSource {
            source: "sub/z.yaml".to_owned(),
            reason: IgnoredReason::NotTopLevel,
        }]
    );
    let resolution = index.resolve("z").expect("gamma is present");
    assert!(!resolution.resolved());
}

#[test]
fn ids_are_case_sensitive() {
    let documents = vec![
        doc("A.yaml", vec![("tenant_id", text("Alpha"))]),
        doc("gamma.yaml", vec![("tenant_id", text("gamma"))]),
    ];
    let index = build(&documents, "gamma").expect("two policies");
    assert_eq!(index.ids(), ["Alpha", "gamma"]);
    let resolution = index.resolve("alpha").expect("gamma is present");
    assert!(!resolution.resolved(), "alpha is not Alpha");
}

#[test]
fn ids_are_not_trimmed() {
    let documents = vec![
        doc("a.yaml", vec![("tenant_id", text(" "))]),
        doc("gamma.yaml", vec![("tenant_id", text("gamma"))]),
    ];
    let index = build(&documents, "gamma").expect("two policies");
    let resolution = index.resolve(" ").expect("the space is the id");
    assert!(resolution.resolved());
    assert_eq!(resolution.source(), "a.yaml");
}

#[test]
fn an_integer_id_is_refused_so_a_text_lookup_cannot_miss_it() {
    let documents = vec![doc("a.yaml", vec![("tenant_id", Value::integer(7))])];
    let refusal = build(&documents, "gamma").expect_err("an id is text");
    assert_eq!(code(&refusal), "id_not_text");
    match refusal {
        Refusal::IdNotText { source, found } => {
            assert_eq!(source, "a.yaml");
            assert_eq!(found, "integer");
        }
        other => panic!("expected id_not_text, got {other}"),
    }
}

#[test]
fn a_boolean_id_is_refused_with_its_type() {
    let documents = vec![doc("a.yaml", vec![("tenant_id", Value::boolean(true))])];
    let refusal = build(&documents, "gamma").expect_err("an id is text");
    match refusal {
        Refusal::IdNotText { found, .. } => assert_eq!(found, "boolean"),
        other => panic!("expected id_not_text, got {other}"),
    }
}

#[test]
fn a_list_root_is_a_typed_refusal_naming_its_source() {
    let root = Value::sequence(vec![text("one"), text("two")]);
    let refusal =
        build(&[PolicyDocument::new("a.yaml", root)], "gamma").expect_err("a list is not a policy");
    assert_eq!(code(&refusal), "document_not_mapping");
    match refusal {
        Refusal::DocumentNotMapping { source } => assert_eq!(source, "a.yaml"),
        other => panic!("expected document_not_mapping, got {other}"),
    }
}

#[test]
fn a_scalar_root_is_a_typed_refusal_naming_its_source() {
    let refusal = build(
        &[PolicyDocument::new("a.yaml", text("just a scalar"))],
        "gamma",
    )
    .expect_err("a scalar is not a policy");
    assert_eq!(code(&refusal), "document_not_mapping");
}

#[test]
fn a_falsy_root_is_read_as_an_empty_document() {
    let roots = [
        Value::Null,
        Value::boolean(false),
        Value::integer(0),
        Value::sequence(Vec::new()),
        Value::mapping(Vec::<(String, Value)>::new()),
    ];
    for root in roots {
        let refusal = build(&[PolicyDocument::new("a.yaml", root)], "gamma")
            .expect_err("an empty document declares no id");
        assert_eq!(code(&refusal), "id_missing");
    }
}

#[test]
fn a_repeated_tenant_id_uses_the_last_value() {
    let documents = vec![
        doc(
            "a.yaml",
            vec![("tenant_id", text("alpha")), ("tenant_id", text("beta"))],
        ),
        doc("gamma.yaml", vec![("tenant_id", text("gamma"))]),
    ];
    let index = build(&documents, "gamma").expect("two policies");
    assert_eq!(index.ids(), ["beta", "gamma"]);
    assert!(!index.resolve("alpha").expect("gamma is present").resolved());
    assert!(index.resolve("beta").expect("declared").resolved());
}

#[test]
fn a_repeated_source_name_is_refused() {
    let documents = vec![
        doc("a.yaml", vec![("tenant_id", text("alpha"))]),
        doc("a.yaml", vec![("tenant_id", text("beta"))]),
    ];
    let refusal = build(&documents, "gamma").expect_err("one name, two documents");
    assert_eq!(code(&refusal), "duplicate_source");
}

#[test]
fn an_unnamed_source_and_an_empty_fallback_are_refused() {
    let unnamed = build(&[doc("", vec![("tenant_id", text("alpha"))])], "gamma")
        .expect_err("a source needs a name");
    assert_eq!(code(&unnamed), "source_unnamed");

    let no_fallback = build(&support::shipped(), "").expect_err("a fallback needs an id");
    assert_eq!(code(&no_fallback), "fallback_unnamed");
}
