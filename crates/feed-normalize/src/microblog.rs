//! Microblog statuses in, canonical records out.
//!
//! A status is the smallest source shape: an id, an author, an HTML body, some media, some labels, a
//! timestamp and sometimes a visibility. The mapper reads no configuration, because none of those is
//! a fact about a deployment.
//!
//! # What is refused, and how
//!
//! - **No id** - `None`. The reference refused a status without one, and a record with no identity
//!   cannot be deduped, replied to or reacted to.
//! - **No timestamp, or one this crate cannot read** - `None`. The reference did the same, and a
//!   record whose creation time is unknown cannot be ordered against anything.
//! - **A media entry with no location** - skipped, the status survives. Returns `None` from the
//!   attachment mapper, which the status mapper filters out; the reference skipped it the same way.
//! - **A tag with no name** - skipped.
//!
//! Nothing else is fatal. A status with no body, no media and no labels is still a record: it may be
//! a post whose whole content is an attachment, or a federation artifact with the body elided, and
//! the caller can decide what to do with an empty body.
//!
//! # Ordering
//!
//! [`parse_statuses`] preserves the page order it was given, including for the records it skips, so
//! the result is the input with unusable statuses deleted and nothing else reordered. The reference's
//! list comprehension did the same, and a caller that wants newest-first sorts afterwards.

use crate::record::{Attachment, Author, Bridge, MediaType, Origin, Post, Tag};
use crate::text::strip_html;
use crate::time::Timestamp;

/// One status, as the adapter read it out of the source's payload.
///
/// The shape is flat on purpose. The source nests some of it - a body under a content key, dimensions
/// under a metadata key - and flattening it is the adapter's job, because this crate has no JSON
/// reader and will not grow one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Status<'a> {
    /// The source's identifier for the status.
    pub id: Option<&'a str>,
    /// The account that wrote it.
    pub author: Option<Account<'a>>,
    /// When it was published, as text: see [`crate::time::Timestamp::parse`] for the accepted shapes.
    pub created_at: Option<&'a str>,
    /// The body, as HTML. Untrusted: it goes through [`strip_html`].
    pub content: Option<&'a str>,
    /// The permalink the source gave.
    pub url: Option<&'a str>,
    /// A second permalink the source may have given instead.
    pub uri: Option<&'a str>,
    /// Media, in the order the source listed it.
    pub media: &'a [StatusMedia<'a>],
    /// Labels, in the order the source listed them.
    pub tags: &'a [StatusTag<'a>],
    /// The id of the status this one answers.
    pub in_reply_to: Option<&'a str>,
    /// The visibility the source stated, verbatim.
    pub visibility: Option<&'a str>,
}

/// The account a status credits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Account<'a> {
    /// The account handle the source states, which is usually already `user` or `user@host`.
    pub handle: Option<&'a str>,
    /// The name the account displays.
    pub display_name: Option<&'a str>,
}

/// One media entry of a status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatusMedia<'a> {
    /// The source's identifier for the object.
    pub id: Option<&'a str>,
    /// The source's kind word: `image`, `video`, `gifv`, `audio`, or something else.
    pub kind: Option<&'a str>,
    /// Where the object is.
    pub url: Option<&'a str>,
    /// A preview location, used when no full location is stated.
    pub preview_url: Option<&'a str>,
    /// The description the author wrote.
    pub description: Option<&'a str>,
    /// Width in pixels, already resolved by the adapter.
    pub width: Option<u32>,
    /// Height in pixels, already resolved by the adapter.
    pub height: Option<u32>,
    /// The placeholder gradient, when the source supplied one.
    pub blurhash: Option<&'a str>,
}

/// One label of a status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StatusTag<'a> {
    /// The label.
    pub name: Option<&'a str>,
    /// Where the source says the label resolves.
    pub url: Option<&'a str>,
}

/// Map one status, or refuse it with `None`.
#[must_use]
pub fn parse_status(status: &Status<'_>) -> Option<Post> {
    let id = status.id?;
    let created_at = Timestamp::parse(status.created_at?)?;

    let handle = status
        .author
        .and_then(|account| account.handle)
        .unwrap_or("");
    let stated_name = status
        .author
        .and_then(|account| account.display_name)
        .filter(|name| !name.is_empty());
    let display_name = stated_name.unwrap_or(handle).to_owned();

    let attachments = status
        .media
        .iter()
        .filter_map(parse_attachment)
        .collect::<Vec<Attachment>>();
    let tags = status
        .tags
        .iter()
        .filter_map(|tag| {
            present(tag.name).map(|name| Tag {
                name: name.to_owned(),
                url: present(tag.url).map(str::to_owned),
            })
        })
        .collect::<Vec<Tag>>();

    Some(Post {
        id: id.to_owned(),
        origin: Origin::Microblog,
        author: Author {
            handle: handle.to_owned(),
            display_name,
            bridge: Bridge::Native,
            homeserver: None,
            local: None,
        },
        title: None,
        content: strip_html(status.content.unwrap_or("")),
        created_at,
        updated_at: None,
        url: present(status.url)
            .or_else(|| present(status.uri))
            .map(str::to_owned),
        evidence_url: None,
        attachments,
        tags,
        community: None,
        in_reply_to: present(status.in_reply_to).map(str::to_owned),
        reactions: Vec::new(),
        visibility: status
            .visibility
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty()),
        score: 0,
        upvotes: 0,
        downvotes: 0,
        comments: 0,
        is_agent: false,
        epistemic: None,
        graduated_ref: None,
    })
}

/// Map a page of statuses, dropping the ones [`parse_status`] refused and preserving page order.
#[must_use]
pub fn parse_statuses(statuses: &[Status<'_>]) -> Vec<Post> {
    statuses.iter().filter_map(parse_status).collect()
}

/// Map one media entry, or `None` when it cannot be shown, because it has no location.
#[must_use]
pub fn parse_attachment(media: &StatusMedia<'_>) -> Option<Attachment> {
    let url = present(media.url).or_else(|| present(media.preview_url))?;
    Some(Attachment {
        media: media_type(media.kind),
        url: url.to_owned(),
        alt: present(media.description).map(str::to_owned),
        remote_id: present(media.id).map(str::to_owned),
        width: media.width,
        height: media.height,
        blurhash: present(media.blurhash).map(str::to_owned),
    })
}

/// The source's kind word as a [`MediaType`].
///
/// The words are the source shape's own and are matched exactly, lower case: this is the one
/// vocabulary in the crate that is a property of the shape rather than of a deployment. A silent
/// loop is a video, which is what the reference decided, and anything else is [`MediaType::Unknown`]
/// rather than a guess.
#[must_use]
pub fn media_type(kind: Option<&str>) -> MediaType {
    match kind {
        Some("image") => MediaType::Image,
        Some("video" | "gifv") => MediaType::Video,
        Some("audio") => MediaType::Audio,
        _ => MediaType::Unknown,
    }
}

/// `Some(value)` when it is present and not empty.
pub(crate) fn present(value: Option<&str>) -> Option<&str> {
    value.filter(|text| !text.is_empty())
}
