//! The identifiers and the text this crate carries, each validated once at the boundary.
//!
//! Every identifier here is a token: one run of printable ASCII, no whitespace, no control byte, no
//! non-ASCII byte, bounded in length, and never normalised. Two identifiers that differ by a case or
//! a space are two identifiers, because folding them together is how one source's posts end up
//! attributed to another. Text fields - a name, a title, a body - allow spaces and are still refused
//! when they are blank, carry a control byte, or begin or end with a space; the crate never trims,
//! because trimming is guessing which value was meant.

use std::fmt;

use crate::refusal::Refusal;

/// The longest identifier token this crate accepts, in bytes.
pub const MAX_IDENTIFIER_LEN: usize = 128;

/// The longest name or title this crate accepts, in bytes.
pub const MAX_NAME_LEN: usize = 96;

/// The longest url this crate accepts, in bytes.
pub const MAX_URL_LEN: usize = 512;

/// The longest post body this crate accepts, in bytes.
pub const MAX_CONTENT_LEN: usize = 4_096;

/// Read a token: non-empty, printable ASCII with no whitespace, no longer than `max` bytes, and not
/// beginning or ending with `/`.
pub(crate) fn read_token(kind: &'static str, text: &str, max: usize) -> Result<String, Refusal> {
    let problem = if text.is_empty() {
        Some("it is empty")
    } else if text.len() > max {
        Some("it is longer than its bound")
    } else if !text.bytes().all(|byte| (0x21..=0x7e).contains(&byte)) {
        Some("it holds whitespace, a control character or a non-ASCII byte")
    } else if text.starts_with('/') || text.ends_with('/') {
        Some("it begins or ends with '/'")
    } else {
        None
    };
    match problem {
        Some(problem) => Err(Refusal::MalformedIdentifier {
            kind,
            found: text.to_owned(),
            problem,
        }),
        None => Ok(text.to_owned()),
    }
}

/// Read text: non-blank, printable ASCII, no longer than `max` bytes, and not beginning or ending
/// with a space.
pub(crate) fn read_text(kind: &'static str, text: &str, max: usize) -> Result<String, Refusal> {
    let problem = if text.is_empty() || text.bytes().all(|byte| byte == b' ') {
        Some("it is blank")
    } else if text.len() > max {
        Some("it is longer than its bound")
    } else if !text.bytes().all(|byte| (0x20..=0x7e).contains(&byte)) {
        Some("it holds a control character or a non-ASCII byte")
    } else if text.starts_with(' ') || text.ends_with(' ') {
        Some("it begins or ends with a space")
    } else {
        None
    };
    match problem {
        Some(problem) => Err(Refusal::MalformedText {
            kind,
            found: text.to_owned(),
            problem,
        }),
        None => Ok(text.to_owned()),
    }
}

/// Declare one token newtype over [`read_token`], with its parser, its accessor and its rendering.
macro_rules! token_type {
    ($name:ident, $kind:literal) => {
        #[doc = concat!("A ", $kind, " identifier, validated once at the boundary.")]
        ///
        /// Compared byte for byte and never normalised: two values that differ by a case are two
        /// values.
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            #[doc = concat!("Read a ", $kind, " identifier, refusing anything that is not one.")]
            ///
            /// # Errors
            ///
            /// [`Refusal::MalformedIdentifier`] naming the problem: empty, longer than
            /// [`MAX_IDENTIFIER_LEN`] bytes, a character that is not printable ASCII, or a leading
            /// or trailing `/`.
            pub fn parse(text: &str) -> Result<Self, Refusal> {
                read_token($kind, text, MAX_IDENTIFIER_LEN).map(Self)
            }

            /// The identifier as it is spelled.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

token_type!(ChannelId, "channel");
token_type!(SourceId, "source");
token_type!(BridgeId, "bridge");
token_type!(Backend, "backend");
token_type!(PostId, "post");
token_type!(Tag, "tag");
token_type!(Author, "author");
token_type!(Community, "community");

impl Tag {
    /// Whether this tag is the same tag as another one, ignoring ASCII case.
    ///
    /// A tag is a word a reader typed, and `#OPS` and `#ops` are the same word. Comparison is
    /// ASCII-only and does not fold anything else, because a tag that changed under Unicode case
    /// folding would be a different tag that happened to compare equal.
    #[must_use]
    pub fn matches(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }
}

/// A human-readable label: a channel's name, or a source's.
///
/// Spaces are allowed and the value is never trimmed, so `"Ops channel"` is accepted and
/// `" Ops channel"` is refused rather than repaired.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Name(String);

impl Name {
    /// Read a label.
    ///
    /// # Errors
    ///
    /// [`Refusal::MalformedText`]: blank, longer than [`MAX_NAME_LEN`] bytes, a control or non-ASCII
    /// byte, or a leading or trailing space.
    pub fn parse(text: &str) -> Result<Self, Refusal> {
        read_text("name", text, MAX_NAME_LEN).map(Self)
    }

    /// The label as it is spelled.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
