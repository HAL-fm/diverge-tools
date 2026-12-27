//! One argument in a deliberation, mapped from the flat view an adapter fills.
//!
//! # No comment id means no comment
//!
//! A comment the source cannot identify is not a comment this crate records: two of them could not be
//! told apart, and the return value says so with `None` rather than with an empty id.
//!
//! # The stance heuristic, kept as it was
//!
//! A comment counts as corroborating when its score is not negative *and* its text carries none of
//! six refutation markers, compared case-insensitively. The markers are the reference's list, and
//! they are ordinary English about disagreement rather than vocabulary about one deployment, so they
//! stay in the crate. The rule is a heuristic and is named as one: a comment can corroborate in a
//! word the list does not hold, and a comment quoting a refutation refutes. What matters for a
//! document is that the same input always lands on the same side of the split.
//!
//! # The instant, and the clock that used to be here
//!
//! A published instant the source did not write, or wrote in a shape [`crate::Timestamp`] cannot
//! read, is `None`. The reference substituted the current time, which made two runs over the same
//! payload disagree. This crate has no clock; see the crate documentation.
//!
//! # Counts default to zero
//!
//! A missing score, upvote count or downvote count is zero, which is what an absent count means.
//! A negative one is kept as supplied: the split rule reads it (`score >= 0` is not corroborating)
//! and the metrics report it, and it is the confidence formula that treats it as zero, because a
//! negative number of votes is not a number of votes.

use crate::citation::extract_citations;
use crate::time::Timestamp;

/// The words that make a comment dissent when its score does not already.
pub const DISSENT_MARKERS: [&str; 6] = [
    "refute",
    "incorrect",
    "counter-evidence",
    "flaw",
    "fails",
    "disagree",
];

/// A comment as an adapter read it: flat, with every absent field an `Option`.
///
/// The nesting a platform's payload uses is the adapter's business. This crate reads one flat view
/// per comment, so a payload shape never reaches it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CommentView<'a> {
    /// The source's identifier for the comment. `None` means the source did not identify it.
    pub id: Option<&'a str>,
    /// The identifier of the post the comment replies to.
    pub post_id: Option<&'a str>,
    /// The identifier of the comment this one replies to, when it is a reply.
    pub parent_id: Option<&'a str>,
    /// The comment's text, markup and all: the adapter passes it through.
    pub content: Option<&'a str>,
    /// The instant the source published it, as text.
    pub published_at: Option<&'a str>,
    /// The author's account name.
    pub author_name: Option<&'a str>,
    /// The author's display name, when the source states one.
    pub author_display_name: Option<&'a str>,
    /// The author's actor identifier, from which the handle is taken.
    pub actor_id: Option<&'a str>,
    /// The comment's net score.
    pub score: Option<i64>,
    /// The comment's upvotes.
    pub upvotes: Option<i64>,
    /// The comment's downvotes.
    pub downvotes: Option<i64>,
}

/// One argument in a deliberation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// The source's identifier for the comment.
    pub id: String,
    /// The identifier of the post the comment replies to.
    pub post_id: String,
    /// The identifier of the comment this one replies to, when it is a reply.
    pub parent_id: Option<String>,
    /// The author's handle: the last segment of the actor identifier, else the account name, else
    /// `anonymous`.
    pub author_handle: String,
    /// The author's display name, falling back to the handle.
    pub author_display_name: String,
    /// The comment's text, trimmed.
    pub content: String,
    /// The instant the source published it, when it is readable.
    pub created_at: Option<Timestamp>,
    /// The comment's net score.
    pub score: i64,
    /// The comment's upvotes.
    pub upvotes: i64,
    /// The comment's downvotes.
    pub downvotes: i64,
    /// Whether the comment counts as corroborating rather than dissenting.
    pub is_corroborating: bool,
    /// The citations the comment's text carries, in extraction order.
    pub citations: Vec<String>,
}

/// Map one comment view into a comment, or `None` when the source did not identify it.
#[must_use]
pub fn parse_comment(view: &CommentView<'_>) -> Option<Comment> {
    let id = view.id?;
    let raw_content = view.content.unwrap_or("");
    let score = view.score.unwrap_or(0);
    let lowered = raw_content.to_lowercase();
    let is_corroborating = score >= 0
        && !DISSENT_MARKERS
            .iter()
            .any(|marker| lowered.contains(marker));
    let author_handle = handle_of(view.actor_id, view.author_name);
    let author_display_name = match view.author_display_name {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => author_handle.clone(),
    };
    let citations = extract_citations(raw_content)
        .into_iter()
        .map(|citation| citation.text)
        .collect();
    Some(Comment {
        id: id.to_owned(),
        post_id: view.post_id.unwrap_or("").to_owned(),
        parent_id: view
            .parent_id
            .filter(|parent| !parent.is_empty())
            .map(str::to_owned),
        author_handle,
        author_display_name,
        content: raw_content.trim().to_owned(),
        created_at: view.published_at.and_then(Timestamp::parse),
        score,
        upvotes: view.upvotes.unwrap_or(0),
        downvotes: view.downvotes.unwrap_or(0),
        is_corroborating,
        citations,
    })
}

/// The handle an actor identifier and an account name name.
///
/// The last path segment of the actor identifier wins, because it is the account's name on its own
/// server; the stated account name is the fallback, and `anonymous` is the last resort.
fn handle_of(actor_id: Option<&str>, author_name: Option<&str>) -> String {
    match actor_id {
        Some(actor) if !actor.is_empty() => {
            let trimmed = actor.trim_end_matches('/');
            trimmed.rsplit('/').next().unwrap_or(trimmed).to_owned()
        }
        _ => match author_name {
            Some(name) if !name.is_empty() => name.to_owned(),
            _ => "anonymous".to_owned(),
        },
    }
}
