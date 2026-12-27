//! A discussion post turned into a hypothesis, with the defaults the profile declares.
//!
//! # Title, and what a post with none is called
//!
//! The post's own title, else the first line of its content, else the profile's untitled default.
//! The reference used the first line whenever the content was non-empty, even when that line was
//! empty, and so does this crate: the rule is about the post's content, not about whether a title
//! came out of it.
//!
//! # Community and status
//!
//! A post that names no community belongs to the profile's default community. A post that states no
//! lifecycle status is a hypothesis; the other three states the reference knew arrive as
//! [`Status`].
//!
//! # Citations, and the evidence URL that used to appear twice
//!
//! The citations are the ones the content carries, in extraction order, plus the post's evidence URL
//! when it states one - unless the content already cites that URL. The reference appended the
//! evidence URL unconditionally, so a post whose body linked its own evidence listed it twice in the
//! document's citation list, where every other duplicate was collapsed. The deviation is recorded in
//! the crate documentation; the dedupe is on the exact string, so an evidence URL that differs from
//! the cited one by a trailing slash is still two citations.
//!
//! # Confidence
//!
//! [`calculate_confidence`] over the post's upvotes and downvotes. A negative count is treated as
//! zero there, and reported as supplied here.

use crate::citation::extract_citations;
use crate::confidence::calculate_confidence;
use crate::profile::Profile;
use crate::time::Timestamp;

/// The lifecycle state a hypothesis carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Status {
    /// A provisional claim under deliberation.
    #[default]
    Hypothesis,
    /// A claim with recorded disagreement.
    Contested,
    /// A claim the deliberation supported.
    Corroborated,
    /// A claim that has been settled.
    Crystallized,
}

impl Status {
    /// The state's name, as a source states it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Hypothesis => "hypothesis",
            Self::Contested => "contested",
            Self::Corroborated => "corroborated",
            Self::Crystallized => "crystallized",
        }
    }
}

/// A discussion post as an adapter read it: flat, with every absent field an `Option`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PostView<'a> {
    /// The source's identifier for the post.
    pub id: &'a str,
    /// The post's title, when it states one.
    pub title: Option<&'a str>,
    /// The community the post belongs to, when it names one.
    pub community: Option<&'a str>,
    /// The author's handle.
    pub author_handle: &'a str,
    /// The author's display name, falling back to the handle.
    pub author_display_name: Option<&'a str>,
    /// The post's body.
    pub content: &'a str,
    /// The URL the post cites as its evidence, when it states one.
    pub evidence_url: Option<&'a str>,
    /// The post's net score.
    pub score: i64,
    /// The post's upvotes.
    pub upvotes: i64,
    /// The post's downvotes.
    pub downvotes: i64,
    /// The number of comments the source recorded.
    pub comments_count: i64,
    /// The lifecycle state the source states, when it states one.
    pub status: Option<Status>,
    /// The instant the source published the post, as text.
    pub created_at: Option<&'a str>,
    /// The instant the source last updated the post, as text.
    pub updated_at: Option<&'a str>,
    /// The identifier the post was already crystallised under, when it carries one.
    pub crystallized_urn: Option<&'a str>,
    /// The post's tags, in the order the source wrote them.
    pub tags: &'a [&'a str],
}

/// A provisional claim, its counts, and what it cites.
#[derive(Debug, Clone, PartialEq)]
pub struct Hypothesis {
    /// The source's identifier for the post.
    pub id: String,
    /// The hypothesis's title.
    pub title: String,
    /// The community the hypothesis belongs to.
    pub community: String,
    /// The author's handle.
    pub author_handle: String,
    /// The author's display name.
    pub author_display_name: String,
    /// The body.
    pub content: String,
    /// The URL the post cites as its evidence.
    pub evidence_url: Option<String>,
    /// The net score.
    pub score: i64,
    /// The upvotes.
    pub upvotes: i64,
    /// The downvotes.
    pub downvotes: i64,
    /// The comment count the source recorded.
    pub comments_count: i64,
    /// The Laplace-smoothed confidence, if the hypothesis was built from counts by this crate.
    pub confidence: f64,
    /// The lifecycle state.
    pub status: Status,
    /// The instant the source published the post.
    pub created_at: Option<Timestamp>,
    /// The instant the source last updated the post.
    pub updated_at: Option<Timestamp>,
    /// The identifier the hypothesis was already crystallised under.
    pub crystallized_urn: Option<String>,
    /// The post's tags, in the order the source wrote them.
    pub tags: Vec<String>,
    /// The citations, in extraction order, with the evidence URL appended when the content does not
    /// already cite it.
    pub citations: Vec<String>,
}

/// Turn a post view into a hypothesis under `profile`'s defaults.
#[must_use]
pub fn post_to_hypothesis(post: &PostView<'_>, profile: &Profile) -> Hypothesis {
    let title = match post.title {
        Some(title) if !title.is_empty() => title.to_owned(),
        _ => {
            if post.content.is_empty() {
                profile.untitled_title.clone()
            } else {
                post.content.split('\n').next().unwrap_or("").to_owned()
            }
        }
    };
    let community = match post.community {
        Some(community) if !community.is_empty() => community.to_owned(),
        _ => profile.default_community.clone(),
    };
    let mut citations: Vec<String> = extract_citations(post.content)
        .into_iter()
        .map(|citation| citation.text)
        .collect();
    if let Some(evidence) = post.evidence_url
        && !evidence.is_empty()
        && !citations.iter().any(|citation| citation == evidence)
    {
        citations.push(evidence.to_owned());
    }
    let author_display_name = match post.author_display_name {
        Some(name) if !name.is_empty() => name.to_owned(),
        _ => post.author_handle.to_owned(),
    };
    Hypothesis {
        id: post.id.to_owned(),
        title,
        community,
        author_handle: post.author_handle.to_owned(),
        author_display_name,
        content: post.content.to_owned(),
        evidence_url: post.evidence_url.map(str::to_owned),
        score: post.score,
        upvotes: post.upvotes,
        downvotes: post.downvotes,
        comments_count: post.comments_count,
        confidence: calculate_confidence(post.upvotes, post.downvotes),
        status: post.status.unwrap_or_default(),
        created_at: post.created_at.and_then(Timestamp::parse),
        updated_at: post.updated_at.and_then(Timestamp::parse),
        crystallized_urn: post.crystallized_urn.map(str::to_owned),
        tags: post.tags.iter().map(|tag| (*tag).to_owned()).collect(),
        citations,
    }
}
