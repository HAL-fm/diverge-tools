//! The one record all three mappers produce, and the small types it is built from.
//!
//! The vocabulary is generic on purpose: `status`, `post`, `event`, `author`, `attachment`,
//! `reaction`, `bridge`. Nothing here names a service, a deployment or an operator. A field exists
//! because a source can fill it, and every field that a source cannot fill has an honest empty value
//! rather than a borrowed one: absent is `None`, "no attachments" is an empty list, and a count the
//! source did not state is zero.

use crate::time::Timestamp;

/// Which of the three source shapes a record came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Origin {
    /// A microblog status: short, HTML-bodied, with media attachments.
    Microblog,
    /// A link-aggregator post view: a title, a body, a community and deliberation counts.
    Aggregator,
    /// A chat room event: a message or a post-style event, in a room.
    Chat,
}

/// What kind of media an attachment carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaType {
    /// A still image.
    Image,
    /// A moving image, including a silent loop.
    Video,
    /// Sound.
    Audio,
    /// A link or a file that is not itself rendered.
    Link,
    /// The source did not say, or said something this crate does not map.
    Unknown,
}

/// One media object or link a record carries.
///
/// `remote_id` is the source's own handle for the object, kept opaque so a record that is
/// round-tripped through this crate does not lose the identity the source can look it up by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    /// The kind of media.
    pub media: MediaType,
    /// Where the object is. Never empty: an attachment with no location is not produced.
    pub url: String,
    /// The description the author supplied, when they supplied one.
    pub alt: Option<String>,
    /// The source's own identifier for the object.
    pub remote_id: Option<String>,
    /// Width in pixels, when the source stated it.
    pub width: Option<u32>,
    /// Height in pixels, when the source stated it.
    pub height: Option<u32>,
    /// The placeholder gradient the source supplied, when it supplied one.
    pub blurhash: Option<String>,
}

/// One label a record carries, with the source's link for it when the source had one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    /// The label as the source wrote it.
    pub name: String,
    /// Where the label resolves, when the source or the caller's template says.
    pub url: Option<String>,
}

/// One kind of reaction and how many of it the target received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaction {
    /// The reaction itself, as the sender wrote it.
    pub key: String,
    /// How many annotation events carried this key.
    pub count: u64,
}

/// Where a chat event came from: the room itself, or a service bridged into it.
///
/// The label is the caller's, taken from the rule that matched. This crate has no protocol names of
/// its own to fall back on, so an unconfigured bridge is never guessed at: it is [`Bridge::Native`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Bridge {
    /// A sender the caller's rules did not match.
    Native,
    /// A sender or event the caller's rules matched, with the label those rules gave.
    Bridged {
        /// The caller's label for the protocol this arrived over.
        label: String,
    },
}

impl Bridge {
    /// The caller's label, or `None` for a native sender.
    #[must_use]
    pub fn label(&self) -> Option<&str> {
        match self {
            Self::Native => None,
            Self::Bridged { label } => Some(label),
        }
    }

    /// Whether the caller's rules matched this sender or event.
    #[must_use]
    pub const fn is_bridged(&self) -> bool {
        matches!(self, Self::Bridged { .. })
    }
}

/// Who wrote a record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    /// The account handle, cleaned of the transport encoding the source used.
    pub handle: String,
    /// A human-facing name. Falls back to the handle, the way the reference fell back.
    pub display_name: String,
    /// Whether the record arrived through a bridge, and over which one.
    pub bridge: Bridge,
    /// The homeserver the sender belongs to, when the sender string stated one.
    pub homeserver: Option<String>,
    /// Whether that homeserver is one the caller declared.
    ///
    /// `None` when the caller declared no homeservers at all: "local" is then a question this crate
    /// has no data to answer, and it does not answer it by assuming either way.
    pub local: Option<bool>,
}

/// The lifecycle state a link-aggregator post has reached, derived by rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Epistemic {
    /// A claim with nothing yet behind it.
    Hypothesis,
    /// A claim with more disagreement than agreement, or noise past the caller's ceiling.
    Contested,
    /// A claim the deliberation has backed.
    Corroborated,
    /// A claim the caller's tags or markers say has been settled elsewhere.
    Crystallized,
}

/// One normalised item: the single shape all three sources map into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    /// The source's identifier, as a string so three different id shapes compare the same way.
    pub id: String,
    /// Which source shape this came from.
    pub origin: Origin,
    /// Who wrote it.
    pub author: Author,
    /// A title, when the source shape has one.
    pub title: Option<String>,
    /// The body as plain text, produced by [`crate::text::strip_html`].
    pub content: String,
    /// When it was published.
    pub created_at: Timestamp,
    /// When it was last edited, when the source says.
    pub updated_at: Option<Timestamp>,
    /// The permalink the source gave, or the one the caller's prefix builds.
    pub url: Option<String>,
    /// A link the record is evidence for, when the source shape distinguishes one.
    pub evidence_url: Option<String>,
    /// Media and links, in the order the source listed them.
    pub attachments: Vec<Attachment>,
    /// Labels, in the order the source listed them.
    pub tags: Vec<Tag>,
    /// The community or room the record belongs to.
    pub community: Option<String>,
    /// The id of the record this one answers, when it is a reply.
    pub in_reply_to: Option<String>,
    /// Reactions rolled up onto this record, sorted by key.
    pub reactions: Vec<Reaction>,
    /// The visibility the source stated, trimmed and ASCII-lowercased. No taxonomy is invented.
    pub visibility: Option<String>,
    /// The deliberation score, when the source has one.
    pub score: i64,
    /// Upvotes, when the source has them.
    pub upvotes: i64,
    /// Downvotes, when the source has them.
    pub downvotes: i64,
    /// How many replies the source counted.
    pub comments: i64,
    /// Whether the source marks the author as an automated account.
    pub is_agent: bool,
    /// The derived lifecycle state, when the caller supplied rules to derive one with.
    pub epistemic: Option<Epistemic>,
    /// The external identifier the rules found in the body, when they found one.
    pub graduated_ref: Option<String>,
}

impl Post {
    /// How many of one reaction this record received, zero when none.
    #[must_use]
    pub fn reaction_count(&self, key: &str) -> u64 {
        self.reactions
            .iter()
            .find(|reaction| reaction.key == key)
            .map_or(0, |reaction| reaction.count)
    }

    /// The reactions rendered as one line, `key=count` separated by single spaces, in stored order.
    ///
    /// This exists so a test can compare *presentation* as well as counts: two roll-ups that agree on
    /// the map but disagree on the order are a different line here.
    #[must_use]
    pub fn render_reactions(&self) -> String {
        self.reactions
            .iter()
            .map(|reaction| format!("{}={}", reaction.key, reaction.count))
            .collect::<Vec<String>>()
            .join(" ")
    }
}
