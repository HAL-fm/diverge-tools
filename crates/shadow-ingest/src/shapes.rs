//! The four payload shapes, as a caller's adapter flattens them.
//!
//! This crate has no JSON reader. A shape is a flat struct of borrowed strings, and getting from a
//! payload's nesting to that struct is the adapter's job: which key a field came from is a fact
//! about the payload source, while *which field wins when both are present* is behaviour, and
//! behaviour lives here. That is why a shape carries both alternatives (`id_str` and `id`,
//! `full_text` and `text`) instead of the adapter resolving them: a rule an adapter applies is a
//! rule this crate cannot test, and precedence is where the two implementations would quietly
//! disagree.
//!
//! Every field is `Option` or an empty slice. Nothing has a default, and an absent field is `None`,
//! never `""`.

/// One media entry, in the shape the payload stated it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Media<'a> {
    /// The source's identifier for the object.
    pub id: Option<&'a str>,
    /// Where the object is.
    pub url: Option<&'a str>,
    /// The second location the shape states for the same object, used when `url` is absent.
    ///
    /// A syndication payload states a plain-http copy of the same object; a federated status states
    /// a preview. The adapter maps whichever the payload has into this one field, and each parser
    /// states that it is the fallback.
    pub alternate_url: Option<&'a str>,
    /// The source's kind word: `photo`, `video`, `animated_gif`, `image`, `gifv`, or another.
    pub kind: Option<&'a str>,
    /// The description the author wrote.
    pub alt: Option<&'a str>,
}

/// A syndication item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyndicationItem<'a> {
    /// The string form of the item's identifier, which wins over [`Self::id`].
    pub id_str: Option<&'a str>,
    /// The numeric form of the item's identifier.
    pub id: Option<&'a str>,
    /// The full body, which wins over [`Self::text`].
    pub full_text: Option<&'a str>,
    /// The possibly truncated body.
    pub text: Option<&'a str>,
    /// When it was published, as text: see [`crate::Timestamp::parse`].
    pub created_at: Option<&'a str>,
    /// A permalink the payload states, when it states one.
    pub url: Option<&'a str>,
    /// Media from the extended entity block, which wins over [`Self::media`] when it is not empty.
    pub extended_media: &'a [Media<'a>],
    /// Media from the plain entity block.
    pub media: &'a [Media<'a>],
    /// One entry per hashtag: the label text, or `None` for an entry that states none.
    pub hashtags: &'a [Option<&'a str>],
}

/// A federated status.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FederatedStatus<'a> {
    /// The status's identifier.
    pub id: Option<&'a str>,
    /// The body, as markup. Untrusted: it goes through [`crate::strip_html`].
    pub content: Option<&'a str>,
    /// When it was published, as text.
    pub created_at: Option<&'a str>,
    /// The permalink the payload states, when it states one.
    pub url: Option<&'a str>,
    /// Media attachments, in the order the payload listed them.
    pub media: &'a [Media<'a>],
    /// One entry per tag: the label text, or `None` for an entry that states none.
    pub tags: &'a [Option<&'a str>],
}

/// One image of an embed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EmbedImage<'a> {
    /// The thumbnail location, which wins over [`Self::blob_link`].
    pub thumb: Option<&'a str>,
    /// The link to the original object, used when there is no thumbnail.
    pub blob_link: Option<&'a str>,
    /// The description the author wrote.
    pub alt: Option<&'a str>,
}

/// The fields of a public record that a value object and a record itself have in common.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecordBody<'a> {
    /// The body text.
    pub text: Option<&'a str>,
    /// When it was published, as text.
    pub created_at: Option<&'a str>,
    /// The embed's kind identifier, compared against [`crate::Config::image_embed_kind`].
    pub embed_kind: Option<&'a str>,
    /// The embed's images, in the order the payload listed them.
    pub images: &'a [EmbedImage<'a>],
}

/// A public record from a repository.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PublicRecord<'a> {
    /// The record's repository path. Its last segment is the record's key.
    pub uri: Option<&'a str>,
    /// The content id, whose first twelve characters are the key when the path has no last segment.
    pub cid: Option<&'a str>,
    /// The record's value object, when it has one. Read instead of [`Self::record`].
    pub value: Option<RecordBody<'a>>,
    /// The record itself, read as the value when [`Self::value`] is absent.
    pub record: RecordBody<'a>,
}

/// A feed item's enclosure.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Enclosure<'a> {
    /// Where the enclosed object is.
    pub url: Option<&'a str>,
    /// The media type the payload states, as a MIME type or a bare family name.
    pub mime: Option<&'a str>,
}

/// A feed item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FeedItem<'a> {
    /// The item's stable identifier, which wins over [`Self::id`] and [`Self::link`].
    pub guid: Option<&'a str>,
    /// A second identifier.
    pub id: Option<&'a str>,
    /// The permalink, which identifies the item when there is no guid or id.
    pub link: Option<&'a str>,
    /// The title.
    pub title: Option<&'a str>,
    /// The description, which wins over [`Self::summary`] and [`Self::content`].
    pub description: Option<&'a str>,
    /// A second body field.
    pub summary: Option<&'a str>,
    /// A third body field.
    pub content: Option<&'a str>,
    /// The published date, which wins over [`Self::published`] and [`Self::updated`].
    pub pub_date: Option<&'a str>,
    /// A second date field.
    pub published: Option<&'a str>,
    /// A third date field.
    pub updated: Option<&'a str>,
    /// The enclosed media, when the item has one.
    pub enclosure: Option<Enclosure<'a>>,
}
