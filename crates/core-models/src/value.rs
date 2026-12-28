//! The JSON shape a state record is made of, and the one rendering of it a signature can cover.
//!
//! Nothing here parses text: a caller who has a document turns it into a [`Value`] with whatever
//! decoder it already owns (this crate has no decoder and no runtime dependency). [`Map`] keeps the
//! order the caller inserted names in, because the state diff reports added and removed names in
//! that order, and renders sorted, because the canonical form sorts.

/// A JSON value.
///
/// Integers are split from floats because the canonical form keeps them apart: `2` and `2.0`
/// render differently in the reference (`_normalize_for_canonical`, models.py L345-353, then
/// `json.dumps`), so a decoder that collapsed both into one number could not reproduce the bytes.
#[derive(Debug, Clone)]
pub enum Value {
    /// `null`. A `null` inside an object or an array is written as it is; only an absent *model
    /// field* is left out of the canonical form, which is a different thing (see [`Map`]).
    Null,
    /// `true` or `false`. Compares equal to `1` and `0`, as it does in Python (gotcha 10).
    Bool(bool),
    /// A signed integer.
    Int(i64),
    /// An unsigned integer, kept so a value above `i64::MAX` is not truncated on the way in.
    UInt(u64),
    /// A float. Written with the shortest round-trip digits, in the notation Python's `repr` uses.
    Float(f64),
    /// A string, written as UTF-8 with only `"`, `\` and the control characters escaped.
    Text(String),
    /// A list, in order.
    Array(Vec<Value>),
    /// An object. Insertion order is kept; the canonical form sorts it.
    Object(Map),
}

impl Value {
    /// Build a text value.
    pub fn text(value: impl Into<String>) -> Self {
        Self::Text(value.into())
    }

    /// Build an empty object.
    pub fn object() -> Self {
        Self::Object(Map::new())
    }

    /// Build an empty array.
    pub fn array() -> Self {
        Self::Array(Vec::new())
    }

    /// The name this value is stored under in an object, if it is one.
    #[must_use]
    pub fn as_object(&self) -> Option<&Map> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    /// The text of this value, if it is a string.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The items of this value, if it is an array.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Two values are equal when they are the same JSON value. A boolean equals only a boolean, so
    /// `true != 1`, unlike the reference, where Python compares a boolean and a number by numeric
    /// value. Numeric forms still compare across each other, so `1 == 1.0` (gotcha 10).
    #[must_use]
    pub fn equals(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Text(left), Self::Text(right)) => left == right,
            (Self::Array(left), Self::Array(right)) => {
                left.len() == right.len() && left.iter().zip(right.iter()).all(|(a, b)| a.equals(b))
            }
            (Self::Object(left), Self::Object(right)) => left == right,
            (Self::Bool(left), Self::Bool(right)) => left == right,
            (Self::Int(left), Self::Int(right)) => left == right,
            (Self::UInt(left), Self::UInt(right)) => left == right,
            // A number is a number across the signed, unsigned and float forms, so `1` equals
            // `1.0`; a boolean is not a number, so `true` and `1` differ here even though they
            // compare equal in the reference.
            _ => match (self.numeric(), other.numeric()) {
                (Some(left), Some(right)) => numeric_eq(left, right),
                _ => false,
            },
        }
    }

    fn numeric(&self) -> Option<Numeric> {
        match self {
            Self::Int(value) => Some(Numeric::Integer(i128::from(*value))),
            Self::UInt(value) => Some(Numeric::Integer(i128::from(*value))),
            Self::Float(value) => Some(Numeric::Float(*value)),
            Self::Bool(_) | Self::Null | Self::Text(_) | Self::Array(_) | Self::Object(_) => None,
        }
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        self.equals(other)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::Text(value.to_string())
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<i32> for Value {
    /// An integer literal is an `i32`, so this conversion is the one a caller writes by accident
    /// and means. It widens, and a widening conversion cannot lose a value.
    fn from(value: i32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<u32> for Value {
    /// As above, for an unsigned literal. Widened, never truncated.
    fn from(value: u32) -> Self {
        Self::UInt(u64::from(value))
    }
}

impl From<u64> for Value {
    fn from(value: u64) -> Self {
        Self::UInt(value)
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<Map> for Value {
    fn from(value: Map) -> Self {
        Self::Object(value)
    }
}

impl From<Vec<Value>> for Value {
    fn from(value: Vec<Value>) -> Self {
        Self::Array(value)
    }
}

/// A number, compared across the signed, unsigned and float forms. Booleans are not numbers here.
enum Numeric {
    Integer(i128),
    Float(f64),
}

fn numeric_eq(left: Numeric, right: Numeric) -> bool {
    match (left, right) {
        (Numeric::Integer(left), Numeric::Integer(right)) => left == right,
        (Numeric::Float(left), Numeric::Float(right)) => left == right,
        (Numeric::Integer(left), Numeric::Float(right))
        | (Numeric::Float(right), Numeric::Integer(left)) => int_float_eq(left, right),
    }
}

/// An integer and a float compare exactly, as they do in Python: `2**53 + 1` is not equal to the
/// float that rounds it, even though converting the integer to a float would say it is.
fn int_float_eq(integer: i128, float: f64) -> bool {
    if !float.is_finite() || float.fract() != 0.0 {
        return false;
    }
    // Outside this window the float cannot address every integer, so no integer equals it. The
    // bound is inclusive at the bottom because `i128::MIN` is a power of two and is exact.
    if float >= i128::MAX as f64 || float < i128::MIN as f64 {
        return false;
    }
    float as i128 == integer
}

/// A JSON object that keeps the order its names were inserted in.
///
/// Insertion order is meaning here, not accident: `StateTransitionDiff.compute` (models.py
/// L380-386) reports `added_keys` and `removed_keys` in the order the content dict carries them,
/// so a decoder that sorted on the way in could not reproduce the reference's answer. The
/// canonical form sorts at render time instead.
///
/// Equally, `None` is *not* dropped from this map. `model_dump(exclude_none=True)` drops a field
/// whose value is `None` because it drops *model fields*, and a plain dict inside `status` or
/// `spec.parameters` is not a model: its `null`s survive into the canonical bytes (measured
/// against the reference, and pinned by `tests/canonical_vectors.rs`).
#[derive(Debug, Clone, Default)]
pub struct Map {
    entries: Vec<(String, Value)>,
}

impl Map {
    /// An empty object.
    #[must_use]
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Insert a name, replacing the value already stored under it in place, as a Python dict does.
    pub fn insert(&mut self, name: impl Into<String>, value: impl Into<Value>) -> Option<Value> {
        let name = name.into();
        let value = value.into();
        if let Some(slot) = self.entries.iter_mut().find(|(stored, _)| *stored == name) {
            return Some(std::mem::replace(&mut slot.1, value));
        }
        self.entries.push((name, value));
        None
    }

    /// Insert a name, returning the object, for building a document in one expression.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.insert(name, value);
        self
    }

    /// Remove a name, returning the value it held.
    pub fn remove(&mut self, name: &str) -> Option<Value> {
        let position = self.entries.iter().position(|(stored, _)| stored == name)?;
        Some(self.entries.remove(position).1)
    }

    /// The value stored under a name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.entries
            .iter()
            .find(|(stored, _)| stored == name)
            .map(|(_, value)| value)
    }

    /// Whether a name is present.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    /// How many names are present.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no name is present.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The names and values, in insertion order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.entries
            .iter()
            .map(|(name, value)| (name.as_str(), value))
    }

    /// The names, in insertion order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(name, _)| name.as_str())
    }

    /// The names and values in the order the canonical form writes them: by name, in code point
    /// order. Two names that differ only in spelling are two names, never one; a duplicate cannot
    /// exist here because [`Map::insert`] replaces in place.
    #[must_use]
    pub fn sorted(&self) -> Vec<(&str, &Value)> {
        let mut ordered: Vec<(&str, &Value)> = self.iter().collect();
        ordered.sort_by(|left, right| left.0.cmp(right.0));
        ordered
    }
}

impl PartialEq for Map {
    fn eq(&self, other: &Self) -> bool {
        self.entries.len() == other.entries.len()
            && self
                .entries
                .iter()
                .all(|(name, value)| other.get(name).is_some_and(|stored| stored == value))
    }
}

impl FromIterator<(String, Value)> for Map {
    fn from_iter<I: IntoIterator<Item = (String, Value)>>(iter: I) -> Self {
        let mut map = Self::new();
        for (name, value) in iter {
            map.insert(name, value);
        }
        map
    }
}

/// Render a value the way the reference's canonical form writes it: sorted object names, compact
/// separators, UTF-8 as it is, no trailing newline.
pub(crate) fn render_canonical(value: &Value) -> String {
    let mut out = String::new();
    render(value, &mut out);
    out
}

fn render(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Int(number) => out.push_str(&number.to_string()),
        Value::UInt(number) => out.push_str(&number.to_string()),
        Value::Float(number) => out.push_str(&format_float(*number)),
        Value::Text(text) => render_text(text, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                render(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (index, (name, item)) in map.sorted().into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                render_text(name, out);
                out.push(':');
                render(item, out);
            }
            out.push('}');
        }
    }
}

/// A JSON string, escaped as Python's `json.dumps` escapes one: the quote, the backslash, the five
/// named control characters and `\u00XX` for the rest below `0x20`. Everything else, including
/// non-ASCII text and `DEL`, is written as UTF-8 (the reference passes `ensure_ascii=False`).
fn render_text(text: &str, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other if (other as u32) < 0x20 => {
                out.push_str("\\u");
                out.push_str(&format!("{:04x}", other as u32));
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

/// A float written the way Python's `repr` writes it: the shortest digits that round-trip, in
/// positional notation for a decimal exponent from -4 to 16 and in `e+NN` / `e-NN` form outside
/// that, with a `.0` so an integral float is not mistaken for an integer.
///
/// This is not a rounding rule of this crate's invention: `json.dumps(1e30)` is `1e+30`,
/// `json.dumps(2.0)` is `2.0`, `json.dumps(1e-05)` is `1e-05` and `json.dumps(0.30000000000000004)`
/// is `0.30000000000000004`. Rust's `{:e}` yields the same shortest digits, so the notation is
/// chosen here rather than formatted by the library.
pub(crate) fn format_float(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value == f64::INFINITY {
        return "Infinity".to_string();
    }
    if value == f64::NEG_INFINITY {
        return "-Infinity".to_string();
    }
    let scientific = format!("{value:e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return value.to_string();
    };
    let Ok(exponent) = exponent.parse::<i32>() else {
        return value.to_string();
    };
    let (negative, magnitude) = match mantissa.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, mantissa),
    };
    let digits: String = magnitude
        .chars()
        .filter(char::is_ascii_digit)
        .collect::<String>();
    if digits.is_empty() {
        return value.to_string();
    }
    let Ok(count) = i32::try_from(digits.len()) else {
        return value.to_string();
    };
    // The decimal point sits after `decpt` digits of `digits`, which is what Python's
    // `format_float_short` calls `decpt`.
    let Some(decpt) = exponent.checked_add(1) else {
        return value.to_string();
    };

    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if decpt <= -4 || decpt > 16 {
        let mut characters = digits.chars();
        if let Some(first) = characters.next() {
            out.push(first);
        }
        let rest: String = characters.collect();
        if !rest.is_empty() {
            out.push('.');
            out.push_str(&rest);
        }
        out.push('e');
        let written = decpt - 1;
        if written < 0 {
            out.push('-');
        } else {
            out.push('+');
        }
        let written = written.unsigned_abs();
        if written < 10 {
            out.push('0');
        }
        out.push_str(&written.to_string());
    } else if decpt <= 0 {
        out.push_str("0.");
        // `decpt` is greater than -4 here, so this is at most three zeros.
        for _ in 0..decpt.unsigned_abs() {
            out.push('0');
        }
        out.push_str(&digits);
    } else if decpt >= count {
        out.push_str(&digits);
        for _ in 0..(decpt - count) {
            out.push('0');
        }
        out.push_str(".0");
    } else {
        let Ok(split) = usize::try_from(decpt) else {
            return value.to_string();
        };
        for (index, character) in digits.chars().enumerate() {
            if index == split {
                out.push('.');
            }
            out.push(character);
        }
    }
    out
}
