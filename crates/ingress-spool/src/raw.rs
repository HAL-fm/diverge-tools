//! What a caller's parse found, and the typed message it becomes.
//!
//! The reference takes a `dict` straight from `json.loads` and unpacks it (`shim.py`, lines 40-47).
//! Every way a body can be wrong is a Python exception, and [gotcha 6](crate#gotchas) names them:
//!
//! - a header entry that is a one-element list raises `ValueError: not enough values to unpack`;
//! - a header entry that is a string raises `ValueError: too many values to unpack`;
//! - contents that are not a string raise `TypeError: sequence item 2: expected str instance`.
//!
//! All three were measured against the reference. A Rust caller has no `dict` to hand in, so this
//! module is the shape of one: the caller says, field by field, what it found, and the crate turns
//! that into a [`Payload`] or a [`Refusal`]. Nothing is guessed at, and no absent field is an
//! error: the reference reads a missing `message`, `headers`, `serverHeaders` and `contents` as
//! empty (`shim.py`, lines 41-44).

use crate::header::Header;
use crate::payload::Payload;
use crate::refusal::{Refusal, Section};

/// One field of a parsed body, as the caller found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawValue {
    /// The field was not present.
    Absent,
    /// The field was present and null.
    Null,
    /// The field was a string.
    Text(String),
    /// The field was an array.
    List(Vec<Self>),
    /// The field was an object, as its key and value pairs.
    Map(Vec<(String, Self)>),
    /// The field was something else: a number, a boolean, whatever the parse produced. The string
    /// says what, in a phrase a refusal can quote.
    Other(&'static str),
}

/// The value a lookup returns when the field is not there.
const ABSENT: RawValue = RawValue::Absent;

impl RawValue {
    /// A field that was not present.
    #[must_use]
    pub const fn absent() -> Self {
        Self::Absent
    }

    /// A field that was null.
    #[must_use]
    pub const fn null() -> Self {
        Self::Null
    }

    /// A field that was a string.
    #[must_use]
    pub fn text(value: &str) -> Self {
        Self::Text(value.to_owned())
    }

    /// A field that was an array.
    #[must_use]
    pub const fn list(items: Vec<Self>) -> Self {
        Self::List(items)
    }

    /// A field that was an object.
    #[must_use]
    pub const fn map(entries: Vec<(String, Self)>) -> Self {
        Self::Map(entries)
    }

    /// A field that was something this crate has no name for.
    #[must_use]
    pub const fn other(found: &'static str) -> Self {
        Self::Other(found)
    }

    /// What this value is, in a phrase a refusal can quote.
    #[must_use]
    pub const fn describe(&self) -> &'static str {
        match self {
            Self::Absent => "absent",
            Self::Null => "null",
            Self::Text(_) => "a string",
            Self::List(_) => "an array",
            Self::Map(_) => "an object",
            Self::Other(found) => found,
        }
    }

    /// The value of one field of an object, or [`RawValue::Absent`] for anything else.
    ///
    /// A repeated key resolves to the last occurrence, which is what a JSON parse that keeps one
    /// value per key has already done by the time the caller gets here.
    #[must_use]
    pub fn field(&self, name: &str) -> &Self {
        match self {
            Self::Map(entries) => {
                let mut found = &ABSENT;
                for (key, value) in entries {
                    if key == name {
                        found = value;
                    }
                }
                found
            }
            _ => &ABSENT,
        }
    }
}

impl Payload {
    /// The message a parsed body describes, or a refusal naming what was wrong with it.
    ///
    /// `raw` is what the caller found for the body's `message` field: [`RawValue::Absent`] when the
    /// body had none, the object itself when it had one.
    ///
    /// # Errors
    ///
    /// - [`Refusal::MessageNotObject`] when `message` is neither absent, null nor an object.
    /// - [`Refusal::HeadersNotList`] when `serverHeaders` or `headers` is neither absent, null nor
    ///   an array.
    /// - [`Refusal::HeaderNotPair`] and [`Refusal::HeaderNotText`] for an entry that is not a
    ///   two-element pair, the two shapes the reference's unpack raises on.
    /// - [`Refusal::HeaderNameNotText`] and [`Refusal::HeaderValueNotText`] for a pair whose
    ///   members are the wrong shape.
    /// - [`Refusal::ContentsNotText`] when `contents` is neither absent, null nor a string.
    /// - whatever [`Header::new`] refuses about a name or a value that is a string but cannot be
    ///   written as a header line.
    pub fn from_message(raw: &RawValue) -> Result<Self, Refusal> {
        let message = match raw {
            RawValue::Absent | RawValue::Null => return Ok(Self::empty()),
            RawValue::Map(_) => raw,
            other => {
                return Err(Refusal::MessageNotObject {
                    found: other.describe(),
                });
            }
        };
        let server_headers = headers(message.field("serverHeaders"), Section::ServerHeaders)?;
        let wrote = headers(message.field("headers"), Section::Headers)?;
        let contents = contents(message.field("contents"))?;
        Ok(Self::new(server_headers, wrote, &contents))
    }
}

/// One of the two header lists.
fn headers(raw: &RawValue, section: Section) -> Result<Vec<Header>, Refusal> {
    match raw {
        RawValue::Absent | RawValue::Null => Ok(Vec::new()),
        RawValue::List(entries) => {
            let mut read = Vec::with_capacity(entries.len());
            for (position, entry) in entries.iter().enumerate() {
                read.push(header(entry, section, position)?);
            }
            Ok(read)
        }
        other => Err(Refusal::HeadersNotList {
            section,
            found: other.describe(),
        }),
    }
}

/// One entry of a header list.
fn header(raw: &RawValue, section: Section, position: usize) -> Result<Header, Refusal> {
    let pair = match raw {
        RawValue::List(entries) => entries,
        RawValue::Text(_) => return Err(Refusal::HeaderNotText { section, position }),
        _ => return Err(Refusal::HeaderNotPair { section, position }),
    };
    if pair.len() != 2 {
        return Err(Refusal::HeaderNotPair { section, position });
    }
    let mut members = pair.iter();
    let name = match members.next() {
        Some(member) => member,
        None => return Err(Refusal::HeaderNotPair { section, position }),
    };
    let value = match members.next() {
        Some(member) => member,
        None => return Err(Refusal::HeaderNotPair { section, position }),
    };
    let name = match name {
        RawValue::Text(text) => text,
        _ => return Err(Refusal::HeaderNameNotText { section, position }),
    };
    let value = match value {
        RawValue::Text(text) => text.as_str(),
        RawValue::Absent | RawValue::Null => "",
        _ => return Err(Refusal::HeaderValueNotText { section, position }),
    };
    Header::new(name, value)
}

/// The contents field, where a null and an absence both read as empty.
fn contents(raw: &RawValue) -> Result<String, Refusal> {
    match raw {
        RawValue::Absent | RawValue::Null => Ok(String::new()),
        RawValue::Text(text) => Ok(text.clone()),
        other => Err(Refusal::ContentsNotText {
            found: other.describe(),
        }),
    }
}
