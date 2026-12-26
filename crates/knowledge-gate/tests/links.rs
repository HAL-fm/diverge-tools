//! Links in the body: what is scanned, what is skipped, and where a target may point.
//!
//! The schema here declares no reference field, so every reference these tests see came from the
//! body. A reference field is exercised in `gate.rs`.

mod support;

use knowledge_gate::{Accepted, Error, Gate, KeyDecl, Kind, ReferenceKind, Schema, Scope};

/// A document with a minimal block and the body under test.
fn document(body: &str) -> String {
    format!("---\ntitle: A\n---\n{body}")
}

/// Judge a body inside a document that satisfies everything except the rule under test.
fn check(body: &str) -> Result<Accepted, Error> {
    let schema = Schema::new(vec![KeyDecl::required("title", Kind::Text)]).expect("a schema");
    let namespace = support::namespace();
    let location = support::location();
    Gate::new(&schema, &namespace).check(&location, &document(body))
}

/// The targets of the references a body makes.
fn targets(body: &str) -> Vec<String> {
    check(body)
        .expect("the body is acceptable")
        .references()
        .iter()
        .map(|reference| reference.target.clone())
        .collect()
}

#[test]
fn a_relative_target_inside_the_repository_is_accepted() {
    let accepted = check("See [a](./a.md), [b](../b.md), [c](../../c.md) and [d](/docs/d.md).\n")
        .expect("siblings and root paths");
    assert_eq!(accepted.references().len(), 4);
    assert!(
        accepted
            .references()
            .iter()
            .all(|reference| reference.scope == Scope::InRepository)
    );
    assert_eq!(accepted.references()[0].line, 4);
}

#[test]
fn a_fragment_is_accepted_without_a_repository_check() {
    let accepted = check("See [scope](#scope).\n").expect("a fragment");
    assert_eq!(accepted.references().len(), 1);
    assert_eq!(accepted.references()[0].scope, Scope::Fragment);
    assert_eq!(accepted.references()[0].target, "#scope");
}

#[test]
fn a_relative_target_that_walks_above_the_root_is_refused() {
    let error =
        check("a line\n[out](../../../elsewhere/file.md)\n").expect_err("a cross-repo link");
    assert_eq!(error.code(), "cross_repo_link");
    assert_eq!(
        error,
        Error::CrossRepoLink {
            line: 5,
            target: "../../../elsewhere/file.md".to_owned(),
            location: "docs/policy/retention.md".to_owned(),
        }
    );
}

#[test]
fn a_root_relative_target_that_walks_above_the_root_is_refused() {
    let error = check("[out](/../file.md)\n").expect_err("a cross-repo link");
    assert_eq!(error.code(), "cross_repo_link");
}

#[test]
fn a_link_in_a_fenced_block_is_not_a_reference() {
    let body = "```
[out](https://elsewhere.example/file.md)
```

See [in](../a.md).
";
    assert_eq!(targets(body), ["../a.md"]);
}

#[test]
fn a_link_in_a_tilde_fenced_block_is_not_a_reference() {
    let body = "~~~text
[out](https://elsewhere.example/file.md)
~~~

See [in](../a.md).
";
    assert_eq!(targets(body), ["../a.md"]);
}

#[test]
fn an_unclosed_fence_hides_everything_after_it() {
    let body = "```text
[out](https://elsewhere.example/file.md)
";
    assert!(targets(body).is_empty());
}

#[test]
fn a_link_in_an_inline_code_span_is_not_a_reference() {
    let body = "The form `[out](https://elsewhere.example/file.md)` is not a link.\n";
    assert!(targets(body).is_empty());
}

#[test]
fn a_definition_is_checked_like_any_other_reference() {
    let error = check("[ref]: ../../../elsewhere/file.md\n").expect_err("a cross-repo definition");
    assert_eq!(error.code(), "cross_repo_link");
    assert_eq!(targets("[ref]: ../a.md\n"), ["../a.md"]);
}

#[test]
fn an_autolink_is_checked() {
    let error = check("<https://elsewhere.example/file.md>\n").expect_err("an external autolink");
    assert_eq!(error.code(), "namespace_violation");
    let accepted = check("<urn:example:docs:doc-7>\n").expect("a namespaced autolink");
    assert_eq!(accepted.references().len(), 1);
    assert_eq!(accepted.references()[0].scope, Scope::Namespaced);
    assert_eq!(accepted.references()[0].kind, ReferenceKind::Autolink);
}

#[test]
fn a_title_is_not_part_of_the_target() {
    assert_eq!(targets("[a](../a.md \"the title\")\n"), ["../a.md"]);
    assert_eq!(targets("[a](../a.md 'the title')\n"), ["../a.md"]);
    assert_eq!(targets("[a](../a.md (the title))\n"), ["../a.md"]);
}

#[test]
fn an_angle_destination_is_read_without_its_brackets() {
    assert_eq!(targets("[a](<../a.md>)\n"), ["../a.md"]);
}

#[test]
fn a_destination_may_hold_balanced_parentheses() {
    assert_eq!(targets("[a](../a(1).md)\n"), ["../a(1).md"]);
}

#[test]
fn an_image_is_a_reference_too() {
    assert_eq!(targets("![alt](../img/a.png)\n"), ["../img/a.png"]);
}

#[test]
fn a_link_that_is_not_closed_is_refused() {
    let error = check("see [a](../a.md\n").expect_err("an unclosed destination");
    assert_eq!(error.code(), "malformed_link");
    assert_eq!(
        error,
        Error::MalformedLink {
            line: 4,
            detail: "a link's destination is not closed by `)`".to_owned(),
        }
    );
}

#[test]
fn an_empty_destination_is_refused() {
    assert_eq!(
        check("[a]()\n").expect_err("an empty target").code(),
        "empty_reference"
    );
    assert_eq!(
        check("[a](   )\n").expect_err("a blank target").code(),
        "empty_reference"
    );
    assert_eq!(
        check("[ref]:\n")
            .expect_err("a definition with no target")
            .code(),
        "empty_reference"
    );
}

#[test]
fn a_target_that_is_not_a_posix_path_is_refused() {
    assert_eq!(
        check("[a](..\\..\\a.md)\n")
            .expect_err("a backslash target")
            .code(),
        "malformed_link"
    );
}

#[test]
fn a_query_and_a_fragment_are_dropped_before_resolution() {
    assert_eq!(targets("[a](../a.md?page=2#top)\n"), ["../a.md?page=2#top"]);
    assert_eq!(
        check("[a](../a.md?page=2#top)\n")
            .expect("a sibling document")
            .references()[0]
            .scope,
        Scope::InRepository
    );
}

#[test]
fn references_are_reported_in_document_order() {
    let body = "See [z](../z.md).\n\nSee [a](../a.md) and [m](../m.md).\n";
    let accepted = check(body).expect("three references");
    let lines: Vec<usize> = accepted
        .references()
        .iter()
        .map(|reference| reference.line)
        .collect();
    assert_eq!(lines, [4, 6, 6]);
    assert_eq!(targets(body), ["../z.md", "../a.md", "../m.md"]);
}

#[test]
fn a_body_with_no_links_makes_no_references() {
    assert!(targets("# A title\n\nSome prose.\n").is_empty());
}
