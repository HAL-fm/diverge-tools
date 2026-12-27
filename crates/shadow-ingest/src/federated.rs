//! Federated statuses in, records out.
//!
//! A federated status is the one shape whose body is markup by contract, so its text goes through
//! the scanner in [`crate::text`] and comes out flat. Two rules are the shape's own:
//!
//! - media is read from the attachment list and takes the plain `url`, falling back to the preview
//!   location the shape states for a video or a silent loop;
//! - a silent loop is typed as a video, and every other recognised kind is an image.
//!
//! The location is the status's own when it states one. The reference invented one from a single
//! public instance for every status that did not; here the fallback is [`Config::federated_url`]
//! rendered against the target's cleaned handle and the status id, and with no template the location
//! is [`None`]. A `name@instance` handle is not mangled into a path segment by this crate: it is
//! substituted as the handle it is, and a caller that wants a bare local name writes the template
//! for its own deployment.
//!
//! Refused, with `None`: a status with no id. Everything else survives, including a status with an
//! empty body, which may be a post whose content is entirely an attachment.

use crate::config::Config;
use crate::record::{Access, Attachment, MediaType, Record, Source, Tag, present};
use crate::shapes::{FederatedStatus, Media};
use crate::target::Target;
use crate::text::strip_html;
use crate::timestamp::Timestamp;

/// Map one federated status, or refuse it with `None`.
#[must_use]
pub fn parse(status: &FederatedStatus<'_>, target: &Target, config: &Config) -> Option<Record> {
    let key = present(status.id)?;
    let author = target.author();

    let content = status.content.map(strip_html).unwrap_or_default();
    let attachments = status
        .media
        .iter()
        .filter_map(attachment)
        .collect::<Vec<Attachment>>();
    let tags = status
        .tags
        .iter()
        .filter_map(|name| present(*name))
        .map(|name| Tag {
            name: name.to_owned(),
        })
        .collect::<Vec<Tag>>();

    let url = present(status.url).map(str::to_owned).or_else(|| {
        config
            .federated_url
            .as_ref()
            .map(|template| template.render(&author.handle, key))
    });

    Some(Record {
        id: format!("{}-{key}", Source::FederatedStatus.label()),
        source: Source::FederatedStatus,
        access: Access::ReadOnly,
        author,
        target_handle: target.handle.clone(),
        content,
        created_at: status.created_at.and_then(Timestamp::parse),
        url,
        attachments,
        tags,
    })
}

/// One attachment, or `None` when it states no location at all.
fn attachment(media: &Media<'_>) -> Option<Attachment> {
    let url = present(media.url).or_else(|| present(media.alternate_url))?;
    let kind = match media.kind {
        Some("video" | "gifv") => MediaType::Video,
        _ => MediaType::Image,
    };
    Some(Attachment {
        media: kind,
        url: url.to_owned(),
        alt: present(media.alt).map(str::to_owned),
        remote_id: present(media.id).map(str::to_owned),
    })
}
