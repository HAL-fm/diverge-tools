//! The one record all four parsers produce, and the small types it is built from.
//!
//! The vocabulary is generic on purpose: `source`, `author`, `attachment`, `tag`, `target`. Nothing
//! here names a service, a deployment or an operator. A field exists because a payload can fill it,
//! and a field a payload cannot fill has an honest empty value: absent is `None`, "no attachments"
//! is an empty list.

use crate::timestamp::Timestamp;

/// Which of the four payload shapes a record came from, and which of them a target is watched as.
///
/// A target's platform is the source kind of the records it yields, so there is one enum and not
/// two. The label is also the prefix of every record id from that source: two sources cannot mint
/// the same id string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    /// A syndication item: an id, a body and entities.
    Syndication,
    /// A federated status: an HTML body and media attachments.
    FederatedStatus,
    /// A public record: a repository path, a content id and a value object.
    PublicRecord,
    /// A feed item: a guid, a title, a description and an enclosure.
    Feed,
}

impl Source {
    /// Every source, in the order this crate declares them.
    pub const ALL: [Self; 4] = [
        Self::Syndication,
        Self::FederatedStatus,
        Self::PublicRecord,
        Self::Feed,
    ];

    /// The source's label, and the prefix of every record id it produces.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Syndication => "syndication",
            Self::FederatedStatus => "federated-status",
            Self::PublicRecord => "public-record",
            Self::Feed => "feed",
        }
    }

    /// The source a label names, or `None` for a label this crate does not declare.
    ///
    /// The comparison is exact: the labels are identifiers, not a display vocabulary, so case and
    /// surrounding whitespace are significant and a near miss is not silently accepted.
    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|source| source.label() == label)
    }
}

/// What a record may be used for.
///
/// There is one variant and no constructor for another, so "this record is read-only" is a property
/// of the type rather than a flag a caller could flip. A record that reached this crate's output is
/// a copy of something somebody else published: it is a value to compare, sort, store or display,
/// and it is not an instruction to write anywhere. The write side is
/// [`crate::ingest::Action`]'s to refuse, and it refuses everything it has not declared a read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Access {
    /// The record is a copy of a published item. It is never a target of a write.
    ReadOnly,
}

impl Access {
    /// Whether the record may be written to. Always `false`: there is no other variant.
    #[must_use]
    pub const fn is_writable(self) -> bool {
        false
    }
}

/// What kind of media an attachment carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MediaType {
    /// A still image.
    Image,
    /// A moving image, including a silent loop.
    Video,
    /// Sound.
    Audio,
    /// The payload did not say, or said something this crate does not map.
    Unknown,
}

impl MediaType {
    /// The kind's label, for vectors and for a caller's own rendering.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Unknown => "unknown",
        }
    }
}

/// One media object a record carries.
///
/// `remote_id` is the source's own handle for the object, kept opaque so a record round-tripped
/// through this crate does not lose the identity the source can look it up by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    /// The kind of media.
    pub media: MediaType,
    /// Where the object is. Never empty: an attachment with no location is not produced.
    pub url: String,
    /// The description the author supplied, when they supplied one.
    pub alt: Option<String>,
    /// The source's own identifier for the object, when it stated one.
    pub remote_id: Option<String>,
}

/// One label a record carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// The label as the source wrote it.
    pub name: String,
}

/// Who wrote a record.
///
/// The author is the watched target, not a field read out of the payload: a payload that names its
/// own author would let a syndication mirror attribute one account's words to another. `handle` is
/// the cleaned form of the target's handle; the record also carries the handle exactly as it was
/// registered, in [`Record::target_handle`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    /// The account handle, cleaned of the presentation prefix by [`crate::Target::clean_handle`].
    pub handle: String,
    /// A human-facing name. Falls back to the cleaned handle, the way the reference fell back.
    pub display_name: String,
}

/// One ingested item: the single shape all four sources map into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    /// The id this crate mints: the source's label, a `-`, and the source's own key.
    ///
    /// It is a pure function of the payload and the target, so the same item ingested twice - in one
    /// process or in two - has the same id and dedupes.
    pub id: String,
    /// Which payload shape this came from.
    pub source: Source,
    /// What the record may be used for. Always [`Access::ReadOnly`].
    pub access: Access,
    /// Who wrote it: the target.
    pub author: Author,
    /// The watched target's handle exactly as it was registered, punctuation and all.
    ///
    /// This is deliberately not the cleaned handle. It is the key a caller joins the record back to
    /// its target with, and cleaning it here would make two different registrations collide.
    pub target_handle: String,
    /// The body as plain text.
    pub content: String,
    /// When it was published, or `None` when the payload stated no readable time.
    ///
    /// `None` is a fact about the payload, not a fallback to the clock: see [`crate::timestamp`].
    pub created_at: Option<Timestamp>,
    /// The permalink the payload gave, or the one the caller's template builds, or `None`.
    pub url: Option<String>,
    /// Media, in the order the payload listed it.
    pub attachments: Vec<Attachment>,
    /// Labels, in the order the payload listed them.
    pub tags: Vec<Tag>,
}

impl Record {
    /// Whether the record may be written to. Always `false`.
    #[must_use]
    pub const fn is_writable(&self) -> bool {
        self.access.is_writable()
    }

    /// The source's label, and the prefix of the record's id.
    #[must_use]
    pub const fn source_label(&self) -> &'static str {
        self.source.label()
    }
}

/// `Some(value)` when it is present and not empty.
pub(crate) fn present(value: Option<&str>) -> Option<&str> {
    value.filter(|text| !text.is_empty())
}
