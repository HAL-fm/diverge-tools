//! Syndication items in, records out.
//!
//! A syndication item is a flat object: an id, a body, an entity block holding media and hashtags,
//! and usually a timestamp. Two rules are the shape's own and are kept as the reference had them:
//!
//! - the extended entity block wins when it is not empty, because it is the one that keeps every
//!   image of a multi-image item;
//! - a media type this crate does not recognise is an image, not an unknown, because the shape
//!   labels video and a silent loop and leaves everything else a picture.
//!
//! The body is **not** flattened here. The shape states plain text, and the reference trimmed it
//! rather than stripping it, so markup a poster wrote stays in the text and a caller that renders it
//! escapes it. That is a difference from a federated status, whose body is markup by contract.
//!
//! Refused, with `None`: an item with no id, because a record with no identity cannot be deduped.
//! Everything else survives: an item with no body, no media and no hashtags is still a record, and a
//! media entry with no location is skipped rather than fatal.

use crate::config::Config;
use crate::record::{Attachment, MediaType, Record, Source, Tag, present};
use crate::shapes::{Media, SyndicationItem};
use crate::target::Target;
use crate::timestamp::Timestamp;

/// Map one syndication item, or refuse it with `None`.
#[must_use]
pub fn parse(item: &SyndicationItem<'_>, target: &Target, config: &Config) -> Option<Record> {
    let key = present(item.id_str).or_else(|| present(item.id))?;
    let author = target.author();

    let content = present(item.full_text)
        .or_else(|| present(item.text))
        .unwrap_or("")
        .trim()
        .to_owned();

    let media = if item.extended_media.is_empty() {
        item.media
    } else {
        item.extended_media
    };
    let attachments = media
        .iter()
        .filter_map(attachment)
        .collect::<Vec<Attachment>>();
    let tags = item
        .hashtags
        .iter()
        .filter_map(|name| present(*name))
        .map(|name| Tag {
            name: name.to_owned(),
        })
        .collect::<Vec<Tag>>();

    let url = present(item.url).map(str::to_owned).or_else(|| {
        config
            .syndication_url
            .as_ref()
            .map(|template| template.render(&author.handle, key))
    });

    Some(Record {
        id: format!("{}-{key}", Source::Syndication.label()),
        source: Source::Syndication,
        access: crate::record::Access::ReadOnly,
        author,
        target_handle: target.handle.clone(),
        content,
        created_at: item.created_at.and_then(Timestamp::parse),
        url,
        attachments,
        tags,
    })
}

/// One media entry, or `None` when it states no location at all.
fn attachment(media: &Media<'_>) -> Option<Attachment> {
    let url = present(media.url).or_else(|| present(media.alternate_url))?;
    let kind = match media.kind {
        Some("video" | "animated_gif") => MediaType::Video,
        _ => MediaType::Image,
    };
    Some(Attachment {
        media: kind,
        url: url.to_owned(),
        alt: present(media.alt).map(str::to_owned),
        remote_id: present(media.id).map(str::to_owned),
    })
}
