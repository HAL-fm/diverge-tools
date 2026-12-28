//! A parsed document value: the shape a live configuration and a rendered one are compared in.
//!
//! A proxy configuration is a nested document, and the crate compares documents as *values* rather
//! than as bytes: comments, key order, indentation and the scalar style a writer chose are not
//! differences. So both sides arrive as [`Value`], the live side parsed by the caller and the
//! rendered side built here.
//!
//! # Two equality rules that are not Rust's
//!
//! - Two numbers are equal when they denote the same value, whether one was written `20` and the
//!   other `20.0`. The reference compared Python objects, where `20 == 20.0` holds, and a drift gate
//!   that reported an integer and its float as a difference would report a change nobody made.
//! - A string is never equal to a number: the reference's `'20' == 20` is false, and a quoted
//!   scalar that should be an integer is a real difference in what the proxy will read.
//!
//! A map compares as a map: two maps with the same keys and equal values are equal whatever order
//! the keys were inserted in. Insertion order is kept, because the writer that emits a document
//! keeps the order the renderer declared.

use std::fmt;

use crate::error::Error;

/// A document value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// JSON `null`, or a YAML null.
    Null,
    /// A boolean.
    Bool(bool),
    /// A number, compared by value across its integer and floating forms.
    Number(Number),
    /// A string.
    Str(String),
    /// A sequence.
    Seq(Vec<Value>),
    /// A mapping.
    Map(Map),
}

impl Value {
    /// The value's type, for a message.
    #[must_use]
    pub const fn type_name(&self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Bool(_) => "boolean",
            Self::Number(_) => "number",
            Self::Str(_) => "string",
            Self::Seq(_) => "sequence",
            Self::Map(_) => "mapping",
        }
    }

    /// The string, when this is one.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(text) => Some(text),
            _ => None,
        }
    }

    /// The mapping, when this is one.
    #[must_use]
    pub const fn as_map(&self) -> Option<&Map> {
        match self {
            Self::Map(map) => Some(map),
            _ => None,
        }
    }

    /// The sequence, when this is one.
    #[must_use]
    pub fn as_seq(&self) -> Option<&[Value]> {
        match self {
            Self::Seq(items) => Some(items),
            _ => None,
        }
    }

    /// The number as an `i64`, when this is an integral number that fits one.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(number) => number.as_i64(),
            _ => None,
        }
    }

    /// A string value.
    #[must_use]
    pub fn str(text: impl Into<String>) -> Self {
        Self::Str(text.into())
    }

    /// A sequence value from an iterator.
    #[must_use]
    pub fn seq<I, V>(items: I) -> Self
    where
        I: IntoIterator<Item = V>,
        V: Into<Value>,
    {
        Self::Seq(items.into_iter().map(Into::into).collect())
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Str(text.to_owned())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Self::Str(text)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self::Number(Number::int(value))
    }
}

impl From<u32> for Value {
    fn from(value: u32) -> Self {
        Self::Number(Number::int(i64::from(value)))
    }
}

impl From<Map> for Value {
    fn from(map: Map) -> Self {
        Self::Map(map)
    }
}

/// A number, held as a double and remembered as integral or not for the writer.
///
/// There is no NaN and no infinity: [`Number::float`] refuses them, and the JSON parser cannot
/// produce them, so equality is a plain comparison and a document never carries a value no
/// serialiser would write.
#[derive(Debug, Clone, Copy)]
pub struct Number {
    value: f64,
    integral: bool,
}

impl Number {
    /// An integral number.
    #[must_use]
    pub fn int(value: i64) -> Self {
        Self {
            value: value as f64,
            integral: true,
        }
    }

    /// A floating point number.
    ///
    /// # Errors
    ///
    /// [`Error::Json`] when the value is not finite.
    pub fn float(value: f64) -> Result<Self, Error> {
        if value.is_finite() {
            Ok(Self {
                value,
                integral: false,
            })
        } else {
            Err(Error::Json {
                detail: format!("{value} is not a finite number"),
            })
        }
    }

    /// The value as a double.
    #[must_use]
    pub const fn as_f64(self) -> f64 {
        self.value
    }

    /// The value as an integer, when it is integral and fits.
    #[must_use]
    pub fn as_i64(self) -> Option<i64> {
        if !self.integral {
            return None;
        }
        let rounded = self.value.round();
        if (-9_007_199_254_740_992.0..=9_007_199_254_740_992.0).contains(&rounded) {
            Some(rounded as i64)
        } else {
            None
        }
    }

    /// Whether the number was written without a fractional part.
    #[must_use]
    pub const fn is_integral(self) -> bool {
        self.integral
    }

    /// The text a JSON writer produces: an integer as digits, a float with a decimal point.
    #[must_use]
    pub fn text(self) -> String {
        if let Some(integer) = self.as_i64() {
            return integer.to_string();
        }
        let text = format!("{}", self.value);
        if text.contains('.') || text.contains('e') || text.contains('E') {
            text
        } else {
            format!("{text}.0")
        }
    }
}

impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text())
    }
}

/// A mapping that keeps the order its keys were inserted in and compares without it.
#[derive(Debug, Clone, Default)]
pub struct Map {
    entries: Vec<(String, Value)>,
}

impl Map {
    /// An empty mapping.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The value under `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
    }

    /// Insert a key that must not be present yet.
    ///
    /// # Errors
    ///
    /// [`Error::DuplicateResource`] with the kind the caller names, because a repeated key in a
    /// rendered document means one resource silently replaces another.
    pub fn insert(
        &mut self,
        kind: &'static str,
        key: impl Into<String>,
        value: impl Into<Value>,
    ) -> Result<(), Error> {
        let key = key.into();
        if self.get(&key).is_some() {
            return Err(Error::DuplicateResource { kind, name: key });
        }
        self.entries.push((key, value.into()));
        Ok(())
    }

    /// Insert or replace a key.
    pub fn set(&mut self, key: impl Into<String>, value: impl Into<Value>) {
        let key = key.into();
        if let Some((_, slot)) = self.entries.iter_mut().find(|(name, _)| *name == key) {
            *slot = value.into();
            return;
        }
        self.entries.push((key, value.into()));
    }

    /// The keys, in insertion order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(key, _)| key.as_str())
    }

    /// The entries, in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.entries
            .iter()
            .map(|(key, value)| (key.as_str(), value))
    }

    /// How many keys the mapping holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the mapping holds no keys.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl PartialEq for Map {
    fn eq(&self, other: &Self) -> bool {
        self.entries.len() == other.entries.len()
            && self
                .entries
                .iter()
                .all(|(key, value)| other.get(key).is_some_and(|theirs| theirs == value))
    }
}

impl Eq for Map {}

impl FromIterator<(String, Value)> for Map {
    fn from_iter<I: IntoIterator<Item = (String, Value)>>(iter: I) -> Self {
        let mut map = Self::new();
        for (key, value) in iter {
            map.set(key, value);
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use super::{Map, Number, Value};

    #[test]
    fn an_integer_and_its_float_are_equal() {
        assert_eq!(
            Value::Number(Number::int(20)),
            Value::Number(Number::float(20.0).expect("a number"))
        );
    }

    #[test]
    fn a_string_is_never_equal_to_a_number() {
        assert_ne!(Value::str("20"), Value::Number(Number::int(20)));
    }

    #[test]
    fn key_order_does_not_decide_equality() {
        let mut left = Map::new();
        left.set("a", 1_i64);
        left.set("b", 2_i64);
        let mut right = Map::new();
        right.set("b", 2_i64);
        right.set("a", 1_i64);
        assert_eq!(left, right);
        assert_eq!(left.keys().collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn a_repeated_key_is_refused() {
        let mut map = Map::new();
        map.insert("router", "r", 1_i64).expect("a first key");
        let refused = map.insert("router", "r", 2_i64).expect_err("a repeat");
        assert_eq!(refused.code(), "duplicate-resource");
    }
}
