//! The value tree of one parsed policy document, built by the caller.
//!
//! This crate parses nothing. A caller that has already parsed a policy - from a file, a registry
//! or an API - builds a [`PolicyDocument`](crate::PolicyDocument) around a `Value`, and the crate
//! reads the declared id out of it. The shape is therefore exactly what a YAML or JSON parser
//! produces, no larger: null, a boolean, an integer, text, a sequence and a mapping.
//!
//! Floats are absent on purpose. No policy shape in scope needs one, and a float in a document
//! that is compared field by field is a comparison of one language's formatting of it.

/// One parsed document's value.
///
/// A mapping keeps its entries in the order the parser produced them. A key repeated inside one
/// mapping is read as its **last** entry, which is what the parsers this crate was written against
/// keep; [`Value::get`] implements that rule and nothing downstream sees the earlier ones.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    /// A null.
    Null,
    /// A boolean.
    Bool(bool),
    /// An integer. Floats are not part of the shape.
    Integer(i64),
    /// Text.
    Text(String),
    /// A sequence, which is a list root when it is the document's root.
    Sequence(Vec<Self>),
    /// A mapping: field name and value, in the order the parser produced them.
    Mapping(Vec<(String, Self)>),
}

impl Value {
    /// Text.
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    /// An integer.
    pub const fn integer(integer: i64) -> Self {
        Self::Integer(integer)
    }

    /// A boolean.
    pub const fn boolean(boolean: bool) -> Self {
        Self::Bool(boolean)
    }

    /// A sequence.
    pub const fn sequence(items: Vec<Self>) -> Self {
        Self::Sequence(items)
    }

    /// A mapping from fields in parser order.
    pub fn mapping<I, K>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, Self)>,
        K: Into<String>,
    {
        Self::Mapping(
            pairs
                .into_iter()
                .map(|(field, value)| (field.into(), value))
                .collect(),
        )
    }

    /// The name of this value's type, for a refusal that has to say what arrived.
    #[must_use]
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "boolean",
            Self::Integer(_) => "integer",
            Self::Text(_) => "text",
            Self::Sequence(_) => "sequence",
            Self::Mapping(_) => "mapping",
        }
    }

    /// The text, when this value is text.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The entries, when this value is a mapping.
    #[must_use]
    pub fn as_mapping(&self) -> Option<&[(String, Self)]> {
        match self {
            Self::Mapping(pairs) => Some(pairs),
            _ => None,
        }
    }

    /// The value of `field` when this is a mapping that has it.
    ///
    /// A repeated key is read as its last entry: the earlier ones were overwritten by the parser,
    /// and reading the first would make the index disagree with every parser that built the value.
    /// Nothing here indexes or slices, so a malformed mapping is a `None` and not a panic.
    #[must_use]
    pub fn get(&self, field: &str) -> Option<&Self> {
        self.as_mapping()?
            .iter()
            .rev()
            .find(|(name, _)| name == field)
            .map(|(_, value)| value)
    }

    /// Whether the reference's `or {}` reads this value as an empty document.
    ///
    /// A null, `false`, `0`, empty text, an empty sequence and an empty mapping are all falsy, and
    /// the reference replaced each with an empty mapping before reading a field from it. Keeping
    /// the rule makes a root of `false` behave as it did, rather than becoming a new kind of
    /// malformed document.
    #[must_use]
    pub fn is_falsy(&self) -> bool {
        match self {
            Self::Null => true,
            Self::Bool(flag) => !*flag,
            Self::Integer(number) => *number == 0,
            Self::Text(text) => text.is_empty(),
            Self::Sequence(items) => items.is_empty(),
            Self::Mapping(pairs) => pairs.is_empty(),
        }
    }
}
