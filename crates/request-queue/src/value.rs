//! A parsed data tree, without a parser.
//!
//! The reference reads three files and a frame stream with `json.load` and treats a `ValueError` as
//! "the file was empty" ([gotcha 6](crate#gotchas)). This crate does not parse anything: the
//! caller's reader produces a [`Value`], and the crate decodes it and refuses what it cannot read.
//! The shape is deliberately small - the queue, the answered list, the relayed list and a relay
//! frame are the only things it describes.

/// One parsed value.
///
/// A reader that met a number it cannot represent exactly (a float, a big integer) reports
/// [`Value::Other`] with the shape's name, so the crate refuses it by name instead of rounding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A string.
    Text(String),
    /// An integer.
    Number(i64),
    /// A boolean.
    Bool(bool),
    /// Null.
    Null,
    /// An array.
    Array(Vec<Value>),
    /// An object, its fields in the order the reader kept them.
    Object(Vec<(String, Value)>),
    /// A value this shape does not carry, named by what it was (for example `float`).
    Other(&'static str),
}

impl Value {
    /// A string value.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    /// An integer value.
    #[must_use]
    pub const fn number(number: i64) -> Self {
        Self::Number(number)
    }

    /// An object value from its fields.
    #[must_use]
    pub fn object(fields: Vec<(&str, Value)>) -> Self {
        Self::Object(
            fields
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
        )
    }

    /// An array value.
    #[must_use]
    pub const fn array(entries: Vec<Value>) -> Self {
        Self::Array(entries)
    }

    /// What this value is, named for a refusal: `text`, `number`, `boolean`, `null`, `array`,
    /// `object`, or the name an [`Value::Other`] carried.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Text(_) => "text",
            Self::Number(_) => "number",
            Self::Bool(_) => "boolean",
            Self::Null => "null",
            Self::Array(_) => "array",
            Self::Object(_) => "object",
            Self::Other(found) => found,
        }
    }

    /// The string, when this value is one.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            Self::Number(_)
            | Self::Bool(_)
            | Self::Null
            | Self::Array(_)
            | Self::Object(_)
            | Self::Other(_) => None,
        }
    }

    /// The integer, when this value is one.
    #[must_use]
    pub fn as_number(&self) -> Option<i64> {
        match self {
            Self::Number(number) => Some(*number),
            Self::Text(_)
            | Self::Bool(_)
            | Self::Null
            | Self::Array(_)
            | Self::Object(_)
            | Self::Other(_) => None,
        }
    }

    /// The entries, when this value is an array.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(entries) => Some(entries),
            Self::Text(_)
            | Self::Number(_)
            | Self::Bool(_)
            | Self::Null
            | Self::Object(_)
            | Self::Other(_) => None,
        }
    }

    /// The field named `name`, when this value is an object that has it.
    ///
    /// The last field with that name wins, which is the order a reader that keeps duplicates
    /// implies and the order a JSON parser's own map has.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Self::Object(fields) => fields
                .iter()
                .rev()
                .find(|(field, _)| field == name)
                .map(|(_, value)| value),
            Self::Text(_)
            | Self::Number(_)
            | Self::Bool(_)
            | Self::Null
            | Self::Array(_)
            | Self::Other(_) => None,
        }
    }
}
