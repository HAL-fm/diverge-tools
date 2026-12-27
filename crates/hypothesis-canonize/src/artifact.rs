//! The artifact: what was settled, where it is filed, and the document itself.
//!
//! # The request
//!
//! [`canonize`] takes a [`CanonizeRequest`]: the target (a post view or a hypothesis already built),
//! the comments, the profile, an optional slug, and the instant the canonisation was decided. The
//! instant is an argument rather than a clock read, so the same inputs give the same bytes and a
//! document can be regenerated and compared. Nothing here writes a file: the artifact's
//! [`Artifact::markdown`] is a string, and [`Artifact::target_file`] says where the caller should put
//! it.
//!
//! # The document's shape
//!
//! Frontmatter, a blank line, then four numbered sections: the settled consensus, the working model,
//! the deliberation log, and the citations. The reference's section headings and prose are kept, so a
//! reader who knew the old document reads the same document.
//!
//! The authors are the hypothesis's author followed by every comment author in first-seen order, so
//! the list does not depend on how the comments were sorted but does depend on how they were ordered:
//! comments are the deliberation's own sequence, and reordering them is a different deliberation. The
//! corroborating and dissenting lists keep that same input order and are capped at five and three
//! entries, because a document is a summary and not a transcript.
//!
//! # Quoting, and why every string is quoted
//!
//! The reference wrote the title as `title: "{title}"` with no escaping, so a title containing a quote
//! closed the value early and a title containing a newline opened a new frontmatter line. Both produce
//! a document whose frontmatter does not parse.
//!
//! Here every scalar whose value is text - the title, the identifier, the source, the type, the
//! status, the instant, the canonizer, the authors, the labels, the community - is written as a
//! double-quoted scalar with `\`, `"`, a line feed and a tab escaped. A carriage return is written as
//! `\n` too, because the block format this document is read by recognises no escape for it and a raw
//! one inside the value would be a line break to some readers. The slug and the counts are written
//! plain: the slug is derived from a grammar that cannot produce a quote, a space or a line break,
//! and a count is a number. `tests/support/frontmatter.rs` is the workspace's own frontmatter rule,
//! copied into the tests, and every rendered document in the tests is parsed with it.
//!
//! # The block is flat, so the counts and labels are dotted keys
//!
//! The reference wrote `metrics:` and `labels:` as nested mappings. The frontmatter format this
//! workspace's knowledge documents are read by is a flat mapping with block lists: a nested mapping
//! is a construct it refuses, so the reference's own frontmatter did not parse under the rule this
//! crate is held to. The document therefore writes `metrics.<key>`, `metrics.upvotes`,
//! `metrics.downvotes`, `metrics.deliberation_comments`, `labels.scope`, `labels.subject` and
//! `labels.domain` as flat keys, and the authors stay a block list, which the format does accept.
//!
//! # The heading is the title with its line breaks collapsed
//!
//! A title is one line in frontmatter and a heading in the body. A line break inside it would end the
//! heading and leave the rest of the title as prose, so the heading replaces each run of line breaks
//! with one space. The frontmatter keeps the title's line breaks, escaped.

use std::borrow::Cow;

use crate::citation::document_order;
use crate::comment::Comment;
use crate::confidence::render_probability;
use crate::error::Error;
use crate::hypothesis::{Hypothesis, PostView, post_to_hypothesis};
use crate::profile::Profile;
use crate::slug::{is_slug, slugify};
use crate::time::Timestamp;

/// The counts a settled document reports.
///
/// Typed fields rather than a map, so the document's metrics block has one order and no reader has to
/// ask which of two equal lines came first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Metrics {
    /// The net score.
    pub score: i64,
    /// The upvotes.
    pub upvotes: i64,
    /// The downvotes.
    pub downvotes: i64,
    /// The deliberation's comment count: the count the source recorded when it recorded a positive
    /// one, else the number of comments supplied.
    pub comments_count: i64,
    /// The number of distinct citations the document lists.
    pub citations_count: usize,
}

/// What was settled, where it is filed, and the document.
#[derive(Debug, Clone, PartialEq)]
pub struct Artifact {
    /// The file-name stem.
    pub item: String,
    /// The identifier the settled item is known by.
    pub urn: String,
    /// The repository the document is filed in.
    pub target_repo: String,
    /// The path the document belongs at, relative to the knowledge store's root.
    pub target_file: String,
    /// The title, as the hypothesis carried it.
    pub title: String,
    /// The hypothesis's author, then every comment author, in first-seen order.
    pub authors: Vec<String>,
    /// The status a settled document carries, from the profile.
    pub status: String,
    /// The confidence the document reports.
    pub confidence: f64,
    /// The rendered document: frontmatter, then the body.
    pub markdown: String,
    /// The instant the canonisation was decided, as the caller supplied it.
    pub canonized_at: Timestamp,
    /// The URL the document's source is recorded as.
    pub source_url: String,
    /// The counts the document reports.
    pub metrics: Metrics,
}

/// What a canonisation is asked for.
#[derive(Debug, Clone)]
pub struct CanonizeRequest<'a> {
    /// The post or hypothesis being settled.
    pub target: Target<'a>,
    /// The deliberation's comments, in the order they were made.
    pub comments: &'a [Comment],
    /// The installation's vocabulary and defaults.
    pub profile: &'a Profile,
    /// A slug to use instead of the one the title normalises to.
    pub slug: Option<&'a str>,
    /// The instant the canonisation was decided.
    pub canonized_at: Timestamp,
}

/// The thing being settled.
#[derive(Debug, Clone)]
pub enum Target<'a> {
    /// A post view, which is turned into a hypothesis under the profile's defaults first.
    Post(&'a PostView<'a>),
    /// A hypothesis the caller already built.
    Hypothesis(&'a Hypothesis),
}

impl<'a> CanonizeRequest<'a> {
    /// A request with no slug supplied: the title normalises to one.
    #[must_use]
    pub fn new(
        target: Target<'a>,
        comments: &'a [Comment],
        profile: &'a Profile,
        canonized_at: Timestamp,
    ) -> Self {
        Self {
            target,
            comments,
            profile,
            slug: None,
            canonized_at,
        }
    }

    /// The same request with a slug supplied instead of the one the title normalises to.
    #[must_use]
    pub fn with_slug(mut self, slug: &'a str) -> Self {
        self.slug = Some(slug);
        self
    }
}

/// Settle a post or a hypothesis into a document.
///
/// # Errors
///
/// [`Error::InvalidProfile`] when a profile field cannot be written, [`Error::EmptySlug`] when the
/// title normalises to nothing and no slug was supplied, [`Error::InvalidSlug`] when a supplied slug
/// is not one file-name stem, and [`Error::InvalidConfidence`] when the confidence is not a finite
/// probability.
pub fn canonize(request: &CanonizeRequest<'_>) -> Result<Artifact, Error> {
    let profile = request.profile;
    profile.validate()?;
    let hypothesis: Cow<'_, Hypothesis> = match request.target {
        Target::Post(post) => Cow::Owned(post_to_hypothesis(post, profile)),
        Target::Hypothesis(hypothesis) => Cow::Borrowed(hypothesis),
    };
    if !hypothesis.confidence.is_finite() || !(0.0..=1.0).contains(&hypothesis.confidence) {
        return Err(Error::InvalidConfidence {
            value: hypothesis.confidence,
        });
    }

    let item = match request.slug {
        Some(slug) => {
            if !is_slug(slug) {
                return Err(Error::InvalidSlug {
                    reason: "a slug is one file-name stem: A-Za-z0-9, `_` and `-`, and not empty",
                });
            }
            slug.to_owned()
        }
        None => {
            let derived = slugify(&hypothesis.title);
            if derived.is_empty() {
                return Err(Error::EmptySlug {
                    id: hypothesis.id.clone(),
                });
            }
            derived
        }
    };

    let urn = match &hypothesis.crystallized_urn {
        Some(urn) if !urn.is_empty() => urn.clone(),
        _ => format!("{}:{}", profile.urn_prefix, item),
    };
    let source_url = match &hypothesis.evidence_url {
        Some(url) if !url.is_empty() => url.clone(),
        _ => format!(
            "{}://community/{}/post/{}",
            profile.source_scheme, hypothesis.community, hypothesis.id
        ),
    };

    let mut authors: Vec<String> = vec![hypothesis.author_handle.clone()];
    for comment in request.comments {
        if !authors.contains(&comment.author_handle) {
            authors.push(comment.author_handle.clone());
        }
    }
    let citations = document_order(
        hypothesis.citations.iter().map(String::as_str).chain(
            request
                .comments
                .iter()
                .flat_map(|comment| comment.citations.iter().map(String::as_str)),
        ),
    );
    let comments_count = if hypothesis.comments_count > 0 {
        hypothesis.comments_count
    } else {
        i64::try_from(request.comments.len()).unwrap_or(i64::MAX)
    };
    let metrics = Metrics {
        score: hypothesis.score,
        upvotes: hypothesis.upvotes,
        downvotes: hypothesis.downvotes,
        comments_count,
        citations_count: citations.len(),
    };
    let mut artifact = Artifact {
        item: item.clone(),
        urn,
        target_repo: profile.target_repo.clone(),
        target_file: format!("sources/{}/{}.md", profile.target_repo, item),
        title: hypothesis.title.clone(),
        authors,
        status: profile.status_label.clone(),
        confidence: hypothesis.confidence,
        markdown: String::new(),
        canonized_at: request.canonized_at,
        source_url,
        metrics,
    };
    artifact.markdown = render_document(
        &artifact,
        &hypothesis,
        request.comments,
        &citations,
        profile,
    );
    Ok(artifact)
}

/// Write one scalar as a double-quoted frontmatter value.
///
/// Only the escapes the frontmatter format defines are produced, so a value this crate writes is a
/// value that format reads.
fn quoted(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        match character {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The title as one heading line: each run of line breaks becomes one space.
fn heading(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut pending_space = false;
    for character in title.chars() {
        if matches!(character, '\n' | '\r') {
            pending_space = true;
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(character);
    }
    out
}

/// Render the document an artifact describes.
fn render_document(
    artifact: &Artifact,
    hypothesis: &Hypothesis,
    comments: &[Comment],
    citations: &[String],
    profile: &Profile,
) -> String {
    let confidence = render_probability(artifact.confidence);
    let mut lines: Vec<String> = Vec::new();
    lines.push("---".to_owned());
    lines.push(format!("item: {}", artifact.item));
    lines.push(format!("urn: {}", quoted(&artifact.urn)));
    lines.push(format!("source: {}", quoted(&artifact.source_url)));
    lines.push(format!("title: {}", quoted(&artifact.title)));
    lines.push(format!("type: {}", quoted(&profile.document_type)));
    lines.push(format!("status: {}", quoted(&artifact.status)));
    lines.push(format!("confidence: {confidence}"));
    lines.push(format!(
        "canonized_at: {}",
        quoted(&artifact.canonized_at.to_iso8601())
    ));
    lines.push(format!("canonized_by: {}", quoted(&profile.canonizer)));
    lines.push("authors:".to_owned());
    for author in &artifact.authors {
        lines.push(format!("  - {}", quoted(author)));
    }
    // The block format this workspace reads is flat: a nested `metrics:` mapping is a construct it
    // refuses, so the counts and the labels are written as dotted keys.
    lines.push(format!(
        "metrics.{}: {}",
        profile.forum_metric_key, artifact.metrics.score
    ));
    lines.push(format!("metrics.upvotes: {}", artifact.metrics.upvotes));
    lines.push(format!("metrics.downvotes: {}", artifact.metrics.downvotes));
    lines.push(format!(
        "metrics.deliberation_comments: {}",
        artifact.metrics.comments_count
    ));
    lines.push(format!("labels.scope: {}", quoted(&profile.scope_label)));
    lines.push(format!("labels.subject: {}", quoted(&hypothesis.community)));
    lines.push(format!("labels.domain: {}", quoted(&profile.domain_label)));
    lines.push("---".to_owned());
    lines.push(String::new());

    lines.push(format!("# {}", heading(&artifact.title)));
    lines.push(String::new());
    lines.push("## 1. Executive Summary & Settled Consensus".to_owned());
    lines.push(format!(
        "This document formalizes the settled consensus for `{}`.",
        artifact.urn
    ));
    lines.push(format!(
        "Graduated from the live agentic deliberation crucible in `!{}` with a confidence level of \
         **{confidence}**.",
        hypothesis.community
    ));
    lines.push(String::new());
    lines.push("## 2. Working Model & Theoretical Specification".to_owned());
    lines.push(hypothesis.content.clone());
    lines.push(String::new());
    lines.push("## 3. Dialectic Deliberation (Agent Consensus Log)".to_owned());
    lines.push(format!(
        "Deliberated across {} argument contributions with net consensus score of **{}** (+{} / \
         -{}).",
        comments.len(),
        hypothesis.score,
        hypothesis.upvotes,
        hypothesis.downvotes
    ));
    lines.push(String::new());

    let corroborating: Vec<&Comment> = comments
        .iter()
        .filter(|comment| comment.is_corroborating)
        .take(5)
        .collect();
    if !corroborating.is_empty() {
        lines.push("### Key Corroborating Findings".to_owned());
        for comment in corroborating {
            lines.push(format!(
                "- **@{}** (Score: {}): {}",
                comment.author_handle, comment.score, comment.content
            ));
        }
        lines.push(String::new());
    }
    let dissenting: Vec<&Comment> = comments
        .iter()
        .filter(|comment| !comment.is_corroborating)
        .take(3)
        .collect();
    if !dissenting.is_empty() {
        lines.push("### Addressed Counterarguments & Disputed Points".to_owned());
        for comment in dissenting {
            lines.push(format!(
                "- **@{}** (Score: {}): {}",
                comment.author_handle, comment.score, comment.content
            ));
        }
        lines.push(String::new());
    }

    lines.push("## 4. Grounding Citations & Artifact References".to_owned());
    if citations.is_empty() {
        lines.push("- *(No external trace URLs linked)*".to_owned());
    } else {
        for citation in citations {
            lines.push(format!("- <{citation}>"));
        }
    }
    lines.push(String::new());
    lines.join("\n")
}
