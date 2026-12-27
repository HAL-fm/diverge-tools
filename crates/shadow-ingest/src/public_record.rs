//! Public records in, records out.
//!
//! A public record is a repository entry: a path that names it, a content id, and a value object
//! holding the body. Two rules are the shape's own:
//!
//! - the key is the path's last segment, and the content id's first twelve characters when the path
//!   has no segment to take. Neither a path nor a content id means no record, because there is
//!   nothing to key it by;
//! - the body is the value object, or the record itself when it carries no value.
//!
//! The embed is read only when the payload's embed type equals [`Config::image_embed_kind`], which
//! the caller declares. The reference compared it against one literal identifier, so it read images
//! from one network's records and from nothing else; a caller that watches two networks declares one
//! type per parse, or none and gets no images. An image's location is its thumbnail, falling back to
//! the link to the original object. No other embed kind contributes anything: a link card is not an
//! image, and guessing one would invent an attachment.
//!
//! The location is [`Config::public_record_url`] rendered against the target's cleaned handle and
//! the key. The path a record states is not a web location, so there is nothing to prefer over the
//! template; with none declared, the location is `None`.

use crate::config::Config;
use crate::record::{Access, Attachment, MediaType, Record, Source, present};
use crate::shapes::{EmbedImage, PublicRecord, RecordBody};
use crate::target::Target;
use crate::timestamp::Timestamp;

/// How many characters of a content id stand in for a key.
const CID_KEY_CHARS: usize = 12;

/// Map one public record, or refuse it with `None`.
#[must_use]
pub fn parse(record: &PublicRecord<'_>, target: &Target, config: &Config) -> Option<Record> {
    let uri = present(record.uri);
    let cid = present(record.cid);
    if uri.is_none() && cid.is_none() {
        return None;
    }
    let key = match uri {
        Some(path) if path.contains('/') => path.rsplit('/').next().unwrap_or("").to_owned(),
        Some(_) | None => cid
            .unwrap_or("")
            .chars()
            .take(CID_KEY_CHARS)
            .collect::<String>(),
    };

    let body: RecordBody<'_> = record.value.unwrap_or(record.record);
    let author = target.author();
    let content = present(body.text).unwrap_or("").trim().to_owned();

    let mut attachments = Vec::new();
    if let Some(kind) = &config.image_embed_kind
        && present(body.embed_kind) == Some(kind.as_str())
    {
        attachments.extend(body.images.iter().filter_map(image));
    }

    let url = config
        .public_record_url
        .as_ref()
        .map(|template| template.render(&author.handle, &key));

    Some(Record {
        id: format!("{}-{key}", Source::PublicRecord.label()),
        source: Source::PublicRecord,
        access: Access::ReadOnly,
        author,
        target_handle: target.handle.clone(),
        content,
        created_at: body.created_at.and_then(Timestamp::parse),
        url,
        attachments,
        tags: Vec::new(),
    })
}

/// One embedded image, or `None` when it has neither a thumbnail nor a link to the original.
fn image(image: &EmbedImage<'_>) -> Option<Attachment> {
    let url = present(image.thumb).or_else(|| present(image.blob_link))?;
    Some(Attachment {
        media: MediaType::Image,
        url: url.to_owned(),
        alt: present(image.alt).map(str::to_owned),
        remote_id: None,
    })
}
