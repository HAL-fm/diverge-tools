//! The file-name stem: the reference's normalisation, and the refusal that replaces its random
//! suffix.

mod support;

use hypothesis_canonize::{CanonizeRequest, PostView, Profile, Target, canonize, is_slug, slugify};

/// A post whose title is only punctuation, so nothing survives normalisation.
fn untitled_post() -> PostView<'static> {
    PostView {
        id: "post-9",
        title: Some("!!! ??? ***"),
        author_handle: "alice",
        ..PostView::default()
    }
}

// ported: tests/test_research.py::test_slugify
#[test]
fn slugify_normalises_a_title() {
    assert_eq!(
        slugify("High Concurrency Rust Actor Patterns"),
        "high-concurrency-rust-actor-patterns"
    );
    assert_eq!(
        slugify("  Special @#$ Characters & Symbols!! "),
        "special-characters-symbols"
    );
    assert_eq!(
        slugify("already-slugified-name_123"),
        "already-slugified-name_123"
    );
    // The reference asserted that the empty case was `research-` plus eight random hex digits, and
    // that assertion cannot be ported: gotcha 2 replaces the random suffix with a refusal, so the
    // normalisation itself answers the empty string and `canonize` is what refuses.
    assert_eq!(slugify("   !@#$%   "), "");
}

#[test]
fn slugify_keeps_internal_separators_and_drops_the_edges() {
    // A run of unspellable characters becomes one hyphen, and a hyphen the text already wrote is
    // kept where it is, so `a.-b` is two hyphens and not one.
    assert_eq!(slugify("a.-b"), "a--b");
    assert_eq!(slugify("trailing---"), "trailing");
    assert_eq!(slugify("---leading"), "leading");
    assert_eq!(slugify("UPPER lower 123"), "upper-lower-123");
    assert_eq!(slugify("one"), "one");
}

#[test]
fn a_slug_is_one_file_name_stem() {
    assert!(is_slug("a-b_c9"));
    assert!(!is_slug(""));
    assert!(!is_slug("a/b"));
    assert!(!is_slug("a b"));
    assert!(!is_slug("a.b"));
    assert!(!is_slug("a\nb"));
}

#[test]
fn an_empty_slug_is_refused_and_the_refusal_is_stable() {
    // Gotcha 2: the same request answers the same refusal, and no randomised suffix appears
    // anywhere in it. The id names which hypothesis needs a slug supplied.
    let profile = Profile::default();
    let post = untitled_post();
    let request = CanonizeRequest::new(
        Target::Post(&post),
        &[],
        &profile,
        support::pinned_instant(),
    );
    let first = canonize(&request).expect_err("a title with no slug is refused");
    let second = canonize(&request).expect_err("a title with no slug is refused");
    assert_eq!(first, second);
    assert_eq!(first.code(), "empty_slug");
    assert_eq!(
        first.to_string(),
        "the hypothesis post-9 has a title that normalises to an empty slug, and no slug was \
         supplied"
    );

    // A caller with a title nothing can spell supplies the stem, and the document renders.
    let artifact =
        canonize(&request.with_slug("punctuation-only")).expect("a supplied slug is a slug");
    assert_eq!(artifact.item, "punctuation-only");
    assert_eq!(artifact.target_file, "sources/research/punctuation-only.md");
}

#[test]
fn a_supplied_slug_must_be_one_segment() {
    let profile = Profile::default();
    let post = untitled_post();
    let base = CanonizeRequest::new(
        Target::Post(&post),
        &[],
        &profile,
        support::pinned_instant(),
    );
    for slug in ["", "a/b", "..", "a b", "a\nb"] {
        let error = canonize(&base.clone().with_slug(slug))
            .expect_err("a slug that is not one file-name stem is refused");
        assert_eq!(error.code(), "invalid_slug", "the slug {slug:?}");
    }
}
