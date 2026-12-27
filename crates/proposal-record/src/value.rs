//! A small JSON value: the crate's inputs and outputs are JSON-shaped, and it has no dependencies.
//!
//! Objects are [`BTreeMap`]s, so serialisation is sorted by key without asking; arrays keep their
//! order, because an array in a record is a sequence the caller or the model chose.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

/// A JSON object: keys sorted, so the same fields always serialise to the same bytes.
pub type Map = BTreeMap<String, Value>;

/// A finite `f64`.
///
/// A JSON number cannot be a NaN or an infinity, and a record whose bytes depend on a non-finite
/// float would not be deterministic. [`Float::new`] is the only constructor, so the variant that
/// holds one cannot hold something unserialisable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Float(f64);

impl Float {
    /// Wrap a finite value, or `None` for a NaN or an infinity.
    #[must_use]
    pub fn new(value: f64) -> Option<Self> {
        if value.is_finite() {
            Some(Self(value))
        } else {
            None
        }
    }

    /// The value, always finite.
    #[must_use]
    pub fn get(self) -> f64 {
        self.0
    }
}

/// A JSON number that has already been written at a fixed scale.
///
/// The record's `elapsed_s` is a count of hundredths of a second; formatting it as text once, in
/// [`crate::elapsed`], is what makes `0.13` come out as `0.13` and not as the nearest float's
/// shortest spelling. The text is produced only inside this crate (`Decimal::new` is crate-private),
/// so a public value can never carry text that is not a JSON number.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Decimal(String);

impl Decimal {
    /// Wrap text this crate formatted. Not reachable from outside the crate.
    pub(crate) fn new(text: String) -> Self {
        Self(text)
    }

    /// The number's JSON text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A JSON value.
///
/// The crate never interprets the model's fields: a `confidence` may be a number, a string or an
/// array, and it comes back the way it arrived. Only the fields the record reads for its outcome
/// (`executed`, `rc`, `command`, `echo`, `refused`) are looked at, and only through the typed
/// accessors below.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// JSON `null`, which is also how an absent model field is recorded.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// An integer that fits an `i64`.
    Integer(i64),
    /// A finite float.
    Float(Float),
    /// A number at a fixed scale, already in its JSON text form.
    Decimal(Decimal),
    /// A string.
    Text(String),
    /// An array, in the order it was supplied.
    Array(Vec<Value>),
    /// An object, sorted by key.
    Object(Map),
}

impl Value {
    /// A finite number, or `None` for a NaN or an infinity.
    #[must_use]
    pub fn number(value: f64) -> Option<Self> {
        Float::new(value).map(Value::Float)
    }

    /// Build an object from pairs. A repeated key keeps the last value, as `map` would.
    #[must_use]
    pub fn object(pairs: impl IntoIterator<Item = (String, Value)>) -> Self {
        Value::Object(pairs.into_iter().collect())
    }

    /// Whether this value is `null`. Presence is what the crate compares, not truthiness.
    #[must_use]
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// The string, if this is one.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The boolean, if this is one.
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// The integer, if this is one. A float is not silently truncated to an integer here.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Integer(value) => Some(*value),
            _ => None,
        }
    }

    /// The object, if this is one.
    #[must_use]
    pub fn as_object(&self) -> Option<&Map> {
        match self {
            Value::Object(map) => Some(map),
            _ => None,
        }
    }

    /// Whether the value, read as an exit code, is zero: an integer zero or a float zero.
    ///
    /// Anything else -- a non-zero code, a string, an absent field -- is not a success, and the
    /// caller of this function treats "not a success" as a failure rather than a pass.
    #[must_use]
    pub fn reads_as_zero(&self) -> bool {
        match self {
            Value::Integer(value) => *value == 0,
            Value::Float(value) => value.get() == 0.0,
            _ => false,
        }
    }

    /// Serialise compactly, keys sorted, no trailing newline.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        write_compact(&mut out, self);
        out
    }

    /// Serialise with two-space indentation, keys sorted, no trailing newline.
    ///
    /// The same value in a different layout: a caller that writes this to a file and prints
    /// [`Value::to_json`] to a log publishes one record in two shapes, not two records.
    #[must_use]
    pub fn to_json_pretty(&self) -> String {
        let mut out = String::new();
        write_pretty(&mut out, self, 0);
        out
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Bool(value)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Value::Integer(value)
    }
}

impl From<i32> for Value {
    fn from(value: i32) -> Self {
        Value::Integer(i64::from(value))
    }
}

impl From<u64> for Value {
    fn from(value: u64) -> Self {
        match i64::try_from(value) {
            Ok(value) => Value::Integer(value),
            // An integer that does not fit is carried as its exact decimal text rather than
            // wrapped, truncated or refused: it is a count, and a wrong count is worse than a
            // string.
            Err(_) => Value::Text(value.to_string()),
        }
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Value::Text(value.to_owned())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Value::Text(value)
    }
}

impl From<Vec<Value>> for Value {
    fn from(value: Vec<Value>) -> Self {
        Value::Array(value)
    }
}

impl From<Map> for Value {
    fn from(value: Map) -> Self {
        Value::Object(value)
    }
}

fn write_compact(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Integer(number) => {
            let _ = write!(out, "{number}");
        }
        Value::Float(number) => write_float(out, number.get()),
        Value::Decimal(number) => out.push_str(number.as_str()),
        Value::Text(text) => write_string(out, text),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_compact(out, item);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_string(out, key);
                out.push(':');
                write_compact(out, item);
            }
            out.push('}');
        }
    }
}

fn write_pretty(out: &mut String, value: &Value, depth: usize) {
    match value {
        Value::Array(items) if !items.is_empty() => {
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                indent(out, depth + 1);
                write_pretty(out, item, depth + 1);
            }
            out.push('\n');
            indent(out, depth);
            out.push(']');
        }
        Value::Object(map) if !map.is_empty() => {
            out.push_str("{\n");
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push_str(",\n");
                }
                indent(out, depth + 1);
                write_string(out, key);
                out.push_str(": ");
                write_pretty(out, item, depth + 1);
            }
            out.push('\n');
            indent(out, depth);
            out.push('}');
        }
        other => write_compact(out, other),
    }
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

/// A float as JSON: the shortest decimal that reads back as the same value, with a fractional part
/// so a whole number is never mistaken for an integer.
///
/// The value is finite by construction ([`Float`]), so this is total.
fn write_float(out: &mut String, value: f64) {
    let mut text = String::new();
    let _ = write!(text, "{value}");
    if !text.contains('.') && !text.contains('e') && !text.contains('E') {
        text.push_str(".0");
    }
    out.push_str(&text);
}

/// JSON string escaping: the two mandatory escapes, the five short control escapes, `\u00xx` for
/// the rest of C0, and every other character as raw UTF-8.
fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            control if u32::from(control) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(control));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

impl fmt::Display for Value {
    /// The compact JSON text of the value.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.to_json())
    }
}
