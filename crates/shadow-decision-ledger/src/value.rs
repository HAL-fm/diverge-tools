//! The shapes a field's slot can hold, and how one renders.
//!
//! A [`Value`] is what a line carries under a [`Field`](crate::Field): one text, one count, one real,
//! one flag, a list of values, or an object whose entries are in a stated order. It is an output type,
//! rendered from a line rather than built into one, and it is deliberately small, because a shape that
//! cannot nest deeply is a shape a reader can be sure has no room in it for a log line.
//!
//! A whole number in a line is a count: a latency in milliseconds, a token count. There are no
//! negative counts, and nothing in a line measures a quantity that can be one.
//!
//! # Order
//!
//! A list renders in the order its slots were handed over, and the builder hands over sorted values:
//! the order a caller's destinations, checks, thresholds or answers arrived in is not evidence, so it
//! does not survive into the line. An object renders its entries in the order they were given, and
//! every object in a line is built in a declared order rather than accumulated in a map.
//!
//! # Rendering
//!
//! `Display` writes one compact JSON value: `,` and `:` with no space, `"` and `\` escaped, a control
//! character written as `\u00xx`, and everything else byte for byte. There is no canonicaliser here
//! and none is wanted - a line is not signed, it is read - but the rendering is a function of the
//! value alone, so two lines carrying the same values are the same bytes.

use std::fmt;

/// One value in a field's slot.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A string, rendered quoted and escaped.
    Text(String),
    /// A count.
    Integer(u64),
    /// A real number, rendered in its shortest round-tripping form.
    Real(f64),
    /// A flag.
    Flag(bool),
    /// A list, rendered in the order it holds.
    List(Vec<Self>),
    /// An object, rendered in the order it holds.
    Object(Vec<(String, Self)>),
    /// Nothing, for a place inside a nested value where a fact is absent.
    ///
    /// A top-level field's absence is not this: it is the slot being empty, which also renders as
    /// `null`. This exists for the one nested shape that has an optional part - an answer with no
    /// confidence attached.
    Null,
}

impl Value {
    /// A text value.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    /// A count.
    #[must_use]
    pub const fn integer(number: u64) -> Self {
        Self::Integer(number)
    }

    /// A real value, or nothing at all when the number is not finite.
    ///
    /// A line carries a real only where a confidence was measured, and a
    /// [`Confidence`](crate::Confidence) is finite by construction, so this returns `None` for a
    /// number that has no place in a line rather than writing `NaN` into one.
    #[must_use]
    pub fn real(number: f64) -> Option<Self> {
        if number.is_finite() {
            Some(Self::Real(number))
        } else {
            None
        }
    }

    /// A flag value.
    #[must_use]
    pub const fn flag(flag: bool) -> Self {
        Self::Flag(flag)
    }

    /// A null, for an absent part of a nested value.
    #[must_use]
    pub const fn null() -> Self {
        Self::Null
    }

    /// A list value.
    #[must_use]
    pub fn list(items: impl IntoIterator<Item = Self>) -> Self {
        Self::List(items.into_iter().collect())
    }

    /// An object value from entries already in the order they are to render in.
    #[must_use]
    pub fn object(entries: impl IntoIterator<Item = (String, Self)>) -> Self {
        Self::Object(entries.into_iter().collect())
    }

    /// What kind of value this is, as a word an operator reads.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Integer(_) => "integer",
            Self::Real(_) => "real",
            Self::Flag(_) => "flag",
            Self::List(_) => "list",
            Self::Object(_) => "object",
            Self::Null => "null",
        }
    }

    /// The text, when this is a text value.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The number, when this is a count.
    #[must_use]
    pub const fn as_integer(&self) -> Option<u64> {
        match self {
            Self::Integer(number) => Some(*number),
            _ => None,
        }
    }

    /// The number, when this is a real value.
    #[must_use]
    pub const fn as_real(&self) -> Option<f64> {
        match self {
            Self::Real(number) => Some(*number),
            _ => None,
        }
    }

    /// The flag, when this is a flag value.
    #[must_use]
    pub const fn as_flag(&self) -> Option<bool> {
        match self {
            Self::Flag(flag) => Some(*flag),
            _ => None,
        }
    }

    /// The items, when this is a list value.
    #[must_use]
    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    /// The entries, when this is an object value.
    #[must_use]
    pub fn as_object(&self) -> Option<&[(String, Self)]> {
        match self {
            Self::Object(entries) => Some(entries),
            _ => None,
        }
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Text(text) => write_escaped(f, text),
            Self::Integer(number) => write!(f, "{number}"),
            // A real is finite whenever this crate built the value; `null` is what a number that is
            // not a number renders as, so a caller that wrote one itself still gets valid JSON.
            Self::Real(number) => {
                if number.is_finite() {
                    write!(f, "{number}")
                } else {
                    f.write_str("null")
                }
            }
            Self::Flag(flag) => f.write_str(if *flag { "true" } else { "false" }),
            Self::Null => f.write_str("null"),
            Self::List(items) => {
                f.write_str("[")?;
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        f.write_str(",")?;
                    }
                    item.fmt(f)?;
                }
                f.write_str("]")
            }
            Self::Object(entries) => {
                f.write_str("{")?;
                for (index, (key, value)) in entries.iter().enumerate() {
                    if index > 0 {
                        f.write_str(",")?;
                    }
                    write_escaped(f, key)?;
                    f.write_str(":")?;
                    value.fmt(f)?;
                }
                f.write_str("}")
            }
        }
    }
}

/// Write one string as a JSON string literal.
fn write_escaped(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    f.write_str("\"")?;
    for character in text.chars() {
        match character {
            '"' => f.write_str("\\\"")?,
            '\\' => f.write_str("\\\\")?,
            control if control < ' ' => write!(f, "\\u{:04x}", u32::from(control))?,
            other => write!(f, "{other}")?,
        }
    }
    f.write_str("\"")
}
