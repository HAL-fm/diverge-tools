//! Why a message or a name was refused.
//!
//! The reference answers every failure the same way: it raises, the handler catches the exception,
//! and the sender is told nothing but a status (`shim.py`, lines 71-77). This crate names each
//! problem instead, with a stable [`Refusal::code`], so a caller can log a reason, count a class of
//! failure, and answer its own protocol without parsing an English sentence.

use std::fmt;

/// The list a header arrived in.
///
/// The reference concatenates the two lists for serialisation, server headers first (`shim.py`,
/// line 47: `for name, value in server_headers + headers`). A refusal names the list it came from,
/// so a caller knows which part of the body to fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// The headers the receiving server stamped on the message.
    ServerHeaders,
    /// The headers the sender wrote.
    Headers,
}

impl Section {
    /// The field name this list arrives under.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ServerHeaders => "serverHeaders",
            Self::Headers => "headers",
        }
    }
}

impl fmt::Display for Section {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Which caller-supplied text part of a name a refusal is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// The host the name ends with.
    Host,
    /// The caller's unique suffix, when one was supplied.
    Suffix,
}

impl Part {
    /// The part's name, for a message a reader can act on.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Host => "host",
            Self::Suffix => "suffix",
        }
    }
}

impl fmt::Display for Part {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Why nothing was planned, written or named.
///
/// A refusal means no bytes were produced and no plan exists. Every variant carries a stable
/// [`code`](Self::code); none is renamed once it has shipped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// The `message` field was present but was not an object, so it has no headers and no contents.
    MessageNotObject {
        /// What arrived instead of an object.
        found: &'static str,
    },
    /// A header entry was a list whose length is not two, so it cannot unpack into a name and a
    /// value (`shim.py`, line 47: "not enough values to unpack").
    HeaderNotPair {
        /// The list the entry was in.
        section: Section,
        /// The entry's position in that list, counted from zero.
        position: usize,
    },
    /// A header entry was a bare string, which the reference unpacks character by character
    /// (`shim.py`, line 47: "too many values to unpack").
    HeaderNotText {
        /// The list the entry was in.
        section: Section,
        /// The entry's position in that list, counted from zero.
        position: usize,
    },
    /// One of the two header lists was present but was not an array, so it has no entries to
    /// unpack (`shim.py`, line 47 adds the two lists before unpacking them).
    HeadersNotList {
        /// The list that was not an array.
        section: Section,
        /// What arrived instead of an array.
        found: &'static str,
    },
    /// A header entry's name was not a string.
    HeaderNameNotText {
        /// The list the entry was in.
        section: Section,
        /// The entry's position in that list, counted from zero.
        position: usize,
    },
    /// A header entry's value was neither a string nor null.
    HeaderValueNotText {
        /// The list the entry was in.
        section: Section,
        /// The entry's position in that list, counted from zero.
        position: usize,
    },
    /// A header entry's name was empty, so the line would read `: value`.
    HeaderNameMissing,
    /// A header name carried a character an RFC 822 field name cannot: a space, a colon, a control
    /// character, or anything outside printable ASCII.
    ///
    /// This is [gotcha 2](crate#gotchas): the reference writes `Bad:Name: v` and `Subject: Hello`
    /// followed by `Bcc: x@y` as if they were two headers (`shim.py`, line 50).
    HeaderNameChar {
        /// The first character that is not allowed.
        found: char,
    },
    /// A header value carried a line break that is not a folded continuation, or another control
    /// character.
    ///
    /// This is [gotcha 2](crate#gotchas): the reference strips only the ends of a value and writes
    /// whatever is left, so an interior `CRLF` becomes a second header line.
    HeaderValueControl {
        /// The first character that is not allowed; a line break the fold does not cover reports
        /// its carriage return.
        found: char,
    },
    /// The contents were neither a string nor null.
    ContentsNotText {
        /// What arrived instead of a string.
        found: &'static str,
    },
    /// The serialised message is larger than the caller's limit.
    ///
    /// This is [gotcha 5](crate#gotchas): the reference reads a body of any size, because the HTTP
    /// server in front of it has no limit either.
    PayloadTooLarge {
        /// The limit the caller supplied, in bytes.
        limit: usize,
        /// The size of the serialised message, in bytes.
        size: usize,
    },
    /// A caller-supplied microsecond count does not fit in one second.
    MicrosOutOfRange {
        /// The count that arrived.
        found: u32,
    },
    /// An epoch microsecond count does not fit the seconds field of a name.
    InstantOutOfRange,
    /// A caller-supplied text part of a name was empty.
    EmptyNamePart {
        /// The part that was empty.
        part: Part,
    },
    /// A caller-supplied text part of a name carried the delimiter the name is joined with.
    DelimiterInName {
        /// The part that carried it.
        part: Part,
        /// The character.
        found: char,
    },
    /// A caller-supplied text part of a name carried a path separator.
    SeparatorInName {
        /// The part that carried it.
        part: Part,
        /// The character.
        found: char,
    },
    /// A caller-supplied text part of a name carried a control character or whitespace.
    ControlInName {
        /// The part that carried it.
        part: Part,
        /// The character.
        found: char,
    },
    /// A name the plan would use is already present in the directory.
    ///
    /// This is [gotcha 1](crate#gotchas): the reference renames over whatever is there, so a second
    /// message in the same microsecond replaces the first.
    NameCollision {
        /// The name that is already present.
        name: String,
    },
}

impl Refusal {
    /// A stable code for this refusal.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::MessageNotObject { .. } => "message_not_object",
            Self::HeaderNotPair { .. } => "header_not_pair",
            Self::HeaderNotText { .. } => "header_not_text",
            Self::HeadersNotList { .. } => "headers_not_list",
            Self::HeaderNameNotText { .. } => "header_name_not_text",
            Self::HeaderValueNotText { .. } => "header_value_not_text",
            Self::HeaderNameMissing => "header_name_missing",
            Self::HeaderNameChar { .. } => "header_name_char",
            Self::HeaderValueControl { .. } => "header_value_control",
            Self::ContentsNotText { .. } => "contents_not_text",
            Self::PayloadTooLarge { .. } => "payload_too_large",
            Self::MicrosOutOfRange { .. } => "micros_out_of_range",
            Self::InstantOutOfRange => "instant_out_of_range",
            Self::EmptyNamePart { .. } => "empty_name_part",
            Self::DelimiterInName { .. } => "delimiter_in_name",
            Self::SeparatorInName { .. } => "separator_in_name",
            Self::ControlInName { .. } => "control_in_name",
            Self::NameCollision { .. } => "name_collision",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MessageNotObject { found } => write!(
                formatter,
                "the message field is {found}, not an object, so there are no headers and no \
                 contents to serialise"
            ),
            Self::HeaderNotPair { section, position } => write!(
                formatter,
                "{section}[{position}] is not a two-element [name, value] pair, so it cannot be \
                 written as a header line"
            ),
            Self::HeaderNotText { section, position } => write!(
                formatter,
                "{section}[{position}] is a bare string, so it cannot be a header: a header is a \
                 pair, and unpacking a string would make its characters the name and the value"
            ),
            Self::HeadersNotList { section, found } => write!(
                formatter,
                "{section} is {found}, not an array, so it holds no [name, value] pairs"
            ),
            Self::HeaderNameNotText { section, position } => write!(
                formatter,
                "{section}[{position}] has a name that is not a string, so it cannot be written"
            ),
            Self::HeaderValueNotText { section, position } => write!(
                formatter,
                "{section}[{position}] has a value that is neither a string nor null, so writing it \
                 would mean inventing a rendering for it"
            ),
            Self::HeaderNameMissing => formatter.write_str(
                "a header name is empty, so the line would read ': value' and name nothing",
            ),
            Self::HeaderNameChar { found } => write!(
                formatter,
                "header name character {found:?} is not printable or is a colon: a name is an \
                 RFC 822 field name, and anything else lets a name carry a delimiter or a line \
                 break into the message"
            ),
            Self::HeaderValueControl { found } => write!(
                formatter,
                "header value carries {found:?}, which is not allowed: a line break is only \
                 allowed as a folded continuation (CRLF followed by a space or a tab), because a \
                 bare one starts a new header line"
            ),
            Self::ContentsNotText { found } => write!(
                formatter,
                "the contents are {found}, not a string, so there are no bytes to write"
            ),
            Self::PayloadTooLarge { limit, size } => write!(
                formatter,
                "the serialised message is {size} bytes and the caller's limit is {limit} bytes, \
                 so it is refused rather than truncated"
            ),
            Self::MicrosOutOfRange { found } => write!(
                formatter,
                "microseconds {found} is outside 0..1000000, so it does not name a position inside \
                 a second"
            ),
            Self::InstantOutOfRange => formatter.write_str(
                "the instant does not fit the name: an epoch microsecond count only becomes a name \
                 when its seconds fit a 64-bit signed integer",
            ),
            Self::EmptyNamePart { part } => {
                write!(formatter, "the {part} of a name is empty")
            }
            Self::DelimiterInName { part, found } => write!(
                formatter,
                "the {part} of a name carries {found:?}, the delimiter the name is joined with, so \
                 the parts could not be split back out of the name"
            ),
            Self::SeparatorInName { part, found } => write!(
                formatter,
                "the {part} of a name carries the path separator {found:?}, so the name would \
                 escape the directory it is written in"
            ),
            Self::ControlInName { part, found } => write!(
                formatter,
                "the {part} of a name carries {found:?}, which is a control character or \
                 whitespace and has no place in a file name"
            ),
            Self::NameCollision { name } => write!(
                formatter,
                "the name {name} is already present, and writing it would replace the message that \
                 is already there"
            ),
        }
    }
}

impl std::error::Error for Refusal {}
