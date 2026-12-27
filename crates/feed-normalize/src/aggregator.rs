//! Link-aggregator post views in, canonical records out, with a lifecycle state derived by rule.
//!
//! A post view carries more than a status: a title, a body, a thumbnail, an embedded link, a
//! community, four deliberation counts and a flag saying the author is automated. This mapper reads
//! the body as untrusted HTML, keeps the title only when it says something the body does not, and
//! derives one [`Epistemic`] state from the counts and the labels.
//!
//! # The lifecycle rule
//!
//! Applied in this order, first match wins, and each step is a fact the caller declared in
//! [`EpistemicRules`]:
//!
//! 1. **Crystallized.** A label equal, case-insensitively, to one of the rules' settled labels, or a
//!    graduation marker in the body. The marker is the identifier the body names, kept on the record
//!    as `graduated_ref`, so the record says *what* settled the claim and not only that it did.
//! 2. **Contested.** Any downvote at all, and either as many downvotes as upvotes or a reply count
//!    at or above the declared ceiling with a score at or below its own ceiling. The second arm is
//!    the one that catches a claim being argued about rather than merely disliked.
//! 3. **Corroborated.** A score at or above the declared score, or enough upvotes with no downvote
//!    at all.
//! 4. **Hypothesis.** Everything else.
//!
//! With no thresholds declared, steps 2 to 4 do not run and `epistemic` is `None`: the counts are
//! recorded, and this crate does not decide what they mean. Steps 1 still run, because a tag or a
//! marker names a decision somebody already took.
//!
//! # What is refused
//!
//! No id, or no published timestamp, or a timestamp this crate cannot read: `None`. A view with no
//! counts has zero of each, which is the reference's `or 0`, and is not the same thing as a view
//! refused for having no counts - a brand new post genuinely is all zeroes.
//!
//! # Ordering
//!
//! [`parse_posts`] preserves the order of the page it was given. Nothing here sorts: a caller that
//! wants a timeline orders it, and this crate does not hide that choice inside a mapper.

use crate::config::{AggregatorRules, Config, EpistemicRules, EpistemicThresholds};
use crate::microblog::present;
use crate::record::{Attachment, Author, Bridge, Epistemic, MediaType, Origin, Post, Tag};
use crate::text::strip_html;
use crate::time::Timestamp;

/// One post view, as the adapter read it out of the source's payload.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PostView<'a> {
    /// The post itself.
    pub post: AggregatedPost<'a>,
    /// The account that wrote it.
    pub author: Option<AggregatorAuthor<'a>>,
    /// The community's title, when the source states one.
    pub community_title: Option<&'a str>,
    /// The deliberation counts.
    pub counts: Option<Counts>,
    /// The thumbnail, when one is attached.
    pub thumbnail: Option<MediaRef<'a>>,
    /// The link the post is about, when it is about one.
    pub embed_url: Option<&'a str>,
    /// The post this one answers, when it is a reply.
    pub reply_to_post: Option<&'a str>,
}

/// The post half of a view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AggregatedPost<'a> {
    /// The source's identifier for the post.
    pub id: Option<&'a str>,
    /// The title, when the shape has one.
    pub title: Option<&'a str>,
    /// The body, as HTML. Untrusted: it goes through [`strip_html`].
    pub body: Option<&'a str>,
    /// The permalink the source gave.
    pub url: Option<&'a str>,
    /// The link the post is about, when the post is about one.
    ///
    /// This is the field the source keeps beside the permalink, not the permalink itself: a post can
    /// point at an article and still live somewhere else.
    pub link: Option<&'a str>,
    /// When it was published.
    pub published: Option<&'a str>,
    /// When it was last edited.
    pub updated: Option<&'a str>,
    /// The labels the post carries.
    pub tags: &'a [&'a str],
}

/// The account half of a view.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AggregatorAuthor<'a> {
    /// The account's home resource, a path whose last segment is the handle.
    pub actor: Option<&'a str>,
    /// The name the account displays.
    pub display_name: Option<&'a str>,
    /// A short account name, used when no display name is stated.
    pub name: Option<&'a str>,
    /// Whether the source marks the account as automated.
    pub bot: bool,
}

/// The four counts a view states.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// The deliberation score.
    pub score: Option<i64>,
    /// Upvotes.
    pub upvotes: Option<i64>,
    /// Downvotes.
    pub downvotes: Option<i64>,
    /// Replies.
    pub comments: Option<i64>,
}

/// A media reference: a location, a description and, when known, a size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MediaRef<'a> {
    /// Where the object is.
    pub url: Option<&'a str>,
    /// The description the author wrote.
    pub alt: Option<&'a str>,
    /// Width in pixels.
    pub width: Option<u32>,
    /// Height in pixels.
    pub height: Option<u32>,
}

/// Map one post view, or refuse it with `None`.
#[must_use]
pub fn parse_post(view: &PostView<'_>, config: &Config) -> Option<Post> {
    let post = &view.post;
    let id = post.id?;
    let created_at = Timestamp::parse(post.published?)?;
    let rules = &config.aggregator;

    let counts = view.counts.unwrap_or_default();
    let score = counts.score.unwrap_or(0);
    let upvotes = counts.upvotes.unwrap_or(0);
    let downvotes = counts.downvotes.unwrap_or(0);
    let comments = counts.comments.unwrap_or(0);

    let mut attachments: Vec<Attachment> = Vec::new();
    if let Some(thumbnail) = view.thumbnail
        && let Some(url) = present(thumbnail.url)
    {
        attachments.push(Attachment {
            media: MediaType::Image,
            url: url.to_owned(),
            alt: present(thumbnail.alt).map(str::to_owned),
            remote_id: None,
            width: thumbnail.width,
            height: thumbnail.height,
            blurhash: None,
        });
    }
    let embed_url = present(view.embed_url);
    if let Some(url) = embed_url
        && !attachments.iter().any(|attachment| attachment.url == url)
    {
        attachments.push(Attachment {
            media: MediaType::Link,
            url: url.to_owned(),
            alt: None,
            remote_id: None,
            width: None,
            height: None,
            blurhash: None,
        });
    }

    let title = present(post.title)
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let body = strip_html(post.body.unwrap_or(""));
    let content = match (title, body.is_empty()) {
        (Some(title), false) if !body.contains(title) => format!("[{title}]\n\n{body}"),
        (_, false) => body,
        (Some(title), true) => title.to_owned(),
        (None, true) => String::new(),
    };

    let tags = post
        .tags
        .iter()
        .filter_map(|name| {
            let name = present(Some(*name))?;
            Some(Tag {
                name: name.to_owned(),
                url: mention_url(name, rules),
            })
        })
        .collect::<Vec<Tag>>();

    let community = present(view.community_title)
        .map(str::to_owned)
        .or_else(|| community_from_tags(post.tags, rules));

    let author = view.author.unwrap_or_default();
    let (epistemic, graduated_ref) = classify(
        score,
        upvotes,
        downvotes,
        comments,
        &tags,
        &content,
        &rules.epistemic,
    );

    Some(Post {
        id: id.to_owned(),
        origin: Origin::Aggregator,
        author: Author {
            handle: actor_handle(author.actor),
            display_name: present(author.display_name)
                .or_else(|| present(author.name))
                .unwrap_or("")
                .to_owned(),
            bridge: Bridge::Native,
            homeserver: None,
            local: None,
        },
        title: title.map(str::to_owned),
        content,
        created_at,
        updated_at: post.updated.and_then(Timestamp::parse),
        url: present(post.url).map(str::to_owned),
        evidence_url: embed_url.or_else(|| present(post.link)).map(str::to_owned),
        attachments,
        tags,
        community,
        in_reply_to: present(view.reply_to_post).map(str::to_owned),
        reactions: Vec::new(),
        visibility: None,
        score,
        upvotes,
        downvotes,
        comments,
        is_agent: author.bot,
        epistemic,
        graduated_ref,
    })
}

/// Map a page of post views, dropping the ones [`parse_post`] refused and preserving page order.
#[must_use]
pub fn parse_posts(views: &[PostView<'_>], config: &Config) -> Vec<Post> {
    views
        .iter()
        .filter_map(|view| parse_post(view, config))
        .collect()
}

/// The derived lifecycle state, and the identifier that settled the claim when one did.
///
/// Exposed because a caller that stores counts without a derived state - see
/// [`EpistemicRules::thresholds`] - still wants to ask the same question later without re-mapping the
/// record.
#[must_use]
pub fn classify(
    score: i64,
    upvotes: i64,
    downvotes: i64,
    comments: i64,
    tags: &[Tag],
    content: &str,
    rules: &EpistemicRules,
) -> (Option<Epistemic>, Option<String>) {
    let marker = find_marker(content, &rules.graduation_markers);
    let settled = rules
        .crystallized_tags
        .iter()
        .chain(&rules.graduated_tags)
        .any(|declared| {
            tags.iter()
                .any(|tag| tag.name.to_lowercase() == declared.to_lowercase())
        });
    if settled || marker.is_some() {
        return (Some(Epistemic::Crystallized), marker);
    }

    let Some(thresholds) = rules.thresholds else {
        return (None, None);
    };
    if is_contested(score, upvotes, downvotes, comments, &thresholds) {
        return (Some(Epistemic::Contested), None);
    }
    if is_corroborated(score, upvotes, downvotes, &thresholds) {
        return (Some(Epistemic::Corroborated), None);
    }
    (Some(Epistemic::Hypothesis), None)
}

fn is_contested(
    score: i64,
    upvotes: i64,
    downvotes: i64,
    comments: i64,
    thresholds: &EpistemicThresholds,
) -> bool {
    downvotes > 0
        && (downvotes >= upvotes
            || (comments >= thresholds.contested_comments
                && score <= thresholds.contested_score_ceiling))
}

fn is_corroborated(
    score: i64,
    upvotes: i64,
    downvotes: i64,
    thresholds: &EpistemicThresholds,
) -> bool {
    score >= thresholds.corroborated_score
        || (upvotes >= thresholds.corroborated_upvotes && downvotes == 0)
}

/// The first graduation marker in the body, as the identifier it stands for.
///
/// A marker only counts when it begins at a word boundary, is followed by at least one character of
/// the identifier alphabet, and the identifier then ends on a word character - which is what makes
/// `see urn:example:one. done` yield `urn:example:one` and not the full stop. When several markers
/// are present the earliest position wins, and a tie goes to the earlier declaration.
fn find_marker(content: &str, markers: &[String]) -> Option<String> {
    let bytes = content.as_bytes();
    let mut best: Option<(usize, usize)> = None;
    for (index, marker) in markers.iter().enumerate() {
        let mut at = 0_usize;
        while let Some(found) = find_from(bytes, at, marker.as_bytes()) {
            if is_boundary_before(bytes, found)
                && token_end(bytes, found, marker.len()) > found + marker.len()
            {
                let better = best.is_none_or(|(position, declared)| {
                    found < position || (found == position && index < declared)
                });
                if better {
                    best = Some((found, index));
                }
                break;
            }
            at = found + 1;
        }
    }
    let (found, index) = best?;
    let end = token_end(bytes, found, markers[index].len());
    Some(content[found..end].to_owned())
}

fn find_from(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() || from >= haystack.len() {
        return None;
    }
    let last = haystack.len() - needle.len();
    let mut at = from;
    while at <= last {
        if haystack[at..at + needle.len()] == *needle {
            return Some(at);
        }
        at += 1;
    }
    None
}

/// Whether a match at `at` begins a word, which is where an identifier may start.
fn is_boundary_before(bytes: &[u8], at: usize) -> bool {
    at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_')
}

/// The end of the identifier that starts at `at`, after consuming the marker and then the alphabet,
/// with any trailing punctuation removed so the last character is one the identifier can end on.
fn token_end(bytes: &[u8], at: usize, marker_len: usize) -> usize {
    let mut end = at + marker_len;
    while end < bytes.len() && is_identifier_byte(bytes[end]) {
        end += 1;
    }
    while end > at + marker_len && !is_word_byte(bytes[end - 1]) {
        end -= 1;
    }
    end
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-')
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The handle a home resource names: the last path segment, ignoring a trailing slash.
fn actor_handle(actor: Option<&str>) -> String {
    present(actor)
        .map(|actor| {
            actor
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_owned()
        })
        .unwrap_or_default()
}

/// The link a mention-shaped label resolves to, when the caller declared a template.
fn mention_url(name: &str, rules: &AggregatorRules) -> Option<String> {
    let template = rules.mention_url_template.as_deref()?;
    let (user, host) = mention_parts(name)?;
    Some(template.replace("{user}", user).replace("{host}", host))
}

fn mention_parts(name: &str) -> Option<(&str, &str)> {
    let rest = name.strip_prefix('@')?;
    let (user, host) = rest.rsplit_once('@')?;
    if user.is_empty() || host.is_empty() {
        return None;
    }
    if !is_word_run(user) || !is_word_run(host) {
        return None;
    }
    Some((user, host))
}

fn is_word_run(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

/// The first community label among the tags, with the caller's prefix removed.
fn community_from_tags(tags: &[&str], rules: &AggregatorRules) -> Option<String> {
    let prefix = rules.community_prefix.as_deref()?;
    for name in tags {
        if let Some(rest) = name.strip_prefix(prefix) {
            let label = rest.split('@').next().unwrap_or("");
            if !label.is_empty() {
                return Some(label.to_owned());
            }
        }
    }
    None
}
