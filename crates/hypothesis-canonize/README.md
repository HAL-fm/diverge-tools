# hypothesis-canonize

Forum deliberation turned into one settled knowledge document. A discussion post is a
provisional claim, its comments are the deliberation and its votes are a consensus: this
crate turns that into a hypothesis, a Laplace-smoothed confidence, the citations the
deliberation cited, and a document with frontmatter and a body, ready to file. It is pure
logic - no clock, no randomness, no environment, no file write - so the same request renders
the same bytes.

## Inputs and outputs

`canonize(&CanonizeRequest) -> Result<Artifact, Error>`:

- A `CanonizeRequest::new(Target::Post(&PostView), &[Comment], &Profile, Timestamp)` names what
  is being settled, the deliberation, the deployment's profile and the canonisation instant.
- `PostView` and `CommentView` are flat views the caller's adapter fills: identifier, title,
  author handle, content, evidence URL, upvotes and downvotes for a post; identifier, content,
  actor identifier, score and upvotes for a comment.
- `Artifact` answers `item` (the file-name stem), `urn`, `target_repo`, `target_file`, `title`,
  `authors`, `status`, `confidence`, `markdown`, `canonized_at`, `source_url` and `metrics`
  (`score`, `upvotes`, `downvotes`, `comments_count`, `citations_count`).

The steps are also available on their own: `slugify` (a title normalised to `A-Za-z0-9_-`, or
nothing), `extract_citations` (web URLs, room URIs and URNs, grouped by kind and in text
order), `calculate_confidence` (a smoothed ratio at two decimals), `parse_comment` (a comment
or nothing), `post_to_hypothesis`, and `document_order` (the document's citation list,
deduplicated and sorted, which is a different question from what one text cited).

## Refusal codes

| code | means |
|---|---|
| `empty_slug` | the title normalised to nothing and no slug was supplied; the hypothesis is named |
| `invalid_slug` | a supplied slug is empty or is not one path segment |
| `invalid_profile` | a profile field the document needs is absent or unusable where it is written |
| `invalid_confidence` | a confidence is not a finite number in `0.0..=1.0` |

## Seams the caller supplies

`Profile` holds every deployment fact the document carries: the identifier prefix, the
repository, the canonizer handle, the scope and domain labels, the document type and status,
the source-URL scheme, the metrics key that names the forum, the default community and the
untitled title. The defaults are generic, and `Profile::validate` refuses a value the document
cannot carry. The instant is the second seam: `CanonizeRequest::canonized_at` arrives as a
`Timestamp`, and a comment whose published instant cannot be read is `None` rather than a clock
read. No payload parsing and no writer is here either - the adapter fills the views and the
caller stores the document.

## Example

This is the crate's doctest, so it runs under `cargo test -p hypothesis-canonize --doc`.

```rust
use hypothesis_canonize::{
    CanonizeRequest, Comment, CommentView, PostView, Profile, Target, Timestamp, canonize,
    parse_comment,
};

let post = PostView {
    id: "42",
    title: Some("Actor Lattice Consensus"),
    author_handle: "researcher",
    content: "Measured at https://example.org/spec, reproducible on two hosts.",
    evidence_url: Some("https://example.org/spec"),
    upvotes: 9,
    downvotes: 1,
    ..PostView::default()
};
let comment = parse_comment(&CommentView {
    id: Some("7"),
    content: Some("Confirmed at https://example.org/spec."),
    actor_id: Some("https://example.org/u/verifier"),
    score: Some(4),
    upvotes: Some(4),
    ..CommentView::default()
})
.expect("a comment with an id is a comment");
assert_eq!(comment.author_handle, "verifier");

let profile = Profile::default();
let at = Timestamp::parse("2026-10-30T12:00:00Z").expect("a pinned instant");
let request = CanonizeRequest::new(Target::Post(&post), std::slice::from_ref(&comment), &profile, at);
let artifact = canonize(&request).expect("a titled post with a slug normalises");

assert_eq!(artifact.item, "actor-lattice-consensus");
assert_eq!(artifact.urn, "urn:diverge:research:actor-lattice-consensus");
assert_eq!(artifact.target_file, "sources/research/actor-lattice-consensus.md");
assert_eq!(artifact.confidence, 0.83);
assert_eq!(artifact.authors, ["researcher", "verifier"]);
// The evidence URL was cited by the body already, so it is listed once.
assert_eq!(artifact.metrics.citations_count, 1);
assert!(artifact.markdown.contains("title: \"Actor Lattice Consensus\""));
assert!(artifact.markdown.contains("canonized_at: \"2026-10-30T12:00:00+00:00\""));
// The same inputs and the same instant give the same bytes.
assert_eq!(canonize(&request).unwrap().markdown, artifact.markdown);
```
