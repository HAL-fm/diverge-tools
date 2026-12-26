//! The gate end to end: the schema and the namespace as data, and one decision per document.

mod support;

use knowledge_gate::{Gate, KeyDecl, Kind, Location, Namespace, ReferenceKind, Schema, Scope};

/// The gate over the fixture data.
fn gate() -> (Schema, Namespace, Location) {
    (support::schema(), support::namespace(), support::location())
}

#[test]
fn accepts_a_document_that_satisfies_every_rule() {
    let (schema, namespace, location) = gate();
    let accepted = Gate::new(&schema, &namespace)
        .check(&location, support::DOCUMENT)
        .expect("the fixture document");
    assert_eq!(accepted.fields().text("title"), Ok("Retention policy"));
    assert_eq!(accepted.fields().integer("revision"), Ok(3));
    assert_eq!(
        accepted.fields().texts("cites"),
        Ok(&["urn:example:docs:doc-2".to_owned()][..])
    );
    let kinds: Vec<ReferenceKind> = accepted
        .references()
        .iter()
        .map(|reference| reference.kind)
        .collect();
    assert_eq!(
        kinds,
        [
            ReferenceKind::Field,
            ReferenceKind::Field,
            ReferenceKind::Inline,
            ReferenceKind::Inline,
        ]
    );
    let lines: Vec<usize> = accepted
        .references()
        .iter()
        .map(|reference| reference.line)
        .collect();
    assert_eq!(lines, [3, 8, 14, 14]);
    assert_eq!(accepted.references()[0].scope, Scope::Namespaced);
    assert_eq!(accepted.references()[2].scope, Scope::InRepository);
    assert!(accepted.body().starts_with("\n# Retention policy"));
}

#[test]
fn refuses_a_document_that_does_not_open_with_a_block() {
    let (schema, namespace, location) = gate();
    let error = Gate::new(&schema, &namespace)
        .check(&location, "# A title\n\nSome prose.\n")
        .expect_err("no frontmatter");
    assert_eq!(error.code(), "missing_frontmatter");
}

#[test]
fn refuses_a_document_that_omits_a_required_key() {
    let (schema, namespace, location) = gate();
    let error = Gate::new(&schema, &namespace)
        .check(&location, "---\ntitle: A\n---\n\nbody\n")
        .expect_err("owner is required");
    assert_eq!(error.code(), "missing_field");
}

#[test]
fn refuses_a_reference_field_outside_the_namespace() {
    let (schema, namespace, location) = gate();
    let document = "---\ntitle: A\nowner: https://elsewhere.example/team\n---\n\nbody\n";
    let error = Gate::new(&schema, &namespace)
        .check(&location, document)
        .expect_err("an external owner");
    assert_eq!(error.code(), "namespace_violation");
    match error {
        knowledge_gate::Error::NamespaceViolation { line, target, .. } => {
            assert_eq!(line, 3);
            assert_eq!(target, "https://elsewhere.example/team");
        }
        other => panic!("expected a namespace violation, found {other:?}"),
    }
}

#[test]
fn refuses_a_cross_repository_link_in_the_body() {
    let (schema, namespace, location) = gate();
    let document = support::document_with("\n[out](../../../elsewhere/file.md)\n");
    let error = Gate::new(&schema, &namespace)
        .check(&location, &document)
        .expect_err("a cross-repo link");
    assert_eq!(error.code(), "cross_repo_link");
}

#[test]
fn the_schema_is_data_so_the_same_document_is_judged_two_ways() {
    let (_, namespace, location) = gate();
    let narrow = Schema::new(vec![
        KeyDecl::required("title", Kind::Text),
        KeyDecl::required("owner", Kind::Reference),
    ])
    .expect("a narrow schema");
    let wide = Schema::new(vec![
        KeyDecl::required("title", Kind::Text),
        KeyDecl::optional("owner", Kind::Reference),
        KeyDecl::required("status", Kind::Text),
    ])
    .expect("a wider schema");
    let document = "---\ntitle: A\nowner: urn:example:docs:team/records\n---\n\nbody\n";
    assert!(
        Gate::new(&narrow, &namespace)
            .check(&location, document)
            .is_ok()
    );
    let error = Gate::new(&wide, &namespace)
        .check(&location, document)
        .expect_err("status is required by this schema");
    assert_eq!(error.code(), "missing_field");
    assert_eq!(
        error,
        knowledge_gate::Error::MissingField {
            key: "status".to_owned()
        }
    );
}

#[test]
fn the_namespace_is_data_so_the_same_document_is_judged_two_ways() {
    let (schema, _, location) = gate();
    let document = "---\ntitle: A\nowner: urn:example:docs:team/records\n---\n\nbody\n";
    let inside = Namespace::single("urn:example:docs:").expect("a prefix");
    let outside = Namespace::single("urn:example:other:").expect("another prefix");
    assert!(
        Gate::new(&schema, &inside)
            .check(&location, document)
            .is_ok()
    );
    assert_eq!(
        Gate::new(&schema, &outside)
            .check(&location, document)
            .expect_err("the owner is outside this namespace")
            .code(),
        "namespace_violation"
    );
}

#[test]
fn the_same_document_judged_twice_gives_the_same_answer() {
    let (schema, namespace, location) = gate();
    let gate = Gate::new(&schema, &namespace);
    let first = gate.check(&location, support::DOCUMENT).expect("accepted");
    let second = gate.check(&location, support::DOCUMENT).expect("accepted");
    assert_eq!(first, second);
}

#[test]
fn every_reference_kind_is_checked_including_the_fields() {
    let (schema, namespace, location) = gate();
    let document = "---\ntitle: A\nowner: urn:example:docs:team/records\ncites:\n  - \
                    urn:example:docs:doc-1\n  - ../../../elsewhere/file.md\n---\n\nbody\n";
    let error = Gate::new(&schema, &namespace)
        .check(&location, document)
        .expect_err("the second citation leaves the repository");
    assert_eq!(error.code(), "cross_repo_link");
    match error {
        knowledge_gate::Error::CrossRepoLink { line, target, .. } => {
            assert_eq!(line, 6);
            assert_eq!(target, "../../../elsewhere/file.md");
        }
        other => panic!("expected a cross-repo link, found {other:?}"),
    }
}

#[test]
fn the_gate_hands_back_the_data_it_was_built_with() {
    let (schema, namespace, _) = gate();
    let gate = Gate::new(&schema, &namespace);
    assert_eq!(gate.schema().len(), 6);
    assert_eq!(
        gate.namespace().prefixes(),
        ["urn:example:docs:".to_owned()]
    );
}

#[test]
fn an_ordinary_document_with_one_field_reference_is_accepted() {
    let (schema, namespace, location) = gate();
    let accepted = Gate::new(&schema, &namespace)
        .check(
            &location,
            "---\ntitle: A\nowner: urn:example:docs:team/records\n---\n\nProse only.\n",
        )
        .expect("a document with no links");
    assert_eq!(accepted.references().len(), 1);
    assert_eq!(accepted.references()[0].kind, ReferenceKind::Field);
    assert_eq!(
        accepted.references()[0].target,
        "urn:example:docs:team/records"
    );
    assert_eq!(accepted.fields().len(), 2);
}
