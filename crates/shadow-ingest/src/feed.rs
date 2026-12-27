//! Feed items in, records out.
//!
//! A feed item is the only shape with a title, and the only one whose id was not stable. Both are
//! this module's subject.
//!
//! # The id is the guid, or a digest of it
//!
//! The reference built the id as `abs(hash(guid)) % 10_000_000_000`. That hash is salted per
//! process, so the same item got a different id after every restart and nothing deduped. Here the id
//! is a pure function of the guid:
//!
//! - a guid that is a **stable token** - between 1 and 96 bytes, every one of them ASCII graphic, so
//!   no whitespace and no control character - is used verbatim, and the record id is `feed-<guid>`;
//! - anything else is hashed, and the record id is `feed-digest-<16 lowercase hex digits>` of the
//!   FNV-1a 64-bit digest of the guid's bytes.
//!
//! The digest is spelled out rather than pulled in: it is one multiply and one exclusive-or per
//! byte, it is identical on every host and in every process, and the constant is in the source. It
//! is not a security primitive and is not used as one - it is a name for a string too odd to be a
//! name itself. The `digest-` prefix keeps the two forms in separate namespaces, so a guid that
//! happens to spell a digest is still used verbatim.
//!
//! # The body
//!
//! Content is the title, a blank line and the description when both exist and differ; the title
//! when only it exists; the description when only it exists; and no record at all when neither does.
//! The description is markup and goes through [`crate::text::strip_html`]; the title is text and is
//! only trimmed, which is what the reference did. The title is not carried beside the content: the
//! reference composed it into the body and left its title field empty, so a caller that wants the
//! two parts again has the blank line between them, and nothing here invents a second copy.
//!
//! # The time, and the fallback chain that was dead
//!
//! The reference read the item's date, parsed it, and then decided whether to try the ISO grammar by
//! asking whether the parsed value equalled the wall clock. It never did, so the ISO grammar was
//! never reached and an ISO-dated item got the wall clock. Here one date field is chosen by
//! precedence and [`Timestamp::parse`] tries its grammars in a stated order, each judged on its own
//! result. A date no grammar reads leaves the record with no time.
//!
//! # The location
//!
//! The item's own link, then the target's endpoint, then [`Config::feed_placeholder`] rendered
//! against the cleaned handle and the key. The reference's third fallback was a fixed host and the
//! guid; with no placeholder declared there is no third fallback and the location is `None`.

use crate::config::Config;
use crate::record::{Access, Attachment, MediaType, Record, Source, present};
use crate::shapes::{Enclosure, FeedItem};
use crate::target::Target;
use crate::text::strip_html;
use crate::timestamp::Timestamp;

/// The longest guid this crate will use verbatim.
const MAX_TOKEN_BYTES: usize = 96;

/// FNV-1a's 64-bit offset basis.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// FNV-1a's 64-bit prime.
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Map one feed item, or refuse it with `None`.
#[must_use]
pub fn parse(item: &FeedItem<'_>, target: &Target, config: &Config) -> Option<Record> {
    let guid = present(item.guid)
        .or_else(|| present(item.id))
        .or_else(|| present(item.link))?;

    let title = present(item.title).unwrap_or("").trim();
    let description = present(item.description)
        .or_else(|| present(item.summary))
        .or_else(|| present(item.content))
        .unwrap_or("");
    let description = strip_html(description);

    let content = if !title.is_empty() && !description.is_empty() && description != title {
        format!("{title}\n\n{description}")
    } else if !title.is_empty() {
        title.to_owned()
    } else {
        description
    };
    if content.is_empty() {
        return None;
    }

    let key = stable_key(guid);
    let author = target.author();

    let date = present(item.pub_date)
        .or_else(|| present(item.published))
        .or_else(|| present(item.updated));
    let created_at = date.and_then(Timestamp::parse);

    let attachments = item
        .enclosure
        .as_ref()
        .and_then(attachment)
        .into_iter()
        .collect::<Vec<Attachment>>();

    let url = present(item.link)
        .map(str::to_owned)
        .or_else(|| {
            target
                .endpoint_url
                .as_deref()
                .filter(|endpoint| !endpoint.is_empty())
                .map(str::to_owned)
        })
        .or_else(|| {
            config
                .feed_placeholder
                .as_ref()
                .map(|template| template.render(&author.handle, &key))
        });

    Some(Record {
        id: format!("{}-{key}", Source::Feed.label()),
        source: Source::Feed,
        access: Access::ReadOnly,
        author,
        target_handle: target.handle.clone(),
        content,
        created_at,
        url,
        attachments,
        tags: Vec::new(),
    })
}

/// The key part of the record id: the guid itself, or a digest of it.
///
/// This is the whole of the fix for an id built from a per-process salted hash: every branch is a
/// function of the guid's bytes and nothing else.
#[must_use]
pub fn stable_key(guid: &str) -> String {
    if is_stable_token(guid) {
        guid.to_owned()
    } else {
        format!("digest-{:016x}", fnv1a64(guid.as_bytes()))
    }
}

/// Whether a guid can stand as an identifier without being encoded first.
///
/// ASCII graphic only, 1 to 96 bytes: no whitespace, no control character, and short enough that a
/// record id stays a field rather than a document.
#[must_use]
pub fn is_stable_token(guid: &str) -> bool {
    !guid.is_empty()
        && guid.len() <= MAX_TOKEN_BYTES
        && guid.bytes().all(|byte| byte.is_ascii_graphic())
}

/// The FNV-1a 64-bit digest of a byte string.
#[must_use]
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

/// The enclosure as one attachment, typed by its MIME type.
fn attachment(enclosure: &Enclosure<'_>) -> Option<Attachment> {
    let url = present(enclosure.url)?;
    let mime = enclosure.mime.unwrap_or("").to_ascii_lowercase();
    let media = if mime.contains("image") {
        MediaType::Image
    } else if mime.contains("video") {
        MediaType::Video
    } else if mime.contains("audio") {
        MediaType::Audio
    } else {
        MediaType::Unknown
    };
    Some(Attachment {
        media,
        url: url.to_owned(),
        alt: None,
        remote_id: None,
    })
}
