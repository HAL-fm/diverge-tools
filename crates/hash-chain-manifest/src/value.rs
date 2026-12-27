//! The canonical form: sorted keys, compact separators, UTF-8, integers only.
//!
//! The rule is pinned as [`CANONICAL_FORM`]. It is the reference's `json.dumps(payload,
//! sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False)` reproduced byte
//! for byte, with one type refused:
//!
//! | case | bytes |
//! |---|---|
//! | keys | sorted by code point, at every level |
//! | separators | `,` between members, `:` between name and value, no spaces |
//! | non-ASCII text | written as UTF-8, never as `\u` escapes |
//! | escapes | `\"`, `\\`, `\n`, `\r`, `\t`, `\b`, `\f`, and `\u00xx` for the rest of C0 |
//! | integers | decimal, arbitrary precision |
//! | literals | `true`, `false`, `null` |
//! | floats | refused, [`Error::FloatRefused`] |
//!
//! # Why not the workspace's canonical form
//!
//! `canonical-json` (Wave 0, allowed as a dependency) refuses non-ASCII object keys, because the
//! rule it implements orders keys by UTF-16 code unit and Python orders them by code point. This
//! crate's reference sorts by code point and *writes* a non-ASCII key as UTF-8, so those keys
//! must be accepted. That crate also removes `storage.signed_manifest` at any path before it
//! writes, so a body that happened to hold that shape would lose bytes. One refusal that could
//! not match and one removal that must not happen is enough: this crate implements its own form,
//! and `tests/canonical.rs` pins the reference's bytes for every case in the table above.
//!
//! # What the type makes impossible
//!
//! An object is a [`BTreeMap<String, Value>`], so a JSON object key is text here and nothing
//! else. The reference accepted an object whose keys were `true` and `"a"` at once and raised
//! `TypeError` while sorting them, and wrote `true` as `"true"` when it was the only key; neither
//! can be built with this type.
//!
//! A [`String`] cannot hold a lone surrogate either. The reference could hold one inside a
//! payload and then failed to encode it to UTF-8 with `UnicodeEncodeError`; here the value cannot
//! exist, so hashing always has bytes to work with.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};

use crate::error::Error;

/// The canonical form this crate writes: compact, sorted, UTF-8, integers only.
pub const CANONICAL_FORM: &str = "compact-sorted-json/v1";

/// The deepest a [`Value`] may nest before canonicalisation refuses it with [`Error::TooDeep`].
///
/// The reference recursed without a bound and raised `RecursionError` when the stack ran out. A
/// document that is untrusted may not decide how deep this crate recurses, so the depth is a
/// constant and the answer is a refusal.
pub const MAX_DEPTH: usize = 128;

/// A JSON value as the canonical form understands it.
///
/// Written bytes, not a tree, are the contract: see [`canonical_string`].
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A decimal integer, of any size.
    Integer(Integer),
    /// A float. Representable so that the refusal can name it; never written.
    Float(f64),
    /// A string, written as UTF-8 with the escapes the rule names.
    Text(String),
    /// An array, in order.
    Array(Vec<Self>),
    /// An object, keyed by text, iterated in code-point order.
    Object(BTreeMap<String, Self>),
}

impl Value {
    /// Build an object from pairs. A later pair for one key replaces an earlier one.
    #[must_use]
    pub fn object<I, K>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (K, Self)>,
        K: Into<String>,
    {
        Self::Object(
            pairs
                .into_iter()
                .map(|(key, value)| (key.into(), value))
                .collect(),
        )
    }

    /// A string value.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    /// An integer value from an `i64`.
    #[must_use]
    pub fn integer(value: i64) -> Self {
        Self::Integer(Integer::from_i64(value))
    }

    /// The text, if this is a string.
    #[must_use]
    pub fn as_text(&self) -> Option<&str> {
        match self {
            Self::Text(text) => Some(text),
            _ => None,
        }
    }

    /// The map, if this is an object.
    #[must_use]
    pub fn as_object(&self) -> Option<&BTreeMap<String, Self>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    /// The map, if this is an object, for a caller assembling or adjusting a document.
    #[must_use]
    pub fn as_object_mut(&mut self) -> Option<&mut BTreeMap<String, Self>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    /// The items, if this is an array, for a caller assembling or adjusting a document.
    #[must_use]
    pub fn as_array_mut(&mut self) -> Option<&mut Vec<Self>> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// The items, if this is an array.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(items) => Some(items),
            _ => None,
        }
    }

    /// The integer, if this is one.
    #[must_use]
    pub fn as_integer(&self) -> Option<&Integer> {
        match self {
            Self::Integer(number) => Some(number),
            _ => None,
        }
    }
}

/// A JSON integer.
///
/// The reference's integers are Python's, which are arbitrary precision: `2 ** 70` is written in
/// full and hashes as itself. A machine word would refuse that, and a refusal here would be a
/// behaviour change with no gotcha to justify it, so the digits are kept as written - normalised
/// to no leading zeros and no negative zero - and never bounded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Integer {
    negative: bool,
    digits: String,
}

impl Integer {
    /// Zero.
    #[must_use]
    pub fn zero() -> Self {
        Self {
            negative: false,
            digits: String::from("0"),
        }
    }

    /// The integer an `i64` denotes.
    #[must_use]
    pub fn from_i64(value: i64) -> Self {
        if value == 0 {
            return Self::zero();
        }
        Self {
            negative: value < 0,
            digits: value.unsigned_abs().to_string(),
        }
    }

    /// The integer a count denotes.
    #[must_use]
    pub fn from_usize(value: usize) -> Self {
        if value == 0 {
            return Self::zero();
        }
        Self {
            negative: false,
            digits: value.to_string(),
        }
    }

    /// Read an integer from JSON's decimal text: an optional `-`, then one or more digits.
    ///
    /// # Errors
    /// [`Error::NotAnInteger`] when the text is anything else - a fraction, an exponent, a sign
    /// the rule does not write, or no digits at all.
    pub fn from_decimal(text: &str) -> Result<Self, Error> {
        let (negative, magnitude) = match text.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        if magnitude.is_empty() || !magnitude.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Error::NotAnInteger {
                text: text.to_owned(),
            });
        }
        let significant = magnitude.trim_start_matches('0');
        if significant.is_empty() {
            return Ok(Self::zero());
        }
        Ok(Self {
            negative,
            digits: significant.to_owned(),
        })
    }

    /// The value as an `i64`, when it fits.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        let magnitude: i64 = self.digits.parse().ok()?;
        if self.negative {
            magnitude.checked_neg()
        } else {
            Some(magnitude)
        }
    }
}

impl fmt::Display for Integer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.negative {
            f.write_char('-')?;
        }
        f.write_str(&self.digits)
    }
}

/// The canonical form of a value, as text. Always UTF-8, never a trailing newline.
///
/// # Errors
/// [`Error::FloatRefused`] for any float, [`Error::TooDeep`] past [`MAX_DEPTH`].
pub fn canonical_string(value: &Value) -> Result<String, Error> {
    let mut out = String::new();
    write_value(&mut out, value, 0)?;
    Ok(out)
}

/// The bytes a hash is taken over: [`canonical_string`], encoded as UTF-8.
///
/// # Errors
/// [`Error::FloatRefused`] for any float, [`Error::TooDeep`] past [`MAX_DEPTH`].
pub fn canonical_bytes(value: &Value) -> Result<Vec<u8>, Error> {
    Ok(canonical_string(value)?.into_bytes())
}

fn write_value(out: &mut String, value: &Value, depth: usize) -> Result<(), Error> {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Integer(number) => {
            let _ = write!(out, "{number}");
        }
        Value::Text(text) => write_string(out, text),
        Value::Array(items) => {
            if depth >= MAX_DEPTH {
                return Err(Error::TooDeep { limit: MAX_DEPTH });
            }
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(out, item, depth.saturating_add(1))?;
            }
            out.push(']');
        }
        Value::Object(map) => {
            if depth >= MAX_DEPTH {
                return Err(Error::TooDeep { limit: MAX_DEPTH });
            }
            out.push('{');
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_string(out, key);
                out.push(':');
                write_value(out, item, depth.saturating_add(1))?;
            }
            out.push('}');
        }
        Value::Float(value) => {
            return Err(Error::FloatRefused { value: *value });
        }
    }
    Ok(())
}

/// JSON string escaping as `json.dumps(..., ensure_ascii=False)` does it: the two mandatory
/// escapes, the five short control escapes, `\u00xx` for the rest of C0, and every non-ASCII
/// character as raw UTF-8.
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
            control if (control as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", control as u32);
            }
            other => out.push(other),
        }
    }
    out.push('"');
}
