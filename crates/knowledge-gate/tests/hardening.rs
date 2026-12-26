//! The paths a target can take that a comparison does not see.
//!
//! Every case here is a way of writing a reference so that it passes a boundary check and then names
//! something outside the boundary: an encoded separator, an encoded parent step, a protocol-relative
//! authority, a definition behind a block marker, a fence that is not a fence, a namespaced path that
//! climbs back out of its own prefix, and markup this gate does not read.

mod support;

use knowledge_gate::{Accepted, Error, Gate, Namespace};

/// Judge a body inside a document that satisfies every rule except the one under test.
fn result(body: &str) -> Result<Accepted, Error> {
    Gate::new(&support::schema(), &support::namespace())
        .check(&support::location(), &support::document_with(body))
}

/// The code of the refusal this body earns, or `accepted`.
fn code(body: &str) -> &'static str {
    match result(body) {
        Ok(_) => "accepted",
        Err(error) => error.code(),
    }
}

/// An encoded parent step is a parent step.
///
/// `%2e%2e` decodes to `..`. Comparing the target as written would see a harmless word and accept it,
/// and a reader would then follow a path that walks out of the repository three times over.
#[test]
fn an_encoded_parent_step_is_a_parent_step() {
    assert_eq!(
        code("See [x](%2e%2e/%2e%2e/%2e%2e/other/x.md).\n"),
        "cross_repo_link"
    );
    assert_eq!(code("See [x](%2E%2E/x.md).\n"), "accepted");
}

/// An encoded separator is a second path smuggled past a comparison that only sees one.
#[test]
fn an_encoded_separator_is_refused() {
    assert_eq!(
        code("See [x](../..%2f..%2fother/x.md).\n"),
        "malformed_link"
    );
    assert_eq!(code("See [x](../..%5c..%5cother.md).\n"), "malformed_link");
}

/// A malformed escape, or one applied twice, is refused rather than compared as written.
#[test]
fn a_malformed_or_doubled_escape_is_refused() {
    assert_eq!(code("See [x](%zz/x.md).\n"), "malformed_link");
    assert_eq!(code("See [x](a%252e%252e/x.md).\n"), "malformed_link");
    assert_eq!(code("See [x](100%/x.md).\n"), "malformed_link");
}

/// A protocol-relative target is an authority, not a path inside this repository.
///
/// Resolving `//host/x` as a path reads it as the in-repository path `host/x` and accepts a network
/// reference as a local one.
#[test]
fn a_protocol_relative_target_is_not_a_repository_path() {
    assert_eq!(
        code("See [x](//evil.example/x.md).\n"),
        "namespace_violation"
    );
    assert_eq!(
        code("See [x](///evil.example/x.md).\n"),
        "namespace_violation"
    );
}

/// The same target is a namespaced reference when a declared prefix covers it.
#[test]
fn a_protocol_relative_target_a_prefix_covers_is_a_namespaced_target() {
    // Both prefixes are declared, so the fixture document's own `owner` reference is still covered and
    // the only thing under test is the protocol-relative target.
    let namespace = Namespace::new([support::PREFIX, "//cdn.example/"]).expect("a namespace");
    Gate::new(&support::schema(), &namespace)
        .check(
            &support::location(),
            &support::document_with("See [x](//cdn.example/x.md).\n"),
        )
        .expect("a prefix that covers the target accepts it");
}

/// A definition is a definition inside a block quote or a list item.
///
/// The marker in front of it is not the end of the line's meaning: skipping these lines left a
/// reference the gate never saw.
#[test]
fn a_definition_behind_a_block_marker_is_still_scanned() {
    assert_eq!(code("> [a]: ../../../other/x.md\n"), "cross_repo_link");
    assert_eq!(code("- [a]: ../../../other/x.md\n"), "cross_repo_link");
    assert_eq!(code("1. [a]: ../../../other/x.md\n"), "cross_repo_link");
    assert_eq!(code("> > [a]: ../../../other/x.md\n"), "cross_repo_link");
    // A marker with no space is not a marker, and a plain definition still works.
    assert_eq!(code("[a]: ../../../other/x.md\n"), "cross_repo_link");
}

/// A tab after a list marker opens a list item, so a definition behind it is scanned.
///
/// Reading only a space as the separator left `-\t[r]: x` looking like a paragraph, and the definition
/// behind it was never read at all - invisible rather than refused.
#[test]
fn a_tab_after_a_list_marker_still_opens_a_list_item() {
    assert_eq!(code("-\t[a]: ../../../other/x.md\n"), "cross_repo_link");
    assert_eq!(code("*\t[a]: ../../../other/x.md\n"), "cross_repo_link");
    assert_eq!(code("1.\t[a]: ../../../other/x.md\n"), "cross_repo_link");
    assert_eq!(code("> -\t[a]: ../../../other/x.md\n"), "cross_repo_link");
    // The rule is about where the definition is read, not about tabs: a safe target behind a tab
    // separator is still accepted.
    assert_eq!(code("-\t[a]: siblings.md\n"), "accepted");
}

/// A fence indented four columns is indented code, not a fence.
///
/// Honouring it as a fence blanks the rest of the body on the strength of code text, which hides every
/// reference after it - here, one that walks out of the repository.
#[test]
fn a_fence_indented_four_columns_is_not_a_fence() {
    assert_eq!(
        code("    ```\n[a](../../../other/x.md)\n"),
        "cross_repo_link"
    );
}

/// A backtick fence whose info string contains a backtick is not a fence.
#[test]
fn a_backtick_fence_with_a_backtick_in_its_info_string_is_not_a_fence() {
    assert_eq!(
        code("``` `x`\n[a](../../../other/x.md)\n"),
        "cross_repo_link"
    );
    // A well-formed fence still masks what it encloses.
    assert_eq!(code("```\n[a](../../../other/x.md)\n```\n"), "accepted");
}

/// A namespaced target cannot match a prefix and then name a path outside it.
#[test]
fn a_namespaced_target_cannot_climb_out_of_its_prefix() {
    assert_eq!(
        code("See [x](urn:example:docs:a/../../other/x).\n"),
        "namespace_violation"
    );
    assert_eq!(
        code("See [x](urn:example:docs:a/%2e%2e/%2e%2e/other/x).\n"),
        "namespace_violation"
    );
    // Climbing and coming back is still inside.
    assert_eq!(code("See [x](urn:example:docs:a/../b).\n"), "accepted");
}

/// Markup is refused, and an autolink is not markup.
///
/// A tag can carry an href, src or srcset this gate never reads, so a body it cannot see inside is a
/// body it cannot clear.
#[test]
fn raw_html_is_refused_and_an_autolink_is_not_markup() {
    assert_eq!(code("See <a href=\"../other/x\">x</a>.\n"), "raw_html");
    assert_eq!(code("See <img src=\"/x.png\">.\n"), "raw_html");
    assert_eq!(code("See <br/>.\n"), "raw_html");
    // An autolink has a scheme where a tag has a name, so it is read as a reference, not as markup.
    assert_eq!(
        code("See <https://example.com/x>.\n"),
        "namespace_violation"
    );
    // Markup inside a code span is text, and masking still works.
    assert_eq!(code("See `<a href=\"x\">` in code.\n"), "accepted");
    assert_eq!(code("```\n<a href=\"x\">\n```\n"), "accepted");
}
