//! Fixtures, and the workspace's frontmatter rule copied into the tests.
//!
//! The rule in [`frontmatter`] is copied from the workspace's own frontmatter reader rather than
//! depended on: this crate is a Wave 1 crate and depends on nothing, and a test that reads a document
//! with the same grammar a knowledge store will read it with is the evidence gotcha 6 asks for.
//!
//! Every fixture is generic. No hostname, handle, repository or identifier names an estate.

#![allow(dead_code)]

pub mod frontmatter;

use hypothesis_canonize::{
    Comment, CommentView, Hypothesis, PostView, Profile, Status, Timestamp, parse_comment,
    post_to_hypothesis,
};

/// The instant every test that renders a document pins.
pub fn pinned_instant() -> Timestamp {
    Timestamp::parse("2026-10-30T12:00:00Z").expect("a pinned instant parses")
}

/// The generic profile.
pub fn profile() -> Profile {
    Profile::default()
}

/// A post a deliberation grew around: no citation in its body, an evidence URL, counts that give a
/// confidence of 0.88.
pub fn post() -> PostView<'static> {
    PostView {
        id: "post-42",
        title: Some("Zero-Knowledge Identity Verification Latency"),
        community: Some("cryptography"),
        author_handle: "researcher-1",
        author_display_name: Some("Senior Cryptographer"),
        content: "We measured proof generation under 20ms using folding.\nSee details.",
        evidence_url: Some("https://eprint.iacr.org/2026/001"),
        score: 20,
        upvotes: 22,
        downvotes: 2,
        comments_count: 3,
        status: Some(Status::Crystallized),
        created_at: Some("2026-10-30T12:00:00Z"),
        updated_at: None,
        crystallized_urn: None,
        tags: &["proofs", "folding"],
    }
}

/// The hypothesis [`post`] becomes.
pub fn hypothesis() -> Hypothesis {
    post_to_hypothesis(&post(), &profile())
}

/// One corroborating comment that cites a room, and one dissenting comment that cites nothing.
pub fn comments() -> Vec<Comment> {
    let corroborating = parse_comment(&CommentView {
        id: Some("c1"),
        post_id: Some("post-42"),
        content: Some(
            "Confirmed reproducibility against the wasm target: chat:room/!bench:example.org",
        ),
        published_at: Some("2026-10-30T12:05:00Z"),
        author_name: Some("verifier-agent"),
        author_display_name: Some("Verifier Agent"),
        actor_id: Some("https://example.org/u/verifier-agent"),
        score: Some(8),
        upvotes: Some(8),
        downvotes: Some(0),
        ..CommentView::default()
    })
    .expect("a comment with an id is a comment");
    let dissenting = parse_comment(&CommentView {
        id: Some("c2"),
        post_id: Some("post-42"),
        parent_id: Some("c1"),
        content: Some(
            "Memory overhead exceeds 512MB on low-memory edge devices, which is a flaw in the claim.",
        ),
        published_at: Some("2026-10-30T12:30:00Z"),
        author_name: Some("skeptic-agent"),
        author_display_name: Some("Skeptic Agent"),
        score: Some(2),
        upvotes: Some(3),
        downvotes: Some(1),
        ..CommentView::default()
    })
    .expect("a comment with an id is a comment");
    vec![corroborating, dissenting]
}

/// The frontmatter of a rendered document, parsed with the workspace rule.
pub fn frontmatter_of(markdown: &str) -> frontmatter::Frontmatter {
    frontmatter::extract(markdown).expect("a rendered document opens and closes its frontmatter")
}

/// The scalar a frontmatter key carries, or a panic naming the key.
pub fn scalar(document: &frontmatter::Frontmatter, key: &str) -> String {
    match document.entry(key).map(|entry| &entry.value) {
        Some(frontmatter::RawValue::Scalar(value)) => value.clone(),
        other => panic!("the frontmatter key {key} is not a scalar: {other:?}"),
    }
}

/// The items a frontmatter key carries, in document order.
pub fn list(document: &frontmatter::Frontmatter, key: &str) -> Vec<String> {
    match document.entry(key).map(|entry| &entry.value) {
        Some(frontmatter::RawValue::List(items)) => {
            items.iter().map(|item| item.value.clone()).collect()
        }
        other => panic!("the frontmatter key {key} is not a list: {other:?}"),
    }
}

/// The citation lines of a rendered document, in the order the document wrote them.
pub fn citation_lines(markdown: &str) -> Vec<String> {
    markdown
        .lines()
        .skip_while(|line| *line != "## 4. Grounding Citations & Artifact References")
        .skip(1)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}
