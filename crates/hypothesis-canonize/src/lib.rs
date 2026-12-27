//! Forum deliberation turned into one settled knowledge document.
//!
//! A discussion post is a provisional claim; its comments are the deliberation; its votes are a
//! consensus. This crate turns that into the four things a knowledge store wants: a hypothesis, a
//! Laplace-smoothed confidence, the citations the deliberation cited, and a document with frontmatter
//! and a body, ready to graduate.
//!
//! It is pure logic. There is no clock, no randomness, no environment, no socket and no file write:
//! the canonisation instant arrives as an argument, the adapter fills a flat view per record, and the
//! result is a string. That is what makes the same inputs produce the same bytes, and the tests
//! assert it by rendering the same request twice and comparing the documents byte for byte.
//!
//! # The pipeline
//!
//! | step | function | what it decides |
//! |---|---|---|
//! | the stem | [`slugify`] | a title normalised to `A-Za-z0-9_-`, or nothing |
//! | the citations | [`extract_citations`] | web URLs, room URIs and URNs, grouped by kind |
//! | the confidence | [`calculate_confidence`] | `(up + 1) / (up + down + 2)` at two decimals |
//! | a comment | [`parse_comment`] | stance, handle, instant, citations, or no comment at all |
//! | a post | [`post_to_hypothesis`] | title, community, status, counts, citations |
//! | the document | [`canonize`] | slug, identifier, authors, metrics, frontmatter, body |
//!
//! # Two orders, and they are different questions
//!
//! [`extract_citations`] answers *what did this text cite*: grouped by kind - web URLs, then room
//! URIs, then URNs - and within a kind in the order the text wrote them. [`document_order`] answers
//! *what does the document list*: every citation from the hypothesis and from every comment,
//! deduplicated, sorted by bytes. The first is a reading of one text; the second is a property of the
//! document, and sorting it is what makes the document independent of the order comments arrived in.
//! They are two functions rather than one with a flag so that neither can stand in for the other.
//!
//! # Determinism is a rule, not a property that happens to hold
//!
//! - No rendered string is ever used as an identity or a tie-break. Fields are compared, presence
//!   included, and the one collection that could arrive in any order (the citation set) is sorted.
//! - No hash map is iterated. The dedupe set is ordered by construction.
//! - Nothing reads a clock. A comment whose published instant cannot be read is `None`; the
//!   canonisation instant is [`CanonizeRequest::canonized_at`].
//! - The frontmatter's field order and the metrics block's order are written out, not derived from a
//!   map.
//!
//! # Where this port differs from the reference
//!
//! Each difference names the gotcha it answers, and each has a test. Nothing else about the
//! behaviour changed.
//!
//! 1. **Every deployment fact is data.** The identifier prefix, the repository, the canonizer handle,
//!    the scope and domain labels, the document type and status, the source-URL scheme, the metrics
//!    key that names the forum, the default community and the untitled title were constants in the
//!    reference. They are [`Profile`] here, with generic defaults, and [`Profile::validate`] refuses a
//!    value the document cannot carry. (Gotcha 1.)
//! 2. **An empty slug is refused.** The reference appended `research-` and eight random hex digits
//!    when a title normalised to nothing, so two runs disagreed about which file a hypothesis belongs
//!    in. Here [`slugify`] returns nothing and [`canonize`] answers [`Error::EmptySlug`], naming the
//!    hypothesis; a slug derived from the id would silently file two hypotheses under one name,
//!    because ids normalise onto each other. (Gotcha 2.)
//! 3. **The instant is an argument.** `canonized_at` is [`CanonizeRequest::canonized_at`], not a clock
//!    read, so a document regenerates byte for byte. The same rule removes the reference's
//!    `now()` fallback for a comment's published instant: an unreadable one is `None`. (Gotcha 3.)
//! 4. **Rounding is the reference's exactly.** Python's `round(value, 2)` rounds halves to even and
//!    rounds the *binary* value, not the decimal one. [`calculate_confidence`] reproduces both steps
//!    in integer arithmetic, and `tests/vectors/reference.json` pins the answer bit for bit, including
//!    a case where the exact ratio is above one eighth and the nearest double is exactly `0.125`, so
//!    the answer is `0.12`. (Gotcha 4.)
//! 5. **A count that is not a count.** A negative upvote or downvote count is treated as zero inside
//!    the formula and reported as supplied in the metrics, so one malformed field cannot make a
//!    deliberation unrecordable and cannot hide itself either. A recorded comment count of zero or
//!    less means "not recorded", so the metrics fall back to the number of comments supplied, as the
//!    reference's `or` did for zero. All sums are `i128`, so no pair of counts overflows. (Gotcha 5.)
//! 6. **Every text scalar is quoted and escaped, and the block is flat.** The reference wrote
//!    `title: "{title}"`, so a quote or a newline broke the block, and it wrote `metrics:` and
//!    `labels:` as nested mappings, which the workspace's frontmatter format refuses outright. Every
//!    scalar carrying caller or profile text is a double-quoted scalar with `\`, `"`, line feed,
//!    carriage return and tab escaped, the counts and labels are flat dotted keys, and the tests parse
//!    every rendered document with the workspace's frontmatter rule, copied into
//!    `tests/support/frontmatter.rs`. The body heading collapses line breaks to spaces so a title
//!    cannot end its own heading. (Gotcha 6.)
//! 7. **The evidence URL appears once.** The reference appended it after the content's citations even
//!    when the content already cited it, so the document's citation list held one string twice. The
//!    dedupe is on the exact string. (Gotcha 7.)
//! 8. **The two citation orders are two functions.** See above. (Gotcha 8.)
//! 9. **A room URI is a shape, not a product name.** The reference matched one room server's scheme
//!    literally, which is an estate word and accepts one deployment's rooms. [`extract_citations`]
//!    accepts any scheme followed by `:room/`, which is the shape that pattern described. (Gotcha 1,
//!    and the no-brand rule.)
//! 10. **No payload parsing and no writer.** The reference read nested payload dictionaries and built
//!     its document as a string in a function that also read the clock. Here the adapter fills
//!     [`PostView`] and [`CommentView`], the instant arrives, and the artifact is data with a string
//!     in it. A post's display name falls back to its handle when the source states none, the same
//!     rule a comment already used. (Standing rules: no runtime dependency, no ambient authority.)
//!
//! # Example
//!
//! ```
//! use hypothesis_canonize::{
//!     CanonizeRequest, Comment, CommentView, PostView, Profile, Target, Timestamp, canonize,
//!     parse_comment,
//! };
//!
//! let post = PostView {
//!     id: "42",
//!     title: Some("Actor Lattice Consensus"),
//!     author_handle: "researcher",
//!     content: "Measured at https://example.org/spec, reproducible on two hosts.",
//!     evidence_url: Some("https://example.org/spec"),
//!     upvotes: 9,
//!     downvotes: 1,
//!     ..PostView::default()
//! };
//! let comment = parse_comment(&CommentView {
//!     id: Some("7"),
//!     content: Some("Confirmed at https://example.org/spec."),
//!     actor_id: Some("https://example.org/u/verifier"),
//!     score: Some(4),
//!     upvotes: Some(4),
//!     ..CommentView::default()
//! })
//! .expect("a comment with an id is a comment");
//! assert_eq!(comment.author_handle, "verifier");
//!
//! let profile = Profile::default();
//! let at = Timestamp::parse("2026-10-30T12:00:00Z").expect("a pinned instant");
//! let request = CanonizeRequest::new(Target::Post(&post), std::slice::from_ref(&comment), &profile, at);
//! let artifact = canonize(&request).expect("a titled post with a slug normalises");
//!
//! assert_eq!(artifact.item, "actor-lattice-consensus");
//! assert_eq!(artifact.urn, "urn:diverge:research:actor-lattice-consensus");
//! assert_eq!(artifact.target_file, "sources/research/actor-lattice-consensus.md");
//! assert_eq!(artifact.confidence, 0.83);
//! assert_eq!(artifact.authors, ["researcher", "verifier"]);
//! // The evidence URL was cited by the body already, so it is listed once.
//! assert_eq!(artifact.metrics.citations_count, 1);
//! assert!(artifact.markdown.contains("title: \"Actor Lattice Consensus\""));
//! assert!(artifact.markdown.contains("canonized_at: \"2026-10-30T12:00:00+00:00\""));
//! // The same inputs and the same instant give the same bytes.
//! assert_eq!(canonize(&request).unwrap().markdown, artifact.markdown);
//! ```

#![deny(missing_docs)]

pub mod artifact;
pub mod citation;
pub mod comment;
pub mod confidence;
pub mod error;
pub mod hypothesis;
pub mod profile;
pub mod slug;
pub mod time;

pub use artifact::{Artifact, CanonizeRequest, Metrics, Target, canonize};
pub use citation::{Citation, CitationKind, document_order, extract_citations};
pub use comment::{Comment, CommentView, DISSENT_MARKERS, parse_comment};
pub use confidence::{calculate_confidence, render_probability};
pub use error::Error;
pub use hypothesis::{Hypothesis, PostView, Status, post_to_hypothesis};
pub use profile::Profile;
pub use slug::{is_slug, slugify};
pub use time::Timestamp;
