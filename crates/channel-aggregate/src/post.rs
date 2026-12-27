//! A post, its identity across sources, and its canonical rendering.
//!
//! A post arrives normalised: one backend, one platform-local id, one author, one body and one
//! instant, plus the optional parts a reader sees. Nothing in this crate fetches a post, converts
//! one from a platform's own shape, or knows which platform it came from - the backend is a token the
//! caller declares, so a deployment that is not the one this was ported from uses the same crate.
//!
//! # One post, one key
//!
//! [`Post::dedupe_key`] is derived, never stored: `(backend, id)`. The same post seen through two
//! sources is one key, so the aggregated timeline holds it once. The key is the identity for a
//! merge, and it is what the sort falls back on when two posts claim one instant.
//!
//! # Tags are a set
//!
//! Tags are held sorted, by byte order, and deduplicated. A tag list that differs only in the order
//! it was written is the same list, and a canonical rendering built from it has to say so.
//!
//! # A canonical rendering
//!
//! [`Post::render`] is one line carrying every field, absent optional parts written as `-`. It
//! exists for two reasons: it is what an entry prints, and it is the last tie-break when two copies
//! of one post are equally complete. [`Post::canonical_cmp`] then decides between them over every
//! field, absence included, so the choice is a function of the posts and never of the pool order.

use std::cmp::Ordering;
use std::fmt;

use crate::instant::Instant;
use crate::refusal::Refusal;
use crate::token::{
    Author, Backend, BridgeId, Community, MAX_CONTENT_LEN, MAX_NAME_LEN, PostId, Tag,
};
use crate::token::{MAX_URL_LEN, read_text, read_token};

/// Where a claim sits in its lifecycle, when its source says.
///
/// The four states are ordered from least to most settled in the reference's vocabulary, and that
/// order is a reading aid only: a filter selects the states it names, and nothing in this crate
/// treats a later state as a better post by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Epistemic {
    /// Offered, not yet tested.
    Hypothesis,
    /// Tested, with evidence on both sides.
    Contested,
    /// Tested, with evidence that agrees.
    Corroborated,
    /// Settled.
    Crystallized,
}

impl Epistemic {
    /// The state's stable name: `"hypothesis"`, `"contested"`, `"corroborated"` or `"crystallized"`.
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

impl fmt::Display for Epistemic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The identity a merge collapses on: one backend, one platform-local id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DedupeKey {
    backend: Backend,
    id: PostId,
}

impl DedupeKey {
    /// The backend the post came from.
    #[must_use]
    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// The platform-local id the post carries.
    #[must_use]
    pub fn id(&self) -> &PostId {
        &self.id
    }
}

impl fmt::Display for DedupeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.backend, self.id)
    }
}

/// One normalised item in a channel's timeline.
///
/// Constructed with [`Post::new`] and refined with the builders, each of which validates what it is
/// given. There is no way to make a post without an id, a backend, an author, a body and an instant,
/// and no way to put a blank or non-ASCII value into one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    id: PostId,
    backend: Backend,
    bridge: Option<BridgeId>,
    author: Author,
    title: Option<String>,
    content: String,
    published_at: Instant,
    url: Option<String>,
    community: Option<Community>,
    tags: Vec<Tag>,
    score: i64,
    is_bot: bool,
    epistemic: Option<Epistemic>,
}

impl Post {
    /// A post, from the five parts that are not optional.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedText`] when the body is blank, carries a control or non-ASCII byte, is
    /// longer than [`MAX_CONTENT_LEN`] bytes, or begins or ends with a space.
    pub fn new(
        id: PostId,
        backend: Backend,
        author: Author,
        content: &str,
        published_at: Instant,
    ) -> Result<Self, Refusal> {
        Ok(Self {
            id,
            backend,
            bridge: None,
            author,
            title: None,
            content: read_text("content", content, MAX_CONTENT_LEN)?,
            published_at,
            url: None,
            community: None,
            tags: Vec::new(),
            score: 0,
            is_bot: false,
            epistemic: None,
        })
    }

    /// The bridge this copy of the post arrived through, when it came through one.
    #[must_use]
    pub fn through(mut self, bridge: BridgeId) -> Self {
        self.bridge = Some(bridge);
        self
    }

    /// A title.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedText`] when the title is blank, carries a control or non-ASCII byte, is
    /// longer than [`MAX_NAME_LEN`] bytes, or begins or ends with a space.
    pub fn titled(mut self, title: &str) -> Result<Self, Refusal> {
        self.title = Some(read_text("title", title, MAX_NAME_LEN)?);
        Ok(self)
    }

    /// A url the post can be read at.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedIdentifier`] when the url is empty, carries whitespace, a control or
    /// non-ASCII byte, is longer than [`MAX_URL_LEN`] bytes, or begins or ends with `/`.
    pub fn linking(mut self, url: &str) -> Result<Self, Refusal> {
        self.url = Some(read_token("url", url, MAX_URL_LEN)?);
        Ok(self)
    }

    /// The community the post was posted in.
    #[must_use]
    pub fn in_community(mut self, community: Community) -> Self {
        self.community = Some(community);
        self
    }

    /// The tags the post carries. Held sorted and deduplicated, because a tag list is a set.
    #[must_use]
    pub fn with_tags(mut self, tags: Vec<Tag>) -> Self {
        let mut tags = tags;
        tags.sort();
        tags.dedup();
        self.tags = tags;
        self
    }

    /// The score its source reports for it. May be negative; the crate never clamps it.
    #[must_use]
    pub fn scored(mut self, score: i64) -> Self {
        self.score = score;
        self
    }

    /// Record that the author is a bot.
    #[must_use]
    pub fn by_bot(mut self) -> Self {
        self.is_bot = true;
        self
    }

    /// The epistemic state the post's source asserts for it.
    #[must_use]
    pub fn asserting(mut self, epistemic: Epistemic) -> Self {
        self.epistemic = Some(epistemic);
        self
    }

    /// The platform-local id.
    #[must_use]
    pub fn id(&self) -> &PostId {
        &self.id
    }

    /// The backend the post came from.
    #[must_use]
    pub fn backend(&self) -> &Backend {
        &self.backend
    }

    /// The bridge this copy arrived through, when it came through one.
    #[must_use]
    pub fn bridge(&self) -> Option<&BridgeId> {
        self.bridge.as_ref()
    }

    /// The author's handle.
    #[must_use]
    pub fn author(&self) -> &Author {
        &self.author
    }

    /// The title, when the post has one.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// The body.
    #[must_use]
    pub fn content(&self) -> &str {
        &self.content
    }

    /// When the source says the post was published.
    #[must_use]
    pub const fn published_at(&self) -> Instant {
        self.published_at
    }

    /// The url, when the post has one.
    #[must_use]
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    /// The community, when the post names one.
    #[must_use]
    pub fn community(&self) -> Option<&Community> {
        self.community.as_ref()
    }

    /// The tags, sorted.
    #[must_use]
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// The score its source reports, zero when it reports none.
    #[must_use]
    pub const fn score(&self) -> i64 {
        self.score
    }

    /// Whether the author is a bot.
    #[must_use]
    pub const fn is_bot(&self) -> bool {
        self.is_bot
    }

    /// The epistemic state its source asserts, when it asserts one.
    #[must_use]
    pub const fn epistemic(&self) -> Option<Epistemic> {
        self.epistemic
    }

    /// The identity a merge collapses on: `(backend, id)`.
    #[must_use]
    pub fn dedupe_key(&self) -> DedupeKey {
        DedupeKey {
            backend: self.backend.clone(),
            id: self.id.clone(),
        }
    }

    /// How much of the optional parts this copy carries: optional parts present, then tag count,
    /// then body length. Everything compared here is a number, so the answer does not depend on how
    /// the copies were written down.
    #[must_use]
    pub fn completeness(&self) -> (usize, usize, usize) {
        let present = [
            self.title.is_some(),
            self.url.is_some(),
            self.community.is_some(),
            self.bridge.is_some(),
            self.epistemic.is_some(),
        ]
        .iter()
        .filter(|present| **present)
        .count();
        (present, self.tags.len(), self.content.len())
    }

    /// The canonical one-line rendering: every field, in a fixed order, absent optional parts
    /// written as `-`.
    ///
    /// It is what a timeline entry prints.
    ///
    /// It is **not** a total order over posts: an absent optional part is written as `-`, so a post
    /// whose title is literally `-` renders exactly like one with no title and a `-` somewhere else.
    /// [`Self::canonical_cmp`] is the comparison for deciding between two copies.
    #[must_use]
    pub fn render(&self) -> String {
        let tags = if self.tags.is_empty() {
            "-".to_owned()
        } else {
            self.tags
                .iter()
                .map(Tag::as_str)
                .collect::<Vec<&str>>()
                .join(",")
        };
        format!(
            "{} {} author={} title={} community={} bridge={} score={} bot={} epistemic={} tags={} url={} body={}",
            self.dedupe_key(),
            self.published_at,
            self.author,
            self.title.as_deref().unwrap_or("-"),
            self.community
                .as_ref()
                .map_or("-", |community| community.as_str()),
            self.bridge.as_ref().map_or("-", |bridge| bridge.as_str()),
            self.score,
            if self.is_bot { "yes" } else { "no" },
            self.epistemic.map_or("-", Epistemic::as_str),
            tags,
            self.url.as_deref().unwrap_or("-"),
            self.content,
        )
    }

    /// A total order over every field, for choosing between two copies of one post.
    ///
    /// This is not a quality order: [`Self::completeness`] answers that, and the copy carrying more
    /// optional parts wins before this is consulted. It exists to break an exact tie
    /// deterministically, so it distinguishes any two posts that differ anywhere, and it compares
    /// presence and absence of each optional part rather than rendering it.
    ///
    /// The rendering cannot do this job: it writes an absent part as `-`, so a post whose title is
    /// literally `-` with no url renders identically to one with no title and a url of `-`. Those are
    /// different posts. Bringing them through a string made the tie-break depend on which copy the
    /// pool presented first, which is the one thing a merge must never do.
    ///
    /// The field order is fixed and stated here, and every field participates: identity, instant,
    /// author, title, content, url, community, tags, score, bot, epistemic, bridge.
    pub(crate) fn canonical_cmp(&self, other: &Self) -> Ordering {
        self.dedupe_key()
            .cmp(&other.dedupe_key())
            .then_with(|| self.published_at.cmp(&other.published_at))
            .then_with(|| self.author.cmp(&other.author))
            .then_with(|| self.title.cmp(&other.title))
            .then_with(|| self.content.cmp(&other.content))
            .then_with(|| self.url.cmp(&other.url))
            .then_with(|| self.community.cmp(&other.community))
            .then_with(|| self.tags.cmp(&other.tags))
            .then_with(|| self.score.cmp(&other.score))
            .then_with(|| self.is_bot.cmp(&other.is_bot))
            .then_with(|| self.epistemic.cmp(&other.epistemic))
            .then_with(|| self.bridge.cmp(&other.bridge))
    }
}
