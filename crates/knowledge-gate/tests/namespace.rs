//! The declared namespace: what resolves inside it, and what does not.

mod support;

use knowledge_gate::{Error, Location, Namespace, Reference, ReferenceKind, Scope};

#[test]
fn a_reference_inside_the_prefix_is_namespaced() {
    let namespace = support::namespace();
    assert!(namespace.accepts("urn:example:docs:doc-1"));
    assert_eq!(
        namespace.prefix_for("urn:example:docs:doc-1"),
        Some("urn:example:docs:")
    );
    assert_eq!(namespace.len(), 1);
    assert!(!namespace.is_empty());
}

#[test]
fn a_reference_outside_the_prefix_is_refused() {
    let namespace = support::namespace();
    let location = support::location();
    let error = Reference::check(
        "https://elsewhere.example/doc",
        ReferenceKind::Inline,
        7,
        &namespace,
        &location,
    )
    .expect_err("an external reference");
    assert_eq!(error.code(), "namespace_violation");
    assert_eq!(
        error,
        Error::NamespaceViolation {
            line: 7,
            target: "https://elsewhere.example/doc".to_owned(),
            declared: "urn:example:docs:".to_owned(),
        }
    );
}

#[test]
fn a_neighbouring_prefix_is_not_inside_the_namespace() {
    let namespace = support::namespace();
    assert!(!namespace.accepts("urn:example:docs-archive:doc-1"));
    assert!(!namespace.accepts("urn:example:doc:doc-1"));
    assert!(!namespace.accepts("urn:example:docs:"));
    assert!(!namespace.accepts("docs:doc-1"));
}

#[test]
fn a_namespace_may_declare_several_prefixes() {
    let namespace =
        Namespace::new(["urn:example:docs:", "https://example.test/docs/"]).expect("two prefixes");
    assert_eq!(namespace.len(), 2);
    assert!(namespace.accepts("https://example.test/docs/a.md"));
    assert!(namespace.accepts("urn:example:docs:a"));
    assert!(!namespace.accepts("https://example.test/other/a.md"));
}

#[test]
fn a_namespace_with_no_prefix_is_refused() {
    assert_eq!(
        Namespace::new(Vec::<String>::new())
            .expect_err("an empty namespace")
            .code(),
        "invalid_namespace"
    );
}

#[test]
fn a_prefix_must_be_a_token_that_ends_at_a_separator() {
    for prefix in [
        "",
        " urn:example:docs:",
        "urn:example:docs: ",
        "urn:example docs:",
    ] {
        assert_eq!(
            Namespace::single(prefix).expect_err("a bad prefix").code(),
            "invalid_namespace",
            "{prefix:?} should be refused"
        );
    }
    for prefix in ["urn:example", "doc", "urn:example:docs"] {
        assert_eq!(
            Namespace::single(prefix)
                .expect_err("an ambiguous boundary")
                .code(),
            "invalid_namespace",
            "{prefix:?} should be refused"
        );
    }
}

#[test]
fn a_prefix_declared_twice_is_refused() {
    assert_eq!(
        Namespace::new(["urn:example:docs:", "urn:example:docs:"])
            .expect_err("a duplicate prefix")
            .code(),
        "invalid_namespace"
    );
}

#[test]
fn a_fragment_is_not_namespace_checked() {
    let namespace = support::namespace();
    let location = support::location();
    let reference = Reference::check("#scope", ReferenceKind::Inline, 3, &namespace, &location)
        .expect("a fragment");
    assert_eq!(reference.scope, Scope::Fragment);
    assert_eq!(reference.scope.as_str(), "fragment");
}

#[test]
fn a_relative_path_is_checked_by_the_repository_rule_instead() {
    let namespace = support::namespace();
    let location = support::location();
    let reference = Reference::check(
        "../index.md",
        ReferenceKind::Definition,
        4,
        &namespace,
        &location,
    )
    .expect("a sibling document");
    assert_eq!(reference.scope, Scope::InRepository);
    assert_eq!(reference.kind, ReferenceKind::Definition);
}

#[test]
fn a_location_is_a_repository_relative_file_path() {
    let location = support::location();
    assert_eq!(location.path(), "docs/policy/retention.md");
    assert_eq!(
        location.directory(),
        ["docs".to_owned(), "policy".to_owned()]
    );
    assert_eq!(location.segments().len(), 3);
    assert_eq!(
        Location::new("docs/policy/retention.md"),
        Ok(support::location())
    );
}

#[test]
fn a_location_that_is_not_a_repository_relative_file_is_refused() {
    for path in [
        "",
        "/docs/a.md",
        "docs/",
        "docs//a.md",
        "./a.md",
        "docs/../a.md",
        "docs/a b.md",
        "docs/a.md/",
    ] {
        assert_eq!(
            Location::new(path).expect_err("a bad location").code(),
            "invalid_location",
            "{path:?} should be refused"
        );
    }
}

#[test]
fn the_kind_of_a_reference_is_recorded() {
    assert_eq!(ReferenceKind::ALL.len(), 4);
    for kind in ReferenceKind::ALL {
        assert_eq!(kind.to_string(), kind.as_str());
    }
    assert_eq!(Scope::ALL.len(), 3);
    for scope in Scope::ALL {
        assert_eq!(scope.to_string(), scope.as_str());
    }
}
